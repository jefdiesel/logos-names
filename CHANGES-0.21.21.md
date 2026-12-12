# Names 0.21.21 (app, module and names tool): 0.21.18, 0.21.19, 0.21.20 and an independent security review's fixes, in one release

This build replaces 0.21.17, which is installed on both Basecamps. 0.21.18, 0.21.19 and 0.21.20 were never released on their own. CHANGES-0.21.19.md and CHANGES-0.21.20.md have the details.

## Privacy: less sent on its own (0.21.18)
- **No messaging network until it is wanted.** Names joins the messaging network only when messages are on for this device or Messages is opened. A registration alone no longer starts it.
- **The main name is read every 5-8 minutes, not every 30 seconds**, and a wallet with no funds is asked again every 3-5 minutes, not every 6 seconds.
- **Public accounts are never read together.** Each public account's balance is read on its own, a few seconds apart, so no single request names all of your accounts. First reads finish within 90 seconds. Your own Send re-reads only its accounts.

## Messages with RLN on (0.21.19)
- **Messages carry a rate-limit proof (RLN on),** so they keep working when relays start checking, and when another app has already started the messaging node with RLN on.
- **A messaging pass for this computer.** Names asks Logos's public free allocators first; our allocator for LNS name holders is the fallback, but it has no public address yet. Messages shows the pass's state: Active, In progress, Needs funds or Refused.
- **Sends wait for the pass** instead of failing, and an RLN failure is said in plain words.

## Sent changes, syncs and private calls (0.21.20, from the deal-room testnet spike)
- **No "not applied" for a transaction that can still land.** A change whose wait ends without its block is "not seen yet, still checking. Don't send it again." Names keeps checking its receipt, and the Send, private call or History line turns done or failed when the chain says so. The old message invited a second send of a private call that landed 3 minutes later.
- **New `names receipt <hash>`:** says whether a transaction applied, reverted with its fee charged, or isn't in a block yet.
- **A transaction that reverts is reported as failed, with the fee charged.** It is read from the receipt, since the wallet's dry run can say "applies" for a transaction that then fails.
- **A Send's status line follows the time.** "About 60 seconds" shows only in the first minute. After 2 minutes it says the network is slow and not to send again.
- **First syncs no longer fail with "Response is too big".** A range of blocks the sequencer refuses is read again in halves. New wallets sync 20 blocks at a time.
- **A private sender is no longer flagged as public in a call's plan.** The plan used to show the account as the sender in token transfers, but on chain the sender is a one-time alias. This reaches Basecamp's private calls only with a new proving tool (see Notes).
- **Activity: older networks' rows** now open from a link under the list. They used to be in a tab whose label wrapped onto its own line above current rows, where it looked like a heading for them.

## From an independent security review
- **Apps must be connected** before they can ask to store a file or folder, or to point a name.
- **A stored file is bound to its content:** its SHA-256 is checked before approval. `names chunk put --max-fee` refuses an upload whose estimated fee is over the limit.
- **The account that pays to point a name is the one the person approved.**
- **Subname accounts are derived correctly.**
- **A registration's reveal runs in the background without holding the wallet.**
- **Argon2 keys are worked out once per run** for the sites directory and market listings.
- **Private calls:** a message to your account that isn't a credit is refused, even when an app declares the program as a token.
- **`names open`:** a content type with control characters falls back to a safe type, and sealing a page refuses one.
- **Messages:** Retry after accepting a contact's new messaging key seals the message again to the new key.
- **`account_hint`:** a hint for an account the wallet holds and one it doesn't are queued the same way, so an app can't tell which accounts are held; the sheet says when it isn't held.
- **The chunk reader checks that the sequencer's answer is the transaction it asked for.**

## Notes
- **Private calls in Basecamp run on the downloaded proving tool (names 0.21.0).** The plan fix and the names tool's new wording reach them only when a new proving tool is published. The module's part works with the current tool: a private call that was sent stays "sent" until its receipt comes.
- **Our RLN allocator still has no public address,** so outside users get no fallback pass yet.

## Known limits
- The chain never says a transaction was dropped. One that never lands stays "sent" (or "sending" in History) until it is dismissed.
- Two cases that can't land aren't used yet to end the wait: a public change whose nonce was taken, and a private one past its validity window.

## Checked
- **Build** (Mac mini, `run-names34`, tree 0cd5df4): JS tests pass; names tool tests 225 passed; module tests 728 passed, 1 failed; render clean.
  - The one failure is `every_polled_call_answers_within_a_second_while_the_endpoint_takes_eight`. It times out waiting for `cli_accounts`. It fails the same way on names-privacy-0218 alone (36b38f0) and passes on names-rln-0219 (bbc7cd9), so it comes from 0.21.18 round 2's read plan and is not a regression of 0.21.19-0.21.21. It is noted, not counted.
  - `names-0.21.21.lgx` 75988c386a758867452c28b53097f9f525df3b023e0a2b8da3692c98a3bf8436
  - `names_ui-0.21.21.lgx` aec430bbb5910c1e38a3c097e899c1f574363f1e3aba07e653fd1edab344dd6d
  - names tool `names-lez04-02121` e074bf1b…07a2 (d5c691c9…4a4c as packaged in the app).
- **Live, official LEZ v0.4.1 testnet: syncs from block 0** with the 0.21.21 tool, on test wallets on the Mini's internal disk:
  - A copy of the kit's vest111 test wallet, still on the old batch of 100, reset to block 0: reached the tip (14167) in about 6 minutes.
  - The 0.21.17 tool on the same copy stopped at block 13200 ("could not catch up with the chain").
  - A fresh wallet from `names setup` (batch 20), reset to block 0: reached the tip in about 5 minutes.
- **Live: a public send** of 1,000 LEZ from the shared test account 4gqT…xwND to 7nKj…6SSW (`names wallet auth-transfer send`, the module Send's path): sent 22:30:45, in block 14167 at 22:31:48, fee 4,432. Nothing said "not applied" at any point. `names receipt 89cdd7c6…ddf3` says "applied … ran in block 14167; fee paid: 4432".
- **Not checked live:** the private sender plan (it needs a proving build of the tool; checked with unit tests only), and a send that is slower than the wait (the testnet was fast; checked with unit and module tests).
