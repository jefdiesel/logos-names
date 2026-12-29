# Names 0.26.5: a real Profile page, phones on your Wi-Fi, and calmer messages

This is everything since 0.25.3 (0.26.0 to 0.26.4 were test builds). The module, the app and the names tool inside
(0.26.4) all changed. Install the app and the module together.

## New
- **Profile.** Your banner, picture, display name and bio in one place, shown as others see them. Choose a photo: Names
  crops it and makes it small enough to live on your name. One Save for everything. With several names, switch between them there.
- **Banners.** A wide picture across the top of your name's page.
- **Other apps can send you straight to your Profile.** They can't fill anything in.
- **Nearby phones** (Settings, off by default): phones on your Wi-Fi can use this computer as their Logos node, with your
  usual online nodes (Share my network) or with nodes that connect to nothing else on the internet (Local only).
- **Messages:** A− and A+ change the size of the text. Drag over any part of a conversation and copy it. The page gives its
  space to the conversation.

## Fixed
- A registration whose block the test network replaced is no longer called done: Names says what happened and offers Register again.
- Opening Names no longer says in red that a name isn't yours while your names are still being read.
- Messages sent at a small size were held back by the network for about ten seconds; they now go at once.
- Messages says "Other network" when another app started Basecamp's messaging elsewhere. Before, it said "Sent" though nothing arrived.
- An app that writes one entry on your name asks once, not twice, and its sheet waits calmly while the name is read.
- A backup file restores where Names had only written its settings file, and a phrase restore that worked is no longer said to have failed.
- A colour typed without `#` works.
- Saving says that it is saving, and that it can take minutes when the chain is slow.

## Known limits
- **A profile with one of the new pictures can be read by every version, but older ones can't change it:** Names up to 0.25.3 and the
  names tool up to 0.24.4 refuse any change to that name until its pictures are removed.
- On Linux, choose a PNG or a JPEG. HEIC, WebP and other kinds work on a Mac only.
- When the test network makes no blocks, a save waits for the next one. Don't send it again.
- Nearby phones: anyone on the same Wi-Fi can connect, not only paired phones, so use it on your own Wi-Fi only. It keeps the
  chain on this computer (several GB, and growing), and starting can take several minutes. Not tested: a phone in Local only.
- Activity checks again after a replaced block only for step 1 of a registration, not for payments and other changes.
