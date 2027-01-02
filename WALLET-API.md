# Names Wallet Provider Interface (v1)

> **Stability rule (v1):** From API v1 onward, only optional fields and new request kinds are
> added. Nothing an app relies on — method names, argument order, request kinds, required fields,
> state names, or reply shapes — changes or is removed. Apps check `capabilities()` at runtime
> instead of requiring a matching Names Wallet build.

Every method on the `names` Basecamp module returns JSON text in one envelope:

```json
{"success": true, "value": <result>, "error": null}
{"success": false, "value": null, "error": "<plain message>"}
{"success": false, "busy": true, "value": null, "error": "The wallet is busy; still working."}
```

- `busy: true` means the call was not taken (nothing changed) and may be retried.
- The calling app is identified solely by Basecamp's module credential (`current_caller()`), never
  by any argument the app passes.
- Every account reference is written `Public/<base58>` or `Private/<base58>`.
- Free text supplied by an app (`reason`, `summary`) is capped at **280 characters**, stripped of
  control/bidi/zero-width characters, and always shown on approval sheets as **the app's own words**.

---

## 1. Capability Discovery & Configuration

### `capabilities() -> String`
Callable by any app without prior access. Returns:

```json
{
  "api": 1,
  "kinds": [
    "connect", "transfer", "call", "calls", "set_text", "private_call", "relayed_call",
    "programs", "secret", "token_source", "inscribe",
    "nft_list", "nft_transfers", "nft_transfer", "membership_proof"
  ],
  "fields": {
    "connect": ["reason", "account_hint"],
    "transfer": ["asset", "amount", "destination", "token_program_prefix"],
    "call": ["program_id", "accounts", "instruction_hex", "summary", "prefer", "reads_clock", "reaches_tokens", "holding_setup"],
    "calls": ["calls", "summary", "prefer", "label", "tx_refs", "then"],
    "set_text": ["name", "key", "value", "summary", "clear_keys", "register_if_free", "term"],
    "private_call": ["account", "programs", "accounts", "message", "openings", "fee_payer", "declared", "reveal_account", "signer", "authorizes", "summary"],
    "relayed_call": ["account", "program", "message", "accounts", "fee", "privacy", "summary", "resign"],
    "programs": ["programs", "reason"],
    "secret": ["account", "scope", "context_hex", "tag", "first", "count"],
    "token_source": ["token_program", "definitions"],
    "inscribe": ["text"],
    "nft_list": ["reason"],
    "nft_transfers": ["reason"],
    "nft_transfer": ["program_id", "from", "destination", "summary"],
    "membership_proof": ["program", "collection", "purpose", "nonce", "ttl"]
  },
  "follow_ups": ["set_text"],
  "intent_status": true,
  "tx_landed": true
}
```
`follow_ups`, `intent_status` and `tx_landed` are Names 0.24.1 (below, 3.3b and 3.10).

### `get_config() -> String`
For non-Names apps, returns the public network configuration (never private wallet settings):
`sequencer`, `names_sequencer`, `registry`, `token_program`, `zone` (`{id, channel, home}`),
`module_version`, `names_network`, `features`, and `wallet_sdk` (`{name: "names-wallet", version, app}`).

---

## 2. Queue Limits & Request Lifecycle

- Pending requests: at most **4 per app**, **32 across all apps**; at most **30 requests per app per hour**.
- Pending requests expire after **10 minutes** (`expires` in epoch ms). Decided requests remain
  readable for **24 hours** from their end (at most **64** kept in all).
- After a restart with a module before 0.26.13, `pending`, `expired`, `rejected` and `cancelled` don't
  prove that nothing was sent: a call cut off while it was sent was offered again. Look on the chain.
