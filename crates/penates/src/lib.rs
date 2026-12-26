#![warn(clippy::all, clippy::pedantic, clippy::nursery)]
#![allow(clippy::missing_errors_doc)]
//! Penates glue for Diarium: Atrium sign-in on the web frontend, sessions and the `user`
//! table, app tokens that follow the Atrium credential epoch, stored in the same SQLite
//! file as `RustiCal`'s data.

pub mod agenda;
mod app_tokens;
pub mod contacts;
mod mcp;
mod pages;

use std::cell::Cell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::extract::{Query, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use http::header::{
    AUTHORIZATION, CONTENT_SECURITY_POLICY, COOKIE, HeaderMap, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS,
};
use http::{HeaderValue, Method, StatusCode};
use penates_core::auth::{Sessions, User, local_path, redirect};
use penates_core::db::Db;
use penates_core::http::{
    ClientIp, HttpConfig, client_ip, csp_with_form_targets, harden_with, is_page_load,
    normalize_origin, same_origin,
};
use penates_core::mcp::McpServer;
use penates_core::tokens::Limiter;
use penates_ui::Prefs;
use rustical_store::auth::{AuthenticationProvider, Principal, PrincipalType};
use serde::Deserialize;

pub use app_tokens::TokenAuth;
pub use penates_core::auth::{AtriumConfig, ServiceLink};

use app_tokens::{Outcome, REQUEST, RequestCtx};

pub const SERVICE: &str = "diarium";

/// Links the web pages need, set on every request behind [`Penates::wrap`].
#[derive(Debug, Clone)]
pub struct Links {
    /// Atrium's base URL.
    pub account_url: String,
    /// The services the signed-in user may open, empty without one.
    pub services: Arc<[ServiceLink]>,
}
/// Path of the MCP endpoint; its resource is `<public_origin>/mcp`.
const MCP_PATH: &str = "/mcp";
const MCP_METADATA_PATH: &str = "/.well-known/oauth-protected-resource/mcp";

const USER_SCHEMA: &str = "
CREATE TABLE user (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL
);
";

/// Penates migrations, applied with `PRAGMA user_version` next to sqlx's own table.
pub const MIGRATIONS: &[&str] = &[
    penates_core::auth::SCHEMA,
    USER_SCHEMA,
    app_tokens::APP_TOKEN_SCHEMA,
    penates_core::auth::SCHEMA_SLIDING,
    penates_core::tokens::DEVICE_SCHEMA,
    mcp::LOOK_SCHEMA,
    mcp::CONTACTS_SCHEMA,
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageConfig {
    /// Folder holding the SQLite file.
    pub hot: PathBuf,
}

/// `[nuntium]`: the mail service, which sends and receives invitations. Without it the
/// invitation tools are off.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NuntiumConfig {
    /// The uid it runs as; its socket is in `atrium.socket_dir`.
    pub uid: u32,
    /// Other addresses the household organizes events under, besides its mailboxes.
    #[serde(default)]
    pub household_addresses: Vec<String>,
}

/// The time zone this machine is set to: the household's.
#[must_use]
pub fn host_timezone() -> Option<chrono_tz::Tz> {
    let zone = iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| name.parse().ok());
    if zone.is_none() {
        tracing::warn!("this machine names no time zone: times need their offset");
    }
    zone
}

/// Filesystem path of a `data_store.sqlite.db_url`, `None` for an in-memory database.
#[must_use]
pub fn sqlite_path(db_url: &str) -> Option<PathBuf> {
    let path = db_url
        .strip_prefix("sqlite://")
        .or_else(|| db_url.strip_prefix("sqlite:"))
        .unwrap_or(db_url);
    let path = path.split_once('?').map_or(path, |(p, _)| p);
    (!path.is_empty() && !path.contains(":memory:")).then(|| PathBuf::from(path))
}

