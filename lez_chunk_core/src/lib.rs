//! Core library for `lez-chunk` (ChunkTech for Logos LEZ v0.4.1).
//!
//! Stores arbitrary non-empty files permanently in LEZ public transaction payloads rather than
//! in account state. All logic lives here so it can be tested on the host and shared between
//! the RISC Zero guest (`logos_lez_chunk`) and the `lezchunk` CLI.
//!
//! ## What state the on-chain program touches
//!
//! **Actor state touched: none.** Every accepted `Piece` and `Manifest` call returns
//! [`Response::keep_state()`]: zero bytes of actor state are written, zero PDAs or program
//! accounts are created, and zero accounts grow.
//!
//! The only on-chain account state modified by a transaction is the signing payer's own
//! standard LEZ account metadata handled by the LEZ runtime (its `nonce` increments by 1 and
//! its balance is debited for execution and storage gas). All file bytes and manifest metadata
//! live permanently in the transaction payload (`PublicTransaction.message.message`), readable
//! via sequencer RPC (`getTransaction` / `getBlock`).
//!
//! Because LEZ v0.4.1's `V03State` allows a signed root call on `(sender, program)` to return
//! `Response::keep_state()` without mutating actor state, no fixed sink account is required
//! (saving a second guest invocation per transaction and avoiding write contention between
//! concurrent uploaders).

use borsh::{BorshDeserialize, BorshSerialize};
use lee_core::program::{ReceiveInput, Response};

/// Manifest format version 1: raw pieces of at most [`MAX_PIECE_V1`] bytes (SPEC.md).
pub const VERSION_1: u8 = 1;

/// Manifest format version 2: adds `encoding` and `original_size`, pieces up to [`MAX_PIECE`].
pub const VERSION_2: u8 = 2;

/// Newest manifest format version.
pub const FORMAT_VERSION: u8 = VERSION_2;

/// Default piece payload size in bytes (64 KiB).
pub const DEFAULT_PIECE_SIZE: u32 = 65_536;

/// Largest piece a version 1 manifest may use (64 KiB).
pub const MAX_PIECE_V1: usize = 65_536;

/// Largest piece accepted on-chain and by a version 2 manifest (448 KiB).
///
/// LEZ v0.4.1 targets 500,000 storage-gas bytes per block (`TARGET_GAS_STOR`, max 1,000,000)
/// and raises the storage base fee when a block goes over target, so a single piece
/// transaction (header, signature and all) is kept under 500,000 bytes.
pub const MAX_PIECE: usize = 458_752;

/// `encoding` value: the stored bytes are the file itself.
pub const ENCODING_NONE: u8 = 0;

/// `encoding` value: the stored bytes are one zstd stream of the whole file.
pub const ENCODING_ZSTD: u8 = 1;

/// zstd level the uploader uses (any level decodes the same; readers do not check it).
pub const ZSTD_LEVEL: i32 = 19;

/// Largest `original_size` a version 2 manifest may declare (4 GiB): bounds what a reader
/// decompresses.
pub const MAX_ORIGINAL_SIZE: u64 = 1 << 32;

/// Maximum number of pieces a single manifest may reference (4096 × 32 B = 128 KiB of hashes).
pub const MAX_PIECES: u32 = 4_096;

/// Maximum UTF-8 byte length of `Manifest::filename`.
pub const MAX_FILENAME: usize = 256;

/// Maximum UTF-8 byte length of `Manifest::mime`.
pub const MAX_MIME: usize = 128;

/// Domain separation prefix for Merkle leaf hashes (17 bytes, no NUL terminator).
pub const LEAF_DOMAIN: &[u8] = b"lez-chunk/leaf/v1";

/// Domain separation prefix for internal Merkle node hashes (17 bytes, no NUL terminator).
pub const NODE_DOMAIN: &[u8] = b"lez-chunk/node/v1";

/// Current LEZ storage gas floor (LEZ base units per transaction byte).
pub const STORAGE_FEE_FLOOR_PER_BYTE: u128 = 8;

/// CID version for `lez-chunk` manifest addresses (CIDv1).
pub const CID_VERSION: u64 = 1;

/// Multicodec for a `lez-chunk` manifest (private-use range `0x300000..=0x3fffff`).
pub const LEZ_CHUNK_CODEC: u64 = 0x300c01;

/// Multihash code for SHA2-256 (`0x12`).
pub const SHA2_256_CODE: u64 = 0x12;

/// Binary CIDv1 prefix before the 32-byte manifest transaction hash:
/// `uvarint(1) ‖ uvarint(0x300c01) ‖ uvarint(0x12) ‖ uvarint(32)`.
pub const CID_PREFIX: [u8; 7] = [0x01, 0x81, 0x98, 0xc0, 0x01, 0x12, 0x20];

/// On-chain instruction payload (Borsh-serialized as the root message of a LEZ public tx).
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Instruction {
    /// One raw piece of a file. Sent for `index = 0..total`.
    Piece {
        /// Merkle root of the complete file.
        root: [u8; 32],
        /// Zero-based piece index (`0 <= index < total`).
        index: u32,
        /// Total number of pieces in the file (`1 <= total <= MAX_PIECES`).
        total: u32,
        /// Raw piece bytes (`1 <= data.len() <= MAX_PIECE`), no base64.
        data: Vec<u8>,
    },
    /// Final manifest transaction anchoring the file. Its transaction hash is the file's handle.
    Manifest(Manifest),
}

/// File manifest sent as the last transaction after all pieces are included.
///
/// Borsh layout (hand-written, keyed on `version`): version 1 is exactly the original layout
/// `version, root, total_size, piece_size, total, file_sha256, filename, mime, piece_txs`;
/// version 2 appends `encoding: u8, original_size: u64`. Any other version decodes with the
/// version 1 layout and is then refused by [`validate_manifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Format version: [`VERSION_1`] or [`VERSION_2`].
    pub version: u8,
    /// Binary Merkle root over all piece leaves (over the STORED bytes).
    pub root: [u8; 32],
    /// Exact byte length of the stored bytes (must be > 0). For version 1 this is the file.
    pub total_size: u64,
    /// Piece size `P` in bytes used to split the stored bytes.
    pub piece_size: u32,
    /// Total number of pieces (`ceil(total_size / piece_size)`).
    pub total: u32,
    /// SHA-256 digest of the ORIGINAL file (after decoding).
    pub file_sha256: [u8; 32],
    /// Original filename (UTF-8, at most [`MAX_FILENAME`] bytes, no control characters).
    pub filename: String,
    /// MIME media type (UTF-8, at most [`MAX_MIME`] bytes, no control characters).
    pub mime: String,
    /// LEZ transaction hashes of the piece transactions, strictly in index order `0..total`.
    pub piece_txs: Vec<[u8; 32]>,
    /// Version 2: [`ENCODING_NONE`] or [`ENCODING_ZSTD`]. Version 1: always `ENCODING_NONE`
    /// (not on the wire).
    pub encoding: u8,
    /// Version 2: byte length of the original file. Version 1: equals `total_size` (not on the
    /// wire).
    pub original_size: u64,
}

impl BorshSerialize for Manifest {
    fn serialize<W: borsh::io::Write>(&self, writer: &mut W) -> borsh::io::Result<()> {
        self.version.serialize(writer)?;
        self.root.serialize(writer)?;
        self.total_size.serialize(writer)?;
        self.piece_size.serialize(writer)?;
        self.total.serialize(writer)?;
        self.file_sha256.serialize(writer)?;
        self.filename.serialize(writer)?;
        self.mime.serialize(writer)?;
        self.piece_txs.serialize(writer)?;
        if self.version == VERSION_2 {
            self.encoding.serialize(writer)?;
            self.original_size.serialize(writer)?;
        }
        Ok(())
    }
}

impl BorshDeserialize for Manifest {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        let version = u8::deserialize_reader(reader)?;
        let root = <[u8; 32]>::deserialize_reader(reader)?;
        let total_size = u64::deserialize_reader(reader)?;
        let piece_size = u32::deserialize_reader(reader)?;
        let total = u32::deserialize_reader(reader)?;
        let file_sha256 = <[u8; 32]>::deserialize_reader(reader)?;
        let filename = String::deserialize_reader(reader)?;
        let mime = String::deserialize_reader(reader)?;
        let piece_txs = Vec::<[u8; 32]>::deserialize_reader(reader)?;
        let (encoding, original_size) = if version == VERSION_2 {
            (u8::deserialize_reader(reader)?, u64::deserialize_reader(reader)?)
        } else {
            (ENCODING_NONE, total_size)
        };
        Ok(Self { version, root, total_size, piece_size, total, file_sha256, filename, mime, piece_txs, encoding, original_size })
    }
}

/// Decoded `Instruction::Piece` fields used during retrieval and verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PieceData {
    pub root: [u8; 32],
    pub index: u32,
    pub total: u32,
    pub data: Vec<u8>,
}

impl PieceData {
    pub fn from_instruction(instruction: Instruction) -> Result<Self, String> {
        match instruction {
            Instruction::Piece { root, index, total, data } => Ok(Self { root, index, total, data }),
            Instruction::Manifest(_) => Err("expected a Piece instruction, got a Manifest".into()),
        }
    }
}

/// Deterministic chunking and Merkle computation output for a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkBundle {
    pub root: [u8; 32],
    pub file_sha256: [u8; 32],
    pub total_size: u64,
    pub piece_size: u32,
    pub total: u32,
    pub pieces: Vec<Vec<u8>>,
    pub leaves: Vec<[u8; 32]>,
}

// --- hashing & Merkle tree ------------------------------------------------------------------

/// Computes SHA-256 using the RISC Zero SHA-256 implementation (identical on host and guest).
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use risc0_zkvm::sha::{Impl, Sha256 as _};
    let digest = Impl::hash_bytes(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_bytes());
    out
}

/// Computes `SHA-256("lez-chunk/leaf/v1" ‖ u32le(index) ‖ data)`.
#[must_use]
pub fn leaf_hash(index: u32, data: &[u8]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(LEAF_DOMAIN.len() + 4 + data.len());
    buf.extend_from_slice(LEAF_DOMAIN);
    buf.extend_from_slice(&index.to_le_bytes());
    buf.extend_from_slice(data);
    sha256(&buf)
}

/// Computes `SHA-256("lez-chunk/node/v1" ‖ left ‖ right)`.
#[must_use]
pub fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut buf = [0u8; 17 + 64];
    buf[..17].copy_from_slice(NODE_DOMAIN);
    buf[17..49].copy_from_slice(left);
    buf[49..81].copy_from_slice(right);
    sha256(&buf)
}

/// Computes the binary Merkle root over `leaves`.
///
/// Adjacent pairs are combined with [`node_hash`]; an odd trailing node at any level is
/// promoted unchanged to the next level. Refuses an empty leaf slice.
pub fn merkle_root_from_leaves(leaves: &[[u8; 32]]) -> Result<[u8; 32], String> {
    if leaves.is_empty() {
        return Err("cannot compute Merkle root of zero leaves".into());
    }
    let mut level: Vec<[u8; 32]> = leaves.to_vec();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        let mut i = 0;
        while i + 1 < level.len() {
            next.push(node_hash(&level[i], &level[i + 1]));
            i += 2;
        }
        if i < level.len() {
            // Odd trailing node promoted unchanged.
            next.push(level[i]);
        }
        level = next;
    }
    Ok(level[0])
}

