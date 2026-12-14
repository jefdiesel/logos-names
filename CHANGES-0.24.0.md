# Names 0.24.0 (app and module): Basecamp intents for LEZ sends

## New
- **Names Wallet provides two Basecamp intents (LEZ-INTENT-SPEC v1).** An app declares `uses` and calls `logos.request`; Basecamp passes the request to the wallet the person picks, and the answer comes back the same way. Apps no longer need Names-specific calls, or a `connect` first.
  - `lez.transactions.send`: up to 32 public program calls, sent in order with one approval; later calls can carry an earlier call's signed hash (`refs`). Filed as a `calls` request.
  - `lez.tokens.send`: LEZ or a token, to an account or an LNS name. Filed as a `transfer` request.
- The approval sheet says the app asked through Basecamp and sees no account until approval; a token send's memo is shown as the app's own words (it is not put on chain).
- Module (names_ui only): `intent_calls`, `intent_transfer` (check the network against the wallet's sequencer `getZoneId` and that the app's `ref` isn't standing), `intent_find`. A batch can carry `stop_at`: no call starts after it, and the rest are skipped with a plain reason.
- A token send to an LNS name is filed to the public account the name gives at that moment; the sheet shows the name and the account. A name that isn't registered, or takes only private payments, is answered `failed`.
- **A payment request now carries its transaction hash** (`tx` in `request_status`): the last one its job submitted, done or failed. Before, only batches and private calls had it.
- names_ui answers one intent at a time, within 9 minutes; a batch filed for an intent starts no call after 6 minutes. A failed or partial send is shown first, and the app is answered when the person closes it.

## Fixed (headless matrix on testnet, 2026-12-14)
- **No late failure sheet.** When the 9-minute limit answers the app for a failed send nobody closed, its failure sheet closes too. Left open, it came back over unrelated approvals half an hour later (it shows whenever no approval is up). The reason stays in History.
- **One paying account is pre-ticked.** A payment or call sheet with only one account that can pay or sign ticks it. Access, private-account and bridge sheets still tick nothing new; a risky request still needs its own tick.
- **"No accounts yet" said only when true.** A wallet with accounts but none set to pay from was told it had no accounts. The payment sheet (an intent's or an app's) now says: "No account is set to pay from yet. Pick the account to pay from: Settings > Accounts > Pay from this." Approve's hint points at that line instead of asking to choose an account that isn't shown.

## Known limits
- Names signs only the shapes its `calls` request takes: the signer's own account of the program first, LEZ balances, the program's own derived accounts, the clock and the token program. Other shapes are answered `bad_request`.
- No `to` for private recipients, and no memo on chain (v1).
- Six minutes at about 60 s a block is about 4 calls per request (ChunkTech: 3 pieces and a manifest).

## Tested
- Unit tests: module (cargo, CI), `basecamp/intent.test.mjs` (payload checks, mapping, answers), `basecamp/logic.test.mjs`.
- Offscreen render of the two intent sheets.
- Headless matrix on the LEZ testnet with ChunkTech 0.5.0 (Basecamp 0.4.1 test copy, 2026-12-14), all ten steps
  passed: a small file stored by intent and read back, the same `ref` again (same answer, no sheet), cancel in
  Basecamp, reject in Names, a 1.6 MB file through Names directly, a token send by intent to an account and to an
  LNS name, no wallet (`unavailable`), wrong network, bad payloads (unknown field, 33 calls: `bad_request`), and a
  lost answer recovered by `ref` (paid once).
- Re-check of the three sheet fixes (8b81c6fe, Mac packages): the only paying account was pre-ticked and the send
  confirmed; a refused send's failure sheet closed at the 9-minute limit and didn't come back over a later send.
- The signed files (names 881cd086…, names_ui 01c1a135…) installed as an upgrade from 0.23.10 on a Basecamp
  0.4.2 test copy holding copies of a real Basecamp's apps; after a restart: no refusals, the app opens.
