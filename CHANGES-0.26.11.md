# Names 0.26.11: what your account holds, now

This version changes the app. The module under it is names 0.26.10, which the app installs with. 0.26.9 and 0.26.10 of the app were never published, so these notes cover them too.

Names reads each of your public accounts by itself, 5 to 10 minutes apart, so that the network can't tell they belong together. That stays. But money that had arrived showed late, and someone with enough LEZ could be told they had too little.

- Refresh in the Wallet reads your main account at that moment. An account's own page has a Refresh too. Each reads that one account; your other accounts keep their own times.
- "Updated" says when the balances shown were read. When your other accounts were read at another time, it says both.
- Registering a name: the account that will pay is read when the page opens, and again before the page says it holds too little. Until then it says "Checking…". If the network doesn't answer, it says when the balance was last read.
- When the account holds too little, the line right under it says so, with the time of the read and "Check again". A press reads that account at that moment and ends in the new time, or says that the network didn't answer.
- A new account with no LEZ has the same line at the top of "Add LEZ to register", and the page says how long LEZ that arrives can take to show by itself. When a press finds LEZ, the page moves on to registering.
- The register page shows one balance for an account everywhere: in its row and in the lines under it.
- Send, and the sheet for another app's request, say when a balance that is too small was read, with "Check again".
- An account that hasn't been read yet is no longer said to have no funds.
- Test LEZ: when the faucet refuses, Names shows the faucet's own reason. If the address refuses your connection before the faucet is asked, it says that.
- On LEZ 0.4, Send never names a private account under From, and "Add a token" names the right network.
- Search, Settings, Posts, "Add a token", Staking and the NFT sheet fit in a narrower window.
- In a narrow window the amounts on the Wallet page, an account's page and its History are no longer cut off.

What the network can learn from the new reads: that someone is looking at that account then. If you pick one paying account and then another on the register page, both are read within a short time, and the network's server could guess that they belong together.

## Also new since 0.26.7 (made for 0.26.9)

- "Receive an NFT" is always there in Collectibles. Paste the link the sender copied in Logos Pioneers, and Names reads the program and the collection from it. Nobody types a program ID.
- The program where Logos Pioneers, its games and Zombies keep their NFTs is listed from the start on the public LEZ testnet. It can't be removed there, and it isn't listed on any other network.
- A link to any other NFT program is checked on the chain first: the program must be there and must have that collection. Names then calls the program unknown and shows its whole ID, on the page and again on the sheet, before anything is signed.
- Pictures kept on LEZ (`cid://`) now show, such as those of Logos Pioneers and its games. PNG or JPEG, at most 1 MiB. The size is read before the file is, and the file is checked against its address.
- In a narrow window the Welcome page, "Browse LNS sites" and Collectibles fit again.

## For app builders

- `wallet_check` also takes `"Public/<id>"`, one public account of this wallet (feature `account_check`), and answers `{reading, fresh, account, balance, at}`. Names app only.
- `bridge_net_balances`: each account has its own `read_at` and `height`. `native_at` is there when its LEZ was read later than that. `wallet` rows have `at`.
- `nft_program_add` takes a collection's link and checks it on the chain (busy until the chain answered). By ID alone it takes only a program that runs the same code as one the network lists. `nft_programs` says `built_in`. The network table has `programs.nft_collections`.
