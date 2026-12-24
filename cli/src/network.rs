//! The network `names` works on: one profile (`networks/<name>.json` in the repo, the same
//! files the Basecamp module, the web app and the deploy kit read) with the sequencer's RPC,
//! the LEZ version it runs, its channel and zone when pinned, and the program ids.
//!
//! Which profile: `--network` (or `LOGOS_NAMES_NETWORK`), a name or a path to a `.json` file;
//! default `networks/index.json`'s. A name is looked for in
//! `~/.config/logos-names/networks/<name>.json` first, so a profile is changed without a
//! rebuild; the repo's profiles are built in as the fallback. `--rpc` and `--program` still
//! override the profile's values for one command, and `LOGOS_NAMES_ZONE_ID` pins a zone.
//!
//! The LEZ version: this `names` speaks the one it is built against (the version table's
//! `build`; switching it is `scripts/networks.mjs`). A profile naming another is refused; a
//! profile naming none (a chain whose version isn't published yet) is taken as this one.
//!
//! The zone (versions whose signatures cover it, v0.4.1 on): the profile's `zone_id` if
//! pinned, else the sequencer's `getZoneId`. Both, and they differ: refused, nothing is sent.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::Value;

/// The LEZ version table (`networks/lez-versions.json`): this build's version is its `build`.
const VERSIONS: &str = include_str!("../../networks/lez-versions.json");
const INDEX: &str = include_str!("../../networks/index.json");
/// The repo's profiles, the fallback for a name with no file of its own.
const BUILT_IN: [(&str, &str); 3] = [
    ("lez-testnet", include_str!("../../networks/lez-testnet.json")),
    ("names-test", include_str!("../../networks/names-test.json")),
    ("local", include_str!("../../networks/local.json")),
];
/// Pins the zone, over the profile's `zone_id`.
pub const ZONE_ENV: &str = "LOGOS_NAMES_ZONE_ID";
/// How long the sequencer is given to say its zone.
const ZONE_WAIT: std::time::Duration = std::time::Duration::from_secs(8);

/// The LEZ version this `names` is built against (its Cargo tag is that version's `tag`).
pub fn build_version() -> String {
    let table: Value = serde_json::from_str(VERSIONS).expect("networks/lez-versions.json is JSON");
    table["build"].as_str().expect("networks/lez-versions.json has a build").to_owned()
}

/// What the version table says of `version`: whether it signs the zone, and the RPC method
/// that names it. None for a version not in the table.
pub fn version_entry(version: &str) -> Option<Value> {
    let table: Value = serde_json::from_str(VERSIONS).expect("networks/lez-versions.json is JSON");
    table["versions"].get(version).cloned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    /// Where it was read from: a file, or "built in".
    pub source: String,
    /// None: the profile doesn't say (not published yet); this build's version is used.
    pub lez_version: Option<String>,
    pub rpc: String,
    pub channel_id: Option<String>,
    pub zone_id: Option<[u8; 32]>,
    /// The zone was pinned by `LOGOS_NAMES_ZONE_ID`: it holds for any sequencer this command
    /// uses. A profile's own `zone_id` holds only for the profile's own sequencer.
    pub zone_from_env: bool,
    pub registry: Option<String>,
    pub nft: Option<String>,
    pub levels: Option<String>,
    pub token: Option<String>,
    /// Legacy token programs still readable alongside the official token program (e.g. DtFUN7).
    pub legacy_tokens: Vec<String>,
    /// Associated Token Account (ATA) program for the official token program.
    pub ata: Option<String>,
    /// AMM program on this network.
    pub amm: Option<String>,
    /// Live AMM config PDA for this network's default AMM instance.
    pub amm_config: Option<String>,
    /// Token faucet (`token_mint_authority`) program on this network.
    pub faucet: Option<String>,
    /// TWAP oracle program on this network.
    pub twap_oracle: Option<String>,
    /// The lez-chunk programs (ChunkTech files): reads accept any of them, writes go to the
    /// first. Empty when the profile names none. `programs.lez_chunk` is a list; a single
    /// string (profiles saved before format v2) reads as a list of one.
    pub lez_chunk: Vec<String>,
    pub retired_registries: Vec<String>,
    /// Tokens the profile knows the scale of: `tokens`, entries in the shape of Logos's AMM
    /// registry (`symbol`, `name`, `definitionId`, `decimals`). The token program stores no
    /// decimals, so amounts of an unlisted token are shown in base units only.
    pub tokens: Vec<KnownToken>,
    /// Optional wrapped native LEZ token (`wrapped_native`: `{program, definition, symbol}`).
    /// `None` when absent or when `program` or `definition` is empty.
    pub wrapped_native: Option<WrappedNative>,
}

