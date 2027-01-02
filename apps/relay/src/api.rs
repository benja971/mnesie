//! Interface HTTP du relais. Le protocole est décrit dans `README.md`.

use std::convert::Infallible;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path as FilePath, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::body::{Body, Bytes};
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRequest, FromRequestParts, Path, Query, Request, State,
};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE,
    HeaderName, REFERRER_POLICY, RETRY_AFTER, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::request::Parts;
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{Next, from_fn, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, timeout, timeout_at};
use tower_http::services::ServeDir;

use crate::digest::Sha256Digest;
use crate::limits::{Access, Limits, Origin, Slot};
use crate::store::{Account, Deposit, Identity, Inbox, LAPTOP, Pairing, Signup, Store};

/// En-tête de toute enveloppe : version du format, puis nonce de 12 octets,
/// puis texte chiffré et sceau AES-GCM de 16 octets.
const ENVELOPE_MAGIC: &[u8] = b"SCR1";
const ENVELOPE_MIN_BYTES: usize = 4 + 12 + 16;
const ENVELOPE_MAX_BYTES: usize = 2 * 1024 * 1024;

/// Une demande d'inscription ou d'appairage tient largement dedans.
const REQUEST_MAX_BYTES: usize = 4 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// 32 octets au hasard, en base64url sans remplissage.
const TOKEN_MIN_CHARS: usize = 43;

/// L'app ne charge et ne contacte que sa propre origine.
const APP_POLICY: &str = "default-src 'self'; img-src 'self' blob: data:; \
     object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

const PAGE_MAX: u32 = 100;
const WAIT_MAX_SECS: u64 = 50;

/// Un envoi plus lent rend sa place aux autres.
const UPLOAD_TIMEOUT: Duration = Duration::from_mins(2);
const CHUNK_BYTES: usize = 256 * 1024;
const CHUNK_TIMEOUT: Duration = Duration::from_secs(30);

/// Attentes réparties par Compte : un dépôt ne réveille pas tout le monde.
const BELLS: usize = 256;

/// Qui peut se servir du Relais.
pub enum Admission {
    /// Aucune inscription. Les Comptes déjà ouverts continuent.
    Closed,
    /// Inscription avec le code donné par l'hébergeur.
    Code(Sha256Digest),
    /// Inscription libre.
    Open,
    /// Seul le propriétaire est servi.
    Paused,
}

pub struct Service {
    pub admission: Admission,
    /// Page qui dit qui tient ce Relais et ce qu'il garde.
    pub information: Option<String>,
    /// Le Relais est derrière un proxy, qui ajoute l'adresse du client.
    pub is_proxied: bool,
}

#[derive(Clone)]
struct Relay {
    store: Store,
    service: Arc<Service>,
    limits: Arc<Limits>,
    bells: Arc<[Notify]>,
}

impl Relay {
    fn origin(&self, headers: &HeaderMap, extensions: &Extensions) -> Origin {
        // Le dernier élément vient du proxy, les autres viennent du client.
        let forwarded = self
            .service
            .is_proxied
            .then(|| headers.get_all("x-forwarded-for").iter().next_back())
            .flatten()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.rsplit(',').next())
            .and_then(|address| address.trim().parse::<IpAddr>().ok());
        let peer = || {
            extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |peer| peer.0.ip())
        };
        forwarded.unwrap_or_else(peer).into()
    }

    fn bell(&self, account: &str) -> Option<&Notify> {
        let mut hasher = DefaultHasher::new();
        account.hash(&mut hasher);
        let index = hasher
            .finish()
            .checked_rem(u64::try_from(self.bells.len()).ok()?)?;
        self.bells.get(usize::try_from(index).ok()?)
    }
}

