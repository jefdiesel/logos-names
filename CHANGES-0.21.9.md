# Names 0.21.9 (app only; module stays 0.21.7): fixes from round 5

Round 5 rechecked 0.21.8 on the official LEZ v0.4.1 testnet (scratchpad nt7). Confirmed fixed:
- The progress line changes by itself to "Step 2 is due…" once the time passes.
- Make main right after a registration landed waits for the chain, and its fee row matches exactly (-337,968).
- Send's From and Activity name the paying account.
- Activity titles, the Search heading and the Connected apps row fit at 390.
- No stale red line under a held name, and no stray "Sent for …" on Send.

## Fixed
- **The Register panel started at another account than the one marked Pays.** It picked the first funded account (4J7b) while 4gqTip paid, and briefly said "Not enough to finish". It now starts at the paying account; a pick the person makes stays. (logic.mjs `payingIndex`)
- **A registration gave up after 4 minutes of a busy wallet** with "wasn't registered: The wallet is busy; still working." It now waits up to about 15 minutes for a wallet that is catching up with the chain. If the wallet is still busy after that, the line says nothing was sent or charged and to press Register again.
- **The Pay from this result showed only in the page's one status line,** at the bottom of Settings, where it could be replaced. It is now also shown above the accounts.
- Send's From has the account id on its second line, which wraps, so 700 and 390 show it.
- The Register panel no longer says "reveal within 1 minute". That window is the transaction's time check, not a deadline; a reveal 9 minutes late was accepted.

## Known, not changed
- After a copy of the wallet had been closed for days, the reveal went out about 9 minutes late while the wallet caught up (the module's `held()` read waits for the CLI's account sync). It landed and was accepted.
- At 1280 the footer can overlap a long waiting line.
- The left nav can show several highlighted items.
