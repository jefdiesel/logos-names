//! Basecamp core module wrapper for `chunktech_core`.
//!
//! Thin trait + install hook over `chunktech_core::Module`. All business logic lives in
//! `chunktech_core` so it can be unit-tested without Basecamp and shared as a Rust library.
//!
//! The one thing here besides: the `lez_core` host (`lezhost`), ChunkTech's calls to LEZ Wallet's
//! module through the typed client the builder generates from `lidl/lez_core.lidl`
//! (`optional_dependencies`: never loaded or required by ChunkTech; absent, it answers at once).
//! Every call to it is made from a ChunkTech call, on the thread that call came in on.

use std::path::PathBuf;

pub trait ChunktechCoreModule: Send + 'static {
    fn version(&mut self) -> String;
    fn prepare_file(&mut self, path: String, mime: String, program_id: String) -> String;
    fn prepare_folder(&mut self, path: String, program_id: String) -> String;
    fn attach_request(&mut self, upload_id: String, request_id: String) -> String;
    fn update_upload(&mut self, upload_id: String, status_json: String) -> String;
    fn list_pending(&mut self) -> String;
    fn forget_upload(&mut self, upload_id: String) -> String;
    fn prepare_point_name(&mut self, name: String, target: String, register_if_free: String) -> String;
    fn parse_address(&mut self, raw: String) -> String;
    /// LEZ Wallet (`lez_core` 0.8.0 or later): whether it is there, unlocked, and its accounts.
    fn lez_status(&mut self) -> String;
    fn lez_prepare_file(&mut self, path: String, mime: String, program_id: String) -> String;
    fn lez_prepare_folder(&mut self, path: String, program_id: String) -> String;
    /// The approval screen's facts (dry runs; nothing is sent).
    fn lez_quote(&mut self, upload_id: String, account: String) -> String;
    /// The approval. Nothing is sent before it.
    fn lez_start(&mut self, upload_id: String, account: String) -> String;
    /// One step of an approved upload: at most one send or one status poll.
    fn lez_step(&mut self, upload_id: String) -> String;
    fn lez_stop(&mut self, upload_id: String) -> String;
    /// Test LEZ for a LEZ Wallet account from the faucet Names Wallet uses.
    fn lez_faucet(&mut self, account: String) -> String;
    fn on_context_ready(&mut self, _ctx: &RustModuleContext) {}
}

#[cfg(not(test))]
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/generated/provider_gen.rs"));

#[cfg(test)]
pub struct RustModuleContext {
    pub instance_persistence_path: String,
}

#[derive(Default)]
struct ChunkTechPlugin {
    inner: Option<chunktech_core::Module>,
}

impl ChunkTechPlugin {
    fn module(&mut self) -> &mut chunktech_core::Module {
        self.inner.get_or_insert_with(|| {
            let dir = default_data_dir();
            chunktech_core::Module::new(dir)
        })
    }
}

