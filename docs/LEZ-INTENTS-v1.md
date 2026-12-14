# LEZ wallet intents: `lez.transactions.send` and `lez.tokens.send` (draft v1)

Proposal v1, 2026-12-14. Working provider (Names Wallet 0.24.0) and requester (ChunkTech 0.5.0) tested on the LEZ public testnet. Two Basecamp app-to-app intents for Logos Execution Zone (LEZ) signing: any app asks for them and any wallet answers. The app never names a wallet, links against one or calls a wallet module directly. Basecamp shows its confirm/chooser, the wallet shows its own approval, and the person decides.

- `lez.transactions.send`: run one or more public program calls, signed and paid by an account the person picks.
- `lez.tokens.send`: send an amount of LEZ or a token to an account or LNS name. The wallet chooses the holdings and any set-up transactions.

Both work on the QML path (`logos.request` / `onIntentRequested` / `logos.respond`) in Basecamp 0.4.x. The names and params stay the same on `intents_module` (0.5), so moving changes no contract.

## 1. Platform facts this spec rests on

Checked against Basecamp `eae5c3d` (the test kit build) and logos-view-module-runtime `9b8201c` (its pin), plus the same files at HEAD. The limits were also probed on a running copy on 2026-12-14: one value past each limit gives `bad_request`.

- **Payload:** plain data only. Depth ≤ 8 (the params object is level 1), ≤ 1,000 nodes, each string ≤ 65,536 characters, ≤ 4,194,304 characters in all strings and keys together, integers within ±(2⁵³−1). The same check runs on the result.
- **Failure carries nothing:** `{ok: false, data: undefined, error: <code>}`. Anything the caller must learn about partial work has to travel under `ok: true`.
- **What a provider may answer:** `cancelled`, `timeout`, `failed` or `bad_request`. Basecamp turns anything else, including `unavailable` and free text, into `failed`. Only Basecamp sends `not_declared` and `unavailable`.
- **Time:** Basecamp gives up on a provider 10 minutes after handing it the request, reading time included, and the caller gets `timeout` with no data.
- **Returning:** when a provider answers, Basecamp takes the person back to the requester (guide §8).
- **`params` in `provides`:** Basecamp checks only top-level names and types (`string`, `number`, `bool`, `object`, `array`). Everything nested is the provider's job.
- **Confirmation:** every request is confirmed by Basecamp, even with one provider. There is no "always use this app".
- **Testnet blocks:** LEZ public testnet 0.4.1 on 2026-12-14 had a 60 s slot. Over the last 40 blocks the median gap was 60 s, the mean 69 s and the longest 180 s (missed slots). Over the last 1,000 blocks the mean was 71 s.

## 2. Common rules (both intents)

**Version.** `version` (number, required) is `1` for this document. A new field, even an optional one, comes with a new version number, because a provider that silently ignored a field it didn't know would sign something other than what was asked. A provider answers `bad_request` to a version it doesn't support. A provider that supports version N also accepts every lower version. Callers send the lowest version that has what they use.

**Strict fields.** At a given version, a field the spec doesn't list (top level or nested) is `bad_request`.

**Network.** `network` (object, required) = `{"zone_id": "<64 lowercase hex>"}`, the zone the chain's sequencer reports (`getZoneId`). LEZ 0.4.1 signs for the zone. The wallet compares it with the zone it signs for. On a mismatch it tells the person on its own screen ("<app> asked for a different network") and answers `failed`, since the caller did nothing wrong. LEZ public testnet 0.4.1: `52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb`.

