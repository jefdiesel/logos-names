# ChunkTech

Store a file permanently on LEZ via `lez-chunk` and point an LNS name at it.

ChunkTech is a pure-QML Basecamp app built on the Names Wallet Provider SDK (`names >= 0.19.10`). It never touches wallet keys:

1. **Choose a file** (up to 128 MiB), optionally type an LNS name (before, during, or after the upload), and press **Store on LEZ**. Names Wallet inspects the file, shows the filename, size, piece count and estimated duration (`N pieces, about M min`), MIME type, approximate fee, and paying account, and asks you to approve.
2. **Watch progress** (`2 of 2 sent · 1 in a block · 0:40 so far`) as up to 15 pieces upload concurrently (about one block of data), until the manifest transaction lands and returns the file's permanent `lez-chunk` CID (`z…`), ready to copy.
3. **Register & point a name in parallel.** If you enter a name before or during the upload and the name is free, Names Wallet shows one approval sheet covering both steps, registers the name for 1 year while the file uploads, and sets its `cid` record to the CID (clearing any old `chunk` record in the same transaction) as soon as the upload finishes. Once done, `lns://<name>` opens your file in the LNS Browser.

## Tests

```sh
node names/apps/chunktech/logic.test.mjs
```