/// The SQLite file of a Penates install: `db_url`, which must sit directly in `storage.hot`.
pub fn penates_db_path(db_url: &str, storage: Option<&StorageConfig>) -> Result<PathBuf, String> {
    let storage = storage.ok_or("[atrium] needs [storage] hot")?;
    let path = sqlite_path(db_url).ok_or("[atrium] needs a file for data_store.sqlite.db_url")?;
    if path.parent() != Some(storage.hot.as_path()) {
        return Err(format!(
            "data_store.sqlite.db_url {} must be in storage.hot {}",
            path.display(),
            storage.hot.display()
        ));
    }
    Ok(path)
}

/// Opens the shared SQLite file with Penates' migrations. Run after sqlx's.
pub fn open_db(path: &Path) -> penates_core::Result<Db> {
    Db::open(path, MIGRATIONS)
}

/// Diarium's Atrium sessions, the one place that sets their dependents (app tokens).
#[must_use]
pub fn sessions(db: Db, atrium: &AtriumConfig) -> Sessions {
    penates_core::tokens::sessions(SERVICE, db, atrium)
}

/// Atrium sign-in around `RustiCal`'s router.
pub struct Penates<AP: AuthenticationProvider> {
    sessions: Arc<Sessions>,
    db: Db,
    auth_provider: Arc<AP>,
    token_auth: Arc<TokenAuth<AP>>,
    limiter: Limiter,
    atrium_url: String,
    public_origin: String,
    origin: HeaderValue,
    known_users: Mutex<Vec<i64>>,
    socket_dir: PathBuf,
    nuntium_uid: Option<u32>,
    timezone: Option<chrono_tz::Tz>,
    /// Lowercase.
    household_addresses: Vec<String>,
}

impl<AP: AuthenticationProvider> std::fmt::Debug for Penates<AP> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Penates")
            .field("public_origin", &self.public_origin)
            .finish_non_exhaustive()
    }
}

impl<AP: AuthenticationProvider> Penates<AP> {
    pub fn new(
        db: Db,
        atrium: AtriumConfig,
        auth_provider: Arc<AP>,
        public_origin: &str,
    ) -> std::io::Result<Self> {
        let public_origin = normalize_origin(public_origin)?;
        let origin = HeaderValue::from_str(&public_origin).map_err(std::io::Error::other)?;
        let sessions = Arc::new(sessions(db.clone(), &atrium));
        let token_auth = Arc::new(TokenAuth::new(
            Arc::clone(&auth_provider),
            Arc::clone(&sessions),
            db.clone(),
        ));
        Ok(Self {
            atrium_url: atrium.url,
            socket_dir: atrium.socket_dir,
            nuntium_uid: None,
            timezone: None,
            household_addresses: Vec::new(),
            sessions,
            db,
            auth_provider,
            token_auth,
            limiter: Limiter::default(),
            public_origin,
            origin,
            known_users: Mutex::new(Vec::new()),
        })
    }

    /// Turns the invitation tools on.
    #[must_use]
    pub fn with_nuntium(mut self, nuntium: Option<NuntiumConfig>) -> Self {
        if let Some(nuntium) = nuntium {
            self.nuntium_uid = Some(nuntium.uid);
            self.household_addresses = nuntium
                .household_addresses
                .iter()
                .map(|a| a.trim().to_ascii_lowercase())
                .collect();
        }
        self
    }

    /// The household's time zone, for calendars without their own and times that name none.
    #[must_use]
    pub const fn with_timezone(mut self, timezone: Option<chrono_tz::Tz>) -> Self {
        self.timezone = timezone;
        self
    }

    #[must_use]
    pub const fn sessions(&self) -> &Arc<Sessions> {
        &self.sessions
    }

    /// The principal store to hand to `RustiCal`: app tokens are Penates device tokens.
    #[must_use]
    pub fn auth_provider(&self) -> Arc<TokenAuth<AP>> {
        Arc::clone(&self.token_auth)
    }

