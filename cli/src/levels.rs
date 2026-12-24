//! `names level share|list|hide`: the Level Builder public directory on LEZ.
//!
//! Mirrors `board.rs` for LNS name holder lookup, signing/proving, and program
//! calls, while reading the directory directly with plain account reads (`dir`
//! and `entry/<i>`).

use super::*;
use level_directory_core::{
    Directory, Entry, Instruction as LevelInstruction, KIND_GAME, KIND_LEVEL, MAX_BYTES,
    MAX_CID_LEN, MAX_DIFFICULTY, MAX_HEIGHT, MAX_KEY_LEN, MAX_TITLE_LEN, MAX_WIDTH, MIN_BYTES,
    MIN_HEIGHT, MIN_WIDTH, Message as LevelMessage, REGISTRY as LEVELS_REGISTRY,
    VERSION as LEVELS_VERSION,
};

/// Resolves the level directory program ID: `LOGOS_LEVELS_PROGRAM` env var,
/// else the active network profile's `programs.levels`, else an error.
pub fn levels_program(net: &network::Network) -> Result<AccountId> {
    levels_program_from(
        std::env::var("LOGOS_LEVELS_PROGRAM").ok().as_deref(),
        net.levels.as_deref(),
    )
}

fn levels_program_from(env_val: Option<&str>, profile_val: Option<&str>) -> Result<AccountId> {
    if let Some(text) = env_val.map(str::trim).filter(|s| !s.is_empty()) {
        return text
            .parse()
            .map_err(|_| anyhow!("LOGOS_LEVELS_PROGRAM is not a program ID: {text}"));
    }
    if let Some(text) = profile_val.map(str::trim).filter(|s| !s.is_empty()) {
        return text
            .parse()
            .map_err(|_| anyhow!("the network profile's programs.levels is not a program ID: {text}"));
    }
    bail!("no level directory is deployed on this network yet");
}

/// Subcommands under `names level`.
#[derive(Debug, Clone, Subcommand)]
pub enum LevelCommand {
    /// Share a platformer level or game in the public directory as one of your LNS names.
    Share(ShareArgs),
    /// List shared levels and games directly from the directory's accounts.
    List {
        /// Print a JSON array with every field.
        #[arg(long)]
        json: bool,
        /// Include hidden entries.
        #[arg(long)]
        all: bool,
    },
    /// Hide an entry you shared (signed by the entry's author account).
    Hide {
        /// Directory index of the entry to hide.
        index: u64,
    },
}

/// Arguments for `names level share`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct ShareArgs {
    /// Top-level LNS name to share as; this wallet must hold it.
    #[arg(long, value_parser = parse_level_name)]
    pub name: String,
    /// ChunkTech CID of the level or game file (1-100 ASCII letters and digits).
    #[arg(long, value_parser = parse_cid)]
    pub cid: String,
    /// Level or game key/slug (1-32 chars of a-z, 0-9, -, _).
    #[arg(long, value_parser = parse_key)]
    pub key: String,
    /// Display title (1-64 non-blank Unicode characters, no control chars).
    #[arg(long, value_parser = parse_title)]
    pub title: String,
    /// Level width in cells (1-65535).
    #[arg(long, value_parser = parse_width)]
    pub width: u32,
    /// Level height in cells (1-1024).
    #[arg(long, value_parser = parse_height)]
    pub height: u16,
    /// Level file size in bytes (1-16777216).
    #[arg(long, value_parser = parse_bytes)]
    pub bytes: u32,
    /// Difficulty rating: 0 (not given) or 1-5.
    #[arg(long, default_value_t = 0, value_parser = parse_difficulty)]
    pub difficulty: u8,
    /// Entry kind: `level` or `game`.
    #[arg(long, default_value = "level", value_parser = parse_kind)]
    pub kind: u8,
    /// Print the instruction and declared actors without sending a transaction.
    #[arg(long)]
    pub dry_run: bool,
}

