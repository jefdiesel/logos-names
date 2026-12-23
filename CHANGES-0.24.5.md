# Names 0.24.5 (app and module): Turn on messages at registration

Built on Names 0.24.4 (`8b9eba9d`, one shared prover). Everything in CHANGES-0.24.4.md still holds. The names tool
inside stays 0.24.4 (unchanged).

## New
- **"Turn on messages" on the register sheet, ticked by default.** When you register a name, the box "Turn on messages
  (gets this computer a messaging pass)" starts ticked. If Names on this computer has no main name yet, the box also
  says the new name becomes your main name and what that may cost (the same fee quote as Make main). The main name is
  kept per computer, so a fresh install starts with none.
- **Messages turn on by themselves when the name lands.** With the box ticked, once the registration is done the app
  turns messages on for the new name (the same steps as Turn on messages), so this computer asks for a messaging pass.
  With no main name yet on this computer, the new name is also made your main name.
- **The pass shows under the registration result and updates by itself:** "Messaging pass: asking…", then
  "Messaging pass: confirming…" (amber), then "Messaging pass: ready (N messages per 10 minutes)". It stops checking
  when the pass is ready or needs you (needs funds, refused).
- **Same words in Messages.** The pass line at the top of Messages uses the same asking / confirming / ready words.

## Unchanged on purpose
- **Untick the box and nothing starts:** no messaging node, no pass request (the 0.21.18 privacy rule).
- **A computer that already has a main name keeps it.** Registering another name with the box ticked turns messages on
  for the new name and leaves the main name as it is.

## Known limits
- **No free pass for outside users today.** In both tests Logos's public free allocators were not found (the RLN
  module's lookups timed out), so the module falls back to a pass this computer pays for itself: the line shows
  Needs funds with the amount (187,800,000 LEZ on 2026-12-23) and Try again. Our own free-pass service works (test S)
  but has no public address yet, so only a computer given `NAMES_RLN_ALLOCATOR` reaches it.
- **"confirming…" can show early.** The RLN module (0.20.3) reports a pass as pending from the start of provisioning.
  Names reads the steps it knows that come before the chain (allocating, delegating, waiting for the wallet, awaiting
  funding) as asking, but in test S "confirming…" still showed for about two minutes before anything was on the chain.
- Making the new name your main name is an on-chain change and costs a small fee, shown on the box before you register.
- The 0.24.4 known limits still hold.

## Tested
Signed files (build commit `236b474e`; names-0.24.5.lgx 086df548…, names_ui-0.24.5.lgx d8774855…) on fresh Basecamp
0.4.2 test copies on the mbp with the funded test wallet, LEZ testnet, delivery_module 0.4.2 and rln_module 0.20.3
from the Logos catalog:
- **Test R, the outside-user path (public allocators only; first build `51ebd676`, same app file):** registered
  `passcheck1223` for 30 days with the box ticked. Step 1 and step 2 went out, "passcheck1223 is yours.", it became the
  main name, messages turned on by themselves, and the pass line went asking → needs funds (187,800,000 LEZ). That run
  also showed "confirming…" during the module's allocator lookup, which build `236b474e` fixes for that step.
- **Test S, our free-pass service (`NAMES_RLN_ALLOCATOR` pointed at the Mac mini over the home network, test only):**
  registered `passcheck1223b` the same way. "passcheck1223b is yours.", main name set, messages on, and the pass line
  went asking → confirming → **ready (100 messages per 10 minutes)**: our allocator got the request at 15:48:27Z and
  registered the pass at leaf 192 at 15:51:50Z. The messaging node started only when the name landed (15:42:57Z).
- No QML errors in either run. The unticked box and "keeps its main name" are covered by the logic tests only.
- Logic tests ALL PASS; Rust: the same failures as before on the Mac mini (too many open files in one long run; each
  passes alone), RLN tests 10/10.
