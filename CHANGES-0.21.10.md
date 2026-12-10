# Names 0.21.10 (app and module): fixes from round 6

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

- **A chain rollback read as money that arrived (module).** In round 6 the testnet took an account back past its own commit and then forward again (nonce 62 → 61 → 62). The module's balance watch logged the fee coming back as "Arrived +230,088". A rise that is exactly what one of the account's own sends from the last 30 minutes took out is now taken as that send being undone, not as an arrival. (activity.rs `rolled_back`)
- **"Reveal refused" for a reveal the network didn't answer.** Such a try now reads "Step 2 for <name>: no answer from the network", saying the name shows as Registered if it got through, and that otherwise step 2 is asked again by itself.

## Known, not changed
- That rollback charged 562,032 instead of 230,088 and kept no commitment. The commit row still shows -230,088, as the wallet reported it. The testnet's sequencer did this; it was seen once.
