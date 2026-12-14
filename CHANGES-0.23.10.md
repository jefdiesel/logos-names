# Names 0.23.10 (app, module and CLI): token totals right after a pool step

## Changed
- **A pool job re-reads the token accounts it moves tokens through (round 3 E-b).** Adding to a pool first moves a token from the receive address into the wallet's own token account, then into the pool; removing brings tokens back into those accounts. `cli_pool` now names the wallet's own token accounts of the pool's two tokens (`token_accounts` in names.json) as `touched` on its Activity entry, and `entry_public_accounts` includes `touched`, so they are read again while the job runs and as soon as it ends, with the paying account. Round 3 saw the TKNB total stay 2 above the chain after a pool add because that token account was last read between the two steps.

## Known limits
- The official testnet's blocks come about 1-2 minutes apart and irregularly, while a public commit or reveal is valid only 60 s after the time it claims. Register waits for a fresh block before each step, so a step can take a few minutes; a step the chain still refuses is charged its fee and Register works again. (Jef, 2026-12-13: keep the 60 s window.)
- Sends that settle inside the tool's wait show their block in the done line, but their History row has no block number.
- The chain gives no "dropped" signal, so a followed send that never lands stops polling after 30 minutes and leaves its amber wait line.
- JEF-3 and JEF-4 stay paused: reads keep the 0.23.8 timing.
- On a pool whose other side holds very few base units (the test TKNB/wLEZ pool holds 48 wLEZ), the planned amount for that side can round below what the pool asks, and the step reverts with its fee charged. Entering the small side's amount instead works.
- When a pool step stops halfway (its first move landed, the pool step didn't), the token stays in the wallet's own token account. The TKNB total is right, but the split on the Send screen still counts it under the receive address (seen in the 0.23.10 re-check: 9,783 + 2 shown as 9,785 + 0). A send of the whole amount from the receive address then comes up short.

## Tested
- Unit tests (app 1,422 checks, module) in CI at c79dab56; Mac and Linux packages from runs 49189645111 and 49189647958, signed and installed on a Basecamp 0.4.1 test copy (upgrade from the signed 0.23.9).
- Pool adds on the official testnet through the app, the TKNB total compared every 10 s with the chain's receive holding **plus** the wallet's own token account:
  - an add that landed (block 16611): the app showed the new total within 10 s of the step ending, and kept it;
  - two adds whose pool step stopped halfway: the total matched the chain throughout (the split is the known limit above).
- Not tested: Linux; a pool remove.
