# Names 0.25.1 (app and module): connect your phone

Built on Names 0.24.5 (`d504c43c`). The names tool inside stays 0.24.4 (unchanged). Install the app and the module
together.

## New
- **Settings > Your phone > Connect a phone.** Names Wallet on Android scans a QR code; both show the same six digits;
  you choose what the phone may do. Both choices start off:
  - see the balances of the accounts you pick;
  - ask for payments. Each one opens the usual approval sheet on this computer. The phone never gets a key and can't
    send anything by itself.
- **Change, Pause, Resume or Disconnect** a phone at any time. Pausing or disconnecting rejects what it still waits for.
- A payment that was approved is followed across a restart, and the phone hears how it ended.
- It runs over Logos Messaging, so this computer needs a name with messages on, and Names open. Protocol:
  `docs/remote/REMOTE-V1.md`.

## Fixed
- **Messages could stay on "connecting" for good.** While the messaging node was still starting, Names asked it to start
  again, and that made it stop. Names now waits for the start to finish. (0.25.0, never published, and older versions have this.)
- **Register could end without sending anything and say it was handed to the wallet.** The first registration on a
  computer downloads a 61 MB list; that used up the time for the send. The list is now its own step, and a registration
  that ended before the send says that nothing was sent.
- **Step 2 on a slow network.** It is asked for again within seconds instead of every 30, and the line says what it waits
  for (it said "the wallet is busy").
- **"Check the wallet again" on the register page** reads the chain, not a balance saved up to 10 minutes ago.
- **Activity** has a row for turning on messages and for profile, text record and page changes. They cost a fee and
  weren't listed.
- **An open Activity page updates by itself.** A payment stayed on "Sending…" there until Refresh was pressed.
- **Paying an account that is new on LEZ** from an app's or the phone's request now says what to do: its first payment
  needs its initial key. (The sheet said to paste a key, with nowhere to paste it.)

## Known limits
- Names must be open on the computer; an answer takes a few seconds, or longer when the messaging network is slow.
- One phone app connects to one computer.
- Not tested yet: restarting the phone, or losing Wi-Fi, while it is connected.
- On Linux we tested that both packages install and that the module loads. We haven't seen the wallet itself open there: our test PC's
  processor is too old for Logos's messaging-pass module.
- The computer needs a messaging pass. In our test on 2026-12-23 a brand-new wallet got one free from Logos's public
  service in about 2 minutes; earlier that day the same service didn't answer, so it may not always be there.
- The phone app sends without a messaging pass. The network accepts that today; if it starts to require one, the phone needs an
  update.
- On a slow or stalled network, step 2 of a registration waits for a fresh block.
- Board posts, likes and hides still have no row in Activity.
