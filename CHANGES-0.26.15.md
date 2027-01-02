# Names 0.26.15: an app's call goes out once

**Please update if you use apps that send through Names, such as Vest, ChunkTech or Logos Map.**

In Names 0.26.7 and earlier, something you approved for an app could be sent twice:

- **One call:** if Basecamp closed or crashed in the seconds while it was being sent, Names asked you to approve the same request again after the restart. If you did, it could go out twice. With an app that pays LEZ, you could have paid twice.
- **Several calls under one approval:** if Basecamp closed while one of them was being sent, Names sent that one again by itself after the restart (0.23.6 to 0.26.7). Our own apps that do this pay only the network's fee twice; another app's calls may cost more.
- **No answer from the network:** the app could say that Names couldn't send it, although it may have gone through.

Your own payments and names, made in Names itself, don't go this way. We know of nobody this happened to. If Basecamp closed on you while you were approving something, look at the app and at History before you do it again.

Now:

- Names writes down what it is about to send before it sends it. After a restart it looks on the chain for it and never sends it a second time.
- If nobody can say how it ended, Names says that it may have gone through, and History keeps that line.
- How it ended can still be read when you open Basecamp only the next day.

Also new:

- After a while away, Names shows that the wallet is catching up and how far it is. Before, it said "busy". It also reads ahead: a week away took 4 to 5 minutes in our tests.
- Names' helper programs end when Basecamp is gone: 1 to 3 seconds after quitting, a forced quit or a crash. Left ones could keep the wallet busy for minutes after a restart. A send under way is still finished, also when Basecamp goes away in the second it starts.
- Registering a name works while the network's server is behind. Names says why the second step waits.
- A registration you started that wasn't sent is said once after reopening, instead of being lost.
- From 0.26.8 to 0.26.14, which were never published: balances read when you ask, receiving an NFT from its link, pictures kept on LEZ, a wallet with a name no longer told it has none, and one way less to crash Basecamp. Details are in the notes of 0.26.9, 0.26.11, 0.26.12 and 0.26.13.

Known limits:

- A wallet a week behind still takes minutes to catch up. Changing the account waits until it is done.
- If Basecamp closes before a call was written down as sent, it may have been sent or not. Names then says so and leaves the check to you.

Install the module first, then the app. Both are signed by LNS, one file each for Apple-silicon Macs and Linux.

For app builders: a `failed` request can carry `outcome`, `unknown` or `not_sent`; see WALLET-API.md, also for what older versions answer after a restart.
