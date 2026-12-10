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

## 0.22.0: older token programs
- **Approval sheet labels (`provider::token_trial`).** When a program call reaches one of the profile's older token programs (`programs.legacy_tokens`), every token line on the approval sheet names it (for example, `Your VESTTEST (older token program DtFUN7…8BzD): 10 → 5`) and the token identity line names that older program rather than the network's current one.
- **Assets reads and shows older holdings (`bridge_net::read_with`, `logic.mjs`, `Main.qml`).** Balance reads on the profile's own chain read each account's holding under the current token program first and each legacy token program after it, tagging rows with `program` and `older: true|false` and keeping definition names cached per program (while still reading the older single-program cache file). The LEZ 0.4 Assets card labels older rows with "older token program".
- **Sending an older balance (`propose_transfer`, `provider_transfer`, `cli_token_send`).** Token transfers accept the profile's older token programs on the profile's own chain and home zone (when no custom `token_program` is set), carry that program into the request as `token_program`, and send with it at approval; unknown programs and off-chain legacy sends are refused, and a user-set `token_program` keeps its existing behaviour.
- **Added-token lists (`tokens_added`, `forget_token`).** The module reads added tokens under the current token program key and each legacy key together (with older entries labelled in Assets), while new additions always go under the current token program key only.
