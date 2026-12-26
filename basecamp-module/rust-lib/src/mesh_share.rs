//! Nearby phones (docs/MESH-SHARE-V1.md): this computer as the node phones on the same Wi-Fi connect
//! to. One saved choice, `Mode`, Off until the person changes it.
//!
//! - Share: the usual online nodes. Local: both nodes run, with no internet peers.
//! - The chain node runs in `blockchain_module`, the messaging node in `delivery_module` (made by
//!   `msg.rs`, with the config `delivery_plan` gives it).
//! - What is shown comes from what runs, never from what was chosen: which chain config runs is read
//!   from the node's own HTTP address (`Which`), and the messaging node's mode from `msg.rs`.
//! - `user_config.yaml` and the keystore are only ever read. Names' own two config files are
//!   `user_config_local.yaml` (no peers) and, when there is no `user_config.yaml`,
//!   `user_config_share.yaml`.
//! - Other modules are asked (`peer::ask`), never waited for; the disk, HTTP and `netstat` reads run
//!   on a thread of their own.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::chain;
use crate::cli;
use crate::msg;
use crate::peer::{self, Failure, Presence};
use crate::text;

/// The choice, the messaging port and the messaging node's key: 0600, never logged.
pub const SETTINGS_FILE: &str = "mesh-share.json";
/// The config the Blockchain app makes. Read here, never written.
pub const ONLINE_CONFIG: &str = "user_config.yaml";
pub const LOCAL_CONFIG: &str = "user_config_local.yaml";
pub const SHARE_CONFIG: &str = "user_config_share.yaml";
const KEYSTORE: &str = "keystore.yaml";

/// Where the first tries for free ports start; each goes up from here. Below the range systems hand
/// out for outgoing connections, so a port kept for months is rarely in use by chance.
const WAKU_PORT: u16 = 30710;
const LOCAL_PORTS: (u16, u16, u16) = (3100, 3500, 8180);
const SHARE_PORTS: (u16, u16, u16) = (3000, 3400, 8080);
const PORT_TRIES: u16 = 60;

/// The Logos Blockchain testnet's entry nodes, the ones Basecamp's Blockchain app puts in its config
/// (blockchain_ui 0.4.4). Used only when there is no `user_config.yaml` to share.
const CHAIN_ENTRY: [&str; 4] = [
    "/ip4/65.109.51.37/udp/3000/quic-v1/p2p/12D3KooWFrouXfmrR4nsLMtE7wu15DoMJ6VtoUtHinREZCvbWHar",
    "/ip4/65.109.51.37/udp/3001/quic-v1/p2p/12D3KooWJRGau8M1rjT7R5e4YYsgdFhsMX35nRDtMwCDjxQkXAHz",
    "/ip4/65.109.51.37/udp/3002/quic-v1/p2p/12D3KooWQXJavMDTRscjauFSgVAB1VLB6Rzpy2uY5SU9Tk7927tb",
    "/ip4/65.109.51.37/udp/50001/quic-v1/p2p/12D3KooWSQc7CcGtvWDPF1yCbBthFnQjprfCVHmfmNDUrSmqQsU1",
];

/// The first ask of a module may hold this thread while the host finds it: a second at most.
const FIRST_ASK: Duration = Duration::from_secs(1);
const READ_WAIT: Duration = Duration::from_secs(15);
/// `start` replays the chain's state before it answers.
const START_WAIT: Duration = Duration::from_secs(180);
const SLOW_ASK: Duration = Duration::from_millis(500);
/// The node's HTTP address comes up some seconds after `start` answers.
const START_GRACE: Duration = Duration::from_secs(45);
/// A module replaying the chain inside `start` takes no connections, and is then seen as not loaded:
/// for this long after a start it is taken as starting. 21,007 blocks took over 5 minutes on a slow disk.
/// 63,936 took longer than this (seen live 2026-12-26), so from half of it on the node's own address is
/// asked, and each answer gives the start this long again.
const LONG_START: Duration = Duration::from_secs(30 * 60);
/// A stopped node's ports may stay taken this long.
const PORT_GRACE: Duration = Duration::from_secs(10);
/// The oldest reading shown as what runs now.
const FRESH: Duration = Duration::from_secs(45);
#[cfg(not(test))]
const READ_EVERY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(8));
/// Looks in a row that must miss the node, while its module takes no calls, before it is gone.
const GONE_AFTER: u8 = 3;
#[cfg(test)]
const READ_EVERY: (Duration, Duration) = (Duration::ZERO, Duration::ZERO);

// ── The choice, and what is kept ─────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Off,
    Share,
    Local,
}

impl Mode {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.trim() {
            "off" => Ok(Mode::Off),
            "share" => Ok(Mode::Share),
            "local" => Ok(Mode::Local),
            _ => Err("mode is \"off\", \"share\" or \"local\"".to_owned()),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Share => "share",
            Mode::Local => "local",
        }
    }
}

/// What `SETTINGS_FILE` holds. No `Debug`: `node_key` is a secret.
#[derive(Clone, Default, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    /// The messaging node's port, the same at every start so a paired phone finds it again.
    pub waku_port: u16,
    /// The messaging node's key (64 hex). `delivery_module` makes a new one at every start when it is
    /// given none, and a phone knows this computer by the peer id that comes from it.
    pub node_key: String,
    /// The messaging peer id that key gave, as the node said it.
    pub waku_peer: String,
    /// This computer's own Wi-Fi network (macOS Internet Sharing), as the person typed it: it goes in
    /// the code, so a phone joins it by the scan. Empty: none.
    pub wifi: Wifi,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Wifi {
    pub name: String,
    pub pass: String,
}

impl Wifi {
    /// What MeshQr.kt takes (`isValidSsid`, `isValidWifiPass`). An empty name is none.
    pub fn parse(name: &str, pass: &str) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(Wifi::default());
        }
        let hidden = |c: char| c.is_control() || matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
        if name.len() > 32 || name.chars().any(hidden) {
            return Err("That Wi-Fi name can't go in the code: it can have up to 32 letters.".to_owned());
        }
        if !(8..=63).contains(&pass.len()) || !pass.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
            return Err("A Wi-Fi password has 8 to 63 plain letters, digits or signs.".to_owned());
        }
        Ok(Wifi { name: name.to_owned(), pass: pass.to_owned() })
    }
}

/// The addresses of this computer on a Wi-Fi network it makes itself: macOS Internet Sharing's bridge
/// (`bridge100` and up), or NetworkManager's shared network on Linux (10.42.x.1).
fn own_wifi_addresses(ifaces: &[Iface]) -> Vec<Ipv4Addr> {
    let own = |iface: &&Iface| {
        let [a, b, _, d] = iface.ip.octets();
        iface.name.strip_prefix("bridge").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 100) || (iface.name.starts_with("wl") && (a, b, d) == (10, 42, 1))
    };
    nearby_addresses(&ifaces.iter().filter(own).cloned().collect::<Vec<_>>())
}

impl Settings {
    /// A file that can't be read is Off (`activity::load` sets it aside).
    pub fn load(dir: &Path) -> Self {
        let kept = crate::activity::load(&dir.join(SETTINGS_FILE));
        let word = |key: &str| kept.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let key = word("node_key");
        Settings {
            mode: Mode::parse(&word("mode")).unwrap_or_default(),
            waku_port: kept.get("waku_port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).unwrap_or(0),
            node_key: if is_key(&key) { key } else { String::new() },
            waku_peer: word("waku_peer"),
            wifi: Wifi::parse(&word("wifi_name"), &word("wifi_pass")).unwrap_or_default(),
        }
    }

    /// Changes what the file holds, whoever wrote it last, and answers with the whole. Nothing changed:
    /// nothing written (an upgrade or a second Off leaves no file behind).
    fn update(dir: &Path, edit: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let before = Settings::load(dir);
        let mut settings = before.clone();
        edit(&mut settings);
        if settings != before {
            settings.save(dir)?;
        }
        Ok(settings)
    }

    fn save(&self, dir: &Path) -> Result<(), String> {
        let mut doc = json!({
            "version": 1, "mode": self.mode.word(), "waku_port": self.waku_port,
            "node_key": self.node_key, "waku_peer": self.waku_peer,
        });
        if !self.wifi.name.is_empty() {
            doc["wifi_name"] = Value::from(self.wifi.name.as_str());
            doc["wifi_pass"] = Value::from(self.wifi.pass.as_str());
        }
        cli::write_private(&dir.join(SETTINGS_FILE), doc.to_string().as_bytes()).map_err(|_| "the choice couldn't be saved on this computer".to_owned())
    }
}

impl Settings {
    fn need_key(&mut self, new_key: &str) {
        if self.node_key.is_empty() {
            self.node_key = new_key.to_owned();
            self.waku_peer.clear();
        }
    }
}

fn is_key(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) && text.bytes().any(|b| b != b'0')
}

fn random_hex<const N: usize>() -> Result<String, String> {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| "this computer gave no random numbers".to_owned())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

// ── The messaging node's config ──────────────────────────────────────────

/// `delivery_module.createNode`'s config for `mode`. Off is `msg::DELIVERY_NODE_CFG` byte for byte.
pub fn delivery_cfg(mode: Mode, port: u16, node_key: &str) -> String {
    match mode {
        Mode::Off => msg::DELIVERY_NODE_CFG.to_owned(),
        Mode::Share => {
            let mut cfg: Value = serde_json::from_str(msg::DELIVERY_NODE_CFG).expect("DELIVERY_NODE_CFG is JSON");
            cfg["tcpPort"] = Value::from(port);
            cfg["nodekey"] = Value::from(node_key);
            cfg.to_string()
        }
        Mode::Local => json!({
            "mode": "Core", "preset": "", "clusterId": 2, "numShardsInNetwork": 8, "shard": [7], "maxMessageSize": "150KiB",
            "discv5Discovery": false, "enableKadDiscovery": false, "rendezvous": false, "reliabilityEnabled": true, "mix": false,
            "rlnRelay": false, "tcpPort": port, "nat": "none", "filter": false, "lightpush": false, "entryNodes": [],
            "nodekey": node_key,
        })
        .to_string(),
    }
}

/// The mode and config for a messaging node about to be made, for `msg.rs`. While on: the kept port,
/// or another free one (saved) when something else has it, and the kept key.
pub fn delivery_plan(dir: &Path, world: &dyn World) -> Result<(Mode, String), String> {
    let kept = Settings::load(dir);
    if kept.mode == Mode::Off {
        return Ok((Mode::Off, delivery_cfg(Mode::Off, 0, "")));
    }
    let first = if kept.waku_port == 0 { WAKU_PORT } else { kept.waku_port };
    let port = free_port(first, WAKU_PORT, |p| world.tcp_free(p) && world.udp_free(p)).ok_or("no free port for messages")?;
    let new_key = random_hex::<32>()?;
    let settings = Settings::update(dir, |s| {
        s.waku_port = port;
        s.need_key(&new_key);
    })?;
    Ok((settings.mode, delivery_cfg(settings.mode, settings.waku_port, &settings.node_key)))
}

/// `first` if it is free, else the first free one from `from` up.
fn free_port(first: u16, from: u16, free: impl Fn(u16) -> bool) -> Option<u16> {
    if free(first) {
        return Some(first);
    }
    (from..from.saturating_add(PORT_TRIES)).find(|&p| p != first && free(p))
}

// ── The chain node's config files ────────────────────────────────────────

/// Which config file the chain node runs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Online,
    ShareFile,
    Local,
}

impl Which {
    fn file(self) -> &'static str {
        match self {
            Which::Online => ONLINE_CONFIG,
            Which::ShareFile => SHARE_CONFIG,
            Which::Local => LOCAL_CONFIG,
        }
    }

    fn fits(self, mode: Mode) -> bool {
        match mode {
            Mode::Off => false,
            Mode::Share => self != Which::Local,
            Mode::Local => self == Which::Local,
        }
    }
}

/// The value at `path` in the node's config: plain nested `key: value` lines, as the node writes it.
fn yaml_at(text: &str, path: &[&str]) -> Option<String> {
    let mut open: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('-') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let Some((key, value)) = trimmed.split_once(':') else { continue };
        while open.last().is_some_and(|(at, _)| *at >= indent) {
            open.pop();
        }
        open.push((indent, key.trim().trim_matches(|c| c == '"' || c == '\'').to_owned()));
        let value = value.split(" #").next().unwrap_or_default().trim().trim_matches(|c| c == '"' || c == '\'');
        if !value.is_empty() && open.iter().map(|(_, key)| key.as_str()).eq(path.iter().copied()) {
            return Some(value.to_owned());
        }
    }
    None
}

/// Whether a config names a node to call: one of ours for Local only must not.
fn names_a_peer(text: &str) -> bool {
    text.lines().any(|line| !line.trim_start().starts_with('#') && (line.contains("/p2p/") || line.contains("12D3KooW") || line.contains("/dns")))
}

/// One config of the node's folder, as far as Names needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ConfigFile {
    which: Which,
    path: PathBuf,
    port: u16,
    /// Its HTTP address on this computer, `127.0.0.1:<port>`.
    api: String,
}

impl ConfigFile {
    fn read(dir: &Path, which: Which) -> Option<Self> {
        let path = dir.join(which.file());
        let text = std::fs::read_to_string(&path).ok()?;
        let port = yaml_at(&text, &["network", "backend", "swarm", "port"]).and_then(|p| p.parse().ok()).unwrap_or(3000);
        let api = yaml_at(&text, &["api", "backend", "listen_address"]).and_then(|a| a.rsplit(':').next()?.parse::<u16>().ok()).unwrap_or(8080);
        Some(ConfigFile { which, path, port, api: format!("127.0.0.1:{api}") })
    }
}

