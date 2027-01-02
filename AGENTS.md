# AGENTS.md: logos-names

Latest version: https://github.com/jefdiesel/logos-names

## Networks and LEZ versions: one place

Every chain and every LEZ version is named in `networks/` and nowhere else. A new chain or a
new LEZ release is a settings change there, not a code change.

| File | What it holds |
|---|---|
| `networks/lez-versions.json` | The LEZ version table. One entry per release: its git `tag` and `commit`, whether signatures cover the zone (`signs_zone`), the RPC method that names the zone (`zone_rpc`), and every domain prefix we write by hand. `build` is the version the Rust crates are built against. |
| `networks/index.json` | The profile names and the `default` one. |
| `networks/<name>.json` | A network profile: `name`, `lez_version` (empty = not published; asked of the sequencer), `rpc`, `channel_id`, `zone_id` (empty = not pinned), `programs` (`registry`, `nft`, `board`, `token`, `lez_chunk`, `nft_collections`, `retired_registries`), and for the web app `web` (`rpc`, `label`, `note`, `faucet`). `lez_chunk` is a list: ChunkTech files are written to the first program and read from any. `nft_collections` is a list: the NFT programs Collectibles lists from the start on this network. |

Committed `build` on this branch (`wallet-019`, merged from `lns-041-v041`): **0.4.1**, the version the pinned image ids
in `deploy/expected-image-ids.txt` were built with (branch `lns-041-netcfg` keeps the 0.4.0
build and pins). The official testnet (`https://testnet.lez.logos.co`) runs v0.4.1: it answers
`getZoneId`.

Profiles today: `lez-testnet` (default; the official chain: LEZ 0.4.1, channel `0404…04` and
zone `52a0e231…1bcb` read from it on 2026-12-01; registry v8 `7UDc3BkL…TB3U` and lez_nft v3
`7vU4ESwY…x3po`, deployed 2026-12-02; no board there yet; `programs.token` is the network's
canonical token program `DtFUN7jo…8BzD`, the one whose accounts the module's `propose_call` reaches
since Names 0.21 (`call_reaches_tokens`); it is also the default token program for Assets on the
profile's own chain in the home zone (never saved; the person's setting wins), the CLI reads it with
the `canonical` token codec; since 0.21.1 the LEZ 0.4 Assets card shows each public account's
canonical holding by token name from `bridge_net_balances` (`bridge_net::read_with`, the account's
own actor state under the program: one `Holding`, tag 1, 49 bytes; no PDA), apart from the bridged
tokens, and the wallet's private accounts after the public ones (LEZ from `cli_accounts`, tokens from
`cli_token_holdings`), and it is never a program call's or relayed call's root except the
checked holding set-up; since 0.21.2 Assets has "Add a token" (paste a token address; module
`token_info`, `token_slots`, `add_token`, `token_new_account`, `tokens_added`, `forget_token`, feature
`add_token`, profile chain and home zone only; docs/wallet/PROVIDER-SDK.md, "Methods for the Names
app"): the wallet's own set-up and new-account funding go through the normal approval sheet as
requests of `names_ui` with `own` and one pinned `account`; added tokens are kept in
`<config>/tokens-added.json` per token program, sequencer and wallet folder; a LEZ 0.4 reset is
said only when two balance reads in a row agree and the height fell more than 32 blocks
(`bridge_net::RESET_MARGIN_BLOCKS`); the 0.3-era registry `38jEf…h2gq` is
in `retired_registries`), `names-test`, `local` (rehearsal chain, 127.0.0.1:3940).
Module and app 0.16.0 were the first build on this registry; Names 0.19.0 (branch `wallet-019`: the
0.18.x wallet merged with this port) is the first release of the full wallet on it.

Old names reach a new registry for free through `Claim` (snapshot root in settings); only
new registrations pay. Every name is ported from version to version until launch; a name not
ported into one version is not ported into the next.

### Who reads them

- **names CLI** (`cli/src/network.rs`): `--network <name|file.json>` or `LOGOS_NAMES_NETWORK`;
  a name is read from `~/.config/logos-names/networks/<name>.json` first (no rebuild), else
  the built-in copy. `--rpc`/`LOGOS_NAMES_RPC` and `--program`/`LOGOS_NAMES_PROGRAM` still win
  for one command; `LOGOS_NAMES_ZONE_ID` pins a zone for any sequencer, while a profile's
  `zone_id` holds only for the profile's own `rpc` (an added zone's sequencer, given with
  `--rpc`, may be another chain). Known limit: with `--program` and no `--rpc` the wallet's own
  config picks the sequencer and no pin is checked. A profile naming another LEZ version than
  the build is refused.
