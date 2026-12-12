# Logos Names: specification

Version 2, draft. This document is the contract between the name registry and
everything that uses it: wallets, apps, gateways and agents. A client that
follows it resolves the same names to the same answers as every other client,
without depending on this repository's code.

Version 2 replaces version 1 entirely. Version 1 kept names and a list of them
on the chain in the clear; version 2 keeps neither.

## 1. What is private and what is not

The registry is built so that knowing a name is the only way to find it.

- **The chain never sees a name.** Every instruction, account address and
  event uses a 32-byte identifier derived from the name (section 3).
- **What a name resolves to is sealed**: encrypted under a key that is also
  derived from the name (section 5). The registry program stores the bytes and
  cannot read them.
- **There is no list of names** and nothing links one record to another, except
  for two explicit opt-in/site-level public directories introduced in v8:
  - **Marketplace directory (`MarketBucket`):** populated only when a seller
    explicitly passes `display_name: Some(name)` on `List` (omitting it creates
    an unlisted OTC sale).
  - **Sites directory (`SiteBucket`):** populated by default when a top-level
    name publishes a website, with an explicit owner opt-out (`discover=off`).
    Names without a website and names published with `discover=off` never enter
    `SiteBucket`. Even when listed, a private holder's `AccountId` remains hidden
    behind its unlinkable `OwnerTag`.

What this does not hide:

