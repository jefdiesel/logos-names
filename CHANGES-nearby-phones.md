# Nearby phones (app and module)

The Names module and app change; the names tool inside doesn't. Install the app and the module together.

## New
- **Settings, Nearby phones: phones on your Wi-Fi can use this computer as their Logos node.** One choice, off by default:
  - **Share my network:** the usual online Logos Blockchain and messaging nodes also serve nearby phones.
  - **Local only:** both nodes run without connecting to any other node on the internet.
- While on, Settings shows a code to scan in Names Wallet on the phone (Settings, Connections, Connect to a phone), what each
  node really does, how many phones are connected, and Stop. A phone paired once finds this computer again by itself.
- **No Wi-Fi around:** the computer can make its own (macOS Internet Sharing, which the person turns on in System Settings).
  Its name and password, typed once in Names, go in the code while that Wi-Fi is on, so one scan joins it and connects.
  Names keeps the password in its own private file on this computer and never shows it again; whoever sees the code can join.
- Off is as before: nothing starts, and an upgrade never turns it on. Before the first start Names says that the node keeps
  the chain on this computer, which takes several GB and grows.

## Good to know
- Anyone on the same Wi-Fi can connect to these nodes, not only paired phones. Use it only on your own Wi-Fi.
- Local only covers the Logos Blockchain node and messages, not the rest of the computer. Names, balances and sends on LEZ
  still need the internet. The Logos Blockchain node can still ask an internet time server (pool.ntp.org) for the time. A connected phone that is itself online can pass messages on to the internet.
- The Logos Blockchain node gives phones its blocks only about an hour after each start; Settings says so meanwhile.
- Starting it can take several minutes when it already has many blocks: it reads them all first (about 25,000 took 8 to 14 minutes on a
  slow disk). Settings says it is starting.
- Messages change mode only when Basecamp is opened again. Until then Settings says how they really run, and the code leaves
  them out.
- Local only never stops a Logos Blockchain node that Names didn't start without asking: mining stops with it.
- Your node's own settings (`user_config.yaml`) and its keys are never changed. Names uses its own files beside them.
- With Share my network the messaging node keeps one identity instead of a new one at each start, so that a paired phone
  finds it. Others on the messaging network can see that it is the same node.
