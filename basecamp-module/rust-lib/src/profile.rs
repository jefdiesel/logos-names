//! The network profile this module starts on (`profile.rs`; the custom networks a person adds are `network.rs`): one profile in the format of the repo's
//! `networks/*.json` (the same files the names CLI, the web app and the deploy kit read).
//!
//! Built in: `network.json` next to this crate, a copy of the repo's default profile that
//! `scripts/networks.mjs write` keeps (the module build sees only this folder). A profile of
//! the same name in `~/.config/logos-names/networks/<name>.json` replaces it without a rebuild.
//! The settings a person saves (sequencer, registry) still win over the profile, as before.
//!
//! The `names` CLI the module runs reads the same profile for the zone it signs for.

use std::sync::OnceLock;

use serde_json::Value;

const BUILT_IN: &str = include_str!("../network.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub rpc: String,
    /// Where this network's test-token faucet answers (`bridge_faucetInfo`, `bridge_faucet`), "" when none.
    pub faucet_rpc: String,
    /// Empty when the profile names none (a chain not deployed to yet).
    pub registry: String,
    pub retired_registries: Vec<String>,
    /// The chain's channel (64 hex characters), "" when the profile names none.
    pub channel_id: String,
    /// The LEZ version the chain runs (`0.4.1`), "" when not published.
    pub lez_version: String,
    /// The lez_nft program names are tied to, "" when none.
    pub nft: String,
    /// The NFT programs Collectibles lists from the start (`programs.nft_collections`, Names
    /// 0.26.9), empty when none: on this network's own chain and home zone only.
    pub nft_collections: Vec<String>,
    /// The lez-chunk content storage programs (ChunkTech files), empty when none: reads accept
    /// any of them, writes go to the first. `programs.lez_chunk` is a list; one string (a
    /// profile saved before format v2) reads as a list of one.
    pub lez_chunk: Vec<String>,
    /// The network's canonical token program (`programs.token`), "" when the profile names none.
    /// The one program besides the clock whose accounts a program call may reach
    /// (`call_reaches_tokens`, Names 0.21).
    pub token: String,
    /// Older token programs of this network (`programs.legacy_tokens`), empty when none. Vest's
    /// old deployment still pays out and refunds in them, so a program call may still reach
    /// their accounts (claim, cancel), but nothing new is made in them: holding set-ups, Add a
    /// token, the faucet and swaps use `token` only.
    pub legacy_tokens: Vec<String>,
    /// The tokens the profile knows by name (`tokens`: symbol, name, definitionId, decimals;
    /// Logos's AMM registry shape). Token decimals are not on chain, so this is where Assets,
    /// the sheets and the CLI learn that 1500000000000000000 TKNA is 1.5 (Names 0.22).
    pub tokens: Vec<KnownToken>,
    /// Logos's associated token account program (`programs.ata`), "" when none: each account's
    /// receive address for a token is a PDA of it (Names 0.22).
    pub ata: String,
    /// Logos's AMM program (`programs.amm`), "" when none (Names 0.23).
    pub amm: String,
    /// Logos's AMM config account (`programs.amm_config`), "" when none (Names 0.23).
    pub amm_config: String,
    /// Optional wrapped native LEZ configuration (`wrapped_native`: `{program, definition, symbol}`).
    /// `None` when absent or when `program` or `definition` is empty.
    pub wrapped_native: Option<WrappedNative>,
}

/// Optional wrapped native LEZ token configuration in a network profile (Names 0.23 Step 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedNative {
    pub program: String,
    pub definition: String,
    pub symbol: String,
}

fn wrapped_native_of(value: &Value) -> Option<WrappedNative> {
    let text = |key: &str| value[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let program = text("program")?;
    let definition = text("definition")?;
    let symbol = text("symbol").unwrap_or_else(|| "wLEZ".to_owned());
    Some(WrappedNative { program, definition, symbol })
}

/// A token the profile lists (`tokens`): its symbol, name, definition account and decimals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownToken {
    pub symbol: String,
    pub name: String,
    pub definition: String,
    pub decimals: u8,
}

