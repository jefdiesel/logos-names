//! The one door every JSON-RPC call to a sequencer goes through: the wallet's client
//! ([`Rpc`], handed to `WalletCore` in place of the bare jsonrpsee client) and the plain
//! ureq calls ([`post`]).
//!
//! A public RPC is rate-limited per IP (lez.nameswallet.app: a Cloudflare rule at 50 requests
//! in 10 s, and a proxy whose bucket refills 5 a second). It refuses with HTTP 429 (the proxy
//! adds JSON-RPC error -32005 and `Retry-After`). So every call here:
//! - takes a turn from a pacer shared by the whole process (4 a second, a burst of 8: under 50
//!   in any 10 s), except on this computer's own sequencer;
//! - on a 429 or a -32005, waits (the `Retry-After` seconds, else 2 s doubling, at most 10 s)
//!   and tries again, up to 4 times, then fails with [`BUSY`].

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use common::block::{Block, TransactionReceipt};
use common::transaction::LeeTransaction;
use common::{HashType, PageLimit};
use lee::{Account, AccountId, EncryptedNote, ProgramId};
use lee_core::account::{Actor, Nonce};
use lee_core::{BlockId, Commitment, CommitmentPosition, CommitmentSetDigest, MembershipProof};
use jsonrpsee::core::client::{BatchResponse, ClientT, Error as ClientError};
use jsonrpsee::core::params::BatchRequestBuilder;
use jsonrpsee::core::traits::ToRpcParams;
use jsonrpsee::http_client::{HttpBackend, HttpClient, HttpClientBuilder, RpcLogger, RpcService};
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use sequencer_service_rpc::RpcClient;

/// What a call says once the RPC has refused it every time.
pub const BUSY: &str = "the RPC is busy (rate limited); try again in a minute";

/// The JSON-RPC error code the RPC proxy refuses with when a caller goes too fast.
pub const RATE_LIMITED_CODE: i32 = -32005;

/// Tries after the first one.
pub const RETRIES: u32 = 4;

/// How long to wait before each try again.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    /// Before the first try again, without a `Retry-After`; doubled each time after.
    pub first: Duration,
    /// The longest wait, `Retry-After` included.
    pub cap: Duration,
}

impl Backoff {
    pub const DEFAULT: Self = Self { first: Duration::from_secs(2), cap: Duration::from_secs(10) };

    /// The wait before try again number `retry` (0 for the first), given the `Retry-After`
    /// seconds the refusal carried, if any.
    pub fn wait(&self, retry: u32, retry_after: Option<u64>) -> Duration {
        match retry_after {
            Some(seconds) => Duration::from_secs(seconds).min(self.cap),
            None => self.first.saturating_mul(1u32 << retry.min(16)).min(self.cap),
        }
    }
}

/// The error a call ends with once the RPC refused it [`RETRIES`] + 1 times.
#[derive(Debug)]
pub struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(BUSY)
    }
}

impl std::error::Error for Busy {}

/// Whether an error anywhere in `error`'s chain is [`BUSY`].
pub fn is_busy(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| cause.to_string().contains(BUSY))
}

/// What `names` ends with: [`BUSY`] on top when that is why it stopped, so the wallet (which
/// shows the first `Error:` line) says it plainly. The step it was on stays below it, under
/// "Caused by", and an error that already says it on top (a "nothing is lost, run it again"
/// message) is left as it is.
pub fn plain_when_busy(error: anyhow::Error) -> anyhow::Error {
    if is_busy(&error) && !error.to_string().contains(BUSY) { error.context(BUSY) } else { error }
}

// ── Pacing ──

/// A token bucket, shared by every call this process makes to a remote sequencer.
struct Pacer {
    state: Mutex<(f64, Instant)>,
}

const PACE_PER_SECOND: f64 = 4.0;
const PACE_BURST: f64 = 8.0;

impl Pacer {
    /// Takes a turn and says how long to wait for it (zero while the burst lasts). A turn is
    /// reserved even when it has to be waited for, so callers queue in order.
    fn reserve(&self) -> Duration {
        self.reserve_at(Instant::now())
    }

    fn reserve_at(&self, now: Instant) -> Duration {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (tokens, at) = *state;
        let tokens = (tokens + now.duration_since(at).as_secs_f64() * PACE_PER_SECOND).min(PACE_BURST) - 1.0;
        *state = (tokens, now);
        if tokens >= 0.0 { Duration::ZERO } else { Duration::from_secs_f64(-tokens / PACE_PER_SECOND) }
    }
}

impl Pacer {
    fn new() -> Self {
        Self::new_at(Instant::now())
    }

    fn new_at(now: Instant) -> Self {
        Self { state: Mutex::new((PACE_BURST, now)) }
    }
}

