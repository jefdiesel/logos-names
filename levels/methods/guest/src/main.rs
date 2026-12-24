//! Level directory guest program. All logic lives in `level_directory_core` so
//! it can be unit-tested on the host; this binary only wires it to the LEZ runtime.

lee_core::actor_entrypoint!(level_directory_core::handle);
