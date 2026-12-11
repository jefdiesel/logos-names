# Names 0.21.12 (app and module): fixes from round 8

Round 8 rechecked 0.21.11 on the official LEZ v0.4.1 testnet (scratchpad nt10), on a heavily loaded Mini (load 9–17, Spotlight indexing the data disk). Confirmed:
- A Send made while a Register waits no longer turns the Register red while the Send is pending.
- Search shows a just-registered name as yours, with no live Register button.
- The first Pay from this keeps its result line and the paying row in view at 390 and 700.
- The registration's fees matched the sheet (2,348,624 against "about 2,349,000").

## Fixed
- **A reverted commit's fee had no Activity row (module).** The commit was included on chain but reverted: its fee was charged and nothing else applied. The row said "look in Activity for any fee", but there was none. The module now logs "Step 1 for <name> reverted on chain", which says the fee was charged and to register again.
- **A reveal stopped after 20 s was held as refused for 30 minutes.** "The names CLI took more than 20 s and was stopped" now counts as no answer, so step 2 is asked again at the next check.
- **Five red "Refused" rows for reveal tries the network didn't answer.** They now read "No answer · tried again", in a plain colour.
- **Retry showed a red mark for "The wallet is busy; still working."** Busy and no answer are now shown as waiting.
- **The Search heading broke inside the name at 390** ("reightvkqz / m"). It now stays on one line and shrinks to fit.

## Known, not changed
- **Twice now (rounds 6 and 8), the testnet charged a commit 562,032 and later gave part back (+331,944, net -230,088).**
  - In round 8 the commit was "included but reverted".
  - Names now logs the reverted commit. The later rise is the testnet's own doing and isn't explained in Activity.
- **A heavily loaded machine makes the wallet answer late.** Steps took minutes, and step 2 needed a retry.
