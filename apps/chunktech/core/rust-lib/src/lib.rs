//! Basecamp core module wrapper for `chunktech_core`.
//!
//! Thin trait + install hook over `chunktech_core::Module`. All business logic lives in
//! `chunktech_core` so it can be unit-tested without Basecamp and shared as a Rust library.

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

    fn on_context_ready(&mut self, ctx: &RustModuleContext) {
        if !ctx.instance_persistence_path.trim().is_empty() {
            self.inner = Some(chunktech_core::Module::new(PathBuf::from(&ctx.instance_persistence_path)));
        }
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "Rust" fn logos_module_install() {
    install::<ChunkTechPlugin>();
}