**Request reference (`ref`).** A string, required, 32–64 characters of `A–Z a–z 0–9 . _ -`, with at least 128 random bits (for example 32 random hex characters plus a prefix). The caller makes a new one for each thing it wants done.
- **What is recorded:** the wallet keeps an outcome under (requester, `ref`) for at least 24 hours once any transaction of the request may have been submitted. Declines and failures before anything was sent are not kept, so asking again with the same `ref` simply gets a fresh approval.
- **Asking again:** the same requester sending the same request with the same `ref` (same params, compared after parsing) gets the recorded outcome without the wallet asking the person or sending anything. If that request is still running, the wallet answers once it finishes. The same `ref` with a different request gets `bad_request`.
- **When to ask again:** only after `timeout`, never after `ok: true`. Basecamp's chooser may send the repeat to a different wallet. That wallet has no record and treats it as a new request with its own approval, so the caller tells the person it is asking the wallet what happened.

**Accounts and ids.** Account and program ids are base58 (32 bytes). An optional `Public/` prefix is accepted on input. Results write accounts as `Public/<base58>`. Hex is lowercase on output; wallets accept either case on input. Amounts and fees are decimal strings in base units.

**Who asked.** The wallet names the requester using `requesterName`, which Basecamp attests. It never uses a name taken from the payload.

**One at a time.** A wallet shows at most one of these requests at a time. It never replaces the request on screen with a newer one, since a swap under the person's cursor is the attack to avoid. It either queues the newer request or answers it `failed`. Approve acts only on the request the screen shows.

**Never remembered.** No "always allow" for these intents. Every request is approved by the person in the wallet.

**Time budget.** The wallet answers no later than 9 minutes after it received the request. It never starts a transaction after that point. An approval still unanswered at 9 minutes closes, and the wallet answers `cancelled`. Calls not started are reported `not_sent`, and the caller asks for them again with a new `ref`.

**Hold the answer while the person reads.** When something went wrong (`failed`, or a result where not every transaction is confirmed), the wallet shows the plain reason and answers only once the person closes that message, still within the 9 minutes. Basecamp moves the person back to the requester when the wallet answers, so a reason shown after answering would never be read.

**Why the wallet waits instead of answering at once.** The intents guide (§8, hand-offs) suggests a provider doing chain work answer once the work is started and let the caller read the outcome from its own source. These intents hold the answer instead, for three reasons:
- the result is the only way back to the caller;
- the caller can't find "its" transactions on chain without their hashes;
- the hashes exist only once the wallet has signed.

The budget keeps that inside Basecamp's 10 minutes.

**Error codes from the caller's side.**

| Code | Means | Sent by | Caller should say |
|---|---|---|---|
| `not_declared` | the caller's `metadata.json` lacks `uses: [{"intent": …}]` | Basecamp | (a bug in the app) |
| `unavailable` | no wallet provides it (or the caller isn't allowed) | Basecamp | "Install a LEZ wallet" (and link one) |
| `bad_request` | the payload breaks this spec | Basecamp or wallet | (a bug in the app; the reason is in the logs) |
| `cancelled` | the person declined, closed the chooser or approval, or the approval ran out of time | Basecamp or wallet | "Not sent" |
| `failed` | **nothing** reached the chain (wrong network, not enough LEZ, the wallet is busy) | wallet | "The wallet didn't send it" (the person has seen why) |
| `timeout` | no answer in time; work may or may not have happened | Basecamp or wallet | ask again with the same `ref` to learn the outcome |

A wallet answers `ok: false` only when it knows nothing reached the chain. Once any transaction may have been submitted, it answers `ok: true` with per-transaction states, even if a later one failed.

## 3. `lez.transactions.send`

### Params

| Name | Type | Req. | Meaning |
|---|---|---|---|
| `version` | number | yes | `1` |
| `network` | object | yes | `{zone_id}` (§2) |
| `ref` | string | yes | request reference (§2) |
| `description` | string | yes | ≤ 280 characters, shown as **the app's own words**. Control, bidi and zero-width characters are stripped. |
| `calls` | array | yes | 1–32 calls, in order |
| `account` | string | no | suggested signer, `Public/<base58>`. Pre-selected if the wallet holds it; the person still chooses. |

**A call:**

| Field | Type | Req. | Meaning |
|---|---|---|---|
| `program_id` | string | yes | base58 program id |
| `accounts` | array | yes | the transaction's accounts, in the exact order the program expects (1–16 entries) |
| `data` | array of strings | yes | the instruction bytes as lowercase hex, split into 1–16 segments of even length, each ≤ 65,536 characters. They are joined in order; the joined bytes are non-empty and ≤ 524,288 (512 KiB). |
| `label` | string | no | ≤ 80 characters, for progress lines |
| `refs` | array | no | `[{"offset": n, "from": i}]`: write the 32-byte hash of earlier call `i`'s transaction (same request, `i` < this call's index) into the joined data at `offset..offset+32` before signing this call. A transaction's hash is known once it is signed. Slots don't overlap and stay in bounds. ≤ 32 entries. |