fn parse_level_name(input: &str) -> Result<String, String> {
    let name = parse_name(input)?;
    if split_subname(&name).is_some() {
        return Err(format!(
            "{name} is a subname; share with a top-level LNS name"
        ));
    }
    names_core::validate_label(&name).map_err(str::to_owned)?;
    Ok(name)
}

fn parse_cid(input: &str) -> Result<String, String> {
    if input.is_empty()
        || input.len() > MAX_CID_LEN
        || !input.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(format!(
            "a CID is 1-{MAX_CID_LEN} ASCII letters and digits"
        ));
    }
    Ok(input.to_owned())
}

fn parse_key(input: &str) -> Result<String, String> {
    if input.is_empty()
        || input.len() > MAX_KEY_LEN
        || !input
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(format!(
            "a key is 1-{MAX_KEY_LEN} characters of a-z, 0-9, - and _"
        ));
    }
    Ok(input.to_owned())
}

fn parse_title(input: &str) -> Result<String, String> {
    let chars = input.chars().count();
    if !(1..=MAX_TITLE_LEN).contains(&chars) || input.trim().is_empty() {
        return Err(format!("a title is 1-{MAX_TITLE_LEN} non-blank characters"));
    }
    if input.chars().any(char::is_control) {
        return Err("a title may not contain control characters".to_owned());
    }
    Ok(input.to_owned())
}

fn parse_width(input: &str) -> Result<u32, String> {
    let width: u32 = input
        .parse()
        .map_err(|_| format!("invalid width: {input}"))?;
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&width) {
        return Err(format!("width must be {MIN_WIDTH}..={MAX_WIDTH}"));
    }
    Ok(width)
}

fn parse_height(input: &str) -> Result<u16, String> {
    let height: u16 = input
        .parse()
        .map_err(|_| format!("invalid height: {input}"))?;
    if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&height) {
        return Err(format!("height must be {MIN_HEIGHT}..={MAX_HEIGHT}"));
    }
    Ok(height)
}

fn parse_bytes(input: &str) -> Result<u32, String> {
    let bytes: u32 = input
        .parse()
        .map_err(|_| format!("invalid bytes: {input}"))?;
    if !(MIN_BYTES..=MAX_BYTES).contains(&bytes) {
        return Err(format!("bytes must be {MIN_BYTES}..={MAX_BYTES}"));
    }
    Ok(bytes)
}

fn parse_difficulty(input: &str) -> Result<u8, String> {
    let difficulty: u8 = input
        .parse()
        .map_err(|_| format!("invalid difficulty: {input}"))?;
    if difficulty > MAX_DIFFICULTY {
        return Err(format!("difficulty must be 0..={MAX_DIFFICULTY}"));
    }
    Ok(difficulty)
}

fn parse_kind(input: &str) -> Result<u8, String> {
    match input.trim().to_ascii_lowercase().as_str() {
        "level" => Ok(KIND_LEVEL),
        "game" => Ok(KIND_GAME),
        _ => Err("kind must be `level` or `game`".to_owned()),
    }
}

pub fn kind_name(kind: u8) -> &'static str {
    match kind {
        KIND_LEVEL => "level",
        KIND_GAME => "game",
        _ => "unknown",
    }
}

/// Builds the `level_directory_core::Instruction::Share` for `args`, `name_id`, and `now`.
pub fn build_share_instruction(args: &ShareArgs, name_id: NameId, now: u64) -> LevelInstruction {
    LevelInstruction::Share {
        name_id,
        kind: args.kind,
        cid: args.cid.clone(),
        key: args.key.clone(),
        title: args.title.clone(),
        name: args.name.clone(),
        width: args.width,
        height: args.height,
        bytes: args.bytes,
        difficulty: args.difficulty,
        now,
    }
}

/// Encodes a `Share` instruction into the exact borsh message bytes sent to the program.
pub fn encode_share_message(args: &ShareArgs, name_id: NameId, now: u64) -> Result<Vec<u8>> {
    let instruction = build_share_instruction(args, name_id, now);
    borsh::to_vec(&LevelMessage::Instruction(instruction))
        .context("failed to encode Share instruction")
}

