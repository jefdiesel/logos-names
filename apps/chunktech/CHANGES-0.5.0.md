# ChunkTech 0.5.0 (app) and ChunkTech Core 0.2.0

## New: pay with Basecamp's own LEZ Wallet when Names Wallet isn't there

- When Names Wallet doesn't answer and LEZ Wallet (module `lez_core` 0.8.0 or later) does, ChunkTech
  offers "Pay with LEZ Wallet": choose one of LEZ Wallet's public accounts, press Check the fee, and
  ChunkTech shows its own approval screen (account, transactions, fee from a dry run, balance).
  Nothing is sent before Approve and send.
- ChunkTech Core makes every LEZ Wallet call itself and sends the upload one transaction at a time:
  pieces in order, each waited for in a block, then the manifest with the pieces' hashes. It carries
  on after ChunkTech or Basecamp restarts.
- A send LEZ Wallet didn't answer is marked stuck and never sent again by itself; "Send it again"
  asks first.
- Get test LEZ asks the faucet Names Wallet uses for the chosen account (once per account).
- LEZ Wallet locked: "Open LEZ Wallet and unlock it, then press Try again".
- With both wallets installed, Names Wallet stays the default; nothing changes on the Names path.
- The dry run is the gate. If LEZ Wallet can't sign the program call, ChunkTech says so in plain words
  and offers nothing to approve.

## Known limits

- lez_core signs for any module while LEZ Wallet is unlocked, and it never asks the user itself.
  ChunkTech's approval screen is the only prompt. Reported to Logos:
  https://github.com/logos-blockchain/logos-execution-zone-module/issues/94
- Paying through LEZ Wallet needs a lez_core release that contains logos-execution-zone-module
  c4a403d ("let every account mention authorize"). lez_core 0.8.0 (the current Logos release) and a
  0.8.1 built at its version bump don't have it: the wallet drops the signer, every program call
  fails, and ChunkTech says "This LEZ Wallet version can't sign program calls yet".
- Pointing an LNS name at a file still needs Names Wallet (it registers names and signs their
  records). The CID works without it.
- LEZ Wallet sends one transaction at a time and waits for each block, so a big file takes much longer
  than through Names Wallet (up to 15 pieces per block).
- Old lez_core (0.4.x, the earlier LEZ Wallet) is never asked to send; ChunkTech asks for LEZ Wallet
  0.8.0 or later.
