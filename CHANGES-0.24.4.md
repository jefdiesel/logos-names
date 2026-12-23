# Names 0.24.4 (app and module): one shared prover for all Logos apps

## Changed
- **One shared prover folder.** Names Wallet now looks for RISC Zero's prover (`r0vm`) first in `~/.config/logos-prover/risc0-3.1.0/r0vm`. Logos Pioneers uses the same folder, so a computer needs only one copy for both apps, whichever app installed it. Names Wallet's old copy in `~/.config/logos-names/bin/r0vm` still works and is reused. A prover of the wrong version counts as missing, so one installed for another version never breaks this release.
- **The 78 MB download is gone.** Installing the proving tool used to download a 78 MB names tool built to prove on its own. The proving-tool card now reuses an `r0vm` already on the computer (it links it into the shared folder) or downloads RISC Zero's own `r0vm` 3.1.0 archive (52 MB on Mac, 54 MB on Linux) and checks its SHA-256 fingerprint before installing it. The new file is written under a temporary name and renamed into place, so two apps installing at once can't leave a broken copy. An existing link (such as a guard wrapper) is never replaced.
- **Real Linux fingerprints.** The Linux download now has a real fingerprint built in (it was a placeholder before), so the Linux tool card's "checked against the fingerprint built into this app" is now true.

The 0.24.3 private-call fix is unchanged: private calls leave `RISC0_PROVER` unset, so the names tool proves with `r0vm`, or in-process when built with `local-prove`.

## Known limits
- After a public call from an app (such as a public Vest claim), Activity shows the estimated fee but not the fee paid. The transaction itself is fine.
- On a Basecamp without `delivery_module`, Basecamp asks for it before Names Wallet opens (install it from Basecamp's own catalog). Real Basecamps already have it.
