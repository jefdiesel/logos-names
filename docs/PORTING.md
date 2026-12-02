# Moving your LNS name to the official testnet

LNS names now live on Logos's official LEZ testnet (LEZ v0.4.1), in registry
`7UDc3BkLYFtZnzrztiui4zZidXAcGYg1LVGbk3xqTB3U`. Names from the earlier test networks came
over for free. This page says what was carried, and how you take your name.

## The rules

1. **Carrying a name over is free.** Every name we could confirm on an earlier registry was
   registered again on the new one, **permanently**, with no registration fee. Only new
   names pay. The prices stop squatting; they are not there to charge people who were here first.
2. **What came over:** the 36 names in our test network's registry
   (`6Yxj5k8AiuBSuMAYVQFGrYKjJGUSSaWWgoB9D9XXN3gA` at `https://lez.nameswallet.app/`), and the
   3 names from the closed 0.3 testnet registry (`38jEfVV1RCyMzu1FGbYcCn5FqxCxKyY58VgzjruAh2gq`)
   that a saved copy of that chain confirms. Each comes with its profile and its site link.
   Names registered on the 0.3 testnet after that copy was taken (2026-11-01) can't be
   confirmed and were not carried. Their holders can register them like any new name.
3. **Who holds it until you take it:** the registry's admin
   (`GsuzcZu1BZ1Awx2VYZs6cpGxZE9oAty7GwZmNTc4iy8F`). An account id from the earlier
   networks can't be used on LEZ v0.4.1, because the same key gives a different account id
   there. So a name can't simply be left with its old holder.
4. **How you take it:** from the wallet that holds the name on our test network, set the
   text `handover` on your name to your new account id on the official testnet. A watcher
   checks every minute and transfers the name, with its NFT, to that account. Only the
   holder can change a name's text, so this proves the name is yours. Nobody approves it
   by hand.

   With the names CLI:
   ```
   LOGOS_NAMES_RPC=https://lez.nameswallet.app/ LOGOS_NAMES_PROGRAM=6Yxj5k8AiuBSuMAYVQFGrYKjJGUSSaWWgoB9D9XXN3gA names set-text <name> handover <your new account id>
   ```
   In the Names Wallet (0.19 on), it is the button **Move my names to the official testnet**.
5. **Names from the closed 0.3 testnet** can't be taken this way, because that chain is
   gone. Ask on the Logos Discord, naming the name and your new account id.
6. **Every version until mainnet works the same way.** At the next LEZ version, the names
   in this registry are carried over again for free. A name that wasn't carried into one
   version is not carried into the next.

## Checks you can run

- The list of carried names is fixed by the claims root
  `6d1a872159e62ff83982c64434def6d6e87e0f12d3344f8aa8fd277e617e7ccd`, set in the registry's
  settings (claims open until 2026-12-09 00:00 UTC). The kit that rebuilds it from the old
  chain is `deploy/migrate/` (RUNBOOK §8).
- `names resolve <name>` against `https://testnet.lez.logos.co` shows who holds a name now.
