//! The zone `lez-nft` signs for (LEZ v0.4.1 on: every signature covers it, PR #1168).
//!
//! Unpinned, the wallet asks the sequencer (`getZoneId`). `LEZ_NFT_ZONE_ID` pins one: it is
//! checked against the sequencer's, and a mismatch is refused before anything is signed. A
//! LEZ that signs no zone (v0.4.0, see lez-versions.json) ignores the pin.

use anyhow::{Result, bail};

/// Pins the zone (64 hex characters).
pub const ZONE_ENV: &str = "LEZ_NFT_ZONE_ID";

/// The LEZ version this build speaks (lez-versions.json `build`, via build.rs).
pub const LEZ_VERSION: &str = env!("LEZ_BUILD_VERSION");

pub fn hex32(text: &str) -> Option<[u8; 32]> {
    let text = text.trim().trim_start_matches("0x").to_ascii_lowercase();
    if text.len() != 64 {
        return None;
    }
    let mut out = [0_u8; 32];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn hex(zone: &[u8; 32]) -> String {
    zone.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The zone to sign for from the pinned one and what the sequencer at `rpc` said: both must
/// agree; one is enough; neither is an error.
pub fn choose_zone(pinned: Option<[u8; 32]>, from_rpc: Result<[u8; 32], String>, rpc: &str) -> Result<[u8; 32]> {
    match (pinned, from_rpc) {
        (Some(pinned), Ok(served)) if pinned != served => bail!(
            "the sequencer at {rpc} serves zone {}, but {ZONE_ENV} pins zone {}: wrong chain. Nothing was sent.",
            hex(&served),
            hex(&pinned)
        ),
        (Some(pinned), _) => Ok(pinned),
        (None, Ok(served)) => Ok(served),
        (None, Err(why)) => bail!("can't tell which zone the sequencer at {rpc} is ({why}), and {ZONE_ENV} pins none"),
    }
}

/// The pin from `LEZ_NFT_ZONE_ID`, if set.
pub fn pinned() -> Result<Option<[u8; 32]>> {
    match std::env::var(ZONE_ENV).ok().filter(|text| !text.trim().is_empty()) {
        None => Ok(None),
        Some(text) => match hex32(&text) {
            Some(zone) => Ok(Some(zone)),
            None => bail!("{ZONE_ENV} isn't 64 hex characters"),
        },
    }
}

/// The pinned zone, checked against the sequencer at `rpc` (unreachable: the pin is used).
/// None when nothing is pinned or this LEZ signs no zone.
#[cfg(lez_signs_zone)]
pub async fn checked(rpc: &str) -> Result<Option<[u8; 32]>> {
    use sequencer_service_rpc::{RpcClient as _, SequencerClientBuilder};
    let Some(pin) = pinned()? else { return Ok(None) };
    let served = match SequencerClientBuilder::default().build(rpc) {
        Ok(client) => client.get_zone_id().await.map(|zone| zone.0).map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    choose_zone(Some(pin), served, rpc).map(Some)
}

#[cfg(not(lez_signs_zone))]
pub async fn checked(_rpc: &str) -> Result<Option<[u8; 32]>> {
    pinned().map(|_| None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [0xA1; 32];
    const B: [u8; 32] = [0xB2; 32];

    #[test]
    fn the_four_cases() {
        assert_eq!(choose_zone(Some(A), Err("down".into()), "r").unwrap(), A);
        assert_eq!(choose_zone(None, Ok(B), "r").unwrap(), B);
        assert_eq!(choose_zone(Some(A), Ok(A), "r").unwrap(), A);
        let refused = choose_zone(Some(A), Ok(B), "http://seq").unwrap_err().to_string();
        assert!(refused.contains("serves zone b2b2") && refused.contains("pins zone a1a1") && refused.contains("Nothing was sent"), "{refused}");
        assert!(choose_zone(None, Err("down".into()), "r").is_err());
    }

    #[test]
    fn a_zone_id_is_64_hex() {
        assert_eq!(hex32(&"a1".repeat(32)), Some(A));
        assert_eq!(hex32("12"), None);
        assert_eq!(hex32(&"zz".repeat(32)), None);
    }

    #[test]
    fn the_build_version_is_in_the_table() {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../lez-versions.json")).unwrap();
        assert_eq!(table["build"], LEZ_VERSION);
        assert_eq!(table["versions"][LEZ_VERSION]["signs_zone"] == true, cfg!(lez_signs_zone));
    }
}
