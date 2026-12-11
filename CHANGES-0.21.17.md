# Names 0.21.17 (app, module and names tool): files up to 128 MiB, empty accounts left out of the balance list, two fixes to 0.21.16's upload turns

This build replaces 0.21.16, which is installed on both Basecamps. Everything in CHANGES-0.21.16.md still holds.

## New
- **ChunkTech stores files up to 128 MiB (module, ChunkTech app 0.3.2).** The gateway and LNS Browser 0.5.10 read lez-chunk files up to 128 MiB, but the module refused anything over 8 MiB. The limit is now 128 MiB a file, and 128 MiB a folder in all (it was 32 MiB). At 64 KiB a piece, a 128 MiB file is 2,048 pieces, within the format's 4,096. The names tool holds the file, its pieces and its zstd form in memory while it stores it, about 400 MB at the limit. Zstd at level 19 takes about a minute on a big compressible file. The approval sheet's plan gives up after 20 s and shows a rough fee instead. ChunkTech's texts now say the limit from its constants, and it asks for Names 0.21.17.
- **The balance list leaves out accounts that hold nothing (app).** Jef: "we should hide empy wallets. there is zero point to show 10 rows of 0." On the LEZ 0.4 Assets card, an account with no LEZ and no tokens is no longer listed, whether private or public, and no line counts them. The main (Pays) account always stays, even at 0, so the list is never blank and Receive works. An account not read yet stays. Send's From, Sign with, the Accounts tab and Settings > Accounts still list every account. The old "Nothing on this network for N other public accounts · Show them" line is gone.

## Fixed (from 0.21.16)
- **A paused upload went silent while the Send held the account (names tool).** It said "paused" only while the Send was asking for the turn. Once the Send had the turn and waited for its block (2 minutes in the live check), the upload said nothing. Two problems followed:
  - The 5-minute stall guard could stop an upload behind a slow Send.
  - A Send that took a free turn before the upload's first batch never paused it, so the Send's amount was counted in the upload's fee.
  
  Another run holding the account now counts as paused, said every minute.
- **A long upload lost its "takes turns" line (module).** The check read the log's last 256 KB, and an upload's start line is its first line. A big upload's log pushes the start line out of that tail, which turned the same-account Send back into a refusal mid-upload. Finding how an upload that ended while Basecamp was closed went had the same problem. The start line is now read from the log's head. An upload ended unwatched is judged by its job's name, from the end of its log; a folder's upload, which runs inside the module, is taken as stopped.
- **"Waiting for the upload to pause (a few seconds)" (names tool, module).** In the live check the Send waited 74 s, because the batch in flight had to land in a block first. It now says "(up to a minute)".
- **A changed file stored again under the same name could never resume (module).** Upload progress was keyed by path, size and account. A file edited in place, with the same size, then met the names tool's refusal of progress kept for other bytes, every time. The key now includes the file's modification time.
- **On the Mini, 0.21.16's turns never ran (module).** Its names tool is the proving tool downloaded for private claims (names 0.21.0), and installing the bundled tool kept it, so every job ran on 0.21.0. That tool has neither account turns nor `register --commit-only`. A Send from an uploading account was still refused, and ChunkTech registrations held the wallet as one job. Now the bundled tool goes beside a kept proving tool (`bin/names-lez04-public`), and public work runs on it when it is newer: Send, uploads, ChunkTech commit/reveal/point, and Make main. Private proving stays on the proving tool. The version is kept at install. While a restarted module still reads it, a public job gets the busy answer and is asked again; it never falls back to the proving tool. The MacBook already ran the bundled tool.
- **A 128 MiB upload would have been stopped at 45 minutes (module).** Every job had 45 minutes, and a 128 MiB file is about 2,048 pieces: about 4 hours on the testnet, at roughly 8 pieces a minute. An upload now has 12 hours. A stuck one is still stopped after 5 minutes of silence.
- **The Names app's upload row didn't say it was paused (app).** It drew its own counts and ignored the module's "Paused for your Send" line. It shows that line now.

## Checked
- **Live, official LEZ v0.4.1 testnet: a 12 MiB file**, over the old 8 MiB limit, with the 0.21.17 names tool on the test wallet copy.
  - 192 pieces, then the manifest (tx c66c2ad0…9a03, block 13582). CID zz3MgqSM58niEz6yqc4LHNGaaxcFXP9sZjSQvV7VLD3o5UEPiS3k6.
  - It took 10:27:34–11:04:00, including about 7 minutes paused for the registration below. The fee was 272,370,214 LEZ.
  - `names chunk get` read it back; sha256 7769d2a5… matches the file's.
  - At that rate a 128 MiB file costs about 2.9B LEZ and takes about 4 hours.
- **Live, official LEZ v0.4.1 testnet: a ChunkTech-style registration in two steps, beside an upload from the same account.** This used the 0.21.17 names tool on a copy of the vest111 test wallet, account 4gqT…xwND.
  - `register --commit-only nwturn103823` waited for the upload's batch to land, then took the turn at 10:40:18. Its commit (tx 588c877b…0acd) landed in block 13562 at 10:43:19.
  - The upload was paused 10:40:17–10:43:19, with a heartbeat every minute.
  - During the 5-minute wait nothing held the account, and the upload went on.
  - `register --wait` resumed the kept commitment and took the turn at 10:47:58. Its reveal (tx 98781910…8a48) landed in block 13568 at 10:51:37, and the name is registered.
- A module test: a module opened again after Basecamp quit during a ChunkTech registration's wait sends the reveal at its first refresh and points the name.

## Known limits
- After Basecamp quits during a registration's wait, the reveal waits until Names or ChunkTech is open again and reads its requests. The commitment stays usable for 24 hours.
- ChunkTech's own upload line doesn't say "Paused for your Send" yet, but the Names app's does.