/// The profile's `tokens` list: entries need a definitionId and a symbol; decimals at most 38
/// (u128), 0 when missing; the first entry for a definition wins.
fn known_tokens(value: &Value) -> Vec<KnownToken> {
    let mut out: Vec<KnownToken> = Vec::new();
    for t in value.as_array().map(Vec::as_slice).unwrap_or_default() {
        let text = |key: &str| t[key].as_str().map(str::trim).unwrap_or_default().to_owned();
        let (symbol, definition) = (text("symbol"), text("definitionId"));
        let decimals = t["decimals"].as_u64().unwrap_or(0);
        if symbol.is_empty() || definition.is_empty() || decimals > 38 || out.iter().any(|k| k.definition == definition) {
            continue;
        }
        out.push(KnownToken { name: text("name"), symbol, definition, decimals: decimals as u8 });
    }
    out
}

impl Profile {
    pub fn parse(text: &str) -> Option<Self> {
        let json: Value = serde_json::from_str(text).ok()?;
        let text_of = |value: &Value| value.as_str().map(str::trim).unwrap_or_default().to_owned();
        let name = text_of(&json["name"]);
        let rpc = text_of(&json["rpc"]);
        if name.is_empty() || !(rpc.starts_with("https://") || rpc.starts_with("http://")) {
            return None;
        }
        Some(Self {
            name,
            rpc,
            faucet_rpc: Some(text_of(&json["faucet_rpc"])).filter(|url| url.starts_with("https://") || url.starts_with("http://")).unwrap_or_default(),
            registry: text_of(&json["programs"]["registry"]),
            channel_id: text_of(&json["channel_id"]).to_ascii_lowercase(),
            lez_version: text_of(&json["lez_version"]),
            nft: text_of(&json["programs"]["nft"]),
            nft_collections: id_list(&json["programs"]["nft_collections"]),
            lez_chunk: id_list(&json["programs"]["lez_chunk"]),
            token: text_of(&json["programs"]["token"]),
            legacy_tokens: id_list(&json["programs"]["legacy_tokens"]),
            tokens: known_tokens(&json["tokens"]),
            ata: text_of(&json["programs"]["ata"]),
            amm: text_of(&json["programs"]["amm"]),
            amm_config: text_of(&json["programs"]["amm_config"]),
            wrapped_native: wrapped_native_of(&json["wrapped_native"]),
            retired_registries: json["programs"]["retired_registries"].as_array().into_iter().flatten().map(text_of).filter(|id| !id.is_empty()).collect(),
        })
    }
}

/// A list of account ids: a JSON list, or one string. Blank entries and repeats are dropped.
fn id_list(value: &Value) -> Vec<String> {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    let mut out: Vec<String> = Vec::new();
    for id in items.into_iter().filter_map(Value::as_str).map(str::trim).filter(|id| !id.is_empty()) {
        if !out.iter().any(|seen| seen == id) {
            out.push(id.to_owned());
        }
    }
    out
}

/// The built-in profile.
pub fn built_in() -> Profile {
    Profile::parse(BUILT_IN).expect("network.json is a profile")
}

/// The profile in use: the person's own file of the built-in one's name, if it reads; else
/// the built-in one. Read once.
pub fn profile() -> &'static Profile {
    static PROFILE: OnceLock<Profile> = OnceLock::new();
    PROFILE.get_or_init(|| {
        let built_in = built_in();
        #[cfg(not(test))]
        if let Some(home) = std::env::var_os("HOME") {
            let file = std::path::Path::new(&home).join(format!(".config/logos-names/networks/{}.json", built_in.name));
            if let Some(mine) = std::fs::read_to_string(file).ok().as_deref().and_then(Profile::parse) {
                return mine;
            }
        }
        built_in
    })
}