/// Encodes a `Hide` instruction into the exact borsh message bytes sent to the program.
pub fn encode_hide_message(index: u64) -> Result<Vec<u8>> {
    borsh::to_vec(&LevelMessage::Instruction(LevelInstruction::Hide { index }))
        .context("failed to encode Hide instruction")
}

/// Decodes the `dir` account state into the current entry count (`0` if uninitialized).
pub fn decode_dir_count(bytes: &[u8]) -> Result<u64> {
    if bytes.is_empty() {
        return Ok(0);
    }
    let dir: Directory = borsh::from_slice(bytes)
        .context("the level directory counter account does not decode")?;
    if dir.version != LEVELS_VERSION {
        bail!(
            "the level directory counter has unknown version {}",
            dir.version
        );
    }
    Ok(dir.count)
}

/// Re-derives the v8 `slot_id` for `name` (with caching) and checks it matches `name_id`.
pub fn verify_entry_name(
    name: &str,
    name_id: &NameId,
    cache: &mut std::collections::BTreeMap<String, Option<NameId>>,
) -> bool {
    let derived = cache.entry(name.to_owned()).or_insert_with(|| {
        if names_core::validate_label(name).is_err() {
            return None;
        }
        Some(v8::slot_id(name, &derive(name).id))
    });
    derived.as_ref() == Some(name_id)
}

/// One entry as `names level list` prints it (`--json` or human line).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LevelRow {
    pub address: String,
    pub version: u8,
    pub index: u64,
    pub cid: String,
    pub kind: u8,
    pub kind_name: &'static str,
    pub key: String,
    pub title: String,
    pub name_id: String,
    pub name: String,
    pub name_ok: bool,
    pub author: String,
    pub width: u32,
    pub height: u16,
    pub bytes: u32,
    pub difficulty: u8,
    pub at: u64,
    pub hidden: bool,
}

impl LevelRow {
    fn from_entry(levels: &AccountId, entry: Entry, name_ok: bool) -> Self {
        Self {
            address: level_directory_core::entry_address(levels, entry.index).to_string(),
            version: entry.version,
            index: entry.index,
            cid: entry.cid,
            kind: entry.kind,
            kind_name: kind_name(entry.kind),
            key: entry.key,
            title: entry.title,
            name_id: hex::encode(entry.name_id),
            name: entry.name,
            name_ok,
            author: entry.author.to_string(),
            width: entry.width,
            height: entry.height,
            bytes: entry.bytes,
            difficulty: entry.difficulty,
            at: entry.at,
            hidden: entry.hidden,
        }
    }
}

/// Formats one directory entry for human output:
/// `#index  name/title  kind  width×height  bytes  difficulty  cid`
pub fn format_level_line(row: &LevelRow) -> String {
    let who = if row.name_ok {
        row.name.clone()
    } else {
        format!("{}[unverified]", row.name)
    };
    let difficulty = if row.difficulty == 0 {
        "-".to_owned()
    } else {
        format!("{}/5", row.difficulty)
    };
    let hidden = if row.hidden { "  [hidden]" } else { "" };
    format!(
        "#{}  {}/{}  {}  {}×{}  {}B  {}  {}{}",
        row.index,
        who,
        row.title,
        row.kind_name,
        row.width,
        row.height,
        row.bytes,
        difficulty,
        row.cid,
        hidden
    )
}

fn pda_mention(program: AccountId, seed: PdaSeed) -> AccountMention {
    AccountIdentity::PublicPda { program, seed }.select_program_actor_state(program)
}

fn build_share_mentions(
    root: AccountMention,
    registry: AccountId,
    levels: AccountId,
    name_id: &NameId,
    next_index: u64,
    cid: &str,
) -> Vec<AccountMention> {
    vec![
        root,
        pda_mention(registry, name_seeds(name_id)[0]),
        pda_mention(levels, level_directory_core::dir_seed()),
        pda_mention(levels, level_directory_core::seen_seed(cid)),
        pda_mention(levels, level_directory_core::entry_seed(next_index)),
    ]
}

