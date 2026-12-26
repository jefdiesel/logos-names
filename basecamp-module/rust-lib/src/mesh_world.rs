//! The computer as `mesh_share.rs` needs it: free ports, network addresses, the chain node's HTTP
//! answer, the connection table, this computer's name, and the announcement on the local network.

use std::sync::Arc;

use crate::mesh_share::World;

#[cfg(not(test))]
pub fn world() -> Arc<dyn World> {
    static REAL: std::sync::OnceLock<Arc<real::Computer>> = std::sync::OnceLock::new();
    REAL.get_or_init(|| Arc::new(real::Computer)).clone()
}

#[cfg(test)]
pub fn world() -> Arc<dyn World> {
    stand_in::world()
}

#[cfg_attr(test, allow(dead_code))]
pub mod real {
    use std::net::{Ipv4Addr, TcpListener, UdpSocket};
    use std::path::PathBuf;
    use std::time::Duration;

    use serde_json::Value;

    use crate::mesh_share::{Iface, World};

    pub struct Computer;

    impl World for Computer {
        // Loopback too: something listening there alone doesn't stop the other from being taken.
        fn tcp_free(&self, port: u16) -> bool {
            [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST].iter().all(|ip| TcpListener::bind((*ip, port)).is_ok())
        }

        fn udp_free(&self, port: u16) -> bool {
            [Ipv4Addr::UNSPECIFIED, Ipv4Addr::LOCALHOST].iter().all(|ip| UdpSocket::bind((*ip, port)).is_ok())
        }

        fn ifaces(&self) -> Vec<Iface> {
            ifaces()
        }

        fn node_get(&self, api: &str, path: &str) -> Option<Value> {
            use std::io::Read;
            let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(1)).timeout(Duration::from_secs(3)).redirects(0).build();
            let mut body = Vec::new();
            agent.get(&format!("http://{api}{path}")).call().ok()?.into_reader().take(1 << 20).read_to_end(&mut body).ok()?;
            serde_json::from_slice(&body).ok()
        }

        #[cfg(target_os = "macos")]
        fn connections(&self) -> String {
            run("/usr/sbin/netstat", &["-anp", "tcp"])
        }

        #[cfg(not(target_os = "macos"))]
        fn connections(&self) -> String {
            std::fs::read_to_string("/proc/net/tcp").unwrap_or_default()
        }

        fn computer_name(&self) -> String {
            static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            NAME.get_or_init(|| {
                #[cfg(target_os = "macos")]
                {
                    let name = run("/usr/sbin/scutil", &["--get", "ComputerName"]);
                    if !name.trim().is_empty() {
                        return name.trim().to_owned();
                    }
                }
                let mut buf = [0u8; 256];
                // SAFETY: the length given is one less than the buffer's, which stays zero-ended.
                unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
                let end = buf.iter().position(|b| *b == 0).unwrap_or(0);
                String::from_utf8_lossy(&buf[..end]).split('.').next().unwrap_or_default().to_owned()
            })
            .clone()
        }

        fn node_root(&self) -> Option<PathBuf> {
            let args: Vec<String> = std::env::args().collect();
            crate::chain_keys::node_root(&args)
        }

