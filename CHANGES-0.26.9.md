# Names 0.26.9: receiving an NFT with nothing but its link

- "Receive an NFT" is always there in Collectibles. Paste the link the sender copied in Logos Pioneers, and Names reads the program and the collection from it. Nobody types a program ID.
- The program where Logos Pioneers, its games and Zombies keep their NFTs is listed from the start on the public LEZ testnet. It can't be removed there, and it isn't listed on any other network.
- A link to any other NFT program is checked on the chain first: the program must be there and must have that collection. Names then calls the program unknown and shows its whole ID, on the page and again on the sheet, before anything is signed.
- "NFT programs on this network" takes the same link.
- Pictures kept on LEZ (`cid://`) now show, such as those of Logos Pioneers and its games. PNG or JPEG, at most 1 MiB. The size is read before the file is, and the file is checked against its address.
- In a narrow window the Welcome page, "Browse LNS sites" and Collectibles fit again.
- For app builders: `nft_program_add` takes a collection's link and checks it on the chain (busy until the chain answered). By ID alone it takes only a program that runs the same code as one the network lists. `nft_programs` says `built_in`. The network table has `programs.nft_collections`.
