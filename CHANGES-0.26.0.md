# Names 0.26.0 (app and module): nearby phones

The Names module and app change; the names tool inside doesn't. Install the app and the module together.

## New
- **Settings, Nearby phones: phones on your Wi-Fi can use this computer as their Logos node.** One choice, off by default:
  - **Share my network:** the usual online Logos Blockchain and messaging nodes also serve nearby phones.
  - **Local only:** both nodes run without connecting to any other node on the internet.
- While on, Settings shows a code to scan in Names Wallet on the phone (Settings, Connections, Connect to a phone), what each
  node really does, how many devices on your Wi-Fi are connected (another computer running Basecamp counts too), and Stop. A phone paired once finds this computer again by itself.
- Off is as before: nothing starts, and an upgrade never turns it on. Before the first start Names says that the node keeps
  the chain on this computer, which takes several GB and grows.

## Fixed
- **Send says what is wrong with an address, from Names 0.25.3:** a Logos Blockchain address in a LEZ or token Send (and the other way
  round), an account with its public key, and a name that couldn't be read. All of CHANGES-0.25.3.md is in this version.
- **A backup file restores where Names had only written its settings file.** That file is moved aside, never deleted.
- **A phrase restore that worked is no longer said to have failed.** Welcome also says which phrases give the same accounts.
- A wallet with one name and no main name offers Make main, with its fee.
- A name check that ends while you are on another page keeps its answer there, and no longer opens Search.

## Good to know
- Anyone on the same Wi-Fi can connect to these nodes, not only paired phones. Use it only on your own Wi-Fi.
- Local only covers the Logos Blockchain node and messages, not the rest of the computer. Names, balances and sends on LEZ
  still need the internet. The Logos Blockchain node can still ask an internet time server (pool.ntp.org) for the time. A connected phone that is itself online can pass messages on to the internet.
- The Logos Blockchain node gives phones its blocks only about an hour after each start; Settings says so meanwhile.
- Tested on Macs. A Pixel 10 paired with an earlier build of this version. Not tested: this version's packages on Linux, a phone in
  Local only, and a paired phone coming back after a restart.
- Starting it can take several minutes when it already has many blocks: it reads them all first (on a slow disk about 25,000
  took 8 to 14 minutes, and 72,000 took 46; on a fast disk
  about 100,000 took 4). Settings says it is starting.
- Messages change mode only when Basecamp is opened again. Until then Settings says how they really run, and the code leaves
  them out.
- Local only never stops a Logos Blockchain node that Names didn't start without asking: mining stops with it.
- Your node's own settings (`user_config.yaml`) and its keys are never changed. Names uses its own files beside them.
- In Send, "That initial key belongs to another account" shows only once an amount is filled in, and says "initial key" also when a
  public key was pasted.
- With Share my network the messaging node keeps one identity instead of a new one at each start, so that a paired phone
  finds it. Others on the messaging network can see that it is the same node.