/// The node's folder: the only one of `root` (`<data>/blockchain_module`), or the only one with any
/// config in it. `Ok(None)`: none yet.
fn node_dir(root: &Path) -> Result<Option<PathBuf>, String> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    all.sort();
    let used: Vec<PathBuf> = all.iter().filter(|d| [ONLINE_CONFIG, LOCAL_CONFIG, SHARE_CONFIG].iter().any(|f| d.join(f).is_file())).cloned().collect();
    match used.len() {
        0 => Ok(None),
        1 => Ok(used.into_iter().next()),
        _ => Err("Basecamp has more than one folder for the Logos Blockchain node, and Names can't tell which one is used. Start the node in the Blockchain app, then choose Share my network.".to_owned()),
    }
}

/// Whether the chain has been kept on this computer before (its state folder holds something).
fn has_state(root: &Path) -> bool {
    std::fs::read_dir(root).into_iter().flatten().flatten().any(|entry| {
        let dir = entry.path();
        let named = std::fs::read_to_string(dir.join(ONLINE_CONFIG)).ok().and_then(|text| yaml_at(&text, &["state", "base_folder"])).map(PathBuf::from);
        [Some(dir.join("state")), named].into_iter().flatten().any(|state| std::fs::read_dir(state).is_ok_and(|mut held| held.next().is_some()))
    })
}

// ── What the node and the computer say ───────────────────────────────────

/// The node's `/network/info`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetFacts {
    pub peer_id: String,
    pub port: u16,
    pub peers: Vec<String>,
    /// The node gives others its blocks only in its Online state, about an hour after each start
    /// (seen on 0.4.4: "Failed to request tip: node is not in online mode").
    pub serving: bool,
}

fn net_facts(info: &Value) -> Option<NetFacts> {
    let peer_id = info["peer_id"].as_str().filter(|id| is_peer_id(id))?.to_owned();
    let port = info["listen_addresses"].as_array()?.iter().filter_map(Value::as_str).find_map(|a| port_in(a, "udp"))?;
    let peers = info["connected_peers"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    Some(NetFacts { peer_id, port, peers, serving: false })
}

/// `/ip4/…/udp/3000/quic-v1` → 3000.
fn port_in(addr: &str, transport: &str) -> Option<u16> {
    let mut parts = addr.split('/');
    parts.find(|p| *p == transport)?;
    parts.next()?.parse().ok().filter(|p| *p != 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Iface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub up: bool,
    pub loopback: bool,
    pub point_to_point: bool,
}

/// The addresses a phone on the same network can reach: private IPv4 (10/8, 172.16/12, 192.168/16) of
/// real interfaces. Never loopback, a VPN (Tailscale's 100.64/10 or any tunnel), a public address, or
/// the inside network of containers and virtual machines. Wi-Fi and Ethernet first; 8 at most.
pub fn nearby_addresses(ifaces: &[Iface]) -> Vec<Ipv4Addr> {
    const VIRTUAL: [&str; 13] = ["lo", "utun", "tun", "tap", "wg", "ppp", "ipsec", "tailscale", "docker", "br-", "veth", "virbr", "vmnet"];
    let mut kept: Vec<(bool, Ipv4Addr)> = Vec::new();
    for iface in ifaces {
        let real = iface.up && !iface.loopback && !iface.point_to_point && !VIRTUAL.iter().any(|v| iface.name.starts_with(v)) && !iface.name.starts_with("vboxnet");
        if real && iface.ip.is_private() && !kept.iter().any(|(_, ip)| *ip == iface.ip) {
            let wired = iface.name.starts_with("en") || iface.name.starts_with("eth") || iface.name.starts_with("wl");
            kept.push((!wired, iface.ip));
        }
    }
    kept.sort_by_key(|(later, _)| *later);
    kept.into_iter().map(|(_, ip)| ip).take(MAX_ADDRS).collect()
}

/// The far ends of the connections to `port` that aren't this computer's own (`own`: another module's
/// messaging node here can find ours too, and is no phone), from `netstat -anp tcp` (macOS) or `/proc/net/tcp`.
fn nearby_connections(table: &str, port: u16, own: &[Ipv4Addr]) -> Vec<Ipv4Addr> {
    let end = |text: &str| -> Option<(Ipv4Addr, u16)> {
        if let Some((ip, port)) = text.split_once(':') {
            let ip = u32::from_str_radix(ip, 16).ok()?;
            return Some((Ipv4Addr::from(ip.to_le_bytes()), u16::from_str_radix(port, 16).ok()?));
        }
        let (ip, port) = text.rsplit_once('.')?;
        Some((ip.parse().ok()?, port.parse().ok()?))
    };
    let mut found: Vec<Ipv4Addr> = Vec::new();
    for line in table.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (here, there) = match words.as_slice() {
            [proto, _, _, here, there, "ESTABLISHED", ..] if proto.starts_with("tcp") => (*here, *there),
            [slot, here, there, "01", ..] if slot.ends_with(':') => (*here, *there),
            _ => continue,
        };
        let (Some((_, local)), Some((far, _))) = (end(here), end(there)) else { continue };
        if local == port && far.is_private() && !own.contains(&far) && !found.contains(&far) {
            found.push(far);
        }
    }
    found
}

/// The computer, as this file needs it: the real one, or a stand-in in tests.
pub trait World: Send + Sync {
    fn tcp_free(&self, port: u16) -> bool;
    fn udp_free(&self, port: u16) -> bool;
    fn ifaces(&self) -> Vec<Iface>;
    /// `GET http://<api><path>`, on this computer only.
    fn node_get(&self, api: &str, path: &str) -> Option<Value>;
    /// The table `nearby_connections` reads.
    fn connections(&self) -> String;
    fn computer_name(&self) -> String;
    /// `<data>/blockchain_module`.
    fn node_root(&self) -> Option<PathBuf>;
    /// Runs a read that may take a second.
    fn aside(&self, work: Box<dyn FnOnce() + Send>);
    /// Says this computer on the local network until the answer is dropped.
    fn announce(&self, name: &str, port: u16, txt: &[(String, String)]) -> Result<Box<dyn Send>, String>;
}

// ── The pairing code: exactly what the phone's MeshQr.kt reads ───────────

const MAX_QR_BYTES: usize = 2048;
const MAX_ADDRS: usize = 8;
const MAX_DEVICE_CHARS: usize = 40;

fn is_base58(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_alphanumeric() && !matches!(b, b'0' | b'O' | b'I' | b'l'))
}

/// A libp2p peer id as MeshQr.kt's `isValidBase58PeerId` takes it.
pub fn is_peer_id(id: &str) -> bool {
    (32..=128).contains(&id.len())
        && ["12D3KooW", "16Uiu2H", "Qm"].iter().any(|start| id.strip_prefix(start).is_some_and(|rest| (30..=120).contains(&rest.len()) && is_base58(rest)))
}

/// Letters both the phone (Kotlin's `isLetterOrDigit`) and this computer take the same way.
fn device_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || " -_.()+".contains(c) || (matches!(c, '\u{C0}'..='\u{24F}') && c != '\u{D7}' && c != '\u{F7}')
}

/// The computer's name made fit for the code (`MeshQr.cleanDevice`), or None when nothing is left.
fn device_name(raw: &str) -> Option<String> {
    let kept: String = raw.chars().filter(|c| device_char(*c)).collect();
    let kept = kept.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    let kept: String = kept.chars().take(MAX_DEVICE_CHARS).collect::<String>().trim().to_owned();
    kept.chars().any(char::is_alphanumeric).then_some(kept)
}

/// What a phone is told: in the code, and (without addresses) on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ids {
    pub node: String,
    pub node_port: u16,
    /// Only while the messaging node runs in the chosen mode: a phone given it waits for it.
    pub waku: Option<(String, u16)>,
}

/// `wifi`: this computer's own network, for a phone to join first; `addresses` are then the ones on it.
pub fn qr_payload(ids: &Ids, addresses: &[Ipv4Addr], computer: &str, wifi: Option<&Wifi>) -> Result<String, String> {
    if addresses.is_empty() {
        return Err("This computer isn't on a Wi-Fi or local network, so a phone can't reach it.".to_owned());
    }
    let list = |make: &dyn Fn(&Ipv4Addr) -> String| Value::from(addresses.iter().take(MAX_ADDRS).map(make).collect::<Vec<_>>());
    let mut addrs = json!({ "node": list(&|ip| format!("/ip4/{ip}/udp/{}/quic-v1", ids.node_port)) });
    let mut code = json!({ "v": 1, "node": ids.node });
    if let Some((peer, port)) = &ids.waku {
        code["waku"] = Value::from(peer.as_str());
        addrs["waku"] = list(&|ip| format!("/ip4/{ip}/tcp/{port}"));
    }
    code["addrs"] = addrs;
    if let Some(wifi) = wifi {
        code["wifi"] = json!({ "ssid": wifi.name, "pass": wifi.pass });
    }
    if let Some(dev) = device_name(computer) {
        code["dev"] = Value::from(dev);
    }
    let code = code.to_string();
    if !is_peer_id(&ids.node) || ids.waku.as_ref().is_some_and(|(peer, _)| !is_peer_id(peer)) || code.len() > MAX_QR_BYTES {
        return Err("The nodes' addresses don't fit a pairing code.".to_owned());
    }
    Ok(code)
}

// ── Being found again: `_logosmesh._udp`, as MeshDiscovery.kt reads it ───

pub const SERVICE: &str = "_logosmesh._udp";

/// `buildTxt`'s keys, in its order.
fn txt(ids: &Ids) -> Vec<(String, String)> {
    let mut out = vec![("v".to_owned(), "1".to_owned()), ("n".to_owned(), ids.node.clone()), ("np".to_owned(), ids.node_port.to_string())];
    if let Some((peer, port)) = &ids.waku {
        out.push(("w".to_owned(), peer.clone()));
        out.push(("wp".to_owned(), port.to_string()));
    }
    out
}

// ── The state machine ────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    /// Not read yet.
    Unknown,
    Stopped,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Evidence {
    /// Not looked yet since the node was seen running.
    None,
    /// Looked: none of the known configs' addresses answered as this node.
    Nothing,
    Is(Which, NetFacts),
}

/// The messaging node, as `msg.rs` knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MsgNode {
    /// The mode Names made it in, this time Basecamp runs. None: not made, or made by somebody else.
    pub made: Option<Mode>,
    /// A node was there before Names asked.
    pub found: bool,
    pub ready: bool,
}

#[derive(Default, Clone)]
struct WakuFacts {
    peer: Option<String>,
    port: Option<u16>,
    /// `rlnState`: "Disabled" only on a node with no public network's preset.
    rln: Option<String>,
    at: Option<Instant>,
}

struct Inner {
    settings: Settings,
    /// The mode a messaging node Names only recognised (`waku_mode`) runs in, for as long as that node
    /// is there: Off reads nothing more, and has to say how messages stay until Basecamp is opened again.
    known: Option<Mode>,
    loaded: bool,
    run: Run,
    read_at: Option<Instant>,
    /// The module has answered once: the host has it at hand, so asks return at once.
    reached: bool,
    /// The one ask on its way: "read", "make", "start", "stop", "id".
    busy: Option<&'static str>,
    /// The person's choice (or this launch) still has to be carried out. Cleared once it is, or once it
    /// failed: a node stopped elsewhere afterwards stays stopped.
    want: bool,
    /// The config of the node Names started, this time Names runs.
    ours: Option<Which>,
    started_at: Option<Instant>,
    stopped_at: Option<Instant>,
    /// The person said yes to stopping the node somebody else started.
    may_stop: bool,
    error: Option<String>,
    evidence: Evidence,
    evidence_at: Option<Instant>,
    looking: bool,
    /// Looks in a row, while the module took no calls, that didn't find the node.
    missed: u8,
    peer_id: Option<String>,
    /// The peer id was asked for ahead of this start.
    id_asked: bool,
    phones: Option<usize>,
    waku: WakuFacts,
}

impl Default for Inner {
    fn default() -> Self {
        Inner {
            settings: Settings::default(),
            known: None,
            loaded: false,
            run: Run::Unknown,
            read_at: None,
            reached: false,
            busy: None,
            want: false,
            ours: None,
            started_at: None,
            stopped_at: None,
            may_stop: false,
            error: None,
            evidence: Evidence::None,
            evidence_at: None,
            looking: false,
            missed: 0,
            peer_id: None,
            id_asked: false,
            phones: None,
            waku: WakuFacts::default(),
        }
    }
}

impl Inner {
    fn forget_node(&mut self) {
        self.run = Run::Unknown;
        self.read_at = None;
        self.evidence = Evidence::None;
        self.evidence_at = None;
        self.missed = 0;
        self.phones = None;
    }

    /// Names started the node and hasn't seen it up yet.
    fn starting(&self) -> bool {
        self.busy == Some("start") || (self.ours.is_some() && self.run == Run::Unknown && self.started_at.is_some_and(|t| t.elapsed() < LONG_START))
    }

    /// The chosen mode runs: it is looked at now and then only.
    fn settled(&self) -> bool {
        !self.want && self.facts().is_some_and(|(which, _)| which.fits(self.settings.mode))
    }

    fn failed(&mut self, why: String) {
        self.want = false;
        self.may_stop = false;
        self.error = Some(why);
    }

    fn facts(&self) -> Option<(Which, &NetFacts)> {
        match &self.evidence {
            Evidence::Is(which, facts) if self.run == Run::Running && self.evidence_at.is_some_and(|t| t.elapsed() < FRESH) => Some((*which, facts)),
            _ => None,
        }
    }

    /// The running node answered as itself at the last look, however long ago that was.
    fn found_node(&self) -> bool {
        self.run == Run::Running && matches!(self.evidence, Evidence::Is(..))
    }

    /// The mode the messaging node really runs in: the one Names made it in, or, for a node Names
    /// finds after it was itself started again, the one its key and its RLN tell.
    fn waku_mode(&self, node: MsgNode) -> Option<Mode> {
        if node.made.is_some() {
            return node.made;
        }
        let ours = !self.settings.waku_peer.is_empty() && self.waku.peer.as_deref() == Some(self.settings.waku_peer.as_str());
        match self.waku.rln.as_deref() {
            Some("Disabled") if node.found && ours => Some(Mode::Local),
            Some(_) if node.found && ours => Some(Mode::Share),
            _ if node.found && self.settings.mode == Mode::Off => self.known,
            _ => None,
        }
    }

