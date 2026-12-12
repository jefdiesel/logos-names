//! Token pay on the real engine: the registry, lez_nft v3 and Logos's token and ATA programs
//! (lez-programs 1a549ea), all real guests, on a fresh state.
//!
//! Covers: the switch (off by default, admin only), LEZ refused while on, a wrong token
//! refused, what happens when the treasury's holding is not declared, the exact actors each
//! token instruction needs (each dropped in turn must fail), tiers/terms/premium, the buy
//! split, the subname price, and switching back off.

use std::collections::{BTreeMap, BTreeSet};

use lee::{
    Authority, GenesisBuilder, PublicAccountEvidence, PublicTransaction,
    program::Program,
    public_transaction::{Message as TxMessage, WitnessSet},
    signature::{INITIAL_KEY_TYPE, Signer},
};
use lee_core::account::{Account, AccountId, Actor, Nonce};
use lez_nft_core as nft;
use names_core::{
    GRACE_MS, Instruction, MIN_COMMIT_AGE_MS, MODE_FEE, MODE_TOKEN, Message, NamesPay, NameId,
    PRICE_TIER_8_PLUS, PUBLIC_MIN_COMMIT_AGE_MS, Paid, SubnameRecord, SubnameSale, TERM_1Y,
    TERM_30D, TERM_5Y, TERM_LENGTHS_MS, TokenRoute, TokenSource, commitment_address,
    commitment_seed, market_bucket_address, market_bucket_seed, bucket_of, names_pay_address,
    names_pay_seed, owner_tag, record_address, rerelease_premium, sale_split, settings_address,
    settings_seed, subname_commitment, subname_page_address, subname_record_address, subname_seeds,
};

use super::{
    DAY, DEPOSIT, FUNDS, PRICES, Registration, Run, T0, Who, short_list, who,
    private::{PrivateAccount, PrivateCall, contains},
};

const NAMES_SUPPLY: u128 = 69_420_000_000;
const PREMIUM_START: u128 = 64_000_000;

/// The payment actors: the payer's ATA actor, its holding, each recipient's holding.
fn payment(route: &TokenRoute, payer: AccountId, recipients: &[AccountId]) -> Vec<Actor> {
    let mut actors = vec![
        Actor::new(payer, route.ata_program),
        Actor::new(route.holding(&payer), route.token_program),
    ];
    actors.extend(recipients.iter().map(|owner| Actor::new(route.holding(owner), route.token_program)));
    actors
}

impl Run {
    /// Sends `bytes` to `root`, signed by every one of `signers`.
    fn try_send_signed(&mut self, signers: &mut [&mut Who], root: Actor, bytes: Vec<u8>, actors: Vec<Actor>, now: u64) -> Result<(), String> {
        let mut public = actors;
        public.push(root);
        let mut seen = BTreeSet::new();
        public.retain(|actor| seen.insert(*actor));
        let ids: BTreeSet<AccountId> = signers.iter().map(|signer| signer.id).collect();
        let nonces: BTreeMap<AccountId, Nonce> = signers.iter().map(|signer| (signer.id, Nonce(signer.nonce))).collect();
        let wanted: BTreeSet<AccountId> = public.iter().map(|actor| actor.account_id).collect();
        let evidence = self
            .seeds
            .iter()
            .map(|(program, seed)| PublicAccountEvidence::Pda { program: *program, seed: *seed })
            .filter(|evidence| evidence.account_id().is_some_and(|id| wanted.contains(&id)))
            .collect();
        let public = public.into_iter().map(|actor| {
            let authority = if ids.contains(&actor.account_id) { Authority::Signer } else { Authority::None };
            (actor, authority)
        });
        let tx = TxMessage::new(root, bytes, public, nonces, None, evidence);
        let keys: Vec<Signer> = signers
            .iter()
            .map(|signer| Signer::new(&signer.secret, Nonce(signer.nonce), INITIAL_KEY_TYPE, INITIAL_KEY_TYPE))
            .collect();
        #[cfg(lez_signs_zone)]
        let witness = WitnessSet::sign(&tx, &self.state.zone(), &keys);
        #[cfg(not(lez_signs_zone))]
        let witness = WitnessSet::sign(&tx, &keys);
        let tx = PublicTransaction::new(tx, witness);
        self.block += 1;
        self.state
            .transition_from_public_transaction(&tx, self.block, now)
            .map(|_| signers.iter_mut().for_each(|signer| signer.nonce += 1))
            .map_err(|error| format!("{error:?}"))
    }

    fn send_signed(&mut self, what: &str, signers: &mut [&mut Who], root: Actor, message: &impl borsh::BorshSerialize, actors: Vec<Actor>, now: u64) {
        let bytes = borsh::to_vec(message).expect("a message");
        self.try_send_signed(signers, root, bytes, actors, now).unwrap_or_else(|error| panic!("{what}: {error}"));
        println!("ok   {what}");
    }

    fn holding_balance(&self, route: &TokenRoute, owner: AccountId) -> Option<u128> {
        let data = self.data(route.holding(&owner), route.token_program);
        match token_core::TokenState::decode(&data) {
            Some(token_core::TokenState::Holding(holding)) => {
                assert_eq!(holding.definition_id, route.definition, "a holding of the route's token");
                Some(holding.balance)
            }
            None => None,
            Some(other) => panic!("not a holding: {other:?}"),
        }
    }

    fn names(&self, route: &TokenRoute, owner: AccountId) -> u128 {
        self.holding_balance(route, owner).unwrap_or(0)
    }

    /// Fails `instruction` once with each of `actors` left out, then sends it with all of them.
    fn needs_exactly(&mut self, what: &str, from: &mut Who, instruction: Instruction, actors: Vec<Actor>, now: u64) {
        let bytes = borsh::to_vec(&Message::Instruction(instruction.clone())).expect("a message");
        for (index, dropped) in actors.iter().enumerate() {
            let mut fewer = actors.clone();
            fewer.remove(index);
            let error = self
                .try_send(from, self.registry, bytes.clone(), fewer, now)
                .expect_err(&format!("{what} without {dropped:?} must fail"));
            assert!(!error.is_empty());
        }
        println!("ok   {what}: each of its {} actors left out in turn fails the transaction", actors.len());
        self.send(what, from, instruction, actors, now);
    }

