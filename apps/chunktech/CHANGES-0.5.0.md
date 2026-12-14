# ChunkTech 0.5.0 (app): pay through any LEZ wallet

## New: the Basecamp intent `lez.transactions.send`

- ChunkTech asks Basecamp for the send (LEZ-INTENT-SPEC v1) instead of calling Names Wallet. Basecamp
  passes it to the LEZ wallet the person uses (Names Wallet 0.24.0 provides it), which shows its own
  approval and answers with each transaction's hash. ChunkTech Core works out the CID from the
  manifest's hash, as before.
- A file that fits one request (3 pieces and a manifest, about 1.3 MiB) always goes this way. A
  bigger file goes through Names Wallet's direct `calls` request when Names Wallet is installed (one
  approval, up to 15 pieces a block). Without Names Wallet it is sent as several requests one after
  another, 4 pieces each; the last carries the manifest with the earlier pieces' hashes written in.
- No LEZ wallet installed: "Install a LEZ wallet to store this file, such as Names
  Wallet", with the Names Wallet download and App Manager buttons. The last request and answer are kept (`lastIntent`) for support.
- A Names Wallet older than 0.24.0 doesn't take the intent: ChunkTech then asks it directly, as 0.4.2 did.
- Cancelled in Basecamp's prompt or in the wallet (Basecamp answers both `cancelled`): "Not sent: it was cancelled, in Basecamp or in your wallet. Nothing was stored."
- ChunkTech Core stays at 0.1.0. The LEZ Wallet (`lez_core`) path built for 0.5.0 earlier is removed.

## Known limits

- Publishing a folder and pointing an LNS name still need Names Wallet.
- A request a wallet answers only in part (some calls sent) ends the store; Store on LEZ starts the
  file again, and the pieces already sent stay on LEZ, paid.
- Several requests for a big file means several approvals, about 4 minutes each at LEZ testnet's
  60 s blocks. Scoped grants in Basecamp would let one approval cover them (asked of Logos in the spec).
- The network is the LEZ testnet zone (`52a0e231…`); a wallet on another network answers `failed`.

## Tested
- `node apps/chunktech/logic.test.mjs` (plan, params, hash patching, answers, status for the core).
- The params ChunkTech builds pass Names Wallet's own intent checks (1, 3, 10 pieces; under
  Basecamp's 4,194,304-character payload limit).
- Offscreen renders: Names present, no Names, waiting, done, no wallet, cancelled, folder without Names.
- Headless matrix on the LEZ testnet with Names Wallet 0.24.0 (Basecamp 0.4.1 test copy, 2026-12-14), all ten
  steps passed: a small file stored by intent and read back (sha matched), the same `ref` again, cancel in
  Basecamp, reject in Names, a 1.6 MB file through Names directly and read back, no wallet ("Install a LEZ
  wallet"), wrong network, bad payloads, and a lost answer recovered by `ref` (paid once).
- The signed file (chunktech 8c1fd1fc…, with chunktech_core 0.1.0 f69e25c4…) installed as an upgrade from 0.4.1
  on a Basecamp 0.4.2 test copy holding copies of a real Basecamp's apps; after a restart: no refusals, the app
  opens.