fn build_hide_mentions(root: AccountMention, levels: AccountId, index: u64) -> Vec<AccountMention> {
    vec![
        root,
        pda_mention(levels, level_directory_core::entry_seed(index)),
    ]
}

impl Client {
    pub async fn level(&mut self, command: LevelCommand, net: &network::Network) -> Result<()> {
        match command {
            LevelCommand::Share(args) => self.level_share(args, net).await,
            LevelCommand::List { json, all } => self.level_list(net, json, all).await,
            LevelCommand::Hide { index } => self.level_hide(index, net).await,
        }
    }

    /// The account in this wallet that holds `name` (public or private), after
    /// verifying this client's registry matches the one pinned into the guest.
    async fn level_holder(&self, name: &str) -> Result<(NameId, AccountId)> {
        if self.program != LEVELS_REGISTRY {
            bail!(
                "the level directory trusts registry {LEVELS_REGISTRY}, not {}; it was built for another chain",
                self.program
            );
        }
        let (Derived { id, .. }, record, _) = self.lookup_held(name).await?;
        Ok((id, self.holder(name, &id, &record)?))
    }

    fn wallet_holds_account(&self, account: AccountId) -> bool {
        let key_chain = self.wallet.storage().key_chain();
        key_chain
            .public_account_ids()
            .map(|(id, _)| id)
            .chain(key_chain.private_account_ids().map(|(id, _)| id))
            .any(|id| id == account)
    }

    async fn read_dir_count(&self, levels: AccountId) -> Result<u64> {
        let bytes = self
            .actor_state_of(level_directory_core::dir_address(&levels), levels)
            .await?;
        decode_dir_count(&bytes)
    }

    async fn send_levels_share(
        &mut self,
        levels: AccountId,
        signer: AccountId,
        name_id: NameId,
        next_index: u64,
        args: &ShareArgs,
    ) -> Result<()> {
        let now = self.now().await;
        let message = encode_share_message(args, name_id, now)?;
        let root = self.signer(signer).select_program_actor_state(levels);
        let mentions = build_share_mentions(root, self.program, levels, &name_id, next_index, &args.cid);
        let programs = vec![
            (
                levels,
                self.program_at(
                    levels,
                    "LOGOS_LEVELS_PROGRAM_ELF",
                    "logos-levels",
                    "the level directory",
                )
                .await?,
            ),
            (self.program, self.program().await?),
        ];
        // A share also runs the registry's holder check: same fallback cycle budget as the board.
        self.transact(mentions, message, programs, 0, CHANGE_CYCLES)
            .await
    }

    async fn level_share(&mut self, args: ShareArgs, net: &network::Network) -> Result<()> {
        let levels = levels_program(net)?;
        let (name_id, signer) = self.level_holder(&args.name).await?;
        let count = self.read_dir_count(levels).await?;

        if args.dry_run {
            let now = self.now().await;
            let instruction = build_share_instruction(&args, name_id, now);
            let message = encode_share_message(&args, name_id, now)?;
            let actors = level_directory_core::share_actors(&levels, &name_id, count, &args.cid);
            println!("dry-run: nothing sent");
            println!("program:     {levels}");
            println!(
                "signer:      {}/{}",
                if self.is_private(signer) { "Private" } else { "Public" },
                signer
            );
            println!("next_index:  {count}");
            println!("instruction: {instruction:?}");
            println!("message_hex: {}", hex::encode(&message));
            println!("actors:");
            println!("  [0] root     ({signer}, {levels})");
            let labels = ["record", "dir", "seen", "entry"];
            for (i, actor) in actors.iter().enumerate() {
                let label = labels.get(i).copied().unwrap_or("actor");
                println!(
                    "  [{}] {:<8} ({}, {})",
                    i + 1,
                    label,
                    actor.account_id,
                    actor.program_account_id
                );
            }
            return Ok(());
        }

        match self
            .send_levels_share(levels, signer, name_id, count, &args)
            .await
        {
            Ok(()) => {
                let addr = level_directory_core::entry_address(&levels, count);
                println!("shared #{count} ({}/{}) at {addr}", args.name, args.title);
                Ok(())
            }
            Err(first_err) => {
                let new_count = self.read_dir_count(levels).await.unwrap_or(count);
                if new_count == count {
                    return Err(first_err);
                }
                println!(
                    "another share landed first (directory count moved from {count} to {new_count}); retrying once at #{new_count}"
                );
                self.send_levels_share(levels, signer, name_id, new_count, &args)
                    .await?;
                let addr = level_directory_core::entry_address(&levels, new_count);
                println!(
                    "shared #{new_count} ({}/{}) at {addr}",
                    args.name, args.title
                );
                Ok(())
            }
        }
    }