/// Optional wrapped native LEZ configuration in a network profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedNative {
    pub program: String,
    pub definition: String,
    pub symbol: String,
}

fn wrapped_native(value: &Value) -> Option<WrappedNative> {
    let text = |key: &str| value[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let program = text("program")?;
    let definition = text("definition")?;
    let symbol = text("symbol").unwrap_or_else(|| "wLEZ".to_owned());
    Some(WrappedNative { program, definition, symbol })
}

/// A token from a profile's `tokens` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownToken {
    pub symbol: String,
    pub name: String,
    pub definition: String,
    pub decimals: u8,
}

/// The profile's `tokens`: an entry needs a `definitionId` and a `symbol`; `decimals` (0 to 38)
/// is 0 when absent, as in Logos's registry. Malformed entries are skipped, repeats keep the first.
fn known_tokens(value: &Value) -> Vec<KnownToken> {
    let mut out: Vec<KnownToken> = Vec::new();
    for entry in value.as_array().into_iter().flatten() {
        let text = |key: &str| entry[key].as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let (Some(definition), Some(symbol)) = (text("definitionId"), text("symbol")) else { continue };
        let decimals = match &entry["decimals"] {
            Value::Null => 0,
            other => match other.as_u64().filter(|d| *d <= 38) {
                Some(d) => d as u8,
                None => continue,
            },
        };
        if out.iter().any(|seen| seen.definition == definition) {
            continue;
        }
        out.push(KnownToken { name: text("name").unwrap_or_else(|| symbol.clone()), symbol, definition, decimals });
    }
    out
}