**An account entry** (`accounts[k]`):

| Field | Type | Req. | Meaning |
|---|---|---|---|
| `account` | string | see below | base58 id, or `"signer"` = the account the person picks |
| `program` | string | no | whose state on that account the call reaches; default = the call's `program_id`. `11111111111111111111111111111111` (the native token) = the account's LEZ balance. |
| `seed` | string | no | 64 hex: the account is a program-derived account (PDA) with this seed. LEZ 0.4.1 declares a PDA by (owner program, seed), so the wallet needs the seed to build the transaction. |
| `seed_program` | string | no | the PDA's owner program; default = the call's `program_id`. Only with `seed`. |
| `authorizes` | bool | no | default `false`. `true` means the wallet signs for this account. In v1 only `"signer"` entries may authorize. |

`account` is required unless `seed` is given. When both are given they must match, and the wallet checks this.

Every call has at least one `"signer"` entry with `authorizes: true`. All `"signer"` entries in a request mean the same chosen account. That account signs every call and pays every fee. Each call is one LEZ public transaction.

**Order and pipelining.** The wallet signs and submits the calls in order, tracking the account's nonce itself. It may submit a call before the previous one is confirmed, or wait for each; waiting is allowed but not required. If a call fails, the wallet starts no further calls. Calls already submitted after it are reported as they stand (with pipelining, a later call can be in flight when an earlier one fails).

**Wallet checks, before showing anything:** version, network, `ref`, the limits above, ids parse, hex is valid, `refs` are in bounds and point backwards, seeds match, and nothing is unknown. Any failure is `bad_request`.

**What the approval shows:**
- the requester;
- the network;
- the signing account (chosen there);
- the number of transactions;
- each distinct program, with its registry label when the wallet knows one;
- every account touched;
- the fee estimate (about / at most);
- `description`, marked as the app's words.

A wallet may refuse calls it can't explain to the person (for example calls that reach token accounts or the signer's LEZ balance) and point apps to `lez.tokens.send` for moving tokens. It refuses with `bad_request` if the reason is the shape of the request, `failed` otherwise.

### Result (`ok: true`)

```json
{
  "version": 1,
  "account": "Public/<base58>",
  "complete": false,
  "calls": [
    {"index": 0, "status": "confirmed", "tx": "<64 hex>"},
    {"index": 1, "status": "submitted", "tx": "<64 hex>"},
    {"index": 2, "status": "failed", "reason": "funds"},
    {"index": 3, "status": "not_sent"}
  ],
  "fee_spent": "<decimal>"
}
```

- `status` is one of:
  - `confirmed`: in a block;
  - `submitted`: signed and accepted by the sequencer but not seen in a block when the wallet answered (the caller checks the chain by `tx`);
  - `failed`: rejected or reverted;
  - `not_sent`: never started, because of a failure or the time budget.
- `reason` (only on `failed`) is one of `funds`, `chain` (reverted/refused by the chain), `network`, `time` or `other`. Plain detail stays on the wallet's screen.
- `complete` is `true` only when every call is `confirmed`.
- `fee_spent` is optional.

### Example (one call, one segment)

