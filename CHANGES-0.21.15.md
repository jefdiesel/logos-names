# Names 0.21.15 (app and module): from the 0.21.13 recheck

The recheck (scratchpad nt12) confirmed the 0.21.13 fixes on chain:
- **A Register stopped mid-send loses nothing.** Basecamp was stopped right after "Asking the wallet to sign…", and the commit landed anyway. After a restart, Names still listed the registration, and step 2 went out by itself.
- **Payer and Register.** The cold-start payer is right, and Register is off while step 1 is on the chain.
- **Make main** shows its fee before the press.
- **Account IDs** show whole on the send sheet at 390 and 700.

## Fixed
- **A step 1 that finished after Basecamp stopped had no Activity row (module).** When its step 2 lands, a "Committed" row is added, marked "finished while Names was closed; its fee wasn't read".
- **A Register stopped before anything was sent waited 12 minutes** ("handed to the wallet; the chain is slow"). Since 0.21.13 a commit is kept before it is sent, so one that isn't kept after two reads was never sent. The app now says so after about 50 seconds: "wasn't sent… Nothing was charged. Press Register again."
- **Search said only "Available", with a greyed-out Register, while step 1 was on the chain.** A line now says why.
- **The Make main label was cut at 390.** It's shorter now ("may cost about …").
