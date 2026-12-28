# Names Remote v1: a phone paired with Basecamp

A phone (Names Wallet for Android) is paired with one Basecamp by a QR code. It can then read what
the person allowed, and ask for payments that the person approves **on the computer**, in the
approval sheet Names already has. The phone never gets a key and can never approve anything.

## Transport

Frames use the Names Messages identity (X25519) and inbox topic each side already has. Messages must
be on, on both sides. The first byte is `0x10`; Names Messages uses `0x01`/`0x02`, and every older
build drops an unknown first byte. Frames are never stored, shown, counted or notified as chats.

    frame  = 0x10 ‖ ephPub(32) ‖ nonce(24) ‖ XChaCha20-Poly1305(key, nonce, ad = first 57 bytes, plain)
    key    = HKDF-SHA256(ikm = X25519(eph, recipient) ‖ psk(32), salt = ephPub ‖ recipientPub, info = "names/remote/v1/frame", 32)
    plain  = senderPub(32) ‖ auth(32) ‖ bodyLen(u32 BE) ‖ body(UTF-8 JSON object) ‖ zeros, to 512, 2048 or 8192 bytes
    auth   = HMAC-SHA256(HKDF-SHA256(X25519(sender, recipient), salt = "", info = "names/remote/v1/auth", 32),
                         first 57 bytes ‖ senderPub ‖ bodyLen ‖ body)

Send every frame at 8192 (Names 0.26.2; the phone should do the same): the Logos delivery node often
holds messages under about 2 KB for 10 to 12 s. All three sizes are read, whatever the body's length.

Refuse: any other plain size, nonzero padding, a bad `auth`, a body that isn't a JSON object, a
low-order public key. `testdata/remote_vectors.json` pins all of it (good and bad frames).

## Pairing

    QR   = "names-pair:1:" ‖ base64url(computerPub(32) ‖ secret(32) ‖ exp(u64 BE, unix seconds))
    link = HKDF-SHA256(secret, salt = computerPub ‖ phonePub, info = "names/remote/v1/link", 32)
    code = first 8 bytes BE of HKDF-SHA256(secret ‖ checkNonce(32), same salt, info = "names/remote/v1/code", 8), mod 1,000,000, six digits

Check value: secret = 32×0x11, computerPub = 32×0x22, phonePub = 32×0x33, checkNonce = 32×0x44 gives code `192325`.

1. The computer makes a random secret, held in memory only, one offer at a time, valid 10 minutes.
   Closing the screen cancels it.
2. The phone scans, shows the computer's short key (no code yet), and after the person taps Connect
   sends `pair.request` with `psk = secret`: `{v:1, t:"pair.request", id, iat, exp, name}`.
3. The first valid `pair.request` uses the offer up and fixes the phone's key. Only then does the computer make a random
   `checkNonce` and send, with `psk = link`, `{v:1, t:"pair.check", re:<request id>, nonce:<64 lowercase hex>}`. Both sides now have
   the code. The phone takes only the first valid `pair.check` for its request; until it comes it shows "Waiting for your
   computer" and no code. The same `pair.request` arriving again (same key and id) gets the same `pair.check` again; any other
   phone's request is dropped. So nobody can search for a key that gives the real phone's code. The computer shows the phone's name and the
   same code, and two choices, both **off**: *See balances* (and which public accounts) and *Ask to
   send*. The person allows or refuses.
4. The computer sends, with `psk = link`, `{v:1, t:"pair.accept", re, name, perms}` or `pair.refuse`.
   The phone never connects by itself: it shows the code and connects only when the person taps "It's the same code",
   whichever of the tap and `pair.accept` comes first; Cancel sends `unpair`. Once it has `pair.accept` it doesn't give up
   while it waits for that tap (an exception to item 12). If the check never comes, it gives up as usual.
5. `unpair` from either side ends it at once locally, whether or not the frame arrives.

At most 5 phones. A paired phone is pinned by its key: a frame counts only if it opens with that
phone's `link` **and** `senderPub` is that phone's key. A phone pairing again replaces its old entry.
`perms = {read: bool, ask: bool}`; the computer can change or pause them any time (`perms` frame).
`link` keys are stored encrypted, never logged, never returned by a module method.

## Requests

    req = {v:1, t:"req", id:<32 hex>, iat:<ms>, exp:<ms>, op, args}
    res = {v:1, t:"res", re:<id>, at:<ms>, ok, state, value?, error?}

- `exp - iat` ≤ 15 min, `iat` ≤ now + 2 min, `exp` > now; otherwise `error: "expired"` or `"clock"`.
- The id is saved to disk **before** anything is queued, and kept until 24 h after `exp`. The same id with the
  same body answers with the current state and creates nothing; with another body it is refused.
- After a restart, an id that was saved without a queued request answers `state: "unknown"`. Neither side ever
  sends a payment again by itself. The phone says "We don't know if it went through. Check on your computer."
- 30 requests an hour and 4 waiting for each phone (the limits apps have).
- Unknown `op`, unknown field, wrong type: refused. Paused, or permission off: `error: "not_allowed"`.

| op | needs | args | answer |
|---|---|---|---|
| `accounts` | read | `{}` | `value: {network, accounts:[{account,label,balance}]}`, only the accounts allowed |
| `send` | ask | `{to, amount, asset:"LEZ"}` | `state: pending`, then `running`, `done` (`value:{tx}`), `rejected`, `failed`, `expired` |
| `status` | (paired) | `{id}` | the state of that phone's own request |