    async fn level_list(&self, net: &network::Network, json: bool, all: bool) -> Result<()> {
        use futures::StreamExt as _;
        let levels = levels_program(net)?;
        let count = self.read_dir_count(levels).await?;
        let fetched: Vec<Result<Option<Entry>>> = futures::stream::iter(0..count)
            .map(|index| async move {
                let addr = level_directory_core::entry_address(&levels, index);
                let bytes = self.actor_state_of(addr, levels).await?;
                if bytes.is_empty() {
                    return Ok(None);
                }
                let entry: Entry = borsh::from_slice(&bytes)
                    .with_context(|| format!("level entry #{index} at {addr} does not decode"))?;
                if entry.version != LEVELS_VERSION {
                    bail!(
                        "level entry #{index} has unknown version {}",
                        entry.version
                    );
                }
                Ok(Some(entry))
            })
            .buffered(10)
            .collect()
            .await;

        let mut name_cache: std::collections::BTreeMap<String, Option<NameId>> =
            std::collections::BTreeMap::new();
        let mut rows = Vec::new();
        for item in fetched {
            let Some(entry) = item? else { continue };
            if entry.hidden && !all {
                continue;
            }
            let name_ok = verify_entry_name(&entry.name, &entry.name_id, &mut name_cache);
            rows.push(LevelRow::from_entry(&levels, entry, name_ok));
        }

        if json {
            println!("{}", serde_json::to_string_pretty(&rows)?);
            return Ok(());
        }
        if rows.is_empty() {
            println!("no levels found");
            return Ok(());
        }
        for row in &rows {
            println!("{}", format_level_line(row));
        }
        Ok(())
    }