/// The sequencer a fresh module uses.
pub fn sequencer() -> &'static str {
    &profile().rpc
}

/// The profile's faucet endpoint ("" when it names none).
pub fn faucet_rpc() -> &'static str {
    &profile().faucet_rpc
}

/// The registry a fresh module uses ("" when the profile names none).
pub fn registry() -> &'static str {
    &profile().registry
}

/// The channel the profile's chain is on ("" when it names none).
pub fn channel() -> &'static str {
    &profile().channel_id
}

/// The LEZ version the profile's chain runs ("" when not published).
pub fn lez_version() -> &'static str {
    &profile().lez_version
}

/// The lez_nft program the profile's registry ties names to ("" when none).
pub fn nft() -> &'static str {
    &profile().nft
}

/// The NFT programs Collectibles lists from the start on the profile's chain, empty when none.
pub fn nft_collections() -> &'static [String] {
    &profile().nft_collections
}

/// The lez-chunk program the profile's chain writes ChunkTech files to: the first in the
/// profile's list ("" when none).
pub fn lez_chunk() -> &'static str {
    profile().lez_chunk.first().map_or("", String::as_str)
}

/// Every lez-chunk program a ChunkTech file on the profile's chain may be read from (the one
/// written to first).
pub fn lez_chunk_programs() -> &'static [String] {
    &profile().lez_chunk
}

/// The network's canonical token program ("" when the profile names none).
pub fn token() -> &'static str {
    &profile().token
}

/// The network's older token programs (`programs.legacy_tokens`), empty when none.
pub fn legacy_tokens() -> &'static [String] {
    &profile().legacy_tokens
}

/// The tokens the profile knows by name (symbol, name, decimals), for its own chain only.
pub fn tokens() -> &'static [KnownToken] {
    &profile().tokens
}

/// Logos's associated token account program ("" when the profile names none).
pub fn ata() -> &'static str {
    &profile().ata
}

/// Logos's AMM program ("" when the profile names none).
pub fn amm() -> &'static str {
    &profile().amm
}

/// Logos's AMM config account ("" when the profile names none).
pub fn amm_config() -> &'static str {
    &profile().amm_config
}

/// Optional wrapped native LEZ configuration (`None` when absent or empty).
pub fn wrapped_native() -> Option<&'static WrappedNative> {
    profile().wrapped_native.as_ref()
}

