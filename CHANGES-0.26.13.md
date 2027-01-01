# Names 0.26.13: a wallet with a name is no longer told it has none

Your main name is a setting of each computer. After restoring a wallet, or when Names was closed while a name was being registered, a wallet can hold a name without having a main name. Names then said "No name yet", and Messages said "Get an LNS name first". Somebody could have paid for a second name.

- It now says "No main name yet", and Messages lets you press the name to make it your main one, with the cost said first.
- While your names are still being read it says "Looking for your names…".
- With no name on this computer, it says how to add one you already have. The network keeps no list of names, so after restoring from the recovery phrase alone you type the name once.

- If you ticked "Turn on messages" while registering and Names was closed before the name was yours, that was forgotten. It is now kept: Names asks again, with "Turn on" and "Not now". Nothing is sent by itself.
- Adding a name this wallet doesn't hold now says so: free to register, or somebody else's. It used to offer "Register" for both.
- When an app asks for a private call that one of your public accounts signs, the approval now says who really pays the fee. It said the signing account pays, also when your private account did. The fee line was right.

This needs the module names 0.26.11, which the app installs with.