    async fn level_hide(&mut self, index: u64, net: &network::Network) -> Result<()> {
        let levels = levels_program(net)?;
        let entry_addr = level_directory_core::entry_address(&levels, index);
        let bytes = self.actor_state_of(entry_addr, levels).await?;
        if bytes.is_empty() {
            bail!("there is no level entry #{index}");
        }
        let entry: Entry = borsh::from_slice(&bytes)
            .context("that account is not a level directory entry")?;
        if entry.version != LEVELS_VERSION {
            bail!(
                "level entry #{index} has unknown version {}",
                entry.version
            );
        }
        if !self.wallet_holds_account(entry.author) {
            bail!(
                "this wallet does not hold the author account {} for level entry #{index}",
                entry.author
            );
        }
        if entry.hidden {
            bail!("level entry #{index} is already hidden");
        }
        let root = self.signer(entry.author).select_program_actor_state(levels);
        let mentions = build_hide_mentions(root, levels, index);
        let programs = vec![(
            levels,
            self.program_at(
                levels,
                "LOGOS_LEVELS_PROGRAM_ELF",
                "logos-levels",
                "the level directory",
            )
            .await?,
        )];
        let message = encode_hide_message(index)?;
        self.transact(mentions, message, programs, 0, CHANGE_CYCLES)
            .await?;
        println!("hid #{index} ({entry_addr})");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = include_str!("../../levels/js/fixtures.json");

    fn parse_hex32(hex_str: &str) -> [u8; 32] {
        let bytes = hex::decode(hex_str).expect("valid hex");
        bytes.try_into().expect("32 bytes")
    }

    #[test]
    fn levels_share_and_hide_match_js_fixtures() {
        let root: serde_json::Value = serde_json::from_str(FIXTURES).expect("fixtures JSON");
        let cases = root["cases"].as_array().expect("cases array");
        assert_eq!(cases.len(), 4);

        for (i, case) in cases.iter().enumerate() {
            let share = &case["share"];
            let kind_str = match share["kind"].as_u64().unwrap() as u8 {
                KIND_LEVEL => "level",
                KIND_GAME => "game",
                other => panic!("unexpected kind {other}"),
            };
            let cli = Cli::try_parse_from([
                "names",
                "level",
                "share",
                "--name",
                share["name"].as_str().unwrap(),
                "--cid",
                share["cid"].as_str().unwrap(),
                "--key",
                share["key"].as_str().unwrap(),
                "--title",
                share["title"].as_str().unwrap(),
                "--width",
                &share["width"].as_u64().unwrap().to_string(),
                "--height",
                &share["height"].as_u64().unwrap().to_string(),
                "--bytes",
                &share["bytes"].as_u64().unwrap().to_string(),
                "--difficulty",
                &share["difficulty"].as_u64().unwrap().to_string(),
                "--kind",
                kind_str,
            ])
            .unwrap_or_else(|e| panic!("fixture {i} share CLI parse failed: {e}"));

            let Command::Level(LevelCommand::Share(args)) = cli.command else {
                panic!("expected Command::Level(LevelCommand::Share)");
            };
            let name_id = parse_hex32(share["name_id"].as_str().unwrap());
            let now = share["now"].as_u64().unwrap();
            let encoded_share = encode_share_message(&args, name_id, now).unwrap();
            assert_eq!(
                hex::encode(&encoded_share),
                case["share_msg_hex"].as_str().unwrap(),
                "fixture {i} share message bytes must match levels/js/fixtures.json"
            );

            let hide_index = case["hide_index"].as_u64().unwrap();
            let cli_hide = Cli::try_parse_from([
                "names",
                "level",
                "hide",
                &hide_index.to_string(),
            ])
            .unwrap_or_else(|e| panic!("fixture {i} hide CLI parse failed: {e}"));
            let Command::Level(LevelCommand::Hide { index }) = cli_hide.command else {
                panic!("expected Command::Level(LevelCommand::Hide)");
            };
            assert_eq!(index, hide_index);
            let encoded_hide = encode_hide_message(index).unwrap();
            assert_eq!(
                hex::encode(&encoded_hide),
                case["hide_msg_hex"].as_str().unwrap(),
                "fixture {i} hide message bytes must match levels/js/fixtures.json"
            );

            // Also verify directory count decode and entry decode against the fixture bytes.
            let dir_bytes = hex::decode(case["directory_hex"].as_str().unwrap()).unwrap();
            assert_eq!(
                decode_dir_count(&dir_bytes).unwrap(),
                case["directory"]["count"].as_u64().unwrap()
            );
            let entry_bytes = hex::decode(case["entry_hex"].as_str().unwrap()).unwrap();
            let entry: Entry = borsh::from_slice(&entry_bytes).unwrap();
            assert_eq!(entry.index, case["entry"]["index"].as_u64().unwrap());
            assert_eq!(entry.cid, case["entry"]["cid"].as_str().unwrap());
            assert_eq!(entry.title, case["entry"]["title"].as_str().unwrap());
            assert_eq!(entry.hidden, case["entry"]["hidden"].as_bool().unwrap());
        }
    }

    #[test]
    fn levels_cli_arg_parsing_defaults_and_flags() {
        let cli = Cli::try_parse_from([
            "names",
            "level",
            "share",
            "--name",
            "@Alice.lez",
            "--cid",
            "zLevelCid0001",
            "--key",
            "forest-1",
            "--title",
            "Forest Run",
            "--width",
            "120",
            "--height",
            "24",
            "--bytes",
            "4096",
        ])
        .expect("default share args parse");
        let Command::Level(LevelCommand::Share(args)) = cli.command else {
            panic!("expected Share");
        };
        assert_eq!(args.name, "alice");
        assert_eq!(args.difficulty, 0);
        assert_eq!(args.kind, KIND_LEVEL);
        assert!(!args.dry_run);

        let cli_game = Cli::try_parse_from([
            "names",
            "level",
            "share",
            "--name",
            "jefdiesel",
            "--cid",
            "zGameCid99",
            "--key",
            "sky_tower-2",
            "--title",
            "Sky Tower",
            "--width",
            "65535",
            "--height",
            "1024",
            "--bytes",
            "16777216",
            "--difficulty",
            "5",
            "--kind",
            "game",
            "--dry-run",
        ])
        .expect("full share args parse");
        let Command::Level(LevelCommand::Share(args)) = cli_game.command else {
            panic!("expected Share");
        };
        assert_eq!(args.kind, KIND_GAME);
        assert_eq!(args.difficulty, 5);
        assert!(args.dry_run);

        let cli_list = Cli::try_parse_from(["names", "level", "list"]).expect("list parses");
        assert!(matches!(
            cli_list.command,
            Command::Level(LevelCommand::List {
                json: false,
                all: false
            })
        ));

        let cli_list_flags = Cli::try_parse_from(["names", "level", "list", "--json", "--all"])
            .expect("list flags parse");
        assert!(matches!(
            cli_list_flags.command,
            Command::Level(LevelCommand::List {
                json: true,
                all: true
            })
        ));

        let cli_hide = Cli::try_parse_from(["names", "level", "hide", "42"]).expect("hide parses");
        assert!(matches!(
            cli_hide.command,
            Command::Level(LevelCommand::Hide { index: 42 })
        ));
    }

    #[test]
    fn levels_cli_arg_parsing_rejects_invalid() {
        let base = [
            "names",
            "level",
            "share",
            "--name",
            "alice",
            "--cid",
            "zCid1",
            "--key",
            "k-1",
            "--title",
            "Title",
            "--width",
            "10",
            "--height",
            "10",
            "--bytes",
            "100",
        ];

        // Subname rejected
        let mut bad = base.to_vec();
        bad[4] = "sub.alice";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Bad CID
        let mut bad = base.to_vec();
        bad[6] = "bad/cid!";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Bad key (uppercase)
        let mut bad = base.to_vec();
        bad[8] = "UpperCase";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Blank title
        let mut bad = base.to_vec();
        bad[10] = "   ";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Control char in title
        let mut bad = base.to_vec();
        bad[10] = "Bad\nTitle";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Width out of range
        let mut bad = base.to_vec();
        bad[12] = "0";
        assert!(Cli::try_parse_from(&bad).is_err());
        bad[12] = "65536";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Height out of range
        let mut bad = base.to_vec();
        bad[14] = "0";
        assert!(Cli::try_parse_from(&bad).is_err());
        bad[14] = "1025";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Bytes out of range
        let mut bad = base.to_vec();
        bad[16] = "0";
        assert!(Cli::try_parse_from(&bad).is_err());
        bad[16] = "16777217";
        assert!(Cli::try_parse_from(&bad).is_err());

        // Difficulty > 5
        let mut bad = base.to_vec();
        bad.extend(["--difficulty", "6"]);
        assert!(Cli::try_parse_from(&bad).is_err());

        // Invalid kind
        let mut bad = base.to_vec();
        bad.extend(["--kind", "pack"]);
        assert!(Cli::try_parse_from(&bad).is_err());
    }

    #[test]
    fn levels_program_resolution() {
        let env_id = "US517G5965aydkZ46HS38QLi7UQiSojurfbQfKCELFx";
        let prof_id = "5TeWSsjg2gbxCyWVniXeCmwM7UtHTCK7svzJr5xYJzHf";

        // Env wins over profile.
        assert_eq!(
            levels_program_from(Some(env_id), Some(prof_id))
                .unwrap()
                .to_string(),
            env_id
        );
        // Empty env falls back to profile.
        assert_eq!(
            levels_program_from(Some("  "), Some(prof_id))
                .unwrap()
                .to_string(),
            prof_id
        );
        // Neither set gives the exact expected error.
        let err = levels_program_from(None, None).unwrap_err().to_string();
        assert_eq!(err, "no level directory is deployed on this network yet");
        let err_empty = levels_program_from(Some(""), Some("")).unwrap_err().to_string();
        assert_eq!(
            err_empty,
            "no level directory is deployed on this network yet"
        );
        // Invalid IDs are refused.
        assert!(levels_program_from(Some("not-an-id"), Some(prof_id)).is_err());
        assert!(levels_program_from(None, Some("not-an-id")).is_err());
    }

    #[test]
    fn levels_mentions_match_core_actors() {
        let levels: AccountId = "US517G5965aydkZ46HS38QLi7UQiSojurfbQfKCELFx"
            .parse()
            .unwrap();
        let signer: AccountId = "k7FaK87WHGVXzkaoHb7CdVPgkKDQhZ29VLDeBVbDfYn"
            .parse()
            .unwrap();
        let name_id = [0x42u8; 32];
        let next_index = 7;
        let cid = "zLevelCid0001";

        let root = AccountIdentity::Public(signer).select_program_actor_state(levels);
        let share_mentions =
            build_share_mentions(root.clone(), LEVELS_REGISTRY, levels, &name_id, next_index, cid);
        let share_actors: Vec<Actor> = share_mentions.iter().map(AccountMention::actor).collect();
        let mut expected = vec![Actor::new(signer, levels)];
        expected.extend(level_directory_core::share_actors(
            &levels,
            &name_id,
            next_index,
            cid,
        ));
        assert_eq!(share_actors, expected);

        let hide_mentions = build_hide_mentions(root, levels, next_index);
        let hide_actors: Vec<Actor> = hide_mentions.iter().map(AccountMention::actor).collect();
        let mut expected_hide = vec![Actor::new(signer, levels)];
        expected_hide.extend(level_directory_core::hide_actors(&levels, next_index));
        assert_eq!(hide_actors, expected_hide);
    }

    #[test]
    fn levels_list_name_verification_and_human_line() {
        let levels: AccountId = "US517G5965aydkZ46HS38QLi7UQiSojurfbQfKCELFx"
            .parse()
            .unwrap();
        let author: AccountId = "k7FaK87WHGVXzkaoHb7CdVPgkKDQhZ29VLDeBVbDfYn"
            .parse()
            .unwrap();
        let real_id = v8::slot_id("alice", &derive("alice").id);
        let mut cache = std::collections::BTreeMap::new();
        assert!(verify_entry_name("alice", &real_id, &mut cache));
        assert!(!verify_entry_name("alice", &[0u8; 32], &mut cache));
        assert!(!verify_entry_name("sub.alice", &real_id, &mut cache));

        let entry = Entry {
            version: LEVELS_VERSION,
            index: 0,
            cid: "zLevelCid0001".to_owned(),
            kind: KIND_LEVEL,
            key: "forest-1".to_owned(),
            title: "Forest Run".to_owned(),
            name_id: real_id,
            name: "alice".to_owned(),
            author,
            width: 120,
            height: 24,
            bytes: 4096,
            difficulty: 3,
            at: 1_800_000_000_000,
            hidden: false,
        };
        let ok_row = LevelRow::from_entry(&levels, entry.clone(), true);
        assert_eq!(
            format_level_line(&ok_row),
            "#0  alice/Forest Run  level  120×24  4096B  3/5  zLevelCid0001"
        );

        let mut spoofed = entry;
        spoofed.difficulty = 0;
        spoofed.kind = KIND_GAME;
        spoofed.hidden = true;
        let bad_row = LevelRow::from_entry(&levels, spoofed, false);
        assert_eq!(
            format_level_line(&bad_row),
            "#0  alice[unverified]/Forest Run  game  120×24  4096B  -  zLevelCid0001  [hidden]"
        );
    }
}
