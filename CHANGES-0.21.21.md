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
(filled in after the build and the live checks)
