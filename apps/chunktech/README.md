# ChunkTech

Store a file permanently on LEZ via `lez-chunk` and point an LNS name at it.

ChunkTech is a pure-QML Basecamp app built on the Names Wallet Provider SDK (`names >= 0.19.9`). It never touches wallet keys:

1. **Choose a file** (up to 8 MiB) and press **Store on LEZ**. Names Wallet inspects the file, shows the filename, size, piece count, MIME type, approximate fee, and paying account, and asks you to approve.
2. **Watch progress** (`Piece 3 of 16 stored…`) until the manifest transaction lands and returns the file's permanent address (`lezchunk:<64 hex>`), ready to copy.
3. **Register a name for it?** Type an LNS name (e.g. `mycat`) to point its `chunk` text record at the file. If your wallet already holds the name, one step sets `chunk`. If the name is free, two steps register it for 1 year and then set `chunk`. Once done, `lns://<name>` opens your file in the LNS Browser.

## Tests

```sh
node names/apps/chunktech/logic.test.mjs
```
