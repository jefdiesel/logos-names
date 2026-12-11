# Names 0.21.20 (app, module and names tool): a sent change is "not seen yet", never "not applied"; first syncs no longer fail; a private sender stays private in the plan

Built on 0.21.19 (names-rln-0219) with names-privacy-0218's round 2 merged in. Everything in CHANGES-0.21.19.md still holds. The three fixes come from the deal-room testnet spike of 2026-12-11 (reviews/DEAL-ROOM-DESIGN.md, section 9).

## Fixed
- **Names said "not applied" about a transaction that then landed (names tool, module).** In the spike, `private-call send` said "the transaction was not applied ... Nothing was spent ... ask again" at 15:23:22; the transaction landed in block 13809 at 15:26:35. Asking again would have sent it twice. The chain gives no "dropped" answer (the sequencer keeps a change it hasn't taken, and its sequencers take turns), so the end of a wait proves nothing.
  - The names tool now ends such a wait with "not seen yet, still checking: <hash> was sent and is in no block yet after N s. It may still land, so don't send it again; check it with `names receipt <hash>`." It never puts "was not applied" on top of that, for any command (name registrations, transfers, tokens, NFTs, the board, program calls, private calls, ChunkTech).
  - The LEZ wallet's own give-up inside `names wallet` ("Transaction not found in preconfigured amount of blocks") is told the same way.
  - ChunkTech's upload no longer sends a piece again while the first one may still land.
  - New `names receipt <hash>`: applied (and its fee), reverted (and the fee charged), or not seen yet.
  - **Module:** a private call that was submitted and not seen to fail stays open as "sent", with its transaction, and a History line "sending". The module reads its receipt and makes it done or failed. Before, the module marked it failed ("the private call didn't go through"). This keys on the job's `submitted <hash>` line, so it works with the proving tool Basecamp has now (names 0.21.0) and its old words too.
  - **Module:** a Send whose job ended before its block keeps its History line "sending" and is settled by its receipt, instead of showing failed.
- **A transaction that reverts is reported as failed, with the fee charged (names tool, module).** In the spike, the wallet's dry run said "applies" for deposits that then failed on chain and were charged (S3). After every send the names tool reads `getTransactionReceipt`: a revert prints `fee paid: N` and says "its fee of N was charged and nothing else applied". An app's call that reverts is now told "it was sent and failed on chain; its fee was charged", not "the wallet couldn't send it"; the Names app's record keeps the fee.
- **The first sync of a wallet failed with "Response is too big" (names tool).** `getBlockRange` of 100 blocks (the wallet's default batch) passes the testnet's 10 MiB reply limit near block 13165, and the sync stopped there. Every block read now halves a range refused as too big, down to one block, and keeps the smaller size; this works for existing wallets as they are. New wallets are written with a batch of 20 blocks.
- **A private sender showed as public in the plan (names tool).** For a private deposit (S2), `private-call plan` said `account_public: true`, which the module refuses unless the app sets `reveal_account`. The plan replays the call with the private account as a public one, so the vault's token program recorded the account itself as the sender of `Transferred`; on chain the proof presents a private sender under a one-time alias. The plan now leaves out the account where it is only that sender: a publication's sender, and the `from` of the token and NFT programs' `Transferred` events. Anything else that names the account still makes `account_public` true.

## Notes
- **The plan fix and the names tool's new words reach Basecamp's private calls only with a new proving tool.** Private calls run on the downloaded proving tool (`prover_tool.json`: names 0.21.0). The module's part (following a private call as "sent") works with it now. Until a new proving tool is published, private deposits from a deal app are still flagged `account_public`.
- `account_public` is in the approval digest; plan and send run on the same tool, so an approval stays valid.

## Known limits
- The chain gives no "dropped" answer. A change that never lands stays "sent", or "sending" in History, until it is dismissed. Two cases where it is known not to land are not yet used: a public change whose signer's nonce has moved past it, and a private one past its validity window (spike S5).
- `account_public` leaves out only the sender fields it can read (publications, and token/NFT `Transferred`). Another program's event that records its sender still flags a private sender as public, which is safe but blocks the call until that program's event is known too.

## Checked
(filled in after the build and the live check)
