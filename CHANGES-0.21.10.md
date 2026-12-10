# Names 0.21.10 (app only; module stays 0.21.7): fixes from round 6

Round 6 rechecked 0.21.9 on the official LEZ v0.4.1 testnet (scratchpad nt8). Confirmed:
- The Register panel starts at the account marked Pays, at every width, with no "Not enough" flash; only that account was charged.
- After Pay from this, the next Register panel starts at the new paying account.
- The result line shows above the accounts at 1280.
- Send's From names the account at 700.
- The new timing words show.

## Fixed
- **Registering a name again after a failed reveal held its step 2 for 30 minutes.** The earlier attempt's refusal and its red line were kept. A new Register now clears both.
- **"couldn't reach the network" for a reveal with no step 1 on the chain.** "…landed on this network" matched the network check, so the row offered a Retry that can't work. It now says that step 1 isn't on the chain, that its fee was spent, and to register again.
- **Pay from this at 700 and 390.** The list re-sorts with the payer first, which left the result line and the row above the window. The page now scrolls them into view.
- **Send's From at 390.** The second line is the account id alone, so it fits.

## Known, not changed
- In round 6 a commit's account went back a nonce and then forward again on the testnet (62 → 61 → 62), charging 562,032 instead of 230,088 with no commitment kept.
  - The module's balance watch took the rollback for an incoming payment ("Arrived +230,088") and kept the -230,088 commit row.
  - This is rare (seen once); a module change, left for the next module release.
- When the sequencer doesn't answer, a reveal is logged as "Reveal refused" in Activity even if it lands on the next try (module).
