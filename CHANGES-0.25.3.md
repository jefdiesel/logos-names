# Names 0.25.3 (app and module): Send says what is wrong with an address

Built on Names 0.25.2 (`06e2f12`). The changes are in the app; the module only has the new version number, and the names
tool inside stays 0.24.4. Install the app and the module together.

## Fixed
- **A Logos Blockchain address pasted into a LEZ or token Send was looked up as a name.** Send now says at once that it is a
  Logos Blockchain address, for LOGOS on the main chain, and to ask for their LEZ Receive code instead (or to pick Logos
  Blockchain under From to send LOGOS to it). Review stays off, and no name is looked up.
- **A LEZ account in a Logos Blockchain Send** (Public/…, lez:…, an account ID, an initial key) now says it is a LEZ account,
  and to pick a LEZ account under From.
- **An account followed by its 64-character public key was refused.** Send now takes it when that key is the account's own:
  its initial key is made from the public key, and the payment goes to that account by it. A key that doesn't belong to the
  account is refused as before.
- **A name that couldn't be read said "the payment reads it again when it is sent", while Send it stayed grey.** It now says
  the name's account couldn't be read, so this can't be sent yet, and has a Check again button.
- **"To the name's public account"** shows only when you pay a name. Paying an account or a key says "to that public account".

## Known limits
- Names on Android gives its LEZ address alone on LEZ 0.4.1 (its wallet doesn't show a public key), so a first payment to a
  new phone account still needs the phone's initial key. Names on Android needs a change to show it.
- A public key is taken only if it is the account's first key; any other key is refused.
- Not tested: a real payment to a phone's account and key, and this app on Linux.
- The known limits of 0.25.2 still apply.