fn pacer() -> &'static Pacer {
    static PACER: OnceLock<Pacer> = OnceLock::new();
    PACER.get_or_init(Pacer::new)
}

/// Whether calls to `url` are paced: all but this computer's own sequencer.
pub fn paced(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    !matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1")
}

// ── The wallet's client ──

/// The `Retry-After` of the last 429, read off the HTTP response (jsonrpsee keeps only the
/// status). 0: none; otherwise the seconds plus one.
type RetryAfter = Arc<AtomicU64>;

fn retry_after_of(headers: &http::HeaderMap) -> Option<u64> {
    headers.get(http::header::RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()
}

/// The HTTP layer that notes a 429's `Retry-After`.
#[derive(Clone)]
pub struct NoteRetryAfter<S> {
    inner: S,
    slot: RetryAfter,
}

#[derive(Clone)]
pub struct NoteRetryAfterLayer(RetryAfter);

impl<S> tower::Layer<S> for NoteRetryAfterLayer {
    type Service = NoteRetryAfter<S>;
    fn layer(&self, inner: S) -> Self::Service {
        NoteRetryAfter { inner, slot: self.0.clone() }
    }
}

impl<S, Request, Body> tower::Service<Request> for NoteRetryAfter<S>
where
    S: tower::Service<Request, Response = http::Response<Body>>,
    S::Future: Send + 'static,
    S::Error: 'static,
    Body: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = std::pin::Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: Request) -> Self::Future {
        let response = self.inner.call(request);
        let slot = self.slot.clone();
        Box::pin(async move {
            let response = response.await?;
            if response.status() == http::StatusCode::TOO_MANY_REQUESTS {
                slot.store(retry_after_of(response.headers()).map_or(0, |seconds| seconds.saturating_add(1)), Ordering::Relaxed);
            }
            Ok(response)
        })
    }
}

type Inner = HttpClient<RpcLogger<RpcService<NoteRetryAfter<HttpBackend>>>>;

/// The client `names` gives the wallet: jsonrpsee's, paced and tried again on a 429. Cheap to
/// clone; clones share the pacer and the `Retry-After` note.
#[derive(Clone)]
pub struct Rpc {
    inner: Inner,
    retry_after: RetryAfter,
    paced: bool,
    backoff: Backoff,
    /// Optional local nonce override for one account (used by concurrent `names chunk put`
    /// batches so `WalletCore::send_pub_tx` signs consecutive nonces without waiting for blocks).
    nonce_override: Arc<Mutex<Option<(AccountId, Nonce)>>>,
    /// The most blocks one `getBlockRange` asks for: unbounded (the wallet's own batch) until
    /// the sequencer refuses a reply as too big, then halved each time (0.21.20).
    block_cap: Arc<AtomicU64>,
    /// Blocks asked for before they are needed (`read_ahead`), by their first and last.
    ahead: Arc<Mutex<BTreeMap<(u64, u64), BlocksAhead>>>,
    /// Set once the sequencer failed or refused a request made ahead: from then on this process
    /// asks for one piece after the other.
    ahead_over: Arc<AtomicBool>,
}

/// A `getBlockRange` under way; any error means it is simply asked again when needed.
type BlocksAhead = tokio::task::JoinHandle<Option<Vec<Block>>>;

impl Rpc {
    /// A client for the sequencer at `url`, sending `Authorization: Basic <basic_auth>` when
    /// given, as the wallet's own client does (`WalletCore::client_from_config`).
    pub fn new(url: &str, basic_auth: Option<String>) -> Result<Self> {
        let retry_after = RetryAfter::default();
        let mut builder = HttpClientBuilder::default();
        if let Some(basic_auth) = basic_auth {
            let mut headers = http::HeaderMap::new();
            headers.insert(http::header::AUTHORIZATION, format!("Basic {basic_auth}").parse().context("Invalid basic auth format")?);
            builder = builder.set_headers(headers);
        }
        let inner = builder
            .set_http_middleware(tower::ServiceBuilder::new().layer(NoteRetryAfterLayer(retry_after.clone())))
            .build(url)
            .context("Failed to create sequencer client")?;
        Ok(Self {
            inner,
            retry_after,
            paced: paced(url),
            backoff: Backoff::DEFAULT,
            nonce_override: Arc::new(Mutex::new(None)),
            block_cap: Arc::new(AtomicU64::new(u64::MAX)),
            ahead: Arc::default(),
            ahead_over: Arc::default(),
        })
    }

    /// Blocks `start..=end`, in as many requests as the sequencer's limit for one reply takes.
    async fn blocks(&self, start: u64, end: u64) -> Result<Vec<Block>, ClientError> {
        blocks_in_pieces(start, end, &self.block_cap, |from, to| RpcClient::get_block_range(self, from, to), too_big).await
    }

