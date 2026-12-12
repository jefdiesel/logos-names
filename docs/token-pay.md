# Token pay: the registry takes the Names token

Branch `lns-names-pay`. The protocol is in SPEC.md section 8.11 (instructions 27–33, test
vectors in section 10); this page is the rollout and the build.

## What it does

- An admin switch, off by default. While it is off, every LEZ path is byte for byte what the
  live registry does (`native_payment_paths_are_byte_for_byte_the_live_registry` pins the
  borsh of every native Register/Renew/Buy/BuySubname/Configure/SetPrice/SetPremium response,
  taken from the live source 12c44637 before any change).
- On (`settings.mode == 2`): Register, Renew and Buy in LEZ are refused; RegisterWithToken,
  RenewWithToken, BuyWithToken and BuySubnameWithToken pay in the token through Logos's ATA
  program. Fees, re-release premiums and the 2.5% resale cut go to `route.treasury`'s holding.
- The route (ATA program, token program, Names definition, treasury) and the token prices live
  in the NamesPay PDA (seed `sha256("logos-names/v8/names-pay")`). Starting prices are the LEZ
  table (`DEFAULT_PRICES`) and `DEFAULT_PREMIUM_START`, read as whole Names (0 decimals).

## Rollout (in place, no migration)

1. Build the new registry guest reproducibly (below) and upgrade the registry in place. The
   switch is off: nothing changes for anyone.
2. Clients ship the `*WithToken` instructions and the payment actors (SPEC 8.11).
3. Clients also declare settings on a paid LEZ `BuySubname` (the live code accepts it).
4. On switch-on day: upgrade 2 (`lns-names-pay-2`, paid LEZ `BuySubname` refused while on),
   then the admin switches it on:
   `SetTokenPay { route: { ata_program: CvZx4r…, token_program: FWX7CE…aK2Y, definition: F21heg…XEnk, treasury }, enabled: true }`,
   declaring settings and NamesPay, signed by the admin. Check the three ids against the chain
   first. `SetTokenPrices` / `SetTokenPremium` adjust; `enabled: false` goes back to LEZ.

## Reproducible guest build

Only the registry guest changes; lez_nft does not. Same recipe as the RUNBOOK (section 1):

1. Make a build-only branch: this tree at the commit to deploy, plus the lez_nft tree the live
   NFT program was built from in `vendor/lez-nft-v3` (no CLAUDE.md/.claude). Push it as
   `repro/lns-names-pay`; `.github/workflows/lns-repro-images.yml` builds both guests twice in
   `risczero/risc0-guest-builder:r0.1.97.0@sha256:7ae0a27f…4468` on two fresh runners and
   compares them. Or, on a linux/amd64 machine with Docker:
   ```
   deploy/repro-build.sh --nft-src <lez_nft tree> --out <dir>
   ```
   twice into two folders (`docker builder prune -af` between), then `diff` the two
   `expected-image-ids.txt`.
2. `nft_image_id` must come out unchanged (the live NFT program). Put the new
   `registry_image_id` and `registry_elf_sha256` in `deploy/expected-image-ids.txt`; the
   upgrade sends only that ELF.
3. Native builds (no Docker) are for tests only: `cargo test --locked -p names_core` and the
   engine test below.

## Tests

- `cargo test --locked -p names_core`: the mock harness has an ATA + token program
  (`handle_mock_ata`, with the token program's checks); 32 token tests plus the native goldens.
- `tools/engine-test`: a token phase (`src/token_pay.rs`) runs the registry, lez_nft v3 and
  Logos's real token and ATA guests (lez-programs 1a549ea) on the LEZ v0.4.1 state machine.
  Each token instruction's actor list is checked by leaving each actor out in turn. On a
  laptop without `r0vm`, run it in-process:
  ```
  RISC0_SKIP_BUILD_KERNELS=1 cargo run --release --locked --manifest-path tools/engine-test/Cargo.toml --features lee/prove
  ```
  (needs `../lez-nft` next to this repo; `RISC0_SKIP_BUILD_KERNELS` skips the Metal kernels,
  which only proving uses). risc0-build drops `CARGO_HOME` when it builds the guests, so they
  use `$HOME/.cargo` whatever `CARGO_HOME` says: on a laptop whose cargo home is on another
  disk, run it with `HOME` pointing at a folder whose `.cargo` links to that cargo home, or the
  guest builds fill the internal disk.

## Known limits

- Paid LEZ `BuySubname` is closed by **upgrade 2** (branch `lns-names-pay-2`): it declares
  settings and is refused while token pay is on. Today's live code accepts a paid
  `BuySubname` that also declares settings and the NamesPay PDA (checked on the engine against
  12c44637), so clients declare settings from now on, and upgrade 2 ships on switch-on day.
  To repeat the check: `git apply tools/engine-test/live-buysubname-check.patch` in a 12c44637
  checkout and run the engine test; it prints `CHECK … Ok(())` with and without NamesPay PDA
  evidence.
- Deposit-era LEZ deposits still come back in LEZ on `Release` while token pay is on.
- Listing prices and subname sale prices are plain numbers with no currency, and every flip
  reprices them. Switching on (`SetTokenPay { enabled: true }`): every open listing and subname
  sale is bought in Names at the same number (LEZ `Buy` and paid LEZ `BuySubname` are refused).
  Switching off (`SetTokenPay { enabled: false }`): listings and subname sales placed in Names
  are bought in LEZ at the same number. So announce every flip, on or off, before it happens,
  and sellers and parent owners re-list (or cancel) around it.
- Fees go to `route.treasury`, set by `SetTokenPay`, not `settings.treasury`; `Configure`
  does not move it. `route.treasury` gets the treasury's free pass (it registers and renews for
  nothing, like `settings.treasury`), so it must be the existing guarded treasury account,
  never a new or shared one.
- The token premium starts at `DEFAULT_PREMIUM_START` (4,000,000,000 Names), the LEZ number.
- A free `BuySubnameWithToken` (price 0) reads neither the switch nor the route, as LEZ
  `BuySubname` does.
- Paying creates the recipient's holding when it has none (ATA `Create`); the transaction must
  then also declare the token definition. A recipient holding that is not declared fails the
  whole transaction (nothing is paid, no partial credit).
- Private payers (privacy-preserving transactions) are not tested with token pay.
- Clients that read `settings.mode` must accept `2`.
