# Names 0.22.0 (app, module and CLI): Logos's token program, swap and faucet

Names moves to Logos's official token program, `FWX7CE…aK2Y`. The old program, `DtFUN7…8BzD`, can still be read, and the app labels it as the older program. This release includes 0.21.12.

Tested live on the official LEZ v0.4.1 testnet with the 0.22.0 CLI:
- **Faucet claims:** 10,000 TKNA and 10,000 TKNB (blocks 12770 and 12771).
- **Swap:** 1 TKNA for 0.993 TKNB on pool `3n5gKM…kHA5`, exactly as quoted (block 12776).
- **Send:** 5 TKNB to another account's ATA. The ATA was created first, and the amount was read back from the chain (blocks 12777 and 12778).

## New
- **Token program.** The network profile's `programs.token` is FWX7CE, and `legacy_tokens` lists DtFUN7.
  - A Wallet Provider SDK sheet for a token on the older program names it as such.
  - Assets lists holdings from both programs.
  - Send accepts `<program>/<definition>`.
- **Holdings, created automatically.** Each token gets a hidden public token account per wallet. The ATA is the receive address, and a send tops the token account up from the ATA when it is short.
- **`names token claim <definition>`.** Takes test tokens from Logos's faucet (`token_mint_authority`), once per 24 hours per token.
- **`names swap quote` and `names swap`.** These use Logos's AMM, through its own core crates pinned at the deployed commit (`lez-programs` 1a549ea9).
  - The swap creates the token accounts it needs and moves the ATA balance in.
  - The default slippage is 1%, and the swap expires after 10 minutes.
- **Whole-token amounts.** The profile gains `tokens`, in the shape of Logos's AMM registry (`symbol`, `name`, `definitionId`, `decimals`). For a listed token, quote, swap, claim, send and list show "1.5 TKNA (1500000000000000000 base units)". The lez-testnet profile lists TKNA, TKNB and COLLATERAL at 18 decimals.

- **Assets is listed by token, not by account** (Jef, 2026-12-11).
  - There is one row for each token an account holds: LEZ, private LEZ, TKNA, Pepe. The token is named with its symbol and its balance is in whole units. The account is "your TKNA account", and its short address has a copy button beside it.
  - A private row has a lock icon; hovering over it shows "Private". The words "only this wallet sees it" are gone.
  - Accounts holding nothing have no row. If nothing is held anywhere, the main account's LEZ row stays, so Receive still has an address.
  - Clicking a row opens Send, Receive and History for that account. Move, Get test LEZ, Stop watching and Copy token address are there too.
  - The module's `get_config` gains `tokens`, the profile's known tokens, on the profile's own chain only. The app reads decimals and symbols from it.
  - "Tokens you added" now lists only added tokens that are not held yet, since held ones are rows of the list.

- **Add a token gives the token an account of its own.** The main public account stays for LEZ and is never offered for set-up. "Make a new account for <token>" is offered unless an account already holds the token.
- **An app can ask for a signer (`prefer`).** There is a new `propose_call_with(program_id, accounts_json, instruction_hex, summary, options_json)` with `{"prefer": "Public/<id>"}`, and the feature `call_prefer` (asked by logos-fa for Vest, whose claim and cancel calls have no signer entry). A `"signer"` entry of `accounts_json` may also carry `"prefer"`. It names the account holding the token the call spends. The SDK's `proposeCall` takes `options.prefer`. The sheet ticks that account when the app was given it, and the person still chooses. Wallets before 0.22 ignore the key. A misplaced or malformed `prefer`, or two different ones, is refused.

- **The network's own token program is named on token sheets.** When the Program Registry has nothing to say, the token program is named from the profile ("The network's own token program, named by its network profile", or an older one). This replaces "Unknown: the Program Registry isn't installed".

- **Whole-token amounts on the sheets and in Activity.** A token sheet's "Send 1.5 TKNA" and Activity's token moves ("-0.25 TKNA") use the profile's decimals and symbol for a listed token. Any other token shows its base units and its own name, as before.

- **Swap in the Names app.** Assets has a "Swap tokens" panel for the tokens the profile lists, on public accounts.
  - You pick what you pay with (the account its Assets row shows), the token you get and an amount in whole tokens, then press "Get a quote".
  - The quote shows: you pay, you get about, at least (1% price move allowed), the pool fee and the price impact. A high impact is flagged.
  - Any edit clears the quote, and Swap signs exactly the "at least" shown.
  - The module runs `cli_swap_quote` and `cli_swap` (feature `swap`). All amount maths is in Rust.
- **`names swap` options.** `--input-account` and `--output-account` choose the accounts (the Names app passes the ones Assets shows). `--min-out` signs exactly the minimum the person agreed to, and stops before sending anything if a fresh quote is lower.

- **Tokens sent to you show on Assets.** A token sent to one of your accounts waits at that account's receive address for the token (its ATA, from Logos's ATA program in the profile's `programs.ata`). Until now Assets never read it.
  - Assets now reads each account's ATA for each profile token and lists a balance there as the token marked "received". This includes accounts never funded with LEZ.
  - The main account's received tokens can be swapped: the names tool moves them to the token's own account first.
  - The main account's received tokens can be sent too (the names tool tops up from the ATA). Another account's received tokens can't be sent or swapped yet.

- **Send in whole tokens.** For a token the profile lists, Send takes a whole amount such as "1.5". The module turns it into base units and refuses too many decimal places. History shows the send as "1.5 TKNA".

## Fixed
- **Wrong options in an error.** When no public account is the default, the error now names the command's own option (`--claimant`, `--payer`, `--account`) and `names module account-use Public/<id>`. It used to suggest options that `token claim` does not have.
- **Swap help.** It said `<decimal>`; amounts are base units, and the help now says so.
- **The native balance-access line on a sheet.** It now says that the program can pay LEZ into the account or take LEZ from it (wording by logos-fa). It used to say only "may move LEZ out", even for a claim that pays in.

## Known, not changed
- **Amounts are typed in base units.** Whole amounts are only displayed.
- **`names token list` shows only the default account's ATA.** Other accounts of the wallet are not listed.
- **There is no Swap screen in the app yet.** Swap is in the CLI only for now.
- **The app can't move an ATA balance into the account's own holding yet.** Some programs, such as Vest's create, spend only from the account's own holding. A send to an account that already holds the token goes straight into that holding.