    /// Asks for the blocks `start..=end` now, `size` a request, as the wallet will ask for them
    /// one request after the other: a wallet days behind waits mostly for the line (0.26.15).
    /// Paced like every call; what was asked for before `start` is dropped. A reply too big is asked
    /// for again in halves, and the smaller size kept; nothing is asked for ahead any more once the
    /// sequencer said 429 or failed.
    pub fn read_ahead(&self, start: u64, end: u64, size: u64) {
        let size = size.max(1);
        if self.ahead_over.load(Ordering::Relaxed) {
            return;
        }
        let mut ahead = self.ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ahead.retain(|(from, _), _| *from >= start);
        let mut from = start;
        while from <= end {
            let to = end.min(from.saturating_add(size - 1));
            let rpc = self.clone();
            ahead.entry((from, to)).or_insert_with(|| tokio::spawn(async move { rpc.blocks(from, to).await.ok() }));
            from = to + 1;
        }
    }

    /// Sets or clears a local nonce override returned by `WalletSequencerClient::get_accounts_nonces`
    /// when queried for `account` alone.
    pub fn set_nonce_override(&self, value: Option<(AccountId, Nonce)>) {
        *self.nonce_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }

    /// Returns the currently active local nonce override, if any.
    pub fn nonce_override(&self) -> Option<(AccountId, Nonce)> {
        *self.nonce_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The client for the wallet whose config is at `config_path`, with `overrides` applied:
    /// the sequencer and credentials the wallet would have used.
    pub fn for_wallet(config_path: &std::path::Path, overrides: Option<&wallet::config::WalletConfigOverrides>) -> Result<Self> {
        let mut config = wallet::config::WalletConfig::from_path_or_initialize_default(config_path)
            .with_context(|| format!("Failed to deserialize wallet config at {}", config_path.display()))?;
        if let Some(overrides) = overrides {
            config.apply_overrides(overrides.clone());
        }
        Self::new(config.sequencer.sequencer_addr.as_str(), config.sequencer.basic_auth.map(|auth| auth.to_string()))
    }

    #[cfg(test)]
    fn with_backoff(mut self, backoff: Backoff) -> Self {
        self.backoff = backoff;
        self
    }

    /// Runs `attempt` until it is not refused for going too fast, at most [`RETRIES`] times
    /// more, pacing each try.
    ///
    /// This tries again sends too (`sendTransaction`): a 429 or a -32005 is the RPC proxy (or
    /// Cloudflare in front of it) turning the request away at the door, before it reaches the
    /// sequencer, so the transaction was never accepted and sending it again cannot send it
    /// twice. Nothing else is tried again: a timeout or a dropped connection may come after
    /// the sequencer took the transaction.
    async fn retried<T, F, Fut>(&self, mut attempt: F) -> Result<T, ClientError>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<T, ClientError>>,
    {
        let mut retry = 0;
        loop {
            if self.paced {
                let wait = pacer().reserve();
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
            }
            self.retry_after.store(0, Ordering::Relaxed);
            let error = match attempt().await {
                Err(error) if rate_limited(&error) => error,
                done => return done,
            };
            drop(error);
            self.ahead_over.store(true, Ordering::Relaxed);
            if retry == RETRIES {
                return Err(ClientError::Transport(Box::new(Busy)));
            }
            let retry_after = self.retry_after.load(Ordering::Relaxed).checked_sub(1);
            tokio::time::sleep(self.backoff.wait(retry, retry_after)).await;
            retry += 1;
        }
    }
}

/// Whether the RPC refused `error`'s call for going too fast: HTTP 429 (jsonrpsee keeps only
/// the status) or JSON-RPC error -32005.
pub fn rate_limited(error: &ClientError) -> bool {
    match error {
        ClientError::Call(object) => object.code() == RATE_LIMITED_CODE,
        ClientError::Transport(cause) => {
            matches!(
                cause.downcast_ref::<jsonrpsee::http_client::transport::Error>(),
                Some(jsonrpsee::http_client::transport::Error::Rejected { status_code: 429 })
            ) || cause.to_string().contains("`429`")
        }
        _ => false,
    }
}

/// The JSON-RPC error code a sequencer (jsonrpsee) answers with when its reply would pass its
/// size limit: `Response is too big`, data `Exceeded max limit of 10485760`.
pub const TOO_BIG_CODE: i32 = -32008;

/// Whether `error` is a reply refused for its size: by the sequencer (-32008), or by this
/// client's own limit.
pub fn too_big(error: &ClientError) -> bool {
    match error {
        ClientError::Call(object) => object.code() == TOO_BIG_CODE || object.message().contains("Response is too big"),
        other => {
            let text = other.to_string().to_ascii_lowercase();
            text.contains("too big") || text.contains("too large")
        }
    }
}

/// Reads blocks `start..=end` with `fetch`, at most `cap` blocks a call. A call refused as too
/// big (`is_too_big`) is made again with half as many blocks, down to one; the smaller size is
/// kept in `cap` for every later read. The blocks come back in order. One block refused alone
/// is an error.
pub async fn blocks_in_pieces<B, E, F, Fut>(
    start: u64,
    end: u64,
    cap: &AtomicU64,
    mut fetch: F,
    is_too_big: impl Fn(&E) -> bool,
) -> Result<Vec<B>, E>
where
    F: FnMut(u64, u64) -> Fut,
    Fut: Future<Output = Result<Vec<B>, E>>,
{
    let mut blocks = Vec::new();
    let mut from = start;
    while from <= end {
        let size = cap.load(Ordering::Relaxed).max(1);
        let to = end.min(from.saturating_add(size - 1));
        match fetch(from, to).await {
            Ok(piece) => blocks.extend(piece),
            Err(error) if to > from && is_too_big(&error) => {
                cap.fetch_min((to - from).div_ceil(2).max(1), Ordering::Relaxed);
                continue;
            }
            Err(error) => return Err(error),
        }
        if to == u64::MAX {
            break;
        }
        from = to + 1;
    }
    Ok(blocks)
}

/// Parameters already serialized, so a call can be sent again.
struct Raw(Option<Box<RawValue>>);

impl ToRpcParams for Raw {
    fn to_rpc_params(self) -> Result<Option<Box<RawValue>>, serde_json::Error> {
        Ok(self.0)
    }
}

impl ClientT for Rpc {
    fn notification<Params>(&self, method: &str, params: Params) -> impl Future<Output = Result<(), ClientError>> + Send
    where
        Params: ToRpcParams + Send,
    {
        async move {
            let params = params.to_rpc_params()?;
            self.retried(|| self.inner.notification(method, Raw(params.clone()))).await
        }
    }

