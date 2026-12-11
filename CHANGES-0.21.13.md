# Names 0.21.13 (app and module): fixes from the journey round

The journey round ran every main Names journey on the official LEZ v0.4.1 testnet with Names 0.21.12 and Vest 0.10.0 (scratchpad nt11, vt1).
- Every amount matched the chain exactly: register, Make main, send by id and to a name, a profile save, Receive (its QR decodes), Search, Settings, Assets.

## Fixed
- **A commit's secret was kept only after its send returned (module).** Basecamp stopped during a send, the commit landed and cost its fee, and nothing could reveal it. The secret is now kept before the commit is sent, as the reveal's already was. It's dropped only when nothing of the commit stands (refused, reverted, never sent). One that may have gone through stays for the next ask to look for.
- **Make main charged a fee with nothing said beforehand.** The link now reads "Make main (may cost a fee of about …)".
- **Search offered Register for a name whose step 1 was already on the chain.** It's now off.
- **The first Search after opening could start the Register panel on the wrong account.** The automatic pick ran while balances were still being read, stayed on the list's first account, and never ran again. It now waits for the balances, starts from the paying account, and a pick the person makes stays.
- **"The names CLI took more than 20 s and was stopped" on step 1** is now looked for on the chain, not reported as "wasn't registered".
- **A name's account on the send sheet was cut at 390 and 700.** IDs get up to 5 lines on a narrow page.

## Known, not changed
- The version footer can cover a line at 1280.
- Browse LNS sites overflows at 700.
- My names shows one raw ISO date.
- An Arrived row is dated when it was noticed.