    /// What a phone may be told now: nothing until the chain node runs in the chosen mode.
    fn ids(&self, node: MsgNode) -> Option<Ids> {
        let mode = self.settings.mode;
        let (which, facts) = self.facts()?;
        if !which.fits(mode) {
            return None;
        }
        let waku = match (&self.waku.peer, self.waku.port) {
            (Some(peer), Some(port)) if node.ready && self.waku_mode(node) == Some(mode) && is_peer_id(peer) => Some((peer.clone(), port)),
            _ => None,
        };
        Some(Ids { node: facts.peer_id.clone(), node_port: facts.port, waku })
    }
}

type Shared = Arc<Mutex<Inner>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Inner> {
    shared.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// See the file's head.
pub struct Mesh {
    shared: Shared,
    world: Arc<dyn World>,
    /// What is announced now, and what keeps it announced.
    announced: Option<(Ids, Box<dyn Send>)>,
    announce_error: Option<(Ids, String)>,
    service_name: String,
}

impl Default for Mesh {
    fn default() -> Self {
        Mesh::new(crate::mesh_world::world())
    }
}

impl Mesh {
    pub fn new(world: Arc<dyn World>) -> Self {
        Mesh { shared: Shared::default(), world, announced: None, announce_error: None, service_name: String::new() }
    }

    fn load(&self, dir: &Path) {
        let mut inner = lock(&self.shared);
        if !inner.loaded {
            inner.loaded = true;
            inner.settings = Settings::load(dir);
            // Basecamp was closed while it was on: it starts again.
            inner.want = inner.settings.mode != Mode::Off;
        }
    }

    pub fn mode(&self, dir: &Path) -> Mode {
        self.load(dir);
        lock(&self.shared).settings.mode
    }

    /// The person's choice. `confirm`: what they said yes to, `disk` (the first start keeps the chain
    /// on this computer) and `stop_node` (a node somebody else started is stopped), comma separated.
    /// `Ok(false)`: not done, `disk` has to be agreed first.
    pub fn set(&mut self, dir: &Path, mode: Mode, confirm: &str) -> Result<bool, String> {
        self.load(dir);
        let agreed = |what: &str| confirm.split(',').any(|word| word.trim() == what);
        if mode != Mode::Off && self.first_start() && !agreed("disk") {
            return Ok(false);
        }
        let settings = Settings::update(dir, |s| s.mode = mode)?;
        let mut inner = lock(&self.shared);
        inner.settings = settings;
        inner.want = mode != Mode::Off;
        inner.may_stop = mode == Mode::Local && agreed("stop_node");
        inner.error = None;
        inner.read_at = None;
        drop(inner);
        if mode == Mode::Off {
            self.announced = None;
            self.announce_error = None;
        }
        Ok(true)
    }

    /// This computer's own Wi-Fi network, for the code; an empty name forgets it.
    pub fn set_wifi(&mut self, dir: &Path, name: &str, pass: &str) -> Result<(), String> {
        self.load(dir);
        let wifi = Wifi::parse(name, pass)?;
        let settings = Settings::update(dir, |s| s.wifi = wifi)?;
        lock(&self.shared).settings = settings;
        Ok(())
    }

    fn first_start(&self) -> bool {
        !self.world.node_root().is_some_and(|root| has_state(&root))
    }

    /// Moves everything on by a step. On the call thread; nothing here waits for another module.
    /// While Off, and with no node of ours left to stop, it asks nobody anything.
    pub fn tick(&mut self, dir: &Path, node: MsgNode) {
        self.load(dir);
        {
            let inner = lock(&self.shared);
            if inner.settings.mode == Mode::Off && inner.ours.is_none() && inner.busy.is_none() {
                return;
            }
        }
        self.tick_waku(dir, node);
        self.tick_chain();
        self.tick_announce(node);
    }

    fn tick_waku(&self, dir: &Path, node: MsgNode) {
        {
            let mut inner = lock(&self.shared);
            let seen = inner.waku_mode(node);
            inner.known = if node.found { seen.or(inner.known) } else { None };
            if !node.ready || inner.settings.mode == Mode::Off {
                inner.waku = WakuFacts::default();
                return;
            }
            // Its own words, once read, are the peer id a phone was (or will be) given.
            if node.made.is_some_and(|m| m != Mode::Off) {
                if let Some(peer) = inner.waku.peer.clone().filter(|p| is_peer_id(p) && *p != inner.settings.waku_peer) {
                    if let Ok(settings) = Settings::update(dir, |s| s.waku_peer = peer) {
                        inner.settings = settings;
                    }
                }
            }
            if inner.waku.at.is_some_and(|t| t.elapsed() < READ_EVERY.1) {
                return;
            }
            inner.waku.at = Some(Instant::now());
        }
        let ask = |method: &'static str, args: Value, take: fn(&mut WakuFacts, Option<Value>)| {
            let shared = Arc::clone(&self.shared);
            peer::ask(
                msg::DELIVERY_MODULE,
                method,
                &args,
                READ_WAIT,
                Box::new(move |answer| {
                    let value = answer.ok().and_then(|v| chain::unwrap(method, v).ok());
                    take(&mut lock(&shared).waku, value);
                }),
            );
        };
        // delivery_module 0.4.2 answers `PeerId`, not `MyPeerId`; 0.4.0 answers both.
        ask("getNodeInfo", json!(["PeerId"]), |waku, value| waku.peer = value.as_ref().and_then(Value::as_str).map(str::to_owned));
        ask("getNodeInfo", json!(["MyBoundPorts"]), |waku, value| waku.port = value.as_ref().and_then(bound_tcp));
        ask("rlnState", json!([]), |waku, value| waku.rln = value.as_ref().and_then(|v| v["state"].as_str()).map(str::to_owned));
    }

    /// A start near its limit goes on while the node Names started answers on its own address: it does
    /// that long before its module takes calls again.
    fn still_starting(&self) {
        let ours = {
            let inner = lock(&self.shared);
            let near = inner.started_at.is_some_and(|t| t.elapsed() >= LONG_START / 2);
            if !near || inner.busy == Some("start") || !inner.starting() || inner.looking || inner.evidence_at.is_some_and(|t| t.elapsed() < READ_EVERY.0) {
                return;
            }
            inner.ours
        };
        let Some(config) = self.configs().into_iter().find(|config| Some(config.which) == ours) else { return };
        lock(&self.shared).looking = true;
        let (shared, world) = (Arc::clone(&self.shared), Arc::clone(&self.world));
        self.world.aside(Box::new(move || {
            let up = world.node_get(&config.api, "/network/info").as_ref().and_then(net_facts).is_some_and(|facts| facts.port == config.port);
            let mut inner = lock(&shared);
            inner.looking = false;
            inner.evidence_at = Some(Instant::now());
            if up && inner.run == Run::Unknown && inner.ours == ours {
                inner.started_at = Some(Instant::now());
            }
        }));
    }

    fn tick_chain(&self) {
        self.still_starting();
        if peer::presence(chain::MODULE) == Presence::Down {
            let mut inner = lock(&self.shared);
            if inner.starting() {
                return;
            }
            // A node catching up on blocks can be too busy to take a call, which looks the same as a
            // module that is gone (seen live 2026-12-26). Its own address tells: while it answers there
            // as this node, what is known of it stands, the code included.
            if inner.found_node() && inner.missed < GONE_AFTER {
                drop(inner);
                self.look(true);
                return;
            }
            inner.forget_node();
            // What was said of a node before the gap needn't hold after it.
            inner.error = None;
            inner.reached = false;
            inner.ours = None;
            inner.id_asked = false;
            return;
        }
        lock(&self.shared).missed = 0;
        self.read_node();
        self.look(false);
        self.act();
    }

    /// Asks whether the node runs.
    fn read_node(&self) {
        let reached = {
            let mut inner = lock(&self.shared);
            let every = if inner.settled() { READ_EVERY.1 } else { READ_EVERY.0 };
            if inner.busy.is_some() || inner.read_at.is_some_and(|t| t.elapsed() < every) {
                return;
            }
            inner.busy = Some("read");
            inner.reached
        };
        let shared = Arc::clone(&self.shared);
        let sending = Instant::now();
        let done: peer::Done = Box::new(move |answer| {
            let answer = answer.map(|v| chain::unwrap("get_network_info", v));
            let mut inner = lock(&shared);
            inner.busy = None;
            inner.read_at = Some(Instant::now());
            let run = match answer {
                Ok(Ok(_)) => Run::Running,
                Ok(Err(why)) | Err(Failure::Refused(why)) if why.to_ascii_lowercase().contains("running") => Run::Stopped,
                // No answer (busy starting, replaying): what was known stands.
                _ => return,
            };
            inner.reached = true;
            // Started since, in the Blockchain app: what was said about it having stopped is over.
            if run == Run::Running && inner.run == Run::Stopped {
                inner.error = None;
            }
            // Up at last, after a long replay: its address has the grace from now.
            if run == Run::Running && inner.run != Run::Running && inner.ours.is_some() {
                inner.started_at = Some(Instant::now());
            }
            if run == Run::Stopped {
                inner.evidence = Evidence::None;
                inner.evidence_at = None;
                inner.phones = None;
                if inner.ours.take().is_some() && inner.settings.mode != Mode::Off {
                    let why = if inner.started_at.is_some_and(|t| t.elapsed() < START_GRACE) {
                        "The Logos Blockchain node stopped right after it started. Another program may be using its port."
                    } else {
                        "The Logos Blockchain node stopped."
                    };
                    inner.failed(why.to_owned());
                }
            }
            inner.run = run;
        });
        if reached {
            peer::ask(chain::MODULE, "get_network_info", &json!([]), READ_WAIT, done);
        } else {
            peer::ask_unheld(chain::MODULE, "get_network_info", &json!([]), FIRST_ASK, done);
        }
        if sending.elapsed() >= SLOW_ASK && !cfg!(test) {
            peer::hold(chain::MODULE);
        }
    }

    /// Asks for the node's peer id. The keystore is the folder's, so every config there gives the same.
    fn ask_id(&self, config: &Path) {
        lock(&self.shared).busy = Some("id");
        let shared = Arc::clone(&self.shared);
        peer::ask(
            chain::MODULE,
            "get_peer_id",
            &json!([config.to_string_lossy()]),
            READ_WAIT,
            Box::new(move |answer| {
                // Too busy to answer (catching up on blocks) isn't a no: it is asked again.
                let silent = answer.as_ref().is_err_and(|why| !matches!(why, Failure::Refused(_)));
                let id = answer.ok().and_then(|v| chain::unwrap("get_peer_id", v).ok()).and_then(|v| v.as_str().filter(|id| is_peer_id(id)).map(str::to_owned));
                let mut inner = lock(&shared);
                inner.busy = None;
                if id.is_none() {
                    if !silent {
                        inner.evidence = Evidence::Nothing;
                    }
                    inner.evidence_at = Some(Instant::now());
                }
                inner.peer_id = id;
            }),
        );
    }

    /// Finds which config the running node has: the one whose HTTP address answers with this node's
    /// peer id and that config's port. Local only is claimed on nothing less. `down`: the module takes
    /// no calls just now, so a look that finds nothing only counts towards the node being gone.
    fn look(&self, down: bool) {
        {
            let inner = lock(&self.shared);
            let every = if inner.settled() && !down { READ_EVERY.1 } else { READ_EVERY.0 };
            if inner.run != Run::Running || inner.looking || inner.busy.is_some() || inner.evidence_at.is_some_and(|t| t.elapsed() < every) {
                return;
            }
        }
        let configs = self.configs();
        let mut inner = lock(&self.shared);
        let Some(first) = configs.first() else {
            inner.evidence = Evidence::Nothing;
            inner.evidence_at = Some(Instant::now());
            return;
        };
        let Some(peer_id) = inner.peer_id.clone() else {
            let path = first.path.clone();
            drop(inner);
            self.ask_id(&path);
            return;
        };
        inner.looking = true;
        let ours = inner.ours;
        let waku_port = inner.waku.port;
        drop(inner);
        let (shared, world) = (Arc::clone(&self.shared), Arc::clone(&self.world));
        self.world.aside(Box::new(move || {
            let mut found = Evidence::Nothing;
            let mut another = false;
            for config in &configs {
                let Some(mut facts) = world.node_get(&config.api, "/network/info").as_ref().and_then(net_facts) else { continue };
                another |= facts.peer_id != peer_id;
                if facts.peer_id == peer_id && facts.port == config.port {
                    let chain = world.node_get(&config.api, "/cryptarchia/info");
                    facts.serving = chain.is_some_and(|c| c["cryptarchia_info"]["state"] == "Online");
                    // Two files can give the same address: the one Names started it with, if it is among them.
                    let is_ours = ours == Some(config.which);
                    if is_ours || found == Evidence::Nothing {
                        found = Evidence::Is(config.which, facts);
                    }
                    if is_ours {
                        break;
                    }
                }
            }
            let own: Vec<Ipv4Addr> = world.ifaces().iter().map(|iface| iface.ip).collect();
            let phones = waku_port.map(|port| nearby_connections(&world.connections(), port, &own).len());
            let mut inner = lock(&shared);
            inner.looking = false;
            // Another peer id than the one kept: the keystore may have changed since, so it is asked anew.
            if another && found == Evidence::Nothing && !down {
                inner.peer_id = None;
            }
            if down && inner.run == Run::Running {
                if found == Evidence::Nothing {
                    inner.missed = inner.missed.saturating_add(1);
                    inner.evidence_at = Some(Instant::now());
                    return;
                }
                inner.missed = 0;
            }
            if inner.run == Run::Running {
                // Its own file: a node Names started, also when Names itself was started again since.
                // The app's file while ours is another: somebody stopped ours and started that. Not ours to stop.
                match found {
                    Evidence::Is(which @ (Which::Local | Which::ShareFile), _) => inner.ours = Some(which),
                    Evidence::Is(Which::Online, _) if inner.ours != Some(Which::Online) => inner.ours = None,
                    _ => {}
                }
                inner.evidence = found;
                inner.evidence_at = Some(Instant::now());
                inner.phones = phones;
            }
        }));
    }

    /// The configs there are, the online ones first: one that can't be told from the local one is
    /// never taken for it.
    fn configs(&self) -> Vec<ConfigFile> {
        let Some(root) = self.world.node_root() else { return Vec::new() };
        let Ok(Some(dir)) = node_dir(&root) else { return Vec::new() };
        [Which::Online, Which::ShareFile, Which::Local].into_iter().filter_map(|which| ConfigFile::read(&dir, which)).collect()
    }

    /// The next thing to do to the node, if anything.
    fn act(&self) {
        enum Next {
            Stop,
            Start(Mode),
        }
        let next = {
            let mut inner = lock(&self.shared);
            if inner.busy.is_some() {
                return;
            }
            let mode = inner.settings.mode;
            match (mode, inner.run) {
                (_, Run::Unknown) => return,
                (Mode::Off, Run::Stopped) => {
                    inner.ours = None;
                    return;
                }
                (Mode::Off, Run::Running) if inner.ours.is_some() => Next::Stop,
                (Mode::Off, Run::Running) => return,
                (_, Run::Stopped) if inner.want => {
                    if inner.stopped_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) && !cfg!(test) {
                        return;
                    }
                    Next::Start(mode)
                }
                (_, Run::Stopped) => return,
                (_, Run::Running) => match inner.evidence.clone() {
                    Evidence::None => return,
                    Evidence::Is(which, _) if which.fits(mode) => {
                        inner.want = false;
                        inner.may_stop = false;
                        return;
                    }
                    // Ours, just started: its address isn't up yet.
                    Evidence::Nothing if inner.ours.is_some_and(|w| w.fits(mode)) => return,
                    Evidence::Nothing if mode == Mode::Share && inner.ours.is_none() => {
                        inner.want = false;
                        return;
                    }
                    // Local's file is only ever Names' own, so stopping it needs no asking.
                    Evidence::Is(Which::Local, _) if inner.want => Next::Stop,
                    _ if inner.want && (inner.ours.is_some() || inner.may_stop) => Next::Stop,
                    _ => return,
                },
            }
        };
        match next {
            Next::Stop => self.stop_node(),
            Next::Start(mode) => self.start(mode),
        }
    }

    fn stop_node(&self) {
        lock(&self.shared).busy = Some("stop");
        let shared = Arc::clone(&self.shared);
        peer::ask(
            chain::MODULE,
            "stop",
            &json!([]),
            START_WAIT,
            Box::new(move |answer| {
                crate::node::forget();
                let mut inner = lock(&shared);
                inner.busy = None;
                match answer.map(|v| chain::unwrap("stop", v)) {
                    // "Not running" is as good.
                    Ok(_) | Err(Failure::Refused(_)) => {
                        inner.ours = None;
                        inner.may_stop = false;
                        inner.stopped_at = Some(Instant::now());
                        inner.forget_node();
                    }
                    Err(_) => inner.read_at = None,
                }
            }),
        );
    }

    /// Starts the node for `mode`, making Names' own config file first when it is needed.
    fn start(&self, mode: Mode) {
        match self.prepare(mode) {
            // Its peer id first: once started, the module can be too busy to tell it for an hour.
            Ok(Some(config)) if { let mut inner = lock(&self.shared); inner.peer_id.is_none() && !std::mem::replace(&mut inner.id_asked, true) } => self.ask_id(&config.path),
            Ok(Some(config)) => self.start_node(&config),
            Ok(None) => {}
            Err(why) => lock(&self.shared).failed(why),
        }
    }

    /// The config to start with. `Ok(None)`: one is being made, or a port is still being let go.
    fn prepare(&self, mode: Mode) -> Result<Option<ConfigFile>, String> {
        let root = self.world.node_root().ok_or("Names couldn't find where Basecamp keeps the Logos Blockchain node's files.")?;
        let dir = node_dir(&root)?;
        let read = |which| dir.as_deref().and_then(|dir| ConfigFile::read(dir, which));
        if let Some(dir) = &dir {
            // Without it `generate_user_config` would make new keys.
            if !dir.join(KEYSTORE).is_file() {
                return Err("Names couldn't find the Logos Blockchain node's keystore beside its settings, so it changes nothing there. Start the node in the Blockchain app, then choose Share my network.".to_owned());
            }
        }
        let online = read(Which::Online);
        let which = match mode {
            Mode::Local => Which::Local,
            _ if online.is_some() => Which::Online,
            _ => Which::ShareFile,
        };
        let taken = |c: &ConfigFile| !self.world.udp_free(c.port) || !c.api.rsplit(':').next().and_then(|p| p.parse().ok()).is_some_and(|p| self.world.tcp_free(p));
        if let Some(config) = if which == Which::Online { online.clone() } else { read(which) } {
            if which == Which::Local && std::fs::read_to_string(&config.path).map_or(true, |text| names_a_peer(&text)) {
                return Err(format!("{LOCAL_CONFIG} names a node on the internet, so it wasn't started as local only. Move that file away and try again: Names makes a new one."));
            }
            if !taken(&config) {
                return Ok(Some(config));
            }
            if lock(&self.shared).stopped_at.is_some_and(|t| t.elapsed() < PORT_GRACE) {
                return Ok(None);
            }
            if which == Which::Online {
                return Err(format!(
                    "Port {} or {}, which your Logos Blockchain node uses, is taken by another program (perhaps a second Basecamp). Close it, or change the port in the Blockchain app, then try again.",
                    config.port,
                    config.api.rsplit(':').next().unwrap_or_default()
                ));
            }
            // Names' own file, by its exact name: made again with free ports.
            std::fs::remove_file(&config.path).map_err(|e| format!("{} couldn't be replaced ({e})", which.file()))?;
        }
        let state = online.as_ref().and_then(|c| std::fs::read_to_string(&c.path).ok()).and_then(|text| yaml_at(&text, &["state", "base_folder"]));
        self.make(which, online.as_ref(), state)?;
        Ok(None)
    }

    /// Asks `blockchain_module` to write Names' own config file `which`, with ports no other of the
    /// node's configs has.
    fn make(&self, which: Which, online: Option<&ConfigFile>, state: Option<String>) -> Result<(), String> {
        let (from, peers): (_, &[&str]) = match which {
            Which::Local => (LOCAL_PORTS, &[]),
            Which::ShareFile => (SHARE_PORTS, &CHAIN_ENTRY),
            Which::Online => return Err("the Blockchain app's own settings are never written".to_owned()),
        };
        let others: Vec<u16> = online.into_iter().flat_map(|c| [Some(c.port), c.api.rsplit(':').next().and_then(|p| p.parse().ok())]).flatten().collect();
        let udp = |from: u16| free_port(from, from, |p| !others.contains(&p) && self.world.udp_free(p));
        let (Some(net), Some(blend), Some(api)) = (udp(from.0), udp(from.1), free_port(from.2, from.2, |p| !others.contains(&p) && self.world.tcp_free(p))) else {
            return Err("No free port for the Logos Blockchain node was found.".to_owned());
        };
        let mut args = json!({
            "use_persistence_paths": true, "output": which.file(), "initial_peers": peers,
            "net_port": net, "blend_port": blend, "http_addr": format!("127.0.0.1:{api}"),
        });
        if let Some(state) = state {
            args["state_path"] = Value::from(state);
        }
        lock(&self.shared).busy = Some("make");
        let shared = Arc::clone(&self.shared);
        peer::ask(
            chain::MODULE,
            "generate_user_config",
            &json!([args.to_string()]),
            READ_WAIT,
            Box::new(move |answer| {
                let mut inner = lock(&shared);
                inner.busy = None;
                let made = match answer {
                    Ok(v) => chain::unwrap("generate_user_config", v),
                    Err(Failure::Refused(why)) => Err(why),
                    Err(_) => Err("no answer".to_owned()),
                };
                // The next step reads the file it made, and starts it.
                if let Err(why) = made {
                    inner.failed(format!("The Logos Blockchain module couldn't make its settings: {}", text::clean_remote(&why, 200)));
                }
            }),
        );
        Ok(())
    }

    fn start_node(&self, config: &ConfigFile) {
        {
            let mut inner = lock(&self.shared);
            inner.busy = Some("start");
            inner.id_asked = false;
            inner.started_at = Some(Instant::now());
        }
        let (shared, which) = (Arc::clone(&self.shared), config.which);
        peer::ask(
            chain::MODULE,
            "start",
            &json!([config.path.to_string_lossy(), ""]),
            START_WAIT,
            Box::new(move |answer| {
                crate::node::forget();
                let mut inner = lock(&shared);
                inner.busy = None;
                inner.forget_node();
                match answer.map(|v| chain::unwrap("start", v)) {
                    Ok(Ok(_)) => {
                        inner.ours = Some(which);
                        inner.started_at = Some(Instant::now());
                    }
                    // Started by somebody else a moment ago: the next read tells which.
                    Ok(Err(why)) | Err(Failure::Refused(why)) if why.contains("already running") => {}
                    Ok(Err(why)) | Err(Failure::Refused(why)) => inner.failed(format!("The Logos Blockchain node didn't start: {}", text::clean_remote(&why, 200))),
                    // Still replaying the chain's stored blocks, which can take longer than the wait. It is the
                    // node Names started all the same (another one refuses at once): Off has to stop it.
                    Err(Failure::NoAnswer(_)) => inner.ours = Some(which),
                    // Never sent: nothing of ours runs.
                    Err(_) => {}
                }
            }),
        );
    }

    fn tick_announce(&mut self, node: MsgNode) {
        let ids = lock(&self.shared).ids(node);
        match ids {
            None => {
                self.announced = None;
                self.announce_error = None;
            }
            Some(ids) => {
                if self.announced.as_ref().is_some_and(|(now, _)| *now == ids) || self.announce_error.as_ref().is_some_and(|(now, _)| *now == ids) {
                    return;
                }
                self.announced = None;
                if self.service_name.is_empty() {
                    // Random, as the phone's: it says nothing of who this is.
                    self.service_name = format!("lm-{}", random_hex::<6>().unwrap_or_default());
                }
                match self.world.announce(&self.service_name, ids.node_port, &txt(&ids)) {
                    Ok(kept) => {
                        self.announce_error = None;
                        self.announced = Some((ids, kept));
                    }
                    Err(why) => self.announce_error = Some((ids, why)),
                }
            }
        }
    }

    /// `mesh_qr`'s answer: the code, and whether messages are in it.
    pub fn qr(&self, node: MsgNode) -> Result<Value, String> {
        let (ids, wifi) = {
            let inner = lock(&self.shared);
            (inner.ids(node).ok_or("No code yet: the Logos Blockchain node isn't running in the mode you chose.")?, inner.settings.wifi.clone())
        };
        let ifaces = self.world.ifaces();
        // Only while that network is there: a phone can't join one that is off.
        let own = if wifi.name.is_empty() { Vec::new() } else { own_wifi_addresses(&ifaces) };
        let code = match own.is_empty() {
            true => qr_payload(&ids, &nearby_addresses(&ifaces), &self.world.computer_name(), None)?,
            false => qr_payload(&ids, &own, &self.world.computer_name(), Some(&wifi))?,
        };
        Ok(json!({ "qr": code, "messages": ids.waku.is_some(), "wifi": !own.is_empty() }))
    }

    /// `mesh_status`'s answer. States, not sentences: the app words them.
    pub fn status(&self, node: MsgNode, presence: (Presence, Presence)) -> Value {
        let inner = lock(&self.shared);
        let mode = inner.settings.mode;
        let on = mode != Mode::Off;
        let facts = inner.facts();
        let runs = facts.map(|(which, _)| if which == Which::Local { "local" } else { "online" });
        let fits = facts.is_some_and(|(which, _)| which.fits(mode));
        let chain_state = if !on {
            match inner.ours.is_some() || inner.busy == Some("stop") {
                true => "stopping",
                false => "off",
            }
        } else if presence.0 == Presence::Down && !inner.starting() && !inner.found_node() {
            "no_module"
        } else if inner.error.is_some() {
            "failed"
        } else if inner.busy == Some("stop") {
            "stopping"
        } else if fits {
            "running"
        } else if presence.0 == Presence::Down && facts.is_none() && inner.found_node() {
            "reading"
        } else {
            match inner.run {
                Run::Unknown if inner.starting() => "starting",
                Run::Unknown => "reading",
                Run::Stopped if inner.want => "starting",
                Run::Stopped => "stopped",
                Run::Running => match &inner.evidence {
                    Evidence::None => "reading",
                    _ if inner.ours.is_some_and(|w| w.fits(mode)) => {
                        if inner.started_at.is_some_and(|t| t.elapsed() < START_GRACE) { "starting" } else { "unreadable" }
                    }
                    Evidence::Nothing if mode == Mode::Share => "unreadable",
                    _ if inner.want && (inner.may_stop || inner.ours.is_some()) => "stopping",
                    _ => "needs_stop",
                },
            }
        };
        let waku_runs = inner.waku_mode(node);
        let messages_state = if presence.1 == Presence::Down {
            if on { "no_module" } else { "off" }
        } else if !on {
            // Off, but the node made for phones runs until Basecamp closes.
            if waku_runs.is_some_and(|m| m != Mode::Off) { "until_reopen" } else { "off" }
        } else if waku_runs == Some(mode) {
            match inner.waku.port {
                Some(_) => "running",
                None => "starting",
            }
        } else if node.made.is_some() || (node.found && inner.waku.rln.is_some()) {
            "reopen"
        } else {
            "starting"
        };
        // Share's chain peers are mostly the internet's, so only messaging tells phones apart there.
        let by_messages = inner.phones.filter(|_| messages_state == "running");
        let by_chain = facts.filter(|(which, _)| *which == Which::Local && mode == Mode::Local).map(|(_, f)| f.peers.len());
        let phones = if chain_state == "running" { by_messages.into_iter().chain(by_chain).max() } else { None };
        let lan = !on || !nearby_addresses(&self.world.ifaces()).is_empty();
        json!({
            "mode": mode.word(),
            "chain": {
                "state": chain_state, "runs": runs, "error": inner.error,
                "port": facts.map(|(_, f)| f.port), "peers": facts.map(|(_, f)| f.peers.len()),
                "serving": facts.is_some_and(|(_, f)| f.serving),
            },
            "messages": {
                "state": messages_state,
                "runs": if node.found && node.made.is_none() && waku_runs.is_none() { Value::from("other") } else { waku_runs.map_or(Value::Null, |m| Value::from(m.word())) },
                "port": inner.waku.port,
            },
            "phones": phones,
            "network": lan,
            // Never the password.
            "wifi": { "name": inner.settings.wifi.name, "on": on && !own_wifi_addresses(&self.world.ifaces()).is_empty() },
            "qr": lan && inner.ids(node).is_some(),
            "announced": self.announced.is_some(),
            "first_start": self.first_start(),
        })
    }
}