```json
{
  "version": 1,
  "network": {"zone_id": "52a0e23142834d7fd34215a14622015982d3c0b2e5c0252a74addf9bb6671bcb"},
  "ref": "chunktech-3f9c1e0b7a2d4c58a1e6b0d9f2c47e15",
  "description": "Store hello.txt (121 bytes) on LEZ",
  "calls": [{
    "program_id": "Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb",
    "accounts": [{"account": "signer", "authorizes": true}],
    "data": ["00…"],
    "label": "hello.txt · piece 1 of 1"
  }]
}
```

### Sizing and splitting (callers)

A request must fit **all** of these:
- ≤ 32 calls;
- joined data ≤ 512 KiB per call;
- data of all calls together ≤ 4,000,000 hex characters (2,000,000 bytes; leaves room for ids, labels and keys under 4,194,304);
- ≤ 1,000 nodes.

Nodes = 1 (params) + top-level fields + 1 (network) + Σ per call [1 + its fields + segments + Σ(1 + fields) per account entry + Σ 3 per ref].

**Time.** A caller sizes for a wallet that waits for each block. At the testnet's 60 s slot that means at most **4 calls per request**: 4 blocks is about 4 minutes, and up to 8 when slots are missed, leaving the person time to read within 9 minutes. A wallet that pipelines finishes sooner. Either way, calls the wallet didn't start come back `not_sent`.

**Larger jobs** become several requests, run one after another. `refs` only point inside a request. For an earlier request's hashes, the caller writes those hashes into the data itself. It starts the next request only after every call of the previous one is `confirmed` (it checks `submitted` ones on chain first).

## 4. `lez.tokens.send`

### Params

| Name | Type | Req. | Meaning |
|---|---|---|---|
| `version` | number | yes | `1` |
| `network` | object | yes | `{zone_id}` |
| `ref` | string | yes | request reference |
| `token` | string | yes | `"lez"` for native LEZ, else the token definition's base58 id |
| `amount` | string | yes | decimal integer in base units, > 0, ≤ 2¹²⁸−1. The wallet shows it with the decimals **it** reads from the token definition, never with digits supplied by the caller. |
| `to` | string | yes | `Public/<base58>`, a bare base58 id, or an LNS name (`alice`) |
| `memo` | string | no | ≤ 280 characters, shown on the approval and kept in the wallet's history. **v1 puts no memo on chain.** |
| `from` | string | no | suggested sending account, `Public/<base58>`; the person still chooses |
| `token_program` | string | no | base58. Only for a network with more than one token program; the default is the network's own. |

The wallet works out everything else:
- which of the sender's holdings to spend;
- any set-up, such as the recipient's holding when it is new, or moving tokens between the sender's own holdings first;
- the fees.

Its approval reads like "Send 10 TKNB to alice (Public/…)". For an LNS name it shows both the name and the account it resolved to. A name that doesn't resolve is `failed`. A wallet that can't resolve LNS names at all answers `bad_request`, so callers that know the account id should send it (open question 6).

### Result (`ok: true`)

```json
{
  "version": 1,
  "from": "Public/<base58>",
  "to": "Public/<base58>",
  "to_name": "alice",
  "token": "<as asked>",
  "amount": "<as asked>",
  "complete": true,
  "txs": [
    {"kind": "setup", "status": "confirmed", "tx": "<64 hex>"},
    {"kind": "transfer", "status": "confirmed", "tx": "<64 hex>"}
  ],
  "fee_spent": "<decimal>"
}
```

- `to_name` is present only when the caller sent a name.
- `kind` is `setup` or `transfer`. `status` and `reason` work as in §3.
- `complete` is `true` when the `transfer` transaction is `confirmed`.

## 5. Declaring it

Wallet (`provides`; Basecamp enforces the top-level types):

