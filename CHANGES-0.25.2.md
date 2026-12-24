# Names 0.25.2 (app and module): fixes from four testers

Built on Names 0.25.1 (`bdffc7e`). The changes are in the app; the module only has the new version number, and the names
tool inside stays 0.24.4. Install the app and the module together.

## Fixed
- **Closing Names while the recovery phrase was on screen lost the phrase without a word.** The Wallet page now says it was
  never confirmed and takes you to making a backup file, until you confirm the phrase or back up.
- **A taken name could show "Available" for a moment.** It shows only once the registry has answered. Until then Names says it
  is reading, and if the name can't be checked it says so, with Check again. Short names show as reserved at once.
- **Receive gave a new account's address, which its first LEZ payment is refused by.** It now gives the initial key and says
  why, and switches to the address once that payment is seen. Copying your own account anywhere else in Names does the same.
- **Receive's QR code** now has the form Names on Android reads, and Send accepts the address-and-key text the phone app copies.
- **A free name shows its price and term with an empty wallet too**, how much is missing, and how to go on. Register waits
  until the price is read.
- **Backup:** a long file path no longer pushes Settings off the window. The form asks which wallets only when you have two.
- "Register a name" lights up Names in the menu, not Settings.

## Known limits
- A phrase lost this way before 0.25.2 can't be brought back, and that wallet gets no notice: make a backup file in Settings.
- After the first payment, Receive can take 5 to 10 minutes to switch to the address. The key keeps working meanwhile.
- "Get test LEZ at nameswallet.app/lns" still stands in two older places. That site registers a name for you; it doesn't fill
  your wallet.
- Checking a name takes you to Search when the answer comes, whatever page you are on by then.
- Not tested: restoring the backup on another computer, scanning the new QR code with a phone, and this app on Linux.
- The known limits of 0.25.1 (Names Remote, messages) still apply.
