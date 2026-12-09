# Names 0.21.6: first Names Wallet test round

App 0.21.6 and module 0.21.6 (the module changed: Activity, saves, Messages). Branch names-0216,
on top of 0.21.5 (71ec8fa). Line numbers were taken before the last review commit and may be off by up to about 30 lines; the function and property names quoted beside them are exact.

Checks run here: `node basecamp/logic.test.mjs` ALL PASS (new checks for every item below), and
the other node tests in basecamp/ pass except `vesting.test.mjs`'s `lidl` check, which already
failed before this round (AGENTS.md says so). No cargo, no Qt render on this laptop: **the Rust is
not compiled and the QML is not rendered.** A brace/paren/bracket balance check of Main.qml passes.

## HIGH

### 1. Registration stalls between commit and reveal

- `registerName(nameArg, ownerArg, termArg)` (Main.qml:6921) takes the name, account and term when
  Register is pressed and carries them through the "waiting for the next block" retry
  (`againWhenFree(... registerName(name, owner, term))`). The old `still` check that silently
  dropped the commit when Search was left is gone, so it continues on any page. A hint under the
  button says "You can leave this page: it carries on, and Names lists it."
- No answer from the wallet on the commit (`Logic.commitFailure` → "follow", logic.mjs:6348):
  never sent again. `commitFollow = {name, at}` (Main.qml:6969); `loadMine()` is called at once,
  and the button for that name shows "Step 1 of 2 sent…" (disabled).
- The registrations are read at app open (`loadMine()` right after `loadWallet` at config load,
  Main.qml:629) and every 20 s while a commit is followed or any registration is pending (new
  Timer, Main.qml:6975, `Logic.pendingReadDue`). So the reveal timer (needs `pendingNames > 0`)
  always gets its list.
- `loadMine` (Main.qml:6035) ends the follow when the name shows in pending or held names
  (`Logic.commitFollowState`); after 12 min it says plainly that step 1 most likely didn't go
  through. The Names tab lists a followed commit with its line (Main.qml:16616); once pending,
  the existing row shows "Step 1 of 2 sent. Finishing at HH:MM. Keep Names open."
- Commit call patience 180 s (was 30 s), so a slow-but-normal block usually answers.
- A retry (next block, or another change still being confirmed) is keyed by name and never
  dropped: while `busy` it waits its turn. `registerWaiting` keeps the button on "Sending step 1
  of 2…" and lists the name in the Names tab until the commit answers. A press while another
  change is confirmed says why (`Logic.busyLine`), as `change()` now does too.

### 2. "No answer from the wallet yet" for normal slow sends

