# Names 0.24.2 (app and module): no empty pages, no false alarms

## New
- **The Register page is never empty.** With no wallet, an unfunded public account or no public account, it says what to do next, with a button ("Create my wallet", "Get … test LEZ", "Open Wallet").
- **Prices show their unit and what your account has.** For example: "Price for 1 year: 5,000,000 LEZ, plus a network fee of about 2,349,000 LEZ." and "Your account has … LEZ (needs about … LEZ including fee hold)". When the account is short, the page offers the faucet and a shorter term that fits ("Use 30 days (… LEZ)"). The Register button is never grey without a reason under it.
- **The proving tool is an ordinary setup step**, and each token's address is shown on its row.

## Fixed
- **Send to a name no longer uses an old answer.** The module answers a slow name read with its last value marked "updating". The app now waits for the fresh answer ("Checking <name>…" on the Send button) before it shows where the payment goes, so a registered name is no longer shown as "takes no public payments". An unregistered name says "<name> isn't a registered name." The same wait now applies to name search, Register, NFT names, pay-by-name requests from apps and the name board.
- **No false "wasn't sent" on a registration still going.** "Not sent" shows only when a known job has ended and its first step is not on chain. When the app can't know, it says "…Look in Activity before registering again."
- **A slow faucet answer is not a failure.** If the faucet's reply times out after the request was sent, the app shows amber ("Asked the faucet. Test LEZ usually arrives in a minute or two.") and watches the balance for up to 4 minutes ("Arrived: +… LEZ."). Red only when the request could not be sent or the faucet refused.
- **Token set-up shows one result line**, and an old error is cleared when you try again.
- "Make a new account" in a wallet restored from its recovery phrase skips accounts the wallet used before (the 0.24.1 known limit), also for a new token account and a wLEZ wrap.
- Wording: "the bridge test network" is now "the LEZ testnet" everywhere.

## Known limits
- On Linux, the proving tool card says the tool is "Checked against the fingerprint built into this app", but this build has no Linux fingerprint for it yet. The Mac check is real.
- On a Basecamp without `delivery_module`, Basecamp asks for it before Names Wallet opens (install it from Basecamp's own catalog). Real Basecamps already have it.

## Tested
- Unit tests: module (cargo, CI) and every `basecamp/*.test.mjs` (tidy.test.mjs's two older failures excepted); Qt render of the changed screens (no new QML warnings; the four old `usedbeforedeclared` notes in logic.mjs remain, harmless).
- Build: Linux on GitHub CI (run 49825053687); macOS on our own Apple-silicon Mac with the same steps as the macOS workflow, because GitHub gave that run no Mac runner. Both from build commit f07a5674. The Mac packages have the same file lists and library links as the CI-built 0.24.1.
- The signed files (names 33150b84…, names_ui 90eb6f39…) with ChunkTech 0.5.1 (8e21fbc5…) and chunktech_core 0.1.0 on a fresh Basecamp 0.4.2 test copy with a funded test wallet on the LEZ testnet (2026-12-16), all PASS: installed through Package Manager; the Register page before typing explains what to do; for a new 12-letter name the page showed "Price for 30 days: 100,000 LEZ, plus a network fee of about 2,349,000 LEZ." and the account's balance against what it needs; the registration took 16 minutes with no red and no "wasn't sent" while it waited for blocks, and the name resolves; a 1,000 LEZ send to `nameswallet` showed "Checking nameswallet…" (disabled) until the lookup ended, then the right account, and was done in 31 s; an unregistered name said "… isn't a registered name."; a ChunkTech store with a new name still needed one approval with the main account pre-ticked, went back to ChunkTech, and the name's cid record and gateway bytes match the file.
