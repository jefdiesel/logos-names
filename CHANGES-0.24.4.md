# Names 0.24.4 (app and module): one shared prover for all Logos apps

## Changed
- **One shared prover folder.** Names Wallet now looks for RISC Zero's prover (`r0vm`) first in `~/.config/logos-prover/risc0-3.1.0/r0vm`. Logos Pioneers' next release (0.7.0, not out yet) is built to use the same folder, so a computer will need only one copy for both apps, whichever app installed it. Names Wallet's old copy in `~/.config/logos-names/bin/r0vm` still works and is reused. A prover of the wrong version counts as missing, so one installed for another version never breaks this release.
- **The 78 MB download is gone.** Installing the proving tool used to download a 78 MB names tool built to prove on its own. The proving-tool card now keeps a names tool that can already prove. Otherwise it puts an `r0vm` already on the computer into the shared folder (Names' own copy, or one Logos Pioneers downloaded; a link stays a link, a file is copied), or it downloads RISC Zero's own `r0vm` 3.1.0 archive (52 MB on Mac, 54 MB on Linux) and checks its SHA-256 fingerprint before installing it. The new file is written under a temporary name and renamed into place, so two apps installing at once can't leave a broken copy. An existing link (such as a guard wrapper) is never replaced.
- **Real Linux fingerprints.** The Linux download now has a real fingerprint built in (it was a placeholder before), so the Linux tool card's "checked against the fingerprint built into this app" is now true.
- **The names tool says 0.24.4.** `names --version` and the tool inside Names Wallet now carry the release's version (they said 0.23.10 since December 14), so Names Wallet replaces an older tool it installed with the one it comes with, which is the one that looks in the shared folder. The old tool is kept beside it as `names-lez04.0.23.10-bak`.

The 0.24.3 private-call fix is unchanged: private calls leave `RISC0_PROVER` unset, so the names tool proves with `r0vm`, or in-process when built with `local-prove`.

## Tested
The signed files (build commit 4fbceaaa; `names-0.24.4.lgx` db7a9732…, `names_ui-0.24.4.lgx` 72df9115…) on fresh Basecamp 0.4.2 test copies on our own Mac, on the official testnet, on 23 December 2026. Basecamp ran with no RISC Zero settings and a plain PATH, so the app found the prover only where it looks itself.
- **Upgrade from 0.24.3** with `r0vm` 3.1.0 already in `~/.config/logos-names/bin`: after installing 0.24.4 the names tool said 0.24.4 (the old one kept as `names-lez04.0.23.10-bak`), private proofs were available at once, and pressing the proving-tool card downloaded nothing and left that `r0vm` as it was. Nothing is put in the shared folder in this case, because the names tool already finds that `r0vm`. (Logos Pioneers 0.7.0 is built to look in Names' folder too.)
- **Blank home** (no `r0vm` anywhere): the card downloaded RISC Zero's 52 MB archive, checked it and installed `r0vm` 3.1.0 in `~/.config/logos-prover/risc0-3.1.0/` in 11 seconds. A second press reused the same file.
- **A copy from Logos Pioneers:** with the shared folder emptied and only a Pioneers copy of `r0vm` 3.1.0 in Basecamp's `module_data` (where Pioneers 0.6 downloads it), pressing the card copied it into the shared folder in 6 seconds, downloaded nothing, and private proofs were available.
- **A real private send** of 1,000 LEZ from a public test account to a private one, made by the names tool inside 0.24.4 on that blank home: proven with the `r0vm` in the shared folder (about 4.6 minutes), included in block 27,621 (transaction fa7dfaaa…), and the private balance went from 1,021 to 2,021.
- **A send to a name:** 1,000 LEZ to `nameswallet` from the app, done in block 27,612 (transaction 269ba4bc…, fee paid 4,432).
- No QML errors in either copy.
- **Linux:** the CI tests on Ubuntu passed (786 module tests, including the new shared-prover ones, and the names tool's tests), and the Linux archive's fingerprint and layout were checked. It was not run in a real Linux Basecamp: our Linux test boxes' processors are too old for the Logos modules.

## Known limits
- The card's running line says "Downloading the proving tool…" for a few seconds even when it only keeps or copies a prover that is already there.
- After a public call from an app (such as a public Vest claim), Activity shows the estimated fee but not the fee paid. The transaction itself is fine.
- On a Basecamp without `delivery_module`, Basecamp asks for it before Names Wallet opens (install it from Basecamp's own catalog). Real Basecamps already have it.
- In Names Wallet on LEZ 0.4, Send is public only, so the private send above was made with the names tool itself. Private calls from apps (such as a Vest private claim) run the same tool and find the prover the same way, but none was run for this release.
