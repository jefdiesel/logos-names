# Names 0.23.8 (app, module and CLI): a token Send is never left half done

## Changed
- **Multi-step token sends finish in one job.** The names tool checks the fee payer for every step before step 1, keeps waiting for preparing steps (token account set-up, top-up from the receive address, recipient receive address) for up to 20 minutes wall clock (`PREP_WAIT_S`), re-reads the token account on chain before sending the transfer, and sends the transfer in the same job once covered. If a run stops before the transfer, sending again re-plans from chain state and does only what is left.
- **History follows the transfer, never a top-up.** The module parses multi-step progress into the job's `send` field, marks a History row `failed` with `not_sent: true` when a send stops before its last step, and reads touched accounts (main, token account, recipient) again right away.
- **App copy, fees, and duplicate guard.** Review shows an honest fee estimate for public token sends (including the main account's reserve), warns when main LEZ is between `about` and `need`, and refuses when below `about`. Running jobs show the active step, not-sent failures stay amber/red with clear copy without clearing the form, balances re-read at 5 s / 15 s / 40 s and when a step lands, QML `QVariantList` places render properly in Assets, and `sendStillWaiting` blocks repeating a send whose transfer is still waiting for its block.

## Known limits
- The chain gives no "dropped" signal. A top-up that never lands ends "Not sent" after 20–30 min; sending again re-plans.
- A block dropped after the transfer was sent (15362–15363) still shows "done, in block N" for a block that was replayed later. Not a Send fault.
- When the tool can try calls first (`r0vm` present), the real fee reserve is far below 5.41M; Review's "needs up to" is the upper bound, which is why it warns and doesn't refuse.
- While a top-up waits (up to about 30 min) the wallet can't start another send: one token job at a time.
- Slow steps that each land just inside their own wait can push a four-step send near the module's 45 min stop. If the job is stopped while the transfer waits, it is still followed as "not seen yet", never "didn't go through".
