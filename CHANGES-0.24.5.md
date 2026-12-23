# Names 0.24.5 (app and module): a new name gets its messaging pass at registration

Built on Names 0.24.4 (`8b9eba9d`, one shared prover). Everything in CHANGES-0.24.4.md still holds.

## New
- **"Turn on messages" on the register sheet, ticked by default.** When you register a name, the box "Turn on messages
  (gets this computer a messaging pass)" starts ticked. If this wallet has no main name yet, the box also says the new
  name becomes your main name and what that may cost (the same fee quote as Make main).
- **Messages turn on by themselves when the name lands.** With the box ticked, once the registration is done the app
  turns messages on for the new name (the same steps as Turn on messages), so this computer asks for a messaging pass.
  With no main name yet, the new name is also made your main name.
- **The pass shows under the registration result and updates by itself:** "Messaging pass: asking…", then
  "Messaging pass: confirming…" (amber) while the pass waits on the chain, then "Messaging pass: ready (N messages per
  10 minutes)". It stops checking when the pass is ready or needs you (needs funds, refused).
- **Same words in Messages.** The pass line at the top of Messages uses the same asking / confirming / ready words and
  shows "confirming…" whenever the messaging pass is waiting on the chain.

## Unchanged on purpose
- **Untick the box and nothing starts:** no messaging node, no pass request (the 0.21.18 privacy rule).
- **A wallet that already has a main name keeps it.** Registering another name with the box ticked turns messages on
  for the new name and leaves your main name as it is.

## Known limits
- Our own free-pass service still has no public address unless `NAMES_RLN_ALLOCATOR` is set: as before, Logos's
  public free allocators are asked first; if none gives a pass, the line shows Needs funds (or Refused) with Try again.
- Making the new name your main name is an on-chain change and costs a small fee, shown on the box before you register.
- The 0.24.4 known limits still hold.

## Tested
(filled in after the test round on the signed files)