    fn register_with_token(&self, reg: &Registration, term: u8, fee: u128, now: u64, route: TokenRoute) -> Instruction {
        Instruction::RegisterWithToken {
            id: reg.base,
            sealed: b"profile".to_vec(),
            term,
            fee,
            now,
            secret: reg.secret,
            length: reg.length.clone(),
            price_tier: PRICE_TIER_8_PLUS,
            route,
        }
    }

    /// What a token registration needs: as a LEZ one without balances, plus NamesPay and the
    /// payment actors.
    fn registering_with_token(&self, reg: &Registration, payer: AccountId, route: &TokenRoute, old_token: Option<[u8; 32]>) -> Vec<Actor> {
        let promised = names_core::commitment(&reg.slot, &owner_tag(&reg.slot, &payer), &reg.secret);
        let mut actors = self.name_actors(&reg.slot);
        actors.extend([
            self.reg(settings_address(&self.registry)),
            self.reg(commitment_address(&self.registry, &promised)),
            self.reg(names_pay_address(&self.registry)),
            self.token_actor(&reg.token_id),
            self.nft_actor(nft::config_address(&self.nft)),
        ]);
        if let Some(old) = old_token {
            actors.push(self.token_actor(&old));
        }
        actors.extend(payment(route, payer, &[route.treasury]));
        actors
    }
}