        fn aside(&self, work: Box<dyn FnOnce() + Send>) {
            // No thread to be had: the read is made here, a few seconds at worst.
            let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(work)));
            let theirs = std::sync::Arc::clone(&slot);
            let take = |slot: &std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>| slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            let spawned = std::thread::Builder::new().name("names-nearby".into()).spawn(move || {
                if let Some(work) = take(&theirs) {
                    work();
                }
            });
            if spawned.is_err() {
                if let Some(work) = take(&slot) {
                    work();
                }
            }
        }

        fn announce(&self, name: &str, port: u16, txt: &[(String, String)]) -> Result<Box<dyn Send>, String> {
            announce::announce(name, port, txt)
        }
    }

    #[cfg(target_os = "macos")]
    fn run(program: &str, args: &[&str]) -> String {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default()
    }

    /// Every IPv4 address of this computer (`getifaddrs`).
    pub fn ifaces() -> Vec<Iface> {
        let mut found = Vec::new();
        let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: `first` is set by a getifaddrs that succeeded, only read until freeifaddrs, and each
        // address is read as the family it says it is.
        unsafe {
            if libc::getifaddrs(&mut first) != 0 {
                return found;
            }
            let mut next = first;
            while let Some(entry) = next.as_ref() {
                next = entry.ifa_next;
                let Some(address) = entry.ifa_addr.as_ref() else { continue };
                if i32::from(address.sa_family) != libc::AF_INET {
                    continue;
                }
                let ip = (*entry.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                let flag = |bit: i32| entry.ifa_flags & (bit as u32) != 0;
                found.push(Iface {
                    name: std::ffi::CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned(),
                    ip: Ipv4Addr::from(ip.to_ne_bytes()),
                    up: flag(libc::IFF_UP) && flag(libc::IFF_RUNNING),
                    loopback: flag(libc::IFF_LOOPBACK),
                    point_to_point: flag(libc::IFF_POINTOPOINT),
                });
            }
            libc::freeifaddrs(first);
        }
        found
    }

    /// macOS: through the system's own mDNSResponder, which takes the announcement back when it is
    /// dropped and when this process ends, however it ends.
    #[cfg(target_os = "macos")]
    mod announce {
        use std::ffi::{c_char, c_void, CString};

        #[allow(non_snake_case)]
        extern "C" {
            fn DNSServiceRegister(
                service: *mut *mut c_void, flags: u32, interface: u32, name: *const c_char, kind: *const c_char, domain: *const c_char,
                host: *const c_char, port: u16, txt_len: u16, txt: *const c_void, callback: *const c_void, context: *mut c_void,
            ) -> i32;
            fn DNSServiceRefDeallocate(service: *mut c_void);
        }

        struct Registered(*mut c_void);
        // SAFETY: one owner, used once more only, to free it.
        unsafe impl Send for Registered {}
        impl Drop for Registered {
            fn drop(&mut self) {
                unsafe { DNSServiceRefDeallocate(self.0) }
            }
        }

        pub fn announce(name: &str, port: u16, txt: &[(String, String)]) -> Result<Box<dyn Send>, String> {
            let mut record = Vec::new();
            for (key, value) in txt {
                let entry = format!("{key}={value}");
                record.push(u8::try_from(entry.len()).map_err(|_| "too long to announce")?);
                record.extend_from_slice(entry.as_bytes());
            }
            let (name, kind) = (CString::new(name).map_err(|_| "bad name")?, CString::new(crate::mesh_share::SERVICE).map_err(|_| "bad name")?);
            let mut service = std::ptr::null_mut();
            // SAFETY: every pointer outlives the call, which copies them; a null callback is allowed.
            let error = unsafe {
                DNSServiceRegister(
                    &mut service, 0, 0, name.as_ptr(), kind.as_ptr(), std::ptr::null(), std::ptr::null(), port.to_be(),
                    record.len() as u16, record.as_ptr().cast(), std::ptr::null(), std::ptr::null_mut(),
                )
            };
            if error == 0 && !service.is_null() {
                Ok(Box::new(Registered(service)))
            } else {
                Err(format!("the system refused the announcement ({error})"))
            }
        }
    }

    /// Linux: through Avahi's own tool, ended with the announcement and with this process.
    #[cfg(not(target_os = "macos"))]
    mod announce {
        struct Publishing(std::process::Child);
        impl Drop for Publishing {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        pub fn announce(name: &str, port: u16, txt: &[(String, String)]) -> Result<Box<dyn Send>, String> {
            let mut command = std::process::Command::new("avahi-publish-service");
            command.args(["-s", name, crate::mesh_share::SERVICE, &port.to_string()]).args(txt.iter().map(|(key, value)| format!("{key}={value}")));
            command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            #[cfg(target_os = "linux")]
            // SAFETY: prctl is safe between fork and exec.
            unsafe {
                use std::os::unix::process::CommandExt;
                command.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }
            command.spawn().map(|child| Box::new(Publishing(child)) as Box<dyn Send>).map_err(|_| "avahi-publish-service isn't installed".to_owned())
        }
    }
}

/// A computer of the test's own, one per test thread.
#[cfg(test)]
pub mod stand_in {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    use crate::mesh_share::{Iface, World};

    #[derive(Default)]
    pub struct State {
        pub taken: HashSet<u16>,
        pub ifaces: Vec<Iface>,
        pub http: HashMap<String, Value>,
        /// `/cryptarchia/info`'s state: "Bootstrapping", then "Online".
        pub chain_state: String,
        pub connections: String,
        pub root: Option<PathBuf>,
        /// Names announced now, with their TXT; and how many were made.
        pub announced: Vec<(String, u16, Vec<(String, String)>)>,
        pub announcements: usize,
    }

    #[derive(Default, Clone)]
    pub struct TestWorld(pub Arc<Mutex<State>>);

    thread_local! {
        static WORLD: TestWorld = TestWorld::default();
    }

    pub fn world() -> Arc<dyn World> {
        Arc::new(this())
    }

    pub fn this() -> TestWorld {
        WORLD.with(TestWorld::clone)
    }

    impl TestWorld {
        pub fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
            f(&mut self.0.lock().unwrap())
        }
    }

    struct Announced(TestWorld, String);
    impl Drop for Announced {
        fn drop(&mut self) {
            self.0.with(|s| s.announced.retain(|(name, _, _)| *name != self.1));
        }
    }

    impl World for TestWorld {
        fn tcp_free(&self, port: u16) -> bool {
            self.with(|s| !s.taken.contains(&port))
        }
        fn udp_free(&self, port: u16) -> bool {
            self.with(|s| !s.taken.contains(&port))
        }
        fn ifaces(&self) -> Vec<Iface> {
            self.with(|s| s.ifaces.clone())
        }
        fn node_get(&self, api: &str, path: &str) -> Option<Value> {
            let info = self.with(|s| s.http.get(api).cloned())?;
            match path {
                "/cryptarchia/info" => Some(serde_json::json!({ "cryptarchia_info": { "state": self.with(|s| s.chain_state.clone()) } })),
                _ => Some(info),
            }
        }
        fn connections(&self) -> String {
            self.with(|s| s.connections.clone())
        }
        fn computer_name(&self) -> String {
            "Jef\u{2019}s Mac mini".to_owned()
        }
        fn node_root(&self) -> Option<PathBuf> {
            self.with(|s| s.root.clone())
        }
        fn aside(&self, work: Box<dyn FnOnce() + Send>) {
            work();
        }
        fn announce(&self, name: &str, port: u16, txt: &[(String, String)]) -> Result<Box<dyn Send>, String> {
            self.with(|s| {
                s.announcements += 1;
                s.announced.push((name.to_owned(), port, txt.to_vec()));
            });
            Ok(Box::new(Announced(self.clone(), name.to_owned())))
        }
    }
}