fn hex32(text: &str) -> Option<[u8; 32]> {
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

pub fn zone_hex(zone: &[u8; 32]) -> String {
    zone.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A list of account ids from a profile: a JSON list, or one string (older profiles).
/// Blank entries and repeats are dropped; the order is kept.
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

impl Network {
    /// A profile from its JSON text; `source` says where it came from, for errors.
    pub fn parse(text: &str, source: &str) -> Result<Self> {
        let json: Value = serde_json::from_str(text).with_context(|| format!("the network profile {source} isn't JSON"))?;
        let text_of = |value: &Value| value.as_str().map(str::trim).filter(|text| !text.is_empty()).map(str::to_owned);
        let name = text_of(&json["name"]).ok_or_else(|| anyhow!("the network profile {source} has no name"))?;
        let lez_version = text_of(&json["lez_version"]);
        let rpc = text_of(&json["rpc"]).ok_or_else(|| anyhow!("the network profile {source} has no rpc"))?;
        let zone_id = match text_of(&json["zone_id"]) {
            Some(zone) => Some(hex32(&zone).ok_or_else(|| anyhow!("zone_id in the network profile {source} isn't 64 hex characters"))?),
            None => None,
        };
        let channel_id = match text_of(&json["channel_id"]) {
            Some(channel) if hex32(&channel).is_some() => Some(channel.to_ascii_lowercase()),
            Some(_) => bail!("channel_id in the network profile {source} isn't 64 hex characters"),
            None => None,
        };
        let programs = &json["programs"];
        Ok(Self {
            name,
            source: source.to_owned(),
            lez_version,
            rpc,
            channel_id,
            zone_id,
            zone_from_env: false,
            registry: text_of(&programs["registry"]),
            nft: text_of(&programs["nft"]),
            levels: text_of(&programs["levels"]),
            token: text_of(&programs["token"]),
            legacy_tokens: id_list(&programs["legacy_tokens"]),
            ata: text_of(&programs["ata"]),
            amm: text_of(&programs["amm"]),
            amm_config: text_of(&programs["amm_config"]),
            faucet: text_of(&programs["faucet"]),
            twap_oracle: text_of(&programs["twap_oracle"]),
            lez_chunk: id_list(&programs["lez_chunk"]),
            retired_registries: programs["retired_registries"].as_array().into_iter().flatten().filter_map(text_of).collect(),
            tokens: known_tokens(&json["tokens"]),
            wrapped_native: wrapped_native(&json["wrapped_native"]),
        })
    }

    /// The repo's profile called `name`, as built in.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn built_in(name: &str) -> Result<Self> {
        let (_, text) = BUILT_IN.iter().find(|(known, _)| *known == name).ok_or_else(|| anyhow!("no built-in network called {name}"))?;
        Self::parse(text, &format!("{name} (built in)"))
    }

    /// The LEZ version this profile is used with: its own, else this build's.
    pub fn version(&self) -> String {
        self.lez_version.clone().unwrap_or_else(build_version)
    }

    /// The profile `selected` names (a name or a `.json` path), else the default one, with
    /// `LOGOS_NAMES_ZONE_ID` applied. Refused when it is for another LEZ version than this
    /// build speaks.
    pub fn load(selected: Option<&str>) -> Result<Self> {
        let mut network = Self::find(selected, user_dir().as_deref())?;
        if let Some(zone) = std::env::var(ZONE_ENV).ok().filter(|zone| !zone.trim().is_empty()) {
            network.zone_id = Some(hex32(&zone).ok_or_else(|| anyhow!("{ZONE_ENV} isn't 64 hex characters"))?);
            network.zone_from_env = true;
        }
        network.check_version(&build_version())?;
        Ok(network)
    }

    fn find(selected: Option<&str>, user_dir: Option<&Path>) -> Result<Self> {
        let index: Value = serde_json::from_str(INDEX).expect("networks/index.json is JSON");
        let default = index["default"].as_str().expect("networks/index.json has a default");
        let selected = selected.map(str::trim).filter(|text| !text.is_empty()).unwrap_or(default);
        if selected.contains('/') || selected.ends_with(".json") {
            let text = std::fs::read_to_string(selected).with_context(|| format!("cannot read the network profile {selected}"))?;
            return Self::parse(&text, selected);
        }
        if let Some(file) = user_dir.map(|dir| dir.join(format!("{selected}.json"))).filter(|file| file.is_file()) {
            let text = std::fs::read_to_string(&file).with_context(|| format!("cannot read the network profile {}", file.display()))?;
            return Self::parse(&text, &file.display().to_string());
        }
        match BUILT_IN.iter().find(|(name, _)| *name == selected) {
            Some((_, text)) => Self::parse(text, &format!("{selected} (built in)")),
            None => bail!(
                "there is no network called {selected}: the built-in ones are {}, or put a profile at ~/.config/logos-names/networks/{selected}.json, or give a path to one",
                BUILT_IN.map(|(name, _)| name).join(", ")
            ),
        }
    }

    /// Refuses a profile for another LEZ version than `build`: this `names` signs and builds
    /// transactions the way its own LEZ version does, and no other.
    pub fn check_version(&self, build: &str) -> Result<()> {
        let Some(version) = &self.lez_version else { return Ok(()) };
        if version_entry(version).is_none() {
            bail!("the network profile {} says LEZ {version}, which networks/lez-versions.json doesn't know", self.source);
        }
        if version != build {
            bail!(
                "the network profile {} is for LEZ {version}, and this names is built for LEZ {build}: use a names built for LEZ {version} (set build in networks/lez-versions.json, then scripts/networks.mjs write), or correct lez_version in the profile",
                self.source
            );
        }
        Ok(())
    }

    /// Whether this LEZ version's signatures cover the zone.
    pub fn signs_zone(&self) -> bool {
        version_entry(&self.version()).is_some_and(|entry| entry["signs_zone"] == true)
    }

    /// The zone to sign for on the sequencer at `rpc`, checked: the pinned one and the
    /// sequencer's must agree. None when this version signs no zone, or nothing is pinned
    /// (the wallet then asks the sequencer itself).
    pub fn checked_zone(&self, rpc: &str) -> Result<Option<[u8; 32]>> {
        if !self.signs_zone() {
            return Ok(None);
        }
        match self.pin_for(rpc) {
            None => Ok(None),
            Some(pinned) => choose_zone(Some(pinned), read_zone(rpc), rpc).map(Some),
        }
    }
}

impl Network {
    /// The pinned zone that holds for the sequencer at `rpc`: `LOGOS_NAMES_ZONE_ID` for any;
    /// the profile's `zone_id` only for the profile's own sequencer (another one, given with
    /// `--rpc` as the Basecamp module does for an added zone, may be another chain).
    pub fn pin_for(&self, rpc: &str) -> Option<[u8; 32]> {
        let same = |a: &str, b: &str| a.trim_end_matches('/') == b.trim_end_matches('/');
        self.zone_id.filter(|_| self.zone_from_env || same(rpc, &self.rpc))
    }
}

/// Where a user's own profiles are: `~/.config/logos-names/networks`.
fn user_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| Path::new(&home).join(".config/logos-names/networks"))
}

