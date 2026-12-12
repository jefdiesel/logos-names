# ChunkTech

Store a file or folder permanently on LEZ via `lez-chunk` (format v2) and point an LNS name at it.

ChunkTech consists of:
- `core/` (`chunktech_core` v0.1.0): Rust library + Basecamp core module owning chunking, zstd compression, `lez-chunk` v2 instructions, `# lns-links/1` folder lists, pending upload tracking, and `cid` text record payloads.
- `qml/` (`chunktech` v0.4.0): QML UI that calls `chunktech_core` for all upload preparation and asks Names Wallet to sign via Names' frozen generic Wallet API v1 (`capabilities`, `request_access`, `propose_calls`, `propose_set_text`, `request_status`, `cancel_request`).

ChunkTech never touches wallet keys and can evolve and release independently of Names Wallet.

## Tests

```sh
node apps/chunktech/logic.test.mjs
```