```json
"provides": [
  {"intent": "lez.transactions.send", "params": [
    {"name": "version", "type": "number", "required": true},
    {"name": "network", "type": "object", "required": true},
    {"name": "ref", "type": "string", "required": true},
    {"name": "description", "type": "string", "required": true},
    {"name": "calls", "type": "array", "required": true},
    {"name": "account", "type": "string", "required": false}
  ]},
  {"intent": "lez.tokens.send", "params": [
    {"name": "version", "type": "number", "required": true},
    {"name": "network", "type": "object", "required": true},
    {"name": "ref", "type": "string", "required": true},
    {"name": "token", "type": "string", "required": true},
    {"name": "amount", "type": "string", "required": true},
    {"name": "to", "type": "string", "required": true},
    {"name": "memo", "type": "string", "required": false},
    {"name": "from", "type": "string", "required": false},
    {"name": "token_program", "type": "string", "required": false}
  ]}
]
```

App (`uses`; objects, not bare strings, or every request fails `not_declared`):

```json
"uses": [{"intent": "lez.transactions.send"}, {"intent": "lez.tokens.send"}]
```

Provider skeleton (QML):

```qml
Connections {
    target: logos
    function onIntentRequested(requestId, intent, params, requesterName) {
        if (intent !== "lez.transactions.send" && intent !== "lez.tokens.send") return
        // check params (§2–§4); bad -> logos.respond(requestId, false, undefined, "bad_request")
        // show the approval naming requesterName; declined -> respond(requestId, false, undefined, "cancelled")
        // send in order, start nothing after 9 minutes, let the person read any problem, then:
        // logos.respond(requestId, true, result, "")
    }
}
```

## 6. Security notes

- **The wallet decides what the person sees.** Basecamp can't check that the approval matches the payload (guide §6). The wallet is trusted with that, so it must render from the parsed payload, not from caller text. Caller text (`description`, `label`, `memo`) is always marked as the app's words.
- **Nothing is signed in the catalog yet**, so any package can claim to provide these intents. Basecamp's chooser shows the package name and "Unsigned". People should pick the wallet they installed. This is the main limit until package signing lands.
- **What the caller learns.** The signing account and transaction hashes reach the caller only in an `ok: true` result: after an approval, or on a repeat of its own `ref` (§2). That repeat is keyed on the requester name Basecamp attests, which is not yet signed, and on a `ref` with 128 random bits, so another app can't guess it. Declining or failing tells the caller nothing else.
- **Replay and chains.** Each transaction carries the account's nonce. LEZ 0.4.1 signs for the zone, and the wallet refuses a request for a zone other than its own.
- **No silent signing.** Basecamp confirms every request, the wallet approves every request, and nothing is remembered. Wallets must not add an auto-approve mode for these intents.

## 7. Open questions and known limits (for the proposal)

1. **Big files: one approval per request (known limit).** A request holds at most 4 calls on today's testnet (time) and 4,000,000 hex characters (payload). For ChunkTech that is 3 pieces of 448 KiB plus the manifest, about 1.3 MiB of stored (compressed) data.
   - ChunkTech uses `lez.transactions.send` for any file that fits in one request.
   - For a bigger file with Names Wallet installed, it uses Names' direct `propose_calls` path as today: one approval in Names for the whole file.
   - With another wallet it sends several requests one after another, each a Basecamp confirm plus a wallet approval. A 100 MiB file is about 230 pieces, so about 77 requests.
   - **Ask to Logos:** scoped grants (guide §7: "this app, this intent, up to this amount, for 24 hours"), so a long job needs one approval.
2. **Hex or base64.** Hex is chosen because every wallet API already takes hex (Names `instruction_hex`, lez_core, Wallez `calldataHex`). Base64 would fit about 6 full pieces per payload instead of 4, but time limits a request first today.
3. **`refs` in v1.** They let a small file (pieces plus a manifest naming their hashes) go in one approval. Without them every file needs two requests. Keeping them makes every wallet implement hash patching, which is simple now that a signed hash is enough.
4. **Pipelining on LEZ 0.4.1.** Whether the sequencer accepts an account's next nonce while the previous transaction is still pending has not been tested. Names waits for each confirmation today.
5. **Wrong network = `failed`.** Proposed because the caller didn't send anything malformed. `bad_request` is the alternative.
6. **LNS names and private recipients in `to`.** Required of every wallet, or optional? Private receive addresses are left out of v1.
7. **A busy wallet** answers `failed`. Queuing instead is allowed; replacing the request on screen is not.

