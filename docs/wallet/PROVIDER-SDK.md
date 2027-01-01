# Names Wallet: the Wallet Provider SDK

Any Logos Basecamp app can use the person's Names Wallet through the `names`
core module: ask to see accounts, read their balances, and propose LEZ
payments and program calls. The person approves every one in the Names app.
The app never sees a key, and nothing is signed or sent until the person
approves.

This page is the API reference, with a worked example of
connect → account selection → approval → transaction in QML and in C++. Two
complete reference apps built on it, [Testimonial](../../apps/testimonial/README.md)
and [Faucet](../../apps/faucet/README.md), are the longer worked examples.

**Building a QML app? Start with the [Names Wallet SDK](#drop-in-sdk-for-apps-the-names-wallet-sdk)**
(`sdk/qml/`, version 1.0.0): two files you copy in that find the person's wallet and do
connect, accounts, proposals, waiting, busy retries, the plain-words states and LNS lookups for
you. Another wallet can implement the same calls ([Implementing the SDK in another
wallet](#implementing-the-sdk-in-another-wallet)), and every such app works with it unchanged.

## How it works

```
your app ──propose──▶ names module ──queue──▶ Names app (approval sheet)
    ▲                       │                        │
    └──── request_status ◀──┴──── approve / reject ◀─┘
                            │
                            ├─ transfer: names CLI job (`names pay`, `auth-transfer send`)
                            ├─ call:     names CLI (`names module send`) tries, signs, sends
                            ├─ private call: names CLI simulates (`module private-call plan`),
                            │                then proves and sends (`module private-call send`)
                            ├─ secret:   names CLI derives the app's values (`module app-secret`)
                            └─ inscribe: the person's own Logos Blockchain node signs and sends
```

1. **Connect.** Your app calls `request_access`. The person sees your app's
   name and picks which accounts you may see.
2. **Read.** `granted_accounts` and `account_balances` answer at once, and
   only about the accounts you were given.
3. **Propose.** `propose_transfer` or `propose_call` queues a request. The
   person sees an account choice and then exactly what will be sent or signed.
4. **Wait.** Poll `request_status` until `state` is no longer `pending` or
   `running`.

Your app is identified by the name Basecamp gives its credential: the `name`
in your `metadata.json`. You can't pass a different name, because the module
reads your identity from the call itself (`current_caller()`). That name is
what the person sees in every prompt.

The Names app must be installed and open to answer requests. A request that
nobody answers expires after 10 minutes.

**Taking the person to Names and back.** After a call that leaves a request
`pending`, bring the Names app forward with Basecamp's own navigation intent,
`basecamp.apps.launch` (Basecamp 0.3.2 and later; the shell answers it, so no
chooser appears). Declare it in your `metadata.json`, as an object:
`"uses": [{ "intent": "basecamp.apps.launch" }]`, or the request fails
`not_declared`. Then:

```qml
if (logos.request) logos.request("basecamp.apps.launch", { app: "names_ui" }, function(res) {})
```

When the person approves or rejects, Names shows your app again by the same
intent, if your app is an installed Basecamp app (`ui_qml`) and no other
request is waiting; for a call, once it is sent (a call that failed keeps the
person in Names, where its whole reason is shown) (Names reads the queue again after the answer to know). Names
calls your app by its `display_name`, with the module name beside it where the
sheet says who asked. A request made by a module, not an app, stays in Names.
Keep polling `request_status`: coming back is navigation only, not the answer.

**Zones.** The wallet can hold several LEZ zones (chains) and uses one at a
time. Balances are those of the zone in use. A transfer or a call is asked for
the zone in use at that moment and can be approved only there: the person sees
the zone's name on the sheet, and if they have switched since, they are told to
switch back or reject. Your view of the request carries `zone` (`home`, or the
zone's channel) and `zone_channel` (64 hex, `null` if not known yet), never what
the person calls the zone. `get_config` tells you where you are before you ask:
`sequencer` and `token_program` are the zone in use's, `zone` is
`{"id", "channel", "home"}`, and `names_sequencer` is where names are read
(always home's). The same account ID is another account on another zone, so
compare `zone_channel` with the chain your app is built for. A payment to a
name needs the home zone in use; elsewhere, ask to pay an account ID. Access
(`request_access`) is per app and account, not per zone.

## Setup

Add the module as a dependency in your app's `metadata.json`:

```json
"dependencies": [
  { "name": "names", "version": ">=0.11.0" }
]
```

`0.11.0` stands for the first `names` release that includes the Wallet
Provider SDK. Every method returns JSON text:

```json
{ "success": true,  "value": <answer>, "error": null }
{ "success": false, "value": null,     "error": "why, in plain words" }
```

`request_access_with(reason, options_json)` is `request_access` with options, a JSON object.
The only option is `{"account_hint": "Public/<id>"}` (or `Private/<id>`): the account the access
is for, which the sheet ticks first when the wallet holds it and it is a public account (a
private one is shown, never ticked for you). It only pre-ticks: the person still chooses, and
nothing is given without their tick. Without a hint nothing is ticked. A hint the wallet doesn't hold is dropped, and
an unknown field or a malformed hint is refused. `"{}"` is the same as `request_access(reason)`.
Check `get_config().features` for `"request_access_with"` first, and fall back to
`request_access(reason)` on an older Names module. `features` is in the reply's `value`
(`{"success": true, "value": {…, "features": [...]}}`); builds before 3434018 showed it only to the
Names app, so another app never saw it there.

Adding an account to the access an app already has: check `get_config().features` for `"grant_add_account"`.
With it, `request_access_with` naming an `account_hint` the app wasn't given
asks to add that one account: `{request: "<id>", state: "pending"}`, a sheet that offers only that
account. Approved, it is added and the accounts given before stay; Not now ends the request
`rejected` with an `error` the app can show, and the access is as it was. A hint the app already
sees answers `{request: null, state: "approved"}` as before; a hint the wallet doesn't hold is
refused ("the Names wallet doesn't hold Public/<id>…").

`request_access` with no wallet on the network in use is refused at once ("the Names wallet has
no wallet on LEZ 0.4 yet; …"); ask again once the person has created it. A token source
(`propose_token_source`) naming a bridge program or one of the wallet's own programs is refused.

A call can also answer `{ "success": false, "busy": true, "value": null, "error": "The wallet
is busy; still working." }` (a method that answers a bool answers `false`). The module runs one
call at a time, and a call that arrives while another is waiting on a long step (a Logos
Blockchain node call, up to 15 s for a read and 180 s for a proof; a Program Registry lookup) is
answered busy at once. **Every app must retry on busy.**

- **`busy: true` ⇒ nothing happened; retry after a short wait** (a second or two, then a little
  longer each time). The answer comes from the module's generated dispatch before any module
  code runs: no request is created, nothing is stored, the caller is not even read. No module
  code ever answers `busy: true` after it has changed anything, so proposing again after busy
  can never make a second request.
- **No answer at all (a timeout) ⇒ the call may have been taken:** read `request_status` (or
  your pending state) before proposing again.
- Only `busy` tells it apart from a refusal; a refusal (`success: false`, no `busy`) is final for
  that input.

Accounts are written the way the LEZ wallet writes them: `Public/<base58 id>`
or `Private/<base58 id>`. Amounts are decimal text in base units, because
balances are 128-bit numbers.

## Methods for any app

| Method | What it does | Value |
|---|---|---|
| `request_access(reason)` | Asks to see some of the person's accounts. `reason` (up to 280 characters) is shown as your own words. If you already have access, nobody is asked. If a request is already waiting, you get that one back. | a request (below); if you're already connected, `{request: null, state: "approved", accounts}` |
| `request_access_with(reason, options_json)` | `request_access` with `{"account_hint": "Public/<id>"}`: the account the sheet ticks first (see above). | as `request_access` |
| `granted_accounts()` | The accounts you were given. Asks nobody. | `{connected, accounts: [{account, account_kind}]}`; `account_kind` is `public` or `private` |
| `account_balances()` | The LEZ balance of each account you were given. Reads run in the background and the answer comes at once with the last balance read. Ask again for a newer one; the chain is read at most every 15 s. | `[{account, account_kind, balance, updating, error}]`; `balance` is decimal text, or null until first read |
| `propose_transfer(asset, amount, destination)` | Asks to send `amount` of `asset` to `destination`. `asset` is `LEZ`, the native token (empty also means LEZ), or a token of the wallet's token program, written as its definition's account ID in base58 (see [Token transfers](#token-transfers)). `destination` is a name such as `alice`, or `Public/<id>`. The person picks the account it comes from. Checked when you call it. | a request |
| `propose_call(program_id, accounts_json, instruction_hex, summary)` | Asks to run a program, signed by an account the person picks (details below). A token program (the wallet's, a bridge's, a token source's, and the network's canonical one on any chain or zone) is refused as the program, since the call could move the account's tokens: send tokens with `propose_transfer` (0.18.2; the canonical one since 0.21). The one exception is setting up a holding of the canonical program on the profile's own chain (see Setting up a holding). An NFT program of the person's list is allowed, with a warning the person ticks. | a request |
| `propose_call_with(program_id, accounts_json, instruction_hex, summary, options_json)` | `propose_call` with `{"prefer": "Public/<id>"}`: the account the app would like to sign, such as the one holding the token the call spends. The sheet ticks it first when the app was given it, and the person still chooses (Names 0.22). Check `get_config().features` for `"call_prefer"` first, and fall back to `propose_call`. A `"signer"` entry of `accounts_json` may carry the same `"prefer"`. | a request |
| `propose_private_call(account, call_json, summary)` | Asks for a privacy-preserving transaction from one of the private accounts you were given, across up to 4 programs (see [Private calls](#private-calls)). | a request |
| `declare_programs(programs_json, reason)` | Names the programs (1 to 8 IDs, a JSON array) you will ask the person to sign calls to that someone else pays for. The person approves it once (see [Calls someone else pays for](#calls-someone-else-pays-for)). | a request |
| `propose_relayed_call(account, call_json, summary)` | Asks the wallet to sign, as one of the public accounts you were given, a call whose fee another account pays (a relay's). The wallet hands the signed transaction back to you and sends nothing. LEZ 0.4 only. | a request; once approved, `transaction` and `hash` |
| `resign_relayed_call(request_id)` | Signs your approved relayed call again, without asking the person, when only the fee payer's nonce has moved (your relay had another transaction in flight). Same account and account nonce, program, bytes, actors, payer, gas limit, tip and max fee; at most 3 times within 10 minutes of the approval. A refusal carries `code`: `unchanged` (send what you have), `landed_or_used` (your account's nonce moved: the call may have landed; check before proposing again), `ask_again` (propose it again) or `refused`. | the request, with the new `transaction` and `hash` |
| `app_secret(account, scope, context_hex, tag, first, count)` | Values the wallet derives for your app from one of your accounts; the first use of each (account, scope) is approved by the person (see [App secrets](#app-secrets)). | `{granted: false, request}` or `{granted: true, account, scope, tag, first, values, imported}` |
| `propose_token_source(token_program, definitions_json)` | Asks to list a token program's definitions, with names, symbols and decimals, in the person's holdings (see [Token sources](#token-sources)). Needs no access first. | a request |
| `token_sources()` | The token sources the person accepted. | `[{token_program, definitions, app, since}]` |
| `propose_inscription(text)` | Asks to inscribe a testimonial on the Logos Blockchain (not the LEZ zone), paid from one of the person's node's accounts, which they pick. Needs no access first (see [Inscriptions](#inscriptions-on-the-logos-blockchain)). | a request |
| `get_config()` | The network part of the Names configuration (`sequencer`, `names_sequencer`, `registry`, `token_program`, `zone`, `names_network`, `module_version`) and `features`, what this build can do. Since 0.17.0 in the usual envelope; earlier versions answered a plain object. | `{sequencer, …}` |
| `request_status(request_id)` | How your request stands. Only the app that made a request can read it. | a request |
| `cancel_request(request_id)` | Withdraws your request while it's pending. | a request, `state: "cancelled"` |
| `drop_access()` | Gives up the access you were given. Asking again within 30 minutes (to share another account, say) shows the person a sheet with the accounts you had ticked again; they can untick them. Nothing of that reaches your app. | `{revoked}` |
| `request_nft_access`, `granted_nfts`, `nft_membership`, `propose_nft_transfer`, … | NFTs: a capability of their own; see [NFTs](#nfts-lp-0001). | |

### LNS lookups for any app

Two reads about names need no access and ask nobody: what a name publishes, and the name an
account set as its own. Everything in them is the name's public record on the chain, which
anyone who knows the name can read; nothing comes from the person's wallet.

| Method | Value |
|---|---|
| `resolve(name)` | the name's record: `{name, display, owner_tag, expires, never, lapsed, deposit, claimed, account, npk, vpk, texts, forward, deed}`, or `null` when nobody holds it. `account` is the public account ID (base58) the name publishes, or null. `forward` is the name it points to (SPEC.md §7); `resolve` doesn't follow it. A name that isn't one (`b@d`, an account ID) is refused in words |
| `reverse(account)` | `{name, display}`, the name `account` (`Public/<id>` or the base58 ID) set as its own, checked against that name's record. A plain public account sets none: then the first name this wallet holds whose record publishes `account` (public information, checked against the chain the same way). `null` when there is neither |
| `recipient(name)` | where a payment to `name` goes, one `forward` followed: `{name, display, public, public_hex, private, lapsed, forwarded_from?}` |

In a module whose `get_config().features` lists `app_name_reads` (the release after 0.18.0), another app's `resolve`,
`reverse`, `recipient`, `page`, `page_view`, `avatar` and `deposit` are read on a thread of
their own, as the Names app's are: the first call answers `busy` (retry, as for any call) and
the next ones the value, read again after 30 s. Each app's reads are kept apart from the Names
app's and from every other app's (so how fast an answer comes says nothing about which names
the person looked up), and an app has at most 4 under way: one more answers busy with nothing
started. Before it, these reads ran on the module's one thread, so a slow sequencer could hold
every call, the Names app's too, for up to 15 s.

The SDK's `resolve` and `reverse` (below) give just what an app needs from these.

You must call `request_access` before `propose_transfer` or `propose_call`.
Otherwise they fail with `ask for access first (request_access), then propose it`.
`propose_inscription` is the exception: it names no account and reads nothing
of the person's, so it needs no access.

### A request

```json
{
  "request": "9f3c…(32 hex)",
  "kind": "connect | transfer | call | inscribe | private_call | secret | token_source",   // NFT requests have their own (nft_list, nft_transfer)
  "state": "pending | approved | running | sent | done | failed | rejected | expired | cancelled",
  "created": 1793735537880, "expires": 1793736137880, "decided": null,
  "account": "Public/…",          // the account the person chose (transfer, call; inscribe: a chain key, 64 hex)
  "accounts": ["Public/…"],       // connect: all the accounts you now have
  "asset": "LEZ", "asset_kind": "native", "amount": "1000", "destination": "alice",   // transfer
  "token_name": null,             // transfer of a token: its definition's name
  "program": "<base58>",          // call
  "zone": "home", "zone_channel": "<64 hex>",   // transfer, call: the zone it was asked for
  "tx": "<hash>",                 // call, inscribe: the transaction sent
  "chain": "logos", "submission": "lp-0022:names-wallet", "text": "…",   // inscribe
  "fee": "1086", "channel": "<64 hex>", "msg_id": "<64 hex>",            // inscribe, once done
  "programs": ["<base58>"], "check": "running | ready | failed", "phase": "plan | simulate | prove | submit | confirm",
  "message_len": 6595,                                                   // private call
  "scope": "RFP022/deposit",                                             // secret
  "token_program": "<base58>",                                           // token source
  "error": null,                  // failed: why, without the wallet's details
  "error_code": "fee_reserve"     // optional, on failed public calls: non-revealing machine code (omitted when none)
}
```

| `state` | Meaning |
|---|---|
| `pending` | Waiting for the person |
| `approved` | Access given (`connect`) |
| `running` | A transfer or private call is being proven and sent: several minutes from a private account, one block from a public one |
| `sent` | A program call was submitted to the sequencer and carries its `tx` hash (`error: null`), but its block hadn't arrived yet when the CLI wait ended. Names Wallet keeps polling the chain in the background and moves the request to `done` (with the same `tx`) when it applies, or `failed` if it reverted. Keep polling while `state === "sent"` (`NamesWalletSDK.mjs` treats `sent` as open in `requestOpen` and describes it as `"Sent · transaction <tx>; waiting for its block…"`). **Backwards compatibility (1.0 / 1.1 apps):** `get_config`'s `features` advertises `"sent_state"`. An unmodified 1.0/1.1 app whose copy of `NamesWalletSDK.mjs` treats only `pending`/`running` as open receives `{ state: "sent", tx: "<hash>", error: null }` on `done` (never `failed`), keeps the transaction hash, and can still poll `request_status` or check the chain directly |
| `done` | Included in a block and not reverted. A call also gives `tx`, its hash. An inscription is `done` when the person's node has taken it: `tx` is its hash, and it is final a few minutes later |
| `failed` | `error` says why, in general terms. The wallet's own message, which may mention the person's balances, goes only to the Names app, which shows it to the person (a notice, and a line in the History). For a call, `error` is one of: `Names Wallet needs an update to send this` (the person's names tool is too old for this call; nothing was sent), `Names Wallet isn't set up to send this yet` (its tool or wallet isn't ready; nothing was sent), or `the wallet couldn't send it` (anything else: the call, the chain, the person's accounts). Show it as it is. When a public call is refused because the paying account can't cover what the call moves plus the fee reserve held while it runs, the request also carries `"error_code": "fee_reserve"` (no balances or account IDs). Apps that check `error_code === "fee_reserve"` can tell the person that the paying account can't cover the network fee Names Wallet holds; older apps that ignore `error_code` still see `state: "failed"` and `error: "the wallet couldn't send it"` unchanged. For an inscription the error is always `the inscription may not have been sent`, and `account` is the key that was to pay: the node took it under another hash, or didn't answer after it was handed over, so it may still land. Don't ask again before the person has looked at their node's history |
| `rejected` / `expired` / `cancelled` | Nothing was signed or sent |

Times are in milliseconds. A decided request stays readable for a day.

### Program calls

`propose_call(program_id, accounts_json, instruction_hex, summary)`:

- `program_id`: the program's ID in base58.
- `instruction_hex`: the message the program's transaction carries, in hex,
  at most 2,048 bytes. On LEZ 0.4 this is `borsh(Message::Instruction(..))`,
  as your program defines it.
- `accounts_json`: the actors the call reaches, as a JSON array of at most 16
  entries, in the order your program expects. The account the person chooses
  always comes first, as its own actor of your program (its data for your
  program). You don't list it. Each entry is one of:
  - a public account ID (base58): your program's data on that account;
  - `{"seed": "<64 hex>"}`: one of your program's own accounts (a PDA). The
    seed is the evidence that lets the call create it. You may also give
    `"account"`, which must match the seed;
  - `{"account": "<id>", "balance": true}`: that account's LEZ balance rather
    than your program's data (it may be combined with `seed`);
  - `{"account": "signer", "balance": true}`: the chosen account's LEZ. Only
    with this entry can your program move the person's LEZ. (Don't write the
    chosen account's own ID for its balance: the wallet refuses to sign that,
    since the prompt said the call can't move its LEZ.)
  - `{"account": "<id>", "program": "<program id>"}` (Names 0.18): another
    program's account, which the call only reads. Today that is one account,
    the network clock, which a program reads to know the time:

    ```json
    { "account": "4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT",
      "program": "7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2" }
    ```

    It is never signed and its LEZ is never reached, and the chain refuses any
    user transaction that writes it, so the call can only read it. Any other
    program's account is refused, as is this entry with `seed` or `balance`.
    `get_config` lists the feature `call_reads_clock` in a module that takes
    it.
  - `{"account": "signer" | "<id>", "program": "<token program>", "seed"?: "<64 hex>"}`
    (Names 0.21): an account of the **network's canonical token program**, the
    one in Names' network profile (`programs.token`; on the LEZ v0.4.1 testnet
    `DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD`). Check `get_config().features` for `"call_reaches_tokens"` first. One shape, three forms:
    - `{"account": "signer", "program": <token program>}`: the chosen account's
      own token holding. It signs, so your program may move what that holding
      has, up to all of it; the prompt says so, and shows what the trial run
      moves (below).
    - `{"account": "<id>", "program": <token program>, "seed": "<64 hex>"}` (or
      the seed alone): one of **your** program's own accounts, its token
      holding (made if it is new). The seed must derive that account from your
      program.
    - `{"account": "<id>", "program": <token program>}`: any other public
      account's token state, never signed: a token's definition, or a holding
      your program pays into or reads.

    `balance` is refused on a token entry (write a separate
    `{"account", "balance": true}` entry for an account's LEZ), as is the chosen
    account written by its own ID (use `signer`), a seed that isn't your
    program's, and every other program. Token entries are taken only while the
    wallet is on the profile's own chain, in its home zone; elsewhere they are
    refused with the clock's words, as before 0.21.
- `summary`: what your app says the call does, at most 280 characters. The
  prompt shows it as your own words, unchecked.

**What a token call moves (Names 0.21).** A call that reaches token accounts is
tried before the prompt can be approved: the module runs it with the account
the prompt offers first (`names module estimate`, which replays the call and
reports every token holding it changes). The prompt then says what moves, one
line per change, in base units:

- `Your VESTTEST: 32,581,543 → 31,581,543` (the chosen account's holding);
- `Vest's own account 9gWA…X93E receives 1,000,000 VESTTEST (a new holding).`;
- `Set up a VESTTEST holding on Public/Abcd…wxyz.`;
- `VESTTEST is token A8gixP…bVzm of the network's token program.` (a token's
  name is its maker's text, so its ID is said once too).

The call is tried with each public account the prompt offers (the ones the app
was given first, at most four), and the prompt shows the trial of the account
ticked. Approve stays dim until that trial has run, while it fails (its reason is shown,
for example `recipient has no token holding; initialize it first`), when it
changes token state the wallet can't read, and for an account that wasn't
tried. A failed trial's reason is shown once, as the red line under the
prompt; the trial is run again by itself every 30 seconds. When the person's
names tool can't try calls (a bare build) or is older than Names 0.21 (its
trial has no token report), the prompt says `Names needs its updated proving
tool (about 80 MB, one time) to show what this call moves.` and offers the
same one-time download as a private claim (`needs_prover` on the trial); once
the tool is in place the call is tried again. The module checks the same when
the call is approved, and the names CLI runs the call once more just before it
signs: it sends nothing if the chosen account's holding would lose more than
the prompt showed.

A call that reads the network clock (a vesting claim accrues by the second)
moves a little more or less by the time its block comes than in the trial, so
its amounts are said with "about" (`Your VESTTEST: 5 → about 105`) and a last
line says why (Names 0.21.2). After it is sent, the History's line for the call
says what the trial moved for the signer (`+499,278 VESTTEST · on LEZ, …`).

**Known limit (round 8 C8).** The send-time re-check bounds only what the
signer's own holding loses. Credits to other accounts are not compared with the
trial: if your program's state changed between the trial and the send, the
same bounded amount could land in another of the call's listed accounts than
the prompt named. The amount is bounded; the destination is not. Checking the
whole change set at send time is planned.

**When an approved call answers (Names 0.21.2).** The module answers one call
at a time, so an approved call used to hold your `request_status` until its
block came (one to three minutes; your app kept saying "Waiting for you to
approve"). Now the approval answers about 5 seconds after the call is
submitted: a call not yet in a block is `sent`, with its `tx`, and moves to
`done` or `failed` once the chain shows it. So expect `sent` from an approved
call more often than `done`, and keep polling while it is `sent` (a copy of
`NamesWalletSDK.mjs` older than `sent_state` takes `sent` as final; it still
has the `tx`). Nothing is cut short before the call is submitted.

**Setting up a holding.** An account receives a token of the canonical program
only into a holding of that token, and holds one token at a time. To set up the
chosen account's empty holding, call the token program itself:
`propose_call(<token program>, '["<definition>"]', "01" + <definition as 64 hex>, summary)`,
that is `InitializeHolding { definition }` (`token_core::Message` variant 1)
with the definition as the only account. It is the one call whose root may be
the token program, and only on the profile's own chain, in its home zone;
anything else sent to it is refused, since as the root it could move what the
account holds. The network's token program is refused as a root everywhere
else too (another zone, another sequencer, LEZ 0.3), and as a relayed call's
root (Names 0.21, round 6).

The prompt does not rely on your summary. It says what the call can do,
worked out from what it reaches:
- The chosen account signs, and your program may change the data it keeps on
  that account.
- Your program may move the chosen account's LEZ, up to all of it, when you
  listed `signer` for its balance. Otherwise the prompt says that the call
  can't move that account's LEZ, and only the fee is paid from it.
- Each other account is described as data, as your program's own account
  (made if it is new), or as a LEZ balance. The clock is described as
  "Reads the network clock (the time of the last block). It can't change the
  clock."

The prompt shows the program's label and source-verification status from the
Program Registry (`program_registry`, `program_label`). When the Program
Registry isn't installed, the prompt says so. It warns when the source isn't
verified or has changed since it was registered, when the program can be
upgraded, and when the program is the Names registry itself. For any of these
warnings, the person must tick an extra box before Approve works.

Calls and payments both go through the **names CLI's wallet**. An approved
call goes the same way as the names module's own registry changes on LEZ 0.4:
the module hands it to `names --program=<your program> module send`. The CLI
reads your program's bytecode from the chain and runs the call against the
current state first. A call that would fail stops there, with nothing sent
and no fee paid. The same run sizes the gas limit. Then the CLI signs with the
chosen public account, sends the call and waits for its block. A call that
was included but reverted counts as failed. The approval prompt quotes an
estimated network fee (`about X, at most Y` from the chain's current base fees),
and exact gas is sized when the call is tried just before sending. The answer
to `approve_request` waits for the block, up to five minutes; if the sequencer
took the transaction (`submitted <hash>`) but its block hasn't arrived yet when
that wait ends, the request stays in `state: "sent"` carrying `tx` and Names
Wallet keeps polling the chain until it lands (`done`) or reverts (`failed`),
rather than reporting it as failed. The call can only reach your
program, and the network clock when you listed it: the CLI loads your
program's bytecode, and the clock's when the call reads it (both from the
chain). A call that reads the clock needs the names CLI 0.18 or later; the
module refuses to hand it to an older one, with nothing sent. A call that
reaches token accounts needs the names tool Names Wallet 0.21 bundles (its
`module estimate` reports the token changes); with an older tool the prompt
can't be approved.

### Token transfers

`propose_transfer` also moves tokens of a token program (fungible tokens other
than LEZ, `docs/wallet/TOKENS.md`). Write the token as its definition's account
ID:

```qml
names("propose_transfer", [demoTokenId, "250", "alice"], function(v) { requestId = v.request; poll.start() })
```

- The person's wallet must have a token program: the one set in Names, Tokens,
  else, on the profile's own chain in its home zone, the network's canonical
  token program (`programs.token`, Names 0.21). Anywhere else, with none set, a
  token transfer fails with
  `this wallet can't send tokens yet: it has no token program set`. A token of
  the canonical program is sent only to a public account that already holds it:
  to a name or someone's private keys it is refused, since that program credits
  only an existing holding of the same token.
- The token must be one of that program's: the module reads its definition
  when you ask, and a token it can't find fails with
  `this wallet's token program has no such token`.
- `amount` is in the token's base units, up to 2^128 - 1.
- The request has `asset_kind: "token"`, and `token_name`, the name the token's
  definition gives it (its maker's words, with control and direction-changing
  characters removed).
- The prompt reads "send N <token name> from <account> to <destination>",
  with the token's ID, the token program's label and source-verification
  status from the Program Registry, and any warnings (unverified or changed
  program, no Program Registry, a token without a name). As for a program
  call, a warning needs an extra tick before Approve works.
- A transfer from the person's private account, or to a name (whose tokens go
  to its private receiving keys and wait there until its holder receives
  them), is proven on their computer: `running` lasts 7-12 minutes. From the
  public account to `Public/<id>` it takes one block.
- It is sent only with the token program the prompt named: if the person
  changes their token program in between, approving it fails and it stays
  pending, so they reject it and you can ask again.

### NFTs (LP-0001)

NFTs of Logos's reference NFT program ([NFT.md](NFT.md)) have two capabilities of their own,
each asked for, shown and revoked separately from account access (`request_access`). Neither
gives the other.

| Method | What it does | Value |
|---|---|---|
| `request_nft_access(reason)` | Asks to see which NFTs some accounts hold. The person ticks the accounts (private ones only if they tick them). The grant is shown as "which NFTs these accounts hold, with their collections and metadata". | a request (`kind: "nft_list"`), or `{request: null, state: "approved", accounts}` when already given |
| `granted_nfts()` | The NFTs of the accounts you were given: `{accounts, nfts: [{program, account, account_kind, definition, token, print_balance, collection}]}`. A public account is written `Public/<id>`; a private one only as a handle made for your app alone, `Private/~<40 hex>`, never its ID. `token` is `master` or `copy` (the program has no serial number); `collection` is `{definition, name, printable_supply, standard, uri, creators}`, or null when it can't be read. Answers busy until the wallet's first read is back. | as said |
| `nft_membership(program_id, definition)` | Whether those accounts hold an NFT of that collection: `{member, count}`. A plain answer about the accounts you were given, not a private proof. | as said |
| `request_nft_transfers(reason)` | Asks to be allowed to propose NFT transfers, a capability apart from the list. | a request (`kind: "nft_transfers"`), or `{request: null, state: "approved"}` |
| `propose_nft_transfer(program_id, from, destination, summary)` | Asks to send the one NFT `from` holds under that program (a copy, or the master with all its print rights) to an LNS name or `Public/<id>`. `from` is an account (or a handle) you were given for the list, and you need `request_nft_transfers` too. Someone's private receiving keys are refused: the wallet can't check that their account is ready. | a request (`kind: "nft_transfer"`) |
| `nft_request_status(request_id)` / `cancel_nft_request(request_id)` | How your NFT request stands / withdraw it while pending. | `{request, kind, state, program, from, destination, tx, error}` |
| `drop_nft_access()` | Gives up the NFT list. | `{revoked}` |

- `program_id` must be in the person's list for the network in use (every deployment of the NFT
  program is a different program; the person adds them under Collectibles).
- A transfer request is approved on the same sheet the Names app shows for its own Send: the
  collection, from, to, the asset leaving, what becomes public, the fee, the program's Program
  Registry status and warnings (an extra tick), and for a proven one the private account that
  pays. Approval starts it only with that sheet's digest, so an app's request and the person's
  own Send take the same two steps. There are no collection-wide approvals.
- States: `pending`, `running` (being sent: one block from a public account; 7-12 minutes when
  proven), `done` (with `tx`), `failed` (with one of the plain refusals, never the wallet's own
  text), `rejected`, `expired`, `cancelled`. Same limits as other requests (4 waiting per app,
  30 an hour, 10 minutes to answer).
- Approval waits for the Program Registry's answer about who publishes your app, as for every
  other request; a failed publisher check needs the person's extra tick.
- Names app only: `pending_nft_requests()`, `approve_nft_request(id, accounts, digest,
  fee_payer)`, `reject_nft_request(id)`, `nft_grants()` (`[{app, accounts, since, capability,
  discloses}]`), `revoke_nft_capability(app, capability)` and `revoke_nft_access(app)`.
  "Remove access" (`revoke_app`) takes every NFT capability too, and cancels the app's
  waiting NFT requests.
- The Names app's Collectibles tab says "· N waiting" on every page while a request waits.

### Membership proofs (LP-0001)

A third capability, `membership_proof`, needs no account access and gives none
(spec `~/logos/LP0001-OWNERSHIP-PROOF-SPEC.md` §4). UNRUN: no gate is pinned on any network
yet, so every proof ends `failed` with `GATE_NOT_PINNED` and nothing is sent.

| Method | Value |
|---|---|
| `request_membership_proof(request_json)`: `{program, collection, purpose, nonce (64 hex, yours), ttl (ms, default 1 h, at most 24 h)}`; on-chain use (`onchain`) is refused for now | `{request, state: "awaiting-approval"}` at once |
| `membership_proof_status(request_id)` | `{request, kind, state, collection, status}`; `status.state` is `awaiting-approval`, `checking`, `proving` (with `elapsed_seconds`), `sending`, `waiting-for-block`, `ready` (with `proof: {gate, slot, not_before, expires_at, tx_hash}`), `failed` (with `code` and `plain_message`), `rejected`, `expired` or `cancelled` |
| `cancel_membership_proof(request_id)` | until sending |

- Errors (`code`): `NOT_A_MEMBER`, `FEE_RESERVE`, `ACCOUNT_BUSY`, `OUT_OF_WINDOW`,
  `PROVER_OUT_OF_MEMORY`, `RPC_UNREACHABLE`, `GATE_NOT_PINNED`, `UNEXPECTED_OUTCOME`.
- The wallet fills in the context's audience from your app's identity; you can't set it.
- Nothing returns an account, a balance, a holding, a commitment or a nullifier.

### Inscriptions on the Logos Blockchain

`propose_inscription(text)` asks the wallet to write a testimonial on the Logos
Blockchain itself, as a channel inscription. Everything else in this SDK
happens on the LEZ zone.

```qml
names("propose_inscription", [text], function(v) { requestId = v.request; poll.start() })
```

- `text` is 1 to 1,024 bytes of UTF-8 with something in it besides spaces, no
  control characters except newline and tab, and no character that turns the
  text around or shows nothing (bidi marks and overrides, zero-width space,
  BOM, line separators and the like; the emoji and script joiners are fine).
  It is checked when you call.
- You name no account. In the Names app the person sees your app's name and
  publisher, the words, that an inscription is public and permanent, the
  accounts their own node holds with their balances, and the fee their node
  asks for it from the account they tick. Nothing is held or sent before they
  approve.
- What is inscribed is `{"submission":"lp-0022:names-wallet","text":"…"}`, on
  the paying account's own channel
  (`sha256("lp-0022:testimonial:" || its inscription key)`), signed by an
  Ed25519 inscription key the wallet keeps for that account. The only thing
  that moves is the fee; the node may fund at most 100,000 for it, and an
  inscription that would cost more is refused when its fee is shown.
- Approving sends it at once. `done` gives `account` (the key that paid), `tx`,
  `fee` (what it paid), `channel` and `msg_id`.
- The person needs a running Logos Blockchain node in Basecamp with an account
  that holds enough for the fee. If the node is stopped, or refuses the
  inscription before it is sent, the request stays pending and the person is
  told why; they can still reject it.
- The queue limits below apply as for any request.

### Files on LEZ (ChunkTech): `store_file`, `store_folder`, `point_name`

Files live in LEZ transactions (the lez-chunk format: 64 KiB pieces, then a manifest; its CID is `z…`,
multicodec 0x300c01). An app asks; Names Wallet reads the file itself, shows the plan on its approval sheet
(pieces, time, approximate fee) and runs the upload from its own public account. No `request_access` first.
Check `get_config().features` for `store_file`, `store_folder` and `point_name` before calling.

| Call | What the wallet does | Result (`request_status(id).value` when `state` is `done`) |
|---|---|---|
| `propose_store_file(path, mime)` | One regular file, at most 128 MiB. `mime` may be `""` (guessed from the name). | `address`: the file's lez-chunk CID |
| `propose_store_folder(path)` | A whole folder as an LNS site: at most 64 files, 128 MiB in all, 128 MiB per file; dotfiles skipped, symbolic links skipped (listed in `skipped_symlinks`). Every file is stored, then one `# lns-links/1` folder list per folder (content type `text/vnd.logos.lns-links`, innermost first), each list naming its entries by lez-chunk CID and SHA-256. If any file fails, the job stops and nothing is pointed. | `address`: the ROOT folder list's CID. Put `index.html` at the top for the site's front page (`has_index`). |
| `propose_point_name(name, address)` | Points `name` at `address` (a lez-chunk CID, `lezchunk:<hex>` or bare hex) by setting its `cid` record. A free name is registered first (1 year). `address` may be `pending:<store request id>` to run alongside an upload. | the name, pointed |

The `propose_*` reply is the request: `id`, `state` (`pending` until approved), and for a folder also
`folder_name`, `file_count`, `folder_count`, `size`, `pieces`, `estimated_minutes`, `time_note`, `fee_estimate`
(LEZ, digits), `fee_note`. Poll `request_status(id)`; cancel with `cancel_request(id)`. Every LNS browser opens a
ChunkTech CID like any other CID, so a published folder is a full site at `lns://<name>`.

### Private calls

`propose_private_call(account, call_json, summary)` asks the wallet to build, prove and send a
privacy-preserving transaction for `account` (`Private/<id>`, one you were given). It can reach
several programs in one transaction (both native LEZ and token claims), which `propose_call` can't.
On LEZ 0.4.1, a call may also name a granted public `signer` (`Public/<id>`) that signs the root
message and pays the fee while `account` receives privately (check `get_config().features` for `"private_call_signer"` first). `call_json`:

```json
{
  "programs": ["<root program>", "<other program>", "…"],     // 1-4, the root's first
  "signer": "Public/<base58>",                                // optional, LEZ 0.4.1: granted public signer & fee payer
  "accounts": [                                               // up to 16 actors besides the root
    { "actor": "account", "program": "<id or native>", "openings": true, "authorizes": false }, // the private account's actor
    { "actor": "signer", "program": "<id or native>" },       // the public signer's actor (only when `signer` is set)
    { "account": "<base58>", "program": "<id or native>" },   // a public account, never signed (under any listed program)
    { "seed": "<64 hex>", "of": "<program>", "program": "<id or native>" } // a PDA of `of`
  ],
  "message": "<hex>",                       // the root message, at most 16,384 bytes
  "openings": ["<64 hex>"],                 // one-time recipients of the account, 0-4
  "fee_payer": "account",                   // "account", "wallet", or "signer" (only when `signer` is set)
  "declared": {                             // what you say the call moves
    "debits":        [{ "asset": "LEZ | <token definition> | token:<64 hex>", "amount": "…" }],
    "credits":       [{ "asset": "LEZ | <token definition> | token:<64 hex>", "amount": "…" }],
    "signer_debits": [{ "asset": "LEZ | <token definition> | token:<64 hex>", "amount": "…" }],
    "max_fee": "…"
  },
  "reveal_account": false                   // true only if the call publishes the account's ID on purpose
}
```

- **Root actor and public signer:** without `signer`, the root actor is `account`'s own actor of
  `programs[0]` (you don't list it). With `signer` (LEZ 0.4.1 only; both `account` and `signer` must
  be granted to your app), the root actor is `signer`'s actor of `programs[0]` and `signer` signs
  the transaction. Set `"authorizes": false` on `{ "actor": "account", ... }` when the private
  account only receives (e.g., a private claim) and does not need to authorize the call. `program`
  defaults to `programs[0]`. `"native"` is the LEZ balance. Never list `signer`'s raw account ID in
  `accounts` — use `{ "actor": "signer", "program": ... }`.
- **Single private account:** `account` is the only private account a call reaches; the wallet
  signs nothing public unless you explicitly pass a granted `signer`. A one-time address
  `account.blinded(opening)` that you declare is received inside the proof, so a credit to it lands
  in `account` and the address is never linked to it.
- **Native and token private claims:** `programs` accepts up to 4 programs (for example a vesting
  or claim program plus a token program), `accounts` accepts public non-signer accounts under any
  listed program, and `declared.credits` / `debits` / `signer_debits` accept `"LEZ"`, a base58
  token definition ID, or `"token:<64-hex definition>"`.
- **On-demand proving tool (LEZ 0.4.1):** `propose_private_call` never blocks waiting for a
  download. If the installed LEZ 0.4.1 tool was shipped without the local prover, the request
  starts immediately in `state: "pending"` with `check: "needs_prover"`. The Names approval sheet
  explains in one line why a one-time ~80 MB proving tool is needed and offers to download it into
  Names' own data folder (`~/.config/logos-names/bin/names-lez04`, SHA-256 verified before use,
  never into Basecamp's plugin folder). While downloading, `check` is `"downloading_prover"`; once
  verified, the simulation starts automatically (`running` → `ready`). If the person declines, the
  request ends `rejected` with `"You declined downloading the proving tool. Nothing was sent."`
- **Nothing you write decides what the person sees.** The names CLI simulates the call twice
  when you ask: the wallet's own dry run of the exact transaction, and a replay of it with LEE's
  executor that shows what each account ends with. `check` is `running` meanwhile (seconds to a
  minute), then `ready` or `failed`. The sheet shows what the simulation found: what `account`
  receives and pays, per asset; who signs and who pays the fee (for a `signer` call, `account` is
  labelled "Receives into"; `signer` is labelled "Signs and pays the fee" when the simulation found
  that it pays, else "Signs", and the privacy lines name the account that does pay); the fee (about, at
  most, and payer balance); every public account's change; the programs with their Program Registry
  status and whether your app used them before; what becomes public and that `account`'s ID doesn't;
  proving time and memory; then your summary, marked as your words.
- **Public-signer fee quote in `request_status`:** once `check` is `"ready"` for a call with
  `signer`, `request_status` includes a `quote` object built strictly from the public signer's
  figures (never private rows, private IDs, or private balances):

  ```json
  {
    "fee_about":     "<digits | null>",
    "fee_at_most":   "<digits | null>",
    "reserve":       "<digits | null>",
    "payer":         "Public/<base58>",
    "payer_balance": "<digits | null>",
    "covered":       true,
    "short_by":      "0",
    "reverts":       false,
    "refused":       false,
    "refusal":       null
  }
  ```

  `refusal` is `null` when approvable, or one of `"reverts"`, `"fee_short"`, `"over_max_fee"`,
  `"signer_debit"`, or `"other"`. Your app can show the exact public fee or top-up shortfall before
  the person approves.
- **Refused, whatever the person clicks:** a debit of LEZ or of a token beyond what you
  declared (from `account`, or from `signer` beyond `declared.signer_debits` and the fee); a change
  to data the account already keeps for a program the wallet can't value; a fee that can exceed
  your `max_fee`, or a payer that cannot cover the fee reserve (`covered: false`), or a call whose
  dry run reverts; a fee paid from another account when you said `account` or `signer`; the private
  account's ID in public state or events unless you set `reveal_account`; anything the simulation
  can't run or read.
- **Approving** starts a wallet job that simulates again and stops unless the effects are those
  the person approved, then proves on the person's computer with `RAYON_NUM_THREADS` capped at
  half the machine's CPU cores (minimum 1) so Basecamp stays responsive (with `RISC0_PROVER`
  cleared so the names tool uses its own prover, in-process or `r0vm`), sends and waits for the
  block. `state` is `running` with `phase`; `done` gives `tx`.
  You may `cancel_request` it until `phase` is `submit` (a cancel late in proving may come after it
  was sent: the request says so); the module can also pause and resume it (`private_call_control`,
  Names app only; no buttons in the app yet).
- One wallet job runs at a time: a call approved while another job runs stays pending, and the
  person is told why.

### App secrets

`app_secret(account, scope, context_hex, tag, first, count)` gives your app values derived from
one of the person's accounts that you were given:

```text
m_i   = HKDF-SHA256(ikm = the account's key, salt = "logos-names/app-secret/v1",
                    info = "logos-names/app-secret/v1/info" | u8 len(app) | app | u8 len(scope) | scope
                           | u16be len(context) | context | account id | u64be i)
value = SHA256(tag | m_i)        for i in first .. first + count
```

- **Scope `RFP022/exit` names an Ethereum address.** Its context must be the LEZ Bridge's exit
  layout, `cfgId(32) | token(20) | u256(denom) | ethDest(20) | u256(maxRelayFee)` (136 bytes);
  anything else is refused, never granted. For an `ethDest` the person hasn't approved for your app
  and that account, the answer is `{granted: false, request}` even when the scope is granted: the
  sheet shows the address in full, the four words the wallet makes itself (the bridge page's
  `logos-bridge/withdraw-to/v1` words, when the relay fee is 0) and the bridge (v4 to v7 by their
  Config), and needs a tick. Approved addresses are kept per (app, account) in the network's wallet
  folder (`app-secret-recipients.json`, no secret), and outlive taking the grant back. The Names
  app's own Bridge to Ethereum approves the address the person reads back and ticks at step 2
  (`approve_exit_recipient`, Names app only), so its own send-backs ask nothing more.
- `app` is your module's name as Basecamp gives it, never an argument: another app gets other
  values. `m_i` never leaves the wallet; you get `SHA256(tag | m_i)` for a tag of your choice
  (1-32 printable ASCII). `scope` is 1-64 printable ASCII, `context_hex` up to 256 bytes, `count`
  1-64.
- The same call gives the same values after the person restores the wallet from its recovery
  phrase (accounts made again in the same order are the same accounts). An account **imported**
  from a key (the wallet holds its key, no key tree of the phrase has it) gets values from the
  phrase too: `ikm` is the private key tree root's secret spending key `R`, under salt
  `logos-names/app-secret/imported/v1` and info prefix `logos-names/app-secret/imported/v1/info`
  (the rest of `info` as above, the account's id in it), so a wallet restored from the phrase
  alone makes them again (see [BRIDGE-SDK.md](BRIDGE-SDK.md) §1). The answer then carries
  `imported: true`. The CLI decides by key-tree membership and names the scheme
  (`names module app-secret` prints `scheme`; `names module account-scheme` answers it alone);
  the module refuses an imported account's values from a tool that names none.
- The first call for an (account, scope) returns `{granted: false, request}`: the person sees
  your app, the account, the scope, and that you get values from which the account's key can't
  be recovered and with which nothing can be spent. Poll `request_status`; once `approved`, call
  again. The person can take a grant back in Settings.
- At most 120 calls an hour per app; each runs the names CLI (about a second).
- Example, the RFP-022 bridge: the deposit master `s` of deposit `i` is `m_i` with scope
  `RFP022/deposit` and context `cfgId | token | u256(denom)`; asking with tag `RFP022/ck` gives
  the claim secret `k = SHA256("RFP022/ck" | s)`, while `s` stays in the wallet.

### Token sources

`propose_token_source(token_program, definitions_json)` asks the person to list a token
program's tokens with their holdings. `definitions_json` is `[{definition, name, symbol,
decimals, origin}]`, up to 16; the names are your words, shown with the definition IDs. The
program must speak the wallet's token messages (`wallet-tokens/`; the RFP-022 bridge's token
program does). Once approved, the Names app lists them as "Bridged tokens" with their decimals,
and can send them through the same path as its own tokens.

### Worked example: a private bridge claim

The RFP-022 bridge mini-app claims a Sepolia deposit to the person's private account `V`,
minted to a one-time address of `V` and sponsored from the bridge's float:

```qml
// 1. The claim secret, from the wallet (asked once per account and scope).
names("app_secret", [V, "RFP022/deposit", cfgId + token + u256(denom), "RFP022/ck", index, 1], function(v) {
    if (!v.granted) { requestId = v.request.request; poll.start(); return }
    k = v.values[0]                                   // the deposit was made with this k
})
// 2. The claim: ClaimPlan's accounts, in order (rfp-022 lez-bridge cli/src/main.rs).
var call = {
    programs: [bridge, tokenProgram, attestProgram],
    accounts: [
        { seed: anchorSeed, of: attestProgram, program: attestProgram },
        { seed: nullifierSeed, of: bridge },
        { seed: configSeed, of: bridge },
        { account: dUSDC, program: tokenProgram },
        { actor: "account", program: tokenProgram, openings: true },
        { seed: configSeed, of: bridge, program: "native" },
        { actor: "account", program: "native", openings: true }
    ],
    message: claimAttestedHex,                        // borsh(Message::Instruction(ClaimAttested {..}))
    openings: [sha256("RFP022/alias" + k)],
    fee_payer: "account",                             // paid from the sponsored credit
    declared: { credits: [{ asset: dUSDC, amount: "100000000" }], max_fee: "20000000" }
}
names("propose_private_call", [V, JSON.stringify(call), "Claim 100 dUSDC from Sepolia"], function(v) {
    requestId = v.request; poll.start()              // check → ready, then the person approves
})
```

The person sees the sheet in [BRIDGE-SDK.md](BRIDGE-SDK.md) §2: 100 dUSDC and 20,000,000 LEZ to
`V`, nothing leaving it but the fee, the float's and the supply's public changes, the one-time
address, and that `V`'s ID appears in nothing public. `scripts/bridge-claim-call.py` builds this
call from a demo run's frozen material.

### Worked example: a private Vest claim on LEZ 0.4.1 (public signer)

On LEZ 0.4.1, Vest claims a vested schedule into a granted private account `V` while a granted
public account `S` signs the claim and pays the network fee. This works for both native LEZ
schedules and token schedules (listing the token program alongside the vesting program):

```qml
// Native LEZ private claim (for a token claim, add tokenProgram to `programs`, the vault holding
// under `tokenProgram`, and `{ asset: "token:" + tokenDefHex, amount: claimAmount }` in `credits`):
var call = {
    programs: [vestProgram],
    signer: S,                                        // "Public/<base58>", granted to Vest
    accounts: [
        { seed: scheduleSeed, of: vestProgram, program: vestProgram },
        { seed: vaultSeed,    of: vestProgram, program: "native" },
        { actor: "account",   program: "native", openings: false, authorizes: false }
    ],
    message: claimMessageHex,
    fee_payer: "signer",
    declared: {
        credits: [{ asset: "LEZ", amount: claimAmount }],
        max_fee: "10000000"
    }
}
wallet.proposePrivateCall(V, call, "Claim vested LEZ privately", {
    update: function(req) {
        if (req.check === "needs_prover" || req.check === "downloading_prover")
            status = SDK.requestLine(req, "the claim")
        else if (req.quote)
            quote = req.quote                         // fee_about, fee_at_most, payer_balance, covered, short_by
    },
    done: function(req) {
        status = req.state === "done" ? "Claimed · tx " + req.tx : SDK.requestLine(req, "the claim")
    },
    failed: function(r) { status = r.error }
})
```

### Calls someone else pays for

On LEZ 0.4 a public transaction's fee payer is named in the transaction and signs it; it need
not be the account that makes the call (`lee` `FeeDeclaration`). So an account that holds no
LEZ, even one never used on the chain, can make a public call when another account (a relay)
pays: the account signs, the relay adds its own signature as fee payer and submits it. The
wallet does the first half: it signs as the person's account and gives the transaction back to
your app. **The relay sends it and pays the fee**; the wallet can't see what happens to the transaction
afterwards.

1. **Declare your programs once:** `declare_programs(programs_json, reason)`, a JSON array of 1
   to 8 program IDs. The person approves the list. A relayed call to any other program is
   refused before anyone sees it, and Settings takes the list back with the app's access.
2. **Propose the call:** `propose_relayed_call(account, call_json, summary)`. `account` is one of
   the public accounts you were given (`Public/<id>`). `call_json`:

   ```json
   {
     "program": "<root program ID>",
     "message": "<hex: the root call's message bytes, at most 16,384 bytes>",
     "accounts": [
       { "account": "<id>", "program": "<program ID, or native>" },
       { "seed": "<64 hex>", "of": "<program ID>", "program": "<program ID>", "new": true }
     ],
     "fee": { "payer": "Public/<the relay's payer>", "gas_limit": 120000, "tip": "0", "max_fee": "900000" },
     "privacy": "public_call"
   }
   ```

   - The root actor is `account` under `program`; `accounts` are the other actors the call
     declares (at most 16), in order; `program` defaults to the root program; `native` is an
     account's LEZ balance. A program account (`seed` + `of`) the call creates is marked
     `"new": true`, which adds its admission evidence.
   - Each entry has `account` **or** `seed`, never both: the wallet works out a program
     account's address from its seed and refuses an entry that also gives an address. (Unlike
     `propose_call` above, and unlike the names CLI's own `module public-call` input, which
     accept an address beside a seed when it matches.)
   - Every program named must be one you declared. The wallet's own Names registry (either
     network's) and its token program are refused, at declaration and in a call, as the root, as
     a declared actor's program or as a program account's owner. The programs that hold the
     person's bridged tokens on LEZ 0.4 (the token program each configured bridge's Config names;
     the wallet knows up to 4 bridges) are refused as the root only: a call to a bridge may still
     declare them. The wallet reads them from the chain, also keeps every one it has read and
     knows the default bridge's built in; if it can't read any one bridge's Config, it signs
     nothing. The token program of a token source an app added is refused as the root too. Each rule is applied again at approval and at re-sign.
   - **One exception: a burn to send tokens back to Ethereum** (feature `relayed_bridge_burn`).
     A bridge's token program may be the root of exactly one shape: `BurnWithNotice` (variant
     10, 145 bytes: definition, amount u128 LE, notify account and program, a 32-byte memo E)
     of one denomination of a token registered in the Config of a bridge whose vault releases by
     proof (built in: bridge v4 `BKXe3q5J…JBf`, v5 `CuV1ctZ2…DMA`, v6 `4PxaLAfP…QWed` and v7
     `CdijfhGn…TM93`; v2 and v3 share their token program and are refused; v4 to v7 share it too, and
     each bridge's Config lists only its own wrapped definitions, so a token burns only toward its
     own bridge), notified to that bridge's Config PDA, declaring exactly
     `[{account: <definition>, program: <token program>}, {seed: <Config seed>, of: <bridge>,
     program: <bridge>}]` (not `new`), with privacy `bridge_public_burn`, burns not frozen. The
     wallet reads that Config at proposal, sheet, approval and re-sign (failing closed); its own
     build must reach only the root and those two accounts, give no LEZ balance and create
     nothing. Both programs are declared as usual. Anything else to that root stays refused. The
     sheet then shows what is burned (amount and token from the Config), the bridge, the exit
     commitment and "This destroys the wrapped tokens on Logos and can't be undone; the ETH is
     released on Ethereum after the bridge's steps." The Ethereum address is not in the burn (only
     E), so the wallet can't check it: name it in your `summary`, which the sheet labels as your
     words. Shape and vector: rfp-022 `modules/NAMES-SEND-BACK.md` §7, `public-burn-v1.json`.
   - `fee` is the fee declaration exactly as signed: the payer, the gas limit, the tip and the
     max fee. The payer must not be the signing account, nor any account of the person's wallet
     (that is an ordinary call, `propose_call`), and the call must not declare an actor of the
     payer's account.
   - `privacy` picks the sheet's privacy line from a fixed list; it is never free text:
     - `public_call` (the default): "Public: this account, the program it runs, the bytes it sends
       and what it changes, and the account that paid the fee."
     - `bridge_public_claim`: "A public claim publishes the claim secret and links the Sepolia
       deposit to this account."
     - `bridge_public_burn` (the burn above only): "A public burn publishes this account, the
       amount and an exit commitment; the Ethereum address stays hidden until the release."
3. **The wallet builds it** at once (names CLI `module public-call plan`: the account's and the
   payer's nonces from the chain, no proof, a second or two). A call it can't build is refused
   with the reason, and nobody is asked. `request_status` gives `check: "ready"`.
4. **The person sees a sheet made from that build**, never from your words: your app's name, the
   network (LEZ 0.4 · bridge test network), the program as `unknown program <id>` with what the
   Program Registry says of it (the wallet doesn't decode the message bytes, and a warning says
   so: the person ticks it before approving), the account that signs, who pays the fee and its caps, each other
   account reached (its LEZ balance or its data), the program accounts it creates, the SHA-256 of
   exactly what is signed, the privacy line, that the wallet sends nothing and can't see what
   happens afterwards, and then your `summary`, labelled as your own words. Every text that
   comes from an app or the chain is shown as plain text, one line, with control, bidi and
   zero-width characters removed. A build that differs from the request in any field is refused.
5. **Once approved**, the wallet builds the call again and signs it only if it is still the call the
   person saw (the same hash: an account or payer used since gives another one). `request_status`
   then gives `state: "done"`, `transaction` (the half-signed `PublicTransaction`, hex of its borsh
   bytes) and `hash`. The request is used up: approving it again is refused, and the transaction
   can be submitted once on this chain (rc3 binds no chain id: after a reset of the test network,
   or on another LEZ 0.4 chain where the account's nonce comes back to what it was, the payer
   could submit it again).
6. **If the relay says it is busy** (its payer's nonce moved), call `resign_relayed_call(request)`:
   the wallet builds the call again and signs it only if nothing but the payer's nonce changed
   (at most 3 times, within 10 minutes of the approval). A refusal's `code` says what to do:
   `unchanged` (the payer's nonce hasn't moved; send what you have), `landed_or_used` (your
   account's nonce moved: the call may have landed; check the chain first), `ask_again` (propose
   it again) or `refused`. A re-sign is also `ask_again` when the wallet has seen the bridge test
   network reset since 30 s before the call was asked (`bridge-net.json`'s `reset_at`; a read stamps it up to 25 s early): a
   new build after a reset is on a chain the person never saw the call on.

**What the account's signature covers (LEZ v0.4.0-rc3).** The SHA-256 of the whole borsh message
under `/LEE/v0.3/Message/Public/`: the declared actors and signing accounts, the root call and its
bytes, the fee declaration (payer, gas limit, tip, max fee), both signers' nonces, and the
admission evidence. So the relay can't give the transaction another payer, other caps, another
byte or another actor without breaking the account's signature. It names the account's current
nonce, so on this chain it lands at most once and dies with the account's next transaction. rc3
binds no chain id and carries no validity window: after a reset of the test network, or on another
LEZ 0.4 chain where the account's nonce comes back to what it was when it signed, the payer could
submit it again. The request itself expires after 10 minutes like every request.

**What stays unbound, and why.** The wallet refuses a re-sign after a reset it has seen (step 6).
It can't do more on rc3, because the signature carries no chain id: (1) a transaction already
signed and handed back stays good on any LEZ 0.4 chain where both signers' nonces match, and the
wallet can't take a signature back; (2) the wallet knows of a reset only once it has read the
bridge test network since (its balances read, at most every 30 s, while asked for), so a reset no
read has seen yet doesn't stop a re-sign (the account-nonce rule still does when the new chain's
nonce differs); (3) the reset record follows the bridge test network's endpoint, not the zone a
call was asked in (`asked_here` checks the zone and its configured channel); (4) a missing or
unreadable record means no reset known. Binding the chain into what is signed waits for LEZ. Checked by the names CLI's test `a_half_signed_call_verifies_and_binds_its_payer`
(vector `cli/tests/vectors/public-call-v1.json`). The full argument, statement by statement with
its test, is in [basecamp-module/rust-lib/SIGNING.md](../../basecamp-module/rust-lib/SIGNING.md).

### Worked example: a relayed public bridge claim

The RFP-022 bridge claims a Sepolia deposit to a public account `C` that holds no LEZ; its
relay pays the fee (rfp-022 `lez-bridge/cli/src/relay.rs`, `public-demo/relayer/relayer.py`).
The bridge mini-app does the bridge's part and the wallet only signs:

```qml
// Once: the programs this app will ask the person to sign calls to.
names("declare_programs", [JSON.stringify([bridge]), "To claim your bridge deposits"], function(v) { requestId = v.request; poll.start() })
// The relay's payer and caps, from the chain's endpoint (the bridge's own JSON-RPC methods).
//   bridge_relayInfo -> {payer, max_gas, max_fee}
// The claim: ClaimPlan's accounts in order after the root (relay.rs `build`), the message
// borsh(Message::Instruction(ClaimAttested{...})) the bridge builds from the Sepolia logs.
var call = {
    program: bridge,
    message: claimHex,
    accounts: claimActors,                          // [{account|seed+of, program}], no payer actor
    fee: { payer: "Public/" + info.payer, gas_limit: info.max_gas, tip: "0", max_fee: String(info.max_fee) },
    privacy: "bridge_public_claim"
}
names("propose_relayed_call", ["Public/" + C, JSON.stringify(call), "Claim 100 dUSDC from Sepolia"], function(v) {
    requestId = v.request; poll.start()             // check: ready, then the person approves
})
// request_status(requestId) -> {state: "done", transaction, hash}
// then: bridge_relayClaim [transaction] on the chain's endpoint; the relay checks it, co-signs, submits.
```

What the bridge mini-app still does itself: read the deposit leaves from the Sepolia vault's logs
and its proof, build the claim message exactly as `relay.rs` does, pick the gas limit and max fee
within the relay's caps (`bridge_relayInfo`), and hand the signed transaction to
`bridge_relayClaim`. The wallet never reads Sepolia, never talks to the relay and never decodes
the bridge's message: the sheet names the bridge program by its ID and registry label and shows
the message's hash.

### Limits

| Limit | Value |
|---|---|
| Requests waiting, per app / in all | 4 / 32 |
| Requests per app per hour | 30 |
| Time a request waits for an answer | 10 minutes |
| Accounts an app can be given | 8 |
| Apps with access | 64 |
| `reason`, `summary` | 280 characters; control and bidi characters are removed |
| Actors a call reaches besides the signer's own / its message | 16 / 2,048 bytes |
| A private call's programs / actors besides its root / message / one-time addresses | 4 / 16 / 16,384 bytes / 4 |
| `app_secret` values per call / calls per hour / grants per app | 64 / 120 / 16 |
| A relayed call's actors besides its root / message / declared programs per app | 16 / 16,384 bytes / 8 |
| Token sources / definitions each | 16 / 16 |

Requests and grants are kept in `~/.config/logos-names/provider.json`. The
file is mode 0600 and written atomically, so a grant survives a restart and a
crash never leaves a half-written file.

## Drop-in SDK for apps: the Names Wallet SDK

**Names Wallet SDK 1.0.1** (`sdk/qml/`, `VERSION` in `NamesWalletSDK.mjs`; it speaks SDK
version `1.0`, `SDK_VERSION`). Every Basecamp `ui_qml` app of ours uses it the same way: copy
the two files into the app's `qml/` folder, unchanged, as the design kit is copied, and never
edit the copy (update it by copying again). The app never names a wallet: the SDK finds the
one installed (Names, or any wallet that [implements the SDK](#implementing-the-sdk-in-another-wallet))
and sends every call there.

| File | What it is |
|---|---|
| `sdk/qml/NamesWalletSDK.mjs` | Everything: finding the wallet, the calls, retries, waiting, states, words and LNS lookups. Plain JavaScript, so `node --test sdk/NamesWalletSDK.test.mjs` tests it. |
| `sdk/qml/NamesWallet.qml` | The QML side, about 150 lines: Basecamp's bridge (`logos`), one timer per wait, this app's remembered choice of wallet (QtQuick.LocalStorage, made only when there are several wallets; without it the choice lasts until the app closes), and the wallet's app brought forward with `basecamp.apps.launch`. It mirrors the state in properties to bind to. |

Your `metadata.json` declares `"uses": [{ "intent": "basecamp.apps.launch" }]`. Then, in
`Main.qml`:

```qml
NamesWallet { id: wallet; app: "my_app_ui"; bridge: typeof logos !== "undefined" ? logos : null }

Component.onCompleted: wallet.check({ chain: "<your chain's channel, 64 hex>" }, function(w) {
    // w.state: checking | none | choose | missing | unsupported | otherZone | disconnected | asking | connected
    // w.current: {module, display_name, app, sdk_version}; w.accounts: [{account, account_kind}]
})
Text { text: wallet.problem }                                   // the shared words for the state
Repeater { model: wallet.status === "choose" ? wallet.wallets : []   // several wallets installed
           delegate: Button { text: modelData.display_name; onClicked: wallet.chooseWallet(modelData.module) } }
```

A wallet module is called only once it is loaded: Basecamp loads it with its own app (opening
Names once is enough), so `missing` says to open it.

### Which wallet: `listWallets` and `getWallet`

- `listWallets(done)` gives the installed packages that declare the SDK: `[{module,
  display_name, sdk_version, app}]`, Names first. Each is asked `get_config` for its
  `wallet_sdk`; `sdk_version` is null for one that isn't running or doesn't implement it.
- `getWallet(done)` gives the wallet this app uses, `{module, display_name, app, sdk_version}`:
  - **one installed:** it;
  - **several:** the one the person chose for this app before (kept by `NamesWallet.qml` under
    the app's `app` name), else `status` becomes `choose` with `wallets` listed, and `done` runs
    once the app calls `chooseWallet(module)` (remembered from then on; `forgetWallet()` asks
    again);
  - **none:** `done(null)`, `status` `none`, `problem` "No wallet installed: install Names from
    Basecamp's app list."
- `check`, and any call made before it, call `getWallet` first. Since Basecamp 0.4.1 restricts
  `package_manager` to Basecamp itself, the SDK no longer queries `package_manager`: by default it
  probes Names (`names`) directly (and uses `host.wallets` when an explicit candidate list is
  supplied).

How it finds them, and why this way: Basecamp 0.4.1 restricts `package_manager` and
`package_downloader` to Basecamp's own Package Manager, and a QML app can't read another package's
files (Basecamp's QML sandbox, `app/restricted/QmlSandbox.cpp`). So by default the SDK targets
Names (`names`) directly and reads `get_config` to confirm it is loaded and speaks SDK `1.0`.
When a host provides candidate wallet descriptors (`host.wallets`), `walletRows` filters core
modules (`type` `core`) whose `category` is `wallet`, plus `names`.

### What it does for you

- **Every argument as text.** Basecamp's call checker refuses a QML number for an integer
  parameter (`expected integer, got number`); the SDK sends `String(x)` for numbers, `true` /
  `false` as text and objects as JSON.
- **Busy is retried**, five times, 1.5 s then a step longer each time, each retry on a timer of
  its own (two calls retrying at once both come back). Busy promises nothing happened, so a
  proposal is retried too.
- **An unclear answer** (none, or not the SDK's envelope: the wallet is usually restarting
  after an update) is retried only for reads (`READS`). A `propose_*` call is never sent twice:
  it fails `uncertain`, with "Names Wallet didn't answer, so it may have taken the request. Look
  in Names before asking again."
- **The wallet missing** (installed but not running, or no Basecamp bridge) sets `status` to
  `missing` with `WORDS.missing`. A wallet whose `get_config` declares no SDK version of the same
  major version as this file sets `unsupported`, and nothing more is asked of it. Another network
  than `check({chain})`'s sets `otherZone`.
- **Waiting** reads `request_status` every 2 s, one read at a time, until the request is no
  longer `pending` or `running`; `requestLine(request, "the payment")` says the end in plain
  words (declined, expired after 10 minutes, withdrawn, failed with why).
- **Going to the wallet and back:** `connect` and every proposal bring the wallet's app
  forward (`get_config().wallet_sdk.app`; `names_ui` for Names); it shows your app again once
  the person answers.

### The calls

Each takes callbacks; none blocks. `handlers` is `{sent, update, done, failed}` (`waiting` for
`connect`), any of them optional. `failed(r)` gets `{ok: false, error, busy?, missing?,
unclear?, uncertain?, none?}`, `error` in plain words.

| Call | What it does |
|---|---|
| `listWallets(done)`, `getWallet(done)`, `chooseWallet(module)`, `forgetWallet()` | Which wallet (above). |
| `check({chain}, done(w))` | `getWallet`, then `get_config` (features, zone, `wallet_sdk`), then `granted_accounts`. Sets `status`. |
| `connect(reason, {accountHint, open}, {waiting, done, failed})` | `request_access` (`request_access_with` when you give a hint and the wallet has it), brings the wallet forward, waits, then `check`s again. `done(request)`: `state` is `approved` when the person gave access. |
| `balances(done(list), failed)` | `account_balances`: `[{account, account_kind, balance, updating, error}]`. `SDK.withBalances(accounts, list)` joins them. |
| `proposeCall(program, accountsJson, instructionHex, summary, handlers, {open})` | `propose_call`, then waits. `sent(request, watch)` once it is in the wallet; `done(request)` at the end (`state` `done` with `tx`, or `rejected`, `expired`, `cancelled`, `failed`). |
| `proposePrivateCall(account, call, summary, handlers, {open})` | `propose_private_call`, then waits. `account` is a granted `Private/<id>`; `call` is the call object or JSON string (including optional LEZ 0.4.1 `signer`). `update(request)` receives `check` (`needs_prover`, `downloading_prover`, `running`, `ready`, `failed`) and `quote` once simulated. |
| `proposeTransfer(asset, amount, destination, handlers, {open})` | `propose_transfer` the same way. |
| `propose(method, args, handlers, {open, status, cancel})` | any other `propose_*` that answers a request (`propose_inscription`, `propose_private_call`, `declare_programs`, `propose_relayed_call`, `propose_token_source`). NFT requests are read and withdrawn by their own methods: pass `{status: "nft_request_status", cancel: "cancel_nft_request"}`. |
| `watch(request, handlers, {status, cancel})` | waits on a request you already have; returns `{stop(), withdraw()}`. |
| `withdraw(requestId, done, failed, cancelMethod)` | `cancel_request` (or `cancelMethod`) while pending; the watch then ends `cancelled`. |
| `disconnect(done, failed)` | `drop_access`; `status` becomes `disconnected`. |
| `resolve(name, done(r))` | LNS name → account, through the wallet's `resolve`, one `forward` followed (as a payment to it is). See below. |
| `reverse(account, done(r))` | account → its LNS name, through the wallet's `reverse`. See below. |
| `show(nameOrAccount, done(r))` | brings Names forward on that name's card (a name, `name.lez`, or a base58 account with its name): the `names.open` intent, read only. `r` is `{ok, error}`. Needs `{ "intent": "names.open" }` in your `uses`; Basecamp may ask the person once to let your app open Names. Check `get_config().features` for `"show_name"` first. |
| `call(method, args, done, failed)` | any other method of the wallet, with the same retries (`app_secret`, `resign_relayed_call`, `granted_nfts`, …). |
| `has(feature)`, `open()` | a `get_config` feature (after `check`); bring the wallet forward. |

Not covered by 1.0.0 beyond `call`: membership proofs (`request_membership_proof` answers
`awaiting-approval` and `membership_proof_status` has states of its own, so `watch` doesn't
fit them), and `app_secret`'s `{granted: false, request}` answer (watch `request.request`, then
call again).

`resolve` answers exactly one of:

```js
{ ok: true,  name: "alice", display: "alice.lez", account: "<base58>", forwardedFrom: null, lapsed: false }
{ ok: true,  name: "alice", ..., forwardedFrom: "old" }     // "old" points to alice
{ ok: false, code: "not_registered", name, error }          // nobody holds it
{ ok: false, code: "no_account",     name, error }          // it publishes no account
{ ok: false, code: "refused",        name, error }          // not a name (the wallet's words)
{ ok: false, code: "missing" | "unavailable", name, error } // no wallet there / didn't answer
```

`reverse` answers `{ok: true, account, name, display}` (`name` and `display` null when the
account set none) or `{ok: false, code, account, error}` with the codes above. Neither needs
access, and neither returns anything but the name's public record (see [LNS
lookups](#lns-lookups-for-any-app)); the SDK keeps only these fields of it.

### Implementing the SDK in another wallet

Any wallet built to these rules works with every app that uses the SDK, unchanged.

1. **Declare it.** In the wallet's core module `metadata.json` (the module apps call):
   `"type": "core"` and `"category": "wallet"`. Its `display_name` is what the person sees when
   choosing. Names' own: `basecamp-module/metadata.json`.
2. **Say which version, and which app answers.** `get_config()` answers, in the usual
   envelope, at least `{"features": [...], "zone": {"id", "channel", "home"}, "wallet_sdk":
   {"name": "names-wallet", "version": "1.1", "app": "<your ui_qml app>"}}`. `app` is the app the
   SDK brings forward (`basecamp.apps.launch`) for the person to answer. The SDK uses a wallet
   whose major version is its own (`speaks`).
3. **Answer the calls** with the names, arguments (all text) and reply shapes on this page:
   `request_access` / `request_access_with`, `granted_accounts`, `account_balances`,
   `propose_transfer`, `propose_call`, `request_status`, `cancel_request`, `drop_access`,
   `resolve`, `reverse`, and any others your wallet offers. Every reply is `{success, value,
   error}`; a call that can't be taken now answers `{success: false, busy: true, value: null,
   error}` and must have changed nothing. A request's `state` is one of `pending`, `approved`,
   `running`, `done`, `failed`, `rejected`, `expired`, `cancelled` ([A request](#a-request)).
4. **Identify the app from the call** (`current_caller()`), never from an argument, and show the
   person every request before anything is signed ([Security model](#security-model)).
5. **Bring the app back** when the person answers, with `basecamp.apps.launch`, as Names does.

Names implements it in `basecamp-module/rust-lib/src/lib.rs` (`wallet_sdk()`, `public_config`).

### Worked example: Vest

Vest (jefdiesel/vest, `miniapp/qml/Main.qml`) pays tokens out over time and signs every change
through the person's wallet; it has no signer of its own in Basecamp. It uses only the SDK, and
never names a wallet:

```qml
NamesWallet { id: wallet; app: "vesting_ui"; bridge: typeof logos !== "undefined" ? logos : null }
readonly property bool canCreate: wallet.features.indexOf("call_reads_clock") >= 0

// Where the wallet stands, on Vest's own chain; then the vesting module is told the accounts.
wallet.check({ chain: info.network.chain_id }, function(w) {
    if (w.state === "connected") wallet.balances(function(b) {
        call("set_accounts", [JSON.stringify(Logic.namesAccounts({ accounts: w.accounts }, b))], readChain)
    })
})

// Connect.
wallet.connect("To show your vesting schedules and claim what has vested to you", {}, {
    waiting: function(v) { accessRequest = v },
    done: function(v) { say(v.state === "approved" ? "Connected." : Logic.requestLine(v, "the connection")) }
})

// A claim: the vesting module builds the call, the wallet shows it, the person approves.
wallet.proposeCall(c.program, c.accounts_json, c.instruction_hex, c.summary, {
    sent: function(v, watch) { claimRequest = v },               // "Withdraw the request" → wallet.withdraw(v.request)
    update: function(v) { claimRequest = v },
    done: function(v) { say(v.state === "done" ? "Claimed … · tx " + v.tx : Logic.requestLine(v, "the claim")) },
    failed: function(r) { say(r.error) }
})

// The payout box: an LNS name is looked up through the wallet, and the schedule is made for
// the account it found.
wallet.resolve(typed, function(r) { payee = Logic.payeeFromNames(typed, r) })
```

Vest keeps its own words (which network to switch to, what a claim is) in its `logic.mjs`; the
request lines and the wallet states' words are the SDK's shared ones.

## Methods for the Names app

Only the Names app (`names_ui`) and the host may call these. Any other app
gets `only the Names app can do this`.

| Method | Value |
|---|---|
| `pending_requests()` | the waiting connect, transfer and call requests (not inscriptions), oldest first, with everything the prompt shows and `choices`: `[{account, account_kind, pays, label, granted}]`. A transfer or a call also has `zone`, `zone_name`, `zone_in_use` (false: it can't be approved until the person switches to that zone) and `zone_removed`. A payment comes from the wallet's main public or private account (`pays`). A call can be signed by any of its public accounts; those beyond the main one are read in the background and can appear a few seconds later |
| `approve_request(request_id, account)` | approves with one of the request's `choices` (for `connect`, one or more separated by commas). A transfer starts as a CLI job, and its `job` is in the value. If the wallet is busy, the request stays pending and the error says so |
| `reject_request(request_id)` | the rejected request, of any kind |
| `request_outcome(request_id)` | `{id, app, kind, state, tx, error, problem, decided, finished, account}` of any request: `error` is what the app was told, `problem` the whole reason a call or payment failed. Basecamp gives a call 20 s and an approved call waits for its block, so the Names app reads this when `approve_request`'s answer doesn't come back |
| `pending_inscriptions()` | the waiting inscription requests, oldest first: `{id, app, publisher, says, submission, text, created, expires, choices}`. `choices` is `[{key, balance, label?, title?}]`, the accounts the person's node holds, named as the Blockchain tab names them and without an empty account they hid. If the node can't be asked, `choices` is empty and `node` says why |
| `approve_inscription(request_id, from_key)` | inscribes it from that account and answers when the node has taken it (`done`) or may have (`failed`). Refused before anything is sent (the key isn't one the node holds, the node is stopped, the account can't pay the fee): the request stays pending and the error says why |
| `chain_inscribe(from_key, text, send)` | with `send` false, the plan the sheet shows: `fee_estimate`, the node's own fee for this inscription from this account, asked in a way that holds none of the account's funds (`null` when the node can't say; an error when it is above the 100,000 a send pays) |
| `app_grants()` | `[{app, accounts, since}]` |
| `revoke_app(app)` | `{revoked}`; also its secret grants and remembered programs |
| `secret_grants()` / `revoke_secret(app, account, scope)` | `[{app, account, scope, since}]` / `{revoked}` |
| `private_call_control(request_id, action)` | `pause`, `resume` or `cancel` an approved private call until it is being sent |
| `token_source_holdings()` | `[{token_program, app, holdings: [{account, account_kind, definition, name, symbol, decimals, origin, balance}], updating, error}]` |
| `cli_token_send_source(token_program, definition, amount, to, from_private, to_public)` | a token send job, as `cli_token_send`, for a token source's token |
| `remove_token_source(token_program)` | `{removed}` |
| `token_info(definition)` (0.21.2, `add_token`) | what the token at that address is: `{definition, program, name, supply, authority, short}`, read now from the chain; refused in plain words when it isn't a token of the network's token program (which program's data is there, if any), or off the profile's chain |
| `token_slots(definition, accounts)` | each of `accounts` (JSON list of `Public/<id>`; empty: the wallet's public accounts) and its slot for that token: `{read: {token, accounts: [{account, slot, amount, other, other_name, native}]}, updating, error, fee, fund}`; `slot` is `holds_this`, `free`, `holds_other`, `definition`, `unseen` or `unreadable`; read in the background (`read` null until in); `fee` `{about, at_most}` of a set-up, `fund` what `token_new_account` sends |
| `add_token(definition, account)` | the account already holds it: added to the list at once (`{state: "added"}`); free with LEZ: the wallet's own set-up request for the approval sheet (`{state: "pending", request}`); anything else refused in one sentence |
| `token_new_account(definition, from)` | makes a new public account named after the token and queues the wallet's own request to send it `fund` LEZ (three times a typical call's fee held at most; what is left stays there) from `from` (paid by its initial key): `{account, amount, request}`; once done, `add_token(definition, account)` |
| `tokens_added()` / `forget_token(definition)` | `[{definition, name, account, state, request}]`, `state` `ready` or `setting_up`, kept per wallet and network; `forget_token` only takes it off the list |
| (in `pending_requests`) the wallet's own requests | `app: "names_ui"` with `own` (`token_setup`, `token_fund`), `title`, and `account`, the one account the person picked: `choices` is that account only, there is no publisher check, and `approve_request` takes only it. A funding transfer may come from any of the wallet's public accounts (not only the main one) |
| (in `pending_requests`) a private call's `sheet` | `{lines, public_changes, privacy, programs, warnings, refusals, refused, digest}`; Approve works only when `check` is `ready` and `refused` is false |

## Worked example: a tip jar

Throughout this example, `tipjar_ui` is a Basecamp `ui_qml` app with `names`
in its dependencies. It connects, shows the balance of the account it was
given, and asks to tip `alice` 1,000 LEZ.

### QML

```qml
import QtQuick

Item {
    id: tipjar
    property string requestId: ""
    property string status: ""
    property var accounts: []

    // Every names call answers {success, value, error} as JSON text.
    function names(method, args, done) {
        logos.callModuleAsync("names", method, args, function(reply) {
            var r = JSON.parse(reply)
            if (r.success) done(r.value)
            else status = r.error
        }, 20000)
    }

    // 1. Connect. The person picks the accounts in the Names app.
    function connect() {
        names("request_access", ["Show your balance and send tips"], function(v) {
            if (v.state === "approved") { accounts = v.accounts; return }
            requestId = v.request
            status = "Approve in the Names app…"
            poll.start()
        })
    }

    // 2. Propose a transfer. The person picks the account it comes from.
    function tip() {
        names("propose_transfer", ["LEZ", "1000", "alice"], function(v) {
            requestId = v.request
            status = "Approve the tip in the Names app…"
            poll.start()
        })
    }

    // 3. Wait for the answer.
    Timer {
        id: poll
        interval: 2000
        repeat: true
        onTriggered: names("request_status", [tipjar.requestId], function(v) {
            if (v.state === "pending" || v.state === "running") return
            poll.stop()
            if (v.kind === "connect" && v.state === "approved") tipjar.accounts = v.accounts
            tipjar.status = v.state === "done" ? "Tip sent from " + v.account
                          : v.state === "approved" ? "Connected"
                          : "Not sent: " + (v.error || v.state)
        })
    }

    // Balances: answered at once, refreshed in the background.
    function balances(done) { names("account_balances", [], done) }
}
```

Use `x["public"]` rather than `x.public` in QML. Some Qt builds refuse a
reserved word after a dot, so this API uses `account_kind` throughout.

### C++ (a `ui_qml` app with a C++ backend)

The module builder generates a typed wrapper for each dependency from the
module's interface (`names_api.h`), with the method and parameter names as
written above. Calls return the reply as `QString` JSON. The async variants
pass that `QString` to your callback. Check the generated header for the
exact signatures in your build.

```cpp
#include <QJsonDocument>
#include <QJsonObject>

// Returns the reply's "value", or an empty object and the error in `error`.
static QJsonObject valueOf(const QString& reply, QString* error) {
    const QJsonObject r = QJsonDocument::fromJson(reply.toUtf8()).object();
    if (!r.value("success").toBool()) { *error = r.value("error").toString(); return {}; }
    return r.value("value").toObject();
}

void TipJar::connectWallet() {
    QString error;
    const QJsonObject v = valueOf(modules().names.request_access("Show your balance and send tips"), &error);
    if (!error.isEmpty()) { emit failed(error); return; }
    if (v.value("state").toString() == "approved") { emit connected(v.value("accounts").toArray()); return; }
    m_request = v.value("request").toString();   // poll request_status(m_request) on a timer
}

void TipJar::tip() {
    QString error;
    const QJsonObject v = valueOf(modules().names.propose_transfer("LEZ", "1000", "alice"), &error);
    if (!error.isEmpty()) { emit failed(error); return; }
    m_request = v.value("request").toString();
    m_poll.start(2000);
}

void TipJar::onPoll() {   // connected to m_poll's timeout
    QString error;
    const QJsonObject v = valueOf(modules().names.request_status(m_request), &error);
    const QString state = v.value("state").toString();
    if (state == "pending" || state == "running") return;
    m_poll.stop();
    if (state == "done") emit tipped(v.value("account").toString());
    else emit failed(error.isEmpty() ? v.value("error").toString(state) : error);
}
```

### A program call

The same flow applies to a contract call. For example, the testimonial program
(`testimonial/`) keeps each submission's list in a head account and each
testimonial in an account of its own, both derived from seeds. The person's
account signs and pays only the fee, so the call doesn't list `signer`:

```qml
names("propose_call", [
    testimonialProgramId,                                  // base58
    JSON.stringify([ { seed: headSeedHex },                // the submission's head (made if new)
                     { seed: nodeSeedHex } ]),             // this author's testimonial account
    messageHex,                                            // borsh(Message::Instruction(Post {..}))
    "Post a testimonial: “Names Wallet is great”"
], function(v) { requestId = v.request; poll.start() })
```

`state` becomes `done` with `tx` once the call is in a block and has not
reverted. A call the program refuses fails when the CLI tries it, before
anything is sent.

When an address in the call depends on who signs (here the testimonial
account is derived from the author), your app has to know the signer before it
proposes: let the person pick one of the granted public accounts in your app,
build the call for it, and tell them to choose the same account in the Names
sheet. If they choose another, the CLI's dry run refuses the call and nothing
is sent or charged.

### What the person sees

1. A sheet over the Names app with your app's name, as Basecamp gives it, and
   how long the request has left.
2. **Account selection.** For access, the Names wallet's accounts, as
   checkboxes. For a payment, its main public or private account. For a call,
   its public accounts. Accounts your app already has are marked.
3. **What will be sent or signed.** For a payment, the asset, amount and
   destination; for a token, also the token's name and ID and the token
   program's label and verification. For a call, the program's label and ID, its source
   verification, what the call can do, any warnings, the data size, the gas
   line, and your summary marked as your own words.
4. **Approve** or **Reject**. In Settings, under Connected apps, the person can
   take back any app's access.

## Worked examples: the reference mini-apps

Two complete Basecamp apps use only this SDK for everything that touches the
wallet. Their READMEs walk through connect → account selection → approval →
transaction with the code that does it, and record how they were tested:

- [Testimonial](../../apps/testimonial/README.md) (`apps/testimonial/`): a
  program call (`propose_call`) whose message and PDA seeds are built in
  JavaScript and checked against the program's Rust encoding, then a list read
  back from the chain with per-month counts. Its "Logos Blockchain" choice
  inscribes the testimonial there instead (`propose_inscription`).
- [Faucet](../../apps/faucet/README.md) (`apps/faucet/`): access and account
  selection, then a request to a disclosed, optional faucet service, with its
  rate limits explained and the balance watched with `account_balances`.

**Network access in a `ui_qml` app.** Basecamp gives a QML view no network (its
engine has a deny-all network access manager), so `XMLHttpRequest` can't reach
a sequencer or any other service. Wallet actions go through this SDK. For plain
reads or another HTTP service, give the app a small C++ backend (a universal
`ui_qml` module with a `.rep` file); both mini-apps show one.

## Security model

- **Identity is the caller, not an argument.** `current_caller()` names the
  calling module. A caller that can't be named is refused, and so is a module
  that names itself `host`.
- **Only the Names app decides.** `pending_requests`, `approve_request`,
  `pending_inscriptions`, `approve_inscription`,
  `reject_request`, `app_grants` and `revoke_app` refuse every app except
  `names_ui` and the host. This is the same check that guards the module's
  paying and signing methods (`cli_pay`, `cli_pay_account`, `wallet` and
  others), and those methods stay closed to other apps.
- **Nothing is signed before approval.** The only code that starts a payment
  or a signature for a request is `approve_request`. It runs only for the
  Names app, only on a pending request, and only with an account from that
  request's own `choices`. For a call, the account must also be one the names
  wallet holds when the person approves. A rejected, cancelled or expired
  request can never be approved. A failed call is never retried, because on
  LEZ 0.4 a failed transaction is still charged, and a send that timed out may
  still have gone through.
- **Private state is shown only with approval.** An app sees only the
  accounts the person ticked for it. It gets a private account's balance only
  if the person gave it that private account. A failed payment tells the app
  only that it failed.
- **Keys never leave their wallet.** Payments and calls both run in the names
  CLI, which signs with its own keys. The names module never holds a key for
  funds: an inscription's fee is paid by the person's node from its own
  keystore. The module holds only the inscription keys (one per chain account,
  mode 0600), which sign what an account's channel says and can move nothing.
- **An inscription needs no grant, and gets nothing.** The app that asks
  learns nothing until the person approves; then it learns the one account
  that paid (or was to pay, when the outcome is `failed`). The words are shown whole before approval, an app whose publisher
  can't be verified needs an extra tick, and a request that failed after it
  was handed to the node (taken under another hash, or no answer in time) is
  never offered again: its notes count as spent and the account inscribes
  nothing else until it lands or 15 minutes pass.
- **Prompts can't be spoofed by text.** Your `reason` and `summary` lose
  control, bidi-override and zero-width characters. The app shows them as
  plain text, labelled as your words.
- **Bounded.** The queue has limits per app and in total, a per-hour cap,
  expiry, and size limits, so an app can't flood the person or the disk.
- **A private call is shown as it is, not as the app says.** Its sheet comes from the wallet's
  simulation; a debit beyond what the app declared is refused; the job proves only a call whose
  effects still equal the approved ones, starting from the states it simulated. What the privacy
  check covers: the public state and events the call leaves, not the bytes of messages between
  programs.
- **App secrets are one-way.** An app gets `SHA256(tag | m)`; `m` and the account's key stay in
  the names CLI's wallet.

## Compatibility

- **Base private calls, `app_secret`, token sources, and private-call controls** need `names`
  `>=0.16.0`. Against an older module these methods don't exist: check with a call and fall back to
  telling the person to update the Names app.
- **Public-signer private claims on LEZ 0.4.1** (`signer`, `authorizes: false`,
  `fee_payer: "signer"`, `declared.signer_debits`, `token:<64 hex>` assets, `quote` in
  `request_status`, on-demand SHA-256-verified proving tool download, and `proposePrivateCall` in
  `NamesWalletSDK.mjs`) ship in **Names `0.20.0`** (`wallet_sdk.version = "1.1"`, SDK `1.1.0`).
  Check `get_config().features` for `"private_call_signer"` before proposing a public-signer
  private call; wallets speaking SDK `1.0` remain compatible with SDK `1.1.0` for all `1.0` calls.