pub fn router(store: Store, service: Service, app: Option<&FilePath>) -> Router {
    let relay = Relay {
        store,
        service: Arc::new(service),
        limits: Arc::new(Limits::new()),
        bells: std::iter::repeat_with(Notify::new).take(BELLS).collect(),
    };
    let small = || DefaultBodyLimit::max(REQUEST_MAX_BYTES);
    let api = Router::new()
        .route("/v1/account", get(read_account).delete(leave))
        .route("/v1/devices", get(list_devices))
        .route(
            "/v1/devices/{device}",
            put(pair).delete(revoke).layer(small()),
        )
        .route("/v1/devices/{device}/messages/{message_id}", put(deposit))
        .route("/v1/messages", get(list_messages))
        .route("/v1/messages/{seq}", get(read_message).delete(acknowledge))
        .route("/v1/accounts", post(sign_up).layer(small()));
    let open = Router::new()
        .route("/health", get(health))
        .route("/v1/relay", get(describe))
        .route("/v1/{*path}", any(async || ApiError::NotFound));
    let open = match app {
        Some(directory) => {
            let root = directory.to_path_buf();
            open.route("/sw.js", get(async move || read_worker(root).await))
                .fallback_service(ServeDir::new(directory))
        }
        None => open.fallback(async || ApiError::NotFound),
    };
    open.layer(from_fn_with_state(relay.clone(), limit_pages))
        .merge(api)
        .layer(DefaultBodyLimit::max(ENVELOPE_MAX_BYTES))
        .with_state(relay)
        .layer(from_fn(security_headers))
}

/// Calculé à chaque lecture : remplacer les fichiers de l'app suffit à la mettre à jour.
async fn read_worker(app: PathBuf) -> Result<Response, ApiError> {
    let worker = tokio::task::spawn_blocking(move || {
        let Some(worker) = read_if_present(&app.join("sw.js"))? else {
            return Ok(None);
        };
        mnesie_app_version::stamp(&worker, |path| {
            let name = match path.trim_start_matches('/') {
                "" => "index.html",
                name => name,
            };
            fs::read(app.join(name)).context("reading a file of the app")
        })
        .map(Some)
    })
    .await
    .context("reading the service worker")??
    .ok_or(ApiError::NotFound)?;
    Ok(([(CONTENT_TYPE, "text/javascript")], worker).into_response())
}

fn read_if_present(path: &FilePath) -> anyhow::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("reading the service worker"),
    }
}

async fn limit_pages(State(relay): State<Relay>, request: Request, next: Next) -> Response {
    let origin = relay.origin(request.headers(), request.extensions());
    if relay.limits.page(origin) {
        next.run(request).await
    } else {
        ApiError::TooManyRequests.into_response()
    }
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(APP_POLICY),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    // Les moteurs de recherche doivent trouver le site, pas l'app vide.
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex"),
    );
    // L'app gère sa copie hors ligne : un fichier périmé la bloquerait sur une
    // ancienne version.
    headers
        .entry(CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));
    response
}

enum ApiError {
    Unauthorized,
    Forbidden,
    SignupClosed,
    WrongCode,
    NotFound,
    Invalid(&'static str),
    Conflict,
    TooLarge,
    TooSlow,
    TooManyDevices,
    TooManyRequests,
    MailboxFull,
    RelayFull,
    Paused,
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::SignupClosed => (StatusCode::FORBIDDEN, "signup_closed"),
            Self::WrongCode => (StatusCode::FORBIDDEN, "wrong_code"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::Invalid(code) => (StatusCode::BAD_REQUEST, code),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::TooLarge => (StatusCode::PAYLOAD_TOO_LARGE, "too_large"),
            Self::TooSlow => (StatusCode::REQUEST_TIMEOUT, "too_slow"),
            Self::TooManyDevices => (StatusCode::FORBIDDEN, "too_many_devices"),
            Self::TooManyRequests => (StatusCode::TOO_MANY_REQUESTS, "too_many_requests"),
            Self::MailboxFull => (StatusCode::INSUFFICIENT_STORAGE, "mailbox_full"),
            Self::RelayFull => (StatusCode::INSUFFICIENT_STORAGE, "relay_full"),
            Self::Paused => (StatusCode::SERVICE_UNAVAILABLE, "paused"),
            Self::Internal(error) => {
                eprintln!("erreur interne : {error:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal")
            }
        };
        let mut response = (status, Json(json!({ "error": code }))).into_response();
        if status == StatusCode::TOO_MANY_REQUESTS {
            response
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from_static("15"));
        }
        response
    }
}

impl From<ApiError> for Response {
    fn from(error: ApiError) -> Self {
        error.into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        Self::Internal(error)
    }
}

type ApiResult<T> = Result<T, ApiError>;

/// `SQLite` bloque son fil : chaque accès sort de l'exécuteur asynchrone.
async fn blocking<T: Send + 'static>(
    query: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> ApiResult<T> {
    tokio::task::spawn_blocking(query)
        .await
        .map_err(|error| ApiError::Internal(error.into()))?
        .map_err(ApiError::Internal)
}