    /// `/auth/*` and `mcp` (with core's hardening) in front of `app`, whose frontend and
    /// DAV routes see the Atrium user as their `Principal`. `mcp` does its own bearer auth.
    pub fn wrap(self: &Arc<Self>, app: Router, mcp: Option<McpServer>) -> std::io::Result<Router> {
        let http = HttpConfig {
            port: 0,
            public_origin: self.public_origin.clone(),
            ..HttpConfig::default()
        };
        let mut core = self.sessions.router();
        if let Some(mcp) = mcp {
            core = core.merge(mcp.router());
        }
        let auth = harden_with(core, &http, &[&self.atrium_url])?;
        Ok(Router::new()
            .route("/frontend/login", get(login_page))
            .route("/frontend/logout", post(logout::<AP>))
            .with_state(Arc::clone(self))
            .merge(auth)
            .fallback_service(app)
            .layer(middleware::from_fn_with_state(
                Arc::clone(self),
                authenticate::<AP>,
            ))
            .layer(middleware::map_response_with_state(
                Arc::new(PageHeaders::new(&self.atrium_url, &self.public_origin)?),
                page_headers,
            )))
    }

    /// The principal of an Atrium user, created on their first request.
    async fn principal(&self, user: &User) -> Result<Principal, PrincipalError> {
        let provider = &self.auth_provider;
        let existing = provider
            .get_principal(&user.name)
            .await
            .map_err(PrincipalError::internal)?;
        let principal = if let Some(p) = existing {
            p
        } else {
            let new = Principal {
                id: user.name.clone(),
                displayname: Some(user.display_name.clone()),
                principal_type: PrincipalType::Individual,
                password: None,
                memberships: Vec::new(),
            };
            match provider.insert_principal(new, false).await {
                Ok(()) | Err(rustical_store::Error::AlreadyExists) => {}
                Err(e) => return Err(PrincipalError::internal(e)),
            }
            provider
                .get_principal(&user.name)
                .await
                .map_err(PrincipalError::internal)?
                .ok_or_else(|| PrincipalError::internal("principal vanished"))?
        };
        if principal.principal_type != PrincipalType::Individual {
            tracing::warn!(user = user.id, name = %user.name, "atrium user matches a non-individual principal");
            return Err(PrincipalError::Conflict);
        }
        self.record_user(user).await?;
        Ok(principal)
    }

    /// The members who have used Diarium.
    async fn users(&self) -> penates_core::Result<Vec<(i64, String)>> {
        self.db
            .read(|c| -> penates_core::Result<Vec<(i64, String)>> {
                let mut query = c.prepare_cached("SELECT id, name FROM user ORDER BY id")?;
                let users = query.query_map((), |row| Ok((row.get(0)?, row.get(1)?)))?;
                Ok(users.collect::<Result<_, _>>()?)
            })
            .await
    }

    async fn record_user(&self, user: &User) -> Result<(), PrincipalError> {
        let known = |list: &Mutex<Vec<i64>>| {
            list.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .contains(&user.id)
        };
        if known(&self.known_users) {
            return Ok(());
        }
        let (id, name, display) = (user.id, user.name.clone(), user.display_name.clone());
        self.db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(c.prepare_cached(
                    "INSERT INTO user (id, name, display_name) VALUES (?1, ?2, ?3)
                     ON CONFLICT (id) DO UPDATE SET name = excluded.name,
                         display_name = excluded.display_name
                     WHERE (name, display_name) IS NOT (excluded.name, excluded.display_name)",
                )?
                .execute((id, name, display))?)
            })
            .await
            .map_err(|e| {
                tracing::error!(error = %e, user = id, "cannot record the signed-in user");
                PrincipalError::Conflict
            })?;
        remember(&self.known_users, id);
        Ok(())
    }
}

/// Why an Atrium user has no principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrincipalError {
    Internal,
    /// The name belongs to a non-individual principal or another user.
    Conflict,
}

impl PrincipalError {
    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::error!(error = %e, "principal lookup failed");
        Self::Internal
    }
}

impl IntoResponse for PrincipalError {
    fn into_response(self) -> Response {
        match self {
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Self::Conflict => (StatusCode::FORBIDDEN, "account conflict").into_response(),
        }
    }
}

