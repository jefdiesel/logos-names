//! The registry and lez_nft v3 must agree on every byte they send each other: encode with
//! one crate, decode with the other.

use lee_core::account::AccountId;
use lez_nft_core as nft;
use names_core::{
    LinkedAuthority, Message, NFT_MESSAGE_TAG_AUTHORITY_SYNC, NftAuthorityOp, NftAuthoritySyncMessage,
    nft_deed_seed, nft_token_address, nft_token_seed, owner_tag, record_address, settings_address,
};

fn to_nft(op: NftAuthorityOp) -> nft::AuthorityOp {
    let bytes = borsh::to_vec(&NftAuthoritySyncMessage(op)).expect("bytes");
    match borsh::from_slice::<nft::Message>(&bytes).expect("lez_nft decodes what the registry sends") {
        nft::Message::AuthoritySync(op) => op,
        other => panic!("not an AuthoritySync: {other:?}"),
    }
}

pub fn run() {
    let registry = AccountId::new([0x07; 32]);
    let nft_program = AccountId::new([0x4E; 32]);
    let slot = [0x11; 32];
    let token_id = [0xAA; 32];
    let account = AccountId::new([0x22; 32]);
    let deed = AccountId::new([0xDD; 32]);

    // Tags and derivations.
    assert_eq!(NFT_MESSAGE_TAG_AUTHORITY_SYNC, 2);
    assert_eq!(nft::REGISTRY_NFT_TRANSFER_HOOK_TAG, 3);
    assert_eq!(owner_tag(&slot, &account), nft::linked_owner_tag(&slot, &account), "one owner tag in both programs");
    assert_eq!(nft_token_seed(&token_id), nft::token_seed(&token_id));
    assert_eq!(nft_token_address(&nft_program, &token_id), nft::token_address(&nft_program, &token_id));
    assert_eq!(nft_deed_seed(&token_id), nft::deed_seed(&token_id));

    // Registry -> NFT, every operation the registry can send.
    let linked = LinkedAuthority {
        program: registry,
        authority_actor: settings_address(&registry),
        target: slot,
        record_actor: record_address(&registry, &slot),
    };
    let nft_linked = nft::LinkedAuthority {
        program: registry,
        authority_actor: settings_address(&registry),
        target: slot,
        record_actor: record_address(&registry, &slot),
    };
    assert_eq!(borsh::to_vec(&linked).expect("bytes"), borsh::to_vec(&nft_linked).expect("bytes"));
    let owner = owner_tag(&slot, &account);
    let content = names_core::DEFAULT_DEED_CONTENT.to_vec();
    let cases = [
        (
            NftAuthorityOp::Mint { token_id, owner, linked: linked.clone(), content: content.clone(), expires: 42 },
            nft::AuthorityOp::Mint { token_id, owner, linked: nft_linked, content, expires: 42 },
        ),
        (
            NftAuthorityOp::Transfer { token_id, new_owner: owner },
            nft::AuthorityOp::Transfer { token_id, new_owner: owner },
        ),
        (NftAuthorityOp::Burn { token_id }, nft::AuthorityOp::Burn { token_id }),
        (
            NftAuthorityOp::SetExpiry { token_id, expires: u64::MAX },
            nft::AuthorityOp::SetExpiry { token_id, expires: u64::MAX },
        ),
        (
            NftAuthorityOp::Shield { token_id, deed_account: deed, expires: 7 },
            nft::AuthorityOp::Shield { token_id, deed_account: deed, expires: 7 },
        ),
        (NftAuthorityOp::Unshield { token_id }, nft::AuthorityOp::Unshield { token_id }),
        (
            NftAuthorityOp::RefreshShielded { token_id, expires: 9 },
            nft::AuthorityOp::RefreshShielded { token_id, expires: 9 },
        ),
    ];
    let count = cases.len();
    for (sent, expected) in cases {
        assert_eq!(to_nft(sent), expected);
    }

    // NFT -> registry: the transfer hook.
    let hook = nft::RegistryTransferHook {
        id: slot,
        token_id,
        expected_old_owner: [0x01; 32],
        new_owner: [0x02; 32],
        now: 1_234,
    };
    let bytes = borsh::to_vec(&hook).expect("bytes");
    assert_eq!(bytes.len(), 137);
    assert_eq!(
        borsh::from_slice::<Message>(&bytes).expect("the registry decodes the NFT's hook"),
        Message::NftTransferHook {
            id: slot,
            token_id,
            expected_old_owner: [0x01; 32],
            new_owner: [0x02; 32],
            now: 1_234,
        }
    );
    println!("ok   cross-check: {count} AuthoritySync ops, the transfer hook, owner tags and PDAs agree byte for byte");

    // Registry -> ATA (token pay): both messages, the holding seed and address.
    let (ata, token, definition, to) =
        (AccountId::new([0xA7; 32]), AccountId::new([0x70; 32]), AccountId::new([0x4E; 32]), AccountId::new([0x33; 32]));
    let ours = borsh::to_vec(&names_core::AtaMessage::Create { token_program_id: token, owner: account, definition }).expect("bytes");
    let theirs = borsh::to_vec(&ata_core::Message::Create { token_program_id: token, owner: account, definition }).expect("bytes");
    assert_eq!(ours, theirs, "ATA Create");
    let ours = borsh::to_vec(&names_core::AtaMessage::Transfer { token_program_id: token, definition, to, amount: 77 }).expect("bytes");
    let theirs = borsh::to_vec(&ata_core::Message::Transfer { token_program_id: token, definition, to, amount: 77 }).expect("bytes");
    assert_eq!(ours, theirs, "ATA Transfer");
    let seed = ata_core::compute_ata_seed(token, account, definition);
    assert_eq!(names_core::ata_seed(&token, &account, &definition), seed);
    assert_eq!(
        names_core::ata_holding_address(&ata, &token, &account, &definition),
        ata_core::get_associated_token_account_id(&ata, &seed)
    );
    println!("ok   cross-check: the ATA Create/Transfer messages and holding addresses agree with ata_core");

    // Private payers: the token messages the registry sends and the token state it reads.
    let ours = borsh::to_vec(&names_core::TokenMessage::Transfer { to, amount: 77 }).expect("bytes");
    let theirs = borsh::to_vec(&token_core::Message::Transfer { to, amount: 77 }).expect("bytes");
    assert_eq!(ours, theirs, "token Transfer");
    let ours = borsh::to_vec(&names_core::TokenMessage::ReadState).expect("bytes");
    let theirs = borsh::to_vec(&token_core::Message::ReadState).expect("bytes");
    assert_eq!(ours, theirs, "token ReadState");
    let holding = token_core::TokenState::Holding(token_core::TokenHolding { definition_id: definition, balance: 9 }).encode();
    assert_eq!(
        borsh::from_slice::<names_core::TokenState>(&holding).expect("a holding"),
        names_core::TokenState::Holding { definition_id: definition, balance: 9 }
    );
    let definition_state = token_core::TokenState::Definition(token_core::TokenDefinition {
        name: "Names".into(),
        total_supply: 5,
        authority: Some(account),
    })
    .encode();
    assert_eq!(
        borsh::from_slice::<names_core::TokenState>(&definition_state).expect("a definition"),
        names_core::TokenState::Definition { name: "Names".into(), total_supply: 5, authority: Some(account) }
    );
    println!("ok   cross-check: the token Transfer/ReadState messages and token state agree with token_core");
}
