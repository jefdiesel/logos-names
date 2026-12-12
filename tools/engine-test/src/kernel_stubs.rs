//! Link stand-ins for risc0's CPU proving kernels, for laptops without full Xcode.
//!
//! `RISC0_SKIP_BUILD_KERNELS=1` (needed where `xcrun metal` is missing) skips the CPU kernels
//! too, and the private-payer phase links `lee::execute_and_prove`, whose local prover refers to
//! them. Under `RISC0_DEV_MODE=1` the prover is risc0's dev-mode prover (execute, then a fake
//! receipt), so these are never called; if one is, the run stops here. Only with the
//! `stub-cpu-kernels` feature: a build with real kernels must not have them.

macro_rules! stubs {
    ($($name:ident),* $(,)?) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> ! {
            eprintln!(concat!(stringify!($name), " is a link stand-in: run with RISC0_DEV_MODE=1"));
            std::process::abort()
        }
    )*};
}

stubs!(
    risc0_circuit_keccak_cpu_poly_fp,
    risc0_circuit_keccak_cpu_witgen,
    risc0_circuit_recursion_cpu_accum,
    risc0_circuit_recursion_cpu_eval_check,
    risc0_circuit_recursion_cpu_witgen,
    risc0_circuit_rv32im_cpu_accum,
    risc0_circuit_rv32im_cpu_poly_fp,
    risc0_circuit_rv32im_cpu_witgen,
);
