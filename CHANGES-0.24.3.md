# Names 0.24.3 (app and module): private calls work when the names tool proves with r0vm

## Fixed
- **App private calls no longer fail when the names tool proves with `r0vm`.** Approving a private call from an app through Names Wallet (such as a Vest private claim) used to start `names module private-call send` with `RISC0_PROVER=local`, which a plain `names-lez04` build without the `local-prove` feature refuses even when `r0vm` is installed and `names-lez04 prover-status` reports that it can prove. The module now leaves `RISC0_PROVER` unset (and clears any value inherited from Basecamp's environment) while keeping `RAYON_NUM_THREADS` capped at half the machine's cores, so each tool uses its own prover — in-process when built with `local-prove`, or `r0vm` otherwise. Nothing else changed from 0.24.2.

## Known limits
- On Linux, Names Wallet has no proving-tool download yet: a private call there needs `r0vm` installed by hand (as before). The 0.24.2 note still holds: the Linux tool card says "Checked against the fingerprint built into this app" though this build has no Linux fingerprint for it.
- After a public call from an app (such as a public Vest claim), Activity shows the estimated fee but not the fee paid. The transaction itself is fine.
- On a Basecamp without `delivery_module`, Basecamp asks for it before Names Wallet opens (install it from Basecamp's own catalog). Real Basecamps already have it.

## Tested
- Unit tests: names tool 256 passed; module 780 passed (6 ignored), including a new test where the tool refuses `RISC0_PROVER=local` and the private call still succeeds; `basecamp/logic.test.mjs` all pass.
- Build: Linux on GitHub CI (runs 50120482683 and 50120487351); macOS on our own Apple-silicon Mac with the same steps as the macOS workflow, because GitHub gave that run no Mac runner. Both from build commit bec0b9f6.
- The signed files (names 3868c13b…, names_ui 0ae83fcb…) with Vest 0.11.2 (vesting_ui 210cbb93…, vesting 0.10.2 87d8e2a6…) on a fresh Basecamp 0.4.2 test copy with a funded test wallet on the LEZ testnet (2026-12-17), all PASS. `RISC0_PROVER` was unset in every process, and the tool reported it can prove with `r0vm`. Vest's private claim of 421 LEZ to a private account showed the fee, the gas check and the privacy disclosure first. It made a real proof in about 4.5 minutes, landed in block 20,885 (transaction 2cb9bf2d…), and the private account went from 0 to 421 LEZ. A public Vest claim of 100 LEZ landed in block 20,928, and a 1,000 LEZ send to `nameswallet` was done in block 20,936 in 61 s.