- **Anyone who knows or guesses a name can resolve it.** That is what makes a
  name usable. The derivation is slow and memory-hard on purpose (Argon2id,
  64 MiB, about 70 to 140 ms per name on a current laptop). But its salt is the
  same for every name and every registry, and for testnet and mainnet alike so
  that a name carries over between networks, so that cost is paid once per
  candidate name, not per registry: a dictionary of likely names is computed
  once and then checks every registry, now and later, for free. The memory
  requirement is what limits a GPU: one RTX 4090 does roughly 1,700 derivations
  a second at these parameters (an estimate from hashcat's Argon2 mode),
  against roughly 90,000 a second for the PBKDF2 version 2 used, so a
  dictionary costs about 50 times more to run. Five million common names still
  take under an hour on one GPU. Treat any name someone might guess as public.
- **Who holds a name is not stored.** A record keeps an owner tag,
  `SHA-256("logos-names/v5/owner" ‖ id ‖ account)`, in place of its holder: it
  names no account, and one account's tags for two names are unrelated. No
  instruction's effects or events carry an account either. A holder acting
  from a **LEZ private account** sends privacy-preserving transactions: the
  registry runs inside a proof made on the holder's machine, and the chain sees
  only the change to the record, never the account (section 8).
- **A name that points at a public account** shows that account, and so its
  balance and history, to anyone who resolves it. A name that points only at
  private receiving keys shows keys that reveal nothing about funds.
- **When a name expires and what was paid for it** are public: the record
  holds its expiry in the clear, and the fee arrives in the treasury. Neither
  says which name, and from a private holder the fee does not say who paid.
- **A public holder can be found, at any time.** A holder acting from a public
  account signs each change, so the chain shows that account touching some
  record. Worse, the owner tag is a plain hash: anyone who knows a name can
  test every public account that ever appeared on chain against its record
  and find the holder, long after the fact, without having watched anything.
  Only a private-account holder is hidden. Whoever serves the RPC, holding a
  dictionary of name identifiers, can also tell which names a client looks up.
- **The connection.** Whoever serves the sequencer's RPC sees which record
  addresses a client reads and from where, though not the names.
- **Clients never tie a name to an account.** A conforming client sets only
  `npk` and `vpk` in a profile, never `account`; pays a name only through its
  receiving keys; never displays an address or the keys behind a name; and
  writes no reverse record (section 6). Those fields remain in the format for
  compatibility only.

## 2. Names

- A **label** (a top-level name, or either side of a subname) is 1 to 32 bytes of
  `a-z`, `0-9` and `-`, does not start or end with `-`, and **does not contain
  `--`** (two consecutive hyphens are refused anywhere in a new label so the
  HTTPS gateway's `label--parent` encoding is unambiguous).
- **Subnames (v7).** One level only: `label.parent`, where `label` and `parent`
  are each a valid label and the total length of `label.parent` is at most **62
  bytes** (so the gateway's single-label form `label--parent` is at most 63
  bytes, the RFC 1035 DNS label limit). Multi-level subnames such as
  `a.b.alice` are invalid.
- **A name is written bare: `jef` or `blog.alice`.** No suffix and no `@`, in
  apps, wallets, chat and posts alike, the way a handle is written. LNS (the
  Logos Name Service) is the service, not part of the name.
- **Name or address.** Wherever a field takes either (a wallet's "send to"), a
  client first tries the input as a LEZ account ID (base58, 32 bytes) and
  otherwise treats it as a name. A name that also decodes as an account ID is
  refused, so `jef` or `sammy123` can never be an address and the two never clash.
- **Links:** `lns:jef` or `lns://blog.alice` names a name unambiguously where it
  leaves Logos (a URI, a QR code).
- **Normalisation.** Before using input as a name, a client trims surrounding
  whitespace, lowers ASCII case, removes one leading `lns://` or `lns:`, then
  one leading `@`, then one trailing `.lez` (the old suffix, still accepted when
  typed or pasted). It then rejects the result unless it is a valid top-level
  name or one-level subname and not an account ID. `Jef`, `@jef`, `lns:jef`,
  `lns://jef` and `Jef.LEZ` all become `jef`; `lns://Blog.Alice` becomes
  `blog.alice`; `a--b` and `a.b.alice` are rejected. (Note: because trailing
  `.lez` is stripped for legacy input, the locked three-character name `lez`
  MUST NOT issue subnames while `.lez` stripping remains active.)

Because the chain cannot check a name it never sees, these rules are enforced
by clients. Two clients that normalise differently would disagree about which
record a name means, so a client MUST apply them exactly.

## 3. From a name to its identifier and key

```
master = Argon2id(password = name, salt = "logos-names/v5",
                  version = 0x13, memory = 65536 KiB, passes = 3,
                  lanes = 1, length = 32 bytes)
id     = SHA-256("logos-names/v5/id"  ‖ master)
key    = SHA-256("logos-names/v5/key" ‖ master)
```

`name` is the normalised name, as UTF-8 bytes (names are ASCII), whether a
top-level name (`alice`) or a subname (`blog.alice`). Argon2id is the variant of
RFC 9106; no secret and no associated data are used. `id` is public: it is what
the chain knows the name by. `key` is never sent anywhere: it opens and seals
what the name resolves to. Neither can be turned back into the name except by
guessing.

- **Top-level slot identifier (v7).** Every top-level name has a length-based
  pricing tier `price_tier`: `0` for 1–5 characters (1–4 stay locked via
  `SHORTLIST_ROOT`; 5 is the shortest public tier), `1` for 6–7 characters, and
  `2` for 8–32 characters. Its on-chain slot identifier is:

  ```
  slot_id = SHA-256("logos-names/v7/tier/" ‖ price_tier (1 byte) ‖ id (32 bytes))
  ```

  `Register` and `Claim` take the base `id` (for `SHORTLIST_ROOT` and legacy
  snapshot verification) plus `price_tier`, and derive `slot_id` on chain.
  Every other top-level instruction (`Renew`, `SetRecord`, `SetPage`,
  `Transfer`, `Release`) and the record/page/deposit PDAs use `slot_id`. Because
  the program computes `slot_id` from the same `price_tier` it charges for, a
  cheaper tier can never occupy or spoof a shorter name's record slot — without
  revealing the name on chain and without enumerating 5–7 character names into
  the shortlist.

- **Subname identifiers and privacy (v7).** A subname `blog.alice` passes the
  full normalised string `"blog.alice"` into the exact same Argon2id scheme to
  produce `sub_id` and `sub_key`. Passing `"label.parent"` directly into
  Argon2id means:
  - subname identifiers are disjoint from top-level identifiers (dots never
    appear in top-level names);
  - knowing `alice` (and `alice`'s `master` / `id` / `key`) does **not** make
    enumerating `alice`'s subnames cheap: every candidate label costs a full
    64 MiB Argon2id derivation (~70–140 ms on an Apple M4, ~1,700/s on an RTX
    4090), and a dictionary built for top-level names or for another parent
    cannot be reused for `alice`;
  - resolving `blog.alice` needs both `parent_slot_id` (from `alice`) and
    `(sub_id, sub_key)` (from `blog.alice`): two Argon2id derivations (~140–280 ms
    native, ~1 s pure JS, 64 MiB peak RAM sequentially), or one when the parent
    is already cached.

The salt is one fixed string, shared by every registry and every network. That
is deliberate: a name keeps the same identifier and key on testnet and on
mainnet, so a name moves between them without being derived again. The price is
the one section 1 states: a dictionary computed for one registry serves all.

The derivation needs 64 MiB of memory and takes about 70 to 140 ms on an Apple
M4 in native code (about 0.5 s in pure JavaScript). Memory is what makes it
costly on a GPU: a dictionary run is about 50 times dearer than with the
100,000-round PBKDF2 of version 2. A client SHOULD derive once per name and
keep the result. A server that derives for each request pays this cost for
every request, including requests for names that do not exist, so a gateway
SHOULD NOT derive on behalf of anonymous callers.

## 4. Where a name lives

A registry is one LEZ program, identified by its account ID (the `program`
below). All of a registry's data is in **that program's actor state** on the
accounts below, and one settings account. On LEZ 0.4 an account holds one
state per program, and the pair of account and program is an *actor*.

| Data | Account ID |
|---|---|
| Top-level name record | `PDA(program, SHA-256("logos-names/v5/name/" ‖ slot_id))` |
| Top-level page | `PDA(program, SHA-256("logos-names/v5/page/" ‖ slot_id))` |
| Subname record (v7) | `PDA(program, SHA-256("logos-names/v7/subname/" ‖ parent_slot_id ‖ sub_id))` |
| Subname page (v7) | `PDA(program, SHA-256("logos-names/v7/subpage/" ‖ parent_slot_id ‖ sub_id))` |
| Reverse record | the account itself |
| Settings | `PDA(program, SHA-256("logos-names/v5/config"))` |
| Commitment | `PDA(program, SHA-256("logos-names/v5/commit/" ‖ c))`, section 8 |
| Deposit (the native balance is the data) | `PDA(program, SHA-256("logos-names/v5/deposit/" ‖ slot_id))`, section 8.2 |
| Market directory bucket (`0..16`, v8) | `PDA(program, SHA-256("logos-names/v8/market/" ‖ bucket))`, `bucket = slot_id[0] & 0x0f` |
| Site directory header (v8) | `PDA(program, SHA-256("logos-names/v8/sites-meta"))` |
| Site directory bucket (`0..16`, `page: u16 LE`, v8) | `PDA(program, SHA-256("logos-names/v8/sites/" ‖ bucket ‖ page_le))` |
| Tied name NFT record (in `settings.nft_program`, v8) | `PDA(nft_program, SHA-256("lez-nft/v3/token/" ‖ token_id))`, `token_id = SHA-256("logos-names/v8/nft-token/" ‖ slot_id ‖ mint_generation)` |

Keying a subname's record and page PDAs by both `parent_slot_id` and `sub_id`
isolates every parent's subname namespace on chain: holding `alice` can never
create, occupy, or overwrite a subname under `bob`, even though the chain never
sees the name strings.

`PDA(program, seed)` is LEZ's public program-derived address:

```
SHA-256( pad32("/LEE/v0.2/AccountId/PDA/") ‖ program (32 bytes) ‖ seed (32 bytes) )
```

where `pad32` right-pads the ASCII string with zero bytes to 32 bytes.

An actor state that is absent or empty means "not set": the name is unregistered,
has no page, or the account has no reverse record.

`SHA-256(...)` in the table is the PDA's *seed*. A transaction lists seeds as
evidence for accounts that may not exist yet (section 8.3).

A reader gets one actor's state with the sequencer's `getAccountView`:

```json
{"jsonrpc":"2.0","id":1,"method":"getAccountView",
 "params":[{"account_id":"<base58>","program_account_id":"<base58>"}]}
```

The result is `null` for an account that isn't on the chain. Otherwise it is
`{ "nonce": n, "data": { "actor_states": { "<program>": [bytes] } } }`, with only
that program's state, an empty list when it has none. A LEZ 0.3 sequencer answers the
same call with `shards` in place of `actor_states`.

## 5. Data layouts

All data is [borsh](https://borsh.io)-encoded. `String` is a `u32` length and
UTF-8 bytes; `Vec<u8>` is a `u32` length and bytes; `Option<T>` is one tag byte
(`0` none, `1` some) then `T`; fixed arrays `[T; N]` are `N` consecutive items
with no length prefix; integers are little-endian; `AccountId` is 32 raw bytes.

On the chain (version 8):

```rust
struct SubnameSale   { price: u128, payout: AccountId }
struct Listing       { price: u128, pay_to: AccountId, expires_at: Option<u64>,
                       nonce: u64, in_market: bool }
struct NameRecord    { version: u8, owner: [u8; 32], expires: u64, sealed: Vec<u8>, claimed: bool,
                       price_tier: u8, generation: [u8; 32], subname_sale: Option<SubnameSale>,
                       nft_token_id: [u8; 32], nft_shielded: bool, listing: Option<Listing>,
                       listing_nonce: u64, site_listed: Option<u16> }
enum   SubnameKind   { Permanent, Revocable { parent_generation: [u8; 32] } }
struct SubnameRecord { version: u8, owner: [u8; 32], kind: SubnameKind, sealed: Vec<u8> }
struct Commitment    { version: u8, made: u64, public: bool }
struct Page          { version: u8, sealed: Vec<u8> }
struct PrimaryName   { version: u8, name: String }
struct Settings      { version: u8, admin: AccountId, treasury: AccountId,
                       prices: [[u128; 4]; 3], mode: u8, deposits: [u128; 2],
                       claims_root: [u8; 32], claims_until: u64, claims_program: AccountId,
                       premium_start: u128, nft_program: AccountId }
                     // mode: 0 = fee (LEZ), 1 = deposit, 2 = token pay (section 8.11)
struct NamesPay      { version: u8, enabled: bool, route: TokenRoute,
                       prices: [[u128; 4]; 3], premium_start: u128 }   // section 8.11
struct MarketEntry   { id: [u8; 32], price: u128, pay_to: AccountId, expires_at: Option<u64>,
                       name_expires: u64, price_tier: u8, nonce: u64, nft_token_id: [u8; 32],
                       display_name: Option<String> }
struct MarketBucket  { version: u8, entries: Vec<MarketEntry> } // <= 64 entries
struct SiteEntry     { id: [u8; 32], name: String, title: String, updated_at: u64, name_expires: u64 }
struct SiteBucket    { version: u8, entries: Vec<SiteEntry> }   // <= 32 entries
struct SiteDirHeader { version: u8, active_page: [u16; 16], total_listed: u32 }
enum   SiteDirOp     { Keep, Upsert { name: String, title: String, page: u16, now: u64 }, Remove }
```

- `NameRecord.sealed` and `SubnameRecord.sealed` are at most 12,288 bytes;
  `Page.sealed` is at most 81,920 bytes.
- `NameRecord.owner` is `owner_tag(slot_id, holder)`. `SubnameRecord.owner` is
  `owner_tag(sub_id, holder)`.
- `NameRecord.generation` is a 32-byte token unique to that hold:
  - `Register`: `SHA-256("logos-names/v7/gen/register" ‖ slot_id ‖ owner ‖ now_le ‖ secret)`
  - `Claim`: `SHA-256("logos-names/v7/gen/claim" ‖ slot_id ‖ owner ‖ now_le)`
  - `Transfer`: `SHA-256("logos-names/v7/gen/transfer" ‖ prev_generation ‖ new_owner)`
  Revocable subnames store the parent's `generation` at creation time so they
  automatically detach when the parent is transferred, released, or re-registered
  (section 8.6).
- `NameRecord.claimed` marks a name carried over from an earlier chain (section
  8.4), and stays true through a transfer.
- `expires` is a time in milliseconds since the Unix epoch, as LEZ block
  timestamps are; `u64::MAX` means permanent (never expires).
- `Settings.prices` is a 3 × 4 row-major table `[price_tier][term]` in the
  native token's base units (12 consecutive `u128` values, 192 bytes):

| Length tier (`price_tier`) | Names | 30 days (`0`) | 1 year (`1`) | 5 years (`2`) | Permanent (`3`) |
|---|---|---:|---:|---:|---:|
| `0` (`PRICE_TIER_5`) | 5 chars (and admin-placed 1–4) | 2,000,000 | 20,000,000 | 80,000,000 | 400,000,000 |
| `1` (`PRICE_TIER_6_7`) | 6–7 chars | 500,000 | 5,000,000 | 20,000,000 | 100,000,000 |
| `2` (`PRICE_TIER_8_PLUS`) | 8–32 chars | 100,000 | 1,000,000 | 4,000,000 | 20,000,000 |

The numbers above are the starting placeholders (`DEFAULT_PRICES`); the admin
can change any cell at any time via `Configure` or `SetPrice`, affecting new
purchases and renewals only. Term lengths:

| Term | Index | Length |
|---|---|---|
| 30 days | 0 | 2,592,000,000 ms |
| 1 year | 1 | 31,536,000,000 ms |
| 5 years | 2 | 157,680,000,000 ms |
| Permanent | 3 | `expires = u64::MAX` (never lapses) |

A registry whose settings account is empty charges nothing.

`sealed` is:

```
nonce (12 random bytes) ‖ AES-256-GCM(key, nonce, plaintext, associated data)
```

with the 16-byte tag appended to the ciphertext, as Web Crypto and most
libraries produce it. The associated data is the ASCII string
`logos-names/v5/record` for a record and `logos-names/v5/page` for a page. A
fresh random nonce is used every time something is sealed.

Inside a record's `sealed`, the plaintext is a profile followed by zero bytes
up to the next multiple of 256 bytes, so that its length says little:

```rust
struct Profile {
    name: String,                // the name itself; lets a reader confirm the record
    account: Option<AccountId>,  // public account the name can be paid at
    npk: Option<[u8; 32]>,       // nullifier public key, for private payments
    vpk: Vec<u8>,                // viewing public key: empty, or 1184 bytes
    texts: Vec<TextRecord>,      // at most 16
}
struct TextRecord { key: String, value: String }   // key 1-32 bytes, value at most 512
```

A text key is 1 to 32 bytes of `a-z`, `0-9`, `-`, `_` and `.`. A reader decodes
the profile from the start of the plaintext and ignores the padding.

Inside a page's `sealed`, the plaintext is, with no padding:

```rust
struct PageContent { content_type: String, body: Vec<u8> }   // content type 1-64 bytes
```

An empty `sealed` in a record means the name is registered with nothing set, as
it is just after a transfer. If a non-empty `sealed` does not open with the
name's key, or opens to a profile whose `name` is not the name, a reader treats
the name as registered with nothing set.

The registry holds only what is true now. A released name's record and page are
emptied, and a transferred name keeps nothing its last holder sealed. The chain
itself still holds every past transaction, as any chain does; what those
transactions contain is identifiers and sealed bytes.

## 6. Resolving

**Forward (top-level name to profile).** Normalise the name, derive `id` and
`key`, compute `slot_id = tiered_id(id, price_tier_for_len(name.len()))`, derive
the record account from `slot_id`, read the registry's actor state on it, decode
`NameRecord`, open `sealed`. One derivation and one account read. A client that
uses the name then follows its `forward` entry, if it has one (section 7,
Forwarding).

**Forward (subname `label.parent` to profile, v7).** Normalise the name, split
into `(label, parent)`, derive `parent_slot_id` (from `parent`) and
`(sub_id, sub_key)` (from `label.parent`), read `SubnameRecord` at
`subname_record_address(program, parent_slot_id, sub_id)`:

- If absent or empty, the subname is unregistered.
- If `kind` is `Permanent`: it never expires and is independent of `parent`.
  Open `sealed` with `sub_key` and confirm `profile.name == "label.parent"`.
- If `kind` is `Revocable { parent_generation }`: the client MUST also read
  `parent`'s `NameRecord` at `record_address(program, parent_slot_id)`. Unless
  `parent` exists, `now < parent.expires + grace`, and
  `parent.generation == parent_generation`, the client MUST treat the subname as
  unregistered (ignoring its `sealed` profile and page). Otherwise open `sealed`
  with `sub_key` (and inherit the parent's `expires` / `lapsed` status).

**Expiry.** A top-level name is held for a term and then lapses (unless
permanent or deposit-held, where `expires == u64::MAX`). With `now` the reader's
own clock in milliseconds and a grace period of 30 days (2,592,000,000 ms):

- `now < expires`: the name is active.
- `expires <= now < expires + grace`: the name is in grace. It can still be
  renewed, nobody else can register it, and it still resolves. A client
  SHOULD tell a payer that the name has lapsed.
- `now >= expires + grace`: a reader treats the name as unregistered, whatever
  the record still holds. Anyone may register it, which empties what was there.

**Paying a name.**

- Private: send a shielded transfer to the key pair (`npk`, `vpk`) with a fresh
  random identifier. If `npk` is `None`, the name does not accept private
  payments. A client SHOULD prefer this whenever the name offers it.
- Public: send to `account`. If it is `None`, the name does not accept public
  payments.
- A wallet should show the user what it resolved before sending, as it would
  for a pasted address.

What a private payment hides depends on where it is sent from. The recipient is
always hidden: each payment lands on a fresh private account only the holder can
find. Sent from a public account, the sender and the amount are visible. Sent
from a private account, neither is.

**Reverse (account to name).** Read the registry's actor state on the account and
decode `PrimaryName`. This is only a claim, set by the account itself. A client
MUST then resolve that name forward and accept it only if the record's `owner`
equals the account's owner tag for that name, or the profile's `account` equals
the account. Otherwise the account has no
name.

**There is no listing.** A client that wants to show a person the names they
hold remembers them itself.

## 7. Text entries

Text entries are free-form. These keys have an agreed meaning; others are
application-defined and should be namespaced, for example `myapp.setting`.

| Key | Value |
|---|---|
| `chat` | The holder's Logos Chat address: 64 lowercase hex characters, as returned by `chat_module.get_address()`. In Chat 0.3.0 it changes each time the app starts, so it can be stale. |
| `inbox` | A Logos Delivery content topic, `/{app}/{version}/{name}/{encoding}`. A topic routes only: anyone can read or publish to it. |
| `agent` | A URL or address where the holder's AI agent can be reached. |
| `cid` | A Logos Storage content ID the name pins. |
| `display` | A display name, shown on the name's profile card. |
| `bio` | A short text about the holder, shown on the profile card. |
| `avatar` | A small image as a `data:image/png`, `jpeg`, `gif` or `webp` base64 URL, kept within the record's 12 KiB. A viewer shows only inline images, so showing one fetches nothing. |
| `color` | The card's accent colour, `#rrggbb`. |
| `theme` | The card's theme: `light` (the default), `dark` or `auto` (follows the viewer). |
| `font` | The card's font: `sans` (the default), `serif`, `mono` or `rounded`, from the viewer's own system fonts. |
| `logos.account` | The holder's Logos account: an [AccountLog](https://github.com/logos-co/logos-lips/blob/main/docs/identity/raw/accountlog.md) address, the account's Ed25519 public key as 64 lowercase hex characters. See below. |
| `blockchain` | The holder's Logos Blockchain public key, 64 lowercase hex characters, where `names chain send <amount> <name>` sends. It is followed through a `forward` like any payment. |
| `forward` | Another name this one points to, written bare (`names`). See [Forwarding](#forwarding). |
| `app.<module>` | An app this name publishes: JSON with the package's root hash, as the LEZ Program Registry defines it ([APPS.md](https://github.com/jefdiesel/lez-program-registry/blob/main/docs/APPS.md)). |
| `discover` | Site directory opt-out flag (`discover=off`, trimmed and case-insensitive, mirroring `gateway=off`). Publishing a top-level website lists it in `SiteBucket` by default unless `discover=off` is set (section 8.10). |

### Forwarding

A name can point to another name with the `forward` entry, so a brand name or an
old name leads to the one in use: `nameswallet` forwards to `names`. A client
that **uses** a name follows it: to pay it, message it, show its profile, or check
an app it publishes. With `A` the name asked for:

1. Resolve `A`. If its profile has no `forward`, use `A`.
2. Otherwise the value, normalised, is `B`. If `B` is not a valid name, or is `A`
   itself, ignore the entry and use `A`.
3. Resolve `B`. If it is not registered, refuse: `A` points to a name that isn't
   registered. Otherwise use `B`'s profile, and `B`'s `forward` is **not**
   followed: one hop only, so there are no chains and no loops.

A client MUST show that it followed a forward (`nameswallet → names`) wherever it
shows what it resolved, before a payment above all, as it would show an address.
Changing a name (its profile, page, holder, release) never follows a forward: it
changes `A`. Only `A`'s holder can set or remove its `forward`, so a forward says
as much as a payment address in the same profile: whoever holds `A` vouches for
`B`.

### Linking a name to a Logos account

A Logos account (AccountLog LIP) is an Ed25519 key pair whose public key is its
address; it publishes a signed, append-only log of the keys and records it
endorses. The AccountLog leaves out how a consumer comes to hold an address and
whose it is. An LNS name fills that in, with a link each way:

- **Name to account:** the name's `logos.account` entry holds the address.
- **Account to name:** the account's log has a live `Add(Text)` entry under the
  context `lns.name` whose value is the name in its long form, such as
  `jef.lez` (this stored form keeps the old suffix; a client also accepts a bare
  `jef`). Its bytes are `01 <len u16 LE> 08 "lns.name" 02 <name>`.

A client treats a name as belonging to an account only when both hold: it
verifies the log under the address from `logos.account` (strictly, as the
AccountLog LIP requires), derives the live set, and finds the name in it. One
side alone proves nothing: anyone can write any address into a name they hold,
and any account can endorse any name. How the log is fetched (a DHT, Logos
Storage, a file) is out of scope, as it is in the AccountLog LIP.

Linking is public: anyone who resolves the name sees the address, and so the
account's log, which is public and permanent by design.

## 8. Changing a name

What a transaction sends the registry is a borsh `Message`, and a client only ever
sends its first variant:

```rust
enum Message {
    Instruction(Instruction),                                // 0
    Effect(Effect),                                          // 1
    RequireHolder { tag: [u8; 32] },                         // 2
    NftTransferHook {                                        // 3 (v8: from settings.nft_program's token PDA only)
        id: [u8; 32],
        token_id: [u8; 32],
        expected_old_owner: [u8; 32],
        new_owner: [u8; 32],
        now: u64,
    },
}
```

So the bytes of a transaction's message are the tag `00`, then the `Instruction`.
`Effect` is how the registry talks to itself, and it refuses one from anyone else.
`NftTransferHook` is accepted only on `record_address(program, &id)` from `(nft_token_address(settings.nft_program, token_id), settings.nft_program)`.

`Instruction` is a borsh enum, in this order (the variant index is its first byte).
`id` is 32 raw bytes.

| # | Instruction | Fields | Actors to declare, beyond the signer's (section 8.3) |
|---|---|---|---|
| 0 | `Register` | `id` (base id), `sealed: Vec<u8>, term: u8, fee: u128, treasury: Option<AccountId>, now: u64, secret: [u8; 32], deposit: bool, length: LengthProof, price_tier: u8` | record (`slot_id`), page (`slot_id`), settings, commitment (`slot_id`), `(new_token_pda, nft_program)`, plus `(old_token_pda, nft_program)` / market bucket / site bucket + header if overwriting a lapsed name, plus balances if `fee > 0` |
| 1 | `Renew` | `id` (`slot_id`), `term: u8, fee: u128, treasury: Option<AccountId>, now: u64` | record, settings, `(token_pda, nft_program)`, plus market bucket if listed in market, site bucket if `site_listed`, plus balances if `fee > 0` |
| 2 | `SetRecord` | `id` (`slot_id`), `sealed: Vec<u8>, site_dir: SiteDirOp` | record, plus site bucket + site dir header when `site_dir` is `Upsert` or `Remove` (on a listed name) |
| 3 | `SetPage` | `id` (`slot_id`), `sealed: Vec<u8>, site_dir: SiteDirOp` | record, page, plus site bucket + site dir header when `site_dir` is `Upsert` or `Remove` |
| 4 | `Transfer` | `id` (`slot_id`), `new_owner: [u8; 32]`, `now: u64` | record, page, settings, `(token_pda, nft_program)`, plus market bucket if `in_market`, site bucket + header if `site_listed` |
| 5 | `Release` | `id` (`slot_id`), `refund: u128` | record, page, settings, `(token_pda, nft_program)`, plus market bucket / site bucket + header if listed, plus deposit & signer balances if `refund > 0` |
| 6 | `SetPrimary` | `name: String` (top-level or `label.parent`) | none: it writes the signer's own actor |
| 7 | `Configure` | `admin, treasury, prices: [[u128; 4]; 3], mode: u8, deposits: [u128; 2], claims_root: [u8; 32], claims_until: u64, claims_program: AccountId, premium_start: u128, nft_program: AccountId` | settings; signer is the program's own account first time (permanently binding `nft_program`), then `admin` |
| 8 | `Commit` | `commitment: [u8; 32], now: u64` | commitment (private path: 10-minute window, 15-minute minimum age) |
| 9 | `Claim` | `id` (base id), `sealed: Vec<u8>, now: u64, proof: Vec<[u8; 32]>, price_tier: u8` | record (`slot_id`), page (`slot_id`), settings, `(new_token_pda, nft_program)`, plus `(old_token_pda, nft_program)` / market bucket / site bucket + header if overwriting |
| 10 | `CommitPublic` | `commitment: [u8; 32], now: u64` | commitment (public path: 1-minute window, 5-minute minimum age) |
| 11 | `SetPrice` | `price_tier: u8, term: u8, price: u128` | settings; signer must be the admin |
| 12 | `SetSubnameSale` | `id` (parent `slot_id`), `sale: Option<SubnameSale>` | parent record |
| 13 | `CreateSubname` | `parent_id` (`slot_id`), `sub_id`, `owner: [u8; 32]`, `revocable: bool`, `sealed: Vec<u8>`, `now: u64` | parent record, subname record, subname page |
| 14 | `RevokeSubname` | `parent_id`, `sub_id`, `now: u64` | parent record, subname record, subname page |
| 15 | `BuySubname` | `parent_id`, `sub_id`, `sealed: Vec<u8>`, `price: u128`, `payout: Option<AccountId>`, `now: u64`, `secret: [u8; 32]` | parent record, subname record, subname page, commitment, and if `price > 0` settings (upgrade 2, section 8.11) and the signer's and `payout`'s balances |
| 16 | `SetSubnameRecord` | `parent_id`, `sub_id`, `sealed: Vec<u8>`, `now: Option<u64>` | subname record, plus parent record when `now` is `Some` (required for revocable) |
| 17 | `SetSubnamePage` | `parent_id`, `sub_id`, `sealed: Vec<u8>`, `now: Option<u64>` | subname record, subname page, plus parent record when `now` is `Some` |
| 18 | `TransferSubname` | `parent_id`, `sub_id`, `new_owner: [u8; 32]`, `now: Option<u64>` | subname record, subname page, plus parent record when `now` is `Some` |
| 19 | `ReleaseSubname` | `parent_id`, `sub_id`, `now: Option<u64>` | subname record, subname page, plus parent record when `now` is `Some` |
| 20 | `SetPremium` | `premium_start: u128` | settings; signer must be the admin |
| 21 | `List` | `id` (`slot_id`), `price: u128`, `pay_to: AccountId`, `expires_at: Option<u64>`, `now: u64`, `display_name: Option<String>` | record, plus market bucket when `display_name.is_some()` or replacing an `in_market` listing |
| 22 | `Cancel` | `id` (`slot_id`) | record, plus market bucket if `in_market` |
| 23 | `Buy` | `id` (`slot_id`), `price: u128`, `pay_to: AccountId`, `treasury: AccountId`, `expected_nonce: u64`, `now: u64` | record, page, settings, `(token_pda, nft_program)`, signer balance, `pay_to` balance, `treasury` balance, plus market bucket if `in_market` and site bucket + header if `site_listed` |
| 24 | `ShieldDeed` | `id` (`slot_id`), `deed_account: AccountId`, `now: u64` | record, settings, `(token_pda, nft_program)`, private `deed_account` witness |
| 25 | `UnshieldDeed` | `id` (`slot_id`) | record, settings, `(token_pda, nft_program)`, private `deed_account` witness |
| 26 | `RefreshShieldedDeed` | `id` (`slot_id`) | record, settings, `(token_pda, nft_program)`, private `deed_account` witness |
| 27 | `SetTokenPay` | `route: TokenRoute, enabled: bool` | settings, NamesPay; signer must be the admin (section 8.11) |
| 28 | `SetTokenPrices` | `prices: [[u128; 4]; 3]` | settings, NamesPay; signer must be the admin |
| 29 | `SetTokenPremium` | `premium_start: u128` | settings, NamesPay; signer must be the admin |
| 30 | `RegisterWithToken` | `id` (base id), `sealed: Vec<u8>, term: u8, fee: u128, now: u64, secret: [u8; 32], length: LengthProof, price_tier: u8, route: TokenRoute` | as `Register` without balances, plus NamesPay, and if `fee > 0` the payment actors (section 8.11) to `route.treasury` |
| 31 | `RenewWithToken` | `id` (`slot_id`), `term: u8, fee: u128, now: u64, route: TokenRoute` | as `Renew` without balances, plus NamesPay, and if `fee > 0` the payment actors to `route.treasury` |
| 32 | `BuyWithToken` | `id` (`slot_id`), `price: u128, pay_to: AccountId, expected_nonce: u64, now: u64, route: TokenRoute` | as `Buy` without balances, plus NamesPay and the payment actors to `pay_to` and `route.treasury` (one holding when they are the same) |
| 33 | `BuySubnameWithToken` | `parent_id`, `sub_id`, `sealed: Vec<u8>`, `price: u128`, `payout: Option<AccountId>`, `now: u64`, `secret: [u8; 32]`, `route: TokenRoute` | parent record, subname record, subname page, commitment, and if `price > 0` settings, NamesPay and the payment actors to `payout` |
| 34 | `PayFrom` | `source: TokenSource`, `instruction: Box<Instruction>` (one of 30–33) | as the wrapped instruction, with the payment actors for `source` (section 8.11, private payers) |

Rules:

- The record, page, settings and commitment actors are those accounts' states under the
  registry. A balance is the account's state under the native token, whose program ID is
  all zeros. The signer's own actor is the signer's account under the registry.
  The signer pays, and is the only account that has to sign. `treasury` is `None` in
  deposit mode and when no fee is paid.
- **Private holders.** `owner` and `payer` may be LEZ private accounts. The
  client then sends a privacy-preserving transaction: it runs the registry's
  bytecode in the privacy-preserving circuit, with the private account as an
  authorized input, and submits the proof. The chain sees the registry's
  effects on the public accounts (record, page, settings, treasury) and the
  fee arriving in the treasury, not the private account. On LEZ 0.4 such a
  transaction pays its own fee inside the proof. The client needs the registry's
  exact bytecode; the sequencer refuses a proof of any other. Private senders must
  be shown to public actors under a blinded alias (the LEZ wallet does this); a
  canonical presentation shows the account's id. A private `Commit` and a private
  `PayFrom { Own, RegisterWithToken }` have been run through the LEZ 0.4.1
  circuit and state machine (`tools/engine-test`, dev-mode receipts); the
  native-LEZ private `Register` has not yet been run on LEZ 0.4.
- **Time.** `now` is the sender's claim of the current time in milliseconds. The
  program makes the transaction valid only in a block whose timestamp is at
  least `now`, so `now` is never in the future, and uses it as the time. A
  client takes `now` from the chain's clock: the timestamp, in the last 8 of 16
  bytes, of the clock program's actor state on the account whose ID is the ASCII
  bytes `/LEZ/ClockProgramAccount/0000001`. It does not use its own clock: a
  transaction whose `now` is ahead of the chain fails and is still charged.
- **Fees.** In fee mode (`mode = 0`), `fee` must equal
  `settings.prices[price_tier][term]`, and `treasury` must be the settings'
  treasury; the program then moves `fee` from the signer to `treasury` with a
  native token transfer in the same transaction. `term = 3` (`TERM_PERMANENT`)
  sets `expires = u64::MAX` (on either `Register` or `Renew`). On `Renew`, the
  name's `price_tier` is read directly from its stored `NameRecord` so a short
  name cannot renew at a cheaper tier. When the settings account is empty, the
  cell price is 0, or the signer is the treasury itself, `fee` is 0 and no
  treasury is named. `SetPrice` lets the admin update any single cell of
  `settings.prices` (affecting new purchases and renewals only). A client reads
  the settings account first.
- **Claiming is commit, then reveal** (since registry version 4), so nobody watching
  pending transactions can register an identifier first. `Commit` (private path) or
  `CommitPublic` (public path) stores, at
  `PDA(program, SHA-256("logos-names/v5/commit/" ‖ c))`, when it was made and which
  path it was made under (`public: bool`), where
  `c = SHA-256("logos-names/v5/commitment" ‖ id ‖ tag ‖ secret)`, `tag` is the
  owner tag of the account that will reveal it and `secret` is 32 random bytes
  the client keeps. `Register` names that commitment account and `secret`; the
  program recomputes `c` with the payer's tag, so a reveal seen pending can't
  be replayed for another account. Because the guest program's `ReceiveInput` does
  not expose whether the transaction is public or privacy-preserving, `Register`
  takes no path flag: the commitment actor reads the stored `public` bit that was
  bound when the commitment's clock window was enforced on-chain, and applies the
  matching minimum age and reveal clock window:
  - **Private (`Commit`):** valid in a block whose timestamp is in
    `[now, now + 10 minutes)` (room for a private holder's proof), and revealable
    at least 15 minutes and less than 24 hours before the reveal's `now` (also
    under `[now, now + 10 minutes)`). At least `15 - 10 = 5 minutes` really pass
    between commit and reveal.
  - **Public (`CommitPublic`):** valid in a block whose timestamp is in
    `[now, now + 1 minute)` (no slow proof, only room to reach the next block),
    and revealable at least 5 minutes and less than 24 hours before the reveal's
    `now` (with the commitment actor also enforcing `[now, now + 1 minute)` on
    the reveal). A public commit can claim a time up to 1 minute old, so a
    5-minute wait means at least 4 real minutes between commit and reveal. A
    10-minute-window `Commit` cannot be revealed on the shorter public wait,
    because the wait follows the stored `public` bit.
  The reveal uses the commitment up. Both `Commit` and `CommitPublic` refuse to
  overwrite a commitment that can still be revealed.
- `Register` succeeds if the name is unregistered, or if its record's
  `expires + grace <= now`. The payer becomes the owner (its tag is stored), `expires` becomes
  `now` plus the term, and any page left by a lapsed holder is emptied. Its
  `sealed` is the name's first profile and may be empty.
- `Renew` succeeds while `now < expires + grace`, for any payer. `expires`
  becomes the later of `expires` and `now`, plus the term.
- `Configure` sets the settings. While the settings account is empty only the
  program's own account may sign it: the account the program was deployed at,
  whose key only the deployer holds. Afterwards only the settings' `admin` may.
- Every other instruction on a name succeeds only if the signer's owner tag
  for the name is the record's `owner`.
- A profile is changed by reading it, opening it, changing it, sealing it again
  and sending the whole of it with `SetRecord`.
- `SetPage` with an empty `sealed` removes the page. `SetPrimary` with an empty
  name removes the reverse record; with a name, it publishes that name.
- `Transfer` sets the new owner and empties the profile and the page, so a
  transferred name never keeps routing payments or messages to its last holder.
  The expiry is kept.
- A holder may still change a lapsed name until someone else registers it;
  readers ignore it once it is past grace.
- `Release` empties the record and the page. The name is then unregistered and
  anyone may register it.
- A reverse record is not touched by `Transfer` or `Release`. It stops counting
  on its own, because the forward check in section 6 no longer passes.
- LEZ includes failed transactions in blocks, and charges for them. A client MUST
  confirm a change by reading the account back, not by the transaction's inclusion.
- A client sends one change per signing account at a time, and waits for it to
  show before sending the next.

### 8.1 The locked-name list (v5)

The chain never sees a name, so which names are locked is enforced with a fixed
list of ids, derived with the normal name derivation: every name of 1 to 4
characters (36 + 1,296 + 47,952 + 1,774,224 = 1,823,508; a hyphen may stand
inside a name, not at either end) and the 21,718 more on the reserved list (`reserved/reserved.csv`: common nouns, first names, web3
projects, brands, and the app-store and wallet names), 1,845,226 names in all.
Every listed name is locked: only the registry's admin registers it, and then
transfers it to whoever it is for. The program has the list's Merkle root built
in. The list itself (about 61 MB, `shortlist.bin`) is published once as a fixed
file, named by its root (a GitHub release `shortlist-9778bed4`); only registering
needs it, so the CLI downloads it the first time it registers, keeps it, and
uses it only if it rebuilds to the program's root. Everyone downloads the same
whole file, which says nothing about the name. A client must never fetch a proof
for one name from a server: the server would learn the name's identifier before
the commitment is revealed, which is enough to register it first. (A client that
can't hold the whole list may fetch the contiguous range of leaves around its
identifier, which only says the name is one of that range's.)

- A leaf is `(id, tier)`: tier 1, locked. (The program also accepts tier 3, a
  higher deposit, which the shipped list doesn't use.) Two sentinel leaves, `id = 00..00` and `id = ff..ff`, tier `0xff`, are
  added and are never names. Leaves are sorted by id, strictly ascending.
- `leaf = SHA-256("logos-names/v5/short-leaf" || id || tier)`,
  `node = SHA-256("logos-names/v5/short-node" || left || right)`,
  `empty = SHA-256("logos-names/v5/short-empty")`.
- The leaf count (1,845,228) is padded with `empty` to the next power of two
  (2,097,152), so every path has exactly 21 hashes. Level 0 is the leaf hashes;
  each node hashes two neighbours (even index on the left). A path lists the
  sibling at each level from the leaf up; bit `k` of the index says whether the
  node at level `k` is a left (0) or right (1) child.
- A registration carries a borsh `LengthProof`: `Membership { index: u32, tier:
  u8, path }` (the id is a leaf with that tier; 681 bytes) or `NonMembership {
  left: Leaf, left_path, right: Leaf, right_path, left_index: u32 }` (the two
  adjacent leaves at `left_index` and `left_index + 1` with `left.id < id <
  right.id`; 1,422 bytes), each plus one byte for the enum variant. The program
  rejects a wrong path length, an out-of-range index, a membership claim whose
  tier is not 1 or 3 (so a sentinel or a padding slot never passes), and
  non-adjacent or non-surrounding leaves. A non-membership proof means a normal
  name.
- `shortlist generate <dir>` (tools/shortlist) writes `shortlist.bin` (33 bytes
  per leaf, `id || tier`, sentinels included) and `root.hex`;
  `shortlist verify <dir>` rebuilds the root and spot-checks proofs.

### 8.2 Deposits (v5)

**Why:** a deposit stops name squatting without charging anyone. A name costs nothing in
the end, because its deposit comes back when it is released, but hoarding names ties up a
deposit for every one of them, and the scarcest names, the short ones, tie up more. Nobody
profits: the deposit always goes back to whoever holds the name.

- In deposit mode (`Settings.mode = 1`), `Register` with `deposit = true` moves `fee`
  from the payer into the name's deposit account, a PDA of the registry with the seed
  `SHA-256("logos-names/v5/deposit/" ‖ id)` that only the registry can sign for.
  `fee` must equal `deposits[0]` for a normal name and `deposits[1]` for a
  three-character one (the tier the length proof shows, 8.1). The record's `expires` is
  `u64::MAX`: the name never lapses and `Renew` is refused.
- A registration paid by the admin owes no deposit; that is how the admin releases a
  locked one- or two-character name (register it, then `Transfer` it) or places a name.
- `Release` moves `refund` from the deposit account to the owner, by a native transfer
  the registry signs with the deposit account's seed. A client passes the account's whole
  balance. The owner may be a private account: the refund then arrives privately.
- `Transfer` leaves the deposit where it is: whoever holds the name when it is released
  gets it back.
- Changing `deposits` affects new registrations only; each name keeps what it locked.
- Fee mode (`mode = 0`) is the v4.1 rule set (terms, renewals, fees to the treasury) and
  stays available. One- and two-character names are locked in both modes.

### 8.3 Public transactions on LEZ 0.4

A transaction goes to `sendTransaction` as the base64 of `00` (the `Public` variant of
`LeeTransaction`) followed by:

```rust
struct PublicTransaction { message: TxMessage, witness_set: Vec<(Signature, PublicKey)> }   // 64 and 32 bytes (x-only)

struct TxMessage {
    public_context: PublicExecutionContext,
    execution: PublicExecution,
    nonces: BTreeMap<AccountId, u128>,
    admission_evidence: Vec<PublicAccountEvidence>,
}
struct PublicExecutionContext {
    actors: BTreeSet<Actor>,
    authorized_accounts: BTreeSet<AccountId>,
    promotions: BTreeSet<u64>,                     // empty in a public transaction
}
struct PublicExecution { root: RootCall, fee: Option<FeeDeclaration> }
struct RootCall { to: Actor, message: Vec<u8> }
struct Actor { account_id: AccountId, program_account_id: AccountId }
struct FeeDeclaration { payer: AccountId, gas_limit: u64, tip: u64, max_fee: u128 }
enum PublicAccountEvidence { Key(PublicKey), Pda { program: AccountId, seed: [u8; 32] } }
```

Borsh writes a `BTreeSet` as a `u32` count and the items, and a `BTreeMap` as a `u32`
count and the pairs. Both are sorted by their bytes with no repeats, and any other
order fails to decode.

- The signature is BIP-340 over `SHA-256(pad32("/LEE/v0.3/Message/Public/") ‖
  borsh(message))`. The prefix is LEZ's and says v0.3 on 0.4 too. The transaction's hash is
  `SHA-256(borsh(PublicTransaction))`, without the leading `00`.
- `root.to` is the signer's own actor, `(signer, program)`, and `root.message` is
  `borsh(Message::Instruction(..))`.
- `actors` holds `root.to` and every actor the transaction reaches. A credit to a
  balance that isn't declared is refused, and declared, it lands in the same
  transaction. A declared actor that isn't reached is harmless.
- `authorized_accounts` and the keys of `nonces` are exactly the signers, in both
  cases sorted. `nonces` holds each signer's current nonce.
- **Evidence.** A public account is reached only if it is on the chain, a signer,
  listed in `admission_evidence`, or derived by the program that sends it the message
  with a seed attached. A transaction that reaches any other fails and is charged. So
  a client lists `Pda { program, seed }` for every registry account it declares: the
  name, page, deposit, commitment and settings seeds of section 4. Listing one that
  exists changes nothing. A plain account that has never been used, such as a new
  fee-mode treasury, can't be listed without its public key.
- **Paying a plain account** is a transaction whose root is the sender's balance
  actor, with the message `00 ‖ to (32 bytes) ‖ amount (u128)`, declaring both balances.
  An account that has never been on the chain can be paid only with `Key(its public
  key)` as evidence. A client without the key SHOULD check with `getAccountView` that
  the recipient exists before sending, rather than lose the fee.
- **Fees.** The payer signs; it need not be declared. The sequencer holds
  `gas_limit × base_fee_exec + data_bytes × base_fee_stor + tip` from it, which must
  not exceed `max_fee`, and charges for the gas used. `data_bytes` is the
  transaction's size. A failed transaction advances the signer's nonce and pays.

### 8.4 Claims

LEZ 0.4 resets the chain. A holder of a name on the earlier chain can take it back
free of deposit until `claims_until`:

- The admin publishes a list of leaves, one per record of the earlier chain, and puts
  its root in the settings with `claims_until` and `claims_program`, the earlier
  registry. `leaf = SHA-256("logos-names/v6/claim-leaf" ‖ old record address ‖ tag)`, where
  the address is the record's under `claims_program` and `tag` is the holder's owner
  tag. Account IDs and tags are the same on both chains. The list holds addresses, not
  identifiers, so it publishes no name.
- A node is `SHA-256("logos-names/v6/claim-node" ‖ low ‖ high)` with the two children
  in sorted order, so a path needs no directions. An odd last node at a level moves up
  as it is. The root of an empty list is all zeros, and such a registry takes no claims.
- `Claim` needs no commitment, because only the holder's account can use a proof. It
  succeeds before `claims_until` if the proof holds for the signer's tag and the record
  isn't already `claimed`. The record becomes the signer's, with `expires` at `u64::MAX`
  and `claimed` true, and the page is emptied. The window on `now` is the same as for
  `Commit`.
- **A claim overwrites a registration that wasn't itself claimed.** The registrant's
  deposit stays in the name's deposit account, and goes to the claimant on release. A
  client MUST warn anyone registering before `claims_until`.
- A holder who released a name after the snapshot can still claim it.


### 8.5 Proving a holder to another program

A program can't read the registry's state. `Message::RequireHolder { tag }`, sent to a top-level name's record actor, changes nothing and refuses unless `tag` holds that record. The board uses it to check that a poster holds the name.

### 8.6 Subnames (v7)

A top-level name holder (`parent`) may create or sell one-level subnames
`label.parent`. Subnames cannot have sub-subnames: `CreateSubname` and
`BuySubname` always look up the parent at `record_address(program, parent_id)`
(`v5/name/`), while subnames live at `subname_record_address` (`v7/subname/`).

- **Parent creation (`CreateSubname`).** Only the parent's holder (public or
  private — checked via `owner_tag(parent_slot_id, signer)`) may call this,
  while the parent is active (`now < parent.expires`, bounded to
  `[now, now + TIME_WINDOW_MS)`). No deposit, no protocol fee (transaction gas
  only), and no commit-reveal. The parent chooses `revocable: bool` per subname,
  stored visibly on `SubnameRecord.kind`. Creating a subname refuses to
  overwrite an existing `Permanent` subname or an active `Revocable` subname
  matching the parent's current `generation`, but overwrites a stale `Revocable`
  subname from an earlier parent generation (and empties its page).
- **Revoking (`RevokeSubname`).** Only the parent's holder (while not past
  grace) may revoke a `Revocable` subname, emptying its record and page.
  `Permanent` subnames can never be revoked.
- **Follow rules (without on-chain enumeration).** Every top-level `NameRecord`
  carries a unique 32-byte `generation` token that changes on every `Register`,
  `Claim`, and `Transfer`:
  - **Parent transfer:** `Transfer` advances `parent.generation` and clears
    `parent.subname_sale`. All `Permanent` subnames stay unaffected with their
    holders. All `Revocable` subnames immediately detach from their previous
    holders (their stored `parent_generation` no longer matches), stop resolving,
    cannot be updated by their previous holders, and can be revoked or directly
    reclaimed/reissued by the new parent holder in one transaction.
  - **Parent release:** `Release` empties the parent's record. `Permanent`
    subnames continue to resolve and can still be updated, transferred, and
    released (`now: None`). `Revocable` subnames immediately become invalid;
    even if someone later re-registers the parent, its fresh `generation` cannot
    match the old one, so old revocable subnames stay released forever.
  - **Parent lapse / renewal:** `Renew` keeps `parent.generation` unchanged, so
    revocable subnames survive parent renewals and remain usable during the
    parent's 30-day grace period, then lapse with the parent once grace ends.
- **Using a subname (`SetSubnameRecord`, `SetSubnamePage`, `TransferSubname`,
  `ReleaseSubname`).** Each takes `now: Option<u64>`:
  - `Permanent` subnames pass `now: None` and never touch the parent's record.
  - `Revocable` subnames MUST pass `now: Some(now)` (bounded to
    `[now, now + TIME_WINDOW_MS)`); the program verifies the parent exists, has
    not passed grace, and still holds the subname's `parent_generation`.
  - `TransferSubname` empties `sealed` and the subname's page and preserves
    `SubnameKind`. `ReleaseSubname` empties the subname's record and page,
    freeing `label.parent` for the parent to issue or sell again.
- **Public subname sales (`SetSubnameSale`, `BuySubname`).** The parent's holder
  sets `sale: Some(SubnameSale { price, payout })` (or `None` to switch sales
  off). Anyone may claim any free `label.parent` by committing via `Commit` or
  `CommitPublic` over
  `subname_commitment(parent_slot_id, sub_id, owner_tag(sub_id, buyer), secret)`
  (`SHA-256("logos-names/v7/sub-commitment" ‖ parent_slot_id ‖ sub_id ‖ holder ‖ secret)`)
  and revealing with `BuySubname`. Commit-reveal prevents blind mempool sniping
  of irreversible permanent subnames (and protects slow-proving private buyers).
  When `price > 0`, `BuySubname` transfers `price` in native tokens from the
  buyer to `payout` in the same transaction; `price = 0` allows free permanent
  claims. Sold subnames are always `Permanent`.
  - **Private parent holder selling subnames:** LEZ 0.4's `native_token::Message::Transfer`
    credits a public `AccountId` (shielded private credits require ML-KEM
    ciphertexts a guest cannot verify or generate). A private parent holder
    enables sales via a privacy-preserving `SetSubnameSale` (never revealing
    their private holding account) pointing `payout` at a dedicated public
    receiving account already admitted on chain, and can shield those proceeds
    whenever desired.

### 8.7 Tied Top-Level Name NFTs (`lez_nft` v3 Lockstep, v8)

Every top-level name has a tied 1-of-1 NFT in our standalone `lez_nft` v3
program (`settings.nft_program`, bound once on initial `Configure` and
immutable thereafter; must not be the native token program or the registry
itself). **Subnames do not receive NFTs.** The deployer MUST run `Configure`
before opening public registration so every registered name is paired with its
NFT from birth.

- **Single source of truth:** `names_core` is authoritative for name validity,
  expiry, grace, `generation`, sealed profile/page, listings, and canonical
  `owner`.
- **Unified `OwnerTag`:** `lez_nft` v3 computes `owner_tag(&linked.target, account)`
  (`SHA-256("logos-names/v5/owner" ‖ slot_id ‖ account)`) for linked tokens, so
  `NameRecord.owner` and `NftRecord.owner` hold the identical 32-byte tag.
- **Token ID lifecycle:** `token_id = SHA-256("logos-names/v8/nft-token/" ‖ slot_id ‖ mint_generation)`.
  Stays fixed across `Transfer`, `Buy`, `NftTransferHook`, and `Renew`; rotates
  on re-registration after grace or legacy `Claim` (atomically burning the old
  token and minting the new token in the same transaction); burned on `Release`.
- **Registry → NFT (`lez_nft::Message::AuthoritySync`, tag `0x02`):** Always
  emitted by `Actor::new(settings_address(REGISTRY), REGISTRY)` to
  `Actor::new(nft_token_address(nft_program, token_id), nft_program)` with one
  of 7 `NftAuthorityOp` variants: `Mint` (`0`), `Transfer` (`1`), `Burn` (`2`),
  `SetExpiry` (`3`), `Shield` (`4`), `Unshield` (`5`), `RefreshShielded` (`6`).
- **NFT → Registry (`names_core::Message::NftTransferHook`, tag `0x03`):** Plain
  transfers initiated on `lez_nft` send `NftTransferHook` to
  `(record_address(REGISTRY, &id), REGISTRY)` (no callback back to `lez_nft`,
  zero cycles). `names_core` verifies `from == (nft_token_address(settings.nft_program, token_id), settings.nft_program)`,
  checks active/unshielded/owner/token match, clears profile, page, subname
  sales, listing, and site directory entry, advances `generation`, updates
  `owner`, and bounds the tx to `[now, now + TIME_WINDOW_MS)`. Plain transfers
  in either direction charge **0 protocol fee**.
- **Opt-in LP-0001 Shielded Deeds:** `ShieldDeed { id, deed_account, now }`
  moves custody into a private PDA `deed_account = for_private_pda(nft_program, nft_deed_seed(token_id), npk, vpk)`
  (without exposing `npk`/`vpk` in public calldata). Refused if listed, lapsed,
  already shielded, or unclaimed before `claims_until`. While `nft_shielded`,
  `Transfer`, `NftTransferHook`, `List`, `Buy`, and `Release` are refused until
  `UnshieldDeed { id }` is called. `Renew` still succeeds publicly and
  `RefreshShieldedDeed { id }` updates `PrivateDeed.expires`.

### 8.8 Atomic Secondary Sales (`List`, `Cancel`, `Buy`, v8)

Top-level names support atomic fixed-price resale with a **fixed 2.5% (`1 / 40`)
treasury fee** (`sale_split(price) = (price - fee, fee)` where
`fee = price.div_ceil(40)`, `MIN_SALE_PRICE = 40`):

- **`List`:** Signed by active, unshielded holder. Increments monotonic
  `NameRecord.listing_nonce` (defeating price-hike / relist front-running).
  `pay_to` is an admitted public `AccountId` (a fresh unlinked public account
  for private sellers). If `display_name: Some(name)` (validated as a top-level
  label), inserts/updates `MarketBucket(slot_id[0] & 0x0f)` (≤ 64 entries/bucket,
  lazily pruning expired entries); if `None`, creates an unlisted OTC sale
  touching no market bucket. Clients reading `MarketBucket` MUST verify
  `tiered_id(Argon2id(display_name), price_tier) == entry.id` locally and drop spoofs.
- **`Cancel`:** Signed by holder (allowed even during grace). Clears `listing`
  and removes from `MarketBucket` if `in_market`.
- **`Buy`:** Signed by buyer (public or private), bounded to `[now, now + 10m)`.
  Commits to exact `(price, pay_to, treasury, expected_nonce)`. Refuses self-buy,
  shielded deeds, lapsed names (`now >= expires`), expired listings, or stale
  nonces. Transfers `price - fee` (97.5%) to `pay_to` and `fee` (2.5%) to
  `settings.treasury` (or a single transfer of `price` when `pay_to == treasury`),
  clears profile/page/subname_sale/listing/site_listed, advances `generation`,
  and syncs `NftAuthorityOp::Transfer` to `lez_nft` atomically in one transaction.
- **Listing death:** Listings die immediately on `Transfer`, `NftTransferHook`,
  `Release`, `Claim`, `Buy`, listing expiry, name expiry (`now >= expires`), and
  are permanently cleared on `Renew` during grace so a dead listing never resurrects.

### 8.9 Re-Release Premium (21-Day Falling Dutch Auction, v8)

In fee mode (`MODE_FEE`), when a lapsed term name passes its 30-day grace period
(`now >= held.expires + GRACE_MS`), re-registration during the next 21 days
(`PREMIUM_DURATION_MS = 21 * DAY_MS`) owes `base_price + rerelease_premium(settings.premium_start, elapsed)`:

- Halves every 24 hours with linear intra-day interpolation, reaching `0`
  continuously at day 21 (`DEFAULT_PREMIUM_START = 4_000_000_000`; `0` disables).
- Admin-adjustable via `Configure` or `SetPremium`.
- Paid 100% to `settings.treasury` inside the single `Register` transfer.
- Never applies to never-registered names, voluntarily released names (`Release`
  empties the record), `MODE_DEPOSIT`, or treasury self-registrations.
- Fee-mode `RequirePrice` enforces `fee >= owed` when `owed > 0` (and `fee == 0`
  when `owed == 0`), allowing in-flight private proofs to succeed if the admin
  lowers prices or `premium_start` mid-proof while rejecting underpayment.

### 8.10 Sites Directory (`SiteBucket` & `SiteDirHeader`, Option A, v8)

Top-level names that publish a website are discoverable by default via 16
paginated `SiteBucket(bucket, page)` PDAs (`bucket = slot_id[0] & 0x0f`,
`MAX_SITE_BUCKET_ENTRIES = 32` per page) and one `SiteDirHeader` PDA:

- **Holder control:** `SetRecord` and `SetPage` carry `site_dir: SiteDirOp`
  (`Keep`, `Upsert { name, title, page, now }`, or `Remove`).
  - Routine edits and `discover=off` sites pass `SiteDirOp::Keep` (zero extra
    actors or write gas).
  - `Upsert` validates `name` as a top-level label (`<= 32` B) and `title`
    (`<= 64` B, no ASCII control bytes), bounds `[now, now + 10m)`, refuses
    lapsed names, lazily prunes entries past their 30-day grace period, enforces
    `page <= SiteDirHeader.active_page[bucket]` (preventing pagination griefing),
    and advances `active_page[bucket]` when the frontier page reaches 32 live entries.
  - `Remove` deletes the entry and decrements `SiteDirHeader.total_listed`.
- **Automatic lifecycle sync:** `Transfer`, `NftTransferHook`, `Buy`, `Release`,
  `Claim`, and lapsed `Register` atomically remove any `SiteEntry` when
  `record.site_listed.is_some()`. `Renew` updates `SiteEntry.name_expires`.
- **Mandatory client spoof check:** Readers MUST normalize `entry.name`, run
  Argon2id + `tiered_id`, and drop any entry whose derived `slot_id != entry.id`.

### 8.11 Paying in the Names token (v8, token pay)

The registry can take its fees in a fungible token (the Names token) through Logos's
ATA program instead of native LEZ. It is an admin switch, off by default; while it is
off every native path is byte for byte what it was.

- **The switch** is `settings.mode == MODE_TOKEN` (`2`). `SetTokenPay { route, enabled }`
  (admin) sets it (`enabled`) or puts back `MODE_FEE`, and is refused in deposit mode.
  `Configure` keeps `MODE_TOKEN` when it asks for `MODE_FEE`, and refuses `MODE_DEPOSIT`
  while token pay is on.
- **NamesPay** is a registry PDA, `names_pay_address(program)` with seed
  `sha256("logos-names/v8/names-pay")`:

  ```rust
  struct TokenRoute { ata_program: AccountId, token_program: AccountId,
                      definition: AccountId, treasury: AccountId }
  struct NamesPay   { version: u8, enabled: bool, route: TokenRoute,
                      prices: [[u128; 4]; 3], premium_start: u128 }
  ```

  The first `SetTokenPay` creates it with `prices = DEFAULT_PRICES` and
  `premium_start = DEFAULT_PREMIUM_START` (the LEZ numbers, read as whole Names). Later
  `SetTokenPay` calls keep the prices; `SetTokenPrices` and `SetTokenPremium` (admin)
  change them. `enabled` mirrors the switch.
- **While on**, `Register` and `Renew` are refused ("this registry takes Names tokens: use
  RegisterWithToken or RenewWithToken"), `Buy` too ("use BuyWithToken"), and a paid
  `BuySubname` ("use BuySubnameWithToken"; upgrade 2: it now declares settings, which it asks
  with `Effect::RequireLezPay` before paying). While off, the `*WithToken` instructions are
  refused ("token payment is off"). `Release` refunds of deposit-era LEZ deposits read
  neither settings nor NamesPay and keep paying out in LEZ.
- **Prices.** `RegisterWithToken` and `RenewWithToken` keep every `Register`/`Renew` rule
  (commitment, locked names, tiers, terms, grace) and owe
  `names_pay.prices[price_tier][term]`, plus `rerelease_premium(names_pay.premium_start, elapsed)`
  when re-registering a lapsed name; the treasury (`settings.treasury` or `route.treasury`)
  owes nothing. `fee >= owed` when `owed > 0`, else `fee == 0`. `BuyWithToken` pays
  `price - fee` to `pay_to` and the 2.5% `fee` to `route.treasury` (one payment of `price`
  when `pay_to == route.treasury`). `BuySubnameWithToken` pays the parent's `sale.price`
  to its `payout`.
- **The route** is named in the instruction (the root call cannot read accounts) and
  NamesPay refuses any route other than the stored one, so the token, its programs and
  the treasury are fixed by the admin.
- **A payment** of `amount` to `recipient` is two calls from the signer's registry actor
  to the signer's ATA actor `(signer, route.ata_program)`, in this order:
  `ata::Create { token_program_id, owner: recipient, definition }` (a no-op when the
  recipient's holding exists), then
  `ata::Transfer { token_program_id, definition, to: holding(recipient), amount }` with
  the grant the signer lent over its ATA actor. `holding(owner)` is the ATA program's
  PDA with seed `sha256(token_program ‖ owner ‖ definition)`, computed by the registry.
- **Payment actors** to declare for a payment from `signer` to recipients `R…`:
  `(signer, ata_program)` (the signer's authority covers it), `(holding(signer),
  token_program)`, `(holding(r), token_program)` for each recipient, and
  `(definition, token_program)` when a recipient's holding does not exist yet.
- **Private payers (`PayFrom`, instruction 34).** `PayFrom { source, instruction }` runs one
  of instructions 30–33 unchanged (the signer still becomes the owner or buyer, with the
  same owner tag and commitment) but pays from `source`:

  ```rust
  enum TokenSource { Own,                        // 0
                     Ata { payer: AccountId } }  // 1
  ```

  - `Own`: the signer's own token actor `(signer, token_program)`, which is how a private
    account holds a token (a public account can hold one this way too). Its address is not
    derived from the token, so the registry checks the token itself: before the first payment
    it sends `token::ReadState` (`06`) to that actor, the token program replies with a
    `StateReply` carrying the actor's state, and the registry (the reply decodes as no
    `Message`; the guest's entry point takes it) has NamesPay refuse anything but
    `route.token_program`'s holding of `route.definition` ("the paying holding holds another
    token: pay from a holding of the registry's token"). Each payment is then
    `ata::Create` through `(signer, ata_program)` as above, and
    `token::Transfer { to: holding(recipient), amount }` (`02` ‖ to ‖ amount) to
    `(signer, token_program)` with the grant the signer lent over it. The `Create` makes the
    transaction declare the recipient's holding, and LEZ runs an async message to a declared
    public actor in the same transaction (the client cannot leave it in the mailbox), so the
    credit lands in the same transaction, where the token program also refuses another
    token. Payment actors: `(signer, ata_program)`, `(signer, token_program)` (both on the
    signer's account), the recipients' holdings and, when one does not exist yet, the
    definition.
  - `Ata { payer }`: `payer`'s ATA holding pays, `payer` signing as well; the payment actors
    are `payer`'s instead of the signer's. A public payer can pay for a private owner.
  - **Privately**: a private signer sends `PayFrom { Own, … }` as a privacy-preserving
    transaction (see "Private holders"): the registry root, the read, the reply, the `Create`
    and the debit run on the private account inside the proof; only the registry's public
    effects, the recipients' holdings (and the definition if a holding is created) are public,
    and the credit's sender is shown under a blinded alias. Never declare the private
    account's ATA holding (its address is derived from the account). The account first needs
    a private holding of the Names token (`token::InitializeHolding` on its token actor, with
    the definition public) and Names in it.

## 9. Events

The registry emits LEZ program events. The selector is the first 8 bytes of
`SHA-256("<program>::<EventName>")`; the data is borsh.

| Event | Selector (hex) | Data |
|---|---|---|
| `logos_names::Registered` | `e87848390f741b1a` | `id` (`slot_id`), `expires: u64` |
| `logos_names::Claimed` | `b04995efabf61acb` | `id` (`slot_id`) |
| `logos_names::Renewed` | `c0a35e0e73dbcc59` | `id` (`slot_id`), `expires: u64` (`now` plus the term, or `u64::MAX` for permanent) |
| `logos_names::Transferred` | `b78a6f5ae756bf67` | `id` (`slot_id`) |
| `logos_names::Released` | `3d2e60d8d0ed2a9a` | `id` (`slot_id`) |
| `logos_names::SubnameCreated` | *(compute via `event_selector`)* | `sub_id: NameId, revocable: bool` |
| `logos_names::SubnameBought` | *(compute via `event_selector`)* | `sub_id: NameId` |
| `logos_names::SubnameRevoked` | *(compute via `event_selector`)* | `sub_id: NameId` |
| `logos_names::SubnameTransferred` | *(compute via `event_selector`)* | `sub_id: NameId` |
| `logos_names::SubnameReleased` | *(compute via `event_selector`)* | `sub_id: NameId` |
| `logos_names::Listed` | *(compute via `event_selector`)* | `id: NameId, price: u128, expires_at: Option<u64>, nonce: u64` |
| `logos_names::ListingCancelled` | *(compute via `event_selector`)* | `id: NameId` |
| `logos_names::Sold` | *(compute via `event_selector`)* | `id: NameId, price: u128, fee: u128` |
| `logos_names::SiteListed` | *(compute via `event_selector`)* | `id: NameId, updated_at: u64` |
| `logos_names::SiteUnlisted` | *(compute via `event_selector`)* | `id: NameId` |

Events are emitted before the registry has checked the record, so an event can
exist for a change that was refused: they are hints to confirm against the
record. They carry identifiers, never names and never accounts.

## 10. Test vectors

Argon2id itself, RFC 9106 section 5.3 (version 0x13, 32 KiB, 3 passes, 4 lanes,
with a secret and associated data): password `01` × 32, salt `02` × 16, secret
`03` × 8, associated data `04` × 12, 32 bytes out:
`0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659`.
A client MUST reproduce this before trusting its Argon2id.

Derivation (section 3), generated by the Rust implementation and reproduced
byte for byte by the JavaScript one:

| Name | Value | Hex |
|---|---|---|
| `jef` | `master` | `60e3df20e1c473ab71c666b913af96619fa14b49593e92598bd7709582e5a74e` |
| | `id` | `7041d9e447f06bdfe327d870402b1524cfe38bd03445b8fc3d0e87bc978eb763` |
| | `key` | `aad91a1a3dd0fb56a213212fbea58fe25d9139db42fc59ce2116c3cfa3440088` |
| `logos` | `master` | `140f118f9f0c7a99f04e3214d8e084590cd69687be6effb7f57dcc1a06a35372` |
| | `id` | `4a8bf61b00dbc63907a935aa15ed534bb32d866978aa1f2128f9b6f37e0c4025` |
| | `key` | `d67dd628fa51fa62bd32ea82c3e9ff1b67f93b01103be956eaebc52f1699df44` |
| `a` | `master` | `c42903b96a43d01c6c912b647c21902bffd17afdf932e5f8c407dea08a32b494` |
| | `id` | `24b73f0b70605c7f27fb91f9952b550e13c4cc38dcf325be45442d1a2cb085b4` |
| | `key` | `cd9ded7c94d52743db4ee67152766480be5bb5199e83b6696e502cf818933150` |
| `abcdefghijklmnopqrstuvwxyz012345` | `master` | `a9296b3bfd39d63908326e19c2d1b20a27cb6b47df1829725c68355bc3585f5b` |
| | `id` | `0044f00be946536689d83e364ac25462c65c615d74059652d1f3e2977bd75403` |
| | `key` | `79c7aa8c06d4983a59b235915ae4f5767918824a9150d5d8b576761b7d3654f6` |
| `a-b-c` | `master` | `c098ecc6c6af9cfcf449666ce012e3e930e076d870cb135ed8f1f058e7728362` |
| | `id` | `707decf4fde6d9fb61d255c23b34e042c846a0f4b0834151dcb2c1ef4160e849` |
| | `key` | `e3666a8572f7cabe94f6717491bff34c70eeca216436a142185bd8a86b6ccf31` |

With `program` = 32 bytes of `0x07` (base58 `US517G5965aydkZ46HS38QLi7UQiSojurfbQfKCELFx`):

| Account | Base58 |
|---|---|
| Record of `jef` | `5b5xVGob2GYvrq21MSuxm1MfieucDEy9yxhDwdXndbpD` |
| Page of `jef` | `HEES9BpNxrAtwxFkyEQTEnjUcSr7usgbefeqiYJsG9mY` |
| Record of the identifier `00 01 02 … 1f` | `7bwwvMLtxqqNYiXsd5bYaq8e31E1odYf6jAK5z7tmUdd` |
| Page of the identifier `00 01 02 … 1f` | `8M4vmdxCXL4eS8QXiHSdbeUUPt5Vbx1UVjLcv2cPk9Y5` |
| Deposit of the identifier `00 01 02 … 1f` | `Aeashx4hpVpTN6h9PWPg4d5riRWVhVEMZCnAJWHE6wqy` |
| Settings | `2aXkMrPG771Scj8LWBMyUGjJRou8Ls9kotSbnBfvoVfV` |

For that identifier and the account `B1UN3hPgxacgHKBRoThcAmsPajGcUf6YXUhgB36x4DAd` (the public key of the private key
`01` × 32), with `secret` = `5a` × 32:

| Value | |
|---|---|
| Owner tag | `663f31bd3c64e9f17fbd399d3b6224f60b298e95dfca4ee8a4cf8db28b3c7a55` |
| `c` | `8128f5b8ae374b8186e9ba7cfc47f0f2e95bf34cf7f4c5108d4aaaa160413ac4` |
| Commitment account | `7GrDTgkTQqDNeFVEpiRkLx67BR9C8VDzJxAqnRnKFVW2` |

Sealing, under the key of `jef` above, with the nonce `00 01 02 … 0b` (a real
client uses a random one). The profile is `{ name: "jef", account: 32 bytes of
0x02, npk: none, vpk: empty, texts: [("chat", "hi")] }`, 63 bytes, padded to
256:

```
000102030405060708090a0b7a39f7ff67b20894263a28d040c0f2711c04ba247fcf5cb107e27b59
05b8a0664b28cd25512addcb74af3efa5a8d6eb3bbb8e89fb8dba0aa2739252efed2be01ab019998
a07d416c788d8c9b699891e85bedd1118da7089377220bdb0ab8ae29661bf20e006c5fbffb222237
2ea0a2589ed49023186a77e9afee1af338f4a2377afa40da018789ca715318d981b556f71f9640eb
d056d8dcbe2b71845b45a578721ccc2c889df37b926c7da5a5202dbf3d50dc04883673134ce0772f
bcd7fbc8f31f455bb39b3d867d5e6772c86e59f42a9d04ffaacaa6119b1156d238665c0cf50028a9
cbf8b3189fc45a15a724c5775a835a8ccdff6a573d8e046d78e847b7da5668bc8529aedb3bdc70a9
9db9b9b4
```

The page `{ content_type: "text/plain", body: "hi" }`, same nonce:

```
000102030405060708090a0b7339f7ff79b216e10b4846b32bacf2731e06d04f8cf43af535da58e9
92f033cb16a471d0
```

Instructions, with `id` = `00 01 02 … 1f`. `term` is one byte, `fee` 16 bytes
and `now` 8 bytes, little-endian. These are `Instruction` alone, as the test
`addresses_and_instructions_match_the_specification` in `core/src/lib.rs` pins them. A
transaction's message is `00` followed by the encoding:

| Instruction | Encoding |
|---|---|
| `Register { id, sealed: [ee, ff], term: 1, fee: 100000, treasury: None, now: 1700000000000, secret: 32 × 0x5a, deposit: false, length: Membership { index: 7, tier: 3, path: [] }, price_tier: 2 }` | `00` ‖ id ‖ `02000000eeff` ‖ `01` ‖ `a0860100000000000000000000000000` ‖ `00` ‖ `0068e5cf8b010000` ‖ `5a` × 32 ‖ `00` ‖ `00` ‖ `07000000` ‖ `03` ‖ `00000000` ‖ `02` |
| `Renew { id, term: 2, fee: 0, treasury: None, now: 1700000000000 }` | `01` ‖ id ‖ `02` ‖ `00` × 16 ‖ `00` ‖ `0068e5cf8b010000` |
| `SetRecord { id, sealed: [ee], site_dir: Keep }` | `02` ‖ id ‖ `01000000ee` ‖ `00` |
| `SetRecord { id, sealed: [ee], site_dir: Upsert { name: "alice", title: "hi", page: 0, now: 1700000000000 } }` | `02` ‖ id ‖ `01000000ee` ‖ `0105000000616c69636502000000686900000068e5cf8b010000` |
| `SetPage { id, sealed: [], site_dir: Remove }` | `03` ‖ id ‖ `00000000` ‖ `02` |
| `Transfer { id, new_owner: 32 × 0x02, now: 1700000000000 }` | `04` ‖ id ‖ `02` × 32 ‖ `0068e5cf8b010000` |
| `Release { id, refund: 0 }` | `05` ‖ id ‖ `00` × 16 |
| `SetPrimary { name: "jef" }` | `06030000006a6566` |
| `Configure { admin: 32 × 0x01, treasury: 32 × 0x02, prices: [[1,2,3,4],[5,6,7,8],[9,10,11,12]], mode: 0, deposits: [0, 0], claims_root: 32 × 0x00, claims_until: 0, claims_program: 32 × 0x07, premium_start: 4000000000, nft_program: 32 × 0x09 }` | `07` ‖ `01` × 32 ‖ `02` × 32 ‖ twelve 16-byte LE numbers (`01..0c`) ‖ `00` ‖ `00` × 72 ‖ `07` × 32 ‖ `00286bee000000000000000000000000` ‖ `09` × 32 |
| `Commit { commitment: 32 × 0xc0, now: 1700000000000 }` | `08` ‖ `c0` × 32 ‖ `0068e5cf8b010000` |
| `Claim { id, sealed: [ee], now: 1700000000000, proof: [32 × 0x01, 32 × 0x02], price_tier: 1 }` | `09` ‖ id ‖ `01000000ee` ‖ `0068e5cf8b010000` ‖ `02000000` ‖ `01` × 32 ‖ `02` × 32 ‖ `01` |
| `CommitPublic { commitment: 32 × 0xc0, now: 1700000000000 }` | `0a` ‖ `c0` × 32 ‖ `0068e5cf8b010000` |
| `SetPrice { price_tier: 0, term: 3, price: 400000000 }` | `0b00030084d717000000000000000000000000` |
| `SetSubnameSale { id, sale: Some({ price: 100000, payout: 32 × 0x02 }) }` | `0c` ‖ id ‖ `01` ‖ `a0860100000000000000000000000000` ‖ `02` × 32 |
| `SetSubnameSale { id, sale: None }` | `0c` ‖ id ‖ `00` |
| `CreateSubname { parent_id: id, sub_id: 32 × 0x33, owner: 32 × 0x02, revocable: true, sealed: [ee], now: 1700000000000 }` | `0d` ‖ id ‖ `33` × 32 ‖ `02` × 32 ‖ `01` ‖ `01000000ee` ‖ `0068e5cf8b010000` |
| `RevokeSubname { parent_id: id, sub_id: 32 × 0x33, now: 1700000000000 }` | `0e` ‖ id ‖ `33` × 32 ‖ `0068e5cf8b010000` |
| `BuySubname { parent_id: id, sub_id: 32 × 0x33, sealed: [ee], price: 100000, payout: Some(32 × 0x02), now: 1700000000000, secret: 32 × 0x5a }` | `0f` ‖ id ‖ `33` × 32 ‖ `01000000ee` ‖ `a0860100000000000000000000000000` ‖ `01` ‖ `02` × 32 ‖ `0068e5cf8b010000` ‖ `5a` × 32 |
| `SetSubnameRecord { parent_id: id, sub_id: 32 × 0x33, sealed: [ee], now: None }` | `10` ‖ id ‖ `33` × 32 ‖ `01000000ee` ‖ `00` |
| `SetSubnamePage { parent_id: id, sub_id: 32 × 0x33, sealed: [], now: None }` | `11` ‖ id ‖ `33` × 32 ‖ `00000000` ‖ `00` |
| `TransferSubname { parent_id: id, sub_id: 32 × 0x33, new_owner: 32 × 0x02, now: Some(1700000000000) }` | `12` ‖ id ‖ `33` × 32 ‖ `02` × 32 ‖ `01` ‖ `0068e5cf8b010000` |
| `ReleaseSubname { parent_id: id, sub_id: 32 × 0x33, now: None }` | `13` ‖ id ‖ `33` × 32 ‖ `00` |
| `SetPremium { premium_start: 4000000000 }` | `1400286bee000000000000000000000000` |
| `List { id, price: 10000000, pay_to: 32 × 0x02, expires_at: Some(1700000000000), now: 1700000000000, display_name: Some("alice") }` | `15` ‖ id ‖ `80969800000000000000000000000000` ‖ `02` × 32 ‖ `01` ‖ `0068e5cf8b010000` ‖ `0068e5cf8b010000` ‖ `01` ‖ `05000000616c696365` |
| `List { id, price: 10000000, pay_to: 32 × 0x02, expires_at: None, now: 1700000000000, display_name: None }` | `15` ‖ id ‖ `80969800000000000000000000000000` ‖ `02` × 32 ‖ `00` ‖ `0068e5cf8b010000` ‖ `00` |
| `Cancel { id }` | `16` ‖ id |
| `Buy { id, price: 10000000, pay_to: 32 × 0x02, treasury: 32 × 0x03, expected_nonce: 1, now: 1700000000000 }` | `17` ‖ id ‖ `80969800000000000000000000000000` ‖ `02` × 32 ‖ `03` × 32 ‖ `0100000000000000` ‖ `0068e5cf8b010000` |
| `ShieldDeed { id, deed_account: 32 × 0x0a, now: 1700000000000 }` | `18` ‖ id ‖ `0a` × 32 ‖ `0068e5cf8b010000` |
| `UnshieldDeed { id }` | `19` ‖ id |
| `RefreshShieldedDeed { id }` | `1a` ‖ id |

`route` below is `TokenRoute { ata_program: 32 × 0xa7, token_program: 32 × 0x70, definition: 32 × 0x4e, treasury: 32 × 0x02 }`, encoded `a7` × 32 ‖ `70` × 32 ‖ `4e` × 32 ‖ `02` × 32.
With `program` = 32 × 0x07, `names_pay_address(program)` is `AgLpfdUeDqo1xq6EV9tJVKFpHoXPsWWroSYKaf19HRFd`.

| Token pay | Encoding |
|---|---|
| `SetTokenPay { route, enabled: true }` | `1b` ‖ route ‖ `01` |
| `SetTokenPrices { prices: [[1,2,3,4],[5,6,7,8],[9,10,11,12]] }` | `1c` ‖ twelve 16-byte LE numbers (`01..0c`) |
| `SetTokenPremium { premium_start: 4000000000 }` | `1d00286bee000000000000000000000000` |
| `RegisterWithToken { id, sealed: [ee, ff], term: 1, fee: 100000, now: 1700000000000, secret: 32 × 0x5a, length: Membership { index: 7, tier: 3, path: [] }, price_tier: 2, route }` | `1e` ‖ id ‖ `02000000eeff` ‖ `01` ‖ `a0860100000000000000000000000000` ‖ `0068e5cf8b010000` ‖ `5a` × 32 ‖ `00` ‖ `07000000` ‖ `03` ‖ `00000000` ‖ `02` ‖ route |
| `RenewWithToken { id, term: 2, fee: 0, now: 1700000000000, route }` | `1f` ‖ id ‖ `02` ‖ `00` × 16 ‖ `0068e5cf8b010000` ‖ route |
| `BuyWithToken { id, price: 10000000, pay_to: 32 × 0x02, expected_nonce: 1, now: 1700000000000, route }` | `20` ‖ id ‖ `80969800000000000000000000000000` ‖ `02` × 32 ‖ `0100000000000000` ‖ `0068e5cf8b010000` ‖ route |
| `BuySubnameWithToken { parent_id: id, sub_id: 32 × 0x33, sealed: [ee], price: 100000, payout: Some(32 × 0x02), now: 1700000000000, secret: 32 × 0x5a, route }` | `21` ‖ id ‖ `33` × 32 ‖ `01000000ee` ‖ `a0860100000000000000000000000000` ‖ `01` ‖ `02` × 32 ‖ `0068e5cf8b010000` ‖ `5a` × 32 ‖ route |
| `NamesPay { version: 8, enabled: true, route, prices: [[1..4],[5..8],[9..12]], premium_start: 4000000000 }` (state) | `08` ‖ `01` ‖ route ‖ twelve 16-byte LE numbers ‖ `00286bee000000000000000000000000` |
| `ata::Create { token_program_id: 32 × 0x70, owner: 32 × 0x01, definition: 32 × 0x4e }` | `00` ‖ `70` × 32 ‖ `01` × 32 ‖ `4e` × 32 |
| `ata::Transfer { token_program_id: 32 × 0x70, definition: 32 × 0x4e, to: 32 × 0x03, amount: 100000 }` | `01` ‖ `70` × 32 ‖ `4e` × 32 ‖ `03` × 32 ‖ `a0860100000000000000000000000000` |
| `PayFrom { source: Own, instruction: <inner> }` | `22` ‖ `00` ‖ inner (its own encoding, from `1e`–`21`) |
| `PayFrom { source: Ata { payer: 32 × 0x02 }, instruction: <inner> }` | `22` ‖ `01` ‖ `02` × 32 ‖ inner |
| `token::Transfer { to: 32 × 0x03, amount: 100000 }` | `02` ‖ `03` × 32 ‖ `a0860100000000000000000000000000` |
| `token::ReadState` | `06` |
| `TokenState::Holding { definition_id: 32 × 0x4e, balance: 9 }` (a token actor's state) | `01` ‖ `4e` × 32 ‖ `09000000000000000000000000000000` |

Cross-program messages (v8):

| Message | Encoding |
|---|---|
| `names_core::Message::NftTransferHook { id, token_id: 32 × 0x44, expected_old_owner: 32 × 0x01, new_owner: 32 × 0x02, now: 1700000000000 }` | `03` ‖ id ‖ `44` × 32 ‖ `01` × 32 ‖ `02` × 32 ‖ `0068e5cf8b010000` |
| `lez_nft::Message::AuthoritySync(Transfer { token_id: 32 × 0x44, new_owner: 32 × 0x02 })` | `0201` ‖ `44` × 32 ‖ `02` × 32 |
| `lez_nft::Message::AuthoritySync(Burn { token_id: 32 × 0x44 })` | `0202` ‖ `44` × 32 |
| `lez_nft::Message::AuthoritySync(SetExpiry { token_id: 32 × 0x44, expires: u64::MAX })` | `0203` ‖ `44` × 32 ‖ `ffffffffffffffff` |
| `lez_nft::Message::AuthoritySync(Shield { token_id: 32 × 0x44, deed_account: 32 × 0x0a, expires: u64::MAX })` | `0204` ‖ `44` × 32 ‖ `0a` × 32 ‖ `ffffffffffffffff` |
| `lez_nft::Message::AuthoritySync(Unshield { token_id: 32 × 0x44 })` | `0205` ‖ `44` × 32 |
| `lez_nft::Message::AuthoritySync(RefreshShielded { token_id: 32 × 0x44, expires: u64::MAX })` | `0206` ‖ `44` × 32 ‖ `ffffffffffffffff` |

Account records (version 8):

| Account record | Encoding |
|---|---|
| `NameRecord { version: 8, owner: 32 × 0x01, expires: u64::MAX, sealed: [ee], claimed: false, price_tier: 0, generation: 32 × 0x99, subname_sale: Some({ price: 100000, payout: 32 × 0x02 }), nft_token_id: 32 × 0x44, nft_shielded: false, listing: Some({ price: 10000000, pay_to: 32 × 0x03, expires_at: None, nonce: 1, in_market: true }), listing_nonce: 1, site_listed: Some(0) }` | `08` ‖ `01` × 32 ‖ `ffffffffffffffff` ‖ `01000000ee` ‖ `00` ‖ `00` ‖ `99` × 32 ‖ `01` ‖ `a0860100000000000000000000000000` ‖ `02` × 32 ‖ `44` × 32 ‖ `00` ‖ `01` ‖ `80969800000000000000000000000000` ‖ `03` × 32 ‖ `00` ‖ `0100000000000000` ‖ `01` ‖ `0100000000000000` ‖ `010000` |
| `SubnameRecord { version: 8, owner: 32 × 0x02, kind: Permanent, sealed: [ee] }` | `08` ‖ `02` × 32 ‖ `00` ‖ `01000000ee` |
| `SubnameRecord { version: 8, owner: 32 × 0x02, kind: Revocable { parent_generation: 32 × 0x99 }, sealed: [] }` | `08` ‖ `02` × 32 ‖ `01` ‖ `99` × 32 ‖ `00000000` |
| `SiteDirHeader { version: 8, active_page: [0; 16], total_listed: 1 }` | `08` ‖ `00` × 32 ‖ `01000000` |
| `SiteBucket { version: 8, entries: [{ id, name: "alice", title: "hi", updated_at: 1700000000000, name_expires: u64::MAX }] }` | `0801000000` ‖ id ‖ `05000000616c696365` ‖ `020000006869` ‖ `0068e5cf8b010000` ‖ `ffffffffffffffff` |
| `MarketBucket { version: 8, entries: [{ id, price: 10000000, pay_to: 32 × 0x02, expires_at: None, name_expires: u64::MAX, price_tier: 0, nonce: 1, nft_token_id: 32 × 0x44, display_name: Some("alice") }] }` | `0801000000` ‖ id ‖ `80969800000000000000000000000000` ‖ `02` × 32 ‖ `00` ‖ `ffffffffffffffff` ‖ `00` ‖ `0100000000000000` ‖ `44` × 32 ‖ `01` ‖ `05000000616c696365` |

`claim_leaf(32 × 0x07, 32 × 0x08)` is `0ec9619438b0876b837235e0b00766a9244925d4fb7071f59221da38b98c9aff`.

A public message (section 8.3), from LEZ's own test: one actor `(42 × 32, 0 × 32)`, which is
also the root and the one authorized account, message `[0]`, no fee, nonce 1, no evidence:

```
010000002a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a0000000000000000000000000000000000000000000000000000000000000000010000002a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a000000002a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a0000000000000000000000000000000000000000000000000000000000000000010000000000010000002a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a0100000000000000000000000000000000000000
```

Its hash is `5f4bcfd6315ad390ebc7600a1be27963c1ee4c7afa93e4b8246613e53afef54a`.

A native transfer of 1337 from `B1UN3hPgxacgHKBRoThcAmsPajGcUf6YXUhgB36x4DAd` to `34Kqgek6R7N1zU5FSJz8ziXwSPEPCuWGcn1T7GCVrfib`, nonce 3, gas limit 1000,
tip 0, maximum fee 6,464,000:

```
020000001e916b03cf49c0e6a03feecf124536d867f45c5e7cf82a108d1377120ee28ccc000000000000000000000000000000000000000000000000000000000000000094b3cefdc7335256e802987a50f336cfed7053992c3bcc318054a0e3d895616600000000000000000000000000000000000000000000000000000000000000000100000094b3cefdc7335256e802987a50f336cfed7053992c3bcc318054a0e3d89561660000000094b3cefdc7335256e802987a50f336cfed7053992c3bcc318054a0e3d8956166000000000000000000000000000000000000000000000000000000000000000031000000001e916b03cf49c0e6a03feecf124536d867f45c5e7cf82a108d1377120ee28ccc390500000000000000000000000000000194b3cefdc7335256e802987a50f336cfed7053992c3bcc318054a0e3d8956166e803000000000000000000000000000000a262000000000000000000000000000100000094b3cefdc7335256e802987a50f336cfed7053992c3bcc318054a0e3d89561660300000000000000000000000000000000000000
```

Its hash is `f205af5c6b6d221d67021d118038aaed8a6533238d3b017d0f0088b0a10ef42c`. The signing key is `01` × 32. BIP-340
signatures use fresh auxiliary randomness, so a transaction's bytes are not fixed
beyond its message.

The JavaScript client's vectors and its run through the real engine are in
`gateway/app-src/vectors`.

## 11. Canonical registries

Anyone can deploy a copy of the program. Clients on a network must agree on one
registry, as they agree on one token contract.

| Network | Registry program ID |
|---|---|
| Logos testnet v0.4 (LEZ) | Not deployed: no public 0.4 testnet exists yet |
| Logos testnet v0.3 (LEZ) | `38jEfVV1RCyMzu1FGbYcCn5FqxCxKyY58VgzjruAh2gq` (registry v5, deployed 2026-10-16, CI build `322dda10…c4ce`, deposit mode: 1,000,000 for normal and three-character names since 2026-10-17, first 100,000,000 and 2,000,000,000; replaces `2PXg…zCkX`, v4.1, whose names use the old PBKDF2 derivation and do not carry over) |

The deployed program is the reproducible build produced by this repository's
CI; its SHA-256 is recorded with each release. The program is upgradeable by
whoever holds the key of its header account.

## 12. Interfaces

The sections above are enough to implement a client. These interfaces exist so
that most clients do not have to.

### 12.1 Libraries

- Rust: the `names_core` crate holds the program (`plan`, `apply`), the on-chain
  types, `record_address`, `page_address`, `normalize_name` and
  `validate_name`. The `names_seal` crate holds what a client adds: `derive`,
  `Profile`, `seal_profile`, `open_profile`, `seal_page` and `open_page`.
- JavaScript: `resolver/names.js`, with no dependencies, using Web Crypto.
  `normalizeName`, `deriveName`, `resolveName`, `resolvePage`, `reverseLookup`
  and the decoders. The three resolvers take the current time as an optional
  last argument.

### 12.2 Viewing pages

A name's page is read and opened on the viewer's own machine; no server sits
between the viewer and the chain, and none learns which name was opened.

`names open <name>` reads the page from the chain, opens it with the name's key
and serves it over HTTP on the loopback interface only (`127.0.0.1`, a free port
unless `--port` is given), then opens the browser there. A viewer that does this
must:

- listen on loopback only, and answer only requests whose `Host` is its own
  `127.0.0.1:<port>` or `localhost:<port>` (another site's page could otherwise
  reach it through DNS rebinding);
- serve the page with a policy that loads nothing from the network:
  `Content-Security-Policy: sandbox allow-scripts allow-popups; default-src 'none';
  script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:;
  font-src data:; media-src data:; form-action 'none'; base-uri 'none'`, plus
  `Referrer-Policy: no-referrer`. A page is self-contained: anything it shows is
  inline or a `data:` URL, so opening a name tells no third party.

A viewer opens on a profile card built on the viewer's machine from the name's
entries (`display`, `bio`, `avatar`, how to pay it, and the other entries), every
value HTML-escaped, with a link to the page when there is one; `names open` serves
the card at `/` (and `/profile`) and the page at `/page`.
A `cid` made only of letters and digits is linked to the viewer's own Logos
Storage node (`--storage`, default `http://127.0.0.1:8080`,
`/api/storage/v1/data/<cid>/network/stream`), never to a public gateway.

### 12.3 In a browser (once sequencers allow it)

A web page can read the chain directly only if the sequencer's RPC allows
cross-origin requests (CORS: it answers the `OPTIONS` preflight and sends
`Access-Control-Allow-Origin`). The LEZ testnet does not yet. When a sequencer
does, a static page resolves names entirely in the visitor's browser:

- the name is carried after `#` (`https://<site>/#jef`), which browsers
  never send to the server, so the host of the static files cannot see it;
- the page derives the identifier and key (section 3), reads the record and page
  accounts from the sequencer's JSON-RPC itself, and opens them;
- it shows the page in an `<iframe sandbox="allow-scripts allow-popups">` whose
  document carries the policy of 12.2, so the page has an opaque origin and
  loads nothing from the network.

No relay or proxy may stand between the page and the sequencer: one would see
every visitor's address and the record addresses they read, which a dictionary
of names turns back into names (section 1). A site whose sequencer does not
allow cross-origin requests shows no names and points to `names open`.

### 12.4 Model Context Protocol

`mcp/server.js` exposes `resolve_name`, `get_page` and `reverse_lookup` as
read-only tools.

### 12.5 Logos module

A Logos core module named `names`, so that any Basecamp app or module,
including a wallet, resolves and manages names with one call and no knowledge of
this document. It is in `basecamp-module/`. It reads the chain itself, so
reading needs no wallet.

```
module names {
  method recipient(name: tstr) -> tstr
  method resolve(name: tstr) -> tstr
  method page(name: tstr) -> tstr
  method page_view(name: tstr) -> tstr
  method avatar(name: tstr) -> tstr
  method reverse(account: tstr) -> tstr
  method normalize(input: tstr) -> tstr

  method wallet() -> tstr
  method mine() -> tstr
  method keep(name: tstr) -> tstr
  method deposit(name: tstr) -> tstr
  method settings() -> tstr
  method register_name(name: tstr, owner: tstr, private_account: tstr) -> tstr
  method receive_privately(name: tstr, private_account: tstr) -> tstr
  method set_account(name: tstr, account: tstr) -> tstr
  method set_private_keys(name: tstr, nullifier_public_key: tstr, viewing_public_key: tstr) -> tstr
  method clear_addresses(name: tstr) -> tstr
  method set_text(name: tstr, key: tstr, value: tstr) -> tstr
  method set_profile(name: tstr, entries_json: tstr, replace: bool) -> tstr
  method set_page(name: tstr, content_type: tstr, body: tstr) -> tstr
  method transfer(name: tstr, new_owner: tstr) -> tstr
  method release(name: tstr) -> tstr
  method set_primary(account: tstr, name: tstr) -> tstr

  method cli_claim(name: tstr, snapshot: tstr) -> tstr
  method cli_restore_wallet(phrase: tstr) -> tstr
  method cli_mine() -> tstr
  method cli_profile(name: tstr, entries_json: tstr, replace: bool) -> tstr
  method cli_set_page(name: tstr, content_type: tstr, body: tstr) -> tstr
  method cli_set_text(name: tstr, key: tstr, value: tstr) -> tstr
  method job(id: tstr) -> tstr

  method get_config() -> tstr
  method set_registry(program_id: tstr) -> bool
  method set_sequencer(url: tstr) -> bool
  method set_wallet_files(config_path: tstr, storage_path: tstr) -> bool
  method set_cli(path: tstr) -> bool
  method set_cli_wallet(dir: tstr) -> bool

  method zone_list() -> tstr
  method zone_add(name: tstr, sequencer: tstr) -> tstr
  method zone_use(zone: tstr) -> tstr
  method zone_remove(zone: tstr) -> tstr
  method zone_rename(zone: tstr, name: tstr) -> tstr
  method zone_sequencer(zone: tstr, url: tstr, other_chain_ok: bool) -> tstr
}
```

Every method except `normalize` and the six configuration methods (`get_config`
and the `set_*` ones) answers
with JSON text in the envelope Logos modules use:

```json
{ "success": true,  "value": <answer>, "error": null }
{ "success": false, "value": null,     "error": "why" }
```

**Who may call what (module 0.10).** Any app that lists `names` as a dependency
may read: `recipient`, `resolve`, `page`, `page_view`, `page_preview`, `avatar`,
`reverse`, `normalize`, `deposit`, `settings`, `get_config`, `board_feed` (not
`following`), `board_posts_of`, `board_thread` and `spell_check`. Every other
method spends, signs, runs the `names` CLI, changes the module's settings or reads
the person's own state, and answers only the Names app (`names_ui`) and the host
itself (Basecamp, or `logosctl` driving the module). The module learns the caller
from the runtime (`current_caller()`): Basecamp gives each app its own credential,
named after the app. Anyone else gets `success: false` with "only the Names app
can do this", or `false` from a configuration method. An app that wants a person
to change their name (say, add a text entry) sends them to the Names app, where
they confirm it themselves.

`set_sequencer` takes `https://`, or `http://` only to this machine (`localhost`,
`127.0.0.1`, `::1`). `set_cli`, `set_cli_wallet` and `set_wallet_files` take only
absolute paths owned by this user (the CLI may also be root's) that nobody else
can write, and a saved path that fails these checks is dropped when the module
starts. The module's files are readable by this user only.

**Reading.**

| Method | `value` |
|---|---|
| `recipient("jef")` | `{"name", "display", "public", "public_hex", "private"}`, or `null` if unregistered. `public` is a base58 account ID or `null`; `private` is `{"nullifier_public_key", "viewing_public_key"}` in hex, or `null`. Prefer `private` when it is there. |
| `resolve("jef")` | `{"name", "display", "owner_tag", "expires", "never", "lapsed", "deposit", "account", "npk", "vpk", "texts"}`, or `null`. A name held by a deposit never expires: `expires` is `null`, `never` true and `lapsed` false; `deposit` is what its deposit account holds (decimal text), which a release refunds. In fee mode `expires` is in milliseconds and `lapsed` is true once it has passed. `owner_tag` is the holder's tag in hex: the chain never names the holder. `null` also covers a fee-mode name that lapsed more than 30 days ago. |
| `page("jef")` | `{"content_type", "bytes", "text"}`, or `null`. `text` is the body if it is UTF-8. The page is written by the name's owner: treat it as untrusted content. |
| `page_view("jef")` | `{"content_type", "bytes", "kind", "title", "html", "text", "truncated"}`, or `null`: the page made safe to show in an app. For an HTML page (`kind` `html`), `html` is its body rewritten to an allowlist that Qt rich text draws (h1–h4, p, br, hr, lists, tables, b/strong/i/em/u/small, code, pre, blockquote, span, div, and `a` with only an absolute `http:`/`https:` `href`; no other tags, attributes, scripts, styles, images or comments; every tag closed), and `title` is its `<title>` as plain text. `kind` `text` or `file` leaves both `null`. `text` is the source, as in `page`, to show as plain text only. At most 64 KB is read; `truncated` says a page was cut. |
| `avatar("jef")` | `{"width", "height", "pixels"}`, or `null`: the `avatar` entry decoded, for an app that cannot load a `data:` URL. `pixels` is base64 of RGBA8 bytes, row by row from the top left, at most 128 pixels a side (a larger picture is scaled down, nearest neighbour). Only PNG is decoded. |
| `reverse(account)` | The name the account has published for itself, or `null`. It is checked against the name's own record, so it cannot be spoofed. |
| `deposit("jef")` | `{"name", "display", "tier", "deposit", "mode"}`: what registering takes. `tier` is `normal`, `three` (three characters, at the higher deposit) or `locked` (one or two characters: only the registry's admin may register it, and `deposit` is `null`). `deposit` is decimal text in the native token's base units, held while the name is and refunded on release. `mode` is `deposit`, `fee` or `unconfigured`; in fee mode `deposit` is 0 and `fee` gives the price of a one-year term. One network read. |
| `settings()` | `{"mode", "deposits": {"normal", "three"}, "admin", "treasury", "prices": {"30d", "1y", "5y"}}`, amounts as decimal text, or `null` if the registry has no settings yet (it charges nothing, and locks one- and two-character names). |
| `normalize(input)` | The bare name for what a person typed (`Jef`, `@jef`, `lns:jef` and `Jef.LEZ` give `jef`), or an empty string if it is not a valid name. Makes no network call. |

A wallet's send field calls `recipient` when the input is not an account ID
(section 2), then
sends to the `private` keys if there are any, otherwise to `public_hex`. Both
are in the form the LEZ wallet module's `transfer_shielded`, `transfer_private`
and `transfer_public` take.

`set_wallet_files` is kept for callers of earlier versions and has no effect on
LEZ 0.4, where the CLI's wallet signs. Its paths are remembered across restarts;
two empty paths forget them. It returns false and changes nothing if a file does
not exist.
`set_registry` and `set_sequencer` are also remembered across restarts, and
return false and change nothing for a value that is not an account ID or an
http(s) URL. `get_config` returns the sequencer URL, registry program ID and
wallet files in use, and `cli` and `cli_wallet` (below) as they will be used,
defaults filled in (`cli` is `null` if no CLI is found).

**Zones (module 0.15.3 on, Names app only).** The wallet can hold up to 16 LEZ
zones. A zone is one chain, known by its channel (`getChannelId`, 64 hex), with
one sequencer URL in use. The first zone is `home`: the registry is read there
whichever zone is in use, and a method that registers or changes a name answers
`success: false` while another zone is in use. An added zone's id is its
channel, and it has a CLI wallet folder of its own
(`<config dir>/zones/<channel>/wallet`, made with `cli_create_wallet` while
that zone is in use, with its own recovery phrase). One zone is in use at a
time, and `sequencer`, `cli_wallet` and `token_program` in `get_config` are
that zone's. `get_config` also has `names_sequencer` (home's, where names are
read) and `zone`: `{"id", "name", "channel", "home"}` (`name` only for the
Names app).

| Method | `value` |
|---|---|
| `zone_list()` | `{"zones": [{"id", "name", "channel", "sequencer", "home", "current", "wallet_dir", "has_wallet", "token_program"}], "current", "max"}` |
| `zone_add(name, sequencer)` | as `zone_list`, with `added`, the new zone's id. The sequencer is asked its channel. Refused if it doesn't answer, serves a zone already here, or home's own channel isn't known yet. Not in use until `zone_use` |
| `zone_use(zone)` | as `zone_list`. Remembered across restarts. Refused while a wallet job runs |
| `zone_remove(zone)` | as `zone_list`, with `removed`: `{"name", "channel", "wallet_dir"}`. Refused for home and for the zone in use. The wallet folder stays on disk, and adding the zone again uses it |
| `zone_rename(zone, name)` | as `zone_list` |
| `zone_sequencer(zone, url, other_chain_ok)` | as `zone_list`, with `changed: true` and `channel`, when the sequencer at `url` names the zone's own channel: the wallet, accounts and history stay as they are. One that names another chain, or doesn't answer while the zone's channel is known, is refused and nothing changes. Home with no wallet yet takes whatever chain the sequencer serves. For home with a wallet and a chain no zone here has, the value is `{"changed": false, "other_chain": true, "channel", "why"}`, and the same call with `other_chain_ok` true makes that chain home |

`set_sequencer(url)` changes the sequencer of the zone in use by the same
rules, and returns false where `zone_sequencer` would refuse. History entries
made on an added zone carry `zone` (its channel); `activity` lists an account's
LEZ entries for the zone in use only, and adds `zone_name` when more than one
zone is set up (`null` for a zone since removed). The zones are saved in
`config.json` (`zones`, `zone`); the flat `sequencer`, `registry` and
`cli_wallet` fields stay home's, so an earlier version reads the file as
before.

**Changing.** The module holds no keys. It builds the instruction with the actors
and seeds of section 8.3, checks it against the chain, and hands it to the `names`
CLI, which runs it first, sizes its gas, signs it, sends it and confirms it applied.
It does not use the LEZ wallet module (`lez_core`), whose
`send_generic_public_transaction` takes only account IDs, so it can't carry the
evidence that lets a transaction create a registry account. The CLI's wallet must
hold the account that signs, which also pays the deposit or fee: the `owner`
passed to `register_name`, the `account` passed to `set_primary`, and the name's
owner for everything else.

| Method | `value` |
|---|---|
| `wallet()` | `{"accounts": [{"account", "balance", "funded", "name"}], "private_accounts": ["account"]}`: the open wallet's public accounts, funded ones first, and its private accounts. `balance` is decimal text; `name` is the name the account has published, or `null`. Fails if the LEZ wallet is not installed or not open. |
| `mine()` | `{"names": [{"name", "display", "owner", "expires", "never", "lapsed"}], "pending": [{"name", "display", "owner", "stage", "ready_at", "tx"}]}`: the names this device remembers that the open wallet holds (`owner` is the wallet account that holds the name), and the registrations under way. A pending `stage` is `committed` (call `register_name` again from `ready_at`, in milliseconds) or `revealed` (sent; it shows in `names` once it lands). |
| `keep("jef")` | The bare name: remembered on this device if the open wallet holds it, so `mine` keeps returning it. Fails for a name the wallet does not hold. |
| `set_profile(name, entries_json, replace)` | Writes many text entries in one transaction, as the CLI's `names profile` does. `entries_json` is a JSON object of key to text; an empty value (or null) removes that key. Card keys: `display`, `bio`, `avatar` (a `data:image/...` URL), `theme` (`light`, `dark` or `auto`), `color` (`#rrggbb`), `font` (`sans`, `serif`, `mono` or `rounded`) and `cid` (a Logos Storage content ID); any other key of 1-32 characters of a-z, 0-9, `-`, `_` or `.` works too. With `replace`, every existing entry is dropped first; the account and payment keys stay either way. At most 16 entries and 12 KiB of sealed profile. |
| `transfer(name, new_owner)` | Hands the name to `new_owner` (base58); only a tag of it reaches the chain. The addresses, entries and page the current owner set are emptied. The deposit stays with the name, for whoever releases it. |
| `release(name)` | Gives the name up: its record and page are emptied, anyone may register it again, and the deposit comes back to the holder. Also has `refund`, the deposit account's whole balance (decimal text). |
| `set_primary(account, name)` | Publishes the name as what `account` (in the open wallet) is shown as; an empty name withdraws it. The one change that puts a name on the chain in the clear. |
| every change | `{"name", "signer", "tx"}`: the transaction was sent. |

`mine` is this device's memory, not the chain's: the module remembers each name
it registers and each name passed to `keep`, and returns those the open wallet
still holds. A name registered elsewhere appears once it is looked up and kept.

**Registering** is two steps, so that nobody watching pending transactions can
take the name first. `register_name(name, owner, private_account)` registers to
`owner` (base58), a public account in the open wallet, which pays the deposit
(see `deposit`). The first call sends a commitment (`CommitPublic`, since the
owner is public), which hides the name, and answers `stage: "committed"` with
`ready_at` (milliseconds, chain time, about 5 minutes on). Calling
`register_name` again from then on sends the reveal that
claims the name (`stage: "revealed"`), and once that has landed it answers
`stage: "registered"` without sending anything. A call before `ready_at` sends
nothing. The commitment is kept on this device and stays usable for 24 hours.
The value also has `deposit` (or `fee`) and `tier`; `tx` is `null` when nothing
was sent.

`private_account` makes the name payable privately from the start: one of the
wallet's private accounts in base58, `auto` for its first one (made if it has
none), or empty to set nothing. The reveal uses it; given at commit time it is
remembered for it. `receive_privately(name, private_account)` publishes the
receiving keys of that account (`auto` allowed) and removes any public account
from the name. `set_account` points the name at a public account (base58), which
anyone who resolves the name then sees, with its balance and history.
`set_private_keys` publishes a 32-byte nullifier public key and a 1184-byte
viewing public key, both in hex. `clear_addresses` removes the public account
and the private keys. `set_text` sets one entry; an empty value removes it.
`set_page` publishes `body` as the page; an empty body removes it.

A change that the chain would refuse is answered with an error and nothing is
sent: the name is taken, the wallet does not hold the owner, the account has no
funds, a key or value is out of range. A change that is sent can still be
refused, so the caller confirms it by calling `resolve` (or `page`, or
`reverse`) until it shows, which normally takes one block. Send one change per
account at a time.

**Private changes through the `names` CLI.** A name held by a private account has
its changes proven on the holder's machine, which the
`names` CLI (`cli/`) does with the keys in its own wallet directory. For such
a name the module runs the CLI as a separate process, never through a shell:
each argument is one argv entry, options as `--key=value` and the name and
other positionals after `--`, so a value with quotes, newlines or a leading `-`
arrives verbatim. The name is checked as everywhere else first. The CLI is
given the module's registry and sequencer (`--program`, `--rpc`) and
`LEE_WALLET_HOME_DIR`. `set_cli(path)` names the program (an absolute path to
an executable; empty for the default, `~/.local/bin/names`, then the first
`names` on `PATH`) and `set_cli_wallet(dir)` its wallet directory (an existing
absolute directory; empty for the default, `~/.lee/wallet`); both are
remembered across restarts and return false and change nothing otherwise.
While the wallet directory holds no wallet (`storage.json`), the module does
not run the CLI at all, since the CLI would make a wallet there: `cli_mine`
answers `[]` and the changes fail.

| Method | `value` |
|---|---|
| `cli_mine()` | `[{"name", "display", "signer": "cli", "state", "lapsed"}]`: the names `names mine` lists as held (`state` is its text, such as `held by a deposit (no expiry)`). Waits at most 15 seconds. |
| `cli_profile(name, entries_json, replace)` | Starts `names profile`. `entries_json` is as for `set_profile`; `display`, `bio`, `theme`, `color`, `font` and `cid` go to their own options, other keys to `--set`, an empty value to `--clear`. `avatar` is passed only as the full path of a PNG file on this machine; any other avatar value is left as it is (with `replace`, a `data:image/` URL is kept) and listed in `skipped`. |
| `cli_set_page(name, content_type, body)` | Starts `names set-page` with the body in a file in the jobs directory (removed once the job ends); an empty body starts `names clear-page`. |
| `cli_set_text(name, key, value)` | Starts `names set-text`; an empty value removes the entry. |
| `job(id)` | `{"id", "name", "kind", "state", "started", "finished", "exit", "log_tail"}`: `state` is `running`, `done` (the CLI exited 0) or `failed`; `log_tail` is the end of the CLI's output, whose last line says why. A job left `running` by a module that stopped is `failed` once its process is gone. |

A change through the CLI takes minutes, longer than a module call may wait, so
each of the three starts the CLI in the background and answers at once with
`{"id", "name", "kind", "state": "running", "started"}`; the caller polls `job`
and then reads the name back with `resolve` or `page`. The CLI's output goes to
`~/.config/logos-names/jobs/<id>.log`. At most one job runs per name; a job is
stopped after 45 minutes, and finished jobs are forgotten after a week.

## 13. Versioning

The `version` byte in each structure and the `v5` in each derivation string
identify this version. A future version uses new strings, so its identifiers
and accounts never collide with this one's, and a client can support both.

Record version 6 and the LEZ 0.4 transaction format kept every `v5` string so a
name keeps its base identifier and key across chains for `Claim` (section 8.4).
Version 7 keeps the `v5` Argon2id derivation and `v5`/`v6` strings unchanged and
adds `v7` domain strings for length-tier slot identifiers (`v7/tier/`), subname
accounts (`v7/subname/`, `v7/subpage/`), subname purchase commitments
(`v7/sub-commitment`), and hold generation tokens (`v7/gen/*`).
Version 8 keeps all `v5`/`v6`/`v7` strings unchanged and adds `v8` domain
strings for tied top-level name NFT token IDs (`v8/nft-token/`), marketplace
directory buckets (`v8/market/`), and the sites directory (`v8/sites-meta`,
`v8/sites/`).