- States:
  - `pending`: waiting for the person to approve or reject in Names Wallet.
  - `approved`: access or declaration granted (`connect`, `programs`, `secret`, `token_source`).
  - `running`: transaction(s) or proving in progress.
  - `sent`: transaction submitted on chain (`tx` is set); Names Wallet polls until `done` or `failed`.
  - `done`: confirmed on chain (or half-signed for `relayed_call`).
  - `failed`: failed with plain `error` (and optional `error_code`). Since module 0.26.13 with
    `outcome` when it matters: `unknown` (it may have gone through: look on the chain, by `tx` when
    there is one, before you offer it again) or `not_sent` (it was cut off and surely wasn't sent).
  - `rejected`: declined by the person (or ended when app access was revoked).
  - `expired`: unanswered past `expires`.
  - `cancelled`: withdrawn by the app via `cancel_request`.

### Common Status & Control Calls

| Method | Signature | Returns |
|---|---|---|
| `request_status` | `(request_id: String)` | `{request, kind, state, created, expires, decided, account, tx, error, error_code?, outcome?, ...kind-specific fields}` (only the app that created the request may read it) |
| `cancel_request` | `(request_id: String)` | Updated status view; withdraws a `pending` request |
| `granted_accounts` | `()` | `{connected: bool, accounts: [{account, account_kind}]}` |
| `account_balances` | `()` | `[{account, account_kind, balance, updating, error}]` (background-refreshed) |
| `drop_access` | `()` | `{revoked: bool}`; gives up this app's granted accounts |

---

## 3. Request Kinds

### 3.1 `connect` — Account Access
- `request_access(reason: String)`
- `request_access_with(reason: String, options_json: String)`
  - `options_json`: `{}` or `{"account_hint": "Public/<id>" | "Private/<id>"}` (pre-ticks that account on the approval sheet when held by the wallet; the person still chooses; unknown keys or malformed hints are refused).
  - If the app already holds access, returns `{request: null, state: "approved", accounts}` immediately.
  - Status fields: `accounts` (`["Public/...", ...]`, once `approved`).

### 3.2 `transfer` — Native LEZ or Token Transfer
- `propose_transfer(asset: String, amount: String, destination: String)`
  - Requires prior `connect` access for tokens; checked immediately.
  - `asset`: `""`, `"LEZ"`, `"native"`, the native token ID, a token definition's base58 account ID, or `"<token_program>/<definition>"` (`token_program_prefix`, to select among the network's current or legacy token programs).
  - `amount`: positive decimal integer string (base units).
  - `destination`: LNS name (home zone only), `Public/<id>`, initial key (66 hex), or pay address (`lezpay:`).
  - Sheet shows amount, destination, token name & definition ID, and Program Registry label (or profile label for the network's own token program).
  - Status fields: `asset`, `asset_kind` (`"native"` | `"token"`), `token_name`, `amount`, `destination`, `zone`, `zone_channel`, `account`, `tx` (the last hash the payment's job submitted, from 0.24).

### 3.3 `call` — Single Public Program Call
- `propose_call(program_id: String, accounts_json: String, instruction_hex: String, summary: String)`
- `propose_call_with(program_id: String, accounts_json: String, instruction_hex: String, summary: String, options_json: String)`
  - Requires prior `connect` access.
  - `program_id`: base58 program ID (`Public/` prefix optional). Native token is refused. The network's canonical token program may be root **only** for `InitializeHolding { definition }` (tag `0x01` + 32-byte definition, `accounts_json: ["<definition>"]`), marked `token_setup` on the sheet. Legacy token programs are never allowed as root.
  - `instruction_hex`: non-empty hex bytes, at most **2,048 bytes**.
  - `accounts_json`: JSON array of up to **16** actors beyond the signer's own actor (the signer's own actor of `program_id` is always first):
    - `"<base58>"` — `program_id`'s data on that public account.
    - `{"account"?: "<base58>", "seed"?: "<64 hex>", "balance"?: bool}` — PDA / data / LEZ balance actor (`"account": "signer", "balance": true` lets the program touch the signer's LEZ balance).
    - `{"account": "4BdcjoXkq786TMWcBGGHqcxeLYMZmn17rL4eM9ZyRWNT", "program": "7timEoFDdtDAjQdKWNB5GFAHBAtZy6j1hfu6UKvjoki2"}` — read-only network clock (`reads_clock`).
    - `{"account": "signer" | "<base58>", "program": "<token_program>", "seed"?: "<64 hex>"}` — account under the network's canonical (or legacy) token program (`reaches_tokens`; at most one token program per call).
    - Optional `"prefer": "Public/<id>"` on a `"signer"` entry hints which public account to pre-tick on the sheet.
  - `options_json` (in `propose_call_with`): `{}` or `{"prefer": "Public/<id>"}`. Must match any `"prefer"` in `accounts_json`.
  - Names Wallet validates all accounts, looks up the Program Registry label (or profile label), runs a local token trial (`token_trial`) when token accounts are reached to show exact asset movements before approval, and marks `summary` as the app's own words.
  - Status fields: `program`, `zone`, `zone_channel`, `account`, `tx`.

### 3.3b `calls` — Ordered Batch of Public Program Calls (One Approval)
- `propose_calls(calls_json: String, summary: String, options_json: String)`
  - Requires prior `connect` access.
  - `calls_json`: JSON array of **1..=2,000** call objects (empty or > 2,000 refused; total decoded instruction bytes capped at **140 MiB**; single-item instruction capped at **512 KiB** to match LEZ's per-block storage-gas target while bounding memory, disk, and runtime). Each item accepts:
    - `program_id`: base58 program ID (validated identically to `call`).
    - `accounts` (optional, default `[]`): same actor array rules as `call` (max 16 actors, clock/token rules, `prefer` hint).
    - `instruction_hex`: non-empty hex bytes (up to 512 KiB).
    - `label` (optional, max 80 chars): short human-readable label for progress reporting.
    - `tx_refs` (optional): `[{"offset": <byte offset>, "from_item": <index < current_index>}]`. Before sending this item, Names writes the confirmed 32-byte transaction hash of earlier item `from_item` at `offset..offset+32`. Non-overlapping, bounds-checked, and refused on any item that reaches token accounts, signer LEZ balance, or `token_setup`.
  - `options_json`: `{}` or `{"prefer": "Public/<id>", "then": {...}}`. `prefer` must agree with any item-level `prefer` hint.
  - `then` (Names 0.24.1, `follow_ups` in `capabilities`): the one LNS change the batch leads to,
    `{"kind": "set_text", "action": "register_and_set" | "set_text", "name", "key"}`, no value. The
    sheet shows it ("Then, with the same approval"). Approving the batch also approves it: the same
    app's `propose_set_text` of that name and key (any value) within 30 minutes of the approval runs
    at once, with no access of its own and no second sheet, once. `register_and_set` also allows
    registering the name if it is free; `set_text` only changes a registered one. Anything else in
    `then` refuses the request. ChunkTech declares its LNS name this way (Jef, 2026-12-15: "then it
    did a second sig for the NAMES thats stupid").
  - One approval sheet displays: transaction count, distinct programs and Program Registry labels, total estimated fees (`fee_about`, `fee_at_most`, `fee_note`), every touched account across the batch, token trial runs for any token-reaching item, and `summary` marked as the app's own words.
  - After approval, Names sends items strictly in order, persists per-item progress atomically so a restart resumes automatically from the first unfinished item, yields the signing account's turn between items (`names-turns/<account>.lock`) so the person's own Send can run (`paused: true`, `"Paused for your Send"`), and **stops at the first failure** with a plain message (remaining items marked `skipped`).
  - Status fields: `count`, `completed`, `current`, `paused`, `progress`, `fee_about`, `fee_at_most`, `fee_note`, `fee_spent`, `items` (`[{index, label?, state, tx?, error?}]`), `programs`, `started`, `finished`, `zone`, `zone_channel`, `account`, `tx` (last confirmed tx hash).

### 3.3c `set_text` — LNS Text Record Update
- `propose_set_text(name: String, key: String, value: String, summary: String, options_json: String)`
  - Generic request to set or clear a text record on an LNS name. The person approves in Names Wallet, and that one approval is enough (Names 0.26.2, `set_text_without_access` in `capabilities`; from 0.23.6 to 0.26.1 it needed `connect` access first). It gives the app no access. `register_if_free` still needs prior `connect` access. The answer to an app without access is made from its own words alone: it never says whether this person has a wallet, holds the name, or can make the change; problems show on the approval sheet. The follow-up a `calls` request declared and the person approved (`then`, 3.3b, 0.24.1) needs no sheet of its own; it starts at once and its answer has `follow_up: true`.
  - `name`: LNS name (`.lez` optional), or empty for the person's main name (0.26.2, `set_text_main_name` in `capabilities`; no `clear_keys` or `register_if_free` with it). The sheet shows which name it is; `name` and `display` in the status stay empty until the request is approved.
  - `key`: 1..=64 printable ASCII characters without spaces or `=`.
  - `value`: up to 512 bytes, no control characters (empty string clears `key`).
  - `options_json`: `{}` or `{"clear_keys": [<= 4 keys], "register_if_free": bool, "term": "30d"|"1y"|"5y"|"permanent"}`.
    - When `name` is registered, the request is queued whoever holds it, so an app can't learn whether this wallet holds a name. The approval sheet names the wallet account that holds it (public or private; a private holder signs and pays a private transaction, fee about 5,400,000) or says why it can't be changed (held by someone else, or in its grace period: no account to choose). Approval checks the holder again, then sets `key` (and clears any present `clear_keys`) in one transaction.
    - When `name` is free and `register_if_free: true`, shows one approval sheet with the registration price and runs commit → reveal → register → set-text (paid by the main public account).
    - When free without `register_if_free`, refuses immediately (an app without access: the sheet says so instead).
  - `account` in the status is empty until the request is approved.
  - Status fields: `name`, `display`, `key`, `value`, `clear_keys`, `action` (`"set_text"` | `"register_and_set"`), `term`, `registry_price`, `registry_mode`, `fee_estimate`, `fee_note`, `step`, `steps_total`, `phase`, `started`, `finished`, `progress`, `zone`, `zone_channel`, `account`.

### 3.4 `private_call` — Privacy-Preserving Call
- `propose_private_call(account: String, call_json: String, summary: String)`
  - Requires prior `connect` access to `account` (`Private/<id>`).
  - `call_json`: `{programs (1..=4), accounts (0..=16), message (hex, <= 16 KiB), openings (0..=4), fee_payer, declared ({debits, credits, signer_debits, max_fee}), reveal_account?, signer?, authorizes?}`.
  - Simulated locally against chain state before approval (`check`: `running` | `needs_prover` | `downloading_prover` | `ready` | `refused` | `failed`); for a public-signer call, `quote` exposes fee figures and refusal code once `ready`.
  - Status fields: `programs`, `check`, `phase`, `message_len`, `signer?`, `quote?`, `zone`, `zone_channel`, `account`, `tx`.

### 3.5 `programs` & `relayed_call` — Third-Party Fee-Payer Calls
- `declare_programs(programs_json: String, reason: String)`
  - Declares 1..=8 base58 program IDs this app will submit relayed calls to.
  - Status fields: `programs`.
- `propose_relayed_call(account: String, call_json: String, summary: String)`
  - `account`: granted `Public/<id>` (never-used allowed).
  - `call_json`: `{program, message (hex, <= 16 KiB), accounts (0..=16), fee: {payer, gas_limit, tip, max_fee}, privacy: "public_call" | "bridge_public_claim" | "bridge_public_burn"}`.
  - Status fields: `program`, `check`, `message_len`, `transaction` (hex borsh half-signed tx), `hash`, `resigns`, `payer`, `network`.
- `resign_relayed_call(request_id: String)`
  - Re-signs an approved relayed call without re-prompting when only the fee payer's nonce moved (at most 3 times within 10 minutes).

### 3.6 `secret` — Deterministic App-Scoped Secrets
- `app_secret(account: String, scope: String, context_hex: String, tag: String, first: i64, count: i64)`
  - `scope`: 1..=64 printable ASCII; `context_hex`: <= 256 bytes; `tag`: 1..=32 printable ASCII; `count`: 1..=64; rate-limited to 120 calls/hour.
  - First call for `(app, account, scope)` creates a `secret` request (`{granted: false, request}`); once approved returns `{granted: true, account, scope, tag, first, values: [hex]}`.
  - Status fields: `scope`.

### 3.7 `token_source` — Registering Token Definitions for Display
- `propose_token_source(token_program: String, definitions_json: String)`
  - `definitions_json`: array of 1..=16 `{definition, name, symbol, decimals, origin}`.
  - Status fields: `token_program`.
- `token_sources() -> String`
  - Lists accepted token sources: `[{token_program, definitions, app, since}]`.

### 3.8 `inscribe` — Logos Blockchain Inscription (LP-0022)
- `propose_inscription(text: String)`
  - `text`: 1..=1,024 UTF-8 bytes. No prior LEZ account access required; the person picks a node chain account on approval.
  - Status fields: `chain` (`"logos"`), `says`, `submission`, `text`, `fee`, `channel`, `msg_id`, `account`, `tx`.

### 3.9 NFT & Membership Proof Kinds (`provider_nft.rs`, `provider_proof.rs`)
- `request_nft_access(reason: String)` (`nft_list`)
- `request_nft_transfers(reason: String)` (`nft_transfers`)
- `granted_nfts()`, `nft_membership(program_id, definition)`, `drop_nft_access()`
- `propose_nft_transfer(program_id, from, destination, summary)` (`nft_transfer`)
- `nft_request_status(request_id)`, `cancel_nft_request(request_id)`
- `request_membership_proof(request_json)` (`membership_proof`: `{program, collection, purpose, nonce, ttl?}`)
- `membership_proof_status(request_id)`, `cancel_membership_proof(request_id)`

### 3.10 Basecamp intents (0.24): `lez.transactions.send`, `lez.tokens.send`
Any Basecamp app can ask for a LEZ send without knowing which wallet is installed: it declares
`"uses": [{"intent": "lez.transactions.send"}]` (or `lez.tokens.send`) and calls
`logos.request(intent, params, cb)`. Names Wallet provides both (names_ui metadata `provides`).
The payloads, answers and limits are in `LEZ-INTENT-SPEC` v1; in short:
- `lez.transactions.send` `{version: 1, network: {zone_id}, ref, description, calls: [{program_id, accounts, data: [hex…], label?, refs?}], account?}`
  becomes one `calls` request (3.3b); the answer is `{version, account, complete, calls: [{index, status, tx?, reason?}]}`.
- `lez.tokens.send` `{version: 1, network: {zone_id}, ref, token: "lez" | definition, amount, to, memo?, from?, token_program?}`
  becomes one `transfer` request (3.2); the answer is `{version, from, to, to_name?, token, amount, complete, txs: [{kind, status, tx}]}`.
- A `to` that is an LNS name is resolved first (`recipient`) and the payment filed to its public
  account; the sheet shows both. Not registered, or private payments only: `failed`.
- No `connect` first: the app sees no account until the person approves, and the sheet says the
  app asked through Basecamp. A `memo` is shown as the app's words and is not sent on chain.
- names_ui checks the payload (`basecamp/qml/intent.mjs`, tests in `basecamp/intent.test.mjs`) and
  files it with the names_ui-only `intent_calls` / `intent_transfer`, which check the network
  (`getZoneId` of the wallet's sequencer) and that the app hasn't used the `ref` for a request still
  standing; `intent_find(requester, ref)` returns that request so a repeat is answered from it.
- One intent at a time (another is answered `failed`); answered by 9 minutes; a batch starts no call
  after 6 minutes (`stop_at`, `provider_batch::TIME_STOP`); a problem is shown first and the app is
  answered when the person closes it.
- `lez.transactions.send` may carry `then` (3.3b); names_ui checks it (`Intent.checkThen`) and
  passes it in the options.
- Names 0.24.1: each call of a batch is waited for up to 4 minutes (was 10 s) before it ends as "sent
  but not confirmed", so a slow testnet ends fewer intents as incomplete. `intent_status(ref)` gives
  the asking app its intent's request as it stands (`state`: `pending` until approved, then
  `running`/`done`/`failed`, with `items` and `then_request`), so it can say "approved, sending" and
  wait instead of asking again. `tx_landed(hash)` says whether a hash landed (`applied`, `reverted`,
  `pending`, or `checking` while the first read runs in the background); any app, no access.

---

## 4. Token Set-Up (Names App Internal)

For the Names app (`names_ui`) itself, setting up a public account to hold a canonical token or
funding a new account for it reuses `call` (`InitializeHolding`, `own: "token_setup"`) and
`transfer` (`own: "token_fund"`) with one pinned `account` through `token_info`, `token_slots`,
`add_token`, `token_new_account`, `tokens_added`, and `forget_token`. Third-party apps needing a
holding set-up use `propose_call` with the canonical token program as root and `InitializeHolding`.