/// Splits `data` into raw pieces of size `piece_size` (`1 <= piece_size <= MAX_PIECE`).
///
/// Refuses empty input (`data.is_empty()`).
pub fn chunk_bytes(data: &[u8], piece_size: u32) -> Result<Vec<Vec<u8>>, String> {
    if data.is_empty() {
        return Err("empty file is refused".into());
    }
    if piece_size == 0 || (piece_size as usize) > MAX_PIECE {
        return Err(format!("piece_size must be in 1..={MAX_PIECE}, got {piece_size}"));
    }
    let p = piece_size as usize;
    let total = data.len().div_ceil(p);
    if total > MAX_PIECES as usize {
        return Err(format!("file needs {total} pieces at piece_size {piece_size}, exceeding MAX_PIECES ({MAX_PIECES})"));
    }
    Ok(data.chunks(p).map(<[u8]>::to_vec).collect())
}

/// Chunks `data` with `piece_size`, computes every leaf hash, the Merkle root, and the
/// whole-file SHA-256 digest.
pub fn build_bundle(data: &[u8], piece_size: u32) -> Result<ChunkBundle, String> {
    let pieces = chunk_bytes(data, piece_size)?;
    let total = u32::try_from(pieces.len()).map_err(|_| "piece count overflow".to_string())?;
    let total_size = u64::try_from(data.len()).map_err(|_| "file size overflow".to_string())?;
    let leaves: Vec<[u8; 32]> = pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| leaf_hash(u32::try_from(i).expect("fits in u32"), piece))
        .collect();
    let root = merkle_root_from_leaves(&leaves)?;
    let file_sha256 = sha256(data);
    Ok(ChunkBundle { root, file_sha256, total_size, piece_size, total, pieces, leaves })
}

/// A file made ready for upload: the stored bytes (the file, or its zstd stream) cut into
/// pieces, plus what the manifest needs about the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    /// Pieces, leaves and root over the STORED bytes (`bundle.file_sha256` is of the stored bytes).
    pub bundle: ChunkBundle,
    /// [`ENCODING_NONE`] or [`ENCODING_ZSTD`].
    pub encoding: u8,
    /// Length of the original file.
    pub original_size: u64,
    /// SHA-256 of the original file.
    pub original_sha256: [u8; 32],
}

impl Prepared {
    /// The manifest for this upload. `version` is [`VERSION_1`] (only for an unencoded file in
    /// pieces of at most [`MAX_PIECE_V1`]) or [`VERSION_2`]; the result is validated.
    pub fn manifest(&self, version: u8, filename: String, mime: String, piece_txs: Vec<[u8; 32]>) -> Result<Manifest, String> {
        let m = Manifest {
            version,
            root: self.bundle.root,
            total_size: self.bundle.total_size,
            piece_size: self.bundle.piece_size,
            total: self.bundle.total,
            file_sha256: self.original_sha256,
            filename,
            mime,
            piece_txs,
            encoding: self.encoding,
            original_size: self.original_size,
        };
        validate_manifest(&m)?;
        Ok(m)
    }
}

/// Prepares `original` for upload with `encoding` (zstd needs the `zstd` feature).
pub fn prepare(original: &[u8], piece_size: u32, encoding: u8) -> Result<Prepared, String> {
    if original.is_empty() {
        return Err("empty file is refused".into());
    }
    let stored = match encoding {
        ENCODING_NONE => None,
        ENCODING_ZSTD => Some(zstd_compress(original)?),
        other => return Err(format!("unknown encoding {other}")),
    };
    let bundle = build_bundle(stored.as_deref().unwrap_or(original), piece_size)?;
    let original_sha256 = if stored.is_some() { sha256(original) } else { bundle.file_sha256 };
    Ok(Prepared { bundle, encoding, original_size: original.len() as u64, original_sha256 })
}

/// Compresses a whole file with zstd at [`ZSTD_LEVEL`].
#[cfg(feature = "zstd")]
pub fn zstd_compress(original: &[u8]) -> Result<Vec<u8>, String> {
    zstd::bulk::compress(original, ZSTD_LEVEL).map_err(|e| format!("zstd compression failed: {e}"))
}

/// Compresses a whole file with zstd at [`ZSTD_LEVEL`] (not built: no `zstd` feature).
#[cfg(not(feature = "zstd"))]
pub fn zstd_compress(_original: &[u8]) -> Result<Vec<u8>, String> {
    Err("this build has no zstd support (feature `zstd`)".into())
}

/// Decompresses a zstd stream, refusing to produce more than `cap` bytes (zip-bomb guard).
/// Nothing is allocated up front from `cap`.
#[cfg(feature = "zstd")]
pub fn zstd_decompress_capped(stored: &[u8], cap: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let decoder = zstd::stream::read::Decoder::new(stored).map_err(|e| format!("zstd: {e}"))?;
    let mut out = Vec::new();
    decoder
        .take(cap.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|e| format!("zstd decompression failed: {e}"))?;
    if out.len() as u64 > cap {
        return Err(format!("zstd stream decompresses to more than original_size ({cap} bytes): refused"));
    }
    Ok(out)
}

/// Decompresses a zstd stream (not built: no `zstd` feature).
#[cfg(not(feature = "zstd"))]
pub fn zstd_decompress_capped(_stored: &[u8], _cap: u64) -> Result<Vec<u8>, String> {
    Err("this build has no zstd support (feature `zstd`): cannot read an encoding 1 file".into())
}

// --- validation & verification --------------------------------------------------------------

/// Cheap structural validation of a `Piece` instruction (also enforced on-chain).
pub fn validate_piece(index: u32, total: u32, data: &[u8]) -> Result<(), String> {
    if total == 0 || total > MAX_PIECES {
        return Err(format!("total must be in 1..={MAX_PIECES}, got {total}"));
    }
    if index >= total {
        return Err(format!("piece index {index} must be less than total {total}"));
    }
    if data.is_empty() {
        return Err("piece data must not be empty".into());
    }
    if data.len() > MAX_PIECE {
        return Err(format!("piece data length {} exceeds MAX_PIECE ({MAX_PIECE})", data.len()));
    }
    Ok(())
}

/// Cheap structural validation of a `Manifest` instruction (also enforced on-chain).
pub fn validate_manifest(m: &Manifest) -> Result<(), String> {
    let max_piece = match m.version {
        VERSION_1 => {
            // Not on the wire in version 1; the decoder sets them, a builder must too.
            if m.encoding != ENCODING_NONE || m.original_size != m.total_size {
                return Err("a version 1 manifest has no encoding: encoding must be 0 and original_size == total_size".into());
            }
            MAX_PIECE_V1
        }
        VERSION_2 => {
            match m.encoding {
                ENCODING_NONE if m.original_size != m.total_size => {
                    return Err(format!(
                        "encoding 0 stores the file as is: original_size ({}) must equal total_size ({})",
                        m.original_size, m.total_size
                    ));
                }
                ENCODING_NONE | ENCODING_ZSTD => {}
                other => return Err(format!("unknown encoding {other} (0 = none, 1 = zstd)")),
            }
            if m.original_size == 0 || m.original_size > MAX_ORIGINAL_SIZE {
                return Err(format!("original_size must be in 1..={MAX_ORIGINAL_SIZE}, got {}", m.original_size));
            }
            MAX_PIECE
        }
        other => return Err(format!("unsupported manifest version {other}, expected {VERSION_1} or {VERSION_2}")),
    };
    if m.total_size == 0 {
        return Err("empty file is refused (total_size must be > 0)".into());
    }
    if m.piece_size == 0 || (m.piece_size as usize) > max_piece {
        return Err(format!("piece_size must be in 1..={max_piece} for version {}, got {}", m.version, m.piece_size));
    }
    if m.total == 0 || m.total > MAX_PIECES {
        return Err(format!("total must be in 1..={MAX_PIECES}, got {}", m.total));
    }
    let expected_total = m.total_size.div_ceil(u64::from(m.piece_size));
    if expected_total != u64::from(m.total) {
        return Err(format!(
            "total ({}) does not match ceil(total_size {} / piece_size {}) = {expected_total}",
            m.total, m.total_size, m.piece_size
        ));
    }
    if m.piece_txs.len() != m.total as usize {
        return Err(format!("piece_txs length ({}) must equal total ({})", m.piece_txs.len(), m.total));
    }
    if m.filename.len() > MAX_FILENAME {
        return Err(format!("filename length {} exceeds MAX_FILENAME ({MAX_FILENAME})", m.filename.len()));
    }
    if m.filename.chars().any(char::is_control) {
        return Err("filename must not contain control characters".into());
    }
    if m.mime.len() > MAX_MIME {
        return Err(format!("mime length {} exceeds MAX_MIME ({MAX_MIME})", m.mime.len()));
    }
    if m.mime.chars().any(char::is_control) {
        return Err("mime must not contain control characters".into());
    }
    Ok(())
}

/// Verifies raw piece payloads in order `0..manifest.total` against `manifest`:
/// checks manifest invariants, exact piece count, exact piece sizes, every leaf hash,
/// the Merkle root and stored length, then decodes (version 2) and checks the original file's
/// length and SHA-256. Returns the original file.
pub fn verify_raw_pieces(manifest: &Manifest, pieces: &[&[u8]]) -> Result<Vec<u8>, String> {
    validate_manifest(manifest)?;
    if pieces.len() != manifest.total as usize {
        return Err(format!("expected {} pieces, got {}", manifest.total, pieces.len()));
    }
    let p = manifest.piece_size as usize;
    let last_idx = (manifest.total - 1) as usize;
    let expected_last_len = usize::try_from(manifest.total_size - u64::from(manifest.total - 1) * u64::from(manifest.piece_size))
        .map_err(|_| "last piece length overflow".to_string())?;

    let mut leaves = Vec::with_capacity(pieces.len());
    let mut assembled = Vec::with_capacity(usize::try_from(manifest.total_size).map_err(|_| "total_size overflow".to_string())?);

    for (i, piece) in pieces.iter().enumerate() {
        let expected_len = if i == last_idx { expected_last_len } else { p };
        if piece.len() != expected_len {
            return Err(format!("piece {i} length is {}, expected {expected_len}", piece.len()));
        }
        let idx = u32::try_from(i).expect("total <= MAX_PIECES fits in u32");
        leaves.push(leaf_hash(idx, piece));
        assembled.extend_from_slice(piece);
    }

    let computed_root = merkle_root_from_leaves(&leaves)?;
    if computed_root != manifest.root {
        return Err(format!(
            "Merkle root mismatch: computed {}, manifest has {}",
            hex_encode(&computed_root),
            hex_encode(&manifest.root)
        ));
    }

    if assembled.len() as u64 != manifest.total_size {
        return Err(format!("reassembled size {} does not match manifest total_size {}", assembled.len(), manifest.total_size));
    }

    decode_stored(manifest, assembled)
}

/// Turns verified stored bytes back into the original file: decodes `encoding` (zstd output is
/// capped at `original_size`), then checks the length and `file_sha256`.
pub fn decode_stored(manifest: &Manifest, stored: Vec<u8>) -> Result<Vec<u8>, String> {
    let assembled = match manifest.encoding {
        ENCODING_NONE => stored,
        ENCODING_ZSTD => zstd_decompress_capped(&stored, manifest.original_size)?,
        other => return Err(format!("unknown encoding {other}")),
    };
    if assembled.len() as u64 != manifest.original_size {
        return Err(format!("decoded size {} does not match manifest original_size {}", assembled.len(), manifest.original_size));
    }

    let computed_sha = sha256(&assembled);
    if computed_sha != manifest.file_sha256 {
        return Err(format!(
            "file SHA-256 mismatch: computed {}, manifest has {}",
            hex_encode(&computed_sha),
            hex_encode(&manifest.file_sha256)
        ));
    }

    Ok(assembled)
}

