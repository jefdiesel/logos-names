# Names 0.21.7: fixes from Names Wallet round 3 (on the released 0.21.6)

Round 3 ran every journey at 1280, 700 and 390 px on the official LEZ v0.4.1 testnet (results: scratchpad nt1, nt2; board names-wallet tab).

## HIGH
- **A registration could vanish.** When the wallet call timed out ("async callMethod timed out"), it was taken as a plain failure, said once on whatever page was open, and the Names row disappeared. Timeouts are now looked for on the chain (never sent twice) and busy answers retried; a real failure, or a commit that never shows, stays as a row in Names with its reason until dismissed. (logic.mjs `commitFailure`, `commitFailedLine`; Main.qml `registerFailed`.)
- **Make main paid a fee with no Activity row.** Making a name main also writes the account people pay it at (the `pay` entry, one network fee) through a background job that was never listed. The job now has an Activity row ("Recorded where to pay <name>") that settles with its fee and hash, and the Make main line says the fee may be paid. (lib.rs `sync_main_name_pay_address`.)

## MEDIUM
- Send review fits 390 px (its buttons wrap; the card ran 24 px past the window).
- After "Pay from this", the wallet header and the Send sheet's From show the new paying account at once; the review's From names the account.
- Make main right after a registration waited for the chain itself instead of saying "not registered".
- The NFT deed page fits 390 px (the card was a fixed 320 px).
- Search and Profile read the name again once it is registered (they kept "Available").

## LOW
- An app call's Activity row shows its fee (paid, or "fee about …" from the trial run); its token moves were already there.
- A fact's sentence on an approval sheet is read whole at 390 (the call's fee line was cut at 3 lines).
- No "Send it" while a name's account is unread or the name takes no payments.
- A "… copied." line doesn't follow to other wallet screens.
- The Names row's NFT note sits beside the card in its own column (squeezed at 700, overlapping at 390).
- A just-registered name keeps its lower case in sentences.
- Connected apps: the app's name on its own line (it showed "v…" at 390).

## Known, not changed
- Accounts have no nicknames on LEZ 0.4.1 (Rename is hidden by design).
- Save profile's "Asking the wallet to sign…" line is only on its own page.
- Watch's placeholder and line break mid-word at 390.