pub fn run() {
    let mut deployer = who(9);
    let mut admin = who(1);
    let mut alice = who(2);
    let mut bob = who(3);
    let mut carol = who(4);
    let mut dave = who(5);
    let mut nft_admin = who(6);
    let mut issuer = who(10);
    let mut names_def = who(11);
    let mut other_issuer = who(12);
    let mut other_def = who(13);
    let (alice_id, bob_id, carol_id, dave_id, admin_id) = (alice.id, bob.id, carol.id, dave.id, admin.id);
    let treasury = who(7).id;
    let payout = who(8).id;
    let registry = deployer.id;
    let nft_program = AccountId::new([0x4E; 32]);
    let token_program = AccountId::new([0x70; 32]);
    let ata_program = AccountId::new([0xA7; 32]);

    let state = GenesisBuilder::new()
        .with_public_accounts(
            [
                (alice_id, FUNDS),
                (bob_id, FUNDS),
                (carol_id, FUNDS),
                (dave_id, FUNDS),
                (admin_id, FUNDS),
                (nft_admin.id, FUNDS),
                (issuer.id, FUNDS),
                (names_def.id, FUNDS),
                (other_issuer.id, FUNDS),
                (other_def.id, FUNDS),
                (treasury, 1),
                (payout, 1),
            ]
            .map(|(id, balance)| (id, Account::funded(balance))),
        )
        .with_programs_at([
            (registry, Program::new(names_methods::LOGOS_NAMES_ELF.into()).expect("the registry guest loads"), false),
            (nft_program, Program::new(lez_nft_methods::LEZ_NFT_GUEST_ELF.into()).expect("the NFT guest loads"), false),
            (token_program, Program::new(token_methods::TOKEN_ELF.into()).expect("the token guest loads"), false),
            (ata_program, Program::new(ata_methods::ATA_ELF.into()).expect("the ATA guest loads"), false),
        ])
        .build();
    let mut run = Run {
        state,
        registry,
        nft: nft_program,
        block: 1000,
        seeds: vec![(registry, settings_seed()), (nft_program, nft::config_seed()), (registry, names_pay_seed())],
    };
    let settings = run.reg(settings_address(&registry));
    let names_pay = run.reg(names_pay_address(&registry));
    let config = run.nft_actor(nft::config_address(&nft_program));
    let t = T0 + 400 * DAY;
    println!("\n-- token pay (Names token through the ATA program) --");

    // ── Deploy: NFT config, the registry in fee mode, the Names token and another token.
    let nft_admin_id = nft_admin.id;
    run.send_nft(
        "the NFT admin reserves the LNS collection for the registry",
        &mut nft_admin,
        &nft::Message::Instruction(nft::Instruction::Configure {
            admin: nft_admin_id,
            authorities: vec![nft::AuthorizedProgram { program: registry, collection_id: Some(nft::lns_collection_id(&registry)) }],
        }),
        vec![config],
        t,
    );
    run.send(
        "the deployer configures the registry (fee mode)",
        &mut deployer,
        Instruction::Configure {
            admin: admin_id,
            treasury,
            prices: PRICES,
            mode: MODE_FEE,
            deposits: [0, 0],
            claims_root: [0; 32],
            claims_until: 0,
            claims_program: registry,
            premium_start: PREMIUM_START,
            nft_program,
        },
        vec![settings],
        t,
    );
    // The deposit era: the admin switches to deposits, bob registers a name with a deposit,
    // the admin switches back to fees. The deposit must come back in LEZ while token pay is on.
    let configure = |mode, deposits| Instruction::Configure {
        admin: admin_id,
        treasury,
        prices: PRICES,
        mode,
        deposits,
        claims_root: [0; 32],
        claims_until: 0,
        claims_program: registry,
        premium_start: PREMIUM_START,
        nft_program,
    };
    run.send("the admin switches to deposits", &mut admin, configure(names_core::MODE_DEPOSIT, [DEPOSIT, 2 * DEPOSIT]), vec![settings], t);
    let held: NameId = [0xEE; 32];
    let dep_reg = run.commit(&mut bob, held, [8; 32], t, t + MIN_COMMIT_AGE_MS);
    let t = t + MIN_COMMIT_AGE_MS;
    let mut dep_actors = run.registering(&dep_reg, bob_id, treasury, None);
    dep_actors.push(Actor::native_balance(names_core::deposit_address(&registry, &dep_reg.slot)));
    run.send(
        "bob registers a name with a LEZ deposit",
        &mut bob,
        Instruction::Register {
            id: held,
            sealed: Vec::new(),
            term: 0,
            fee: DEPOSIT,
            treasury: None,
            now: t,
            secret: dep_reg.secret,
            deposit: true,
            length: dep_reg.length.clone(),
            price_tier: PRICE_TIER_8_PLUS,
        },
        dep_actors,
        t,
    );
    run.send("the admin switches back to fees", &mut admin, configure(MODE_FEE, [0, 0]), vec![settings], t);
    let names_def_id = names_def.id;
    let (issuer_id, other_issuer_id, other_def_id) = (issuer.id, other_issuer.id, other_def.id);
    run.send_signed(
        "the Names token is created",
        &mut [&mut names_def, &mut issuer],
        Actor::new(names_def_id, token_program),
        &token_core::Message::NewDefinition { name: "Names".into(), total_supply: NAMES_SUPPLY, mint_authority: None, holding: issuer_id },
        vec![Actor::new(issuer_id, token_program)],
        t,
    );
    run.send_signed(
        "another token is created",
        &mut [&mut other_def, &mut other_issuer],
        Actor::new(other_def_id, token_program),
        &token_core::Message::NewDefinition { name: "Other".into(), total_supply: NAMES_SUPPLY, mint_authority: None, holding: other_issuer_id },
        vec![Actor::new(other_issuer_id, token_program)],
        t,
    );
    let route = TokenRoute { ata_program, token_program, definition: names_def_id, treasury };
    let other_route = TokenRoute { definition: other_def_id, ..route };
    // Holdings: alice, bob, carol and dave hold Names; alice also holds the other token.
    for (owner, amount) in [(alice_id, 10_000_000_000u128), (bob_id, 1_000_000_000), (carol_id, 1_000_000_000), (dave_id, 1_000_000_000)] {
        let holding = route.holding(&owner);
        run.send_signed(
            "an ATA holding of Names is created",
            &mut [&mut issuer],
            Actor::new(issuer_id, ata_program),
            &ata_core::Message::Create { token_program_id: token_program, owner, definition: names_def_id },
            vec![Actor::new(holding, token_program), Actor::new(names_def_id, token_program)],
            t,
        );
        run.send_signed(
            "the issuer funds it",
            &mut [&mut issuer],
            Actor::new(issuer_id, token_program),
            &token_core::Message::Transfer { to: holding, amount },
            vec![Actor::new(holding, token_program)],
            t,
        );
    }
    let alice_other = other_route.holding(&alice_id);
    run.send_signed(
        "alice gets a holding of the other token",
        &mut [&mut other_issuer],
        Actor::new(other_issuer_id, ata_program),
        &ata_core::Message::Create { token_program_id: token_program, owner: alice_id, definition: other_def_id },
        vec![Actor::new(alice_other, token_program), Actor::new(other_def_id, token_program)],
        t,
    );
    run.send_signed(
        "funded with the other token",
        &mut [&mut other_issuer],
        Actor::new(other_issuer_id, token_program),
        &token_core::Message::Transfer { to: alice_other, amount: 10_000_000_000 },
        vec![Actor::new(alice_other, token_program)],
        t,
    );

    // ── Off by default: the token instructions are refused.
    let jef: NameId = [0xAA; 32];
    let year = PRICES[usize::from(PRICE_TIER_8_PLUS)][usize::from(TERM_1Y)];
    let reg = run.commit(&mut alice, jef, [5; 32], t, t + MIN_COMMIT_AGE_MS);
    let t = t + MIN_COMMIT_AGE_MS;
    let mut actors = run.registering_with_token(&reg, alice_id, &route, None);
    actors.push(Actor::new(names_def_id, token_program));
    run.refuse(
        "token pay is off until the admin switches it on",
        "token payment is off",
        &mut alice,
        Message::Instruction(run.register_with_token(&reg, TERM_1Y, year, t, route)),
        actors.clone(),
        t,
    );

    // ── The admin switches it on.
    let set_pay = |enabled| Instruction::SetTokenPay { route, enabled };
    run.refuse("a stranger cannot switch token pay on", "signer is not the registry's admin", &mut bob, Message::Instruction(set_pay(true)), vec![settings, names_pay], t);
    run.send("the admin switches token pay on", &mut admin, set_pay(true), vec![settings, names_pay], t);
    let stored: NamesPay = run.decode(names_pay.account_id, registry).expect("NamesPay");
    assert_eq!((stored.enabled, stored.route, stored.prices, stored.premium_start), (true, route, PRICES, names_core::DEFAULT_TOKEN_PREMIUM_START));
    let mode: names_core::Settings = run.decode(settings.account_id, registry).expect("settings");
    assert_eq!(mode.mode, MODE_TOKEN);
    run.send("the admin sets the token premium", &mut admin, Instruction::SetTokenPremium { premium_start: PREMIUM_START }, vec![settings, names_pay], t);
    run.refuse(
        "a stranger cannot set token prices",
        "signer is not the registry's admin",
        &mut bob,
        Message::Instruction(Instruction::SetTokenPrices { prices: [[0; 4]; 3] }),
        vec![settings, names_pay],
        t,
    );

    // ── LEZ is refused while it is on.
    let mut lez_actors = run.registering(&reg, alice_id, treasury, None);
    lez_actors.push(names_pay);
    run.refuse(
        "a LEZ registration is refused while token pay is on",
        "this registry takes Names tokens",
        &mut alice,
        Message::Instruction(run.register_instruction(&reg, year, treasury, t)),
        lez_actors,
        t,
    );

    // ── Another token is refused.
    let mut wrong = run.registering_with_token(&reg, alice_id, &other_route, None);
    wrong.push(Actor::new(other_def_id, token_program));
    run.refuse(
        "paying in another token is refused",
        "the token route is not the registry's",
        &mut alice,
        Message::Instruction(run.register_with_token(&reg, TERM_1Y, year, t, other_route)),
        wrong,
        t,
    );

    // ── The treasury's holding not declared: the transaction fails (no partial credit).
    let treasury_holding = Actor::new(route.holding(&treasury), token_program);
    let without_treasury: Vec<Actor> = actors.iter().copied().filter(|actor| *actor != treasury_holding).collect();
    let bytes = borsh::to_vec(&Message::Instruction(run.register_with_token(&reg, TERM_1Y, year, t, route))).expect("bytes");
    let error = run.try_send(&mut alice, registry, bytes, without_treasury, t).expect_err("undeclared treasury holding");
    println!("ok   the treasury's holding not declared: refused ({error})");
    assert_eq!(run.names(&route, alice_id), 10_000_000_000, "nothing left alice");

    // ── Register: the exact actors, then the payment.
    run.refuse(
        "underpaying in Names is refused",
        "the fee is not the price of this term",
        &mut alice,
        Message::Instruction(run.register_with_token(&reg, TERM_1Y, year - 1, t, route)),
        actors.clone(),
        t,
    );
    assert_eq!(run.holding_balance(&route, treasury), None, "the treasury has no holding yet");
    run.needs_exactly("alice registers a name for a year in Names", &mut alice, run.register_with_token(&reg, TERM_1Y, year, t, route), actors, t);
    assert_eq!(run.names(&route, alice_id), 10_000_000_000 - year);
    assert_eq!(run.holding_balance(&route, treasury), Some(year), "the treasury's holding was created and credited");
    let slot = reg.slot;
    assert_eq!(run.record(&slot).expect("registered").owner, owner_tag(&slot, &alice_id));
    run.assert_lockstep(&slot);
    println!("ok   {year} Names went to the treasury; the NFT is minted");

    // ── Renew: anyone may pay; LEZ refused.
    let five = PRICES[usize::from(PRICE_TIER_8_PLUS)][usize::from(TERM_5Y)];
    let token = run.token_actor(&reg.token_id);
    let mut renewing = vec![run.reg(record_address(&registry, &slot)), settings, names_pay, token];
    renewing.extend(payment(&route, dave_id, &[treasury]));
    let before = run.names(&route, treasury);
    let expires = run.record(&slot).expect("held").expires;
    run.needs_exactly(
        "dave renews alice's name for 5 years in Names",
        &mut dave,
        Instruction::RenewWithToken { id: slot, term: TERM_5Y, fee: five, now: t, route },
        renewing,
        t,
    );
    assert_eq!(run.names(&route, treasury), before + five);
    assert_eq!(run.record(&slot).expect("held").expires, expires + TERM_LENGTHS_MS[usize::from(TERM_5Y)]);
    run.assert_lockstep(&slot);
    run.refuse(
        "a LEZ renewal is refused while token pay is on",
        "this registry takes Names tokens",
        &mut dave,
        Message::Instruction(Instruction::Renew { id: slot, term: TERM_1Y, fee: year, treasury: Some(treasury), now: t }),
        vec![run.reg(record_address(&registry, &slot)), settings, token, Actor::native_balance(dave_id), Actor::native_balance(treasury)],
        t,
    );

    // ── Buy: seller gets price - 2.5%, the cut goes to the treasury; LEZ Buy refused.
    let price = super::SALE_PRICE;
    run.seeds.push((registry, market_bucket_seed(bucket_of(&slot))));
    let market = run.reg(market_bucket_address(&registry, bucket_of(&slot)));
    let listing = vec![run.reg(record_address(&registry, &slot)), market];
    run.send(
        "alice lists the name, paid to a fresh account",
        &mut alice,
        Instruction::List { id: slot, price, pay_to: payout, expires_at: None, now: t, display_name: Some("jef".into()) },
        listing,
        t,
    );
    let nonce = run.record(&slot).expect("listed").listing.expect("a listing").nonce;
    let mut lez_buy = run.name_actors(&slot);
    lez_buy.extend([settings, market, token, Actor::native_balance(carol_id), Actor::native_balance(payout), Actor::native_balance(treasury)]);
    run.refuse(
        "a LEZ buy is refused while token pay is on",
        "this registry takes Names tokens: use BuyWithToken",
        &mut carol,
        Message::Instruction(Instruction::Buy { id: slot, price, pay_to: payout, treasury, expected_nonce: nonce, now: t }),
        lez_buy,
        t,
    );
    let mut buying = run.name_actors(&slot);
    buying.extend([settings, names_pay, market, token]);
    buying.extend(payment(&route, carol_id, &[payout, treasury]));
    buying.push(Actor::new(names_def_id, token_program));
    let (seller, cut) = sale_split(price);
    let tr0 = run.names(&route, treasury);
    run.needs_exactly(
        "carol buys the name in Names",
        &mut carol,
        Instruction::BuyWithToken { id: slot, price, pay_to: payout, expected_nonce: nonce, now: t, route },
        buying,
        t,
    );
    assert_eq!(run.holding_balance(&route, payout), Some(seller), "the seller's holding was created and paid");
    assert_eq!(run.names(&route, treasury), tr0 + cut);
    assert_eq!(cut, price.div_ceil(40));
    assert_eq!(run.record(&slot).expect("bought").owner, owner_tag(&slot, &carol_id));
    run.assert_lockstep(&slot);
    println!("ok   the sale paid {seller} Names to the seller and {cut} (2.5%, rounded up) to the treasury");

    // ── Subnames: the parent's sale price goes to its payout.
    let blog: NameId = [0xB1; 32];
    run.seeds.extend(subname_seeds(&slot, &blog).map(|seed| (registry, seed)));
    run.send(
        "carol sells subnames for 500000 Names, paid to dave",
        &mut carol,
        Instruction::SetSubnameSale { id: slot, sale: Some(SubnameSale { price: 500_000, payout: dave_id }) },
        vec![run.reg(record_address(&registry, &slot))],
        t,
    );
    let promise = subname_commitment(&slot, &blog, &owner_tag(&blog, &bob_id), &[9; 32]);
    run.seeds.push((registry, commitment_seed(&promise)));
    run.send("bob commits to blog.<name>", &mut bob, Instruction::CommitPublic { commitment: promise, now: t }, vec![run.reg(commitment_address(&registry, &promise))], t);
    let t = t + PUBLIC_MIN_COMMIT_AGE_MS;
    let mut sub_buying = vec![
        run.reg(commitment_address(&registry, &promise)),
        run.reg(record_address(&registry, &slot)),
        run.reg(subname_record_address(&registry, &slot, &blog)),
        run.reg(subname_page_address(&registry, &slot, &blog)),
        settings,
        names_pay,
    ];
    sub_buying.extend(payment(&route, bob_id, &[dave_id]));
    let dave0 = run.names(&route, dave_id);
    run.needs_exactly(
        "bob buys blog.<name> in Names",
        &mut bob,
        Instruction::BuySubnameWithToken {
            parent_id: slot,
            sub_id: blog,
            sealed: b"blog".to_vec(),
            price: 500_000,
            payout: Some(dave_id),
            now: t,
            secret: [9; 32],
            route,
        },
        sub_buying,
        t,
    );
    assert_eq!(run.names(&route, dave_id), dave0 + 500_000);
    let sub: SubnameRecord = run.decode(subname_record_address(&registry, &slot, &blog), registry).expect("a subname");
    assert_eq!(sub.owner, owner_tag(&blog, &bob_id));
    println!("ok   500000 Names went to the parent's payout");

    // Upgrade 2: a paid LEZ BuySubname asks settings, so it is refused while token pay is on.
    let shop: NameId = [0xB2; 32];
    run.seeds.extend(subname_seeds(&slot, &shop).map(|seed| (registry, seed)));
    let promise = subname_commitment(&slot, &shop, &owner_tag(&shop, &alice_id), &[9; 32]);
    run.seeds.push((registry, commitment_seed(&promise)));
    run.send("alice commits to shop.<name>", &mut alice, Instruction::CommitPublic { commitment: promise, now: t }, vec![run.reg(commitment_address(&registry, &promise))], t);
    let at = t + PUBLIC_MIN_COMMIT_AGE_MS;
    run.refuse(
        "a paid LEZ subname purchase is refused while token pay is on",
        "this registry takes Names tokens: use BuySubnameWithToken",
        &mut alice,
        Message::Instruction(Instruction::BuySubname {
            parent_id: slot,
            sub_id: shop,
            sealed: Vec::new(),
            price: 500_000,
            payout: Some(dave_id),
            now: at,
            secret: [9; 32],
        }),
        vec![
            run.reg(commitment_address(&registry, &promise)),
            run.reg(record_address(&registry, &slot)),
            run.reg(subname_record_address(&registry, &slot, &shop)),
            run.reg(subname_page_address(&registry, &slot, &shop)),
            settings,
            Actor::native_balance(alice_id),
            Actor::native_balance(dave_id),
        ],
        at,
    );

    // A deposit-era LEZ deposit comes back in LEZ while token pay is on.
    let deposit_account = names_core::deposit_address(&registry, &dep_reg.slot);
    let mut releasing = run.name_actors(&dep_reg.slot);
    releasing.extend([settings, run.token_actor(&dep_reg.token_id), Actor::native_balance(deposit_account), Actor::native_balance(bob_id)]);
    let (bob0, held0) = (run.balance(bob_id), run.balance(deposit_account));
    run.send(
        "bob releases his deposit-era name while token pay is on",
        &mut bob,
        Instruction::Release { id: dep_reg.slot, refund: DEPOSIT },
        releasing,
        at,
    );
    assert_eq!((run.balance(bob_id), run.balance(deposit_account)), (bob0 + DEPOSIT, held0 - DEPOSIT));
    assert!(run.record(&dep_reg.slot).is_none());
    println!("ok   the {DEPOSIT} LEZ deposit came back in LEZ");

    private_payers(&mut run, &route, other_def_id, &mut issuer, &mut other_issuer, &mut alice, &mut bob, at);

    // ── Lapse and re-release: the token premium on top of the token price.
    let short: NameId = [0xA5; 32];
    let month = PRICES[usize::from(PRICE_TIER_8_PLUS)][usize::from(TERM_30D)];
    let first = run.commit(&mut alice, short, [3; 32], t, t + MIN_COMMIT_AGE_MS);
    let t = t + MIN_COMMIT_AGE_MS;
    let actors = run.registering_with_token(&first, alice_id, &route, None);
    run.send("alice registers a second name for 30 days in Names", &mut alice, run.register_with_token(&first, TERM_30D, month, t, route), actors, t);
    let grace_end = run.record(&first.slot).expect("held").expires + GRACE_MS;
    let reveal = grace_end + 2 * DAY + DAY / 4;
    let again = run.commit(&mut dave, short, [4; 32], reveal - MIN_COMMIT_AGE_MS, reveal);
    let premium = rerelease_premium(PREMIUM_START, reveal - grace_end);
    assert!(premium > PREMIUM_START / 8 && premium < PREMIUM_START / 4);
    let owed = year + premium;
    let actors = run.registering_with_token(&again, dave_id, &route, Some(first.token_id));
    run.refuse(
        "re-registering in Names without the premium is refused",
        "the fee is not the price of this term",
        &mut dave,
        Message::Instruction(run.register_with_token(&again, TERM_1Y, owed - 1, reveal, route)),
        actors.clone(),
        reveal,
    );
    let tr0 = run.names(&route, treasury);
    run.send("dave re-registers the lapsed name, paying the token premium", &mut dave, run.register_with_token(&again, TERM_1Y, owed, reveal, route), actors, reveal);
    assert_eq!(run.names(&route, treasury), tr0 + owed);
    assert!(run.token(&first.token_id).is_none(), "the old NFT is burned");
    run.assert_lockstep(&again.slot);
    println!("ok   premium {premium} Names on top of {year}");

    // ── Switched off: LEZ again, the token instructions refused.
    let t = reveal + MIN_COMMIT_AGE_MS;
    run.send("the admin switches token pay off", &mut admin, set_pay(false), vec![settings, names_pay], t);
    let off: names_core::Settings = run.decode(settings.account_id, registry).expect("settings");
    assert_eq!(off.mode, MODE_FEE);
    let late: NameId = [0xA6; 32];
    let third = run.commit(&mut bob, late, [2; 32], t, t + MIN_COMMIT_AGE_MS);
    let t = t + MIN_COMMIT_AGE_MS;
    run.refuse(
        "token pay off: a token registration is refused",
        "token payment is off",
        &mut bob,
        Message::Instruction(run.register_with_token(&third, TERM_1Y, year, t, route)),
        run.registering_with_token(&third, bob_id, &route, None),
        t,
    );
    let before = run.balance(treasury);
    run.send(
        "token pay off: bob registers in LEZ as before",
        &mut bob,
        run.register_instruction(&third, year, treasury, t),
        run.registering(&third, bob_id, treasury, None),
        t,
    );
    assert_eq!(run.balance(treasury), before + year);
    run.assert_lockstep(&third.slot);
    println!("ok   token pay switched off: LEZ fees as before");

    // Off: a paid LEZ BuySubname works, and needs settings declared (upgrade 2).
    let third_slot = third.slot;
    run.send(
        "bob sells subnames of his name for 300000 LEZ, paid to dave",
        &mut bob,
        Instruction::SetSubnameSale { id: third_slot, sale: Some(SubnameSale { price: 300_000, payout: dave_id }) },
        vec![run.reg(record_address(&registry, &third_slot))],
        t,
    );
    let docs: NameId = [0xB4; 32];
    run.seeds.extend(subname_seeds(&third_slot, &docs).map(|seed| (registry, seed)));
    let promise = subname_commitment(&third_slot, &docs, &owner_tag(&docs, &carol_id), &[9; 32]);
    run.seeds.push((registry, commitment_seed(&promise)));
    run.send("carol commits to docs.<name>", &mut carol, Instruction::CommitPublic { commitment: promise, now: t }, vec![run.reg(commitment_address(&registry, &promise))], t);
    let at = t + PUBLIC_MIN_COMMIT_AGE_MS;
    let (carol0, dave0) = (run.balance(carol_id), run.balance(dave_id));
    run.needs_exactly(
        "token pay off: carol buys docs.<name> in LEZ",
        &mut carol,
        Instruction::BuySubname {
            parent_id: third_slot,
            sub_id: docs,
            sealed: Vec::new(),
            price: 300_000,
            payout: Some(dave_id),
            now: at,
            secret: [9; 32],
        },
        vec![
            run.reg(commitment_address(&registry, &promise)),
            run.reg(record_address(&registry, &third_slot)),
            run.reg(subname_record_address(&registry, &third_slot, &docs)),
            run.reg(subname_page_address(&registry, &third_slot, &docs)),
            settings,
            Actor::native_balance(carol_id),
            Actor::native_balance(dave_id),
        ],
        at,
    );
    assert_eq!((run.balance(carol_id), run.balance(dave_id)), (carol0 - 300_000, dave0 + 300_000));
    println!("ok   300000 LEZ went to the parent's payout");
}