    fn request<R, Params>(&self, method: &str, params: Params) -> impl Future<Output = Result<R, ClientError>> + Send
    where
        R: DeserializeOwned,
        Params: ToRpcParams + Send,
    {
        async move {
            let params = params.to_rpc_params()?;
            self.retried(|| self.inner.request(method, Raw(params.clone()))).await
        }
    }

    fn batch_request<'a, R>(&self, batch: BatchRequestBuilder<'a>) -> impl Future<Output = Result<BatchResponse<'a, R>, ClientError>> + Send
    where
        R: DeserializeOwned + std::fmt::Debug + 'a,
    {
        async move { self.retried(|| self.inner.batch_request(batch.clone())).await }
    }
}

/// The wallet's calls, each through [`ClientT`] above (`RpcClient` is implemented for any
/// `ClientT`), so every one is paced and tried again.
impl wallet::WalletSequencerClient for Rpc {
    type Error = ClientError;

    async fn send_transaction(&self, tx: LeeTransaction) -> Result<HashType, Self::Error> {
        use crate::module::{Note, note, too_late_to_send};
        if too_late_to_send() {
            return Err(ClientError::Custom("Basecamp was closed before this could be sent; nothing was sent".to_owned()));
        }
        let hash = tx.hash().to_string();
        note(&Note::Trying(&hash)).map_err(|error| ClientError::Custom(format!("cannot keep a note of this transaction ({error}); nothing was sent")))?;
        let sent = RpcClient::send_transaction(self, tx).await;
        match &sent {
            Ok(hash) => _ = note(&Note::Sent(&hash.to_string())),
            // The sequencer's own refusal. Any other error may be a lost answer: still `Trying`.
            Err(ClientError::Call(_)) => _ = note(&Note::NotSent),
            Err(_) => {}
        }
        sent
    }

    async fn get_block(&self, block_id: BlockId) -> Result<Option<Block>, Self::Error> {
        RpcClient::get_block(self, block_id).await
    }

