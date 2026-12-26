# Names 0.25.3 (app and module): Send says what is wrong with an address

Built on Names 0.25.2 (`06e2f12`). The changes are in the app; the module only has the new version number, and the names
tool inside stays 0.24.4. Install the app and the module together.

## Fixed
- **A Logos Blockchain address pasted into a LEZ or token Send was looked up as a name.** Send now says at once that it is a
  Logos Blockchain address, for LOGOS on the main chain, and to ask for their LEZ Receive code instead (or to pick Logos
  Blockchain under From to send LOGOS to it). Review stays off, and no name is looked up.
- **A LEZ account in a Logos Blockchain Send** (Public/…, lez:…, an account ID, an initial key) now says it is a LEZ account,
  and to pick a LEZ account under From.
- **The phone app's LEZ Receive code was refused.** Send now takes an account followed by its 64-character public key, as the
  phone app copies it, when that key is the account's own: the payment goes to that account by its initial key. A key that
  doesn't belong to the account is refused as before.
- **A name that couldn't be read said "the payment reads it again when it is sent", while Send it stayed grey.** It now says
  the name's account couldn't be read, so this can't be sent yet, and has a Check again button.
- **"To the name's public account"** shows only when you pay a name. Paying an account or a key says "to that public account".

## Known limits
- A phone account that has already sent a payment may copy its current key instead of its first one. That pair is refused;
  send to its Public/ address alone, which is enough for an account that has been paid before.
- Not tested: a real payment to a phone's account and key, and this app on Linux.
- The known limits of 0.25.2 still apply.