/// A Names token holding's state, as the token program writes it.
fn holding_state(definition: AccountId, balance: u128) -> Vec<u8> {
    token_core::TokenState::Holding(token_core::TokenHolding { definition_id: definition, balance }).encode()
}

impl Run {
    /// The registration of `base` by `owner` (a private account's id) revealed at `reveal_at`,
    /// with its PDAs known to the public transactions that follow.
    fn private_registration(&mut self, owner: AccountId, base: NameId, secret: [u8; 32], reveal_at: u64) -> Registration {
        let slot = names_core::tiered_id(&base, PRICE_TIER_8_PLUS);
        let tag = owner_tag(&slot, &owner);
        let token_id = names_core::nft_token_id(&slot, &names_core::register_generation(&slot, &tag, reveal_at, &secret));
        self.seeds.extend(names_core::name_seeds(&slot).map(|seed| (self.registry, seed)));
        self.seeds.push((self.registry, commitment_seed(&names_core::commitment(&slot, &tag, &secret))));
        self.seeds.push((self.nft, names_core::nft_token_seed(&token_id)));
        let length = short_list().prove(&base).expect("a proof");
        Registration { base, slot, secret, token_id, length }
    }

    /// The public actors of a token registration by a private `owner` paying from `source`:
    /// none on the owner's account, and not the owner's ATA holding (whose address would name it).
    fn private_registering(&self, reg: &Registration, owner: AccountId, route: &TokenRoute, payer: Option<AccountId>) -> Vec<Actor> {
        let mut actors: Vec<Actor> = self
            .registering_with_token(reg, owner, route, None)
            .into_iter()
            .filter(|actor| actor.account_id != owner && actor.account_id != route.holding(&owner))
            .collect();
        if let Some(payer) = payer {
            actors.extend(payment(route, payer, &[]));
        }
        actors
    }