/// `MyBoundPorts`: `{"tcp":60711,…}`, as an object or its text. 0 is a node that isn't listening.
fn bound_tcp(value: &Value) -> Option<u16> {
    let parsed = match value.as_str() {
        Some(text) => serde_json::from_str::<Map<String, Value>>(text).ok()?,
        None => value.as_object()?.clone(),
    };
    parsed.get("tcp")?.as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_world::stand_in::{self, TestWorld};
    use crate::msg::{test_stand_in as delivery, Messenger, DELIVERY_NODE_CFG};
    use std::collections::HashMap;

    /// A strict reader with MeshQr.kt's decode rules (Android 0.9.58, v1), line by line: what it
    /// refuses, the phone refuses.
    mod mesh_qr_kt {
        use serde_json::Value;

        #[derive(Debug, PartialEq)]
        pub struct Payload {
            pub node: String,
            pub waku: Option<String>,
            pub node_addrs: Vec<String>,
            pub waku_addrs: Vec<String>,
            pub dev: Option<String>,
            pub wifi: Option<(String, String)>,
        }

        pub fn decode(raw: &str) -> Result<Payload, String> {
            if raw.is_empty() {
                return Err("Pairing code is empty.".into());
            }
            if raw.len() > 2048 {
                return Err("Pairing code is too large.".into());
            }
            let trimmed = raw.trim();
            if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
                return Err("Not a pairing QR code.".into());
            }
            let value: Value = serde_json::from_str(trimmed).map_err(|_| "Pairing code is not valid JSON.")?;
            let obj = value.as_object().unwrap();
            if let Some(k) = obj.keys().find(|k| !["v", "node", "waku", "addrs", "wifi", "name", "dev"].contains(&k.as_str())) {
                return Err(format!("Pairing code has an unknown field: {k}."));
            }
            match obj.get("v").and_then(Value::as_i64) {
                Some(1) => {}
                Some(v) => return Err(format!("Unsupported pairing code version ({v}).")),
                None => return Err("Pairing code is missing a valid version.".into()),
            }
            let node = obj.get("node").and_then(Value::as_str).ok_or("Pairing code is missing the blockchain peer id.")?;
            if !(base58_id(node) || cidv1_id(node)) {
                return Err("Blockchain peer id has an invalid format.".into());
            }
            let waku = match obj.get("waku") {
                None => None,
                Some(w) => {
                    let w = w.as_str().ok_or("Messaging peer id must be a string.")?;
                    if !base58_id(w) {
                        return Err("Messaging peer id has an invalid format.".into());
                    }
                    Some(w.to_owned())
                }
            };
            let addrs = obj.get("addrs").and_then(Value::as_object).ok_or("Pairing code is missing addresses.")?;
            if let Some(k) = addrs.keys().find(|k| !["node", "waku"].contains(&k.as_str())) {
                return Err(format!("Addresses contain an unknown field: {k}."));
            }
            let node_addrs = list(addrs.get("node"), true).ok_or("Node addresses are missing or invalid.")?;
            let waku_addrs = if addrs.contains_key("waku") { list(addrs.get("waku"), false).ok_or("Messaging addresses are invalid.")? } else { Vec::new() };
            // This computer never sends this one.
            if obj.contains_key("name") {
                return Err("not from a computer".into());
            }
            let wifi = match obj.get("wifi") {
                None => None,
                Some(w) => {
                    let w = w.as_object().ok_or("Wi-Fi details must be an object.")?;
                    if let Some(k) = w.keys().find(|k| !["ssid", "pass"].contains(&k.as_str())) {
                        return Err(format!("Wi-Fi details have an unknown field: {k}."));
                    }
                    let ssid = w.get("ssid").and_then(Value::as_str).ok_or("Wi-Fi name is missing.")?;
                    let pass = w.get("pass").and_then(Value::as_str).ok_or("Wi-Fi password is missing.")?;
                    if ssid.is_empty() || ssid.len() > 32 || ssid.chars().any(char::is_control) {
                        return Err("Wi-Fi name is invalid.".into());
                    }
                    if !(8..=63).contains(&pass.encode_utf16().count()) || !pass.chars().all(|c| (' '..='~').contains(&c)) {
                        return Err("Wi-Fi password is invalid.".into());
                    }
                    Some((ssid.to_owned(), pass.to_owned()))
                }
            };
            let dev = match obj.get("dev") {
                None => None,
                Some(d) => {
                    let d = d.as_str().ok_or("Device name must be a string.")?;
                    let units = d.encode_utf16().count();
                    let ok = (1..=40).contains(&units) && d.trim() == d && d.chars().all(|c| c.is_alphanumeric() || " -_.()+".contains(c)) && d.chars().any(char::is_alphanumeric);
                    if !ok {
                        return Err("Device name has an invalid format.".into());
                    }
                    Some(d.to_owned())
                }
            };
            Ok(Payload { node: node.to_owned(), waku, node_addrs, waku_addrs, dev, wifi })
        }

        fn base58_id(id: &str) -> bool {
            let rest = ["12D3KooW", "16Uiu2H", "Qm"].iter().find_map(|start| id.strip_prefix(start));
            (32..=128).contains(&id.len())
                && rest.is_some_and(|r| (30..=120).contains(&r.len()) && r.chars().all(|c| "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz".contains(c)))
        }

        fn cidv1_id(id: &str) -> bool {
            let rest = ["bafz", "k51"].iter().find_map(|start| id.strip_prefix(start));
            (32..=128).contains(&id.len()) && rest.is_some_and(|r| (32..=120).contains(&r.len()) && r.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()))
        }

        fn list(raw: Option<&Value>, required: bool) -> Option<Vec<String>> {
            let arr = raw?.as_array()?;
            if arr.len() > 8 || (required && arr.is_empty()) {
                return None;
            }
            arr.iter().map(|a| a.as_str().filter(|a| multiaddr(a)).map(str::to_owned)).collect()
        }

        pub fn multiaddr(addr: &str) -> bool {
            if !(4..=256).contains(&addr.len()) || !addr.starts_with('/') || addr.ends_with('/') || addr.chars().any(|c| c.is_whitespace() || c.is_control() || "\"\\,".contains(c)) {
                return false;
            }
            let parts: Vec<&str> = addr[1..].split('/').collect();
            if parts.len() < 2 || parts.iter().any(|p| p.is_empty() || *p == "..") {
                return false;
            }
            if parts[0] != "ip4" || !private(parts[1]) {
                return false;
            }
            let (mut i, mut transport) = (2, false);
            while i < parts.len() {
                let proto = parts[i];
                i += 1;
                match proto {
                    "tcp" | "udp" => {
                        if !parts.get(i).and_then(|p| p.parse::<i32>().ok()).is_some_and(|p| (1..=65535).contains(&p)) {
                            return false;
                        }
                        i += 1;
                        transport = true;
                    }
                    "p2p" | "ipfs" => {
                        if !parts.get(i).is_some_and(|p| base58_id(p) || cidv1_id(p)) {
                            return false;
                        }
                        i += 1;
                    }
                    "quic" | "quic-v1" | "ws" | "wss" | "tls" | "noise" | "yamux" => {}
                    _ => return false,
                }
            }
            transport
        }

        fn private(ip: &str) -> bool {
            let parts: Vec<&str> = ip.split('.').collect();
            let nums: Vec<i32> = parts.iter().filter(|p| !p.is_empty() && p.len() <= 3 && !(p.len() > 1 && p.starts_with('0')) && p.chars().all(|c| c.is_ascii_digit())).filter_map(|p| p.parse().ok()).collect();
            parts.len() == 4 && nums.len() == 4 && nums.iter().all(|n| *n <= 255)
                && (nums[0] == 10 || (nums[0] == 172 && (16..=31).contains(&nums[1])) || (nums[0] == 192 && nums[1] == 168) || (nums[0] == 169 && nums[1] == 254))
        }
    }

    const NODE_ID: &str = "12D3KooWSSy1A4PRF4f2VSyJnr4zxm32hjgVjT16ghTJBiJCtytK";
    const WAKU_ID: &str = "16Uiu2HAmDeARaCYu83oD6H4WZSSzt4Qb3iNjD2N8uL6VEFxqPzeT";
    const KEY: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    /// The Blockchain app's config, as blockchain_module 0.4.4 writes it (ports changed).
    const ONLINE_YAML: &str = "version: 0.4.4\nnetwork:\n  backend:\n    swarm:\n      port: 3711\n    initial_peers:\n    - /ip4/65.109.51.37/udp/3000/quic-v1/p2p/12D3KooWFrouXfmrR4nsLMtE7wu15DoMJ6VtoUtHinREZCvbWHar\nblend:\n  core:\n    backend:\n      listening_address: /ip4/0.0.0.0/udp/3712/quic-v1\napi:\n  backend:\n    listen_address: 127.0.0.1:18711\nstate:\n  base_folder: STATE\n";

    fn iface(name: &str, ip: [u8; 4]) -> Iface {
        Iface { name: name.to_owned(), ip: Ipv4Addr::from(ip), up: true, loopback: false, point_to_point: false }
    }

    /// `blockchain_module` as 0.4.4 behaves (tried on the Mini, 2026-12-26).
    #[derive(Default)]
    struct Node {
        dir: PathBuf,
        /// The config it runs with.
        running: Option<PathBuf>,
        /// A `start` that finds its port taken answers well, and the node is gone right after.
        dies: bool,
        /// `start` outlasts the wait for its answer (a long replay), and the node runs in the end.
        slow: bool,
        /// Once it runs, it is too busy to tell its peer id.
        busy: bool,
        calls: Vec<String>,
        started: Vec<String>,
    }

    struct Bench {
        config: PathBuf,
        node: Arc<Mutex<Node>>,
        world: TestWorld,
        msg: Messenger,
        mesh: Mesh,
    }

    impl Drop for Bench {
        fn drop(&mut self) {
            crate::node::NODE.with(|n| *n.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(self.config.parent().unwrap());
        }
    }

    impl Bench {
        /// `online`: the Blockchain app was set up here before, and has a chain.
        fn new(tag: &str, online: bool) -> Self {
            let base = std::env::temp_dir().join(format!("names-mesh-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let (config, root) = (base.join("config"), base.join("data/blockchain_module"));
            let dir = root.join("84156c14d2d2");
            std::fs::create_dir_all(&config).unwrap();
            std::fs::create_dir_all(&dir).unwrap();
            if online {
                std::fs::create_dir_all(dir.join("state/db-v2")).unwrap();
                std::fs::write(dir.join(ONLINE_CONFIG), ONLINE_YAML.replace("STATE", &dir.join("state").to_string_lossy())).unwrap();
                std::fs::write(dir.join(KEYSTORE), "secret_keys: {}\n").unwrap();
            }
            let world = stand_in::this();
            world.with(|s| {
                *s = stand_in::State::default();
                s.root = Some(root);
                s.ifaces = vec![iface("en0", [192, 168, 1, 56])];
            });
            delivery::reset(false);
            let node = Arc::new(Mutex::new(Node { dir, ..Node::default() }));
            let (theirs, web) = (Arc::clone(&node), world.clone());
            crate::node::NODE.with(|n| {
                *n.borrow_mut() = Some(Box::new(move |method, args| {
                    let mut node = theirs.lock().unwrap();
                    if method == "get_peer_id" && node.busy && node.running.is_some() {
                        return Err(Failure::NoAnswer("timed out".to_owned()));
                    }
                    let answer = node.answer(method, args, &web);
                    if method == "start" && node.slow {
                        return Err(Failure::NoAnswer("timed out".to_owned()));
                    }
                    Ok(answer)
                }));
            });
            Bench { config, node, world, msg: Messenger::new(), mesh: Mesh::new(stand_in::world()) }
        }

        /// What `Names::mesh_tick` does.
        fn tick(&mut self) {
            if self.mesh.mode(&self.config) != Mode::Off {
                self.msg.pump(&self.config);
            }
            self.mesh.tick(&self.config, self.msg.mesh_node());
        }

        fn status(&mut self) -> Value {
            for _ in 0..14 {
                self.tick();
            }
            self.shown()
        }

        fn shown(&self) -> Value {
            self.mesh.status(self.msg.mesh_node(), (peer::presence(chain::MODULE), peer::presence(msg::DELIVERY_MODULE)))
        }

        fn set(&mut self, mode: Mode, confirm: &str) -> Value {
            if mode != Mode::Off {
                self.msg.ensure_identity(&self.config).unwrap();
            }
            if self.mesh.set(&self.config, mode, confirm).unwrap() {
                self.msg.set_mesh(mode);
            }
            self.status()
        }

        /// Basecamp was closed and opened: the modules and Names start again, the files stay.
        fn reopen(&mut self) {
            self.node.lock().unwrap().running = None;
            delivery::reset(false);
            self.msg = Messenger::new();
            self.mesh = Mesh::new(stand_in::world());
            self.world.with(|s| s.http.clear());
        }

        fn dir(&self) -> PathBuf {
            self.node.lock().unwrap().dir.clone()
        }

        fn started(&self) -> Vec<String> {
            self.node.lock().unwrap().started.clone()
        }

        fn calls(&self, method: &str) -> usize {
            self.node.lock().unwrap().calls.iter().filter(|c| *c == method).count()
        }

        fn qr(&self) -> Result<mesh_qr_kt::Payload, String> {
            let answer = self.mesh.qr(self.msg.mesh_node())?;
            let read = mesh_qr_kt::decode(answer["qr"].as_str().unwrap()).expect("the phone takes every code made");
            assert_eq!(answer["messages"].as_bool().unwrap(), read.waku.is_some());
            Ok(read)
        }
    }

    impl Node {
        fn answer(&mut self, method: &str, args: &Value, world: &TestWorld) -> Value {
            self.calls.push(method.to_owned());
            let ok = |value: Value| json!({ "success": true, "value": value, "error": null });
            let no = |why: &str| json!({ "success": false, "value": null, "error": why });
            match method {
                "get_network_info" if self.running.is_none() => no("The node is not running."),
                "get_network_info" if self.dies => {
                    self.running = None;
                    no("The node is no longer running, most likely because one of its services panicked. Call `shutdown_node` to learn why and to release it.")
                }
                "get_network_info" => ok(json!("{\"n_connections\":0,\"n_discovered_peers\":0,\"n_peers\":0,\"n_pending_connections\":0}")),
                "get_peer_id" => ok(json!(NODE_ID)),
                "stop" => {
                    if self.running.take().is_none() {
                        return no("The node is not running.");
                    }
                    world.with(|s| s.http.clear());
                    ok(Value::Null)
                }
                "start" => {
                    if self.running.is_some() {
                        return no("The node is already running.");
                    }
                    self.run(Path::new(args[0].as_str().unwrap()), world);
                    ok(Value::Null)
                }
                "generate_user_config" => {
                    let args: Value = serde_json::from_str(args[0].as_str().unwrap()).unwrap();
                    assert_eq!(args["use_persistence_paths"], true);
                    let path = self.dir.join(args["output"].as_str().unwrap());
                    if path.exists() {
                        return no("Error generating config: User configuration file exists. Use `--overwrite` to replace it.");
                    }
                    let mut text = format!("version: 0.4.4\nnetwork:\n  backend:\n    swarm:\n      port: {}\n", args["net_port"]);
                    let peers = args["initial_peers"].as_array().unwrap();
                    if !peers.is_empty() {
                        text += "    initial_peers:\n";
                        peers.iter().for_each(|p| text += &format!("    - {}\n", p.as_str().unwrap()));
                    }
                    text += &format!("api:\n  backend:\n    listen_address: {}\n", args["http_addr"].as_str().unwrap());
                    std::fs::write(&path, text).unwrap();
                    if !self.dir.join(KEYSTORE).exists() {
                        std::fs::write(self.dir.join(KEYSTORE), "secret_keys: {}\n").unwrap();
                    }
                    ok(json!(path.to_string_lossy()))
                }
                other => panic!("mesh_share asked blockchain_module for {other}"),
            }
        }

        fn run(&mut self, path: &Path, world: &TestWorld) {
            let text = std::fs::read_to_string(path).unwrap();
            let (port, api) = (yaml_at(&text, &["network", "backend", "swarm", "port"]).unwrap(), yaml_at(&text, &["api", "backend", "listen_address"]).unwrap());
            self.running = Some(path.to_owned());
            self.started.push(path.file_name().unwrap().to_string_lossy().into_owned());
            std::fs::create_dir_all(self.dir.join("state/db-v2")).unwrap();
            let info = json!({ "peer_id": NODE_ID, "listen_addresses": [format!("/ip4/127.0.0.1/udp/{port}/quic-v1"), format!("/ip4/192.168.1.56/udp/{port}/quic-v1")], "connected_peers": [], "discovered_peers": [] });
            world.with(|s| s.http.insert(api, info));
        }
    }

    // ── The parts ──

    #[test]
    fn off_makes_the_messaging_node_as_today_byte_for_byte() {
        assert_eq!(delivery_cfg(Mode::Off, 30710, KEY).as_bytes(), DELIVERY_NODE_CFG.as_bytes());
        let mut bench = Bench::new("off-cfg", true);
        // Off, messages opened: the config handed to the module is today's, and no file was written.
        bench.msg.ensure_identity(&bench.config).unwrap();
        bench.msg.want_transport();
        for _ in 0..8 {
            bench.msg.pump(&bench.config);
        }
        assert_eq!(delivery::with(|d| d.made_with.clone()).as_deref(), Some(DELIVERY_NODE_CFG));
        assert_eq!(bench.status()["mode"], "off");
        assert!(!bench.config.join(SETTINGS_FILE).exists());
        // Turned on and off again before the node is made: still today's.
        bench.set(Mode::Share, "");
        bench.set(Mode::Off, "");
        bench.reopen();
        bench.msg.ensure_identity(&bench.config).unwrap();
        bench.msg.want_transport();
        for _ in 0..8 {
            bench.msg.pump(&bench.config);
        }
        assert_eq!(delivery::with(|d| d.made_with.clone()).as_deref(), Some(DELIVERY_NODE_CFG));
    }

    #[test]
    fn off_asks_no_module_anything() {
        let mut bench = Bench::new("off-quiet", true);
        for _ in 0..20 {
            bench.tick();
        }
        assert_eq!(bench.shown()["chain"]["state"], "off");
        assert!(bench.node.lock().unwrap().calls.is_empty());
        assert!(delivery::with(|d| d.calls.is_empty()));
        assert_eq!(bench.world.with(|s| s.announcements), 0);
    }

    #[test]
    fn share_changes_only_the_port_and_the_key_and_local_names_no_network() {
        let mut want: Value = serde_json::from_str(DELIVERY_NODE_CFG).unwrap();
        want["tcpPort"] = json!(30710);
        want["nodekey"] = json!(KEY);
        assert_eq!(serde_json::from_str::<Value>(&delivery_cfg(Mode::Share, 30710, KEY)).unwrap(), want);
        let local: Value = serde_json::from_str(&delivery_cfg(Mode::Local, 30710, KEY)).unwrap();
        // LOCAL_CFG of the spec, and the key.
        let spec = json!({"mode":"Core","preset":"","clusterId":2,"numShardsInNetwork":8,"shard":[7],"maxMessageSize":"150KiB","discv5Discovery":false,"enableKadDiscovery":false,"rendezvous":false,"reliabilityEnabled":true,"mix":false,"rlnRelay":false,"tcpPort":30710,"nat":"none","filter":false,"lightpush":false,"entryNodes":[],"nodekey":KEY});
        assert_eq!(local, spec);
        assert!(!local.to_string().contains("status.im"));
    }

    #[test]
    fn a_config_is_read_by_its_nesting() {
        assert_eq!(yaml_at(ONLINE_YAML, &["network", "backend", "swarm", "port"]).as_deref(), Some("3711"));
        assert_eq!(yaml_at(ONLINE_YAML, &["api", "backend", "listen_address"]).as_deref(), Some("127.0.0.1:18711"));
        assert_eq!(yaml_at("a:\n  port: 1\nnetwork:\n  backend:\n    swarm:\n      host: x\n      port: \"7\" # mine\n", &["network", "backend", "swarm", "port"]).as_deref(), Some("7"));
        assert_eq!(yaml_at("swarm:\n  port: 1\n", &["network", "backend", "swarm", "port"]), None);
        assert!(names_a_peer(ONLINE_YAML) && !names_a_peer("api:\n  backend:\n    listen_address: 127.0.0.1:1\n"));
    }

    #[test]
    fn only_private_addresses_of_real_interfaces_are_given() {
        let mut all = vec![
            iface("utun4", [100, 118, 15, 0]),
            iface("en7", [100, 64, 0, 9]),
            iface("en1", [69, 117, 214, 37]),
            iface("en2", [169, 254, 3, 3]),
            iface("docker0", [172, 17, 0, 1]),
            iface("br-12ab", [172, 18, 0, 1]),
            iface("wg0", [10, 9, 0, 2]),
            iface("bridge100", [192, 168, 2, 1]),
            iface("en0", [192, 168, 1, 56]),
            iface("eth0", [172, 31, 0, 4]),
        ];
        all.push(Iface { loopback: true, ..iface("lo0", [127, 0, 0, 1]) });
        all.push(Iface { point_to_point: true, ..iface("vpn1", [10, 8, 0, 6]) });
        all.push(Iface { up: false, ..iface("en5", [10, 0, 0, 5]) });
        let given: Vec<String> = nearby_addresses(&all).iter().map(ToString::to_string).collect();
        assert_eq!(given, ["192.168.1.56", "172.31.0.4", "192.168.2.1"]);
        let many: Vec<Iface> = (1..20).map(|n| iface("en0", [10, 0, 0, n])).collect();
        assert_eq!(nearby_addresses(&many).len(), 8);
    }

    #[test]
    fn every_code_is_one_the_phone_takes() {
        let full = Ids { node: NODE_ID.into(), node_port: 65535, waku: Some((WAKU_ID.into(), 65535)) };
        let eight: Vec<Ipv4Addr> = (0..9).map(|n| Ipv4Addr::new(192, 168, 100, 200 + n)).collect();
        for name in ["Jef\u{2019}s MacBook Pro (2)", "", "  ", "\u{1F600}", "a\u{202E}b", "Café Éric", "x".repeat(80).as_str(), "...", "\"quote\\", "  two   spaces  ", "Ⅷ½", "名前"] {
            for ids in [full.clone(), Ids { waku: None, ..full.clone() }] {
                let code = qr_payload(&ids, &eight, name, None).unwrap();
                let read = mesh_qr_kt::decode(&code).unwrap_or_else(|why| panic!("{name:?}: {why}: {code}"));
                assert_eq!((read.node.as_str(), read.node_addrs.len()), (NODE_ID, 8));
                assert_eq!(read.node_addrs[0], "/ip4/192.168.100.200/udp/65535/quic-v1");
                assert_eq!(read.waku.is_some(), ids.waku.is_some());
                if ids.waku.is_some() {
                    assert_eq!(read.waku_addrs[0], "/ip4/192.168.100.200/tcp/65535");
                } else {
                    assert!(!code.contains("waku"));
                }
            }
        }
        assert_eq!(device_name("Jef\u{2019}s MacBook Pro (2)").as_deref(), Some("Jefs MacBook Pro (2)"));
        assert_eq!(device_name("..."), None);
        assert!(qr_payload(&full, &[], "x", None).is_err());
        assert!(qr_payload(&Ids { node: "nonsense".into(), ..full.clone() }, &eight, "x", None).is_err());
        // The reader itself refuses what the phone refuses.
        for (bad, why) in [
            (r#"{"v":1,"node":"N","addrs":{"node":["/ip4/8.8.8.8/udp/1/quic-v1"]}}"#, "Node addresses"),
            (r#"{"v":1,"node":"N","addrs":{"node":["/ip4/100.118.15.0/udp/1/quic-v1"]}}"#, "Node addresses"),
            (r#"{"v":1,"node":"N","addrs":{"node":["/ip4/127.0.0.1/udp/1/quic-v1"]}}"#, "Node addresses"),
            (r#"{"v":1,"node":"N","addrs":{"node":[]}}"#, "Node addresses"),
            (r#"{"v":1,"node":"N","extra":1,"addrs":{"node":["/ip4/10.0.0.1/udp/1/quic-v1"]}}"#, "unknown field: extra"),
            (r#"{"v":2,"node":"N","addrs":{"node":["/ip4/10.0.0.1/udp/1/quic-v1"]}}"#, "version (2)"),
        ] {
            let said = mesh_qr_kt::decode(&bad.replace("\"N\"", &format!("\"{NODE_ID}\""))).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn the_announcement_has_the_phones_keys() {
        let ids = Ids { node: NODE_ID.into(), node_port: 3100, waku: Some((WAKU_ID.into(), 30710)) };
        let said: Vec<String> = txt(&ids).iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(said, ["v=1".to_owned(), format!("n={NODE_ID}"), "np=3100".into(), format!("w={WAKU_ID}"), "wp=30710".into()]);
        assert_eq!(txt(&Ids { waku: None, ..ids }).len(), 3);
    }

    #[test]
    fn phones_are_counted_from_the_connections_to_our_port() {
        let mac = "Active Internet connections (including servers)\nProto Recv-Q Send-Q  Local Address          Foreign Address        (state)\ntcp4       0      0  192.168.1.56.30710     192.168.1.20.51234     ESTABLISHED\ntcp4       0      0  192.168.1.56.30710     192.168.1.20.51235     ESTABLISHED\ntcp4       0      0  192.168.1.56.30710     192.168.1.21.40000     ESTABLISHED\ntcp4       0      0  192.168.1.56.30710     192.168.1.22.40000     TIME_WAIT\ntcp4       0      0  192.168.1.56.30710     8.8.8.8.443            ESTABLISHED\ntcp4       0      0  192.168.1.56.50000     192.168.1.23.30710     ESTABLISHED\ntcp4       0      0  *.30710                *.*                    LISTEN\n";
        assert_eq!(nearby_connections(mac, 30710, &[]), [Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::new(192, 168, 1, 21)]);
        assert_eq!(nearby_connections(mac, 30710, &[Ipv4Addr::new(192, 168, 1, 21)]), [Ipv4Addr::new(192, 168, 1, 20)], "not this computer itself");
        let linux = "  sl  local_address rem_address   st tx_queue\n   0: 00000000:77F6 00000000:0000 0A 0\n   1: 3801A8C0:77F6 1401A8C0:C822 01 0\n";
        assert_eq!(nearby_connections(linux, 30710, &[]), [Ipv4Addr::new(192, 168, 1, 20)]);
    }

    // ── The two nodes ──

    #[test]
    fn local_runs_with_its_own_file_and_never_touches_the_apps() {
        let mut bench = Bench::new("local", true);
        let files = || (std::fs::read(bench.dir().join(ONLINE_CONFIG)).unwrap(), std::fs::metadata(bench.dir().join(ONLINE_CONFIG)).unwrap().modified().unwrap(), std::fs::read(bench.dir().join(KEYSTORE)).unwrap());
        let before = files();
        let _ = files;
        let shown = bench.set(Mode::Local, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some("running"), Some("local")), "{shown}");
        assert_eq!((shown["messages"]["state"].as_str(), shown["messages"]["runs"].as_str()), (Some("running"), Some("local")), "{shown}");
        assert_eq!(bench.started(), [LOCAL_CONFIG]);
        // It gives phones no blocks before it is Online, and says so.
        assert_eq!(shown["chain"]["serving"], false);
        bench.world.with(|s| s.chain_state = "Online".into());
        assert_eq!(bench.status()["chain"]["serving"], true);
        let local = std::fs::read_to_string(bench.dir().join(LOCAL_CONFIG)).unwrap();
        assert!(!names_a_peer(&local));
        let code = bench.qr().unwrap();
        assert_eq!(code.node_addrs, ["/ip4/192.168.1.56/udp/3100/quic-v1"]);
        assert_eq!((code.waku.as_deref(), code.waku_addrs), (Some(WAKU_ID), vec!["/ip4/192.168.1.56/tcp/30710".to_owned()]));
        assert_eq!(bench.world.with(|s| s.announced.len()), 1);
        assert!(bench.world.with(|s| s.announced[0].0.starts_with("lm-") && s.announced[0].1 == 3100));
        // On to Share, back to Local, and Off: ours each time, so no asking.
        let shown = bench.set(Mode::Share, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some("running"), Some("online")), "{shown}");
        // The messaging node can't change its mode before Basecamp is opened again: said, and not in the code.
        assert_eq!((shown["messages"]["state"].as_str(), shown["messages"]["runs"].as_str()), (Some("reopen"), Some("local")));
        assert_eq!(bench.qr().unwrap().waku, None);
        assert_eq!(bench.set(Mode::Local, "")["chain"]["runs"], "local");
        let shown = bench.set(Mode::Off, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["messages"]["state"].as_str()), (Some("off"), Some("until_reopen")));
        assert!(bench.node.lock().unwrap().running.is_none());
        assert!(bench.world.with(|s| s.announced.is_empty()));
        assert!(bench.qr().is_err());
        assert_eq!(bench.started(), [LOCAL_CONFIG, ONLINE_CONFIG, LOCAL_CONFIG]);
        assert_eq!(delivery::with(|d| d.calls.iter().filter(|c| *c == "createNode").count()), 1);
        let after = (std::fs::read(bench.dir().join(ONLINE_CONFIG)).unwrap(), std::fs::metadata(bench.dir().join(ONLINE_CONFIG)).unwrap().modified().unwrap(), std::fs::read(bench.dir().join(KEYSTORE)).unwrap());
        assert!(before == after, "user_config.yaml and the keystore are as they were");
    }

    #[test]
    fn with_no_config_share_makes_its_own_and_the_first_start_is_agreed_to() {
        let mut bench = Bench::new("fresh", false);
        assert_eq!(bench.shown()["first_start"], true);
        assert!(!bench.mesh.set(&bench.config.clone(), Mode::Share, "").unwrap(), "the disk has to be agreed first");
        assert!(!bench.config.join(SETTINGS_FILE).exists() && bench.node.lock().unwrap().calls.is_empty());
        let shown = bench.set(Mode::Share, "disk");
        assert_eq!((shown["chain"]["state"].as_str(), shown["first_start"].as_bool()), (Some("running"), Some(false)), "{shown}");
        assert!(!bench.dir().join(ONLINE_CONFIG).exists(), "user_config.yaml is never written");
        assert!(names_a_peer(&std::fs::read_to_string(bench.dir().join(SHARE_CONFIG)).unwrap()));
        // The app's own config, once there is one, is the one shared.
        std::fs::write(bench.dir().join(ONLINE_CONFIG), ONLINE_YAML).unwrap();
        bench.reopen();
        bench.status();
        assert_eq!(bench.started(), [SHARE_CONFIG, ONLINE_CONFIG]);
    }

    #[test]
    fn a_node_somebody_else_started_is_shared_as_it_is_and_only_stopped_on_a_yes() {
        let mut bench = Bench::new("theirs", true);
        let online = bench.dir().join(ONLINE_CONFIG);
        let world = bench.world.clone();
        bench.node.lock().unwrap().run(&online, &world);
        let shown = bench.set(Mode::Share, "");
        assert_eq!(shown["chain"]["state"], "running", "{shown}");
        assert_eq!((bench.calls("start"), bench.calls("stop")), (0, 0));
        let shown = bench.set(Mode::Local, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str(), shown["qr"].as_bool()), (Some("needs_stop"), Some("online"), Some(false)), "{shown}");
        assert_eq!(bench.calls("stop"), 0);
        assert!(bench.qr().is_err(), "no code while the online node runs");
        assert!(bench.world.with(|s| s.announced.is_empty()));
        let shown = bench.set(Mode::Local, "stop_node");
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some("running"), Some("local")), "{shown}");
        assert_eq!(bench.calls("stop"), 1);

        // Off leaves their node alone.
        let mut bench = Bench::new("theirs-off", true);
        let online = bench.dir().join(ONLINE_CONFIG);
        let world = bench.world.clone();
        bench.node.lock().unwrap().run(&online, &world);
        bench.set(Mode::Share, "");
        bench.set(Mode::Off, "");
        assert_eq!(bench.calls("stop"), 0);
    }

    #[test]
    fn local_is_never_shown_while_an_online_node_runs_even_on_the_same_ports() {
        let mut bench = Bench::new("same-ports", true);
        bench.set(Mode::Local, "");
        bench.set(Mode::Off, "");
        // Somebody gives the online config the local one's ports.
        let local = std::fs::read_to_string(bench.dir().join(LOCAL_CONFIG)).unwrap();
        std::fs::write(bench.dir().join(ONLINE_CONFIG), &local).unwrap();
        bench.reopen();
        let online = bench.dir().join(ONLINE_CONFIG);
        let world = bench.world.clone();
        bench.node.lock().unwrap().run(&online, &world);
        assert_eq!(bench.set(Mode::Local, "")["chain"]["state"], "needs_stop");
        // Another program's node answering at our address isn't ours either.
        bench.world.with(|s| s.http.values_mut().for_each(|v| v["peer_id"] = json!("12D3KooWFrouXfmrR4nsLMtE7wu15DoMJ6VtoUtHinREZCvbWHar")));
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some("needs_stop"), None), "{shown}");
    }

    #[test]
    fn a_taken_port_is_said_for_the_apps_file_and_changed_in_ours() {
        let mut bench = Bench::new("ports", true);
        bench.world.with(|s| s.taken = [3711, 30710, 3100].into());
        let shown = bench.set(Mode::Share, "");
        assert_eq!(shown["chain"]["state"], "failed");
        assert!(shown["chain"]["error"].as_str().unwrap().contains("Port 3711"), "{shown}");
        assert_eq!(bench.calls("start"), 0);
        // Messages took the next port, and that one is kept.
        assert_eq!(shown["messages"]["port"], 30711, "{shown}");
        assert_eq!(Settings::load(&bench.config).waku_port, 30711);
        // Local's own file gets free ports, also when they are taken after it was made.
        assert_eq!(bench.set(Mode::Local, "")["chain"]["port"], 3101);
        bench.set(Mode::Off, "");
        bench.reopen();
        bench.world.with(|s| s.taken = [3101].into());
        let shown = bench.set(Mode::Local, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["port"].as_u64()), (Some("running"), Some(3100)), "{shown}");
        assert_eq!(bench.qr().unwrap().node_addrs, ["/ip4/192.168.1.56/udp/3100/quic-v1"]);
        assert_eq!(std::fs::read_to_string(bench.dir().join(ONLINE_CONFIG)).unwrap(), ONLINE_YAML.replace("STATE", &bench.dir().join("state").to_string_lossy()));
    }

    #[test]
    fn a_node_that_dies_right_after_its_start_is_never_shown_as_running() {
        let mut bench = Bench::new("dies", true);
        bench.node.lock().unwrap().dies = true;
        let shown = bench.set(Mode::Share, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["qr"].as_bool()), (Some("failed"), Some(false)), "{shown}");
        assert_eq!(bench.calls("start"), 1, "it isn't started over and over");
        // Asked again by the person, it is tried again.
        bench.node.lock().unwrap().dies = false;
        assert_eq!(bench.set(Mode::Share, "")["chain"]["state"], "running");
    }

    #[test]
    fn a_module_that_is_not_loaded_is_said_and_then_carried_on_with() {
        let mut bench = Bench::new("unloaded", true);
        peer::stand_in::set_down(chain::MODULE, true);
        peer::stand_in::set_down(msg::DELIVERY_MODULE, true);
        let shown = bench.set(Mode::Local, "");
        assert_eq!((shown["chain"]["state"].as_str(), shown["messages"]["state"].as_str()), (Some("no_module"), Some("no_module")), "{shown}");
        assert!(bench.node.lock().unwrap().calls.is_empty());
        peer::stand_in::set_down(chain::MODULE, false);
        peer::stand_in::set_down(msg::DELIVERY_MODULE, false);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["messages"]["state"].as_str()), (Some("running"), Some("running")), "{shown}");
    }

    #[test]
    fn a_messaging_node_already_made_keeps_its_mode_until_basecamp_is_opened_again() {
        let mut bench = Bench::new("reopen", true);
        bench.msg.ensure_identity(&bench.config).unwrap();
        bench.msg.want_transport();
        for _ in 0..8 {
            bench.msg.pump(&bench.config);
        }
        for mode in [Mode::Local, Mode::Share] {
            let shown = bench.set(mode, "");
            assert_eq!((shown["messages"]["state"].as_str(), shown["messages"]["runs"].as_str()), (Some("reopen"), Some("off")), "{shown}");
            assert_eq!(bench.qr().unwrap().waku, None);
        }
        assert_eq!(delivery::with(|d| d.calls.iter().filter(|c| ["createNode", "start"].contains(&c.as_str())).count()), 2, "made once, started once");
        // Opened again: made in the mode chosen last, with the same port and key every time.
        bench.reopen();
        let first = (bench.status(), delivery::with(|d| d.made_with.clone()).unwrap());
        assert_eq!((first.0["messages"]["state"].as_str(), first.0["messages"]["runs"].as_str()), (Some("running"), Some("share")), "{}", first.0);
        bench.reopen();
        bench.status();
        assert_eq!(delivery::with(|d| d.made_with.clone()).unwrap(), first.1);
        // Messages stay off: serving phones asks for no messaging pass of our own.
        assert!(!bench.msg.transport_wanted());
        assert!(!delivery::with(|d| d.calls.iter().any(|c| c == "get_membership_state")));
    }

    #[test]
    fn a_messaging_node_somebody_else_made_is_never_taken_for_ours() {
        let mut bench = Bench::new("their-messages", true);
        delivery::reset(true);
        let shown = bench.set(Mode::Local, "");
        assert_eq!((shown["messages"]["state"].as_str(), shown["messages"]["runs"].as_str()), (Some("reopen"), Some("other")), "{shown}");
        assert_eq!(bench.qr().unwrap().waku, None);
        // The one Names made before it was itself started again is known by its key and its RLN.
        delivery::with(|d| d.peer_id = "16Uiu2HAmGqCYfPsxm667HDM1anb9zUhCvAofGnUbxq5yAMJa2ZBF".into());
        Settings::update(&bench.config, |s| s.waku_peer = "16Uiu2HAmGqCYfPsxm667HDM1anb9zUhCvAofGnUbxq5yAMJa2ZBF".into()).unwrap();
        bench.msg = Messenger::new();
        bench.mesh = Mesh::new(stand_in::world());
        assert_eq!(bench.status()["messages"]["runs"], "local");
        // Turned off: it stays local only until Basecamp is opened again, and the screen has to say so.
        let off = bench.set(Mode::Off, "");
        assert_eq!((off["messages"]["state"].as_str(), off["messages"]["runs"].as_str()), (Some("until_reopen"), Some("local")), "{off}");
        bench.set(Mode::Local, "");
        delivery::with(|d| d.rln_state = Some(json!({ "state": "Ready" })));
        let shown = bench.status();
        assert_eq!((shown["messages"]["state"].as_str(), shown["messages"]["runs"].as_str()), (Some("reopen"), Some("share")), "{shown}");
    }

    #[test]
    fn basecamp_opened_again_while_on_starts_both_nodes_in_the_same_mode() {
        for (mode, runs) in [(Mode::Local, "local"), (Mode::Share, "online")] {
            let mut bench = Bench::new(&format!("again-{}", mode.word()), true);
            bench.set(mode, "");
            let code = bench.qr().unwrap();
            bench.reopen();
            let shown = bench.status();
            assert_eq!((shown["mode"].as_str(), shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some(mode.word()), Some("running"), Some(runs)), "{shown}");
            assert_eq!(bench.qr().unwrap(), code, "a phone paired before finds the same ids and ports");
            // The Blockchain app started its own node first: Local asks, it doesn't stop it.
            if mode == Mode::Local {
                bench.reopen();
                let online = bench.dir().join(ONLINE_CONFIG);
                let world = bench.world.clone();
                bench.node.lock().unwrap().run(&online, &world);
                assert_eq!(bench.status()["chain"]["state"], "needs_stop");
            }
        }
    }

    #[test]
    fn a_start_that_outlasts_its_wait_is_still_ours_to_stop() {
        for mode in [Mode::Local, Mode::Share] {
            let mut bench = Bench::new(&format!("slow-{}", mode.word()), true);
            bench.node.lock().unwrap().slow = true;
            let shown = bench.set(mode, "");
            assert_eq!(shown["chain"]["state"], "running", "{shown}");
            assert_eq!(bench.calls("start"), 1);
            assert_eq!(bench.set(Mode::Off, "")["chain"]["state"], "off");
            assert!(bench.node.lock().unwrap().running.is_none(), "Off stops the node Names started");
        }
    }

    #[test]
    fn a_start_that_was_never_sent_makes_nothing_ours() {
        let mut bench = Bench::new("unsent", true);
        let (theirs, web) = (Arc::clone(&bench.node), bench.world.clone());
        crate::node::NODE.with(|n| {
            *n.borrow_mut() = Some(Box::new(move |method, args| match method {
                "start" => Err(Failure::Held),
                _ => Ok(theirs.lock().unwrap().answer(method, args, &web)),
            }));
        });
        bench.set(Mode::Local, "");
        assert_eq!(lock(&bench.mesh.shared).ours, None);
    }

    #[test]
    fn their_node_started_in_place_of_ours_is_not_ours_to_stop() {
        let mut bench = Bench::new("replaced", true);
        assert_eq!(bench.set(Mode::Local, "")["chain"]["state"], "running");
        assert_eq!(lock(&bench.mesh.shared).ours, Some(Which::Local));
        // Stopped and started again in the Blockchain app, between two looks.
        let web = bench.world.clone();
        let theirs = bench.node.lock().unwrap().dir.join("user_config.yaml");
        web.with(|s| s.http.clear());
        bench.node.lock().unwrap().run(&theirs, &web);
        lock(&bench.mesh.shared).evidence_at = None;
        assert_eq!(bench.status()["chain"]["state"], "needs_stop");
        assert_eq!(lock(&bench.mesh.shared).ours, None);
        assert_eq!(bench.set(Mode::Off, "")["chain"]["state"], "off");
        assert_eq!(bench.node.lock().unwrap().running.as_deref(), Some(theirs.as_path()));
        assert_eq!(bench.calls("stop"), 0);
    }

    #[test]
    fn a_node_started_again_elsewhere_is_no_longer_said_to_have_stopped() {
        let mut bench = Bench::new("again", true);
        bench.set(Mode::Local, "");
        let web = bench.world.clone();
        web.with(|s| s.http.clear());
        bench.node.lock().unwrap().running = None;
        lock(&bench.mesh.shared).read_at = None;
        assert_eq!(bench.status()["chain"]["state"], "failed");
        let theirs = bench.node.lock().unwrap().dir.join("user_config.yaml");
        bench.node.lock().unwrap().run(&theirs, &web);
        lock(&bench.mesh.shared).read_at = None;
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["chain"]["runs"].as_str()), (Some("needs_stop"), Some("online")), "{shown}");
        // The same when its start took the module away for a while (a long replay).
        lock(&bench.mesh.shared).failed("The Logos Blockchain node stopped.".to_owned());
        lock(&bench.mesh.shared).run = Run::Stopped;
        peer::stand_in::set_down(chain::MODULE, true);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "no_module");
        peer::stand_in::set_down(chain::MODULE, false);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "needs_stop");
        assert_eq!(bench.calls("stop"), 0);
    }

    #[test]
    fn this_computers_own_wifi_is_in_the_code_only_while_it_is_on() {
        let mut bench = Bench::new("own-wifi", true);
        bench.set(Mode::Local, "");
        let dir = bench.config.clone();
        // Named, but Internet Sharing is off: the usual code, and it is said.
        bench.mesh.set_wifi(&dir, " Logos nearby ", "correct horse 1").unwrap();
        assert_eq!(bench.qr().unwrap().wifi, None);
        assert_eq!(bench.shown()["wifi"], json!({ "name": "Logos nearby", "on": false }));
        bench.world.clone().with(|s| s.ifaces.push(iface("bridge100", [192, 168, 2, 1])));
        let read = bench.qr().unwrap();
        assert_eq!(read.wifi, Some(("Logos nearby".to_owned(), "correct horse 1".to_owned())));
        assert_eq!(read.node_addrs, ["/ip4/192.168.2.1/udp/3100/quic-v1"], "only the addresses on that network");
        let shown = bench.shown();
        assert_eq!(shown["wifi"]["on"], true);
        assert!(!shown.to_string().contains("correct horse"), "the password is never shown again");
        // The only network there is.
        bench.world.clone().with(|s| s.ifaces.retain(|i| i.name == "bridge100"));
        assert_eq!((bench.shown()["network"].as_bool(), bench.qr().unwrap().wifi.is_some()), (Some(true), true));
        // Kept over a mode change and a new start of Names; forgotten when asked.
        bench.set(Mode::Share, "");
        assert_eq!(Settings::load(&dir).wifi.name, "Logos nearby");
        bench.mesh.set_wifi(&dir, "", "").unwrap();
        assert_eq!(bench.qr().unwrap().wifi, None);
        assert!(!std::fs::read_to_string(dir.join(SETTINGS_FILE)).unwrap().contains("wifi"));
        for (name, pass) in [("x", "short"), ("x", "caf\u{e9} password"), ("a\u{202e}b", "long enough"), (&"n".repeat(33), "long enough"), ("x", &"p".repeat(64))] {
            assert!(bench.mesh.set_wifi(&dir, name, pass).is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_node_too_busy_to_take_calls_keeps_its_code_until_it_is_really_gone() {
        let mut bench = Bench::new("catching", true);
        assert_eq!(bench.set(Mode::Share, "")["chain"]["state"], "running");
        let code = bench.qr().unwrap();
        // Catching up on blocks: no calls taken, its own address still answers.
        peer::stand_in::set_down(chain::MODULE, true);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        for _ in 0..GONE_AFTER + 2 {
            lock(&bench.mesh.shared).evidence_at = None;
            let shown = bench.status();
            assert_eq!((shown["chain"]["state"].as_str(), shown["qr"].as_bool(), shown["announced"].as_bool()), (Some("running"), Some(true), Some(true)), "{shown}");
        }
        assert_eq!(bench.qr().unwrap(), code);
        // Really gone: a miss or two isn't enough, then it is said.
        bench.world.clone().with(|s| s.http.clear());
        lock(&bench.mesh.shared).evidence_at = None;
        bench.mesh.tick(&bench.config.clone(), bench.msg.mesh_node());
        assert_eq!(lock(&bench.mesh.shared).missed, 1);
        for _ in 0..GONE_AFTER + 1 {
            lock(&bench.mesh.shared).evidence_at = None;
            bench.status();
        }
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["qr"].as_bool(), shown["announced"].as_bool()), (Some("no_module"), Some(false), Some(false)), "{shown}");
        peer::stand_in::set_down(chain::MODULE, false);
    }

    #[test]
    fn a_module_too_busy_starting_to_be_reached_is_starting_not_missing() {
        let mut bench = Bench::new("busy", true);
        bench.node.lock().unwrap().slow = true;
        bench.msg.ensure_identity(&bench.config).unwrap();
        bench.mesh.set(&bench.config.clone(), Mode::Local, "").unwrap();
        while bench.calls("start") == 0 {
            bench.tick();
        }
        // Replaying: it takes no connections.
        peer::stand_in::set_down(chain::MODULE, true);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "starting");
        peer::stand_in::set_down(chain::MODULE, false);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "running");
        bench.set(Mode::Off, "");
        assert!(bench.node.lock().unwrap().running.is_none());
        assert_eq!(bench.calls("start"), 1);
    }

    #[test]
    fn a_node_too_busy_to_tell_its_peer_id_still_gets_its_code() {
        // Names starts it: the id is asked before.
        let mut bench = Bench::new("busyid", true);
        bench.node.lock().unwrap().busy = true;
        assert_eq!(bench.set(Mode::Share, "")["chain"]["state"], "running");
        bench.qr().unwrap();
        let calls = bench.node.lock().unwrap().calls.clone();
        let at = |method: &str| calls.iter().position(|c| c == method).unwrap();
        assert!(at("get_peer_id") < at("start"), "{calls:?}");
        // A gap in which it takes no calls doesn't lose the id.
        peer::stand_in::set_down(chain::MODULE, true);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        let http = bench.world.with(|s| std::mem::take(&mut s.http));
        for _ in 0..GONE_AFTER + 1 {
            lock(&bench.mesh.shared).evidence_at = None;
            bench.status();
        }
        assert_eq!(bench.shown()["chain"]["state"], "no_module");
        bench.world.with(|s| s.http = http);
        peer::stand_in::set_down(chain::MODULE, false);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "running");
        bench.qr().unwrap();
        // Somebody else started it, and the id was never told: it is being read, not unreadable.
        bench.reopen();
        let (path, world) = (bench.dir().join(ONLINE_CONFIG), bench.world.clone());
        bench.node.lock().unwrap().run(&path, &world);
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["qr"].as_bool()), (Some("reading"), Some(false)), "{shown}");
        bench.node.lock().unwrap().busy = false;
        assert_eq!(bench.status()["chain"]["state"], "running");
    }

    #[test]
    fn a_kept_peer_id_that_changed_is_asked_anew() {
        let mut bench = Bench::new("newid", true);
        assert_eq!(bench.set(Mode::Share, "")["chain"]["state"], "running");
        lock(&bench.mesh.shared).peer_id = Some("12D3KooWBcm28FNzpHcoa9npQrRzAiRLcxcbbMz5CqNQv6Asrgjc".to_owned());
        lock(&bench.mesh.shared).evidence_at = None;
        assert_eq!(bench.status()["chain"]["state"], "running");
        assert_eq!(bench.qr().unwrap().node, NODE_ID);
    }

    #[test]
    fn a_start_longer_than_its_limit_goes_on_while_the_node_answers_on_its_address() {
        let mut bench = Bench::new("replay", true);
        bench.node.lock().unwrap().slow = true;
        bench.msg.ensure_identity(&bench.config).unwrap();
        bench.mesh.set(&bench.config.clone(), Mode::Share, "").unwrap();
        while bench.calls("start") == 0 {
            bench.tick();
        }
        peer::stand_in::set_down(chain::MODULE, true);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "starting");
        let long_ago = |by: Duration| Instant::now().checked_sub(by);
        // Hours of replay: each answer of its address gives it the whole time again.
        for _ in 0..3 {
            lock(&bench.mesh.shared).started_at = long_ago(LONG_START - Duration::from_secs(5));
            assert_eq!(bench.status()["chain"]["state"], "starting");
            let started = lock(&bench.mesh.shared).started_at.unwrap();
            assert!(started.elapsed() < Duration::from_secs(5), "the start has its time again");
        }
        // Still Names's own: Off stops it once its module takes calls.
        assert_eq!(lock(&bench.mesh.shared).ours, Some(Which::Online));
        // Its address is gone too: no more time, and it is said.
        let http = bench.world.with(|s| std::mem::take(&mut s.http));
        lock(&bench.mesh.shared).started_at = long_ago(LONG_START - Duration::from_secs(5));
        assert_eq!(bench.status()["chain"]["state"], "starting");
        lock(&bench.mesh.shared).started_at = long_ago(LONG_START + Duration::from_secs(1));
        assert_eq!(bench.status()["chain"]["state"], "no_module");
        // It takes calls again after all: found, and its code is there.
        bench.world.with(|s| s.http = http);
        peer::stand_in::set_down(chain::MODULE, false);
        std::thread::sleep(peer::PRESENCE_KEEP + Duration::from_millis(100));
        assert_eq!(bench.status()["chain"]["state"], "running");
        bench.qr().unwrap();
    }

    #[test]
    fn names_started_again_alone_still_stops_a_node_on_its_own_file() {
        let mut bench = Bench::new("names-again", true);
        bench.set(Mode::Local, "");
        bench.mesh = Mesh::new(stand_in::world());
        assert_eq!(bench.status()["chain"]["state"], "running");
        bench.set(Mode::Off, "");
        assert!(bench.node.lock().unwrap().running.is_none());
        assert_eq!(bench.calls("start"), 1);
    }

    #[test]
    fn a_node_stopped_elsewhere_stays_stopped() {
        let mut bench = Bench::new("stopped", true);
        bench.set(Mode::Share, "");
        bench.node.lock().unwrap().running = None;
        let shown = bench.status();
        assert_eq!((shown["chain"]["state"].as_str(), shown["qr"].as_bool()), (Some("failed"), Some(false)), "{shown}");
        assert_eq!(bench.calls("start"), 1);
        assert!(bench.world.with(|s| s.announced.is_empty()));
    }

    #[test]
    fn local_refuses_a_file_that_names_a_peer_and_a_folder_without_its_keystore() {
        let mut bench = Bench::new("edited", true);
        std::fs::write(bench.dir().join(LOCAL_CONFIG), ONLINE_YAML.replace("3711", "3100")).unwrap();
        let shown = bench.set(Mode::Local, "");
        assert!(shown["chain"]["error"].as_str().unwrap().contains("names a node on the internet"), "{shown}");
        std::fs::remove_file(bench.dir().join(LOCAL_CONFIG)).unwrap();
        std::fs::remove_file(bench.dir().join(KEYSTORE)).unwrap();
        let shown = bench.set(Mode::Local, "");
        assert!(shown["chain"]["error"].as_str().unwrap().contains("keystore"), "{shown}");
        assert_eq!((bench.calls("generate_user_config"), bench.calls("start")), (0, 0));
    }

    #[test]
    fn the_choice_is_kept_private_and_a_broken_file_is_off() {
        let mut bench = Bench::new("kept", true);
        bench.set(Mode::Local, "");
        let path = bench.config.join(SETTINGS_FILE);
        let kept: HashMap<String, Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(is_key(kept["node_key"].as_str().unwrap()));
        assert!(!bench.shown().to_string().contains(kept["node_key"].as_str().unwrap()), "the key is in no answer");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(&path, "{broken").unwrap();
        bench.reopen();
        assert_eq!(bench.status()["mode"], "off");
        assert!(Mode::parse("on").is_err());
    }
}