This list is the whole surface. A frame can never reach `approve_*`, `reject_*`, settings, wallet, backup,
messages or any other module method.

`send` goes into the same approval queue as an app's transfer, as `phone:<first 16 hex of the phone's key>`, an id no
Basecamp app can have. The sheet says "Your phone (<name>) asks to send". It never auto-approves and there is no
limit setting in v1. Unpairing or pausing rejects that phone's waiting requests.

## Details both halves share

1. Fields: `pair.accept = {v,t,re,name,perms}`, `pair.refuse = {v,t,re}`, `unpair = {v,t}`,
   `perms = {v,t,at:<ms>,perms:{read,ask},paused:bool}`. The phone ignores a `perms` whose `at` is not newer than the
   last one it took. `perms` are the person's choices; `paused` is separate.
2. `res` carries `at:<ms>`, set by the computer and always increasing for one request id. The phone ignores a `res` whose
   `at` is not newer than the last for that id, so a late `pending` never replaces `done`.
3. `ok` is true only for `pending`, `running`, `done`. Refused before anything was queued: `ok:false, state:"refused"`,
   `error` one of `expired`, `clock`, `not_allowed`, `too_many`, `bad_request` (unknown op or field, wrong type, same id
   with another body). Refused by the wallet's own checks (bad name or amount): `state:"failed"`, `error` one plain sentence.
4. `accounts` answers `state:"done"`. `network` is the wallet's network id, `account` is `Public/<base58>`, `label` may be
   empty, `balance` is decimal text, or null when not read yet (ask again).
5. A `send` id already saved is answered with its state before the time, pause and permission checks, so a retry never
   reads `not_allowed` for a payment that went out. (The same-body check still comes first.)
6. New `send` and `accounts` ids share 30 an hour; `status` has its own 60 an hour. Beyond that: `too_many`.
7. A queued payment expires at the earlier of the request's `exp` and the wallet's usual 10 minutes. `status` for an id
   the computer doesn't have: `state:"unknown"`.
8. `failed` only when nothing can have been sent: a cause known to come before sending, or a revert the chain confirms.
   Every cause not on that list is `unknown`. When it was submitted but not seen in a block in time, or its job record
   is gone: `unknown`, with `value:{tx}` when known. `unknown` may still become `done` later. The phone never offers
   "Try again" on `unknown`, only "Check on your computer".

9. The `res` to a `status` request has `re` = the status request's own id. Its `state` and `value` are the asked
   payment's; its `at` = the computer's clock, or the payment's last `at` + 1 if that is later. `state:"refused"` here means the
   status request itself was refused (for example `too_many`); the phone never applies it to the payment. `status` for a
   `send` that was refused answers `unknown`.
10. If the person cancels on the phone while waiting, or the phone gives up after `pair.request`'s `exp`, it sends `unpair`
   with `psk = link`. The computer drops the waiting request, or the phone if it was already allowed. Frames can arrive out
   of order, so the phone keeps that `link` for 1 hour more and answers a late `pair.accept` with `unpair` again.
11. `to` is an LNS name, `Public/<base58>`, or a 66-hex initial key from a scanned Receive code. `amount` is plain digits in
   base units.

13. Whatever a phone sends, the computer answers it at most 120 times an hour; beyond that it is silent. Turning `ask` off rejects
   that phone's waiting requests, as pausing does.
12. A `pair.request`'s `exp` is the offer's `exp` + 2 minutes. The computer judges it by its own offer and clock: it counts until
   2 minutes after the offer's `exp`, if the offer wasn't cancelled or used. The QR is hidden at the offer's `exp`. The phone
   gives up 1 minute after the request's `exp`.
14. The phone saves the computer's key with each `send`. It asks for `status`, and takes answers for that payment, only while
   that same computer is linked; a payment asked of another computer keeps its last state. Pairing with the first computer
   again continues it.
15. The phone takes `state:"refused"` for a payment only while it has had no answer for it at all: a replayed request that is
   refused never replaces `pending`, `running` or `unknown`. The computer saves a `send` id it refused until the request's
   `exp` + 2 minutes, across restarts, and answers the same id with the same refusal, so it never reaches the approval sheet.
16. The phone shows balances with the time it asked for them, by its own clock, and drops an `accounts` answer that comes after
   that question's `exp`.
17. The phone asks for balances at most once a minute and 20 times an hour, so payments keep room in the 30 of item 6.

## Module methods (Names app only; every argument is a string)

`remote_status()` → `{messages_on, offer:{expires}|null, waiting:{id,name,code}|null, phones:[{id,name,paired,last_seen,read,ask,paused,accounts}]}`
`remote_pair_start()` → `{qr, expires}` · `remote_pair_cancel()` · `remote_pair_answer(id, allow, options_json)` ·
`remote_set(id, options_json)` · `remote_unpair(id)`. Feature flag: `names_remote`.

## Known limits (v1)

Names must be open on the computer. Requests wait for the messaging network, which can take a minute or more.
One phone app pairs with one computer. Someone who photographs the QR can race the phone: the real phone then shows no
code, so the person must refuse on the computer.
A scanned Receive code sends only its 66-hex key; sending the account beside it for the computer to check is for v1.1.