- **Basecamp module** (`basecamp-module/rust-lib/src/profile.rs`; `network.rs` there is the
  person's custom network, Settings → Network): `rust-lib/network.json` is a copy of the default
  profile (the module build sees only its folder); `~/.config/logos-names/networks/<name>.json`
  replaces it. Saved settings still win, except what 0.17-0.18 had built in for our rc3 chain
  (sequencer, registry 6Yxj…, its home channel, the bundled rc3 tool), dropped once on upgrade
  (`without_old_lez04_defaults`). The module runs only a CLI whose `--version` says
  `(LEZ v<profile lez_version>)`; the CLI's version line takes the tag from the version table.
  Its LEZ v0.4.1 wallet lives in `<config>/lez-0.4.1/wallet` (an rc3 wallet doesn't open on
  v0.4.1); the rc3 one stays in `<config>/lez-0.4/wallet` for "Move my names to the LEZ testnet"
  (`handover_names|send|status`): the app ships the 0.18 rc3 tool as `qml/bundled/names-rc3`, which
  sets the text `handover` = the new account on the old rc3 name; the operator's watcher transfers.
- **Web app** (`gateway/public/app/networks.json`, generated): the chain choices, registry,
  board and faucet. Edit it on the server to change chains; no rebuild. The signer page takes
  `lezVersion`/`zoneId` in its request.
- **Deploy kit** (`deploy/params.toml` `[network]`: `rpc_url`, `expected_channel_id`,
  `lez_version`, `expected_zone_id`): `deploy.sh` checks the chain (`lib.py network-check`) and
  writes `deploy/state/network.json` (a profile of the deployed chain) after the deploy.

### The zone rule (LEZ v0.4.1 on, PR #1168)

Every signature covers the zone. The zone is the profile's `zone_id` if pinned, else the
sequencer's `getZoneId`. Pinned and served both present and different: refused with a plain
error, nothing signed or sent. Same rule in Rust (`network::choose_zone`), JavaScript
(`lez-tx.js` `chooseZone`/`signingNetwork`) and Python (`deploy/lib.py choose_zone`).
A profile with an empty `lez_version`: the web signer and the deploy kit ask the sequencer
(it answers `getZoneId` = the table's newest zone-signing version; "method not found" = the
newest without); the CLI uses its build version.

### Commands

```
node scripts/networks.mjs check
```
Fails on anything out of step: profile fields, every `logos-execution-zone.git` tag in a
Cargo.toml against the table's `build` (the wallet-e2e workflow pins its own sequencer tag and lez-nft commit), the generated
`networks.json`, the module's `network.json`, the two signer bundle copies. Also run by
`deploy/test-dry-run.sh`.

```
node scripts/networks.mjs write
```
Regenerates those copies from `networks/`.

```
node scripts/networks.mjs use 0.4.1
```
Builds against another LEZ version from now on: sets `build`, rewrites every tag. Then: `cargo
update -w` in the root, `wallet-tokens`, `tools/engine-test`, `gateway/app-src/vectors` (the
last two need `../lez-nft` on the same LEZ tag), rebuild the `lez-tx.js` bundle, and re-pin
`deploy/expected-image-ids.txt`.

### Adding a LEZ version

1. Diff the release's domain prefixes against the last one (grep `b"/LEE/` and `b"/LEZ/`) and
   the signing code (`transaction_message.rs`, `message.rs`, `witness_set.rs`).
2. Add one entry to `networks/lez-versions.json`.
3. If the signing rule itself changed (not only a prefix), teach `hashWithKeys` in
   `gateway/app-src/lez-tx.js` and add the `cfg` in the Rust crates (`build.rs` sets
   `cfg(lez_signs_zone)` from the table's `build`).
4. `node scripts/networks.mjs use <version>`, re-resolve the lockfiles, `cargo check`.
5. Generate `gateway/app-src/vectors/vectors-<version>.json` with that build
   (`cargo run --release -- gen`), rebuild the bundle, run the JS tests: they check every
   version of the table against its own vectors.
6. Rebuild the guests reproducibly and re-pin the image ids (RUNBOOK section 1): every LEZ tag
   changes them, even with our code unchanged.

## ChunkTech files (lez-chunk, format v1 and v2)

- Core: `lez_chunk_core/` (Names' copy of the ChunkTech core, from zone-study/chunk-v2): manifest v1
  and v2, zstd (`encoding` 1) behind the host-only `zstd` feature, which only `cli` turns on. No
  RISC Zero guest may depend on zstd: `cargo tree -e normal -i zstd --workspace` must list only
  `lez_chunk_core` ← `names_cli`.
- Programs: `programs.lez_chunk` in `networks/<name>.json` (testnet: v2 `Gh1q…CRVb` first, v1
  `G6P3…mCHE` second). `LEZ_CHUNK_PROGRAM` replaces the whole list with one program. A profile
  that still has one string reads as a list of one.
- `names chunk put` compresses with zstd when that saves at least 5% (`--compress auto|on|off`),
  writes manifest v1 for a raw file in pieces of at most 64 KiB and v2 otherwise, pre-flights the
  manifest, and prints the fee for both forms (`--dry-run`). Its resume state names the program.
  `names chunk get/verify` read v1 and v2. `names chunk plan [--extra-bytes N]… -- FILE…` plans
  several files at once (a folder) from the fee state alone: no key, no simulation.
- Fees (0.20.5, `cli/src/chunk.rs` `plan_fees`): `about` = expected cycles (the v2 program's,
  fitted to testnet receipts: a piece 5,050 + 1.525 a byte, a manifest 7,900 + 400 a piece; or
  piece 0 simulated when `r0vm` runs) and billed bytes (message + 440), at the base fees the
  upload's own blocks lead to. `at_most` = every transaction's whole gas limit (the limits are
  still made from the v1 program's cycles when `r0vm` can't run) with both base fees climbing
  12.5% a block from the next block's ceiling, each capped at its declared `max_fee`. Keep the
  two apart: gas limits and the pre-send balance check stay on the limit figures. A profile
  writing to the v1 program shows a low `about`.
- The module's `propose_store_file` shows the CLI's plan (`names chunk put --dry-run --json`) and
  `propose_store_folder` the folder's (`names chunk plan --json`): stored pieces, `fee_note`
  ("about X LEZ, at most Y LEZ"), `compress_note`; without a plan a rough guess, said so. Names'
  sheet has facts for both kinds. ChunkTech pays from the saved main public account, else the
  wallet's only public one (`cli::paying_public`, for a wallet whose `names.json` has `"public": null`).

- Size limits (0.21.17, `provider_chunk.rs`): 128 MiB a file and 128 MiB a folder in all, as
  the gateway and LNS Browser 0.5.10 read. The names tool holds a file, its pieces and its zstd
  form in memory while it stores it (about 400 MB at the limit).

## ChunkTech pays through any LEZ wallet (app 0.5.0; branch chunktech-lezwallet, NOT released)

- ChunkTech asks Basecamp for `lez.transactions.send` (LEZ-INTENT-SPEC v1; Names Wallet 0.24.0
  provides it): `apps/chunktech/qml/logic.mjs` `intentPlan` / `intentParams` / `answeredTxs` /
  `namesStatus`, Main.qml `startIntentStore`. A file of up to 3 pieces and a manifest is one request; a
  bigger one goes to Names Wallet's `propose_calls` when it is installed, else several requests.
  Folders and LNS names stay on Names Wallet. chunktech_core stays 0.1.0.
- Render check: rsync `apps/chunktech/qml/` to the Mini's
  `/Volumes/exos162/logos/chunktech-lezwallet/render/qml/`, then
  `ssh minim4 'bash /Volumes/exos162/logos/chunktech-lezwallet/render/render.sh'` (7 scenarios).

## One account's transactions at a time (0.21.16)

- `cli/src/turn.rs`: an account's *turn* is a flock on `names-turns/<account>.lock` beside the
  wallet's storage. A Send (`wallet auth-transfer send --from=Public/…`, `pay --from`) and a
  registration's commit and reveal take it (`How::Now`: an ask `<account>.want-<pid>`, then the
  lock). `chunk put` takes it per batch (`How::Polite`: paused while anyone asks or holds it, said
  every minute as JSON `paused`/`resumed`). Its `start` event says `"turns": true`.
- Module (`cli.rs` `Jobs`): an upload's job records its paying `account`. `prepare_paid_by` lets a
  public Send start beside an upload from another account, or from the same one when the upload
  takes turns (`takes_turns`, read from the log's head). A running job's `note` says it waits.
- `names register --commit-only` commits and stops, printing `reveal-ready-at <ms>`; `register
  --wait` resumes the kept commitment and reveals. ChunkTech's `point_name` runs them as two jobs
  (`point_name_commit`, then `point_name_register` from phase `reveal_wait`), with no job between.
- An upload's log silent for 5 minutes (`cli::STALL_LIMIT`) is stopped; a Send, commit or reveal
  never is. Upload progress is kept per file (`Jobs::upload_state`), so storing it again carries on.

## What Names sends on its own (0.21.18)

- Messages (`msg.rs`): `Messenger::pump` asks `delivery_module` nothing (no probe, node, start or
  inbox topic) until `transport_wanted`: set by opening or using Messages (`conversations`,
  `read`, `start_chat`, `send`, `retry`, `msg_turn_on`), or when `status` sees the main name's
  `msg` entry is this device's. That last one is kept as `messages_on` in the encrypted store, so
  the next launch joins at once; the entry naming another device clears it. Never off again in a
  session. Nearby phones (off by default) also starts that node, with messages off too; it asks for no messaging pass.
- `msg_status` (asked every 15 s by the app for the unread count) reads the main name's holder and
  `msg` entry on `SlowReads`: the first ask, Messages opened (`msg_conversations` after a 20 s
  gap), the person's own change (their keys forgotten, as before), else every 5 min plus 0-3 min of
  jitter drawn once per read (`main_reread_after`); a failed read again within a minute.
  `READ_FRESH` (30 s) is unchanged for everything else.
- App: a wallet that answered "no funds" is asked again every 3-5 min (`Logic.walletRecheckMs`),
  not every 6 s; a balance read that shows funds asks it at once.
- Public accounts are never read together (0.21.18). The names tool's `balance --no-public` and
  `module account-list --no-public-balances` read no public account (sync, `getBlockRange`,
  `getPublications` and the fee state send no account id). The module runs them on the bundled
  tool (`public_setup`); a tool that refuses the flag is remembered (`cli::NO_SPLIT`) and read the
  old way. `balance_book.rs` keeps each public account's last read (`balances-known.json`, 600)
  and plans its reads: one at a time, a 4-10 s gap, first reads spread over 90 s, then every
  5-10 min; accounts of moving entries and followed bridges every 20-40 s; the person's own send
  and a settled entry's accounts within 5 s (`read_soon`). `lez_account_tick` (on each
  `cli_balance`; the app asks quietly every 10 s) starts at most one read, notes its History work
  on the call thread, and drops a read begun before a send (`cli::balance_gen`). Book values are
  shown (`from_book`), never noted. "Is this one of mine" reads the local list (`holds_public`).

## Messaging pass: RLN on (0.21.19)

- `msg.rs` `DELIVERY_NODE_CFG`: preset `logos.test`, `mix:false`, shard 7, explicit `entryNodes`. RLN on:
  every message carries a proof; sending needs an RLN membership ("messaging pass") on the relay
  registry `logos:testnet:e7224061…8071c834`.
- `rln.rs` (pumped from `Messenger::pump` once the node is Ready, one ask per tick): reads
  `delivery_module.rlnState` and `rln_module.get_membership_state`. Public allocators first (the
  node's own provisioning, `peer-any`); after 4 min stalled, `awaiting_funding`/`refused`, or a
  failed membership, it asks OUR allocator: `rln_module.register_membership` delegated, auth type
  `lez-lns-holder`, `auth_provider` `names`, `auth_args {name, device}`; device 1 after "credential
  already used" on 0. `msg_status.rln` = `{state: off|checking|active|in_progress|needs_funds|refused, text, …}`;
  `msg_rln_retry` forgets a refusal and looks again.
- `produce_auth` (module): callers other than `membership_allocation_client_module` (and the host)
  refused; signs only while `rln.rs` has a request armed (4 min, 6 signatures), by running
  `names rln-auth <name> --action <hex> --device N` (names tool, `cli/src/rln_auth.rs`; digest and
  payload must match the allocator's verifier `lns_holder`).
- Our allocator: Mac mini, LaunchAgent `local.lns-rln-allocator` (logosctl session
  `/Volumes/exos162/logos/rln/alloc-session`, kit `allocator.sh`). `rln::OUR_ALLOCATOR_ADDR` is empty
  (no public TCP address yet), so the fallback runs only with `NAMES_RLN_ALLOCATOR=<peer>@<multiaddr>`.
- `Messenger::pump_sends` holds queued sends while RLN is on and the pass isn't usable (`holds_sends`).
- `rln::plain_send_error` turns RLN send failures into plain words.

## "Check the wallet again" on the register page (branch names-remote, NOT released)

- `wallet` answers from the balance book, up to 10 minutes old. `wallet_check("true")` then `wallet_check("")` until
  `reading` is false has the main public account read now, alone, through the book's `soon` path; then ask `wallet`.
  Only on the person's click. Never read all the accounts together for this.

## Registering: the list first, and "nothing was sent" (branch names-remote, NOT released)

- `register_ready(name)` until `ready`, then `register_with_term`: the first one on a computer downloads the locked-name
  list (61 MB), on a thread of its own.
- A `Registry`'s reads share one deadline from when it was made: call `renew()` after a slow step that isn't a read
  (a run of the names tool, the list), or the next read fails unasked with "didn't answer".
- `register_step` adds "; nothing was sent" to any failure before the names tool was asked to send
  (`send_begun`). The app follows a step 1 as maybe sent only without those words.

## Activity: every paid change has a row

- A method that starts a job which pays a fee calls `log_started(&out, row)` with its answer: the row settles with the
  job's fee and hash. Turning on messages had none until this branch. The board, `make_public`/`make_anon`, the names
  tool's own registration (`cli_register*`) and `cli_claim` still have none.

## Names Remote v1: a phone paired by QR code (branch names-remote, NOT released)

- The contract is `docs/remote/REMOTE-V1.md`; the phone app implements it too. Change the spec first, then
  both halves. `basecamp-module/rust-lib/testdata/remote_vectors.json` pins the crypto byte for byte.
- `remote_crypto.rs`: frames, link key, six digits. `remote.rs`: offers, phones, permissions, limits, the
  request-id ledger; no network in it, the wallet is reached only through `trait Desk` (implemented by `Names`).
- A phone can do three things: `accounts`, `send`, `status`. `send` goes into the ordinary approval queue as app
  `phone:<16 hex>` through `file_transfer`. No Basecamp app can have that name (`provider::app_name` refuses the
  colon), and it is never in the grants list. A new check on "which app asked" must also handle a phone
  (`remote::is_phone`, `Logic.isPhoneApp`).
- Frames (first byte 0x10) are taken out in `msg.rs` `ingest_received` before any chat code, and read only on the
  call thread (`remote_tick`, from `remote_status`, `pending_requests` and `msg_status`). So a phone is answered only
  while Names is running those polls. Outgoing frames share the messages' send pump.
- A request's id is saved (`wallet-remote.json`, 0600, encrypted) before the payment is queued. Never swap the two:
  that order is what stops a payment being queued twice.
- A refused `send` is saved too (`refusals`, apart from the payments' ledger) until its `exp` + 2 minutes, and the same id
  gets the same refusal, also after a restart. At most 120 a phone; when full, or when it can't be saved, the phone gets
  no answer: never tell a refusal that isn't kept.
- `failed` tells the phone's person they may pay again, so it needs proof: `cli::never_sent` (the job's whole log ends
  in one of a short list of the names CLI's own refusals before sending) or the chain says reverted (`tx_seen`). Every
  other end is `unknown`, and becomes `done` when the chain shows it. If you change the words of a refusal in
  `cli/src/main.rs` `pay` or `send_shortfall`, change `never_sent` too; missing one is safe, a wrong one isn't.
- Pairing: the code needs the nonce in `pair.check`, made only after the phone's key is fixed. The same `pair.request`
  again gets the same `pair.check`; nothing else does.
- `msg.rs` keeps an arriving frame only if it opens with a key in use (`Messenger::set_remote_keys`, told after every
  `with_remote`). A new key a phone may seal with must be added to `remote::Remote::keys`.
- At most 120 answers an hour to one phone, then silence. A full outgoing queue drops from whoever has the most waiting.
- The request sheet's Approve (apps too) is dim for a request's first second (`appSettling`). `render.py` sets that to
  0 except in scenarios ending in `-settling`.
- Tests: `cargo test --lib remote` in `basecamp-module/rust-lib`; `node basecamp/logic.test.mjs`; renders
  `phone-*` and `approve-phone*` in `basecamp/tools/render.py`.

## 0.26.15 (branch names-helpers, with module 0.26.13 and a new names tool)

- **A changed tool needs a higher version** (`cli/Cargo.toml` and its entry in `Cargo.lock`): `install_bundled_tool` keeps the installed one when the numbers are equal. Left at 0.26.4, an updated wallet kept the old tool, found on the Mini on 2 January. The tool's number is its own: this release has tool 0.26.16, app 0.26.15, module 0.26.13.
- **Runs end with their Basecamp.** `Setup::command` puts the module's process id in `LOGOS_NAMES_PARENT`; jobs have it removed. The tool takes it out of its environment at start and looks every 250 ms (`cli/src/parent.rs`): with the module's process gone, a run that only reads ends at once and any other carries on to its end, its output going nowhere. The output of those other runs goes through the tool's own pipe (`parent::relay`), so a line printed after the module's end and before the watch sees it can't end a send; the wallet library prints too, so never rely on our own `println!` only. `only_reads` names every command without a wildcard: put a new one on a side, `false` when unsure. Before this, a `balance` left by a killed Basecamp kept `names-wallet.lock` for its whole catch-up.
- `module send` holds `names-turns/<account>.sending` until its change is submitted (`turn::submitting`), so a restarted Names never sends from an account while a left run still does. Not the account's turn: an approved batch holds that around each send.
- A read that catches up goes through `Client::catch_up` and is listed in `catch_up_turn`, which takes the wallet's lock before the wallet is opened: side by side reads of a wallet days behind then do the work once. A bare `sync_to_latest_block` writes back the copy it loaded, over an account imported meanwhile. `storage.json.<random>.tmp` is a save that was ended half way; old ones are removed there.
- **Far behind.** A week away is about 8,600 blocks and 5 minutes, nearly all of it waiting for the line, so `catch_up` asks for the next blocks ahead (`Rpc::read_ahead`): at most four requests at once, through the same pacer (4 a second), 20 blocks each or fewer (halved on too big, and the smaller size kept), and none ahead any more in that run once the sequencer says 429 or fails. Every block read is saved, so a catch-up cut off goes on from there. It writes `names-catchup.json` beside the wallet (`{from, at, to}`); the module gives it as `cli_status.catching_up` while it is under 45 s old, and the app shows `Logic.catchingUpLine` on the Wallet page and on a private call's sheet. A private call's check that runs out of time during a catch-up goes on in a new run.
- **A call for an app goes out once.** The tool goes on without Basecamp, so a request is saved as `sent` (and a History line made) before the send. `module send` leaves a note in the change's `sent_file` (`<batches>/<request>[.<index>].sent`): `trying <hash>` before the send, `<hash>` once taken, `none` when it was not sent or refused. After a restart a call without an answer is followed by that note; with none after 4 minutes it says "may have gone through", and the tool sends nothing once Basecamp has been gone and 3 minutes have passed. Never set such a call back to `pending`.
- A request is kept a day from its END (`decided`, `finished` or `settled`, whichever is last): Basecamp may be opened again only days later, and how it ended must still be there to read. One under way is never cleared, by age or by number. A `trying` hash is looked for 30 minutes from the first look (`looked_for_since`), not from the approval.
- A lost answer (`cli::reply_lost`, `send_reply_lost`) is never "didn't go through". With a `trying` hash the call stays `sent` and is followed (`answer_lost`). Apps get `outcome` on a `failed` request (`provider::failed_outcome`, from the words: keep "may have gone through" in them).
- `cli_probes` isn't asked again at every save of the wallet (`probes_kept`): a catch-up saves at each block, so no answer ever came and Names said "still reading what the names CLI can do".
- Logos's own `logos_host` ends about a second after its Basecamp is gone (it watches its parent), without any clean-up in the module.

## 0.26.14 (branch names-02614, with module 0.26.12)

- **Two kinds of step 1.** The program takes a `CommitPublic` and its reveal only in a block dated within 1 minute of the time claimed, a `Commit` and its reveal within 10 (and the reveal 15 minutes later instead of 5). A call outside its window reverts and is charged. So `registry::claim_from` lets the quick kind go only while the last block is under 40 s old. Never raise that: the next block must be the one that fits, and the testnet pauses 2 to 6 minutes often (41 of 320 gaps on 1 January 2027). When the last block is 90 s old or more (`server_is_late`), step 1 is a `Commit`, and both steps go while it is under 3 minutes old. `Commitment.public` is the kind, not who holds the name: the holder is a public account either way.
- The module says "server is behind" in its busy answer; the app knows it by `Logic.serverBehind`. `wait_minutes` (5 or 15) comes with the answer to step 1 and with each registration under way.
- `register_begun` (app_setting) is the registration pressed and not answered. Still there after a reopening, with the name neither held nor under way, it wasn't sent: said once.
- "Create my wallet" and "Restore my wallet" ask again for 30 seconds while the module still reads its own tool (`Logic.stillStarting`). Nothing was made then, so asking again is safe; no answer at all is never asked again.

## 0.26.13 (branch names-02610, with module 0.26.11)

- No main name isn't no name. The main name is this computer's setting; a held name can lack it after a restore, or when Names closed between the two steps of a registration. Words for it come from `Logic.ownNameLine` and `Logic.msgHeaderSummary` (`heldNames` null = not read yet). A list read and empty is "No name on this computer yet", in the side bar too (there on two lines), never "No name yet". Never tell someone to get a name unless the list was read and is empty, and then also say how to add one they have: after a restore from the phrase the module finds only ported names and names in this computer's history.
- `msg_wanted` (app_setting, a file) keeps the register box's "Turn on messages" until it is done or declined. In the window that registered, it goes out by itself as before; after a reopening only `UnfinishedMessages` offers it. It is a paid change: never send it without the press.
- "Make main" writes no main-name record on the chain (`SetPrimary` is never sent by the app): `reverse` can't tell a restored wallet its name. Idea for later, not planned: let "Make main" write it. Price: one more paid change, and it ties name and account together in public; whether an ordinary account can carry the record is untested.
- Module 0.26.11: a private call's sheet has `fee_payer`, the account the simulation found paying (null = not told). Who pays is never taken from `signer`: the privacy lines (`provider_private::review`) and the row `Logic.privateCallSignerLabel` go by the payer, and a private payer is never in a line that starts with "Public:".

## 0.26.12 (branch names-02610, the app only; the module stays 0.26.10)

- **Never `delete` an object's key in the app** (`basecamp/qml`, every file; `logic.test.mjs` refuses it). Basecamp's Qt 6.9.2 can crash on it, or lose another entry. A table that loses keys all the time is a `Map` (`asksOut`); any other is copied with `Logic.withoutKey(table, key)`. Measured on Qt 6.9.2: text keys that come back in the same object crash it (the old `busyTries`); rising numbers, and deleting once from a fresh copy, don't.

## 0.26.11 (branch names-02610, the app only; the module stays 0.26.10)

- `root.payers` is the wallet's funded accounts with the balance known last of each. Every balance on the register page (rows, lines, "too little", the payer's pick) comes from it, never from `root.wallet`.
- "Check again" for the payer stands right under the account rows (`PayerLine`, `Logic.registerHeldLine`), and at the top of the page for an account with 0 LEZ (`registerEmptyHeldLine`), in view without scrolling at 800 high and at 390 wide. Keep it there.
- render.py: a check that runs later than half a second needs its scenario in `SHOT_MS` and ends with `console.warn("CHECKS DONE")`. Without that the program quit first and the scenario passed unchecked (`register-look-arrived` in 0.26.10).

## 0.26.10 (branch names-02610, from 0.26.9)

- **A balance is read on the person's act, one account at a time.** `wallet_check("Public/<id>" | "true" | "")` reads one of the wallet's own public accounts through the balance book (`balance_book::ask_in_wallet`: due at once in every scope of the wallet, no other account's turn moves). The 5 to 10 minutes between unasked reads (`SLOW_MIN`, `SLOW_MAX`) stay: never shorten them, and never call `wallet_check` from a timer.
- There are two books for the same accounts: the names' sequencer (`scope_of(wallet, sequencer)`: `wallet`, `cli_balance`, the register page) and the bridge network (`"<wallet>|bridge:<url>"`: the Assets). `bridge_net::newer_native` shows the newer LEZ of the two; the History is told from the read itself.
- App: `checkAccount(account, done)` is the only caller of `wallet_check`; `refreshPressed` (Refresh, and `CheckAgain` under Send and the app-call sheet), `regLookNow` (the register page: the payer when the page opens, and before "too little"; `Logic.registerLook` decides, and is the place to keep it that way: a fee, a price or a reloaded list never causes a read). A new page that refuses on a balance uses `CheckAgain`.
- "Updated" comes from each row's own time (`Logic.balanceTimes`), never from the round's `read_at`.
- Faucet refusals: `bridge_net::faucet_refusal` keeps the faucet's own words; a page that isn't the faucet's never becomes "empty".
- Renders: `register-look-*`, `register-empty-reading`; any scenario at another width as `<scenario>@288`; `RENDER_AUDIT=1` lists what sticks out. Linux's font is about 15 % wider than the Mac's, so check `@250` for a 288 px app (a 390 Basecamp window). Notes: CHANGES-0.26.11.md covers 0.26.9 and 0.26.10 too.

## 0.26.9 (branch names-nft-receive-0269, from 0.26.7)

- Receive an NFT: `Main.qml` `nftReceiveFrom` takes an `nft:<program>/<collection>` link, has the module check and list the program (`nft_program_add`, busy until the chain answered: `nft::check_program`), then opens the usual sheet. A program that the network table doesn't list is named by its whole ID on the page and on the sheet (`unknown_warning`).
- The network's own NFT programs are `programs.nft_collections` in `networks/<name>.json`, listed only on the profile's own sequencer and home zone (`nft_built_in`).
- `cid://` pictures: `nft::chain_picture`. The manifest's size is read through `getTransaction` before the names tool gets the file; at most 1 MiB, PNG or JPEG.
- Tests: `cargo test --lib nft` (the whole suite needs `ulimit -n 4096`; with macOS's 256 about 100 tests fail with "Too many open files"); `node basecamp/nft.test.mjs`; renders `nft-receive-*`, `welcome-*-390`, `sites-390`. The names tool stays 0.26.4. Notes: CHANGES-0.26.9.md.

## 0.26.7 (branch photo-0267, from 0.26.6)

- `prepare_picture(path, "photo")`: a picture for Somewhere 0.7.0's rooms and conversations, longest side 1280, at most 100,000 bytes, JPEG (palette PNG when nothing is lost).
  Its `width`, `height`, `pixels` are a small drawing (longest side 720), `full_width` and `full_height` the picture's own. **One of at most 30,000 bytes is always within a post's
  limits too (800)**: Somewhere sends those in its old small pieces, and 0.6.4 draws them with `post_picture`.
- `photo_picture(entry, side)`: the pixels of one, at most `side` long (text, "16" to "1280"; "" for all of it). 1280×1280 is 8.7 MB of text, 720×720 2.8 MB; about 10 ms each.
- `prepare_picture(path, "cover")` (feature `covers`): a room's banner for Somewhere 0.7.0. The middle of the picture, exactly 3 wide by 1 high, at most 1200×400 and never enlarged (only one under 3 pixels wide), always a
  JPEG of at most 60,000 bytes: at full width the best quality from 95 to 60 that fits, else narrower. `width`, `height`, `pixels` are a drawing of at most 600×200, since Somewhere's
  `room_cover_set` makes the old small banner from it and takes no larger one. `photo_picture(entry, side)` draws one.
- Feature `photos`. A post's picture is byte for byte what 0.26.6 made (test with sums recorded there). Tests: `cargo test --lib picture`. The names tool stays 0.26.4.

## 0.26.6 (branch names-profile-page)

- `prepare_picture` also answers `somewhere_ui` (`fits_pictures` in lib.rs): a room's banner in Somewhere 0.5.0. Nothing else opened for it.
- `prepare_picture(path, "post")`: a post's picture, longest side 800, at most 30,000 bytes, JPEG (palette PNG when nothing is lost). `post_picture(entry)` gives the pixels of one
  a stranger sent, within the same limits. Both answer Names and `somewhere_ui` only.
- Reserved names: the refusal says that common names are locked and whom to ask. Notes: CHANGES-0.26.6.md.

## 0.26.5 (branch names-profile-page; released, see below)
App only (names tool stays 0.26.4). `Logic.colourTyped`: a colour typed as `ccff00` or `#cf0` is saved as `#ccff00`, and read that way everywhere;
anything else is refused before sending (0.26.4 saved it as typed and never showed it). `change` says "Saving…" and how long, not "Asking the wallet to sign…".

## 0.26.4 (branch names-profile-page, from names-0262; NOT released, MacBook only)
Profile rebuilt: banner, picture, display name and bio in one column, shown as others see them; pictures come from a file picker and are made to
fit by the module (`prepare_picture`, `picture.rs`: avatar PNG at most 4,200 characters, banner JPEG at most 4,900). `banner(name)` reads one, as `avatar`.
Feature `profile_pictures`. `names.open` takes `edit: "profile"`: the name's Profile opens (as soon as it is read and known to be held), nothing is filled in.
- **The names tool changed: 0.26.4** (`avatar` and `banner` entries up to 8 KiB; `profile --banner`). A tool before it, and so Names up to 0.26.3, reads such
  a profile but refuses any change to it ("text value must be at most 512 bytes") until the pictures are removed (`profile --clear avatar --clear banner`).
- Qt 6.9's Canvas draws nothing with `putImageData`; `drawImage` with the image data works (component `Banner`).
- Tests: `cargo test --lib picture`; `node basecamp/logic.test.mjs`; renders `profile-*`.

## 0.26.3 (branch names-0262; NOT released)
Only the approval sheet of a one-entry request (`set_text`) differs from 0.26.2: the name's holder is read by `sheet_holder` in a lane of its own
(`point_checking` = being read: calm line, never red), main accounts looked at before the names tool is run (`holder_of`), and the account row says
"Shared with this app" only when the app was given it. 0.26.2 (229806f8…, 6f0e1326…) is on the MacBook: never reuse that number.

Build 0.26.3 (Mac only, from 91960183, 2026-12-28; SIGNED with `lgx sign` and the release key as 0.26.1, NOT released, not run in a Basecamp yet):
names-0.26.3-darwin-arm64.lgx 3a9277e6…, names_ui-0.26.3-darwin-arm64.lgx 529efcaa… in mbp `~/logos-build/basecamp-kit/names-0263/signed/`.
A release still needs the Linux build merged in and signed again (other bytes).

## Build 0.26.2 (Mac test packages 2026-12-28, tested live with Somewhere 0.1.3; NOT released)

- Build commit 9f8955d2, on the Mini with `/Volumes/exos162/logos/names-0262/build.sh <commit>` (0.26.1's script; the bundled names
  tool is the same 0.24.4 file, 81a91278…). names-0.26.2-darwin-arm64.lgx 229806f8…, names_ui-0.26.2-darwin-arm64.lgx 6f0e1326…,
  in mbp `~/logos-build/basecamp-kit/names-0262/`. CI run 52366475863 passed.

## 0.26.2 (branch names-0262, from names-msgstate; NOT released)

- **A block can be replaced** (Logos issue 85: commit seen in block 33592, refused in 33593, fee 562,296). There is no finality call and
  receipts have no `block_id`. So a commitment keeps what was seen (`Commitment.seen`: `tx, landed, gone, refused, held`), and
  its reveal secret is never deleted on an absent read after it landed. `mine` gives `gone`, `refused {fee, block, replaced}`
  and `dropped [{name, owner, term, free}]`; the activity row follows (`refuse_step_rows`, `follow_step_rows`).
- **Step 2 waiting long** (seen live 13:51-13:56, every ask answered busy at once): most likely the chain, not proven, since the app logged one sentence for
  every busy; a call holding the module's lock is the other candidate. `public_claim_time` sends nothing when the last block is 40 s old or more (busy:
  "waiting for the chain's next block"). Don't loosen it: blocks come 2-3 minutes apart at times, the call is valid for
  one minute, and a late one is refused and charged. The names tool's `claim_time` also takes a block it saw arrive, whatever its
  date; that is the candidate change here, not made. The app now logs the module's reason beside "busy".
- **Faucet**: `faucet_asked` puts the account in the balance book's quick lane for 15 minutes; the app carries a claim
  (`claimAt`, 30 minutes) so "already used" for our own claim is a wait (`Logic.faucetAnswered`).
- **Message sizes**: v1 and Remote frames are padded to at least 8,192 bytes, v2 to 2,048 (3,209 on the wire); issue 80. Decoders ignore the
  padding. `src/msg_floor_vectors.json` (test keys) is written by the test with `NAMES_WRITE_VECTORS=1`; check another app's
  decoder with `node basecamp/msg-floor.check.mjs <logos-node-android>/app`.
- **`propose_set_text` without access** (capabilities `set_text_without_access`, `set_text_main_name`): filed from the app's words only.
  Never read the wallet or the chain before approval there, and never answer differently for a person without a wallet or a
  main name. `app_view` hides the name until approved. Its sheet's holder is read
  by `sheet_holder` in a lane of its own (`point_checking` while it is: a wait, never red); `granted` on its account row means the app really has it.
- **Who asked** (`installed_apps.rs`): `app_about {window, title}` on requests and grants, read from `<user>/plugins/*/manifest.json` beside this
  module. The window is the app itself or the only app that depends on it; only that is ever launched. A display name is the app's own
  words: ASCII, not like Names, Basecamp or a phone, and not shared with another app, else the id is shown. Never a permission.

## 0.26.1 (branch names-msgstate, from names-mesh): the Messages card's states

- Only the module says a main name is lost (`cleared_main_name`): the app's own list may be behind.
- `main_checking` is also true after a failed read: "not known" is never shown as "off".
- A node Names didn't make (`found`) is asked for its `ENR`; its cluster must be 2 (`logos.test`), else the
  state is `other_network`, sends wait and no messaging pass is asked for. Tests: `cargo test --lib msg`.

## Build 0.26.0 (signed 2026-12-26; not published yet)

- Build commit 03686f1 (branch names-mesh): 0.25.3 (758e8c5), names-restore-fix (5b5dbf8) and Nearby phones. names-0.26.0.lgx sha256
  cb1ba56c…, names_ui-0.26.0.lgx e7dcce1b…; names tool unchanged at 0.24.4.
- Tested with the signed files on a Mac test copy: upgrade from 0.25.2, Share my network, restart, Off. Local only tested on an earlier
  build of 0.26.0. Not tested: a phone on this build, Linux, a live Send.

## Nearby phones: mesh share v1 (in 0.26.0)

- The contract is `docs/MESH-SHARE-V1.md`. `mesh_share.rs` has the choice, both configs, the pairing code, the address filter
  and the state machine; `mesh_world.rs` is the computer it runs on (`trait World`: ports, interfaces, the node's HTTP address,
  `netstat`, mDNS), with a stand-in for tests. `mesh_status`, `mesh_set(mode, confirm)`, `mesh_qr`: Names app only.
- Off must stay as if it weren't there: no module asked, no file written, `createNode` with `DELIVERY_NODE_CFG` byte for byte.
- Never write, move or delete `user_config.yaml` or `keystore.yaml`, and never call `purge_state`. Names' own files beside
  them are `user_config_local.yaml` (no peers) and `user_config_share.yaml` (made only when there is no `user_config.yaml`);
  only these are removed and made again, when their ports are taken.
- What runs is shown from evidence, never from the choice: `start` answers success even when the node dies seconds later
  (port taken), and the module can't say which config runs. So `look` asks each config's HTTP address and wants this node's
  peer id and that config's port. Local only is claimed on nothing less.
- `delivery_module` makes one node a run ("Context already initialized", also after `stop`): `Messenger::made` is the mode it
  was made in, and a changed mode waits for Basecamp to be opened again. Never call `createNode` or `start` twice for it.
- Without `nodekey` `delivery_module` makes a new peer id at every start, and a paired phone knows this computer by that id. So Share and Local only
  add a kept key (`mesh-share.json`, 0600, never logged or answered) and a kept port.
- 0.4.2 refuses `getNodeInfo("MyPeerId")`; `PeerId` and `MyBoundPorts` work on 0.4.0 and 0.4.2. A port of 0 is a node that
  isn't listening.
- A chain node (0.4.4) refuses its tip and blocks until its state is `Online`, about an hour after each start
  (`chain.serving`). A node whose only download peers refuse shuts itself down after about 4 s; the phone app has none.
- `start` replays every stored block before it answers (27,007 blocks: 8 minutes on a slow disk), and until then the module
  takes no connections and reads as not loaded. Don't take that for missing, nor a timed-out `start` for a node that isn't ours.
- The messaging node of another module on this computer can connect to ours, so its own addresses are never phones.
- To try a build in a Basecamp copy, install the `.lgx` through Package Manager: files copied in place are refused.
- Local only means no internet peers, not no packets: the chain library has pool.ntp.org:123 built in, and it looks for the
  router's gateway. Neither can be set through `generate_user_config`.
- `qr_payload` must stay inside the phone's `MeshQr.kt`: its decode rules are ported in the tests (`mod mesh_qr_kt`). If
  the phone's rules change, change them there first.
- Tests: `cargo test --lib mesh` in `basecamp-module/rust-lib`; `node basecamp/logic.test.mjs`; renders `mesh-*`.

## Publishing a release

Every release (Names, ChunkTech, Vest, any Basecamp package) follows `PUBLISHING.md`: one signed
file per package per version, test the signed files, one GitHub release, the package repository's
`index.json` carries each `manifest.sig`, then the site (front page included).

## 0.24.0 (released as an RC 2026-12-14, see Release 0.24.0 below)

- Names Wallet provides the Basecamp intents `lez.transactions.send` and `lez.tokens.send`
  (WALLET-API.md 3.10, CHANGES-0.24.0.md): any app can ask for a send with no Names-specific code.
  Module: `intent_calls`, `intent_transfer`, `intent_find` (names_ui only), batch `stop_at`.
  App: `basecamp/qml/intent.mjs` and the `lezIntent*` functions in Main.qml.

## 0.24.1 (branch names-onesig-1215, NOT released): one approval for a store and its name

- A `calls` request (`propose_calls`, or the intent via `intent_calls`) may carry `then` in its
  options: the one set_text it leads to (`{kind: "set_text", action, name, key}`, no value;
  `split_follow_up`). The sheet shows it (`Logic.followUpLine`). Approving the calls sets
  `then_armed`; that app's `propose_set_text` of that name and key within `FOLLOW_UP_MS` (30 min)
  needs no access, is approved at once (`follow_up_for`, then `approve`) and marks `then_used`.
  ChunkTech 0.5.1 (branch `chunktech-onesig-1215`) declares its name this way.
- Known limits: `term` and `clear_keys` come from the later set_text, not the sheet (the sheet
  shows no price); a registration is paid by the main public account, not the account ticked for
  the calls.
- Slow blocks: the batch waits up to `BATCH_LAND_WAIT` (240 s) for each sent call (its account's
  turn is held meanwhile, as a Send from it would hit "nonce already pending" anyway).
  `intent_status(ref)` (the asking app's intent request) and `tx_landed(hash)` (background read)
  let an app wait instead of asking again. Capabilities: `follow_ups`, `intent_status`, `tx_landed`.
- New accounts only if never seen (fa616ba, in 0.24.2, not in the released 0.24.1): "Make a new account" (`token_new_account`) and a wrap to
  a new wLEZ account make the wallet's next account and fund it by its initial key; a wallet restored
  from its phrase (or a copy) can be handed an account it used before, perhaps holding another token.
  `new_unseen_public_account` now reads each one (`getAccount`; `null` = never seen), keeps a used one
  in the wallet labelled "Used before", and makes the next, at most `MAX_NEW_ACCOUNT_SKIPS` (10).
  Live check on a test Basecamp: 5 skipped, a never-seen one handed out. Known limit: the app waits
  60 s for `token_new_account`; many skips on a slow wallet can outlast it.

## Restoring a wallet (in 0.26.0)

- The names tool writes `wallet_config.json` with its defaults on any wallet read, also where no wallet is
  (`write_default_wallet_files`). It holds no key, so `backup::restore_into` moves one with no `storage.json` beside it to
  `wallet_config.json.before-restore` (`.1`, `.2`, …), before the marker is written, and `backup_restore` answers its path as `kept`.
  Any other file of the backup already there still stops the restore. Never delete the settings file or gate this on what the
  defaults are: they differ between tool versions.
- `names module restore` prints its prompt and its JSON on one line; `cli::run_restore_wallet` reads from the first `{`.
- The app offers "Make main" on the Wallet when exactly one name is held and none is main (`Logic.onlyNameNotMain`). Only the
  press calls `setMain`: it can send a paid change.
- A deferred answer never calls `show()` from another tab: `checkRegister` keeps it on the register page
  (`registerFree`, `registerAway`), `find`'s retry and the pending-registration timer check `section` first.

## Build 0.25.3 (Mac packages built 2026-12-26; NOT signed, NOT released)

- Build commit c3b53e1 (branch names-0253). Mac packages built on our own Mac from that commit's `basecamp` and `basecamp-module`
  (`git archive`), heavy steps through the build machine's lock; the names tool, rc3 tool and bridge come from the published
  names_ui-0.25.2.lgx (53a0f9ab…, checked), so the bundled names tool is the same 0.24.4 file (81a91278…).
- names-0.25.3-darwin-arm64.lgx 83a97aca79fa424a67cf38fbbc4e7ebf852388fa6dd61ece4e60ad02a8fca81a,
  names_ui-0.25.3-darwin-arm64.lgx 385e35d6991969a911563a7144e2210f8ecbe2650ab7a4c679a80350f19782bd.
- Not done yet: Linux packages, signing, tests with the signed files, the GitHub release, the package repository and site.

## 0.25.3: what changed (Send and addresses; branch names-0253 on 06e2f12)

- App changes only; module and app carry the version. Notes: CHANGES-0.25.3.md.
- Send's address-shape lines come first in `sendProblem()`, before the empty-Amount return, so they show on paste and stop Review
  and the name lookup: `Logic.lezToChainKeyProblem` (exactly 64 hex, `0x` allowed, in a LEZ or token send: a Logos Blockchain
  address) and `Logic.chainToLezProblem` (a LEZ account in a Logos Blockchain send; also inside `chainToProblem`). The From hint
  in each is given only when `sendFromHas("chain"|"lez")`. `parseRecipient` returns `{kind: "invalid", chainKey: true}` for a bare
  64-hex: never a name, never a key.
- `Public/<id> <64-hex>`: the key is an x-only public key (nonce 0); `Logic.publicKeyInitialKey` makes its
  initial key, `00` ‖ sha256(pad32("/LEE/v0.3/KeyCommitment/Schnorr/") ‖ key) (`key_commitment_schnorr` in
  networks/lez-versions.json). Taken only if that key derives `<id>` (`keyAccountId`), else the usual mismatch. `00` + the public
  key is NOT the initial key. Checked against gateway/app-src/vectors/vectors-0.4.1.json (every account, every nonce).
- The LEZ v0.4.1 wallet's `account get --keys` prints only `initial key <66 hex>` for a public account (no `pk` line), so the
  Android app's Receive, which looks for `pk`, gives `Public/<id>` alone on 0.4.1. Its fix is on the Android side: give
  `Public/<id> <initial key>`, which Send already takes.
- A name that couldn't be read (`state: "unknown"`): the line says Send is off; Check again (`sendNameCheckAgain`) sets
  `reading` first, then `resolveSendName`.
- `sendSeen()` says "the name's public account" only when `parseRecipient(...).kind === "name"`.
- Renders: `send-logos-address`, `send-name-unknown`, `send-phone-pair` in `basecamp/tools/render.py`.

## Release 0.26.15 (release candidate, published 2027-01-02)

- Build commit 8a62c029 (CI 53276900203, Linux packages 53276905306, Mac packages from the Mini). Module 0.26.13, app 0.26.15, names tool 0.26.16, all on the GitHub pre-release `names-0.26.15`; the command line alone is `cli-0.26.16`.
  names-0.26.13.lgx sha256 d9492c511796f3b7c50060d4943810db96497d5cbc5d7af0e3401dc646de5ea5, names_ui-0.26.15.lgx sha256 56fc3d5206bfc3f40526026006dbd8f9b2815016efde0b776369763542a7fe9a. Notes: CHANGES-0.26.15.md.
- Module and app carry different numbers, so `scripts/publish-basecamp.sh` and `publish-cli.sh` don't fit as they are: merged, signed and published by hand, in the same steps.
- Tested with the signed files in test copies: fresh, from 0.26.7 and from 0.26.14; quit, kill and crash; a registration cut off in both steps; 8,601 blocks behind. Linux: the unsigned packages of the same build in Basecamp 0.4.2 on GitHub (53283326100). 0.26.8 to 0.26.14 were never published; their numbers aren't used again.
- Public: package list, Registry entry GNqnZ5D2HtshQE2g33ZPpbQhQsnhkhX7YKtMcki33LSE (revision 7) with the records app.names and app.names_ui, nameswallet.app. Installed from the public list into an empty Basecamp 0.4.2 on a Mac: `delivery_module` and its modules came along.

## Release 0.26.7 (release candidate, published 2026-12-30)

- Build commit a29e6676, GitHub pre-release `names-0.26.7`, together with `somewhere-0.7.0`; package repository, site and Registry updated. names-0.26.7.lgx sha256
  8b6738b10dfd4d0103b01d39d1a6bd90082c39d83a644212c1dc2262ae9b00a8, names_ui-0.26.7.lgx sha256
  e49c4eb7202e571f8cf4a6f1d666f900253ced9a07c16688384f5c3495711d5d (names tool 0.26.4 inside). Notes: CHANGES-0.26.7.md.

## Release 0.26.6 (release candidate, published 2026-12-29)

- Build commit 1c777f9, GitHub pre-release `names-0.26.6`, package repository and site updated. names-0.26.6.lgx sha256
  9062e9eb3c5ddfa4012bd947a056bc675f279b848b5ec63a11248016cd33b324, names_ui-0.26.6.lgx sha256
  2ba25bdfc851d6656dac304b2f0579d97aac699ce64358f8cdeb5ad63032fe9e (names tool 0.26.4 inside). Notes: CHANGES-0.26.6.md.

## Release 0.26.5 (release candidate, published 2026-12-29)

- Build commit d2d2b2f, GitHub pre-release `names-0.26.5`, package repository and site updated. names-0.26.5.lgx sha256
  987b32f9ea3b467d4ab75d491295548dbe0f42641d9e6d21c3a176633a5d506c, names_ui-0.26.5.lgx sha256
  dd971bd27c07739098335996be180d3a39a72f3a424292c12275d678f186f65b (names tool 0.26.4 inside). Notes: CHANGES-0.26.5.md.
- Contains 0.26.0 to 0.26.4 (test builds): Nearby phones, calmer messages, the Profile page with banner and picture.
- Tested: 881 module tests; a profile saved on the testnet with the 0.26.4 build; the signed files in a Mac test copy; both installed in
  Basecamp 0.4.2 on Ubuntu, where Names opened and showed a profile with pictures. Not tested: saving a profile from Linux, a phone in Local only.
- Pictures live on the name (up to 8192 bytes each): Names up to 0.25.3 and tool up to 0.24.4 can't change such a name.

## Release 0.25.2 (release candidate, published 2026-12-24)

- Build commit 22b8579, GitHub pre-release `names-0.25.2`, package repository and site updated. names-0.25.2.lgx sha256
  abd125bc…, names_ui-0.25.2.lgx 53a0f9ab…; names tool unchanged at 0.24.4 (no new command-line release).
- Tested with the signed files on a Mac (Basecamp 0.4.2 test copies): fresh install, and upgrade from 0.25.1 keeping its wallet.
  Not tested: the app on Linux, restoring a backup elsewhere, the new QR code with a phone.
- Stable: not before 2026-12-26 and only with the owner's yes.

## 0.25.2: what changed (fixes from the four-tester quorum)

- App changes only; module and app carry the version. Notes: CHANGES-0.25.2.md.
- `phrase_not_confirmed` in the app settings = {wallet folder: ms}, written before `cli_create_wallet`, removed when the phrase
  is confirmed or a backup is made. Never put the phrase in it.
- Search state comes from `Logic.missingState`; never test `root.deposit` for null. No price read = no Register.
- Receive and its QR are decided by `Logic.receiveOffer` (`Public/<id>`, or `Public/<id> <initial key>` while new or unknown,
  `lez:<id>?token=<definition>` for a token).
- A Copy of the person's own LEZ account goes through `root.copyOwn(account, what, at)` with an `OwnCopyLine { at }` beside it
  (or `Fact.ownAt`), never `root.copy`. Token rows and other people's accounts use `root.copy`.
- `go("settings")` alone leaves an open Register page on top: reset `registering`, `gettingTokens`, `record`, `missing` too, as
  `openBackup` does.
- nameswallet.app/lns registers a name with its own free LEZ; it does not fund this wallet. Don't call it a faucet.

## Release 0.25.1 (release candidate, published 2026-12-24)

- Names 0.25.0: branch names-remote on d504c43c (0.24.5). App and module together; the names tool stays 0.24.4. Notes:
  CHANGES-0.25.0.md. The change: Names Remote v1 (a phone paired by QR), the registration fixes and the Activity rows above.
- Step 2 of a registration is sent only while the last block is under 40 s old (`public_claim_time`: later, the call could
  land outside its window and still cost its fee). The module answers busy meanwhile, and the app shows every busy as "The
  wallet is busy": read `run.log` or `reveal_name` before blaming the wallet. After a busy answer `revealTimer` asks every
  6 s instead of 30 (`revealBusy`). Don't add a Timer for such things: logic.test.mjs counts them.
- The Activity page reads itself again every 30 s while a row is moving, as the Wallet page does.
- Live tests: test Basecamp copies on the Mini with a stand-in phone (`tools/remote-peer.mjs` of the Android repo, its node
  set as the app's: v0.40.0-rc.3, Core, shard 7, no RLN). Not yet tested with the real Android app.
- Tested 2026-12-23 on build 052206f (module suite on 323b770, module unchanged since: 831/0). A brand-new wallet with
  nothing carried over and no `NAMES_RLN_ALLOCATOR`: list downloaded in 7 s, phonelink1225 registered, pass ready 2 min
  after messages turned on, free (600 per 10 min, from the public allocators; on 0.24.5 their lookups timed out, so this
  can come and go).
- 0.25.1 (6b5df591) replaces 0.25.0, which was never published: Names asked `delivery_module` to `start` again while the first
  start was still running; that is refused and stops the node, so messages could stay off for minutes (seen on the MacBook,
  2026-12-24). `msg.rs`: `starting_until` / `next_subscribe`. Never call `start` twice within `START_GRACE`.
- Signed Mac-only 0.25.1 files (names 56c6077c…, names_ui f590d006…): on the Mini in
  `/Volumes/exos162/logos/neon-build-pc/names-remote/signed-0251/`. Camera pairing on the real Pixel and MacBook worked with
  0.25.0. Published as `names-0.25.1` (Mac + Linux: names 1dca23e7…, names_ui 29f16ba1…) and in
  the package repository; Android 0.5.70 (`android-v0.5.70`) went out with it. The Mac half is byte-identical to the Mac-only files.
- Known limit: the phone's node has no messaging pass (RLN off). The network takes its messages today; if it starts to
  require proofs, a paired phone goes silent until the app has a pass.

## Release 0.24.5

- Names 0.24.5: build commit 236b474e (branch names-0245 on names-0244 @ 8b9eba9d; Linux packages CI run 51363121035;
  Mac packages built on the mbp, `~/logos-build/names-0245/build.sh`, `MAC_LGX_DIR`; Mac builds never on GitHub),
  signed on the Mini: names-0.24.5.lgx 086df548…, names_ui-0.24.5.lgx d8774855…; pre-release `names-0.24.5`, notes
  CHANGES-0.24.5.md. The names tool stays 0.24.4 (cli/Cargo.toml unchanged).
- The change: the register sheet's "Turn on messages" box (ticked by default; with no main name on this computer it also
  sets the main name and shows that fee). When the name lands, `onRegistrationLanded` → `finishRegistrationMsg` →
  `msgTurnOn(fromRegister)`; the pass line (`Logic.registerPassLine`) polls every 5 s while asking/confirming.
  `rln.rs status_json`: phase confirming only when rln_module says pending past `before_chain` steps (allocating,
  delegating, waiting_for_wallet, awaiting_funding); rln_module 0.20.3 says pending during allocating.
- Tested (mbp, 2026-12-23, `~/logos-build/basecamp-kit/signed-0245`, runR.sh / runS.sh): test R public allocators only →
  passcheck1223 registered + main + messages on → Needs funds 187.8M (public lookups timed out); test S with
  `NAMES_RLN_ALLOCATOR=16Uiu2HAmScXJG1bri59NrKc3Z4RERt9q2zSsveedt1dhqrM7Ghf1@/ip4/<the Mini's home address>/tcp/30310` →
  passcheck1223b ready (100/10 min, leaf 192; allocator payer 370.6M → 292.7M). Known limit: "confirming…" still showed
  ~2 min early in test S (another rln_module step); our allocator still has no public address (`OUR_ALLOCATOR_ADDR`).

## Release 0.24.4

- Names 0.24.4: build commit 4fbceaaa (branch names-0244; Linux packages CI run 51335097343; no Mac runner, so the Mac
  packages were built on the mbp from the same commit, `MAC_LGX_DIR`), signed on the Mini: names-0.24.4.lgx db7a9732…,
  names_ui-0.24.4.lgx 72df9115…; pre-release `names-0.24.4`, notes CHANGES-0.24.4.md.
- The change: one shared prover folder, `~/.config/logos-prover/risc0-<ver>/r0vm` (`cli/src/prover.rs` lookup order:
  RISC0_SERVER_PATH, the shared folder, beside the tool, `~/.config/logos-names/bin`, `~/.risc0`, PATH; a wrong-version
  r0vm counts as missing). The card (`install_lez04_tool`) no longer downloads names-lez04-prove: a tool that proves is
  kept; else `prover_download::adopt_shared_r0vm` links or copies an r0vm already here, else RISC Zero's v3.1.0 archive
  is downloaded, sha-checked (`prover_tool.json`, real Linux sha), temp file + rename, never over a link.
- The names tool's own version is now the release's (cli/Cargo.toml 0.24.4; it said 0.23.10 since 0.23.10): without
  that, an upgrade kept the 0.24.3 tool, which ignores the shared folder (`install_bundled_tool` replaces only a lower
  semver).
- Tested (mbp, 2026-12-23, ~/logos-build/basecamp-kit/signed-0244): upgrade from signed 0.24.3 with r0vm in Names' bin
  (tool replaced, `names-lez04.0.23.10-bak` kept, proves, nothing downloaded); blank home (archive downloaded into the
  shared folder in 11 s, reused on a second press); a Pioneers module_data r0vm copied into the shared folder (6 s, no download); a real public-to-private send of 1,000 LEZ proven with the shared
  r0vm, block 27,621, tx fa7dfaaa…; a send to `nameswallet`, block 27,612. No real Linux run (Haswell boxes, no ADX).

## Release 0.24.3

- Names 0.24.3: build commit bec0b9f6 (branch names-0243; CI run 50120482683, Linux packages 50120487351; the Mac run
  got no runner, so the Mac packages were built on the mbp with the same steps, `MAC_LGX_DIR`), signed on the Mini:
  names-0.24.3.lgx 3868c13b…, names_ui-0.24.3.lgx 0ae83fcb…; pre-release `names-0.24.3`, notes CHANGES-0.24.3.md.
- The fix: `private_call_job` no longer sets `RISC0_PROVER=local` (since 0.20.0 it did, and a names-lez04 built
  without `local-prove` refuses that even with r0vm beside it). It now removes the variable and keeps
  `RAYON_NUM_THREADS`; `start_with_env_scratch` takes `Option` values (None = remove).
- Tested: the signed files with Vest 0.11.2 / 0.10.2 on a fresh Basecamp 0.4.2 test copy on the mbp (Neon,
  2026-12-17, TEST-REPORT.md in ~/logos-build/basecamp-kit/signed-0243): Vest private claim of 421 LEZ with a real
  r0vm proof (~4.5 min), block 20,885, tx 2cb9bf2d…; public claim block 20,928; send to `nameswallet` block 20,936.
- Package repository deployed from names-release-0221/gateway (version cdc6d4cf). Real Basecamps: only on Jef's go.

## Release 0.24.2

- Names 0.24.2: build commit f07a5674 (Linux CI run 49825053687; Mac packages built on our own Mac, no GitHub Mac
  runner), signed on the Mini: names-0.24.2.lgx 33150b84…, names_ui-0.24.2.lgx 90eb6f39…; pre-release
  `names-0.24.2`, notes CHANGES-0.24.2.md.
- Tested: the signed files with ChunkTech 0.5.1 on a fresh Basecamp 0.4.2 test copy on the mbp (Neon, 2026-12-16).
  Both real Basecamps upgraded.
- Found later (M4 acceptance run, 2026-12-17): app private calls fail when the tool proves with r0vm. Fixed in 0.24.3.

## Release 0.24.1 + ChunkTech 0.5.1

- Names 0.24.1: build commit e8a6a703 (CI runs 49616450778 Mac, 49616848332 Linux), signed on the Mini:
  names-0.24.1.lgx 5791b72f…, names_ui-0.24.1.lgx 5c9f3206…; pre-release `names-0.24.1`, notes CHANGES-0.24.1.md.
- ChunkTech 0.5.1: build commit 01128cfe (branch chunktech-onesig-1215, CI run 49616456735), chunktech-0.5.1.lgx
  8e21fbc5…; chunktech_core 0.1.0 unchanged (f69e25c4…, also attached); pre-release `chunktech-0.5.1`.
- Tested: the signed files on a fresh Basecamp 0.4.2 test copy on the mbp (Neon, 2026-12-16, TEST-REPORT.md in
  ~/logos-build/basecamp-kit/onesig-signed): one approval for a store and its name, main account pre-ticked, back in
  ChunkTech, no second sheet, no red line, name registered with the stored `cid`, gateway bytes identical.
- Package repository deployed from names-release-0221/gateway (version dbfa1bce); both real Basecamps upgraded.
- Not in 0.24.1: fa616ba6 (new accounts only if never seen) went to 0.24.2.

## Release 0.24.0 + ChunkTech 0.5.0

- Names: branch `names-intents`, build commit 8b81c6fe (CI 49336684886; Basecamp packages macOS run
  49336734064, Linux run 49345819065). One signed release `names-0.24.0` (names 881cd086…, names_ui
  01c1a135…, macOS and Linux, signer LNS); the package repository serves it. No CLI release: the bundled
  names tool is still 0.23.10, byte for byte.
- ChunkTech: branch `chunktech-lezwallet`, build commit 42fda69b (CI run 49328864533). Signed release
  `chunktech-0.5.0` (chunktech 8c1fd1fc…, chunktech_core 0.1.0 f69e25c4… unchanged). It asks for
  `lez.transactions.send` (LEZ-INTENT-SPEC v1) and no longer needs Names for single files.
- Both branches merged in `release-0240` (main). Tested: the ten-step headless matrix (Basecamp 0.4.1
  copy), the sheet re-check, and the signed files on Basecamp 0.4.2 copies (an upgrade over a real
  Basecamp's apps on the MacBook Pro; on the Mini's funded copy cv2-042 a store by intent confirmed its
  first piece, the rest waited on slow testnet blocks and was answered at the 9-minute limit).

## Release 0.23.10

- Branch `hl-1`, build commit c79dab5 (CI: Basecamp packages macOS run 49189645111, Linux run
  49189647958, CI 49189646542). One signed release `names-0.23.10` (names b7747357…, names_ui
  d1724691…, macOS and Linux, signer LNS) and the CLI pre-release `cli-0.23.10`. CHANGES-0.23.10.md
  has the change (a pool job re-reads the token accounts it moves tokens through) and known limits.
- Tested: the signed files on a Basecamp 0.4.1 test copy, pool adds on the testnet with the TKNB
  total compared against the chain's receive holding plus token account (landed: right within 10 s;
  two halfway: right throughout); upgrade 0.23.9 → 0.23.10 from the package repository (installed
  module = signed file); the CLI RC through install.sh.
- The Mac package workflow now takes the bundled LEZ Bridge package and rc3 tool from the signed
  merged `names_ui-<v>.lgx` (releases no longer carry per-platform files).

## Release 0.23.9

- Branch `hl-1`, build commit c9fcc7b (CI: Basecamp packages macOS run 49150632141, Linux run
  49150634896). One signed release `names-0.23.9` (names 9d271b72…, names_ui 37c0fe74…, both for
  macOS and Linux, signer LNS) and the CLI pre-release `cli-0.23.9`. CHANGES-0.23.9.md has the
  changes and known limits. Package repository index deployed with each package's signature.
- Tested: headless rounds 2 and 3 on a Basecamp 0.4.1 test copy (round 3 on the signed files);
  from the package repository a fresh install and upgrades from 0.20.4, unsigned 0.23.8 and signed
  0.23.8 (no uninstall needed); the CLI RC through install.sh.

## Release 0.21.21

- Branch `names-release-0221`: 0.21.18 (names-privacy-0218, round 2 to 36b38f0), 0.21.19
  (names-rln-0219), 0.21.20 (names-fixes-0220) and `names-review-fixes` (an independent security
  review, 13bc01d), released together as 0.21.21. CHANGES-0.21.21.md rolls them up. Mini build
  `neon-build-pc/tc/run-names33.sh` (lgx: `build-lgx-names-02121.sh`, out `tc/out/names33/`).
- Merge note: `msg.rs` `retry` is the review's `retry_with` (re-seal to the accepted key) and
  still calls `want_transport` (0.21.18).

## Release 0.23.6: 0.21.18-0.21.21 merged into the 0.23 line

- Branch `names-0235-merge`: names-decouple (0.23.4/0.23.5) with origin/main's 0.21.18-0.21.21.
- The review's `point_name` fixes live in the generic `set_text` (`lib.rs`): `propose_set_text`
  needs a connected app (`NOT_CONNECTED`), never answers whether the wallet holds the name (no
  "held by someone else" before a request exists), and the sheet and `approve_set_text` resolve the
  holder (`resolve_name_holder`, public or private; a private holder runs on `names_setup` with
  `provider::apply_private_set_text_fee`). `provider::app_view` hides `account` of a `set_text`
  request until it runs. ChunkTech's `submitSetText` connects first.
- `provider_chunk.rs` is gone (store_file/store_folder/point_name left Names with the decouple).
  The review's SHA-256 binding is moot there: chunktech_core reads the file into `calls_json` at
  prepare time, so the person approves the bytes themselves. Not carried: a fee ceiling. The
  `calls` batch shows `fee_at_most` but nothing enforces it at send time (the names tool's own
  `chunk put --max-fee` and the chunk reader's hash check are kept in `cli/src/chunk.rs`).
- A pool's Activity line names no account, so a pool change from accounts other than the main
  one is read again on the slow plan (5-10 min); the main account is read as `default` while it
  is sending (20-40 s).
- `bridge_net::read_with_atas(…, atas, dir, now, split)`: the 0.21.18 split read (one account per
  read) also reads the receive addresses (ATAs) of that account only; kept rows keep theirs.

## Sent changes: "not seen yet", never "not applied" (0.21.20)

- The sequencer keeps a change it hasn't taken (no expiry) and the testnet's sequencers take
  turns, so a change's wait ending without it proves nothing (deal-room spike S6: landed 3 min
  after 0.21.19 said "not applied ... ask again"). Names tool: `watch_inclusion` /
  `wait_for_inclusion` (`getTransaction` every 5 s, `inclusion_given_up` as before) end with
  `NotSeenYet` ("not seen yet, still checking: <hash> … don't send it again; check it with
  `names receipt <hash>`"); `outcome_in` reads `getTransactionReceipt` (`success`, fee) before the
  block; a revert prints `fee paid: N` and says "its fee of N was charged". `.unapplied("the X")`
  replaces `.context("the X was not applied")`: it adds that line only when the change can't still
  land (`may_still_land`: `NotSeenYet`, `OutcomeUnread`). The LEZ wallet's own give-up ("not found
  in preconfigured amount of blocks") is `WALLET_NOT_SEEN_YET`. `names receipt <hash>` reads one.
  `chunk::send_one` never resends a piece that may still land.
- Module: a private call whose job ended with `submitted <hash>` and no `but reverted`
  (`provider_private::sent_maybe_landing`, any tool's words) goes to `"sent"` with `tx`,
  `sequencer` and a History line (`activity_id`), settled by the same receipt poll as public
  calls (`provider_refresh`). A LEZ wallet job (Send) that ended `cli::not_seen_yet` keeps its
  History line `sending` with `follow: true` and its hash; the poll settles it. A reverted call's
  app error is `CALL_REVERTED` ("it was sent and failed on chain; its fee was charged"), with the
  fee in `problem` (`TxStatus::Reverted { fee }`).
- App: `Logic.publicSendLine(label, seconds, net)` is every public send's running line (never
  "about 60 seconds" after 60 s; "network is slow … don't send it again" after 2 min; "not in a
  block yet, still checking" after `PUBLIC_SEND_WAIT_S`); `Logic.jobNotSeenYet` makes an ended
  job's line a wait (`NOT_SEEN_YET_LINE`). Activity: `Logic.activityFiltered`; earlier networks'
  rows (module `earlier`) open from a link under the rows (`activityEarlierLink`), not a tab.
- Known limit: the chain gives no "dropped" signal (a null receipt is all), so a change that never
  lands stays "sent"/sending.
- Multi-step token sends (0.23.8): a send of several steps keeps waiting for its preparing steps
  (`cli/src/tokens.rs` `PREP_WAIT_S`, 20 min wall clock; checks all step fees before step 1),
  re-reads the token account and sends the transfer only once the token account covers it, and ends
  `"send not finished … the transfer was not sent"` otherwise. The module's `send` job field
  (`cli::send_steps_json`) and `not_sent` History field say when a send stopped before its last
  step, so History never follows a top-up's hash as the send; sending again is offered only in that
  case, and `Logic.sendStillWaiting` blocks repeating a send whose transfer is still waiting.
- Headless round 1 fixes (0.23.9):
  - `networks/lez-testnet.json` sets top-level `faucet_rpc` (`https://lez.nameswallet.app/official`),
    read by `profile::faucet_rpc()` and used by `lez04_faucet` on the profile's chain when no custom
    faucet is set.
  - Registration pre-check uses the live reveal reserve (`limit × next-block ceiling + bytes`, with
    `REVEAL_UNCHECKED_LIMIT = 945_000` for v8 reveal + NFT mint without `r0vm`) instead of the 38M
    `unchecked_max_fee` cap, across `names register` (`registration_need`), the module
    (`registration_hold`), and the app (`registerHold`, `registerShortfall`, `registerHoldNote`);
    `names prover-status` adds `unchecked_gas_limit`.
  - Followed sends (`followedSend` 10 s poll) stay tracked via Activity + `provider_refresh`, which
    writes `block` and `fee.paid` (`registry::tx_fee_paid`) on settlement; `pay`/`pay_account` jobs
    record `tx`, `block` (`cli::landed_block`), and trigger `read_soon`.
  - `cli_pay_public` and provider sends check `publics_read_lately()` before calling `holds_public`
    inline. (A 10-minute back-off for slow private-balance runs, JEF-3, and a faster first pass,
    JEF-4, were paused by Jef on 2026-12-13: `lez_serve` reads every `BALANCE_EVERY`, and
    `balance_book` keeps the 90 s first-read spread.)
  - `balance_book` reads the main account first (`first`), skips the inter-read gap for `soon`
    accounts (`soon_due`), and re-reads immediately if `soon` arrives while that account is in
    flight (`again`). The app caps token totals during/after sends (`totalDuringSend` / `tokenHold`)
    and marks partial totals `Checking…` while the token account is unread (`withPartialTotals`).

## Sync batches (0.21.20)

- `rpc::Rpc::get_block_range` asks in pieces: a range refused as too big (-32008 "Response is too
  big", 10 MiB on the v0.4.1 testnet; 100 blocks fail near 13165) is halved down to one block, and
  the smaller size is kept for the process (`block_cap`, `blocks_in_pieces`). New wallet configs
  get `seq_block_poll_max_amount` 20 (`NEW_WALLET_BLOCK_BATCH`); existing ones keep theirs.

## Private senders in the plan (0.21.20)

- `private-call plan`'s `account_public` no longer counts the account as the sender the replay
  shows (it runs the private account as public; the proof presents it under a fresh alias, the
  wallet's presenter always blinds). Taken out only where known: a clear publication's `from`, and
  bytes 32..64 of a `token::Transferred`/`nft::Transferred` event (`public_event_bytes`). Anything
  else naming the account still counts. Basecamp's private calls run on the downloaded proving
  tool (`prover_tool.json`, names 0.21.0), so this reaches them only with a new proving tool.

## Building

Never on a small internal disk: a build machine with room, or Colab; Docker guest
builds on GitHub Actions (`.github/workflows/lns-repro-images.yml`, a `repro/**` branch).

## Names Wallet notes (0.21.6)

- Activity (`basecamp-module/rust-lib/src/activity.rs`): the first balance read of an account in a
  module run (`NOTED_THIS_RUN`) tells a rise only against a baseline kept in this folder
  (`activity-seen.json`: when each mark was last confirmed), as one "Arrived while Names was
  closed" row (`while_closed`, `since`); with no baseline (fresh or copied profile) it only sets
  the mark. A read begun before an entry was made moves no mark. A LEZ job's transaction is read
  from its log (`cli::job_tx_hash`) when it settles.
- The Receive QR code is made in the app (`basecamp/qml/qr.mjs`, byte mode, level M), not by a
  module; it encodes `lez:<account id>` (`?token=<definition>` for an added token).

## JS tests

Basecamp app logic (the vesting test's `lidl` check already fails, not from 0.21.2):

```
node basecamp/logic.test.mjs
```

Basecamp intents (`lez.transactions.send`, `lez.tokens.send`, 0.24):

```
node basecamp/intent.test.mjs
```

```
node --test gateway/public/app/lez-tx.test.mjs gateway/public/app/claims.test.mjs resolver/names.test.js
```

The `lez-tx.js` bundle: see the header of `gateway/app-src/lez-tx.js` (rolldown 1.2.12,
`@noble/*` 2.4.0); copy it to `gateway/public/signer/lez-tx.js`.
