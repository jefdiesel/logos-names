# Names 0.26.2 (app and module): what the network did, said as it is

- **Registering.** The test network sometimes replaces a block it has already shown. When the block that held
  step 1 of a registration was replaced and the step was refused the second time, Names still said "done" in Activity and
  dropped the registration. Now Activity says it wasn't taken, the name says what happened and what it cost, and
  "Register again" starts it again in one press.
- A registration that has been seen on the chain is no longer dropped because one read didn't find it: Names keeps it
  and goes on looking.
- **Get test LEZ.** The page notices the balance within half a minute of the network having it, and watches for ten minutes.
  Asking again before it shows says that it was sent and is on its way. A real second ask is still refused.
- **Messages** are sent at a larger size, because Logos messaging holds small ones back for about ten seconds and
  passes larger ones on at once. Older Names versions and the phone app read them as before.
- **Apps that write one entry on your name** ask once instead of twice. An app can ask for "your main name" without
  knowing it: you see the app, the name, the entry and its value, and the app learns the name only if you approve.
- When an app asks through its engine, Names shows the app's own name ("Somewhere", with the engine's id below it) and
  goes back to its window. Before, Basecamp showed two error boxes. If nothing with a window belongs to it, you stay
  in Names.
- Messages no longer logs a "binding loop" warning.

Known limits:

- Activity checks again after a replaced block only for step 1 of a registration, not for payments and other changes.
- Registering with the names tool on the command line is as before.
- A phone's own messages are still sent at the small size, until its app does the same.
- When the network makes no block for minutes, step 2 of a registration waits for the next one. Sent into such a gap it
  would be refused and still charged.