fn default_data_dir() -> PathBuf {
    #[cfg(not(test))]
    if let Some(ctx) = context() {
        if !ctx.instance_persistence_path.trim().is_empty() {
            return PathBuf::from(ctx.instance_persistence_path);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("chunktech");
    }
    std::env::temp_dir().join("chunktech")
}

impl ChunktechCoreModule for ChunkTechPlugin {
    fn version(&mut self) -> String {
        self.module().version()
    }

    fn prepare_file(&mut self, path: String, mime: String, program_id: String) -> String {
        self.module().prepare_file(&path, &mime, &program_id)
    }

    fn prepare_folder(&mut self, path: String, program_id: String) -> String {
        self.module().prepare_folder(&path, &program_id)
    }

    fn attach_request(&mut self, upload_id: String, request_id: String) -> String {
        self.module().attach_request(&upload_id, &request_id)
    }

    fn update_upload(&mut self, upload_id: String, status_json: String) -> String {
        self.module().update_upload(&upload_id, &status_json)
    }

    fn list_pending(&mut self) -> String {
        self.module().list_pending()
    }

    fn forget_upload(&mut self, upload_id: String) -> String {
        self.module().forget_upload(&upload_id)
    }

    fn prepare_point_name(&mut self, name: String, target: String, register_if_free: String) -> String {
        let reg = matches!(register_if_free.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes");
        self.module().prepare_point_name(&name, &target, reg)
    }

    fn parse_address(&mut self, raw: String) -> String {
        self.module().parse_address(&raw)
    }

    fn lez_status(&mut self) -> String {
        self.module().lez_status(&lezhost::host())
    }

    fn lez_prepare_file(&mut self, path: String, mime: String, program_id: String) -> String {
        self.module().lez_prepare_file(&path, &mime, &program_id)
    }

    fn lez_prepare_folder(&mut self, path: String, program_id: String) -> String {
        self.module().lez_prepare_folder(&path, &program_id)
    }

    fn lez_quote(&mut self, upload_id: String, account: String) -> String {
        self.module().lez_quote(&lezhost::host(), &upload_id, &account)
    }

    fn lez_start(&mut self, upload_id: String, account: String) -> String {
        self.module().lez_start(&lezhost::host(), &upload_id, &account)
    }

    fn lez_step(&mut self, upload_id: String) -> String {
        self.module().lez_step(&lezhost::host(), &upload_id)
    }

    fn lez_stop(&mut self, upload_id: String) -> String {
        self.module().lez_stop(&upload_id)
    }

    fn lez_faucet(&mut self, account: String) -> String {
        self.module().lez_faucet(&lezhost::host(), &account)
    }

    fn on_context_ready(&mut self, ctx: &RustModuleContext) {
        if !ctx.instance_persistence_path.trim().is_empty() {
            self.inner = Some(chunktech_core::Module::new(PathBuf::from(&ctx.instance_persistence_path)));
        }
    }
}

/// ChunkTech's calls to `lez_core`.
#[cfg(not(test))]
mod lezhost {
    use chunktech_core::lezpay::{classify_message, endpoint_presence, socket_dir, Failure, LezHost, Presence, LEZ_MODULE};
    use logos_rust_sdk::LogosError;
    use serde_json::Value;
    use std::time::Duration;

    type Client = crate::lez_core::LezCoreClient;

    thread_local! {
        /// One client for the life of the host, on the call thread (Names `peer.rs`: the protocol
        /// keeps the module's object acquired in its client, and acquires it again only when the
        /// module went away). Never made before `lez_core` was seen listening (or couldn't be told).
        static CLIENT: std::cell::RefCell<Option<std::rc::Rc<Client>>> = const { std::cell::RefCell::new(None) };
    }

    fn client() -> std::rc::Rc<Client> {
        CLIENT.with(|c| std::rc::Rc::clone(c.borrow_mut().get_or_insert_with(|| std::rc::Rc::new(Client::new()))))
    }

    /// Names `peer::classify`, kept in step.
    fn classify(error: &LogosError) -> Failure {
        match error {
            LogosError::PluginCallFailed { message, .. } => classify_message(message),
            LogosError::InvalidTimeout { .. } | LogosError::InvalidString(_) | LogosError::JsonError(_) => Failure::Refused(error.to_string()),
            _ => Failure::NoAnswer(error.to_string()),
        }
    }

    pub struct SdkHost;

    pub fn host() -> SdkHost {
        SdkHost
    }

    impl LezHost for SdkHost {
        fn presence(&self) -> Presence {
            let Ok(instance) = std::env::var("LOGOS_INSTANCE_ID") else { return Presence::Unknown };
            endpoint_presence(&socket_dir(), &instance, "chunktech_core", LEZ_MODULE, Duration::from_millis(250))
        }

        fn version(&self, wait: Duration) -> Result<String, Failure> {
            client().version_with_timeout(wait).map_err(|e| classify(&e))
        }

        fn get_sequencer_addr(&self, wait: Duration) -> Result<String, Failure> {
            client().get_sequencer_addr_with_timeout(wait).map_err(|e| classify(&e))
        }

        fn list_accounts(&self, wait: Duration) -> Result<Value, Failure> {
            client().list_accounts_with_timeout(wait).map_err(|e| classify(&e))
        }

        fn get_balance(&self, account_id_hex: &str, is_public: bool, wait: Duration) -> Result<String, Failure> {
            client().get_balance_with_timeout(account_id_hex, is_public, wait).map_err(|e| classify(&e))
        }

        fn get_public_account_initial_key(&self, account_id_hex: &str, wait: Duration) -> Result<String, Failure> {
            client().get_public_account_initial_key_with_timeout(account_id_hex, wait).map_err(|e| classify(&e))
        }

        fn send_generic_public_transaction(
            &self,
            account_ids: &Value,
            root_mention: u64,
            signing_requirements: &Value,
            message: &[u8],
            payer_account_id_hex: &str,
            actor_state_program_account_ids_hex: &Value,
            fee_params_json: &str,
            dry_run: bool,
            wait: Duration,
        ) -> Result<String, Failure> {
            client()
                .send_generic_public_transaction_with_timeout(
                    account_ids,
                    root_mention,
                    signing_requirements,
                    message,
                    payer_account_id_hex,
                    actor_state_program_account_ids_hex,
                    fee_params_json,
                    dry_run,
                    wait,
                )
                .map_err(|e| classify(&e))
        }

        fn poll_transaction_status(&self, tx_hash_hex: &str, wait: Duration) -> Result<bool, Failure> {
            client().poll_transaction_status_with_timeout(tx_hash_hex, wait).map_err(|e| classify(&e))
        }
    }
}

/// Unit tests of the wrapper have no Basecamp: no `lez_core`.
#[cfg(test)]
mod lezhost {
    pub fn host() -> chunktech_core::lezpay::NoHost {
        chunktech_core::lezpay::NoHost
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<ChunkTechPlugin>();
}
