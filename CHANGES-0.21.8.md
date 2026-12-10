# Names 0.21.8 (app only; module stays 0.21.7): fixes from round 4

Round 4 rechecked 0.21.7 on the official LEZ v0.4.1 testnet at 1280, 700 and 390 px (scratchpad nt5, nt6).
Confirmed fixed in 0.21.7:
- The Make main fee row ("Recorded where to pay …", -337,968, the same as the receipt).
- Send at 390, and Pay from this updating the header and From at once.
- No "Send it" for a name that's unread or takes no payments.
- The deed and the NFT note at 390.
- The failure row.

## Fixed
- **A reveal the network didn't answer was held as refused for 30 minutes.** In the overnight outage, a reveal timed out ("could not reach the sequencer", "tls connection init failed"), was held back for 30 minutes a try, and landed hours late. Such a reveal is now asked again at the next check; only a real refusal waits. (logic.mjs `revealRetrySoon`)
- **The Names row kept a past "Finishing at 03:02".** The progress line was built without the time, so the "Step 2 is due…" line never showed. (logic.mjs `pendingRowSummary`)
- **A stale red reveal problem stayed under a name that is registered and main.** A held name doesn't show a finished registration's problem.
- **A sequencer that didn't answer a commit** ("it didn't answer within 60 s") is looked for on the chain, not reported as "wasn't registered".
- **Connected apps after Pay from this.** The notice names the connected apps that keep paying from the accounts they were shared, and says how to change that.
- **Layout at 700 and 390:**
  - The reveal-failure row puts Retry/Dismiss under its text.
  - Connected apps' accounts sit on their own line above Remove access.
  - The Search name shrinks before it breaks mid-word.
  - Activity titles take two lines instead of losing the name.
- **Which account:**
  - Send's From names the public account.
  - Activity's "from your public account" says which one.
- An app's "Sent for …" notice no longer follows to other wallet screens.

## Known, not changed
- An app call that settles after it was sent keeps the trial run's "fee about …": the module has no reader for a transaction's paid fee yet.
- An app call is approved in Names, but the Program Registry app signs its own entries with the lezreg wallet (by design of program_registry).