## 8. How the fields map onto today's wallets

| This spec | Names Wallet `propose_calls` (0.23) | Wallez `proposePubTx` mention (0.4.4) |
|---|---|---|
| `calls[i].program_id` | item `program_id` | the transaction's program |
| `{"account": "signer", "authorizes": true}` first, `program` = the call's | implicit first actor (not listed) | `{kind: "public", account_id: <chosen>, program_id: <call program>}` (`authorizes` defaults to true); `payerId` = chosen |
| `{"account": "signer", "program": "1111…1111"}` | `{"account": "signer", "balance": true}` | `{kind: "public", account_id: <chosen>, program_id: <native>}` |
| `{"account": X}` | `"X"` | `{kind: "public_no_sign", account_id: X, program_id: <call program>}` |
| `{"account": X, "program": P}` | `{"account": X, "program": P}` (Names allows only the clock and the token program) | `{kind: "public_no_sign", account_id: X, program_id: P}` |
| `{"seed": S, "seed_program": Q, "program": P}` | `{"account"?, "seed": S}` (Q = the call's program, or a token holding of the call's program) | `{kind: "public_pda", program_id: P, pda_program: Q, seed_hex: S}` |
| `data` (joined) | `instruction_hex` | `calldataHex` |
| `refs` `{offset, from}` | `tx_refs` `{offset, from_item}` | none: the wallet patches before each send |
| `label` / `description` | `label` / `summary` | — / `description` |
| `account` (suggested) | options `prefer` | `payerId` hint |
| `lez.tokens.send` | `propose_transfer(asset, amount, destination)` | — |

Names refuses some shapes the spec allows: a signer that isn't the first actor, and other programs' accounts beyond the clock and the token program. It answers those `bad_request`.

lez_core 0.8.x (Logos LEZ Wallet's core) takes `public` / `public_no_sign` mentions in JSON with no PDA kind, though its FFI has `PublicPda`. Its `authorizes` bug (#94; fixed in c4a403d, not released) means it can't sign program calls yet.

## Appendix A. Wallez (evice-labs): how to provide these intents

For Syafiq. From a read of e_wallet_ui / e_wallet_core 0.4.4 and evice-labs/e-wallet-sdk.

1. Add the `provides` block from §5 to e_wallet_ui's `metadata.json`.
2. In e_wallet_ui's main view, add the `Connections { target: logos; onIntentRequested … }` handler from §5. Keep the request id and the time it arrived with the request, as LEZ Wallet 1.4.1's `receiveDeposit` object does. Unlike that object, never replace a request on screen with a newer one (§2).
3. Check the payload (§2–§4). If the vault is locked, wait for the unlock, and answer `cancelled` if the person closes instead. Answer before 9 minutes in any case.
4. Show **one** approval for the whole request. The existing ApprovalModal shows one transaction; it needs:
   - a batch view: requester, network, count, programs, accounts, fee, and `description` marked as the app's words;
   - the account chooser, pre-selecting `account`/`from`.
5. On approve, for each call in order:
   - build the mentions from §8 (`"signer"` → the chosen account);
   - join `data`;
   - fill `refs` with the earlier calls' signed hashes;
   - sign and submit through the wallet's own path, without the public `submitApprovalDecision` round trip, since the person has already approved.

   Waiting for each confirmation is optional (§3).
6. Answer with `logos.respond(requestId, true, result, "")`, using the result shape from §3. If the person declines, answer `logos.respond(requestId, false, undefined, "cancelled")`.
7. `lez.tokens.send`: map it onto Wallez's own transfer, if it has one. Otherwise provide only `lez.transactions.send`.