    /// In pieces small enough for the sequencer's reply limit: a range it refuses as too big
    /// (`Response is too big`, 10 MiB on the v0.4.1 testnet, hit near block 13165 at the wallet's
    /// default 100 blocks) is asked again in halves, down to one block, and later reads keep the
    /// smaller size (0.21.20).
    async fn get_block_range(&self, start_block_id: BlockId, end_block_id: BlockId) -> Result<Vec<Block>, Self::Error> {
        let asked = self.ahead.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&(start_block_id, end_block_id));
        if let Some(asked) = asked {
            if let Ok(Some(blocks)) = asked.await {
                return Ok(blocks);
            }
            self.ahead_over.store(true, Ordering::Relaxed);
        }
        self.blocks(start_block_id, end_block_id).await
    }

    async fn get_last_block_id(&self) -> Result<BlockId, Self::Error> {
        RpcClient::get_last_block_id(self).await
    }

    async fn get_account_balance(&self, account_id: AccountId) -> Result<u128, Self::Error> {
        RpcClient::get_account_balance(self, account_id).await
    }

    async fn get_transaction(&self, tx_hash: HashType) -> Result<Option<(LeeTransaction, BlockId)>, Self::Error> {
        RpcClient::get_transaction(self, tx_hash).await
    }

    async fn get_accounts_nonces(&self, account_ids: Vec<AccountId>) -> Result<Vec<Nonce>, Self::Error> {
        if let Some((account, nonce)) = self.nonce_override() {
            if account_ids.len() == 1 && account_ids[0] == account {
                return Ok(vec![nonce]);
            }
        }
        RpcClient::get_accounts_nonces(self, account_ids).await
    }

    async fn get_account_view(&self, actor_state_selector: Actor) -> Result<Option<Account>, Self::Error> {
        // LEZ's wallet signs with the nonce it reads here (AccountManager), not get_accounts_nonces: the
        // concurrent upload's override must apply here too, or every piece gets the chain's current nonce.
        let mut view = RpcClient::get_account_view(self, actor_state_selector).await?;
        if let (Some((account, nonce)), Some(found)) = (self.nonce_override(), view.as_mut()) {
            if actor_state_selector.account_id == account {
                found.nonce = nonce;
            }
        }
        Ok(view)
    }

    async fn get_proofs_and_root(
        &self,
        commitments: Vec<Commitment>,
        message_positions: Vec<CommitmentPosition>,
    ) -> Result<(Vec<Option<MembershipProof>>, Vec<Option<MembershipProof>>, CommitmentSetDigest), Self::Error> {
        RpcClient::get_proofs_and_root(self, commitments, message_positions).await
    }

    async fn get_fee_state(&self) -> Result<sequencer_service_rpc::FeeStateQuote, Self::Error> {
        RpcClient::get_fee_state(self).await
    }

    async fn get_account(&self, account_id: AccountId) -> Result<Option<Account>, Self::Error> {
        RpcClient::get_account(self, account_id).await
    }

    async fn get_program_ids(&self) -> Result<std::collections::BTreeMap<String, ProgramId>, Self::Error> {
        RpcClient::get_program_ids(self).await
    }

    async fn get_publications(
        &self,
        from_position: CommitmentPosition,
        limit: PageLimit,
    ) -> Result<lee::PublicationsPage, Self::Error> {
        RpcClient::get_publications(self, from_position, limit).await
    }

    async fn get_zone_id(&self) -> Result<[u8; 32], Self::Error> {
        RpcClient::get_zone_id(self).await.map(|id| id.0)
    }

    async fn get_transaction_receipt(&self, tx_hash: HashType) -> Result<Option<TransactionReceipt>, Self::Error> {
        RpcClient::get_transaction_receipt(self, tx_hash).await
    }

    async fn get_recovery_binding(&self, address: AccountId) -> Result<Option<EncryptedNote>, Self::Error> {
        RpcClient::get_recovery_binding(self, address).await
    }
}

// ── Plain calls (ureq) ──

/// POSTs the JSON-RPC `body` to `url` and returns the answer's text, paced and tried again like
/// [`Rpc`]'s calls. `send` makes one try: the status, the `Retry-After` seconds, the text.
pub fn post_with<F>(url: &str, backoff: Backoff, mut send: F) -> Result<String>
where
    F: FnMut() -> Result<(u16, Option<u64>, String)>,
{
    let mut retry = 0;
    loop {
        if paced(url) {
            std::thread::sleep(pacer().reserve());
        }
        let (status, retry_after, text) = send()?;
        let refused = status == 429
            || serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|reply| reply["error"]["code"].as_i64() == Some(RATE_LIMITED_CODE.into()));
        if !refused {
            return Ok(text);
        }
        if retry == RETRIES {
            return Err(Busy.into());
        }
        std::thread::sleep(backoff.wait(retry, retry_after));
        retry += 1;
    }
}