/// Registries a saved configuration may still name whose names use an older derivation
/// and can't be read by this version. They are ignored, and refused as destinations.
pub fn retired() -> impl Iterator<Item = &'static str> {
    profile().retired_registries.iter().map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_profile_is_the_repos_default() {
        let index: Value = serde_json::from_str(include_str!("../../../networks/index.json")).unwrap();
        let name = index["default"].as_str().unwrap();
        let repo = std::fs::read_to_string(format!("{}/../../networks/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        assert_eq!(BUILT_IN, repo, "run node scripts/networks.mjs write");
        assert_eq!(built_in().name, name);
    }

    #[test]
    fn a_profile_without_a_sequencer_is_not_one() {
        assert_eq!(Profile::parse(r#"{"name":"x","rpc":"ftp://a"}"#), None);
        assert_eq!(Profile::parse("not json"), None);
        let p = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{"registry":"","retired_registries":["A"]}}"#).unwrap();
        assert_eq!((p.registry.as_str(), p.retired_registries), ("", vec!["A".to_owned()]));
        let built = built_in();
        assert_eq!((built.channel_id.len(), built.lez_version.is_empty()), (64, false), "the default profile names its chain");
        assert_eq!(built.lez_chunk, ["Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb", "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE"]);
        let one = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{"lez_chunk":" A "}}"#).unwrap();
        assert_eq!(one.lez_chunk, ["A"], "a profile from before format v2 names one program");
        let list = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{"lez_chunk":["A","","B","A"]}}"#).unwrap();
        assert_eq!(list.lez_chunk, ["A", "B"]);
        assert!(Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{"lez_chunk":[]}}"#).unwrap().lez_chunk.is_empty());
    }

    /// Names 0.21: the testnet profile names the network's canonical token program; a profile
    /// without one names none.
    #[test]
    fn the_profile_names_the_network_s_token_program() {
        assert_eq!(built_in().token, "FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y");
        assert!(!built_in().amm.is_empty() && !built_in().amm_config.is_empty());
        assert_eq!(Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1"}"#).unwrap().token, "");
        assert_eq!(Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{"token":" A "}}"#).unwrap().token, "A");
    }

    /// Names 0.26.9: the NFT program of Logos Pioneers, its games and Zombies comes from the one
    /// network table; a profile without the list names none.
    #[test]
    fn the_profile_names_the_nft_programs_listed_from_the_start() {
        assert_eq!(built_in().nft_collections, ["DCRRy1brERFcJyHeUXHi84MLrwBB2gxM53kuT9Wxmw6w"]);
        for other in ["names-test", "local"] {
            let text = std::fs::read_to_string(format!("{}/../../networks/{other}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
            assert!(Profile::parse(&text).unwrap().nft_collections.is_empty(), "{other}");
        }
    }

    /// Names 0.22: the profile's `tokens` give a token's symbol and decimals (not on chain).
    #[test]
    fn the_profile_lists_known_tokens_with_their_decimals() {
        let tkna = built_in().tokens.into_iter().find(|t| t.symbol == "TKNA").expect("TKNA is listed");
        assert_eq!(tkna.decimals, 18);
        let names = built_in().tokens.into_iter().find(|t| t.symbol == "NAMES").expect("the Names token is listed");
        assert_eq!((names.definition.as_str(), names.decimals), ("F21hegrubm5UKSFQ8MienJXEqMrHL4J46GZUy9MBXEnk", 0));
        let p = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","tokens":[
            {"symbol":"A","name":"Aye","definitionId":"D1","decimals":6},
            {"symbol":"B","definitionId":"D1","decimals":2},
            {"symbol":"","definitionId":"D2"},
            {"symbol":"C","definitionId":"D3","decimals":39},
            {"symbol":"E","definitionId":"D4"}]}"#).unwrap();
        let shown: Vec<(&str, &str, u8)> = p.tokens.iter().map(|t| (t.symbol.as_str(), t.definition.as_str(), t.decimals)).collect();
        assert_eq!(shown, [("A", "D1", 6), ("E", "D4", 0)], "first wins; symbol needed; decimals at most 38, else 0");
    }

    #[test]
    fn wrapped_native_is_active_only_when_both_ids_are_set() {
        // The built-in testnet profile names the live wLEZ (2026-12-12).
        assert_eq!(built_in().wrapped_native.map(|w| w.definition), Some("Bd8TwAkxWSjVS28vHhcDUQa4S4WjhAiuzHF95ES3L8PN".to_owned()));
        assert_eq!(Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1"}"#).unwrap().wrapped_native, None);
        let p = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","wrapped_native":{"program":"P1","definition":"D1","symbol":"wLEZ"}}"#).unwrap();
        assert_eq!(p.wrapped_native, Some(WrappedNative { program: "P1".into(), definition: "D1".into(), symbol: "wLEZ".into() }));
        let half = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","wrapped_native":{"program":"P1","definition":""}}"#).unwrap();
        assert_eq!(half.wrapped_native, None);
    }

    #[test]
    fn faucet_rpc_is_read_when_http_and_ignored_otherwise() {
        assert_eq!(built_in().faucet_rpc, "https://lez.nameswallet.app/official");
        let bad = Profile::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","faucet_rpc":"ftp://x"}"#).unwrap();
        assert_eq!(bad.faucet_rpc, "");
    }
}