fn bearer(headers: &HeaderMap) -> ApiResult<&str> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(ApiError::Unauthorized)
}

/// L'Appareil dont le jeton accompagne la requête.
struct Caller {
    identity: Identity,
    /// Occupée par un invité jusqu'à la réponse.
    _slot: Option<Slot>,
}

impl FromRequestParts<Relay> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, relay: &Relay) -> ApiResult<Self> {
        let digest = Sha256Digest::of(bearer(&parts.headers)?.as_bytes());
        let origin = relay.origin(&parts.headers, &parts.extensions);
        if relay.limits.is_blocked(origin) {
            return Err(ApiError::TooManyRequests);
        }
        let store = relay.store.clone();
        let Some(identity) = blocking(move || store.identify(digest)).await? else {
            relay.limits.reject(origin);
            return Err(ApiError::Unauthorized);
        };
        if identity.is_owner() {
            return Ok(Self {
                identity,
                _slot: None,
            });
        }
        if matches!(relay.service.admission, Admission::Paused) {
            return Err(ApiError::Paused);
        }
        let access = if parts.method == Method::GET {
            Access::Read
        } else {
            Access::Write
        };
        let slot = relay
            .limits
            .request(&identity.account, access)
            .ok_or(ApiError::TooManyRequests)?;
        Ok(Self {
            identity,
            _slot: Some(slot),
        })
    }
}

/// Le laptop, seul autorisé à gérer les Appareils de son Compte.
struct Laptop(Caller);

impl Laptop {
    fn account(self) -> String {
        self.0.identity.account
    }
}

impl FromRequestParts<Relay> for Laptop {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, relay: &Relay) -> ApiResult<Self> {
        let caller = Caller::from_request_parts(parts, relay).await?;
        if caller.identity.device == LAPTOP {
            Ok(Self(caller))
        } else {
            Err(ApiError::Forbidden)
        }
    }
}

/// Une enveloppe reçue en entier, avec la place qu'elle occupe en mémoire.
struct Upload {
    caller: Caller,
    envelope: Bytes,
    _slot: Option<Slot>,
}

impl FromRequest<Relay> for Upload {
    type Rejection = ApiError;

    async fn from_request(request: Request, relay: &Relay) -> ApiResult<Self> {
        let (mut parts, body) = request.into_parts();
        let caller = Caller::from_request_parts(&mut parts, relay).await?;
        let slot = transfer_slot(relay, &caller.identity).await?;
        let request = Request::from_parts(parts, body);
        let envelope = timeout(UPLOAD_TIMEOUT, Bytes::from_request(request, relay))
            .await
            .map_err(|_| ApiError::TooSlow)?
            .map_err(|rejection| match rejection.into_response().status() {
                StatusCode::PAYLOAD_TOO_LARGE => ApiError::TooLarge,
                _ => ApiError::Invalid("incomplete_body"),
            })?;
        spend(relay, &caller.identity, envelope.len())?;
        Ok(Self {
            caller,
            envelope,
            _slot: slot,
        })
    }
}

/// Le corps JSON d'une petite demande, reçu en entier dans un délai court.
struct Brief<T>(T);

impl<T: DeserializeOwned> FromRequest<Relay> for Brief<T> {
    type Rejection = Response;

    async fn from_request(request: Request, relay: &Relay) -> Result<Self, Response> {
        timeout(REQUEST_TIMEOUT, Json::from_request(request, relay))
            .await
            .map_err(|_| ApiError::TooSlow.into_response())?
            .map(|Json(content)| Self(content))
            .map_err(IntoResponse::into_response)
    }
}

async fn transfer_slot(relay: &Relay, identity: &Identity) -> ApiResult<Option<Slot>> {
    if identity.is_owner() {
        return Ok(None);
    }
    relay
        .limits
        .transfer(&identity.account)
        .await
        .map(Some)
        .ok_or(ApiError::TooManyRequests)
}

fn spend(relay: &Relay, identity: &Identity, size: usize) -> ApiResult<()> {
    if identity.is_owner() || relay.limits.bytes(&identity.account, size) {
        Ok(())
    } else {
        Err(ApiError::TooManyRequests)
    }
}

fn is_identifier(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

async fn health(State(relay): State<Relay>) -> ApiResult<&'static str> {
    blocking(move || relay.store.check()).await?;
    Ok("ok")
}