    fn programs(&self, route: &TokenRoute) -> [(AccountId, &'static [u8]); 4] {
        [
            (self.registry, names_methods::LOGOS_NAMES_ELF),
            (self.nft, lez_nft_methods::LEZ_NFT_GUEST_ELF),
            (route.token_program, token_methods::TOKEN_ELF),
            (route.ata_program, ata_methods::ATA_ELF),
        ]
    }

    fn prove(&mut self, call: PrivateCall<'_>, route: &TokenRoute, now: u64) -> Result<(lee::PrivacyPreservingTransaction, u64), String> {
        let programs = self.programs(route);
        let wanted = call.public_accounts();
        let evidence = self
            .seeds
            .iter()
            .map(|(program, seed)| PublicAccountEvidence::Pda { program: *program, seed: *seed })
            .filter(|evidence| evidence.account_id().is_some_and(|id| wanted.contains(&id)))
            .collect();
        let call = call.evidence(evidence);
        self.block += 1;
        call.submit(&mut self.state, &programs, self.block, now).map_err(|error| format!("{error:?}"))
    }

    /// `holder` (private) initializes its own holding of `definition` and `funder` (a public
    /// account holding that token in its own token actor) pays `amount` into it, the credit
    /// promoted into the same transaction.
    fn fund_private(&mut self, holder: &mut PrivateAccount, funder: &mut Who, definition: AccountId, amount: u128, route: &TokenRoute, now: u64) {
        let token = route.token_program;
        let init = PrivateCall::to(Actor::new(holder.id(), token), &token_core::Message::InitializeHolding { definition })
            .authorized(holder)
            .public([Actor::new(definition, token)]);
        self.prove(init, route, now).expect("a private holding is initialized");
        holder.settle(&self.state, token, holding_state(definition, 0));
        let pay = PrivateCall::to(Actor::new(funder.id, token), &token_core::Message::Transfer { to: holder.id(), amount })
            .signer(funder)
            .public([Actor::new(funder.id, token)])
            .witnessed(holder)
            .promote(holder);
        self.prove(pay, route, now).expect("a public holding pays into a private one");
        funder.nonce += 1;
        holder.settle(&self.state, token, holding_state(definition, amount));
    }

    /// `owner` (private) commits privately to `reg` at `at`.
    fn commit_private(&mut self, owner: &mut PrivateAccount, reg: &Registration, route: &TokenRoute, at: u64) {
        let promised = names_core::commitment(&reg.slot, &owner_tag(&reg.slot, &owner.id()), &reg.secret);
        let call = PrivateCall::to(
            self.reg(owner.id()),
            &Message::Instruction(Instruction::Commit { commitment: promised, now: at }),
        )
        .authorized(owner)
        .public([self.reg(commitment_address(&self.registry, &promised))]);
        self.prove(call, route, at).expect("a private commitment");
        owner.settle(&self.state, self.registry, Vec::new());
    }
}

/// Private payers (`PayFrom`): a private account pays in Names from its own private holding
/// and becomes the owner exactly as a private LEZ registration does; a public account holding
/// Names in its own token actor does the same publicly; a public payer pays for another owner.
#[allow(clippy::too_many_arguments)]
fn private_payers(
    run: &mut Run,
    route: &TokenRoute,
    other_definition: AccountId,
    issuer: &mut Who,
    other_issuer: &mut Who,
    alice: &mut Who,
    bob: &mut Who,
    t: u64,
) {
    let route = *route;
    let (token, treasury, registry) = (route.token_program, route.treasury, run.registry);
    let year = PRICES[usize::from(PRICE_TIER_8_PLUS)][usize::from(TERM_1Y)];
    let register = |reg: &Registration, now: u64, source| {
        Instruction::PayFrom {
            source,
            instruction: Paid(Box::new(Instruction::RegisterWithToken {
                id: reg.base,
                sealed: b"private".to_vec(),
                term: TERM_1Y,
                fee: year,
                now,
                secret: reg.secret,
                length: reg.length.clone(),
                price_tier: PRICE_TIER_8_PLUS,
                route,
            })),
        }
    };
    println!("\n-- token pay: private payers (PayFrom) --");

    // ── A public account holding Names in its own token actor (the issuer, since the
    // definition's supply went there) pays from it: the registry reads it first.
    let own_name: NameId = [0xC1; 32];
    let reg = run.commit(issuer, own_name, [11; 32], t, t + MIN_COMMIT_AGE_MS);
    let at = t + MIN_COMMIT_AGE_MS;
    let mut actors: Vec<Actor> = run
        .registering_with_token(&reg, issuer.id, &route, None)
        .into_iter()
        .filter(|actor| *actor != Actor::new(route.holding(&issuer.id), token))
        .collect();
    actors.push(Actor::new(issuer.id, token));
    let (issuer0, treasury0) = (run.data(issuer.id, token), run.names(&route, treasury));
    run.needs_exactly("the issuer registers, paying from its own (non-ATA) holding", issuer, register(&reg, at, TokenSource::Own), actors, at);
    assert_eq!(run.names(&route, treasury), treasury0 + year);
    assert_ne!(run.data(issuer.id, token), issuer0, "its own holding was debited");
    assert_eq!(run.record(&reg.slot).expect("registered").owner, owner_tag(&reg.slot, &issuer.id));
    run.assert_lockstep(&reg.slot);

    // Another token in its own token actor is refused by the registry itself.
    let junk_name: NameId = [0xC2; 32];
    let reg = run.commit(other_issuer, junk_name, [12; 32], t, t + MIN_COMMIT_AGE_MS);
    let mut actors: Vec<Actor> = run
        .registering_with_token(&reg, other_issuer.id, &route, None)
        .into_iter()
        .filter(|actor| *actor != Actor::new(route.holding(&other_issuer.id), token))
        .collect();
    actors.push(Actor::new(other_issuer.id, token));
    run.refuse(
        "paying from an own holding of another token is refused",
        "the paying holding holds another token",
        other_issuer,
        Message::Instruction(register(&reg, at, TokenSource::Own)),
        actors,
        at,
    );

    // ── A public payer pays for another owner: alice owns, bob pays from his ATA, both sign.
    let gift: NameId = [0xC3; 32];
    let reg = run.commit(alice, gift, [13; 32], t, t + MIN_COMMIT_AGE_MS);
    let mut actors: Vec<Actor> = run
        .registering_with_token(&reg, alice.id, &route, None)
        .into_iter()
        .filter(|actor| actor.account_id != route.holding(&alice.id) && *actor != Actor::new(alice.id, route.ata_program))
        .collect();
    actors.extend(payment(&route, bob.id, &[]));
    let (alice0, bob0) = (run.names(&route, alice.id), run.names(&route, bob.id));
    let bytes = borsh::to_vec(&Message::Instruction(register(&reg, at, TokenSource::Ata { payer: bob.id }))).expect("bytes");
    let root = run.reg(alice.id);
    let unsigned = run.try_send(alice, registry, bytes.clone(), actors.clone(), at).expect_err("bob must sign");
    assert!(unsigned.contains("ATA owner must authorize spending"), "{unsigned}");
    run.try_send_signed(&mut [&mut *alice, &mut *bob], root, bytes, actors, at).expect("bob pays for alice's name");
    assert_eq!((run.names(&route, alice.id), run.names(&route, bob.id)), (alice0, bob0 - year));
    assert_eq!(run.record(&reg.slot).expect("registered").owner, owner_tag(&reg.slot, &alice.id));
    run.assert_lockstep(&reg.slot);
    println!("ok   bob paid {year} Names for alice's name (both signed; without bob's signature: refused)");

    // ── Two payments from one own holding: the issuer buys alice's name from its own token
    // actor, paying alice and the treasury's cut (one read, then two debits).
    // A listing without a display name stays out of the market buckets.
    let slot = reg.slot;
    let price = super::SALE_PRICE;
    let listing = vec![run.reg(record_address(&registry, &slot))];
    run.send(
        "alice lists that name privately, paid to herself",
        alice,
        Instruction::List { id: slot, price, pay_to: alice.id, expires_at: None, now: at, display_name: None },
        listing,
        at,
    );
    let record = run.record(&slot).expect("listed");
    let nonce = record.listing.expect("a listing").nonce;
    let mut buying = run.name_actors(&slot);
    buying.extend([
        run.reg(settings_address(&registry)),
        run.reg(names_pay_address(&registry)),
        run.token_actor(&record.nft_token_id),
        Actor::new(issuer.id, route.ata_program),
        Actor::new(issuer.id, token),
        Actor::new(route.holding(&alice.id), token),
        Actor::new(route.holding(&treasury), token),
    ]);
    let (seller, cut) = sale_split(price);
    let (alice0, treasury0) = (run.names(&route, alice.id), run.names(&route, treasury));
    run.needs_exactly(
        "the issuer buys alice's name from its own holding",
        issuer,
        Instruction::PayFrom {
            source: TokenSource::Own,
            instruction: Paid(Box::new(Instruction::BuyWithToken { id: slot, price, pay_to: alice.id, expected_nonce: nonce, now: at, route })),
        },
        buying,
        at,
    );
    assert_eq!(run.names(&route, alice.id), alice0 + seller);
    assert_eq!(run.names(&route, treasury), treasury0 + cut);
    assert_eq!(run.record(&slot).expect("bought").owner, owner_tag(&slot, &issuer.id));
    run.assert_lockstep(&slot);
    println!("ok   it paid {seller} Names to alice and {cut} to the treasury from one own holding");

    // ── A private account: holds Names privately, commits privately, registers privately
    // paying from its private holding. All of it in privacy-preserving transactions.
    let mut paula = PrivateAccount::new(40);
    let funded = 3 * year;
    run.fund_private(&mut paula, issuer, route.definition, funded, &route, t);
    println!("ok   paula (private) initialized a private Names holding and received {funded} Names into it");
    let secret_name: NameId = [0xC4; 32];
    let reg = run.private_registration(paula.id(), secret_name, [14; 32], at);
    run.commit_private(&mut paula, &reg, &route, t);
    println!("ok   paula committed privately");
    let public = run.private_registering(&reg, paula.id(), &route, None);
    let treasury0 = run.names(&route, treasury);
    let call = PrivateCall::to(run.reg(paula.id()), &Message::Instruction(register(&reg, at, TokenSource::Own)))
        .authorized(&paula)
        .public(public.clone());
    let (tx, cycles) = run.prove(call, &route, at).expect("paula registers privately, paying from her private holding");
    paula.settle(&run.state, token, holding_state(route.definition, funded - year));
    assert_eq!(run.names(&route, treasury), treasury0 + year);
    let record = run.record(&reg.slot).expect("registered");
    assert_eq!(record.owner, owner_tag(&reg.slot, &paula.id()), "owned by the private account's owner tag");
    run.assert_lockstep(&reg.slot);
    let seen = borsh::to_vec(&tx).expect("the transaction's bytes");
    assert!(!contains(&seen, paula.id().value()), "the private payer's id is nowhere in the transaction");
    assert!(!contains(&seen, route.holding(&paula.id()).value()), "nor its ATA holding's address");
    assert!(contains(&seen, route.holding(&treasury).value()), "the treasury's holding is public");
    println!(
        "ok   paula registered privately in Names: {year} to the treasury, her holding now {}, record owned by her owner tag; \
         her id is nowhere in the {}-byte transaction; its public part metered {cycles} cycles",
        funded - year,
        seen.len()
    );

    // Leaving out the treasury's holding fails: the payment's `Create` must reach it. Declared,
    // the credit always lands in the same transaction: LEZ promotes an async message to a
    // declared public actor before asking the client (execution_state.rs, `runs_publicly`).
    let again: NameId = [0xC5; 32];
    let reg2 = run.private_registration(paula.id(), again, [15; 32], at);
    run.commit_private(&mut paula, &reg2, &route, t);
    let without_treasury: Vec<Actor> = run
        .private_registering(&reg2, paula.id(), &route, None)
        .into_iter()
        .filter(|actor| *actor != Actor::new(route.holding(&treasury), token))
        .collect();
    let call = PrivateCall::to(run.reg(paula.id()), &Message::Instruction(register(&reg2, at, TokenSource::Own)))
        .authorized(&paula)
        .public(without_treasury);
    let error = run.prove(call, &route, at).expect_err("the treasury's holding must be declared");
    println!("ok   a private registration without the treasury's holding declared: refused ({})", short(&error));

    // A private holding of another token is refused by the registry.
    let mut oscar = PrivateAccount::new(50);
    run.fund_private(&mut oscar, other_issuer, other_definition, year, &route, t);
    let junk: NameId = [0xC6; 32];
    let reg = run.private_registration(oscar.id(), junk, [16; 32], at);
    run.commit_private(&mut oscar, &reg, &route, t);
    let call = PrivateCall::to(run.reg(oscar.id()), &Message::Instruction(register(&reg, at, TokenSource::Own)))
        .authorized(&oscar)
        .public(run.private_registering(&reg, oscar.id(), &route, None));
    let error = run.prove(call, &route, at).expect_err("another token");
    assert!(error.contains("the paying holding holds another token"), "{error}");
    println!("ok   a private holding of another token: refused (the paying holding holds another token)");

    // ── A public payer for a private owner: bob pays from his ATA, priya (private) owns.
    let mut priya = PrivateAccount::new(60);
    let gift: NameId = [0xC7; 32];
    let reg = run.private_registration(priya.id(), gift, [17; 32], at);
    run.commit_private(&mut priya, &reg, &route, t);
    let bob0 = run.names(&route, bob.id);
    let call = PrivateCall::to(run.reg(priya.id()), &Message::Instruction(register(&reg, at, TokenSource::Ata { payer: bob.id })))
        .authorized(&priya)
        .signer(bob)
        .public(run.private_registering(&reg, priya.id(), &route, Some(bob.id)));
    let (tx, _) = run.prove(call, &route, at).expect("bob pays for priya's name");
    bob.nonce += 1;
    priya.settle(&run.state, registry, Vec::new());
    assert_eq!(run.names(&route, bob.id), bob0 - year);
    assert_eq!(run.record(&reg.slot).expect("registered").owner, owner_tag(&reg.slot, &priya.id()));
    run.assert_lockstep(&reg.slot);
    assert!(!contains(&borsh::to_vec(&tx).expect("bytes"), priya.id().value()), "the private owner's id is nowhere in it");
    println!("ok   bob (public) paid {year} Names for priya's (private) name; her id is nowhere in the transaction");
}

fn short(error: &str) -> String {
    error.chars().take(160).collect()
}
