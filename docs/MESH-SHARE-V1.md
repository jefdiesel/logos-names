# Names mesh share v1: Basecamp as the share node for nearby phones

Asked by Jef 2026-12-26: a setting in Names Wallet (Basecamp) so the computer shares its network with
nearby phones, or runs a local node with no internet for them. Branch `names-mesh`, from main (0.25.2).

## The setting
Settings, next to "Your phone": **Nearby phones**, one choice, default Off.
- **Off**: nothing starts, nothing changes. Upgrading never turns it on.
- **Share my network**: the usual online nodes; nearby phones connect through this computer.
- **Local only**: both nodes run with no internet peers.
When on: the pairing QR, each node's state, how many devices of the Wi-Fi are connected, Stop. Every click gives feedback.

## Proven on 2026-12-26 (Mini, isolated logosctl sessions, /Volumes/exos162/logos/neon-build-pc/mesh-share)
- blockchain_module 0.4.4: a config made with `initial_peers: []` starts with 0 peers. An ONLINE node dialed it:
  1 peer, `discovered_peers` empty, so it was not pulled onto the internet (watched about 1 minute only).
- delivery_module 0.4.0 with LOCAL_CFG below: a stand-in phone and the module exchanged one message each way;
  the only TCP connections were the two stand-ins. RLN state "Disabled".
- `getNodeInfo("MyPeerId")` and `getNodeInfo("MyMultiaddresses")` (comma separated) give what the QR needs.
- An online phone attached to a local-only computer passes local messages on to the internet (they are encrypted).
NOT proven: a real phone, the QR, delivery_module 0.4.2, RLN-on relaying a phone's proofless message (Share mode).

LOCAL_CFG = {"mode":"Core","preset":"","clusterId":2,"numShardsInNetwork":8,"shard":[7],"maxMessageSize":"150KiB",
"discv5Discovery":false,"enableKadDiscovery":false,"rendezvous":false,"reliabilityEnabled":true,"mix":false,
"rlnRelay":false,"tcpPort":<port>,"nat":"none","filter":false,"lightpush":false,"entryNodes":[]}

## Rules from the module sources
- blockchain_module: `stop` then `start(other config)` works. Local only uses its OWN file, `user_config_local.yaml`,
  beside the normal one (same keystore, same state folder). NEVER edit, move or rewrite `user_config.yaml` or the
  keystore, never call `purge_state`. If neither file exists, make one with `generate_user_config`.
- A node somebody else started: Share mode uses it as it is. Local only must ask before stopping it (mining stops).
- delivery_module: after `createNode` a second one is refused ("Context already initialized") until the module is
  reloaded; `stop` does not release it. So a changed messaging mode takes effect when Basecamp is reopened: say so
  plainly, show which mode really runs, and never show Local only as active while the online node runs.
  Never call `start` twice (msg.rs START_GRACE).
- Share mode = DELIVERY_NODE_CFG with a fixed tcpPort instead of 0. Off = today's config byte for byte.
- If the fixed port is taken, pick another and put the real one (read back) in the QR.

## QR: exactly the phone's MeshQr v1 (android MeshQr.kt; unknown fields are refused)
{"v":1,"node":"<chain peer id>","waku":"<messaging peer id>","addrs":{"node":["/ip4/<ip>/udp/<port>/quic-v1"],
"waku":["/ip4/<ip>/tcp/<port>"]},"dev":"<computer name>"}  At most 2048 bytes, 8 addresses each; dev at most 40
characters, letters digits and " -_.()+".
- `node` is required and the phone waits for that node, so show no QR until the chain node runs.
- Include `waku` only when messaging runs in the chosen mode; otherwise the phone's 90 s check fails the whole pair.
- Only private IPv4 addresses of real interfaces: no loopback, no 100.64/10 (Tailscale), no public address.
- Port the MeshQr.kt decode rules into the tests and check every code made against them.

## Being found again
Announce `_logosmesh._udp` by mDNS with TXT v=1, n, np, w, wp (MeshDiscovery.kt buildTxt), only while on.

## Words the screen must have
- Off by default, with the disk cost before the first start: the chain takes several GB and grows.
- Phones must be on the same Wi-Fi. Anyone on that Wi-Fi can connect to these nodes, not just paired phones
  (Basecamp's node has no peer gate): use it only on your own Wi-Fi.
- Local only: covers the node and messages, not the rest of the computer. Phones get only the blocks this computer
  already has. Names, balances and sends on LEZ still need the internet.

## Module methods (Names app only, string arguments, feature flag `mesh_share`)
`mesh_status()`, `mesh_set(mode, confirm)` with mode off|share|local, `mesh_qr()`.

## Not on Jef's real Basecamps
Neither the MacBook nor the Mini runs a chain node (disk, 2026-12-16). Test only in headless copies on
/Volumes/exos162 or on the mbp. Turning it on for real is Jef's choice.

## Added 2026-12-26: the computer's own Wi-Fi
On hold: the app hides it (`meshOwnWifi: false` in Main.qml). Not tried with a real phone; the module part stays.
- `mesh_wifi(name, pass)`: kept with the mode; an empty name forgets it. `mesh_status.wifi` is `{name, on}`, never the password.
- On: a private address on `bridge100` or up (macOS Internet Sharing), or 10.42.x.1 on a Wi-Fi interface (NetworkManager).
- Only then the code has `wifi: {ssid, pass}`, and only the addresses on that network. The phone app joins it as it joins a phone's.
- A node that is too busy to take calls while it catches up on blocks still answers on its own address: it stays "running" until 3 looks in a row miss it.