/// Ce qu'un PC doit savoir avant de s'inscrire.
async fn describe(State(relay): State<Relay>) -> Response {
    let signup = match relay.service.admission {
        Admission::Closed | Admission::Paused => "closed",
        Admission::Code(_) => "code",
        Admission::Open => "open",
    };
    Json(json!({ "signup": signup, "information": relay.service.information })).into_response()
}

#[derive(Deserialize)]
struct SignupRequest {
    #[serde(default)]
    code: Option<String>,
}

async fn sign_up(State(relay): State<Relay>, request: Request) -> Result<Response, Response> {
    // Tout ce qui peut refuser la demande passe avant l'attente de son corps.
    let token = bearer(request.headers())?;
    if token.len() < TOKEN_MIN_CHARS {
        return Err(ApiError::Invalid("weak_token").into());
    }
    let token = Sha256Digest::of(token.as_bytes());
    let origin = relay.origin(request.headers(), request.extensions());
    if relay.limits.is_blocked(origin) {
        return Err(ApiError::TooManyRequests.into());
    }
    let expected = expected_code(&relay.service.admission)?;
    let place = relay
        .limits
        .signup_place()
        .ok_or(ApiError::TooManyRequests)?;
    let received = Brief::<SignupRequest>::from_request(request, &relay).await;
    drop(place);
    let Brief(content) = received.inspect_err(|refusal| {
        // Sans cela, une seule origine garderait toutes les places.
        if refusal.status() == StatusCode::REQUEST_TIMEOUT {
            relay.limits.reject(origin);
        }
    })?;
    if let Some(expected) = expected
        && Sha256Digest::of(content.code.unwrap_or_default().as_bytes()) != expected
    {
        relay.limits.reject(origin);
        return Err(ApiError::WrongCode.into());
    }
    if !relay.limits.signup(origin) {
        return Err(ApiError::TooManyRequests.into());
    }
    let (status, account) = match blocking(move || relay.store.sign_up(token)).await? {
        Signup::Created(account) => (StatusCode::CREATED, account),
        Signup::AlreadyKnown(account) => (StatusCode::OK, account),
        Signup::Full => return Err(ApiError::RelayFull.into()),
    };
    Ok((status, Json(json!({ "account": account }))).into_response())
}

/// Le code à donner pour s'inscrire, s'il en faut un.
const fn expected_code(admission: &Admission) -> ApiResult<Option<Sha256Digest>> {
    match admission {
        Admission::Closed | Admission::Paused => Err(ApiError::SignupClosed),
        Admission::Code(expected) => Ok(Some(*expected)),
        Admission::Open => Ok(None),
    }
}

