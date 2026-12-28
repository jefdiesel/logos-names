# Names 0.26.3 (app and module): a calmer approval sheet

- When an app asks to write one entry on your name, the sheet no longer shows a red error while Names is still reading
  the name. It says "Checking your main name…", and the button waits. Red is only for a real problem.
- That read no longer waits behind the wallet's longer reads after Basecamp starts, so the sheet should be ready sooner.
- The sheet says "Shared with this app" under an account only when you have shared it with that app.
- If your wallet's accounts can't be read, the sheet says so. Before, it said that someone else held the name.
