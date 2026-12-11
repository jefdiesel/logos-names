# Names 0.21.14 (app and module): from the official-token journey

The Vest token journey ran on the official testnet: Names 0.22 test build plus Vest 0.10.1, a TKNA schedule on Ag79c (scratchpad vt3). It found a general approval-sheet problem.

## Fixed
- **A call's sheet showed the fee from a dry run with another account (module + app).** The trial and fee were sized with the first public account. After the person picked another one under "Sign with", the sheet kept the first account's "about … at most …", and a set-up was charged 337,168 against "at most 279,297". The module now sizes the fee for each public account offered (up to 4, `call_fees_by_account`, as `fees`). The sheet and its balance check use the chosen account's figure.
- **The version footer covered a line, a button or a Copy link at 1280.** It's off at every width; Settings shows the version.