async fn read_account(laptop: Laptop, State(relay): State<Relay>) -> ApiResult<Json<Account>> {
    let account = laptop.account();
    blocking(move || relay.store.account(&account))
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

async fn leave(laptop: Laptop, State(relay): State<Relay>) -> ApiResult<StatusCode> {
    let account = laptop.account();
    if blocking(move || relay.store.erase(&account)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

async fn list_devices(laptop: Laptop, State(relay): State<Relay>) -> ApiResult<Response> {
    let account = laptop.account();
    let devices = blocking(move || relay.store.devices(&account)).await?;
    Ok(Json(json!({ "devices": devices })).into_response())
}

#[derive(Deserialize)]
struct PairRequest {
    token_sha256: String,
}

async fn pair(
    laptop: Laptop,
    State(relay): State<Relay>,
    Path(device): Path<String>,
    Brief(request): Brief<PairRequest>,
) -> ApiResult<StatusCode> {
    if !is_identifier(&device) {
        return Err(ApiError::Invalid("invalid_device"));
    }
    let token = Sha256Digest::from_hex(&request.token_sha256)
        .ok_or(ApiError::Invalid("invalid_token_sha256"))?;
    let account = laptop.account();
    match blocking(move || relay.store.pair(&account, &device, token)).await? {
        Pairing::Paired => Ok(StatusCode::CREATED),
        Pairing::AlreadyPaired => Ok(StatusCode::OK),
        Pairing::Conflict => Err(ApiError::Conflict),
        Pairing::TooManyDevices => Err(ApiError::TooManyDevices),
    }
}

async fn revoke(
    laptop: Laptop,
    State(relay): State<Relay>,
    Path(device): Path<String>,
) -> ApiResult<StatusCode> {
    if device == LAPTOP {
        return Err(ApiError::Forbidden);
    }
    let account = laptop.account();
    if blocking(move || relay.store.revoke(&account, &device)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

async fn deposit(
    State(relay): State<Relay>,
    Path((recipient, message_id)): Path<(String, String)>,
    upload: Upload,
) -> ApiResult<StatusCode> {
    let sender = upload.caller.identity.clone();
    let envelope = upload.envelope.clone();
    // Les téléphones ne parlent qu'au laptop.
    if sender.device != LAPTOP && recipient != LAPTOP {
        return Err(ApiError::Forbidden);
    }
    if !is_identifier(&message_id) {
        return Err(ApiError::Invalid("invalid_message_id"));
    }
    if envelope.len() < ENVELOPE_MIN_BYTES || !envelope.starts_with(ENVELOPE_MAGIC) {
        return Err(ApiError::Invalid("not_an_envelope"));
    }
    let (store, author) = (relay.store.clone(), sender.clone());
    match blocking(move || store.deposit(&author, &recipient, &message_id, &envelope)).await? {
        Deposit::Stored => {
            if let Some(bell) = relay.bell(&sender.account) {
                bell.notify_waiters();
            }
            Ok(StatusCode::CREATED)
        }
        Deposit::AlreadyReceived => Ok(StatusCode::OK),
        Deposit::Conflict => Err(ApiError::Conflict),
        Deposit::UnknownRecipient => Err(ApiError::NotFound),
        Deposit::MailboxFull => Err(ApiError::MailboxFull),
        Deposit::RelayFull => Err(ApiError::RelayFull),
    }
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    after: u64,
    #[serde(default)]
    wait: u64,
}

async fn list_messages(
    caller: Caller,
    State(relay): State<Relay>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Json<Inbox>> {
    let bell = relay
        .bell(&caller.identity.account)
        .ok_or(ApiError::NotFound)?;
    let wait = Duration::from_secs(query.wait.min(WAIT_MAX_SECS));
    let deadline = Instant::now().checked_add(wait);
    loop {
        // Inscrit avant la lecture : un dépôt entre les deux réveille l'attente.
        let mut deposited = std::pin::pin!(bell.notified());
        deposited.as_mut().enable();
        let (store, device) = (relay.store.clone(), caller.identity.clone());
        let inbox = blocking(move || store.inbox(&device, query.after, PAGE_MAX)).await?;
        let Some(deadline) = deadline.filter(|_| inbox.messages.is_empty()) else {
            return Ok(Json(inbox));
        };
        if timeout_at(deadline, deposited).await.is_err() {
            return Ok(Json(inbox));
        }
    }
}

async fn read_message(
    caller: Caller,
    State(relay): State<Relay>,
    Path(seq): Path<u64>,
) -> ApiResult<Response> {
    let slot = transfer_slot(&relay, &caller.identity).await?;
    let (store, device) = (relay.store.clone(), caller.identity.clone());
    let envelope = blocking(move || store.envelope(&device, seq))
        .await?
        .ok_or(ApiError::NotFound)?;
    spend(&relay, &caller.identity, envelope.len())?;
    let headers = [
        (
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        ),
        (CONTENT_LENGTH, HeaderValue::from(envelope.len())),
        (CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, send_slowly(envelope.into(), slot)).into_response())
}

/// Envoie une enveloppe par morceaux. Un lecteur qui n'avance plus est coupé :
/// il garderait sinon l'enveloppe en mémoire, et la place d'un autre.
fn send_slowly(mut envelope: Bytes, slot: Option<Slot>) -> Body {
    let (sender, receiver) = mpsc::channel::<Bytes>(1);
    tokio::spawn(async move {
        let _slot = slot;
        while !envelope.is_empty() {
            let chunk = envelope.split_to(envelope.len().min(CHUNK_BYTES));
            if !matches!(timeout(CHUNK_TIMEOUT, sender.send(chunk)).await, Ok(Ok(()))) {
                return;
            }
        }
    });
    Body::from_stream(futures_util::stream::unfold(
        receiver,
        async |mut receiver| {
            let chunk = receiver.recv().await?;
            Some((Ok::<_, Infallible>(chunk), receiver))
        },
    ))
}

async fn acknowledge(
    caller: Caller,
    State(relay): State<Relay>,
    Path(seq): Path<u64>,
) -> ApiResult<StatusCode> {
    let device = caller.identity.clone();
    if blocking(move || relay.store.acknowledge(&device, seq)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