/// POSTs the JSON-RPC `body` to the sequencer at `url` and returns the answer's text, however
/// the HTTP status reads (but a 429, tried again as above).
pub fn post(url: &str, body: &serde_json::Value) -> Result<String> {
    post_with(url, Backoff::DEFAULT, || {
        let mut response = ureq::post(url)
            .config()
            .http_status_as_error(false)
            .build()
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .with_context(|| format!("cannot reach the sequencer at {url}"))?;
        let status = response.status().as_u16();
        let retry_after = retry_after_of(response.headers());
        Ok((status, retry_after, response.body_mut().read_to_string().unwrap_or_default()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use anyhow::anyhow;

    const QUICK: Backoff = Backoff { first: Duration::from_millis(1), cap: Duration::from_millis(5) };

    struct FakeRpc {
        url: String,
        addr: std::net::SocketAddr,
        count: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl FakeRpc {
        fn count(&self) -> usize {
            self.count.load(Ordering::SeqCst)
        }
    }

    impl Drop for FakeRpc {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let _ = std::net::TcpStream::connect(self.addr);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// A fake sequencer on 127.0.0.1: answers each request with the next of `answers`
    /// (status, extra headers, body), repeating the last; counts the requests.
    /// Stopped and joined on drop so no server threads outlive the test.
    fn fake_rpc(answers: Vec<(u16, &'static str, &'static str)>) -> FakeRpc {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let url = format!("http://{addr}");
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(mut stream) = stream else { return };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                // One request per connection: read the head and the body it announces.
                let mut seen = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let n = stream.read(&mut buf).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    seen.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&seen);
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text[..end]
                            .lines()
                            .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        if seen.len() >= end + 4 + length {
                            break;
                        }
                    }
                }
                if seen.is_empty() && stopped.load(Ordering::SeqCst) {
                    return;
                }
                let at = counted.fetch_add(1, Ordering::SeqCst);
                let (status, headers, body) = answers[at.min(answers.len() - 1)];
                // Answer to the request's own id, as a sequencer does.
                let text = String::from_utf8_lossy(&seen);
                let request = text.split_once("\r\n\r\n").map_or("", |(_, body)| body);
                let id = serde_json::from_str::<serde_json::Value>(request).map_or(serde_json::Value::Null, |request| request["id"].clone());
                let body = body.replace("\"id\":0", &format!("\"id\":{id}"));
                let reason = if status == 200 { "OK" } else { "Too Many Requests" };
                let reply = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        FakeRpc { url, addr, count, stop, thread: Some(thread) }
    }

    const LIMITED: (u16, &str, &str) = (429, "Retry-After: 10\r\n", r#"{"jsonrpc":"2.0","id":0,"error":{"code":-32005,"message":"rate limited; slow down"}}"#);
    const TOO_BIG: (u16, &str, &str) = (200, "", r#"{"jsonrpc":"2.0","id":0,"error":{"code":-32008,"message":"Response is too big","data":"Exceeded max limit of 10485760"}}"#);
    const BLOCK_7: (u16, &str, &str) = (200, "", r#"{"jsonrpc":"2.0","id":0,"result":7}"#);

    /// 0.21.20: the v0.4.1 testnet refuses 100 blocks near 13165 ("Response is too big"): the
    /// range is read again in halves, in order, and the smaller size is kept.
    #[tokio::test]
    async fn a_range_refused_as_too_big_is_read_in_halves_and_the_size_kept() {
        let cap = AtomicU64::new(u64::MAX);
        let asked = Mutex::new(Vec::new());
        // Pretend the reply limit holds 7 blocks.
        let fetch = |from: u64, to: u64| {
            asked.lock().unwrap().push((from, to));
            async move { if to - from + 1 > 7 { Err("Response is too big") } else { Ok((from..=to).collect::<Vec<u64>>()) } }
        };
        let blocks = blocks_in_pieces(1, 100, &cap, fetch, |error: &&str| error.contains("too big")).await.unwrap();
        assert_eq!(blocks, (1..=100).collect::<Vec<u64>>(), "every block, once, in order");
        let size = cap.load(Ordering::Relaxed);
        assert!((1..=7).contains(&size), "{size}");
        assert_eq!(asked.lock().unwrap()[0], (1, 100), "the whole range is asked first");
        // A later read starts at the kept size: nothing refused.
        asked.lock().unwrap().clear();
        let more = blocks_in_pieces(101, 120, &cap, fetch, |error: &&str| error.contains("too big")).await.unwrap();
        assert_eq!(more, (101..=120).collect::<Vec<u64>>());
        assert!(asked.lock().unwrap().iter().all(|(from, to)| to - from + 1 <= 7));
        // One block too big alone, and any other error, is an error.
        let one = AtomicU64::new(u64::MAX);
        let never = |_: u64, _: u64| async { Err::<Vec<u64>, _>("Response is too big") };
        assert!(blocks_in_pieces(5, 8, &one, never, |error: &&str| error.contains("too big")).await.is_err());
        assert_eq!(one.load(Ordering::Relaxed), 1, "halved down to one block");
        let refused = |_: u64, _: u64| async { Err::<Vec<u64>, _>("connection refused") };
        assert!(blocks_in_pieces(5, 8, &AtomicU64::new(u64::MAX), refused, |error: &&str| error.contains("too big")).await.is_err());
        // An empty range asks nothing.
        assert!(blocks_in_pieces(9, 8, &AtomicU64::new(u64::MAX), never, |_: &&str| true).await.unwrap().is_empty());
    }

    /// The sequencer's own answer, as the v0.4.1 testnet gave it for blocks 13160-13259.
    #[tokio::test]
    async fn the_sequencers_too_big_answer_is_split_through_the_client() {
        const NO_BLOCKS: (u16, &str, &str) = (200, "", r#"{"jsonrpc":"2.0","id":0,"result":[]}"#);
        let server = fake_rpc(vec![TOO_BIG, NO_BLOCKS]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        let blocks = wallet::WalletSequencerClient::get_block_range(&rpc, 13160, 13259).await.unwrap();
        assert!(blocks.is_empty());
        assert_eq!(server.count(), 3, "refused once, then two halves");
        assert_eq!(rpc.block_cap.load(Ordering::Relaxed), 50);
    }

    #[tokio::test]
    async fn blocks_asked_for_ahead_are_not_asked_for_again() {
        const NO_BLOCKS: (u16, &str, &str) = (200, "", r#"{"jsonrpc":"2.0","id":0,"result":[]}"#);
        let server = fake_rpc(vec![NO_BLOCKS]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        rpc.read_ahead(1, 40, 20);
        rpc.read_ahead(1, 40, 20);
        for (from, to) in [(1, 20), (21, 40)] {
            wallet::WalletSequencerClient::get_block_range(&rpc, from, to).await.unwrap();
        }
        assert_eq!(server.count(), 2, "each piece once");
        wallet::WalletSequencerClient::get_block_range(&rpc, 1, 20).await.unwrap();
        assert_eq!(server.count(), 3, "what was given out is read anew");
    }

    #[tokio::test]
    async fn reading_ahead_goes_on_smaller_after_too_big_and_ends_after_a_429() {
        const NO_BLOCKS: (u16, &str, &str) = (200, "", r#"{"jsonrpc":"2.0","id":0,"result":[]}"#);
        for (refusal, cap, more) in [(TOO_BIG, 10, 4), (LIMITED, u64::MAX, 0)] {
            let server = fake_rpc(vec![refusal, NO_BLOCKS]);
            let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
            rpc.read_ahead(1, 20, 20);
            wallet::WalletSequencerClient::get_block_range(&rpc, 1, 20).await.unwrap();
            assert_eq!(rpc.block_cap.load(Ordering::Relaxed), cap);
            let before = server.count();
            rpc.read_ahead(21, 60, 20);
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(server.count() - before, more);
        }
    }

    #[tokio::test]
    async fn a_429_twice_then_an_answer_succeeds() {
        let server = fake_rpc(vec![LIMITED, LIMITED, BLOCK_7]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        let last = wallet::WalletSequencerClient::get_last_block_id(&rpc).await.unwrap();
        assert_eq!((last, server.count()), (7, 3));
    }

    #[tokio::test]
    async fn always_429_fails_plainly_after_the_cap() {
        let server = fake_rpc(vec![LIMITED]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        let error = wallet::WalletSequencerClient::get_last_block_id(&rpc).await.unwrap_err();
        assert_eq!(error.to_string(), BUSY);
        assert_eq!(server.count(), 1 + RETRIES as usize);
        // The last 429's Retry-After (10) was read off the HTTP answer; the waits held it to
        // QUICK's cap, or this test would take 40 s.
        assert_eq!(rpc.retry_after.load(Ordering::Relaxed), 10 + 1);
        // As the wallet and then `names` show it: the plain line on top, the step below.
        let shown = plain_when_busy(anyhow::Error::from(error).context("cannot sync the private accounts"));
        assert_eq!(shown.to_string(), BUSY);
        let full = format!("{shown:?}");
        assert!(full.starts_with(&format!("{BUSY}\n\nCaused by:")) && full.contains("cannot sync the private accounts"), "{full}");
    }

    #[test]
    fn a_message_that_already_says_busy_is_kept() {
        let said = format!("1 of 2 received. The claim stopped: {BUSY}. It and the rest still wait, nothing of them is lost: run `names receive` again");
        assert_eq!(plain_when_busy(anyhow!(said.clone())).to_string(), said);
        assert_eq!(plain_when_busy(anyhow!("cannot reach the sequencer")).to_string(), "cannot reach the sequencer");
    }

    #[test]
    fn the_pacer_lets_a_burst_of_8_through_then_4_a_second() {
        let now = Instant::now();
        let pacer = Pacer::new_at(now);
        for _ in 0..8 {
            assert_eq!(pacer.reserve_at(now), Duration::ZERO);
        }
        let (ninth, tenth) = (pacer.reserve_at(now), pacer.reserve_at(now));
        assert!(ninth > Duration::from_millis(240) && ninth <= Duration::from_millis(250), "{ninth:?}");
        assert!(tenth > Duration::from_millis(490) && tenth <= Duration::from_millis(500), "{tenth:?}");
    }

    #[tokio::test]
    async fn a_minus_32005_with_200_is_tried_again_and_other_errors_are_not() {
        let server = fake_rpc(vec![(200, "", r#"{"jsonrpc":"2.0","id":0,"error":{"code":-32005,"message":"rate limited; slow down"}}"#), BLOCK_7]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        assert_eq!(wallet::WalletSequencerClient::get_last_block_id(&rpc).await.unwrap(), 7);
        assert_eq!(server.count(), 2);

        let server = fake_rpc(vec![(500, "", "boom"), BLOCK_7]);
        let rpc = Rpc::new(&server.url, None).unwrap().with_backoff(QUICK);
        assert!(wallet::WalletSequencerClient::get_last_block_id(&rpc).await.is_err());
        assert_eq!(server.count(), 1, "a 500 is not tried again");
    }

    #[test]
    fn the_retry_after_is_noted() {
        let mut headers = http::HeaderMap::new();
        headers.insert(http::header::RETRY_AFTER, "10".parse().unwrap());
        assert_eq!(retry_after_of(&headers), Some(10));
        assert_eq!(retry_after_of(&http::HeaderMap::new()), None);
    }

    #[test]
    fn the_waits() {
        let default = Backoff::DEFAULT;
        let waits: Vec<u64> = (0..RETRIES).map(|retry| default.wait(retry, None).as_secs()).collect();
        assert_eq!(waits, [2, 4, 8, 10]);
        assert_eq!(default.wait(0, Some(3)), Duration::from_secs(3));
        assert_eq!(default.wait(0, Some(60)), Duration::from_secs(10), "Retry-After is held to 10 s");
    }

    #[test]
    fn plain_calls_are_tried_again_too() {
        let server = fake_rpc(vec![LIMITED, LIMITED, BLOCK_7]);
        let mut tries = 0;
        let text = post_with(&server.url, QUICK, || {
            tries += 1;
            let mut response = ureq::post(&server.url).config().http_status_as_error(false).build().send("{}")?;
            Ok((response.status().as_u16(), retry_after_of(response.headers()), response.body_mut().read_to_string()?))
        })
        .unwrap();
        assert!(text.contains("\"result\":7"));
        assert_eq!((tries, server.count()), (3, 3));

        let server = fake_rpc(vec![LIMITED]);
        let error = post_with(&server.url, QUICK, || {
            let mut response = ureq::post(&server.url).config().http_status_as_error(false).build().send("{}")?;
            Ok((response.status().as_u16(), retry_after_of(response.headers()), response.body_mut().read_to_string()?))
        })
        .unwrap_err();
        assert_eq!(format!("{error:#}"), BUSY);
        assert_eq!(server.count(), 1 + RETRIES as usize);
    }

    #[test]
    fn only_remote_sequencers_are_paced() {
        assert!(!paced("http://127.0.0.1:3040"));
        assert!(!paced("http://localhost:3040/"));
        assert!(!paced("http://[::1]:3040"));
        assert!(paced("https://lez.nameswallet.app/"));
        assert!(paced("https://127.0.0.1.example.com/"));
    }

    #[tokio::test]
    async fn nonce_override_answers_locally_for_its_account() {
        use wallet::WalletSequencerClient as _;
        // Unreachable port: if get_accounts_nonces hit the network it would fail.
        let rpc = Rpc::new("http://127.0.0.1:9", None).unwrap();
        let cloned = rpc.clone();
        let account = AccountId::new([0x42; 32]);
        rpc.set_nonce_override(Some((account, Nonce(7))));
        let got = wallet::WalletSequencerClient::get_accounts_nonces(&cloned, vec![account]).await.unwrap();
        assert_eq!(got, vec![Nonce(7)]);
        rpc.set_nonce_override(Some((account, Nonce(8))));
        let got = wallet::WalletSequencerClient::get_accounts_nonces(&cloned, vec![account]).await.unwrap();
        assert_eq!(got, vec![Nonce(8)]);
        rpc.set_nonce_override(None);
        assert_eq!(cloned.nonce_override(), None);
    }
}
