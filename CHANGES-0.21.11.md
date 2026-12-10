# Names 0.21.11 (app only; module stays 0.21.10): fixes from round 7

Round 7 rechecked 0.21.10 on the official LEZ v0.4.1 testnet (scratchpad nt9). Confirmed:
- Module 0.21.10 loads.
- A new Register drops the old red line at once.
- A registration's Activity rows are right (no false "Arrived", no "Reveal refused").
- The sheet matched the chain (fees 2,348,576 against "about 2,349,000").
- Send's From shows the whole id at 390.

## Fixed
- **A Register waiting for its block was dropped when a Send from the same account got in first.** "nonce … is already pending" was taken as a failure ("wasn't registered"). It is now asked again every 15 seconds until the earlier change has landed.
- **Search kept "Available" and a live Register for a name the wallet had just registered.** A press would have paid a commit fee. Search now reads the name again once the wallet holds it, and the Register buttons are off for a name the wallet holds.
- **The first Pay from this in a session sent Settings to the top.** The line was measured before the list was laid out. It is now brought into view once laid out, and the page never jumps to the top.

## Known, not changed
- My names can list a new name some minutes after it is registered while the wallet is busy catching up.
- One name's "held until" line was missing after a re-read.
