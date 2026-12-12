# Names 0.21.19 (app, module and names tool): messages run with RLN on, and a name brings a free messaging pass

Built on 0.21.18 (names-privacy-0218). Everything in CHANGES-0.21.18.md still holds.

## New
- **Messages run with RLN on (module).** The delivery node Names starts uses the network preset `logos.test` with Mix off (`msg.rs` `DELIVERY_NODE_CFG`). Every message then carries a rate-limit proof, so messages keep working when the relays start checking them. Before, Names started the node with RLN off; that only worked while relays didn't check, and a node another app had started with RLN on (Chat, Booth, Feedback) made every Names send fail.
- **A messaging pass for this computer (module, app).** Sending with RLN needs an RLN membership on the relay registry: this computer's messaging pass. The node first asks Logos's public free allocators for one by itself. If that stalls for 4 minutes, ends in "needs funds" or fails, Names asks our allocator for the free pass that comes with an LNS name (Jef: "if you reg a name you get RLN included"). The request is signed by the account that holds the main name; two devices per name, a new pair every 90 days and after a transfer.
- **The pass shows at the top of Messages (app):** Active (and how many messages per 10 minutes), In progress, Needs funds (the account to fund and the amount, from the module's fields) or Refused (why, in plain words), with Try again where it helps.
- **A send that fails for RLN says so (module):** "Not sent: this computer has no messaging pass yet…" or "…reached its messaging limit for these 10 minutes…", with Retry, instead of the network's raw words.
- **`names rln-auth <name> --action <hex> [--device N]` (names tool):** signs a request for the free pass with the holder account's current key (LEZ v0.4.1 changes it every transaction) and prints the payload. Nothing is sent. The module's new `produce_auth` runs it, only for `membership_allocation_client_module` and only while Names itself has a request open (4 minutes, 6 signatures).

## Notes
- With 0.21.18's privacy rule the messaging node starts only when messages are on or Messages is opened, so a registration alone doesn't start it. The pass is asked for as soon as the node runs, with the main name.
- A main name held by a private account can't sign for the free pass; that computer keeps the public allocators' pass, or pays for one.
- **Our allocator has no public address yet, so outside users get no fallback in this build.** It runs on the Mac mini (peer `16Uiu2HAmScXJG1bri59NrKc3Z4RERt9q2zSsveedt1dhqrM7Ghf1`) and speaks libp2p over plain TCP; no public TCP address is decided (no router port forward; a Cloudflare tunnel can't carry it to a stock client). `NAMES_RLN_ALLOCATOR=<peer>@<multiaddr>` names it (tests on the Mini). Without it, a computer whose public free pass doesn't come shows Needs funds, saying the free-pass service isn't reachable from here yet.
- **Sends wait for the pass (module).** With RLN on and no usable pass yet, a message waits instead of being sent and failing; it goes out once the pass is active.

## Checked
(see the end of this file)