/// The zone to sign for, from the one `pinned` (profile or env) and what the sequencer at
/// `rpc` said (`from_rpc`): both must agree; one is enough; with neither, nothing can be signed.
pub fn choose_zone(pinned: Option<[u8; 32]>, from_rpc: Result<[u8; 32], String>, rpc: &str) -> Result<[u8; 32]> {
    match (pinned, from_rpc) {
        (Some(pinned), Ok(served)) if pinned != served => bail!(
            "the sequencer at {rpc} serves zone {}, but the network profile pins zone {}: wrong chain, or the profile is out of date. Nothing was sent.",
            zone_hex(&served),
            zone_hex(&pinned)
        ),
        (Some(pinned), _) => Ok(pinned),
        (None, Ok(served)) => Ok(served),
        (None, Err(why)) => bail!("can't tell which zone the sequencer at {rpc} is ({why}), and the network profile pins none"),
    }
}

/// Asks the sequencer at `rpc` for its zone (`getZoneId`).
pub fn read_zone(rpc: &str) -> Result<[u8; 32], String> {
    let body = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "getZoneId", "params": [] });
    let text = ureq::post(rpc)
        .config()
        .timeout_global(Some(ZONE_WAIT))
        .build()
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|error| format!("it can't be reached: {error}"))?
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("its answer can't be read: {error}"))?;
    let reply: Value = serde_json::from_str(&text).map_err(|_| "it didn't answer as a sequencer does".to_owned())?;
    if let Some(error) = reply.get("error") {
        return Err(format!("getZoneId: {error}"));
    }
    let named = reply["result"].as_str().ok_or_else(|| "it named no zone".to_owned())?;
    hex32(named).ok_or_else(|| "its zone isn't 64 hex characters".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 32] = [0xA1; 32];
    const B: [u8; 32] = [0xB2; 32];

    #[test]
    fn a_pinned_zone_alone_is_used() {
        assert_eq!(choose_zone(Some(A), Err("down".into()), "rpc").unwrap(), A);
    }

    #[test]
    fn the_sequencers_zone_alone_is_used() {
        assert_eq!(choose_zone(None, Ok(B), "rpc").unwrap(), B);
    }

    #[test]
    fn a_pin_and_the_sequencer_agreeing_is_that_zone() {
        assert_eq!(choose_zone(Some(A), Ok(A), "rpc").unwrap(), A);
    }

    #[test]
    fn a_pin_the_sequencer_contradicts_is_refused() {
        let error = choose_zone(Some(A), Ok(B), "http://seq").unwrap_err().to_string();
        assert!(error.starts_with("the sequencer at http://seq serves zone b2b2"), "{error}");
        assert!(error.contains("pins zone a1a1"), "{error}");
        assert!(error.contains("Nothing was sent"), "{error}");
    }

    #[test]
    fn no_pin_and_no_answer_is_refused() {
        assert!(choose_zone(None, Err("it can't be reached".into()), "rpc").is_err());
    }

    #[test]
    fn every_built_in_profile_reads_and_is_for_this_build() {
        for (name, text) in BUILT_IN {
            let network = Network::parse(text, name).unwrap();
            assert_eq!(network.name, name);
            network.check_version(&build_version()).unwrap();
        }
        let index: Value = serde_json::from_str(INDEX).unwrap();
        let listed: Vec<&str> = index["networks"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
        assert_eq!(listed, BUILT_IN.map(|(name, _)| name));
        assert_eq!(
            Network::built_in("lez-testnet").unwrap().lez_chunk,
            ["Gh1qTEPBjXcSTrWFuyG5vH3WqtKYesMCHoALGCjKCRVb", "G6P3usoP91WiTi8ZnvtMLfPgayK5z8wCtoXqC4uJmCHE"],
            "the v2 program is written to, the v1 program still read"
        );
        assert!(Network::built_in("local").unwrap().lez_chunk.is_empty());
        let testnet = Network::built_in("lez-testnet").unwrap();
        assert_eq!(testnet.token.as_deref(), Some("FWX7CEBW3fkYDYgrJUVvuhDgEP1XEk7QmnVkAjAbaK2Y"));
        assert_eq!(testnet.legacy_tokens, ["DtFUN7joKQBivAnKkRhDzrsr54UggtV9bDyhngCS8BzD"]);
        assert_eq!(testnet.ata.as_deref(), Some("CvZx4rWpfZ4hFsoUxsDNzH7ZN9R4xX8hgzdyegMoGMeQ"));
        assert_eq!(testnet.amm.as_deref(), Some("G5nxpNTPv63KEjGG91FoE68g3oukpvAMp69AMhrbCYBK"));
        assert_eq!(testnet.amm_config.as_deref(), Some("6JjeoMb4F6kcNZtNv5TjNaf5aBgYG889w2jpMWE7Bjxr"));
        assert_eq!(testnet.faucet.as_deref(), Some("5xNv1AqdHaU7JyFSazAajNmT11RRXAuY6Ea4MieZetDx"));
        assert_eq!(testnet.twap_oracle.as_deref(), Some("8fLumb9URzazXdU4ytRzCcgzyZD9pecB36QgxwLyMqd9"));
        assert_eq!(testnet.levels, None);
        // The Basecamp module's bundled profile stays identical to networks/lez-testnet.json.
        assert_eq!(BUILT_IN[0].1, include_str!("../../basecamp-module/rust-lib/network.json"));
    }

    #[test]
    fn tokens_list_the_scale_of_known_tokens() {
        let testnet = Network::built_in("lez-testnet").unwrap();
        let tkna = testnet.tokens.iter().find(|token| token.symbol == "TKNA").expect("TKNA is listed");
        assert_eq!((tkna.definition.as_str(), tkna.decimals), ("HmECYnR1VwgxM61FcoFPvx2JCF9MDx9jmYKapVx1VGb", 18));
        let with = |tokens: &str| Network::parse(&format!(r#"{{"name":"x","rpc":"http://127.0.0.1:1","programs":{{}},"tokens":{tokens}}}"#), "x").unwrap().tokens;
        // No decimals is 0, as in Logos's registry; a bad scale or a missing id or symbol drops the entry; repeats keep the first.
        let read = with(r#"[{"symbol":"A","definitionId":"D1"},{"symbol":"B","definitionId":"D2","decimals":39},{"definitionId":"D3","decimals":6},{"symbol":"C","definitionId":"D1","decimals":6}]"#);
        assert_eq!(read, [KnownToken { symbol: "A".into(), name: "A".into(), definition: "D1".into(), decimals: 0 }]);
        assert!(Network::parse(r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{}}"#, "x").unwrap().tokens.is_empty());
    }

    #[test]
    fn lez_chunk_reads_a_list_or_one_string() {
        let with = |programs: &str| Network::parse(&format!(r#"{{"name":"x","rpc":"http://127.0.0.1:1","programs":{programs}}}"#), "x").unwrap().lez_chunk;
        assert_eq!(with(r#"{"lez_chunk":["A","B"]}"#), ["A", "B"]);
        assert_eq!(with(r#"{"lez_chunk":" A "}"#), ["A"]);
        assert_eq!(with(r#"{"lez_chunk":""}"#), Vec::<String>::new());
        assert_eq!(with(r#"{"lez_chunk":["A",""," B ","A"]}"#), ["A", "B"]);
        assert_eq!(with("{}"), Vec::<String>::new());
    }

    #[test]
    fn a_profile_names_its_version_or_takes_the_builds() {
        let mut network = Network::parse(BUILT_IN[2].1, "local").unwrap();
        assert_eq!(network.lez_version, None);
        assert_eq!(network.version(), build_version());
        network.check_version(&build_version()).unwrap();
        network.lez_version = Some("0.4.1".into());
        assert!(network.signs_zone());
        network.lez_version = Some("0.4.0".into());
        assert!(!network.signs_zone());
        let refused = network.check_version("0.4.1").unwrap_err().to_string();
        assert!(refused.contains("is for LEZ 0.4.0, and this names is built for LEZ 0.4.1"), "{refused}");
        network.lez_version = Some("9.9.9".into());
        assert!(network.check_version("0.4.1").unwrap_err().to_string().contains("doesn't know"));
    }

    #[test]
    fn a_zone_is_checked_only_for_a_version_that_signs_it() {
        let mut network = Network::parse(BUILT_IN[2].1, "local").unwrap();
        network.rpc = "http://127.0.0.1:9".into();
        network.zone_id = Some(A);
        network.lez_version = Some("0.4.0".into());
        // v0.4.0 signs no zone: nothing is asked, nothing is pinned.
        assert_eq!(network.checked_zone("http://127.0.0.1:9").unwrap(), None);
        network.lez_version = Some("0.4.1".into());
        // Pinned and the sequencer can't be reached: the pin is used.
        assert_eq!(network.checked_zone("http://127.0.0.1:9").unwrap(), Some(A));
    }

    #[test]
    fn a_users_profile_wins_over_the_built_in_one_and_a_path_is_read() {
        let dir = crate::test_support::TempDir::new("network");
        let mine = BUILT_IN[0].1.replace("https://testnet.lez.logos.co", "http://127.0.0.1:9");
        std::fs::write(dir.join("lez-testnet.json"), &mine).unwrap();
        assert_eq!(Network::find(Some("lez-testnet"), Some(dir.path())).unwrap().rpc, "http://127.0.0.1:9");
        assert_eq!(Network::find(None, Some(dir.path())).unwrap().rpc, "http://127.0.0.1:9");
        assert_eq!(Network::find(Some("local"), Some(dir.path())).unwrap().rpc, "http://127.0.0.1:3940");
        let path = dir.join("lez-testnet.json");
        assert_eq!(Network::find(Some(path.to_str().unwrap()), None).unwrap().rpc, "http://127.0.0.1:9");
        assert!(Network::find(Some("nowhere"), Some(dir.path())).unwrap_err().to_string().starts_with("there is no network called nowhere"));
    }

    #[test]
    fn a_profiles_pin_holds_for_its_own_sequencer_and_the_envs_for_any() {
        let mut network = Network::parse(BUILT_IN[2].1, "local").unwrap();
        network.zone_id = Some(A);
        assert_eq!(network.pin_for("http://127.0.0.1:3940/"), Some(A));
        assert_eq!(network.pin_for("http://127.0.0.1:4000"), None, "another sequencer: the wallet asks it");
        network.zone_from_env = true;
        assert_eq!(network.pin_for("http://127.0.0.1:4000"), Some(A));
    }

    #[test]
    fn wrapped_native_is_active_only_when_both_ids_are_set() {
        let testnet = Network::built_in("lez-testnet").unwrap();
        // The testnet profile names the live wLEZ (2026-12-12).
        assert_eq!(testnet.wrapped_native.as_ref().map(|w| w.definition.as_str()), Some("Bd8TwAkxWSjVS28vHhcDUQa4S4WjhAiuzHF95ES3L8PN"));
        assert_eq!(Network::built_in("local").unwrap().wrapped_native, None);
        let active = Network::parse(
            r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{},"wrapped_native":{"program":"P1","definition":"D1","symbol":"wLEZ"}}"#,
            "x",
        )
        .unwrap();
        assert_eq!(
            active.wrapped_native,
            Some(WrappedNative { program: "P1".into(), definition: "D1".into(), symbol: "wLEZ".into() })
        );
        let default_sym = Network::parse(
            r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{},"wrapped_native":{"program":"P1","definition":"D1"}}"#,
            "x",
        )
        .unwrap();
        assert_eq!(default_sym.wrapped_native.unwrap().symbol, "wLEZ");
        let half = Network::parse(
            r#"{"name":"x","rpc":"http://127.0.0.1:1","programs":{},"wrapped_native":{"program":"P1","definition":"","symbol":"wLEZ"}}"#,
            "x",
        )
        .unwrap();
        assert_eq!(half.wrapped_native, None);
    }

    #[test]
    fn a_bad_zone_id_is_refused() {
        let bad = BUILT_IN[2].1.replace(r#""zone_id": """#, r#""zone_id": "12""#);
        assert!(Network::parse(&bad, "local").unwrap_err().to_string().contains("zone_id"));
        let pinned = BUILT_IN[2].1.replace(r#""zone_id": """#, &format!(r#""zone_id": "{}""#, zone_hex(&A)));
        assert_eq!(Network::parse(&pinned, "local").unwrap().zone_id, Some(A));
    }
}
