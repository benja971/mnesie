//! Interface HTTP du relais. Le protocole est décrit dans `README.md`.

use std::path::Path as FilePath;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Notify;
use tokio::time::{Instant, timeout_at};
use tower_http::services::ServeDir;

use crate::digest::Sha256Digest;
use crate::store::{Deposit, LAPTOP, Pairing, PendingMessage, Store};

/// En-tête de toute enveloppe : version du format, puis nonce de 12 octets,
/// puis texte chiffré et sceau AES-GCM de 16 octets.
const ENVELOPE_MAGIC: &[u8] = b"SCR1";
const ENVELOPE_MIN_BYTES: usize = 4 + 12 + 16;
const ENVELOPE_MAX_BYTES: usize = 2 * 1024 * 1024;

/// L'app ne charge et ne contacte que sa propre origine.
const APP_POLICY: &str = "default-src 'self'; img-src 'self' blob: data:; \
     object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

const PAGE_MAX: u32 = 100;
const WAIT_MAX_SECS: u64 = 50;

#[derive(Clone)]
struct Relay {
    store: Store,
    deposited: Arc<Notify>,
}

pub fn router(store: Store, app: Option<&FilePath>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{device}", put(pair).delete(revoke))
        .route("/v1/devices/{device}/messages/{message_id}", put(deposit))
        .route("/v1/messages", get(list_messages))
        .route("/v1/messages/{seq}", get(read_message).delete(acknowledge))
        .route("/v1/{*path}", any(async || ApiError::NotFound))
        .layer(DefaultBodyLimit::max(ENVELOPE_MAX_BYTES))
        .with_state(Relay {
            store,
            deposited: Arc::new(Notify::new()),
        });
    let router = match app {
        Some(directory) => api.fallback_service(ServeDir::new(directory)),
        None => api.fallback(async || ApiError::NotFound),
    };
    router.layer(from_fn(security_headers))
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
    NotFound,
    Invalid(&'static str),
    Conflict,
    MailboxFull,
    Internal(anyhow::Error),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::Forbidden => (StatusCode::FORBIDDEN, "forbidden"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::Invalid(code) => (StatusCode::BAD_REQUEST, code),
            Self::Conflict => (StatusCode::CONFLICT, "conflict"),
            Self::MailboxFull => (StatusCode::INSUFFICIENT_STORAGE, "mailbox_full"),
            Self::Internal(error) => {
                eprintln!("erreur interne : {error:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal")
            }
        };
        (status, Json(json!({ "error": code }))).into_response()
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

/// L'Appareil dont le jeton accompagne la requête.
struct Caller(String);

impl FromRequestParts<Relay> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, relay: &Relay) -> ApiResult<Self> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        let digest = Sha256Digest::of(token.as_bytes());
        let store = relay.store.clone();
        blocking(move || store.device_for_token(digest))
            .await?
            .map(Self)
            .ok_or(ApiError::Unauthorized)
    }
}

/// Le laptop, seul autorisé à gérer les Appareils.
struct Laptop;

impl FromRequestParts<Relay> for Laptop {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, relay: &Relay) -> ApiResult<Self> {
        let Caller(device) = Caller::from_request_parts(parts, relay).await?;
        if device == LAPTOP {
            Ok(Self)
        } else {
            Err(ApiError::Forbidden)
        }
    }
}

fn is_identifier(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

async fn health(State(relay): State<Relay>) -> ApiResult<&'static str> {
    blocking(move || relay.store.devices()).await?;
    Ok("ok")
}

async fn list_devices(_: Laptop, State(relay): State<Relay>) -> ApiResult<Response> {
    let devices = blocking(move || relay.store.devices()).await?;
    Ok(Json(json!({ "devices": devices })).into_response())
}

#[derive(Deserialize)]
struct PairRequest {
    token_sha256: String,
}

async fn pair(
    _: Laptop,
    State(relay): State<Relay>,
    Path(device): Path<String>,
    Json(request): Json<PairRequest>,
) -> ApiResult<StatusCode> {
    if !is_identifier(&device) {
        return Err(ApiError::Invalid("invalid_device"));
    }
    let token = Sha256Digest::from_hex(&request.token_sha256)
        .ok_or(ApiError::Invalid("invalid_token_sha256"))?;
    match blocking(move || relay.store.pair(&device, token)).await? {
        Pairing::Paired => Ok(StatusCode::CREATED),
        Pairing::AlreadyPaired => Ok(StatusCode::OK),
        Pairing::Conflict => Err(ApiError::Conflict),
    }
}

async fn revoke(
    _: Laptop,
    State(relay): State<Relay>,
    Path(device): Path<String>,
) -> ApiResult<StatusCode> {
    if device == LAPTOP {
        return Err(ApiError::Forbidden);
    }
    if blocking(move || relay.store.revoke(&device)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

async fn deposit(
    Caller(sender): Caller,
    State(relay): State<Relay>,
    Path((recipient, message_id)): Path<(String, String)>,
    envelope: Bytes,
) -> ApiResult<StatusCode> {
    // Les téléphones ne parlent qu'au laptop.
    if sender != LAPTOP && recipient != LAPTOP {
        return Err(ApiError::Forbidden);
    }
    if !is_identifier(&message_id) {
        return Err(ApiError::Invalid("invalid_message_id"));
    }
    if envelope.len() < ENVELOPE_MIN_BYTES || !envelope.starts_with(ENVELOPE_MAGIC) {
        return Err(ApiError::Invalid("not_an_envelope"));
    }
    let store = relay.store;
    match blocking(move || store.deposit(&sender, &recipient, &message_id, &envelope)).await? {
        Deposit::Stored => {
            relay.deposited.notify_waiters();
            Ok(StatusCode::CREATED)
        }
        Deposit::AlreadyReceived => Ok(StatusCode::OK),
        Deposit::Conflict => Err(ApiError::Conflict),
        Deposit::UnknownRecipient => Err(ApiError::NotFound),
        Deposit::MailboxFull => Err(ApiError::MailboxFull),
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
    Caller(device): Caller,
    State(relay): State<Relay>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Response> {
    let wait = Duration::from_secs(query.wait.min(WAIT_MAX_SECS));
    let deadline = Instant::now().checked_add(wait);
    let messages: Vec<PendingMessage> = loop {
        // Inscrit avant la lecture : un dépôt entre les deux réveille l'attente.
        let mut deposited = std::pin::pin!(relay.deposited.notified());
        deposited.as_mut().enable();
        let (store, device) = (relay.store.clone(), device.clone());
        let messages = blocking(move || store.pending(&device, query.after, PAGE_MAX)).await?;
        let Some(deadline) = deadline.filter(|_| messages.is_empty()) else {
            break messages;
        };
        if timeout_at(deadline, deposited).await.is_err() {
            break messages;
        }
    };
    Ok(Json(json!({ "messages": messages })).into_response())
}

async fn read_message(
    Caller(device): Caller,
    State(relay): State<Relay>,
    Path(seq): Path<u64>,
) -> ApiResult<Response> {
    let envelope = blocking(move || relay.store.envelope(&device, seq))
        .await?
        .ok_or(ApiError::NotFound)?;
    let headers = [
        (
            CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        ),
        (CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, envelope).into_response())
}

async fn acknowledge(
    Caller(device): Caller,
    State(relay): State<Relay>,
    Path(seq): Path<u64>,
) -> ApiResult<StatusCode> {
    if blocking(move || relay.store.acknowledge(&device, seq)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