fn remember(list: &Mutex<Vec<i64>>, id: i64) {
    let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
    if !list.contains(&id) {
        list.push(id);
    }
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "principal lookup failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Pages a browser opens with the Atrium session: the frontend and the Nextcloud login form.
/// Headers of the frontend and DAV answers, with core's policy. The rest of core's
/// hardening does not fit DAV.
struct PageHeaders {
    csp: HeaderValue,
    https: bool,
}

impl PageHeaders {
    fn new(atrium_url: &str, public_origin: &str) -> std::io::Result<Self> {
        let csp = csp_with_form_targets(&[atrium_url.trim_end_matches('/')]);
        Ok(Self {
            csp: HeaderValue::from_str(&csp).map_err(std::io::Error::other)?,
            https: public_origin.starts_with("https://"),
        })
    }
}

async fn page_headers(State(headers): State<Arc<PageHeaders>>, mut res: Response) -> Response {
    let out = res.headers_mut();
    out.entry(CONTENT_SECURITY_POLICY)
        .or_insert_with(|| headers.csp.clone());
    out.entry(X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    out.entry(REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("same-origin"));
    if headers.https {
        out.entry(STRICT_TRANSPORT_SECURITY)
            .or_insert(HeaderValue::from_static("max-age=63072000"));
    }
    res
}

fn is_browser_path(path: &str) -> bool {
    path == "/frontend"
        || path.starts_with("/frontend/")
        || path.starts_with("/index.php/login/v2/flow/")
}

#[allow(clippy::too_many_lines)]
async fn authenticate<AP: AuthenticationProvider>(
    State(p): State<Arc<Penates<AP>>>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    if path.starts_with("/auth/")
        || path == "/healthz"
        || path == MCP_PATH
        || path == MCP_METADATA_PATH
    {
        return next.run(req).await;
    }
    let browser = is_browser_path(path);
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if browser {
        if !safe && !same_origin(req.headers(), &p.origin) {
            return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
        }
        req.headers_mut().remove(AUTHORIZATION);
    } else if !matches!(req.method().as_str(), "PROPFIND" | "REPORT")
        && !safe
        && !same_origin(req.headers(), &p.origin)
    {
        // DAV clients use app tokens. A session is for our own pages: a page of a sibling
        // site must not write with it.
        req.headers_mut().remove(COOKIE);
    }
    let mut services: Arc<[ServiceLink]> = Arc::from([]);
    let principal = match p.sessions.authenticate(req.headers()).await {
        Ok(Some(user)) => match p.principal(&user).await {
            Ok(principal) => {
                services = p.sessions.services(&user);
                if browser {
                    req.extensions_mut().insert(user);
                }
                Some(principal)
            }
            Err(PrincipalError::Conflict) if browser => {
                let lang = p.sessions.lang(&user);
                let prefs = Prefs::signed_in(req.headers(), lang.as_deref());
                return pages::name_taken(prefs, &user.name, &p.atrium_url);
            }
            Err(e) => return e.into_response(),
        },
        Ok(None) => None,
        Err(penates_core::Error::AtriumUnavailable(e)) => {
            tracing::warn!(error = %e, "atrium unavailable");
            if browser {
                return pages::unavailable(req.headers());
            }
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "sign-in service unavailable",
            )
                .into_response();
        }
        Err(e) => return internal(e),
    };
    let signed_in = principal.is_some();
    // Sign in again while a page loads, not in the middle of using it.
    if signed_in && browser && req.method() == Method::GET && is_page_load(req.headers()) {
        match p.sessions.renewal_due(req.headers()).await {
            Ok(false) => {}
            Ok(true) => {
                let ip = ClientIp(client_ip(req.extensions(), req.headers()));
                let next = req.uri().path_and_query().map_or("/", |pq| pq.as_str());
                return p
                    .sessions
                    .start_sign_in(req.headers(), Some(ip), next)
                    .unwrap_or_else(internal);
            }
            Err(e) => return internal(e),
        }
    }
    let session = if signed_in {
        p.sessions.session_hash(req.headers())
    } else {
        None
    };
    let ip = req
        .headers()
        .contains_key(AUTHORIZATION)
        .then(|| client_ip(req.extensions(), req.headers()));
    if ip.is_some_and(|ip| p.limiter.blocked(ip)) {
        return (StatusCode::TOO_MANY_REQUESTS, "too many failed sign-ins").into_response();
    }
    let next_path = if browser && !signed_in {
        Some(if safe {
            req.uri()
                .path_and_query()
                .map_or_else(|| "/frontend/user".to_owned(), |pq| pq.as_str().to_owned())
        } else {
            "/frontend/user".to_owned()
        })
    } else {
        None
    };
    if browser {
        req.extensions_mut().insert(Links {
            account_url: p.atrium_url.clone(),
            services,
        });
    }
    if let Some(principal) = principal {
        req.extensions_mut().insert(principal);
    }
    let ctx = RequestCtx {
        session,
        outcome: Cell::new(Outcome::None),
    };
    let (res, outcome) = REQUEST
        .scope(ctx, async move {
            let res = next.run(req).await;
            (res, REQUEST.with(|r| r.outcome.get()))
        })
        .await;
    match outcome {
        Outcome::Invalid => {
            if let Some(ip) = ip {
                p.limiter.fail(ip);
            }
        }
        Outcome::Unavailable if res.status() == StatusCode::UNAUTHORIZED => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "sign-in service unavailable",
            )
                .into_response();
        }
        _ => {}
    }
    match next_path {
        Some(next) if res.status() == StatusCode::UNAUTHORIZED => login_redirect(&next),
        _ => res,
    }
}