/// Verifies decoded `Piece` instructions in order `0..manifest.total` against `manifest` and
/// returns the verified raw file bytes.
///
/// Refuses on missing/extra pieces, reordered indices, mismatched root or total, wrong piece
/// sizes, Merkle root mismatch, or whole-file SHA-256 mismatch.
pub fn verify_and_reassemble(manifest: &Manifest, pieces: &[PieceData]) -> Result<Vec<u8>, String> {
    validate_manifest(manifest)?;
    if pieces.len() != manifest.total as usize {
        return Err(format!("expected {} pieces, got {}", manifest.total, pieces.len()));
    }
    let mut raw_slices = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.iter().enumerate() {
        let expected_idx = u32::try_from(i).expect("total <= MAX_PIECES fits in u32");
        if piece.root != manifest.root {
            return Err(format!(
                "piece {i} root mismatch: piece has {}, manifest has {}",
                hex_encode(&piece.root),
                hex_encode(&manifest.root)
            ));
        }
        if piece.index != expected_idx {
            return Err(format!("piece out of order at slot {i}: piece claims index {}", piece.index));
        }
        if piece.total != manifest.total {
            return Err(format!("piece {i} claims total {}, manifest has {}", piece.total, manifest.total));
        }
        validate_piece(piece.index, piece.total, &piece.data)?;
        raw_slices.push(piece.data.as_slice());
    }
    verify_raw_pieces(manifest, &raw_slices)
}

// --- on-chain program entrypoint ------------------------------------------------------------

/// Handles an incoming [`Instruction`] on the sender's actor `(sender, program)`.
///
/// ## State touched per call
///
/// - **Actor state**: None. Always returns [`Response::keep_state()`] — zero bytes written,
///   zero accounts created, zero accounts grown, zero sync messages emitted.
/// - **LEZ account metadata**: Only the signing sender's standard LEZ account (`nonce`
///   incremented by 1 and fee deducted by the LEZ runtime).
/// - **Data storage**: The raw piece or manifest bytes live exclusively in the transaction
///   payload (`PublicTransaction.message.message`), permanently readable via `getTransaction`
///   and `getBlock`.
#[must_use]
pub fn handle(input: &ReceiveInput, instruction: Instruction) -> Response {
    // Only top-level public transactions are accepted so every valid execution corresponds
    // directly to a transaction whose root payload decodes as this Instruction.
    assert!(input.from.is_none(), "lez-chunk instructions must be the transaction's root message");
    assert!(input.is_authorized(), "the sender must sign");

    match instruction {
        Instruction::Piece { root: _, index, total, data } => {
            validate_piece(index, total, &data).unwrap_or_else(|reason| panic!("{reason}"));
        }
        Instruction::Manifest(manifest) => {
            validate_manifest(&manifest).unwrap_or_else(|reason| panic!("{reason}"));
        }
    }

    Response::keep_state()
}

/// Borsh discriminant for [`Instruction::Piece`].
const TAG_PIECE: u8 = 0;

/// Borsh discriminant for [`Instruction::Manifest`].
const TAG_MANIFEST: u8 = 1;

/// Fixed-size header after the 1-byte enum tag for [`Instruction::Piece`]:
/// `root: [u8; 32]` + `index: u32` + `total: u32` + `data.len(): u32`.
const PIECE_HEADER_LEN: usize = 32 + 4 + 4 + 4;

/// Handles a raw Borsh-encoded [`Instruction`] from `input.message` without building an
/// [`Instruction`] or copying piece payload bytes.
///
/// Enforces the exact same authorization, wire-format, and structural validation rules as
/// [`handle`], intended for `lee_core::actor_entrypoint!(raw lez_chunk_core::handle_raw)`.
#[must_use]
pub fn handle_raw(input: &ReceiveInput) -> Response {
    // Only top-level public transactions are accepted so every valid execution corresponds
    // directly to a transaction whose root payload decodes as an Instruction.
    assert!(input.from.is_none(), "lez-chunk instructions must be the transaction's root message");
    assert!(input.is_authorized(), "the sender must sign");
    check_message(&input.message);
    Response::keep_state()
}

/// The message rules shared by [`handle_raw`] and the lean entry point: panics unless
/// `message` is a well-formed, valid Borsh [`Instruction`].
pub fn check_message(message: &[u8]) {
    let (&tag, payload) = message.split_first().expect("message must not be empty");

    match tag {
        TAG_PIECE => {
            assert!(
                payload.len() >= PIECE_HEADER_LEN,
                "truncated Piece message: expected at least {PIECE_HEADER_LEN} header bytes, got {}",
                payload.len()
            );
            let (header, data) = payload.split_at(PIECE_HEADER_LEN);
            let index = u32::from_le_bytes(header[32..36].try_into().expect("4-byte index"));
            let total = u32::from_le_bytes(header[36..40].try_into().expect("4-byte total"));
            let data_len = u32::from_le_bytes(header[40..44].try_into().expect("4-byte data length"));
            let expected_len = usize::try_from(data_len).expect("piece data length fits in usize");
            assert_eq!(
                data.len(),
                expected_len,
                "Piece data length mismatch: prefix declares {expected_len} bytes, message has {} bytes",
                data.len()
            );
            validate_piece(index, total, data).unwrap_or_else(|reason| panic!("{reason}"));
        }
        TAG_MANIFEST => {
            let manifest: Manifest = borsh::from_slice(payload).expect("Manifest message must decode from borsh");
            validate_manifest(&manifest).unwrap_or_else(|reason| panic!("{reason}"));
        }
        other => panic!("unknown Instruction tag: {other}"),
    }
}

// --- lean entry point -----------------------------------------------------------------------
//
// `lee_core::program::run_actor_with` reads the input frame `borsh(ReceiveInput)`, decodes it
// (copying the message), calls the handler, then commits `to_borsh_frame(&Transition { input,
// response })` = `u32le(len) ‖ borsh(input) ‖ borsh(response)` (another copy). Every accepted
// input decodes canonically (lee_core builds borsh with `de_strict_order`, Option tags are 0/1,
// all other fields are fixed-size or length-prefixed), so `borsh(input)` is the input frame
// byte for byte. The lean path therefore checks the frame in place and commits
// `u32le(frame.len() + 17) ‖ frame ‖ borsh(Response::keep_state())` from one buffer.

/// `borsh(Response::keep_state())`: `post_state: None`, three empty vectors, four `None`
/// validity bounds. Pinned by a host test against `borsh::to_vec`.
pub const KEEP_STATE_RESPONSE: [u8; 17] = [0; 17];

/// Borsh length of an [`lee_core::account::Actor`] (two 32-byte account IDs).
const ACTOR_LEN: usize = 64;

/// Panic message for a frame `borsh::from_slice::<ReceiveInput>` would refuse.
const BAD_INPUT: &str = "receive input must be valid borsh";

fn take<'a>(frame: &'a [u8], pos: &mut usize, n: usize) -> &'a [u8] {
    let end = pos.checked_add(n).expect(BAD_INPUT);
    let out = frame.get(*pos..end).expect(BAD_INPUT);
    *pos = end;
    out
}

fn take_len(frame: &[u8], pos: &mut usize) -> usize {
    let bytes: [u8; 4] = take(frame, pos, 4).try_into().expect("4 bytes");
    usize::try_from(u32::from_le_bytes(bytes)).expect(BAD_INPUT)
}

/// Checks an input frame (`borsh(ReceiveInput)`) in place, panicking exactly when
/// `run_actor_with(handle_raw)` would: the frame must decode as a `ReceiveInput` (with strictly
/// ascending grants, no trailing bytes), come as the root message, carry the receiver's grant,
/// and hold a valid message ([`check_message`]).
pub fn lean_check(frame: &[u8]) {
    let mut pos = 0;
    let receiver = take(frame, &mut pos, ACTOR_LEN);
    // `from: Option<Actor>`: 0 = None. 1 (Some) fails the root-message rule, anything else
    // fails to decode; both panic in the old path too.
    let from_tag = take(frame, &mut pos, 1)[0];
    assert!(from_tag == 0, "lez-chunk instructions must be the transaction's root message");
    let grant_count = take_len(frame, &mut pos);
    let grants = take(frame, &mut pos, grant_count.checked_mul(ACTOR_LEN).expect(BAD_INPUT));
    let pre_state_len = take_len(frame, &mut pos);
    let _pre_state = take(frame, &mut pos, pre_state_len);
    let message_len = take_len(frame, &mut pos);
    let message = take(frame, &mut pos, message_len);
    assert!(pos == frame.len(), "{BAD_INPUT}: not all bytes read");

    // BTreeSet<Actor> under `de_strict_order`: strictly ascending (Actor's derived Ord is the
    // lexicographic order of its 64 bytes), so duplicates are refused too.
    let mut authorized = false;
    let mut previous: Option<&[u8]> = None;
    for grant in grants.chunks_exact(ACTOR_LEN) {
        if let Some(prev) = previous {
            assert!(prev < grant, "{BAD_INPUT}: grants not in ascending order");
        }
        authorized |= grant == receiver;
        previous = Some(grant);
    }
    assert!(authorized, "the sender must sign");

    check_message(message);
}

/// Total buffer length the lean guest allocates for a `frame_len`-byte input frame.
pub fn lean_buffer_len(frame_len: usize) -> usize {
    frame_len
        .checked_add(4 + KEEP_STATE_RESPONSE.len())
        .expect("frame length overflow")
}

/// Lean entry point body. `buf` is `[4 reserved bytes] ‖ frame` (with spare capacity for the
/// response, see [`lean_buffer_len`]). Checks the frame with [`lean_check`], then turns `buf`
/// into the journal `run_actor_with(handle_raw)` commits:
/// `u32le(frame.len() + 17) ‖ frame ‖ KEEP_STATE_RESPONSE`.
pub fn lean_finish(buf: &mut Vec<u8>) {
    assert!(buf.len() >= 4, "lean buffer must reserve the 4-byte length prefix");
    lean_check(&buf[4..]);
    let payload_len = (buf.len() - 4)
        .checked_add(KEEP_STATE_RESPONSE.len())
        .expect("length overflow");
    let prefix = u32::try_from(payload_len).expect("frame payload length must fit in u32");
    buf[..4].copy_from_slice(&prefix.to_le_bytes());
    buf.extend_from_slice(&KEEP_STATE_RESPONSE);
}

/// What `lee_core::program::run_actor_with(handle_raw)` commits for `frame`, built on the host
/// with the LEZ types (the reference the lean path is tested against). Panics where it panics.
pub fn reference_journal(frame: &[u8]) -> Vec<u8> {
    let input: ReceiveInput = borsh::from_slice(frame).expect("receive input must be valid borsh");
    let transition = handle_raw(&input).into_transition(input);
    lee_core::to_borsh_frame(&transition)
}

/// The lean path's journal for `frame`, built exactly as the guest builds it.
pub fn lean_journal(frame: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(lean_buffer_len(frame.len()));
    buf.extend_from_slice(&[0; 4]);
    buf.extend_from_slice(frame);
    lean_finish(&mut buf);
    buf
}

// --- hex helpers ----------------------------------------------------------------------------

