# Names 0.24.1 (app and module): one approval for a store and its LNS name

## New
- **One approval for a ChunkTech store and its LNS name.** A `calls` request can carry one follow-up: an LNS name and its `cid` record, used once, within 30 minutes. The sheet shows it under "Then, with the same approval". When the same app later sets that record, it goes through with no second sheet and no extra access step. ChunkTech 0.5.1 uses it; older ChunkTech keeps the two-step flow.
- Module reads for apps that wait instead of asking again: `intent_status(ref)` (the state of the app's own intent request) and `tx_landed(hash)`. Capabilities: `follow_ups`, `intent_status`, `tx_landed`.
- **The main public account is pre-ticked** on payment and call sheets (`transfer`, `call`, `calls`, `set_text`). The person can still pick another.
- **Back to the app that asked.** After an answer, Names returns to the asking app. A request opens the page it is about: a name request opens that name, payments and calls open Activity, NFT requests open Collectibles. A page target the app can't show is refused and logged (`names_ui: bad page target`), and the name's page or Wallet home opens instead.

## Fixed
- **Slow blocks are not failures.** A sent transaction is waited for up to 4 minutes before it counts as unconfirmed, and "sent, waiting for a block" is amber, not red. A send while the last one from the same account is still waiting says so plainly ("Your last send from … is still waiting for a block").

## Known limits
- On a Basecamp without `delivery_module`, Basecamp asks for it before Names Wallet opens (install it from Basecamp's own catalog). Real Basecamps already have it.
- "Make a new account" in a wallet restored from its recovery phrase can hand out an account the wallet used before. Fixed in the next version.

## Tested
- Unit tests: module (cargo, CI) and every `basecamp/*.test.mjs` (tidy.test.mjs's two older failures excepted).
- The signed files (names 5791b72f…, names_ui 5c9f3206…) with ChunkTech 0.5.1 (8e21fbc5…) and chunktech_core 0.1.0 on a fresh Basecamp 0.4.2 test copy with a funded test wallet on the LEZ testnet (2026-12-16): installed through Package Manager; a ChunkTech store of a new file with a new LNS name asked for **one** approval with the main account pre-ticked; Names went back to ChunkTech 6 s after approving; no second sheet and no red line during the 16 minutes of slow blocks; the name registered with `cid` equal to the stored file, and the gateway page served the same bytes.