- `change()` (Main.qml:6550, profile/entry/page saves): no answer is no longer a failure. The job
  is kept, marked `unanswered`, and said in amber ("Sent the profile of X to the wallet. The chain
  is slow right now…"). Patience 90 s (was 30 s).
- `checkPending()` (Main.qml:6863) reads an unanswered change back every 15 s for up to 12 min
  (`Logic.changeFollowStep`, logic.mjs:6399), then ends with the plain result and its transaction
  when known (`Logic.changeDoneLine`: "Saved the profile of jef. Transaction 1a2b3c4d…9f8e, in
  Activity."), or a plain "No sign of … after 12 minutes" line.
- The registration commit: see item 1 (followed, ends in the Names row).
- Paid jobs (`boardCheckJob`, Main.qml:7938) end with their transaction too when the job gives it.
- When a followed change ends, the name is read back only if it is still on screen, so a late
  result never replaces the page the person moved to.
- Side effect to know: `busy` can now last up to 12 minutes for a save the wallet didn't answer;
  other changes are refused meanwhile with a plain "Wait a moment: … is still being confirmed".

## MEDIUM

### 3. Send LEZ fee lines

- One fee line for both sheets, `Logic.sendFeeLine` (logic.mjs:6431): about = the storage base fee
  (the execution one if a quote lacks it) × 554 billed bytes (`PUBLIC_TRANSFER_UNITS`: 4,432 paid at
  base 8 on 9 Dec, account and name sends alike; the transfer's gas limit was 0, so it is bytes),
  plus the quote's "at most", "It comes on top of the amount." Wallet Send uses it
  (`sendFee()`, Main.qml:4934) and the app request sheet too (Main.qml:11571).
- The Public/… sheet had no fee because `feeQuote` hadn't been read: Review now calls `loadFee()`
  and the row shows "Reading the chain's fees…" instead of disappearing. Row label is now
  "Network fee" on both.
- A name's sheet shows "Its account: Public/…" (with Copy), resolved when Review is pressed
  (`resolveSendName`, Main.qml:4944; row at Main.qml:16009). A name with no public account says
  so on the sheet.
- Also: a new Review clears the last send's red line (Main.qml:4877, item 17), and a mempool
  "nonce N is already pending" refusal is said plainly (`Logic.jobProblem`, logic.mjs:145).
- Not changed: the names CLI's own `about 8000` for a public transfer (cli/). The app no longer
  shows it; if the CLI's estimate should change too, that's `cli/` (not touched).

### 4. Activity: tx hashes, openable rows, saves listed

- Module: `cli::job_tx_hash` (cli.rs:1346, test cli.rs:3630) reads the last `submitted <64 hex>`
  (names CLI) or `Transaction hash is <64 hex>` (the wallet's transfer) from a job's log; not
  `submitted deposit …`. `settle_entries` stores it as `hash` when a LEZ job settles
  (lib.rs:6320), and once for rows settled earlier without one while their log is still kept
  (lib.rs:6381, marks `hash_read`). The app's rows already open on `hash` (`Logic.activityTx`).
- Module: profile, entry and page saves are logged (`change_logged` / `change_name_logged`,
  lib.rs:5593/5618; used by `set_text`, `set_profile`, `set_page`, lib.rs:7373/7387/7396) as
  `name_text` / `name_profile` / `name_page` with `from`, `hash`, `fee`, `state: done`. They pay
  only their fee in the balance diff (activity.rs:263). App lines for them: logic.mjs:967.

### 5. False "Arrived +<whole balance>"

Found on the Mini (nw1 run's activity.json): the run started from a profile copied on 7 Dec whose
marks were 2,852,652 (4gqT…) and 0 (7nKj…). The first complete balance read of the run happened
right after the first send, so the whole difference since 7 Dec (the accounts were topped up in
between) was logged as arriving "5 min ago": 390,790,173 − (2,852,652 − 1,004,432) = 388,941,953
and 178,945,305 − (0 + 1,000,000) = 177,945,305. The money did arrive, but days earlier.

- **Jef's choice (follow-up commit): money that arrives while Names is closed gets one honest row.**
  The module keeps when each balance mark was last confirmed, in `activity-seen.json` next to
  activity.json (`{dir, at: {mark key: seconds}}`, refreshed on a change or at most every 5 min
  while unchanged; moved with the marks by `move_marks`). The first read of an account in a module
  run (`NOTED_THIS_RUN`):
  - with a mark and a last-seen time written in this same folder: a rise the logged entries since
    then don't explain is one `arrived` row with `while_closed: true` and `since` (the last-seen
    time); the app titles it "Arrived while Names was closed" and adds "between 9 Dec 11:47 and
    10 Dec 09:02" (local time, `Logic.whenShown`);
  - with no mark, or no last-seen time, or times written in another folder (a fresh profile, a
    profile from an older version, a copied profile such as the test round's): nothing is told,
    the mark is only set. The test round's case gives no row.
  - Decreases nothing explains: no row (as before). Within a session, rises are told as before.
  - Tests (activity.rs, uncompiled): `a_fresh_profile_tells_nothing_on_its_first_read`,
    `money_that_came_while_names_was_closed_is_one_labelled_row`,
    `a_rise_a_logged_receive_explains_is_no_extra_row`, `a_copied_profile_has_no_baseline`
    (plus `the_first_read_in_a_run_against_an_older_mark_is_no_arrival`). App line: logic.mjs
    `activityLine` case "arrived"; node checks in logic.test.mjs.
- activity.rs:444: a read begun before an entry was made moves no mark (a re-read noted after a
  send was logged could otherwise count the send against a balance that didn't show it yet, and
  the next read took a payment to one's own account for money that arrived). Only an `at` in
  seconds is compared: the re-sign rows are kept in milliseconds (lib.rs `resign`), and one would
  otherwise hold its account's mark for good (test `an_entry_in_milliseconds_never_holds_a_mark`).
- Tests: activity.rs:1223, 1237, 1251 (uncompiled).

### 6. Receive with a QR code

- Wallet home (LEZ 0.4) has a Receive button (Main.qml:13728) → the Receive screen's new card
  (Main.qml:16187): the public account in full (selectable), Copy (says "Copied") and "Copy the
  code", a QR code, the initial key, and one tab per token added with Add a token (its own
  account, `lez:<id>?token=<definition>`).
- The QR is made in the app: new `basecamp/qml/qr.mjs` (byte mode, level M, versions 1–40, mask
  by penalty; Nayuki's algorithm). Checked module-for-module against qrcode-generator 2.0.4 for
  versions 1, 4, 6, 13 and 29 when written; the tests pin two codes by hash. Not the bridge
  module's rows: that module has no "QR of any text" method, and adding the `qrcodegen` crate to
  the names module would change Cargo.lock for a nix build I can't run here.
- Copy feedback everywhere: `copy()` sets `copiedWhat` for 2.5 s (Main.qml:7127, one new Timer)
  and every Copy link with a fixed label, and Fact's Copy, says "Copied" where it was pressed.

### 7. Network switch

- `NETWORK_CHOICES` marks LEZ 0.3 `retired` (logic.mjs:1476): shown "· retired", dimmed.
- A click on a built-in network no longer switches: it asks first (`netConfirm`, Main.qml:4065)
  with `Logic.networkSwitchLine` (logic.mjs:6474) saying what changes, then "Switch to …" /
  "Stay on …" (for the retired one, Stay is the strong button).
- Footer: `networkName()` (Main.qml:7441) says "LEZ 0.3 · old testnet" on 0.3 and the custom
  network's name on a custom one (it said "LEZ testnet" from the sequencer URL).

### 8. Bridge check words

Settings → Bridge (Main.qml:19399): a "Check words" Fact at normal size, with "The bridge's check
words: they match the bridge's web page. They're public, not a secret and not a recovery phrase."

### 9. Get LEZ

- Renamed "Bridge LEZ from Logos" (home button/link Main.qml:14821, the Bridge card's heading,
  and the hints that pointed to "Wallet → Get LEZ").
- Node not running (`blockchain_module isn't loaded` / not answering): neutral line with the one
  step, `Logic.CHAIN_NODE_DOWN_LINE` (Main.qml:14909, logic.mjs:6462); other node errors stay red.

### 10. Registration fee

- `CALL_CYCLES.register` 293,600 and `commit` 28,800 (logic.mjs:1341): measured 9 Dec on registry
  v8 (230,088 + 2,118,576 at base 8), so the panel says "about 2,349,000, for both steps".
- `uncheckedLine` (logic.mjs:2653) no longer shows the tool's cap ("at most 48.94M"): one figure.

### 11. Messages offline

- Module: `msg_status` gains `presence` (`up` / `down` / `unknown`, msg.rs:1251).
- `Logic.msgOfflineLine` (logic.mjs:5649), shown under the header (Main.qml:14240): delivery_module
  not running → restart Basecamp, or reinstall Names; the node's own error; or not connected yet
  (what you write waits).
- `Logic.msgStateInfo(msg, netState)` (logic.mjs:5809, Main.qml:14539): a message the node took
  while the header isn't Online says "Handed to the messaging node", not "Sent".

### 12. Layout at 700 and 390

The common cause: Search, Profile and Settings sat in a column with 56 px margins each side
(about 180 px left at 700). Changes:

- `narrowContent` (Main.qml:298): page column under 520 px (true at 700 and 390).
- Search/Profile/Settings and the posts page: 16 px margins on a narrow page (`id: plate`,
  Main.qml:18775). Messages: 16 px margins.
- `Fact` (Main.qml:12835) is a GridLayout: on a narrow page its label sits above the value (Linked
  NFT, Vesting From/To, sheets with the default label width). Facts given a narrower label keep
  their row (the approval sheet's 0.21.5 layout is unchanged).
- `Card` pads 14 instead of 26 on a narrow page (Main.qml:12259).
- Search result: avatar 64 px and the name 30 px, wrapping instead of "• • •" (Main.qml:20493);
  Message/Pay/Follow wrap. Free name: heading wraps, "Available" wraps (Main.qml:20147).
  Account rows elide the ID in the middle and keep the balance.
- Edit: the tabs and Save profile wrap (Main.qml:20859); the form and "How others see it" are one
  column on a narrow page (Main.qml:20885); each field's label sits above it (Main.qml:20905);
  colour swatches wrap.
- Messages: the "Go to Names" / "Turn on" button goes under the words; the conversation list and
  an open conversation take turns, with "‹ Conversations" (Main.qml:14369).
- Activity: up to 6 lines on a narrow page so "… ago" isn't cut (Main.qml:11236).
- Collectibles: the NFT program ID field gets its own line (Main.qml:13806).
- Settings → Network: option titles wrap. The Names list rows wrap (Main.qml:16631).
- **Not verified by render.** Please run the 700/390 renders; the places to look first are the
  Edit form, Search with a taken name, Settings and Messages.

## LOW

### 13. Search

- "Taken: registered to someone else." under a held name (Main.qml:20542).
- The first payer for a free name is one that can afford it (`onRegShortfallChanged`,
  Main.qml:45, `Logic.affordableIndex`); once per name, the person's own pick stays. If none can,
  the existing shortfall line says so. Note the "needed" figure includes the tool's reveal cap
  (as the module's own precheck does).
- "Reading <name>…" is cleared when the read answers (Main.qml:6493).

### 14. Watch

- Watching one of the wallet's own accounts says "That's one of your own accounts: Assets already
  shows it, so there's nothing to watch." and isn't stored (`bridgeNetWatch`, Main.qml:3993).
  Every press answers ("Adding it…" → "Watching it…").
- Own accounts left in the watch list by an earlier version are listed with "Take it off the list".
- Each watched account shows its balance on the Watch tab (`Logic.watchedBalanceLine`,
  Main.qml:15532).

### 15. Names tab and Profile

- Each name's row says "Permanent" / "Held until <date>" / grace / lapsed, from `resolve`
  (`nameTerms`, `Logic.nameTermLine`, Main.qml:16663).
- Profile with no name opens the Profile page with a "Register a name first" card at its top and
  a Register button (Main.qml:18788), not a red line under Names.

### 16. Bridge "Show the plan", Advanced wording

- Show the plan is pressable once an amount is typed; what's missing (node key, wallet) is said on
  press (Main.qml:14994).
- Wallet files: on LEZ 0.4 only the "Not used on this chain … Nothing to set here." line; fields
  and "Use this wallet" only on 0.3 (Main.qml:19864).
- names CLI: "In use now: the tool and wallet folder below… Change them only to use another…"
  (Main.qml:19889), not "Leave these blank" over filled fields.

### 17. Stale lines

- `say(…, "working")` (an action starting) clears finished lines: done registration results
  ("nwtest5337 is yours."), the main-name note and the Watch note (`clearFinishedLines`,
  Main.qml:538). Problems with their own Retry/Dismiss stay.
- Send: a new Review clears the previous send's line (Main.qml:4877).

## Versions

App 0.21.6 (basecamp/metadata.json, `appVersion`), module 0.21.6 (basecamp-module/metadata.json,
`MODULE_VERSION` lib.rs:2302), app depends on `names >=0.21.6`, `neededModule` 0.21.6. What's new
updated. AGENTS.md has a short note on the Activity rule and the in-app QR.

## Unsure / please check

- Rust (uncompiled): `change_logged` / `change_name_logged` (closure and borrow shapes copied from
  `change` / `change_name`), the static `Mutex<BTreeSet>` in activity.rs, the backfill loop in
  `settle_entries`, `peer::Presence` match in msg.rs. Run `cargo test` in rust-lib: new tests are
  in activity.rs and cli.rs.
- The hash backfill (item 4) loads and saves activity.json once per old row, once ever (it marks
  `hash_read`); fine for the 500-row cap, but it could batch.
- `PUBLIC_TRANSFER_UNITS` (554) is one measurement; if the testnet's message size for a transfer
  changes, so does the estimate. The quote's "at most" stays as the CLI gives it.
- QML: the Fact change (RowLayout → GridLayout) touches every sheet; the profile form rows became
  GridLayouts. Render 1280, 700 and 390 before release.
