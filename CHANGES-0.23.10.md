# Names 0.23.10 (app, module and CLI): token totals right after a pool step

## Changed
- **A pool job re-reads the token accounts it moves tokens through (round 3 E-b).** Adding to a pool first moves a token from the receive address into the wallet's own token account, then into the pool; removing brings tokens back into those accounts. `cli_pool` now names the wallet's own token accounts of the pool's two tokens (`token_accounts` in names.json) as `touched` on its Activity entry, and `entry_public_accounts` includes `touched`, so they are read again while the job runs and as soon as it ends, with the paying account. Round 3 saw the TKNB total stay 2 above the chain after a pool add because that token account was last read between the two steps.

## Known limits
- The official testnet's blocks come about 1-2 minutes apart and irregularly, while a public commit or reveal is valid only 60 s after the time it claims. Register waits for a fresh block before each step, so a step can take a few minutes; a step the chain still refuses is charged its fee and Register works again. (Jef, 2026-12-13: keep the 60 s window.)
- Sends that settle inside the tool's wait show their block in the done line, but their History row has no block number.
- The chain gives no "dropped" signal, so a followed send that never lands stops polling after 30 minutes and leaves its amber wait line.
- JEF-3 and JEF-4 stay paused: reads keep the 0.23.8 timing.

## Tested
- Unit tests (app, module); the pool step on a Basecamp test copy with the signed files before release (PUBLISHING.md step 3).