/// Encodes `bytes` as lowercase hexadecimal.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Decodes a hexadecimal string (with optional `0x` prefix).
pub fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    if !s.len().is_multiple_of(2) {
        return Err(format!("odd-length hex string ({} chars)", s.len()));
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

/// Decodes a 32-byte hexadecimal string (64 hex chars, optional `0x` prefix).
pub fn hex_decode_32(s: &str) -> Result<[u8; 32], String> {
    let bytes = hex_decode(s)?;
    if bytes.len() != 32 {
        return Err(format!("expected 32 bytes (64 hex chars), got {} bytes", bytes.len()));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn hex_nibble(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("invalid hex character {:?}", b as char)),
    }
}

// --- lez-chunk CID (CIDv1, multicodec 0x300c01, sha2-256, base58btc) ------------------------

const B58_ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

fn b58_value(b: u8) -> Result<u8, String> {
    match b {
        b'1'..=b'9' => Ok(b - b'1'),
        b'A'..=b'H' => Ok(b - b'A' + 9),
        b'J'..=b'N' => Ok(b - b'J' + 17),
        b'P'..=b'Z' => Ok(b - b'P' + 22),
        b'a'..=b'k' => Ok(b - b'a' + 33),
        b'm'..=b'z' => Ok(b - b'm' + 44),
        _ => Err(format!("invalid base58btc character {:?}", b as char)),
    }
}

fn base58_encode(bytes: &[u8]) -> String {
    let zeros = bytes.iter().take_while(|&&b| b == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for &b in bytes {
        let mut carry = u32::from(b);
        for d in &mut digits {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    for _ in 0..zeros {
        out.push('1');
    }
    for &d in digits.iter().rev() {
        out.push(B58_ALPHABET[usize::from(d)] as char);
    }
    out
}

fn base58_decode(s: &str) -> Result<Vec<u8>, String> {
    if s.is_empty() {
        return Err("empty base58btc payload".into());
    }
    let zeros = s.bytes().take_while(|&b| b == b'1').count();
    let mut bytes: Vec<u8> = Vec::new();
    for ch in s.bytes() {
        let val = b58_value(ch)?;
        let mut carry = u32::from(val);
        for b in &mut bytes {
            carry += u32::from(*b) * 58;
            *b = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push((carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let mut out = Vec::with_capacity(zeros + bytes.len());
    out.resize(zeros, 0);
    out.extend(bytes.iter().rev());
    Ok(out)
}

fn uvarint_decode(bytes: &[u8], offset: usize) -> Result<(u64, usize), String> {
    let mut value: u64 = 0;
    let mut shift: u32 = 0;
    let mut pos = offset;
    while pos < bytes.len() {
        let b = bytes[pos];
        pos += 1;
        if shift >= 63 {
            return Err("uvarint overflow".into());
        }
        // Reject non-minimal trailing zero byte.
        if shift > 0 && b == 0 {
            return Err("non-minimal uvarint".into());
        }
        value |= u64::from(b & 0x7f) << shift;
        if (b & 0x80) == 0 {
            return Ok((value, pos));
        }
        shift += 7;
    }
    Err("truncated uvarint".into())
}

/// Encodes a 32-byte manifest transaction hash as a `lez-chunk` CID:
/// CIDv1, multicodec `0x300c01`, multihash sha2-256 (`0x12`, 32 bytes), multibase base58btc (`z`).
#[must_use]
pub fn encode_cid(manifest_tx_hash: &[u8; 32]) -> String {
    let mut raw = [0u8; 39];
    raw[..CID_PREFIX.len()].copy_from_slice(&CID_PREFIX);
    raw[CID_PREFIX.len()..].copy_from_slice(manifest_tx_hash);
    format!("z{}", base58_encode(&raw))
}

/// Decodes a `lez-chunk` CID (`z...`, CIDv1, multicodec `0x300c01`, sha2-256) into its
/// 32-byte manifest transaction hash.
pub fn decode_cid(cid: &str) -> Result<[u8; 32], String> {
    let trimmed = cid.trim();
    let Some(body) = trimmed.strip_prefix('z') else {
        return Err("expected a base58btc CID starting with 'z'".into());
    };
    let raw = base58_decode(body)?;
    let (version, pos) = uvarint_decode(&raw, 0)?;
    if version != CID_VERSION {
        return Err(format!("expected CIDv1, got version {version}"));
    }
    let (codec, pos) = uvarint_decode(&raw, pos)?;
    if codec != LEZ_CHUNK_CODEC {
        return Err(format!("expected lez-chunk multicodec 0x{LEZ_CHUNK_CODEC:x}, got 0x{codec:x}"));
    }
    let (hash_code, pos) = uvarint_decode(&raw, pos)?;
    if hash_code != SHA2_256_CODE {
        return Err(format!("expected sha2-256 multihash (0x12), got 0x{hash_code:x}"));
    }
    let (hash_len, pos) = uvarint_decode(&raw, pos)?;
    if hash_len != 32 {
        return Err(format!("expected 32-byte sha2-256 digest, got {hash_len}"));
    }
    if raw.len().saturating_sub(pos) != 32 {
        return Err(format!(
            "expected 32 digest bytes in CID, got {}",
            raw.len().saturating_sub(pos)
        ));
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&raw[pos..pos + 32]);
    Ok(out)
}

/// Generates deterministic test bytes of length `size`: `byte[i] = (i % 251) as u8`.
/// Using prime modulus 251 ensures adjacent pieces never repeat on power-of-two boundaries.
#[must_use]
pub fn pattern_mod251(size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use lee_core::account::{AccountId, Actor};
    use serde::Deserialize;

    use super::*;

    const PROGRAM: AccountId = AccountId::new([0x42; 32]);
    const ALICE: AccountId = AccountId::new([0x01; 32]);

    fn root_input(signer: AccountId, authorized: bool, instruction: &Instruction) -> ReceiveInput {
        let receiver = Actor::new(signer, PROGRAM);
        ReceiveInput {
            receiver,
            from: None,
            grants: authorized.then_some(receiver).into_iter().collect(),
            pre_state: Default::default(),
            message: borsh::to_vec(instruction).expect("borsh"),
        }
    }

    fn make_manifest_and_pieces(data: &[u8], piece_size: u32) -> (Manifest, Vec<PieceData>) {
        let bundle = build_bundle(data, piece_size).expect("valid bundle");
        let piece_txs: Vec<[u8; 32]> = (0..bundle.total)
            .map(|i| sha256(&format!("mock-tx-{i}").into_bytes()))
            .collect();
        let manifest = Manifest {
            version: VERSION_1,
            root: bundle.root,
            total_size: bundle.total_size,
            piece_size: bundle.piece_size,
            total: bundle.total,
            file_sha256: bundle.file_sha256,
            filename: "sample.bin".into(),
            mime: "application/octet-stream".into(),
            piece_txs,
            encoding: ENCODING_NONE,
            original_size: bundle.total_size,
        };
        let pieces: Vec<PieceData> = bundle
            .pieces
            .into_iter()
            .enumerate()
            .map(|(i, data)| PieceData {
                root: bundle.root,
                index: u32::try_from(i).unwrap(),
                total: bundle.total,
                data,
            })
            .collect();
        (manifest, pieces)
    }

    #[test]
    fn sha256_known_fips_vectors() {
        assert_eq!(hex_encode(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex_encode(&sha256(b"a")), "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb");
        assert_eq!(hex_encode(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn chunking_edge_cases() {
        assert!(build_bundle(b"", 3).is_err());
        assert!(build_bundle(b"a", 0).is_err());
        assert!(build_bundle(b"a", (MAX_PIECE as u32) + 1).is_err());

        let b1 = build_bundle(b"a", 4).unwrap();
        assert_eq!(b1.total, 1);
        assert_eq!(b1.pieces, vec![b"a".to_vec()]);

        let bp = build_bundle(b"abcd", 4).unwrap();
        assert_eq!(bp.total, 1);
        assert_eq!(bp.pieces, vec![b"abcd".to_vec()]);

        let bp1 = build_bundle(b"abcde", 4).unwrap();
        assert_eq!(bp1.total, 2);
        assert_eq!(bp1.pieces, vec![b"abcd".to_vec(), b"e".to_vec()]);

        let b3p1 = build_bundle(b"abcdefghijk", 4).unwrap();
        assert_eq!(b3p1.total, 3);
        assert_eq!(b3p1.pieces, vec![b"abcd".to_vec(), b"efgh".to_vec(), b"ijk".to_vec()]);
    }

    #[test]
    fn merkle_tree_shapes_and_odd_promotion() {
        let leaf = |idx: u32, data: &[u8]| {
            let mut v = b"lez-chunk/leaf/v1".to_vec();
            v.extend_from_slice(&idx.to_le_bytes());
            v.extend_from_slice(data);
            sha256(&v)
        };
        let node = |l: &[u8; 32], r: &[u8; 32]| {
            let mut v = b"lez-chunk/node/v1".to_vec();
            v.extend_from_slice(l);
            v.extend_from_slice(r);
            sha256(&v)
        };

        // 1 leaf: root == L0
        let b1 = build_bundle(b"x", 4).unwrap();
        assert_eq!(b1.root, leaf(0, b"x"));

        // 2 leaves: root == H(L0, L1)
        let b2 = build_bundle(b"abcdx", 4).unwrap();
        assert_eq!(b2.root, node(&leaf(0, b"abcd"), &leaf(1, b"x")));

        // 3 leaves (3P-1): L2 promoted unchanged -> root == H(H(L0, L1), L2)
        let b3 = build_bundle(b"abcdefghijk", 4).unwrap();
        let l0 = leaf(0, b"abcd");
        let l1 = leaf(1, b"efgh");
        let l2 = leaf(2, b"ijk");
        assert_eq!(b3.root, node(&node(&l0, &l1), &l2));

        // 5 leaves: level1 = [H(L0,L1), H(L2,L3), L4], level2 = [H(H01,H23), L4], root = H(level2[0], L4)
        let b5 = build_bundle(b"112233445", 2).unwrap();
        let h01 = node(&leaf(0, b"11"), &leaf(1, b"22"));
        let h23 = node(&leaf(2, b"33"), &leaf(3, b"44"));
        let l4 = leaf(4, b"5");
        assert_eq!(b5.root, node(&node(&h01, &h23), &l4));
    }

    #[test]
    fn domain_separation_and_index_binding() {
        // Identical payload bytes at different indices produce different leaves.
        assert_ne!(leaf_hash(0, b"aaaa"), leaf_hash(1, b"aaaa"));
        // Leaf prefix and node prefix are distinct.
        assert_ne!(LEAF_DOMAIN, NODE_DOMAIN);

        // Swapping two equal-length pieces (piece 0 and piece 1 of a 3P-1 file) MUST fail both
        // verify_and_reassemble and verify_raw_pieces!
        let (manifest, pieces) = make_manifest_and_pieces(b"abcdefghijk", 4);
        let reordered = vec![pieces[1].clone(), pieces[0].clone(), pieces[2].clone()];
        assert!(verify_and_reassemble(&manifest, &reordered).is_err());

        // Even if someone rewrote piece.index to 0, 1, 2 on the swapped data, raw verification fails!
        let swapped_raw: Vec<&[u8]> = vec![&pieces[1].data, &pieces[0].data, &pieces[2].data];
        let err = verify_raw_pieces(&manifest, &swapped_raw).unwrap_err();
        assert!(err.contains("Merkle root mismatch"), "{err}");

        // Missing piece MUST fail.
        let missing = vec![pieces[0].clone(), pieces[2].clone()];
        assert!(verify_and_reassemble(&manifest, &missing).is_err());
    }

    #[derive(Deserialize)]
    struct VectorsFile {
        vectors: Vec<VectorEntry>,
        tamper_cases: Vec<TamperCase>,
    }

    #[derive(Deserialize)]
    struct VectorEntry {
        name: String,
        piece_size: u32,
        data_hex: Option<String>,
        pattern: Option<String>,
        size: Option<usize>,
        expect_error: Option<String>,
        expected_total: Option<u32>,
        expected_pieces_hex: Option<Vec<String>>,
        file_sha256: Option<String>,
        leaves: Option<Vec<String>>,
        root: Option<String>,
    }

    #[derive(Deserialize)]
    struct TamperCase {
        name: String,
        vector: String,
        kind: String,
        order: Option<Vec<usize>>,
        drop_index: Option<usize>,
        piece: Option<usize>,
        offset: Option<usize>,
    }

    fn vector_bytes(v: &VectorEntry) -> Vec<u8> {
        if let Some(hex) = &v.data_hex {
            hex_decode(hex).expect("valid hex in vectors.json")
        } else {
            let size = v.size.expect("pattern vector must have size");
            match v.pattern.as_deref() {
                Some("mod251") => pattern_mod251(size),
                other => panic!("unknown pattern {other:?} in vector {}", v.name),
            }
        }
    }

    #[test]
    fn vectors_json_all_pass_and_tamper_cases_fail() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors.json");
        let text = std::fs::read_to_string(&path).expect("read vectors.json");
        let file: VectorsFile = serde_json::from_str(&text).expect("parse vectors.json");

        let mut built: BTreeMap<String, (Manifest, Vec<PieceData>)> = BTreeMap::new();

        for v in &file.vectors {
            let data = vector_bytes(v);
            if let Some(expected_err) = &v.expect_error {
                let err = build_bundle(&data, v.piece_size)
                    .expect_err(&format!("vector {} should be refused", v.name));
                assert!(
                    err.to_lowercase().contains(&expected_err.to_lowercase()),
                    "vector {}: expected error containing {expected_err:?}, got {err:?}",
                    v.name
                );
                continue;
            }

            let bundle = build_bundle(&data, v.piece_size)
                .unwrap_or_else(|e| panic!("vector {} failed: {e}", v.name));

            if let Some(expected_total) = v.expected_total {
                assert_eq!(bundle.total, expected_total, "vector {} total", v.name);
            }
            if let Some(expected_pieces) = &v.expected_pieces_hex {
                let actual_hex: Vec<String> = bundle.pieces.iter().map(|p| hex_encode(p)).collect();
                assert_eq!(&actual_hex, expected_pieces, "vector {} pieces", v.name);
            }
            if let Some(expected_sha) = &v.file_sha256 {
                assert_eq!(hex_encode(&bundle.file_sha256), *expected_sha, "vector {} file_sha256", v.name);
            }
            if let Some(expected_leaves) = &v.leaves {
                let actual_leaves: Vec<String> = bundle.leaves.iter().map(|l| hex_encode(l)).collect();
                assert_eq!(&actual_leaves, expected_leaves, "vector {} leaves", v.name);
            }
            if let Some(expected_root) = &v.root {
                assert_eq!(hex_encode(&bundle.root), *expected_root, "vector {} root", v.name);
            }

            // Independently re-verify Merkle root and full reassembly.
            let (manifest, pieces) = make_manifest_and_pieces(&data, v.piece_size);
            let recovered = verify_and_reassemble(&manifest, &pieces)
                .unwrap_or_else(|e| panic!("vector {} verify_and_reassemble failed: {e}", v.name));
            assert_eq!(recovered, data, "vector {} reassembled bytes", v.name);

            built.insert(v.name.clone(), (manifest, pieces));
        }

        // Run all tamper cases: every single one MUST fail verification.
        assert!(!file.tamper_cases.is_empty(), "vectors.json must include tamper_cases");
        for tc in &file.tamper_cases {
            let (manifest, pieces) = built
                .get(&tc.vector)
                .unwrap_or_else(|| panic!("tamper case {} references unknown vector {}", tc.name, tc.vector));
            match tc.kind.as_str() {
                "reorder" => {
                    let order = tc.order.as_ref().expect("reorder requires order");
                    let mutated: Vec<PieceData> = order.iter().map(|&idx| pieces[idx].clone()).collect();
                    assert!(
                        verify_and_reassemble(manifest, &mutated).is_err(),
                        "tamper {} should fail verify_and_reassemble",
                        tc.name
                    );
                    let mutated_raw: Vec<&[u8]> = order.iter().map(|&idx| pieces[idx].data.as_slice()).collect();
                    assert!(
                        verify_raw_pieces(manifest, &mutated_raw).is_err(),
                        "tamper {} should fail verify_raw_pieces",
                        tc.name
                    );
                }
                "drop" => {
                    let drop_idx = tc.drop_index.expect("drop requires drop_index");
                    let mut mutated = pieces.clone();
                    mutated.remove(drop_idx);
                    assert!(
                        verify_and_reassemble(manifest, &mutated).is_err(),
                        "tamper {} should fail verify_and_reassemble",
                        tc.name
                    );
                    let mutated_raw: Vec<&[u8]> = mutated.iter().map(|p| p.data.as_slice()).collect();
                    assert!(
                        verify_raw_pieces(manifest, &mutated_raw).is_err(),
                        "tamper {} should fail verify_raw_pieces",
                        tc.name
                    );
                }
                "flip_byte" => {
                    let piece_idx = tc.piece.expect("flip_byte requires piece");
                    let offset = tc.offset.expect("flip_byte requires offset");
                    let mut mutated = pieces.clone();
                    mutated[piece_idx].data[offset] ^= 0x01;
                    assert!(
                        verify_and_reassemble(manifest, &mutated).is_err(),
                        "tamper {} should fail verify_and_reassemble",
                        tc.name
                    );
                    let mutated_raw: Vec<&[u8]> = mutated.iter().map(|p| p.data.as_slice()).collect();
                    assert!(
                        verify_raw_pieces(manifest, &mutated_raw).is_err(),
                        "tamper {} should fail verify_raw_pieces",
                        tc.name
                    );
                }
                other => panic!("unknown tamper kind {other:?}"),
            }
        }
    }

    #[test]
    fn handler_accepts_valid_and_keeps_state() {
        let (manifest, pieces) = make_manifest_and_pieces(b"hello lez-chunk", 8);
        for p in pieces {
            let ix = Instruction::Piece { root: p.root, index: p.index, total: p.total, data: p.data };
            let resp = handle(&root_input(ALICE, true, &ix), ix);
            assert!(resp.post_state.is_none(), "piece must not mutate actor state");
            assert!(resp.sync_messages.is_empty(), "piece must not send sync messages");
        }
        let m_ix = Instruction::Manifest(manifest);
        let resp = handle(&root_input(ALICE, true, &m_ix), m_ix);
        assert!(resp.post_state.is_none(), "manifest must not mutate actor state");
        assert!(resp.sync_messages.is_empty(), "manifest must not send sync messages");
    }

    #[test]
    fn handler_refuses_invalid_piece_and_manifest() {
        let refused = |ix: Instruction| {
            let input = root_input(ALICE, true, &ix);
            std::panic::catch_unwind(|| handle(&input, ix)).is_err()
        };

        // Invalid Piece cases
        assert!(refused(Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![] }));
        assert!(refused(Instruction::Piece { root: [0; 32], index: 1, total: 1, data: vec![1] }));
        assert!(refused(Instruction::Piece { root: [0; 32], index: 0, total: 0, data: vec![1] }));
        assert!(refused(Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![0u8; MAX_PIECE + 1] }));

        // Invalid Manifest cases
        let (valid_m, _) = make_manifest_and_pieces(b"hello", 4);
        let mut bad_ver = valid_m.clone();
        bad_ver.version = 3;
        assert!(refused(Instruction::Manifest(bad_ver)));

        let mut bad_empty = valid_m.clone();
        bad_empty.total_size = 0;
        assert!(refused(Instruction::Manifest(bad_empty)));

        let mut bad_txs = valid_m.clone();
        bad_txs.piece_txs.pop();
        assert!(refused(Instruction::Manifest(bad_txs)));

        let mut bad_name = valid_m.clone();
        bad_name.filename = "a".repeat(MAX_FILENAME + 1);
        assert!(refused(Instruction::Manifest(bad_name)));
    }

    #[test]
    #[should_panic(expected = "the sender must sign")]
    fn handler_refuses_unsigned() {
        let ix = Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![1] };
        let _ = handle(&root_input(ALICE, false, &ix), ix);
    }

    #[test]
    #[should_panic(expected = "root message")]
    fn handler_refuses_relayed() {
        let ix = Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![1] };
        let mut input = root_input(ALICE, true, &ix);
        input.from = Some(Actor::new(ALICE, AccountId::new([9; 32])));
        let _ = handle(&input, ix);
    }

    #[test]
    fn borsh_roundtrip_piece_and_manifest() {
        let (manifest, pieces) = make_manifest_and_pieces(b"roundtrip payload", 6);
        let p_ix = Instruction::Piece {
            root: pieces[0].root,
            index: pieces[0].index,
            total: pieces[0].total,
            data: pieces[0].data.clone(),
        };
        let p_bytes = borsh::to_vec(&p_ix).unwrap();
        assert_eq!(borsh::from_slice::<Instruction>(&p_bytes).unwrap(), p_ix);

        let m_ix = Instruction::Manifest(manifest);
        let m_bytes = borsh::to_vec(&m_ix).unwrap();
        assert_eq!(borsh::from_slice::<Instruction>(&m_bytes).unwrap(), m_ix);
    }

    fn raw_input(signer: AccountId, authorized: bool, message: Vec<u8>) -> ReceiveInput {
        let receiver = Actor::new(signer, PROGRAM);
        ReceiveInput {
            receiver,
            from: None,
            grants: authorized.then_some(receiver).into_iter().collect(),
            pre_state: Default::default(),
            message,
        }
    }

    fn assert_handle_and_raw_agree(input: &ReceiveInput, expect_accept: bool, label: &str) {
        let handle_res = std::panic::catch_unwind(|| {
            let ix: Instruction = borsh::from_slice(&input.message).expect("message must decode from borsh");
            handle(input, ix)
        });
        let raw_res = std::panic::catch_unwind(|| handle_raw(input));

        assert_eq!(
            handle_res.is_ok(),
            expect_accept,
            "{label}: handle acceptance did not match expected ({expect_accept})"
        );
        assert_eq!(
            raw_res.is_ok(),
            expect_accept,
            "{label}: handle_raw acceptance did not match expected ({expect_accept})"
        );
        if let (Ok(h_resp), Ok(r_resp)) = (handle_res, raw_res) {
            assert!(h_resp.post_state.is_none(), "{label}: handle must not mutate actor state");
            assert!(h_resp.sync_messages.is_empty(), "{label}: handle must not send sync messages");
            assert!(r_resp.post_state.is_none(), "{label}: handle_raw must not mutate actor state");
            assert!(r_resp.sync_messages.is_empty(), "{label}: handle_raw must not send sync messages");
        }
    }

    #[test]
    fn handle_raw_matches_handle_for_all_vectors_json() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors.json");
        let text = std::fs::read_to_string(&path).expect("read vectors.json");
        let file: VectorsFile = serde_json::from_str(&text).expect("parse vectors.json");

        for v in &file.vectors {
            let data = vector_bytes(v);
            if v.expect_error.is_some() {
                let empty_piece = Instruction::Piece { root: [0; 32], index: 0, total: 1, data };
                let input = root_input(ALICE, true, &empty_piece);
                assert_handle_and_raw_agree(&input, false, &format!("vector {} empty piece", v.name));

                let empty_manifest = Instruction::Manifest(Manifest {
                    version: VERSION_1,
                    root: [0; 32],
                    total_size: 0,
                    piece_size: v.piece_size,
                    total: 0,
                    file_sha256: [0; 32],
                    filename: "empty.bin".into(),
                    mime: "application/octet-stream".into(),
                    piece_txs: vec![],
                    encoding: ENCODING_NONE,
                    original_size: 0,
                });
                let m_input = root_input(ALICE, true, &empty_manifest);
                assert_handle_and_raw_agree(&m_input, false, &format!("vector {} empty manifest", v.name));
                continue;
            }

            let (manifest, pieces) = make_manifest_and_pieces(&data, v.piece_size);
            for p in pieces {
                let idx = p.index;
                let ix = Instruction::Piece { root: p.root, index: p.index, total: p.total, data: p.data };
                let input = root_input(ALICE, true, &ix);
                assert_handle_and_raw_agree(&input, true, &format!("vector {} piece {idx}", v.name));
            }
            let m_ix = Instruction::Manifest(manifest);
            let m_input = root_input(ALICE, true, &m_ix);
            assert_handle_and_raw_agree(&m_input, true, &format!("vector {} manifest", v.name));
        }
    }

    #[test]
    fn handle_raw_matches_handle_on_malformed_wire_messages() {
        let valid_piece = Instruction::Piece {
            root: [0xAB; 32],
            index: 1,
            total: 3,
            data: vec![0x10, 0x20, 0x30, 0x40],
        };
        let piece_bytes = borsh::to_vec(&valid_piece).unwrap();
        assert_eq!(piece_bytes[0], TAG_PIECE);
        assert_eq!(piece_bytes.len(), 1 + PIECE_HEADER_LEN + 4);

        let (manifest, _) = make_manifest_and_pieces(b"hello lez-chunk", 8);
        let manifest_bytes = borsh::to_vec(&Instruction::Manifest(manifest)).unwrap();
        assert_eq!(manifest_bytes[0], TAG_MANIFEST);

        // Baseline valid messages are accepted by both.
        assert_handle_and_raw_agree(&raw_input(ALICE, true, piece_bytes.clone()), true, "valid piece");
        assert_handle_and_raw_agree(&raw_input(ALICE, true, manifest_bytes.clone()), true, "valid manifest");

        // Every truncated prefix of Piece (0..len: empty, tag-only, mid-header, partial data).
        for trunc in 0..piece_bytes.len() {
            let input = raw_input(ALICE, true, piece_bytes[..trunc].to_vec());
            assert_handle_and_raw_agree(&input, false, &format!("truncated piece len={trunc}"));
        }

        // Truncated Manifest messages (tag-only, mid-payload, missing final byte).
        for trunc in [1, 2, 10, manifest_bytes.len() / 2, manifest_bytes.len() - 1] {
            let input = raw_input(ALICE, true, manifest_bytes[..trunc].to_vec());
            assert_handle_and_raw_agree(&input, false, &format!("truncated manifest len={trunc}"));
        }

        // Wrong Piece length prefix (bytes 41..45: tag(1) + root(32) + index(4) + total(4)).
        for bad_len in [0u32, 3, 5, (MAX_PIECE as u32) + 1, u32::MAX] {
            let mut mutated = piece_bytes.clone();
            mutated[41..45].copy_from_slice(&bad_len.to_le_bytes());
            let input = raw_input(ALICE, true, mutated);
            assert_handle_and_raw_agree(&input, false, &format!("wrong length prefix {bad_len}"));
        }

        // Trailing bytes after valid Piece and Manifest.
        for extra in [vec![0u8], vec![1, 2, 3, 4]] {
            let mut p_extra = piece_bytes.clone();
            p_extra.extend_from_slice(&extra);
            assert_handle_and_raw_agree(
                &raw_input(ALICE, true, p_extra),
                false,
                &format!("piece with {} trailing bytes", extra.len()),
            );

            let mut m_extra = manifest_bytes.clone();
            m_extra.extend_from_slice(&extra);
            assert_handle_and_raw_agree(
                &raw_input(ALICE, true, m_extra),
                false,
                &format!("manifest with {} trailing bytes", extra.len()),
            );
        }

        // Unknown enum tag.
        for bad_tag in [2u8, 3, 127, 255] {
            assert_handle_and_raw_agree(
                &raw_input(ALICE, true, vec![bad_tag]),
                false,
                &format!("unknown tag {bad_tag} alone"),
            );

            let mut p_tag = piece_bytes.clone();
            p_tag[0] = bad_tag;
            assert_handle_and_raw_agree(
                &raw_input(ALICE, true, p_tag),
                false,
                &format!("unknown tag {bad_tag} on piece"),
            );

            let mut m_tag = manifest_bytes.clone();
            m_tag[0] = bad_tag;
            assert_handle_and_raw_agree(
                &raw_input(ALICE, true, m_tag),
                false,
                &format!("unknown tag {bad_tag} on manifest"),
            );
        }

        // Invalid UTF-8 in Manifest string field.
        let mut bad_utf8 = manifest_bytes;
        let pos = bad_utf8
            .windows(b"sample.bin".len())
            .position(|w| w == b"sample.bin")
            .expect("filename bytes present");
        bad_utf8[pos] = 0xff;
        assert_handle_and_raw_agree(&raw_input(ALICE, true, bad_utf8), false, "manifest invalid utf8");
    }

    #[test]
    fn handle_raw_matches_handle_on_piece_and_manifest_rules() {
        let check = |ix: Instruction, expect_accept: bool, label: &str| {
            let input = root_input(ALICE, true, &ix);
            assert_handle_and_raw_agree(&input, expect_accept, label);
        };

        // Piece semantic boundaries and refusals.
        check(Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![] }, false, "empty data");
        check(Instruction::Piece { root: [0; 32], index: 1, total: 1, data: vec![1] }, false, "index == total");
        check(Instruction::Piece { root: [0; 32], index: 5, total: 2, data: vec![1] }, false, "index > total");
        check(Instruction::Piece { root: [0; 32], index: 0, total: 0, data: vec![1] }, false, "total == 0");
        check(
            Instruction::Piece { root: [0; 32], index: 0, total: MAX_PIECES + 1, data: vec![1] },
            false,
            "total > MAX_PIECES",
        );
        check(
            Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![0u8; MAX_PIECE + 1] },
            false,
            "data > MAX_PIECE",
        );
        check(
            Instruction::Piece {
                root: [0x55; 32],
                index: MAX_PIECES - 1,
                total: MAX_PIECES,
                data: vec![0xaa; MAX_PIECE],
            },
            true,
            "max valid piece",
        );

        // Manifest semantic refusals.
        let (valid_m, _) = make_manifest_and_pieces(b"hello", 4);
        check(Instruction::Manifest(valid_m.clone()), true, "valid manifest");

        let mut bad_ver = valid_m.clone();
        bad_ver.version = 3;
        check(Instruction::Manifest(bad_ver), false, "bad manifest version");

        let mut bad_empty = valid_m.clone();
        bad_empty.total_size = 0;
        check(Instruction::Manifest(bad_empty), false, "manifest total_size == 0");

        let mut bad_psize = valid_m.clone();
        bad_psize.piece_size = (MAX_PIECE_V1 as u32) + 1;
        check(Instruction::Manifest(bad_psize), false, "v1 manifest piece_size > MAX_PIECE_V1");

        let mut bad_total = valid_m.clone();
        bad_total.total = 3;
        check(Instruction::Manifest(bad_total), false, "manifest mismatched total");

        let mut bad_txs = valid_m.clone();
        bad_txs.piece_txs.pop();
        check(Instruction::Manifest(bad_txs), false, "manifest wrong piece_txs len");

        let mut bad_name = valid_m.clone();
        bad_name.filename = "a".repeat(MAX_FILENAME + 1);
        check(Instruction::Manifest(bad_name), false, "manifest filename > MAX_FILENAME");

        let mut bad_name_ctrl = valid_m.clone();
        bad_name_ctrl.filename = "bad\nname".into();
        check(Instruction::Manifest(bad_name_ctrl), false, "manifest filename control char");

        let mut bad_mime = valid_m.clone();
        bad_mime.mime = "a".repeat(MAX_MIME + 1);
        check(Instruction::Manifest(bad_mime), false, "manifest mime > MAX_MIME");

        let mut bad_mime_ctrl = valid_m;
        bad_mime_ctrl.mime = "text/plain\0".into();
        check(Instruction::Manifest(bad_mime_ctrl), false, "manifest mime control char");
    }

    #[test]
    #[should_panic(expected = "the sender must sign")]
    fn handle_raw_refuses_unsigned() {
        let ix = Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![1] };
        let _ = handle_raw(&root_input(ALICE, false, &ix));
    }

    #[test]
    #[should_panic(expected = "root message")]
    fn handle_raw_refuses_relayed() {
        let ix = Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![1] };
        let mut input = root_input(ALICE, true, &ix);
        input.from = Some(Actor::new(ALICE, AccountId::new([9; 32])));
        let _ = handle_raw(&input);
    }

    #[test]
    fn handle_raw_matches_handle_on_auth_and_relay_checks() {
        let (manifest, pieces) = make_manifest_and_pieces(b"auth check", 8);
        let p_ix = Instruction::Piece {
            root: pieces[0].root,
            index: pieces[0].index,
            total: pieces[0].total,
            data: pieces[0].data.clone(),
        };
        let m_ix = Instruction::Manifest(manifest);

        for (label, ix) in [("piece", p_ix), ("manifest", m_ix)] {
            assert_handle_and_raw_agree(&root_input(ALICE, false, &ix), false, &format!("unsigned {label}"));

            let mut relayed = root_input(ALICE, true, &ix);
            relayed.from = Some(Actor::new(ALICE, AccountId::new([9; 32])));
            assert_handle_and_raw_agree(&relayed, false, &format!("relayed {label}"));
        }
    }

    // --- version 2: manifests, zstd, vectors ---------------------------------------------------

    #[derive(Deserialize)]
    struct V2File {
        v1_manifests: Vec<V1ManifestVector>,
        v2_vectors: Vec<V2Vector>,
    }

    #[derive(Deserialize)]
    struct V1ManifestVector {
        vector: String,
        manifest_hex: String,
    }

    #[derive(Deserialize)]
    struct V2Vector {
        name: String,
        version: u8,
        encoding: u8,
        piece_size: u32,
        original_hex: String,
        stored_hex: String,
        original_size: u64,
        total_size: u64,
        expected_total: u32,
        file_sha256: String,
        leaves: Vec<String>,
        root: String,
        filename: String,
        mime: String,
        manifest_hex: String,
    }

    fn load_v2_file() -> (VectorsFile, V2File) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors.json");
        let text = std::fs::read_to_string(&path).expect("read vectors.json");
        (serde_json::from_str(&text).expect("parse vectors"), serde_json::from_str(&text).expect("parse v2 vectors"))
    }

    fn mock_txs(n: u32) -> Vec<[u8; 32]> {
        (0..n).map(|i| sha256(&format!("mock-tx-{i}").into_bytes())).collect()
    }

    #[test]
    fn v1_manifest_bytes_unchanged() {
        let (file, v2) = load_v2_file();
        assert!(!v2.v1_manifests.is_empty());
        for mv in &v2.v1_manifests {
            let v = file.vectors.iter().find(|v| v.name == mv.vector).expect("vector");
            let (manifest, _) = make_manifest_and_pieces(&vector_bytes(v), v.piece_size);
            let bytes = borsh::to_vec(&Instruction::Manifest(manifest.clone())).unwrap();
            assert_eq!(hex_encode(&bytes), mv.manifest_hex, "v1 manifest bytes for {}", mv.vector);
            let decoded: Instruction = borsh::from_slice(&bytes).unwrap();
            assert_eq!(decoded, Instruction::Manifest(manifest));
        }
    }

    /// The original (derived) Borsh layout of version 1, as shipped in program 0.2.0.
    #[derive(BorshSerialize, BorshDeserialize, PartialEq, Debug)]
    struct ManifestV1Derived {
        version: u8,
        root: [u8; 32],
        total_size: u64,
        piece_size: u32,
        total: u32,
        file_sha256: [u8; 32],
        filename: String,
        mime: String,
        piece_txs: Vec<[u8; 32]>,
    }

    #[test]
    fn v1_layout_matches_the_old_derived_layout() {
        let (m, _) = make_manifest_and_pieces(b"hello lez-chunk, version one", 5);
        let old = ManifestV1Derived {
            version: m.version,
            root: m.root,
            total_size: m.total_size,
            piece_size: m.piece_size,
            total: m.total,
            file_sha256: m.file_sha256,
            filename: m.filename.clone(),
            mime: m.mime.clone(),
            piece_txs: m.piece_txs.clone(),
        };
        let old_bytes = borsh::to_vec(&old).unwrap();
        assert_eq!(borsh::to_vec(&m).unwrap(), old_bytes);
        assert_eq!(borsh::from_slice::<Manifest>(&old_bytes).unwrap(), m);
        // A version 1 manifest followed by v2 fields is refused (trailing bytes).
        let mut extra = old_bytes;
        extra.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(borsh::from_slice::<Manifest>(&extra).is_err());
    }

    #[test]
    fn v2_vectors_decode_verify_and_decompress() {
        let (_, v2) = load_v2_file();
        assert!(v2.v2_vectors.iter().any(|v| v.encoding == ENCODING_ZSTD));
        assert!(v2.v2_vectors.iter().any(|v| v.encoding == ENCODING_NONE));
        for v in &v2.v2_vectors {
            let original = hex_decode(&v.original_hex).unwrap();
            let stored = hex_decode(&v.stored_hex).unwrap();
            let bundle = build_bundle(&stored, v.piece_size).unwrap();
            assert_eq!(bundle.total, v.expected_total, "{}", v.name);
            assert_eq!(bundle.leaves.iter().map(|l| hex_encode(l)).collect::<Vec<_>>(), v.leaves, "{}", v.name);
            assert_eq!(hex_encode(&bundle.root), v.root, "{}", v.name);
            assert_eq!(bundle.total_size, v.total_size);

            // The manifest from vectors.json decodes to the fields of SPEC.md version 2.
            let ix: Instruction = borsh::from_slice(&hex_decode(&v.manifest_hex).unwrap()).unwrap();
            let Instruction::Manifest(m) = ix else { panic!("{}: not a manifest", v.name) };
            let expected = Manifest {
                version: v.version,
                root: bundle.root,
                total_size: v.total_size,
                piece_size: v.piece_size,
                total: v.expected_total,
                file_sha256: hex_decode_32(&v.file_sha256).unwrap(),
                filename: v.filename.clone(),
                mime: v.mime.clone(),
                piece_txs: mock_txs(v.expected_total),
                encoding: v.encoding,
                original_size: v.original_size,
            };
            assert_eq!(m, expected, "{}", v.name);
            assert_eq!(hex_encode(&borsh::to_vec(&Instruction::Manifest(m.clone())).unwrap()), v.manifest_hex);
            validate_manifest(&m).unwrap();

            // The program accepts it.
            let input = root_input(ALICE, true, &Instruction::Manifest(m.clone()));
            assert_handle_and_raw_agree(&input, true, &v.name);

            // Readers get the original back.
            let pieces: Vec<PieceData> = bundle
                .pieces
                .iter()
                .enumerate()
                .map(|(i, d)| PieceData { root: bundle.root, index: i as u32, total: bundle.total, data: d.clone() })
                .collect();
            assert_eq!(verify_and_reassemble(&m, &pieces).unwrap(), original, "{}", v.name);

            // The uploader side builds the same leaves/root for encoding 0, and a round trip for
            // zstd (compressed bytes may differ between zstd versions; only decoding is pinned).
            let prepared = prepare(&original, v.piece_size, v.encoding).unwrap();
            if v.encoding == ENCODING_NONE {
                assert_eq!(prepared.bundle.root, bundle.root);
            }
            let pm = prepared.manifest(VERSION_2, v.filename.clone(), v.mime.clone(), mock_txs(prepared.bundle.total)).unwrap();
            let ppieces: Vec<PieceData> = prepared
                .bundle
                .pieces
                .iter()
                .enumerate()
                .map(|(i, d)| PieceData { root: pm.root, index: i as u32, total: pm.total, data: d.clone() })
                .collect();
            assert_eq!(verify_and_reassemble(&pm, &ppieces).unwrap(), original);

            // Tampering is refused.
            let mut wrong_sha = m.clone();
            wrong_sha.file_sha256[0] ^= 1;
            assert!(verify_and_reassemble(&wrong_sha, &pieces).unwrap_err().contains("SHA-256"));
            let mut flipped = pieces.clone();
            flipped[0].data[0] ^= 1;
            assert!(verify_and_reassemble(&m, &flipped).is_err());
            if v.encoding == ENCODING_ZSTD {
                // Zip-bomb guard: declaring less than the stream holds is refused.
                let mut small = m.clone();
                small.original_size -= 1;
                let err = verify_and_reassemble(&small, &pieces).unwrap_err();
                assert!(err.contains("more than original_size"), "{err}");
                let mut big = m.clone();
                big.original_size += 1;
                assert!(verify_and_reassemble(&big, &pieces).unwrap_err().contains("decoded size"));
            }
        }
    }

    #[test]
    fn zip_bomb_is_capped() {
        let bomb = zstd_compress(&vec![0u8; 8 << 20]).unwrap();
        assert!(bomb.len() < 4096, "8 MiB of zeros compresses to {} bytes", bomb.len());
        let err = zstd_decompress_capped(&bomb, 1000).unwrap_err();
        assert!(err.contains("more than original_size"), "{err}");
        assert_eq!(zstd_decompress_capped(&bomb, 8 << 20).unwrap().len(), 8 << 20);
        assert!(zstd_decompress_capped(b"not zstd", 100).is_err());
    }

    #[test]
    fn v2_manifest_rules() {
        let prepared = prepare(&pattern_mod251(1000), 100, ENCODING_NONE).unwrap();
        let m = prepared.manifest(VERSION_2, "f".into(), "m".into(), mock_txs(prepared.bundle.total)).unwrap();
        let check = |m: Manifest, ok: bool, label: &str| {
            assert_eq!(validate_manifest(&m).is_ok(), ok, "{label}");
            let input = root_input(ALICE, true, &Instruction::Manifest(m));
            assert_handle_and_raw_agree(&input, ok, label);
        };
        check(m.clone(), true, "v2 encoding 0");
        let mut x = m.clone();
        x.encoding = 2;
        check(x, false, "unknown encoding");
        let mut x = m.clone();
        x.original_size += 1;
        check(x, false, "encoding 0 with original_size != total_size");
        let mut x = m.clone();
        x.encoding = ENCODING_ZSTD;
        x.original_size = 5000;
        check(x.clone(), true, "zstd larger original");
        x.original_size = 0;
        check(x.clone(), false, "zstd original_size 0");
        x.original_size = MAX_ORIGINAL_SIZE + 1;
        check(x, false, "zstd original_size too big");
        // v1 cannot carry an encoding.
        let mut x = m.clone();
        x.version = VERSION_1;
        check(x.clone(), true, "same file as v1");
        x.encoding = ENCODING_ZSTD;
        assert!(validate_manifest(&x).is_err());
        // Piece size caps: v1 64 KiB, v2 448 KiB.
        let big = pattern_mod251(MAX_PIECE + 10);
        let p = prepare(&big, MAX_PIECE as u32, ENCODING_NONE).unwrap();
        assert_eq!(p.bundle.total, 2);
        assert!(p.manifest(VERSION_2, "b".into(), "m".into(), mock_txs(2)).is_ok());
        assert!(p.manifest(VERSION_1, "b".into(), "m".into(), mock_txs(2)).is_err());
        assert!(prepare(&big, MAX_PIECE as u32 + 1, ENCODING_NONE).is_err());
        // Unknown versions decode with the v1 layout and are refused.
        let mut x = m;
        x.version = 3;
        check(x, false, "version 3");
    }

    #[test]
    fn piece_size_cap_is_448_kib() {
        assert_eq!(MAX_PIECE, 448 * 1024);
        let at_cap = Instruction::Piece { root: [1; 32], index: 0, total: 1, data: vec![7; MAX_PIECE] };
        assert_handle_and_raw_agree(&root_input(ALICE, true, &at_cap), true, "piece at cap");
        let over = Instruction::Piece { root: [1; 32], index: 0, total: 1, data: vec![7; MAX_PIECE + 1] };
        assert_handle_and_raw_agree(&root_input(ALICE, true, &over), false, "piece over cap");
    }

    // --- lean entry point: journals and panics match run_actor_with(handle_raw) ----------------

    #[test]
    fn keep_state_response_bytes_are_pinned() {
        assert_eq!(borsh::to_vec(&Response::keep_state()).unwrap(), KEEP_STATE_RESPONSE.to_vec());
    }

    /// Asserts the lean journal equals the reference journal (or both panic). Returns whether
    /// the input was accepted.
    fn lean_matches(frame: &[u8], label: &str) -> bool {
        let reference = std::panic::catch_unwind(|| reference_journal(frame));
        let lean = std::panic::catch_unwind(|| lean_journal(frame));
        match (reference, lean) {
            (Ok(r), Ok(l)) => {
                assert!(r == l, "{label}: journals differ ({} vs {} bytes)", r.len(), l.len());
                true
            }
            (Err(_), Err(_)) => false,
            (r, l) => panic!("{label}: reference ok={} but lean ok={}", r.is_ok(), l.is_ok()),
        }
    }

    fn frame_of(input: &ReceiveInput) -> Vec<u8> {
        borsh::to_vec(input).unwrap()
    }

    fn actor(a: u8, p: u8) -> Actor {
        Actor::new(AccountId::new([a; 32]), AccountId::new([p; 32]))
    }

    /// Raw frame from parts, so unsorted / duplicate grants can be written.
    fn raw_frame(receiver: &Actor, from: &[u8], grants: &[Actor], grant_count: u32, pre_state: &[u8], message: &[u8]) -> Vec<u8> {
        let mut f = borsh::to_vec(receiver).unwrap();
        f.extend_from_slice(from);
        f.extend_from_slice(&grant_count.to_le_bytes());
        for g in grants {
            f.extend_from_slice(&borsh::to_vec(g).unwrap());
        }
        f.extend_from_slice(&(pre_state.len() as u32).to_le_bytes());
        f.extend_from_slice(pre_state);
        f.extend_from_slice(&(message.len() as u32).to_le_bytes());
        f.extend_from_slice(message);
        f
    }

    fn quiet<T>(f: impl FnOnce() -> T) -> T {
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let out = f();
        std::panic::set_hook(hook);
        out
    }

    fn sample_messages() -> Vec<(String, Vec<u8>, bool)> {
        let mut out = Vec::new();
        for size in [1usize, 100, 65_536, 65_537, 128 * 1024, 256 * 1024, MAX_PIECE, MAX_PIECE + 1] {
            let ix = Instruction::Piece { root: [3; 32], index: 2, total: 5, data: pattern_mod251(size) };
            out.push((format!("piece {size}"), borsh::to_vec(&ix).unwrap(), size <= MAX_PIECE));
        }
        let piece = borsh::to_vec(&Instruction::Piece { root: [3; 32], index: 0, total: 1, data: vec![9; 100] }).unwrap();
        let mut wrong_tag = piece.clone();
        wrong_tag[0] = 7;
        out.push(("wrong tag".into(), wrong_tag, false));
        out.push(("empty message".into(), vec![], false));
        out.push(("truncated header".into(), piece[..20].to_vec(), false));
        let mut short = piece.clone();
        short.pop();
        out.push(("length mismatch (short)".into(), short, false));
        let mut long = piece.clone();
        long.push(0);
        out.push(("length mismatch (long)".into(), long, false));
        out.push(("index >= total".into(), borsh::to_vec(&Instruction::Piece { root: [0; 32], index: 1, total: 1, data: vec![1] }).unwrap(), false));
        out.push(("empty piece".into(), borsh::to_vec(&Instruction::Piece { root: [0; 32], index: 0, total: 1, data: vec![] }).unwrap(), false));

        let (m1, _) = make_manifest_and_pieces(b"hello lez-chunk", 4);
        out.push(("manifest v1".into(), borsh::to_vec(&Instruction::Manifest(m1.clone())).unwrap(), true));
        let p2 = prepare(&pattern_mod251(5000), 1000, ENCODING_ZSTD).unwrap();
        let m2 = p2.manifest(VERSION_2, "a.html".into(), "text/html".into(), mock_txs(p2.bundle.total)).unwrap();
        out.push(("manifest v2 zstd".into(), borsh::to_vec(&Instruction::Manifest(m2)).unwrap(), true));
        let mut bad = m1.clone();
        bad.version = 9;
        out.push(("manifest bad version".into(), borsh::to_vec(&Instruction::Manifest(bad)).unwrap(), false));
        let mut bad = m1;
        bad.piece_txs.pop();
        out.push(("manifest bad piece_txs".into(), borsh::to_vec(&Instruction::Manifest(bad)).unwrap(), false));
        out
    }

    #[test]
    fn lean_journal_matches_reference_for_generated_inputs() {
        let receiver = actor(1, 0x42);
        let other_low = actor(0, 0x42);
        let other_high = actor(2, 0x42);
        let grant_sets: Vec<(&str, Vec<Actor>, bool)> = vec![
            ("receiver only", vec![receiver], true),
            ("receiver last", vec![other_low, receiver], true),
            ("receiver first", vec![receiver, other_high], true),
            ("receiver middle", vec![other_low, receiver, other_high], true),
            ("no grants", vec![], false),
            ("other grant only", vec![other_high], false),
        ];
        let mut accepted = 0;
        let mut refused = 0;
        quiet(|| {
            for (mlabel, message, msg_ok) in sample_messages() {
                for (glabel, grants, auth) in &grant_sets {
                    for pre_state in [vec![], vec![5u8; 33]] {
                        for from in [None, Some(actor(1, 9))] {
                            let input = ReceiveInput {
                                receiver,
                                from,
                                grants: grants.iter().copied().collect(),
                                pre_state: pre_state.clone().into(),
                                message: message.clone(),
                            };
                            let label = format!("{mlabel} / {glabel} / pre_state {} / from {from:?}", pre_state.len());
                            let ok = lean_matches(&frame_of(&input), &label);
                            assert_eq!(ok, msg_ok && *auth && from.is_none(), "{label}: acceptance");
                            if ok { accepted += 1 } else { refused += 1 }
                        }
                    }
                }
            }
        });
        assert!(accepted > 20 && refused > 100, "accepted {accepted}, refused {refused}");
    }

    #[test]
    fn lean_journal_matches_reference_on_malformed_frames() {
        let receiver = actor(1, 0x42);
        let low = actor(0, 0x42);
        let high = actor(2, 0x42);
        let msg = borsh::to_vec(&Instruction::Piece { root: [3; 32], index: 0, total: 1, data: vec![9; 10] }).unwrap();
        let good = raw_frame(&receiver, &[0], &[receiver], 1, &[], &msg);
        let input = ReceiveInput { receiver, from: None, grants: [receiver].into_iter().collect(), pre_state: Default::default(), message: msg.clone() };
        assert_eq!(good, frame_of(&input), "raw_frame matches borsh(ReceiveInput)");
        quiet(|| {
            assert!(lean_matches(&good, "good"));
            // Every truncation.
            for n in 0..good.len() {
                assert!(!lean_matches(&good[..n], &format!("truncated to {n}")));
            }
            // Trailing bytes.
            for extra in [&[0u8][..], &[1u8, 2, 3][..]] {
                let mut f = good.clone();
                f.extend_from_slice(extra);
                assert!(!lean_matches(&f, "trailing bytes"));
            }
            // from: Some(actor) (tag 1) and invalid tags.
            let mut some_from = vec![1u8];
            some_from.extend_from_slice(&borsh::to_vec(&actor(5, 5)).unwrap());
            assert!(!lean_matches(&raw_frame(&receiver, &some_from, &[receiver], 1, &[], &msg), "from Some"));
            for tag in [1u8, 2, 255] {
                assert!(!lean_matches(&raw_frame(&receiver, &[tag], &[receiver], 1, &[], &msg), &format!("from tag {tag}")));
            }
            // Grant order: sorted ok, unsorted and duplicates refused.
            assert!(lean_matches(&raw_frame(&receiver, &[0], &[low, receiver, high], 3, &[], &msg), "sorted grants"));
            assert!(!lean_matches(&raw_frame(&receiver, &[0], &[receiver, low], 2, &[], &msg), "unsorted grants"));
            assert!(!lean_matches(&raw_frame(&receiver, &[0], &[high, receiver], 2, &[], &msg), "unsorted grants 2"));
            assert!(!lean_matches(&raw_frame(&receiver, &[0], &[receiver, receiver], 2, &[], &msg), "duplicate grants"));
            assert!(!lean_matches(&raw_frame(&receiver, &[0], &[low, low, receiver], 3, &[], &msg), "duplicate other grants"));
            // Grant counts that do not match the bytes.
            for count in [0u32, 2, 1000, u32::MAX / 64, u32::MAX / 64 + 1, u32::MAX] {
                let ok = lean_matches(&raw_frame(&receiver, &[0], &[receiver], count, &[], &msg), &format!("grant count {count}"));
                assert!(!ok, "grant count {count}");
            }
            // Wrong pre_state / message length prefixes.
            let pre_pos = 64 + 1 + 4 + 64;
            for (pos, label) in [(pre_pos, "pre_state len"), (pre_pos + 4, "message len")] {
                for delta in [1u32, 2, 1000, u32::MAX] {
                    let mut f = good.clone();
                    let cur = u32::from_le_bytes(f[pos..pos + 4].try_into().unwrap());
                    f[pos..pos + 4].copy_from_slice(&cur.wrapping_add(delta).to_le_bytes());
                    assert!(!lean_matches(&f, &format!("{label} + {delta}")));
                }
            }
            // A different receiver than the granted actor.
            assert!(!lean_matches(&raw_frame(&high, &[0], &[receiver], 1, &[], &msg), "grant for someone else"));
        });
    }

    #[test]
    fn lean_journal_matches_reference_under_random_mutation() {
        let receiver = actor(1, 0x42);
        let (m, pieces) = make_manifest_and_pieces(b"mutate me, mutate me, mutate me", 8);
        let mut frames = vec![];
        for message in [
            borsh::to_vec(&Instruction::Manifest(m)).unwrap(),
            borsh::to_vec(&Instruction::Piece { root: pieces[1].root, index: 1, total: pieces[1].total, data: pieces[1].data.clone() }).unwrap(),
        ] {
            frames.push(raw_frame(&receiver, &[0], &[actor(0, 1), receiver], 2, &[4, 4], &message));
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let (mut accepted, mut total) = (0, 0);
        quiet(|| {
            for frame in &frames {
                for _ in 0..4000 {
                    let mut f = frame.clone();
                    for _ in 0..(1 + next() % 3) {
                        let i = (next() as usize) % f.len();
                        match next() % 4 {
                            0 => f[i] ^= 1 << (next() % 8),
                            1 => f[i] = next() as u8,
                            2 => {
                                f.remove(i);
                            }
                            _ => f.insert(i, next() as u8),
                        }
                    }
                    total += 1;
                    if lean_matches(&f, "random mutation") {
                        accepted += 1;
                    }
                }
            }
        });
        assert!(accepted > 0 && accepted < total, "accepted {accepted} of {total}");
    }

    #[test]
    fn cid_matches_pinned_test_vector() {
        let hash = hex_decode_32("582c077edf5fa6cef0ae8fcb53d6784d45f26560fff9a1d2003dfb6b802509e5").unwrap();
        let expected_cid = "zz3MgqSM51NLftJAXR78DJxXHjVKvugoDyb1fcqPqWemgNZVEAxNp";
        assert_eq!(encode_cid(&hash), expected_cid);
        assert_eq!(decode_cid(expected_cid).unwrap(), hash);
        assert_eq!(decode_cid(&format!("  {expected_cid}\n")).unwrap(), hash);
    }

    #[test]
    fn cid_round_trips_edge_hashes() {
        for hash in [[0u8; 32], [0xffu8; 32], sha256(b"lez-chunk-cid-roundtrip")] {
            let cid = encode_cid(&hash);
            assert!(cid.starts_with('z'), "{cid}");
            assert_eq!(decode_cid(&cid).unwrap(), hash);
        }
    }

    #[test]
    fn cid_rejects_malformed_and_wrong_codec() {
        assert!(decode_cid("").is_err());
        assert!(decode_cid("z").is_err());
        // Not base58btc multibase ('b' is base32)
        assert!(decode_cid("bafybeigdyrzt5sfp7udm7hu76uh7y26nf3efuylqabf3oclgtqy55fbzdi").is_err());
        // Invalid base58 character ('0', 'O', 'I', 'l')
        assert!(decode_cid("z0OIl").is_err());
        // Wrong CID version (0 instead of 1)
        let mut wrong_ver = [0u8; 39];
        wrong_ver[..7].copy_from_slice(&CID_PREFIX);
        wrong_ver[0] = 0x02;
        assert!(decode_cid(&format!("z{}", base58_encode(&wrong_ver))).unwrap_err().contains("CIDv1"));
        // Wrong multicodec (raw 0x55 instead of 0x300c01)
        let mut wrong_codec = Vec::new();
        wrong_codec.extend_from_slice(&[0x01, 0x55, 0x12, 0x20]);
        wrong_codec.extend_from_slice(&[7u8; 32]);
        assert!(decode_cid(&format!("z{}", base58_encode(&wrong_codec))).unwrap_err().contains("multicodec"));
        // Wrong multihash code (0x11 instead of 0x12)
        let mut wrong_mh = [0u8; 39];
        wrong_mh[..7].copy_from_slice(&CID_PREFIX);
        wrong_mh[5] = 0x11;
        assert!(decode_cid(&format!("z{}", base58_encode(&wrong_mh))).unwrap_err().contains("sha2-256"));
        // Truncated digest (31 bytes instead of 32)
        let mut short = Vec::new();
        short.extend_from_slice(&CID_PREFIX);
        short.extend_from_slice(&[1u8; 31]);
        assert!(decode_cid(&format!("z{}", base58_encode(&short))).unwrap_err().contains("32 digest bytes"));
        // Trailing garbage byte
        let mut long = Vec::new();
        long.extend_from_slice(&CID_PREFIX);
        long.extend_from_slice(&[1u8; 33]);
        assert!(decode_cid(&format!("z{}", base58_encode(&long))).unwrap_err().contains("32 digest bytes"));
    }
}