fn login_redirect(next: &str) -> Response {
    let next = local_path(next);
    let mut location = String::with_capacity(20 + next.len() * 3);
    location.push_str("/auth/login?next=");
    for b in next.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            location.push(char::from(b));
        } else {
            let _ = write!(location, "%{b:02X}");
        }
    }
    redirect(&location, &[])
}

#[derive(Debug, Deserialize)]
struct LoginQuery {
    redirect_uri: Option<String>,
}

async fn login_page(Query(q): Query<LoginQuery>) -> Response {
    login_redirect(q.redirect_uri.as_deref().unwrap_or("/frontend/user"))
}

/// Ends the session here and everywhere through Atrium.
async fn logout<AP: AuthenticationProvider>(
    State(p): State<Arc<Penates<AP>>>,
    headers: HeaderMap,
) -> Response {
    match p.sessions.sign_out(&headers).await {
        Ok(clear) => redirect(&format!("{}/signout", p.atrium_url), &[clear]),
        Err(e) => internal(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_paths() {
        assert_eq!(sqlite_path("/a/b.db"), Some(PathBuf::from("/a/b.db")));
        assert_eq!(
            sqlite_path("sqlite:///a/b.db?mode=rwc"),
            Some(PathBuf::from("/a/b.db"))
        );
        assert_eq!(sqlite_path(":memory:"), None);
        assert_eq!(sqlite_path("sqlite::memory:"), None);
    }

    #[test]
    fn db_must_sit_in_hot() {
        let storage = StorageConfig {
            hot: PathBuf::from("/srv/diarium"),
        };
        assert!(penates_db_path("/srv/diarium/rustical.sqlite3", Some(&storage)).is_ok());
        assert!(penates_db_path("/srv/other/rustical.sqlite3", Some(&storage)).is_err());
        assert!(penates_db_path("/srv/diarium/rustical.sqlite3", None).is_err());
    }

    #[test]
    fn login_redirect_encodes_next() {
        let res = login_redirect("/frontend/user?a=b c");
        assert_eq!(
            res.headers()[http::header::LOCATION],
            "/auth/login?next=/frontend/user%3Fa%3Db%20c"
        );
        let res = login_redirect("//evil.example");
        assert_eq!(res.headers()[http::header::LOCATION], "/auth/login?next=/");
    }
}
