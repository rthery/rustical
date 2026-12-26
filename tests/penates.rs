use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use http::{Method, StatusCode, header};
use penates_core::auth::{
    AtriumConfig, AtriumRequest, Grant, Push, Reply, Role, ServiceLink, User, UserState,
    bind_socket, call, read_message, socket_path, write_message,
};
use rustical::app::make_app;
use rustical::config::{
    Config, DataStoreConfig, DavPushConfig, HttpConfig, MaintenanceConfig, NextcloudLoginConfig,
    SqliteDataStoreConfig, TracingConfig,
};
use rustical::{Args, Command, cmd_serve, get_data_stores};
use rustical_caldav::CalDavConfig;
use rustical_frontend::FrontendConfig;
use rustical_penates::{Penates, StorageConfig};
use rustical_store::Secret;
use rustical_store::auth::{AuthenticationProvider, Principal, PrincipalType};
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:7105";

fn romain() -> User {
    User {
        id: 7,
        name: "romain".into(),
        display_name: "Romain T".into(),
        role: Role::Member,
    }
}

fn member(revocation: i64, epoch: i64) -> UserState {
    UserState {
        revocation,
        epoch,
        disabled: false,
        role: Role::Member,
    }
}

/// Answers exchanges and user states on Atrium's socket in `dir` until aborted.
fn fake_atrium(dir: &Path) -> tokio::task::JoinHandle<()> {
    fake_atrium_with(dir, Arc::new(Mutex::new(member(1, 0))))
}

/// As [`fake_atrium`], answering with `state` as it is at each request.
fn fake_atrium_with(dir: &Path, state: Arc<Mutex<UserState>>) -> tokio::task::JoinHandle<()> {
    let listener = bind_socket(&socket_path(dir, "atrium")).unwrap();
    tokio::spawn(async move {
        let mut lang = None;
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let current = *state.lock().unwrap();
            match read_message::<AtriumRequest>(&mut stream).await.unwrap() {
                AtriumRequest::Exchange { code, .. } => {
                    let grant = Grant {
                        fresh: false,
                        device: (code == "phone").then_some(3),
                        user: romain(),
                        revocation: current.revocation,
                        mcp: None,
                    };
                    write_message(&mut stream, &Reply::Ok(grant)).await.unwrap();
                }
                AtriumRequest::UserState { .. } => {
                    write_message(&mut stream, &Reply::Ok(current))
                        .await
                        .unwrap();
                }
                AtriumRequest::Services { .. } => {
                    let list = ["atrium", "diarium"].map(|id| ServiceLink {
                        speaks: Vec::new(),
                        id: id.to_owned(),
                        name: id.to_owned(),
                        url: format!("https://{id}.test/"),
                        latin_icons: false,
                        lang: lang.clone(),
                    });
                    write_message(&mut stream, &Reply::Ok(list.to_vec()))
                        .await
                        .unwrap();
                }
                AtriumRequest::SetLanguage {
                    user_id, lang: new, ..
                } => {
                    assert_eq!(user_id, romain().id);
                    lang = Some(new);
                    write_message(&mut stream, &Reply::Ok(())).await.unwrap();
                }
                _ => write_message(&mut stream, &Reply::<()>::Error("unsupported".into()))
                    .await
                    .unwrap(),
            }
        }
    })
}

impl Ctx {
    fn db(&self) -> penates_core::db::Db {
        rustical_penates::open_db(&self.dir.path().join("rustical.sqlite3")).unwrap()
    }
}

struct Ctx {
    app: axum::Router,
    penates: Arc<Penates<rustical_store_sqlite::SqlitePrincipalStore>>,
    principals: Arc<rustical_store_sqlite::SqlitePrincipalStore>,
    dir: tempfile::TempDir,
    push: tokio::task::JoinHandle<()>,
}

async fn setup() -> Ctx {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("rustical.sqlite3");
    let (addr_store, cal_store, dav_push_store, _, _recv) = get_data_stores(
        true,
        &DataStoreConfig::Sqlite(SqliteDataStoreConfig {
            db_url: db_path.to_str().unwrap().to_owned(),
            run_repairs: true,
            skip_broken: false,
        }),
    )
    .await
    .unwrap();
    let pool = rustical_store_sqlite::create_db_pool(db_path.to_str().unwrap(), false)
        .await
        .unwrap();
    let principals = Arc::new(rustical_store_sqlite::SqlitePrincipalStore::new(pool));
    let db = rustical_penates::open_db(&db_path).unwrap();
    let atrium = AtriumConfig {
        url: "https://atrium.example".into(),
        client_id: "diarium".into(),
        redirect_uri: "https://diarium.example/auth/callback".into(),
        app_redirect_uri: None,
        socket_dir: dir.path().to_path_buf(),
        uid: penates_core::effective_uid(),
    };
    let penates = Arc::new(Penates::new(db, atrium, principals.clone(), ORIGIN).unwrap());
    let push = penates.sessions().start().await.unwrap();
    let mcp = penates
        .mcp_server(addr_store.clone(), cal_store.clone())
        .unwrap();
    let app = make_app(
        addr_store,
        cal_store,
        dav_push_store,
        penates.auth_provider(),
        FrontendConfig {
            enabled: true,
            allow_password_login: false,
        },
        None,
        CalDavConfig::default(),
        &NextcloudLoginConfig { enabled: true },
        false,
        false,
        4,
    );
    let app = penates.wrap(app, Some(mcp)).unwrap();
    Ctx {
        app,
        penates,
        principals,
        dir,
        push,
    }
}

async fn send(app: &axum::Router, req: Request) -> Response {
    app.clone().oneshot(req).await.unwrap()
}

fn get(uri: &str, cookie: Option<&str>) -> Request {
    let mut req = Request::get(uri).header(header::HOST, "127.0.0.1:7105");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    req.body(Body::empty()).unwrap()
}

fn location(res: &Response) -> &str {
    res.headers()[header::LOCATION].to_str().unwrap()
}

/// `name=value` of the `Set-Cookie` for `name`.
fn set_cookie(res: &Response, name: &str) -> String {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with(&format!("{name}=")))
        .and_then(|v| v.split(';').next())
        .unwrap()
        .to_owned()
}

/// Runs the Atrium redirect dance and returns the session cookie.
async fn sign_in(app: &axum::Router) -> String {
    sign_in_with(app, "c").await
}

async fn sign_in_with(app: &axum::Router, code: &str) -> String {
    let res = send(app, get("/auth/login?next=/frontend/user", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let authorize: reqwest::Url = location(&res).parse().unwrap();
    assert!(
        authorize
            .as_str()
            .starts_with("https://atrium.example/authorize?")
    );
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let login = set_cookie(&res, "__Host-diarium-login");
    let res = send(
        app,
        get(
            &format!("/auth/callback?code={code}&state={state}"),
            Some(&login),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/frontend/user");
    set_cookie(&res, "__Host-diarium")
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_creates_session_and_principal_and_a_push_ends_it() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());

    let res = send(&ctx.app, get("/frontend/user", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/auth/login?next=/frontend/user");

    let cookie = sign_in(&ctx.app).await;
    assert!(
        ctx.principals
            .get_principal("romain")
            .await
            .unwrap()
            .is_none()
    );

    let res = send(&ctx.app, get("/frontend/user", Some(&cookie))).await;
    assert_eq!(location(&res), "/frontend/user/romain");
    let principal = ctx
        .principals
        .get_principal("romain")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(principal.displayname.as_deref(), Some("Romain T"));
    assert!(principal.password.is_none());
    let row = rustical_penates::open_db(&ctx.dir.path().join("rustical.sqlite3"))
        .unwrap()
        .read(|c| -> penates_core::Result<(i64, String, String)> {
            Ok(
                c.query_row("SELECT id, name, display_name FROM user", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(row, (7, "romain".into(), "Romain T".into()));

    let res = send(&ctx.app, get("/frontend/user/romain", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::OK);

    // The frontend's scripts reach DAV with the same session.
    let propfind = Request::builder()
        .method(Method::from_bytes(b"PROPFIND").unwrap())
        .uri("/caldav/principal/romain")
        .header(header::COOKIE, &cookie)
        .header("Depth", "0")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&ctx.app, propfind).await.status(),
        StatusCode::MULTI_STATUS
    );

    let push = Push::Revoke {
        user_id: 7,
        revocation: 2,
        epoch: 0,
    };
    let reply: Reply<()> = call(
        &ctx.penates.sessions().push_socket_path(),
        penates_core::effective_uid(),
        &push,
    )
    .await
    .unwrap();
    assert_eq!(reply, Reply::Ok(()));
    let res = send(&ctx.app, get("/frontend/user/romain", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "/auth/login?next=/frontend/user/romain");

    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn passwords_are_refused() {
    let ctx = setup().await;
    let alice = Principal {
        id: "alice".into(),
        displayname: None,
        principal_type: PrincipalType::Individual,
        password: Some(Secret(password_hash("secret"))),
        memberships: Vec::new(),
    };
    ctx.principals.insert_principal(alice, false).await.unwrap();

    let login = Request::post("/frontend/login")
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("username=alice&password=secret"))
        .unwrap();
    assert_eq!(
        send(&ctx.app, login).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );

    let res = send(
        &ctx.app,
        get("/frontend/login?redirect_uri=/frontend/user", None),
    )
    .await;
    assert_eq!(location(&res), "/auth/login?next=/frontend/user");

    // DAV takes app tokens only, never the principal's password.
    let propfind = Request::builder()
        .method(Method::from_bytes(b"PROPFIND").unwrap())
        .uri("/caldav/principal/alice")
        .header(header::AUTHORIZATION, "Basic YWxpY2U6c2VjcmV0")
        .header("Depth", "0")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&ctx.app, propfind).await.status(),
        StatusCode::UNAUTHORIZED
    );

    // RustiCal's own app tokens are not Penates tokens.
    ctx.principals
        .add_app_token("alice", "phone".into(), "tok3n".into())
        .await
        .unwrap();
    assert_eq!(
        send(&ctx.app, propfind_basic("alice", "tok3n"))
            .await
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // The Nextcloud login form goes through Atrium as well.
    let res = send(&ctx.app, get("/index.php/login/v2/flow/abc", None)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&res),
        "/auth/login?next=/index.php/login/v2/flow/abc"
    );
    ctx.push.abort();
}

fn password_hash(password: &str) -> String {
    use argon2::password_hash::PasswordHasher;
    let salt = password_hash::phc::SaltString::generate();
    argon2::Argon2::default()
        .hash_password_with_salt(password.as_bytes(), salt.as_bytes())
        .unwrap()
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn cross_origin_frontend_posts_are_refused() {
    let ctx = setup().await;
    let logout = Request::post("/frontend/logout")
        .header(header::ORIGIN, "https://evil.example")
        .header(header::COOKIE, "__Host-diarium=x")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&ctx.app, logout).await.status(), StatusCode::FORBIDDEN);

    let logout = Request::post("/frontend/logout")
        .header(header::ORIGIN, ORIGIN)
        .header(header::COOKIE, "__Host-diarium=x")
        .body(Body::empty())
        .unwrap();
    let res = send(&ctx.app, logout).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "https://atrium.example/signout");
    assert!(set_cookie(&res, "__Host-diarium").ends_with('='));
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_ends_the_diarium_session() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    let page = |cookie: &str| get("/frontend/user/romain/calendar", Some(cookie));
    let res = send(&ctx.app, page(&cookie)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_text(res).await;
    assert!(body.contains(r#"<form method="post" action="/auth/logout">"#));

    let logout = |origin: &str, cookie: &str| {
        Request::post("/auth/logout")
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::ORIGIN, origin)
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap()
    };
    let res = send(&ctx.app, logout("https://evil.example", &cookie)).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(send(&ctx.app, page(&cookie)).await.status(), StatusCode::OK);

    let res = send(&ctx.app, logout(ORIGIN, &cookie)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&res), "https://atrium.example/signout");
    let res = send(&ctx.app, page(&cookie)).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).starts_with("/auth/login"));
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_follow_the_language_of_the_member() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let choose = |cookie: Option<&str>, origin: &str, body: &str| {
        let mut req = Request::post("/auth/lang")
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        req.body(Body::from(body.to_owned())).unwrap()
    };
    let page = async |cookie: &str, path: &str, browser: &str| {
        let mut req = get(&format!("/frontend/user/romain{path}"), Some(cookie));
        req.headers_mut()
            .insert(header::ACCEPT_LANGUAGE, browser.parse().unwrap());
        let res = send(&ctx.app, req).await;
        assert_eq!(res.status(), StatusCode::OK);
        body_text(res).await
    };
    let french = r#"{"lang":"fr"}"#;
    let unknown = "__Host-diarium=unknown";
    for cookie in [None, Some(unknown)] {
        let res = send(&ctx.app, choose(cookie, ORIGIN, french)).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    let cookie = sign_in(&ctx.app).await;
    // Nothing chosen: the browser decides.
    assert!(
        page(&cookie, "/calendar", "en")
            .await
            .contains("New calendar")
    );
    assert!(
        page(&cookie, "/calendar", "fr")
            .await
            .contains("Nouvel agenda")
    );

    let res = send(
        &ctx.app,
        choose(Some(&cookie), "https://evil.example", french),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let res = send(&ctx.app, choose(Some(&cookie), ORIGIN, french)).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    for (path, text) in [
        ("/calendar", "Nouvel agenda"),
        ("/addressbook", "Nouveau carnet d'adresses"),
        ("", "Connecter un appareil"),
        ("/trash", "La corbeille est vide"),
    ] {
        let body = page(&cookie, path, "en").await;
        assert!(body.contains(r#"<html lang="fr""#), "{path}: {body}");
        assert!(body.contains(text), "{path}: {body}");
    }

    let res = send(&ctx.app, post_form("/auth/logout", Some(&cookie), "")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let res = send(&ctx.app, choose(Some(&cookie), ORIGIN, french)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn atrium_down_answers_503() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    atrium.abort();
    let _ = atrium.await;
    std::fs::remove_file(socket_path(ctx.dir.path(), "atrium")).unwrap();

    // A fresh session is checked with Atrium on its first use.
    let res = send(&ctx.app, get("/frontend/user", Some(&cookie))).await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn one_file_holds_both_schemas_in_either_order() {
    for penates_first in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rustical.sqlite3");
        let url = path.to_str().unwrap();
        if penates_first {
            drop(rustical_penates::open_db(&path).unwrap());
        }
        let pool = rustical_store_sqlite::create_db_pool(url, true)
            .await
            .unwrap();
        let db = rustical_penates::open_db(&path).unwrap();
        // Reopening applies nothing twice.
        let pool2 = rustical_store_sqlite::create_db_pool(url, true)
            .await
            .unwrap();
        let (mode, tables, version) = db
            .read(|c| -> penates_core::Result<(String, i64, i64)> {
                let mode = c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
                let tables = c.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table'
                     AND name IN ('principals', 'calendars', 'session', 'user', 'app_token',
                         '_sqlx_migrations')",
                    [],
                    |r| r.get(0),
                )?;
                let version = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
                Ok((mode, tables, version))
            })
            .await
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(tables, 6);
        assert_eq!(
            version,
            i64::try_from(rustical_penates::MIGRATIONS.len()).unwrap()
        );
        pool.close().await;
        pool2.close().await;
    }
}

fn propfind_basic(user: &str, password: &str) -> Request {
    use headers::HeaderMapExt;
    let mut req = Request::builder()
        .method(Method::from_bytes(b"PROPFIND").unwrap())
        .uri(format!("/caldav/principal/{user}"))
        .header("Depth", "0")
        .body(Body::empty())
        .unwrap();
    req.headers_mut()
        .typed_insert(headers::Authorization::basic(user, password));
    req
}

async fn body_text(res: Response) -> String {
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn post_form(uri: &str, cookie: Option<&str>, form: &str) -> Request {
    let mut req = Request::post(uri)
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::ORIGIN, ORIGIN)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    req.body(Body::from(form.to_owned())).unwrap()
}

/// Creates an app token from the frontend, as printed to the user.
async fn new_app_token(app: &axum::Router, cookie: &str, name: &str) -> String {
    let res = send(
        app,
        post_form(
            "/frontend/user/romain/app_token",
            Some(cookie),
            &format!("name={name}"),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    body_text(res).await
}

async fn push(ctx: &Ctx, push: &Push) {
    let reply: Reply<()> = call(
        &ctx.penates.sessions().push_socket_path(),
        penates_core::effective_uid(),
        push,
    )
    .await
    .unwrap();
    assert_eq!(reply, Reply::Ok(()));
}

async fn dav_status(ctx: &Ctx, token: &str) -> StatusCode {
    send(&ctx.app, propfind_basic("romain", token))
        .await
        .status()
}

#[tokio::test(flavor = "multi_thread")]
async fn app_token_follows_the_credential_epoch() {
    let ctx = setup().await;
    let state = Arc::new(Mutex::new(member(1, 0)));
    let atrium = fake_atrium_with(ctx.dir.path(), state.clone());
    let cookie = sign_in(&ctx.app).await;
    assert_eq!(
        send(&ctx.app, get("/frontend/user", Some(&cookie)))
            .await
            .status(),
        StatusCode::SEE_OTHER
    );

    let token = new_app_token(&ctx.app, &cookie, "phone").await;
    // Made from the session: counts as checked, no Atrium call on first use.
    let checked = ctx
        .db()
        .read(|c| -> penates_core::Result<i64> {
            Ok(c.query_row("SELECT checked_at FROM app_token", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert!(checked > 0);
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::MULTI_STATUS);
    let page = send(&ctx.app, get("/frontend/user/romain", Some(&cookie))).await;
    let page = body_text(page).await;
    assert!(page.contains("phone"));
    assert!(page.contains(r#"href="https://diarium.test/" aria-current="page""#));
    assert!(page.contains(r#"href="https://atrium.test/""#));

    // A token never opens the frontend.
    let mut basic = get("/frontend/user/romain", None);
    use headers::HeaderMapExt;
    basic
        .headers_mut()
        .typed_insert(headers::Authorization::basic("romain", &token));
    assert_eq!(send(&ctx.app, basic).await.status(), StatusCode::SEE_OTHER);

    // Sign-out everywhere: sessions end, tokens stay.
    *state.lock().unwrap() = member(2, 0);
    push(
        &ctx,
        &Push::Revoke {
            user_id: 7,
            revocation: 2,
            epoch: 0,
        },
    )
    .await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::MULTI_STATUS);

    // Recovery bumps the epoch.
    *state.lock().unwrap() = member(3, 1);
    push(
        &ctx,
        &Push::Revoke {
            user_id: 7,
            revocation: 3,
            epoch: 1,
        },
    )
    .await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::UNAUTHORIZED);

    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_push_revokes_app_tokens() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    send(&ctx.app, get("/frontend/user", Some(&cookie))).await;
    let token = new_app_token(&ctx.app, &cookie, "phone").await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::MULTI_STATUS);

    push(&ctx, &Push::Remove { user_id: 7 }).await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::UNAUTHORIZED);
    let reason = ctx
        .db()
        .read(|c| -> penates_core::Result<String> {
            Ok(c.query_row("SELECT revoked_reason FROM app_token", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(reason, "removed");
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_phone_is_acknowledged_and_app_passwords_stay() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in_with(&ctx.app, "phone").await;
    send(&ctx.app, get("/frontend/user", Some(&cookie))).await;
    let token = new_app_token(&ctx.app, &cookie, "DAVx5").await;

    push(
        &ctx,
        &Push::DropDevice {
            user_id: 7,
            device: 3,
        },
    )
    .await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::MULTI_STATUS);
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_database_keeps_its_app_passwords() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let old = ctx.dir.path().join("old.sqlite3");
    let before = &rustical_penates::MIGRATIONS[..4];
    penates_core::db::Db::open(&old, before)
        .unwrap()
        .write(|c| -> penates_core::Result<()> {
            Ok(c.execute_batch(
                "INSERT INTO user VALUES (7, 'romain', 'Romain T');
                 INSERT INTO app_token
                     (user_id, name, token_hash, scope, created_at, epoch, checked_at)
                 VALUES (7, 'DAVx5', x'01', 'dav', 1, 0, 1);",
            )?)
        })
        .await
        .unwrap();
    let kept = rustical_penates::open_db(&old)
        .unwrap()
        .read(|c| -> penates_core::Result<(String, Option<i64>)> {
            Ok(c.query_row("SELECT name, device FROM app_token", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .await
        .unwrap();
    assert_eq!(kept, ("DAVx5".into(), None));
    assert!(penates_core::db::Db::open(&old, before).is_err());
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn due_recheck_needs_atrium_and_the_same_epoch() {
    let ctx = setup().await;
    let state = Arc::new(Mutex::new(member(1, 0)));
    let atrium = fake_atrium_with(ctx.dir.path(), state.clone());
    let cookie = sign_in(&ctx.app).await;
    send(&ctx.app, get("/frontend/user", Some(&cookie))).await;
    let token = new_app_token(&ctx.app, &cookie, "phone").await;
    let make_due = || async {
        ctx.db()
            .write(|c| -> penates_core::Result<usize> {
                Ok(c.execute("UPDATE app_token SET checked_at = 0", [])?)
            })
            .await
            .unwrap();
    };

    make_due().await;
    atrium.abort();
    let _ = atrium.await;
    std::fs::remove_file(socket_path(ctx.dir.path(), "atrium")).unwrap();
    assert_eq!(
        dav_status(&ctx, &token).await,
        StatusCode::SERVICE_UNAVAILABLE
    );

    // Back up, same epoch: the token passes its check.
    let atrium = fake_atrium_with(ctx.dir.path(), state.clone());
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::MULTI_STATUS);

    // An epoch bump seen only on refresh (missed push) revokes it.
    *state.lock().unwrap() = member(1, 1);
    make_due().await;
    assert_eq!(dav_status(&ctx, &token).await, StatusCode::UNAUTHORIZED);
    atrium.abort();
    ctx.push.abort();
}

/// The value of `"key":"..."` in a flat JSON object.
fn json_str(body: &str, key: &str) -> String {
    let start = body.find(&format!("\"{key}\":\"")).unwrap() + key.len() + 4;
    body[start..].split('"').next().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn nextcloud_login_flow_makes_a_penates_token() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;

    let start = Request::post("/index.php/login/v2")
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::USER_AGENT, "DAVx5")
        .body(Body::empty())
        .unwrap();
    let res = send(&ctx.app, start).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_text(res).await;
    let poll_token = json_str(&body, "token");
    let flow = json_str(&body, "login")
        .rsplit('/')
        .next()
        .unwrap()
        .to_owned();

    let page = format!("/index.php/login/v2/flow/{flow}");
    assert_eq!(
        send(&ctx.app, get(&page, Some(&cookie))).await.status(),
        StatusCode::OK
    );
    let res = send(&ctx.app, post_form(&page, Some(&cookie), "app_name=DAVx5")).await;
    assert_eq!(res.status(), StatusCode::OK);
    let count = async || {
        ctx.db()
            .read(|c| -> penates_core::Result<i64> {
                Ok(c.query_row("SELECT count(*) FROM app_token", [], |r| r.get(0))?)
            })
            .await
    };
    assert_eq!(count().await.unwrap(), 1, "made at approval");
    let again = send(&ctx.app, post_form(&page, Some(&cookie), "app_name=DAVx5")).await;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);
    assert_eq!(count().await.unwrap(), 1);

    let poll = Request::post(format!("/index.php/login/v2/poll/{flow}"))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("token={poll_token}")))
        .unwrap();
    let res = send(&ctx.app, poll).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_text(res).await;
    assert_eq!(json_str(&body, "loginName"), "romain");
    let password = json_str(&body, "appPassword");

    assert_eq!(dav_status(&ctx, &password).await, StatusCode::MULTI_STATUS);
    let (name, checked) = ctx
        .db()
        .read(|c| -> penates_core::Result<(String, i64)> {
            Ok(
                c.query_row("SELECT name, checked_at FROM app_token", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?,
            )
        })
        .await
        .unwrap();
    assert_eq!(name, "DAVx5");
    assert!(checked > 0);
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_token_checks_are_rate_limited() {
    let ctx = setup().await;
    for _ in 0..penates_core::tokens::MAX_FAILURES {
        assert_eq!(dav_status(&ctx, "wrong").await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        dav_status(&ctx, "wrong").await,
        StatusCode::TOO_MANY_REQUESTS
    );
    ctx.push.abort();
}

#[tokio::test]
async fn bad_import_files_answer_400() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    let token = new_app_token(&ctx.app, &cookie, "import").await;
    let cases = [
        (
            "/caldav/principal/romain/bad-tz",
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nX-WR-TIMEZONE:Nowhere/Town\r\nEND:VCALENDAR\r\n",
        ),
        (
            "/carddav/principal/romain/bad-card",
            "BEGIN:VCARD\r\nnot a card\r\n",
        ),
    ];
    for (uri, body) in cases {
        use headers::HeaderMapExt;
        let mut req = Request::builder()
            .method("IMPORT")
            .uri(uri)
            .header(header::HOST, "127.0.0.1:7105")
            .body(Body::from(body))
            .unwrap();
        req.headers_mut()
            .typed_insert(headers::Authorization::basic("romain", &token));
        assert_eq!(
            send(&ctx.app, req).await.status(),
            StatusCode::BAD_REQUEST,
            "{uri}"
        );
    }
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn anyone_can_read_the_app_manifest_and_a_signed_in_page_links_it() {
    let ctx = setup().await;
    let res = send(&ctx.app, get("/manifest.webmanifest", None)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let manifest = body_text(res).await;
    assert!(manifest.contains(r#""name":"Calendar""#), "{manifest}");
    let icon = manifest.split("\"src\":\"").nth(1).unwrap();
    let icon = icon.split('"').next().unwrap();
    assert_eq!(
        send(&ctx.app, get(icon, None)).await.status(),
        StatusCode::OK
    );

    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    let page = send(
        &ctx.app,
        get("/frontend/user/romain/calendar", Some(&cookie)),
    )
    .await;
    let page = body_text(page).await;
    assert!(page.contains(r#"rel="manifest""#) && page.contains("install-offer"));
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_cannot_be_framed_and_flows_are_bounded() {
    let ctx = setup().await;
    let start = || {
        Request::post("/index.php/login/v2")
            .header(header::HOST, "diarium.example")
            .header(header::USER_AGENT, "x".repeat(5000))
            .body(Body::empty())
            .unwrap()
    };
    let res = send(&ctx.app, start()).await;
    assert_eq!(res.status(), StatusCode::OK);
    for uri in ["/frontend/login", "/index.php/login/v2/flow/x", "/caldav"] {
        let res = send(&ctx.app, Request::get(uri).body(Body::empty()).unwrap()).await;
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap();
        assert!(csp.contains("frame-ancestors 'none'"), "{uri}: {csp}");
        assert!(csp.starts_with("default-src 'self';"), "{uri}: {csp}");
        assert!(!csp.contains("unsafe"), "{uri}: {csp}");
        assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }
    // The policy would block an inline style.
    let page = send(&ctx.app, get("/frontend/assets/licenses.html", None)).await;
    let page = body_text(page).await;
    assert!(!page.contains("<style"), "inline style");
    let css = send(&ctx.app, get("/frontend/assets/licenses.css", None)).await;
    assert_eq!(css.status(), StatusCode::OK);
    // A flood does not lock out the next one.
    for _ in 0..2000 {
        send(&ctx.app, start()).await;
    }
    assert_eq!(send(&ctx.app, start()).await.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn deeply_nested_input_is_refused() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    let dav = |method: &str, uri: &str, body: String| {
        Request::builder()
            .method(Method::from_bytes(method.as_bytes()).unwrap())
            .uri(uri)
            .header(header::ORIGIN, ORIGIN)
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "text/calendar")
            .header("Depth", "1")
            .body(Body::from(body))
            .unwrap()
    };
    let home = "/caldav/principal/romain/deep";
    let res = send(&ctx.app, dav(
            "MKCALENDAR",
            home,
            r#"<c:mkcalendar xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns="DAV:"><set><prop><displayname>Deep</displayname></prop></set></c:mkcalendar>"#.into(),
        )).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    const DEPTH: usize = 50_000;
    let xml = format!(
        r#"<c:calendar-query xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns="DAV:"><prop><getetag/></prop><c:filter>{}{}</c:filter></c:calendar-query>"#,
        r#"<c:comp-filter name="VCALENDAR">"#.repeat(DEPTH),
        "</c:comp-filter>".repeat(DEPTH)
    );
    let res = send(&ctx.app, dav("REPORT", home, xml)).await;
    assert!(res.status().is_client_error(), "{}", res.status());
    let unknown = format!(
        r#"<propfind xmlns="DAV:"><prop>{}{}</prop></propfind>"#,
        "<x>".repeat(DEPTH),
        "</x>".repeat(DEPTH)
    );
    let res = send(&ctx.app, dav("PROPFIND", home, unknown)).await;
    assert!(res.status().as_u16() < 500, "{}", res.status());
    for name in ["VEVENT", "VALARM", "X-DEEP"] {
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\n{}{}END:VCALENDAR\r\n",
            format!("BEGIN:{name}\r\nUID:deep\r\n").repeat(DEPTH),
            format!("END:{name}\r\n").repeat(DEPTH)
        );
        let res = send(&ctx.app, dav("PUT", &format!("{home}/deep.ics"), ics)).await;
        assert!(res.status().is_client_error(), "{name}: {}", res.status());
    }
    atrium.abort();
    ctx.push.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_load_renews_a_session_near_its_end() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    let page = |dest: &str| {
        let mut req = get("/frontend/user/romain", Some(&cookie));
        req.headers_mut()
            .insert("sec-fetch-dest", dest.parse().unwrap());
        req
    };
    assert_eq!(
        send(&ctx.app, page("document")).await.status(),
        StatusCode::OK
    );

    // Close to the 90 days, past which use no longer extends a session.
    ctx.db()
        .write(|c| -> penates_core::Result<usize> {
            Ok(c.execute(
                "UPDATE session SET created_at = unixepoch() - 90 * 86400 + 3600,
                     expires_at = unixepoch() + 3600",
                [],
            )?)
        })
        .await
        .unwrap();
    // A script's request goes on with the session, a page load signs in again.
    assert_eq!(send(&ctx.app, page("empty")).await.status(), StatusCode::OK);
    let res = send(&ctx.app, page("document")).await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    assert!(location(&res).starts_with("https://atrium.example/authorize?"));
    atrium.abort();
    ctx.push.abort();
}

/// Core's serve takes a limited number of connections: the next one waits.
#[tokio::test(flavor = "multi_thread")]
async fn penates_mode_serves_with_core_connection_limits() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    let dir = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = Config {
        data_store: DataStoreConfig::Sqlite(SqliteDataStoreConfig {
            db_url: dir.path().join("rustical.sqlite3").display().to_string(),
            run_repairs: true,
            skip_broken: false,
        }),
        http: HttpConfig {
            bind: Some(format!("127.0.0.1:{port}")),
            public_origin: Some(ORIGIN.into()),
            ..HttpConfig::default()
        },
        frontend: FrontendConfig::default(),
        oidc: None,
        tracing: TracingConfig::default(),
        dav_push: DavPushConfig::default(),
        nextcloud_login: NextcloudLoginConfig::default(),
        caldav: CalDavConfig::default(),
        maintenance: MaintenanceConfig::default(),
        atrium: Some(AtriumConfig {
            url: "https://atrium.example".into(),
            client_id: "diarium".into(),
            redirect_uri: "https://diarium.example/auth/callback".into(),
            app_redirect_uri: None,
            socket_dir: dir.path().to_path_buf(),
            uid: penates_core::effective_uid(),
        }),
        storage: Some(StorageConfig {
            hot: dir.path().to_path_buf(),
        }),
        nuntium: None,
    };
    let args = Args {
        config_file: String::new(),
        no_migrations: false,
        command: Command::Serve,
    };
    let server = tokio::spawn(cmd_serve(args, config, None, false));

    let connect = || TcpStream::connect(("127.0.0.1", port));
    let mut first = None;
    for _ in 0..100 {
        first = connect().await.ok();
        if first.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let mut idle = vec![first.unwrap()];
    while idle.len() < penates_core::conn::Limits::default().connections {
        idle.push(connect().await.unwrap());
    }
    let mut extra = connect().await.unwrap();
    extra
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut answer = [0; 12];
    let waiting = tokio::time::timeout(Duration::from_secs(1), extra.read_exact(&mut answer));
    assert!(waiting.await.is_err(), "answered over the limit");
    drop(idle);
    tokio::time::timeout(Duration::from_secs(10), extra.read_exact(&mut answer))
        .await
        .unwrap()
        .unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 "));
    server.abort();
}

/// The status of one wrong sign-in naming `forwarded` as the client.
async fn wrong_sign_in<S>(mut stream: S, forwarded: &str) -> u16
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let request = format!(
        "PROPFIND /caldav/principal/romain HTTP/1.1\r\nHost: 127.0.0.1:7105\r\nDepth: 0\r\n\
         Authorization: Basic cm9tYWluOndyb25n\r\nX-Forwarded-For: {forwarded}\r\n\
         Content-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut status = [0; 12];
    stream.read_exact(&mut status).await.unwrap();
    std::str::from_utf8(&status[9..]).unwrap().parse().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_proxy_socket_names_the_client() {
    use std::time::Duration;
    use tokio::net::{TcpStream, UnixStream};

    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("http.sock");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = Config {
        data_store: DataStoreConfig::Sqlite(SqliteDataStoreConfig {
            db_url: dir.path().join("rustical.sqlite3").display().to_string(),
            run_repairs: true,
            skip_broken: false,
        }),
        http: HttpConfig {
            bind: Some(format!("127.0.0.1:{port}")),
            public_origin: Some(ORIGIN.into()),
            socket: Some(socket.clone()),
            proxy_uid: Some(penates_core::effective_uid()),
            ..HttpConfig::default()
        },
        frontend: FrontendConfig::default(),
        oidc: None,
        tracing: TracingConfig::default(),
        dav_push: DavPushConfig::default(),
        nextcloud_login: NextcloudLoginConfig::default(),
        caldav: CalDavConfig::default(),
        maintenance: MaintenanceConfig::default(),
        atrium: Some(AtriumConfig {
            url: "https://atrium.example".into(),
            client_id: "diarium".into(),
            redirect_uri: "https://diarium.example/auth/callback".into(),
            app_redirect_uri: None,
            socket_dir: dir.path().to_path_buf(),
            uid: penates_core::effective_uid(),
        }),
        storage: Some(StorageConfig {
            hot: dir.path().to_path_buf(),
        }),
        nuntium: None,
    };
    let args = Args {
        config_file: String::new(),
        no_migrations: false,
        command: Command::Serve,
    };
    let server = tokio::spawn(cmd_serve(args, config, None, false));
    let tcp = || TcpStream::connect(("127.0.0.1", port));
    for _ in 0..100 {
        if socket.exists() && tcp().await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // Over TCP every made-up address counts as 127.0.0.1.
    for i in 0..penates_core::tokens::MAX_FAILURES {
        let status = wrong_sign_in(tcp().await.unwrap(), &format!("192.0.2.{i}")).await;
        assert_eq!(status, 401);
    }
    let status = wrong_sign_in(tcp().await.unwrap(), "198.51.100.1").await;
    assert_eq!(status, 429);

    let proxy = || UnixStream::connect(&socket);
    assert_eq!(
        wrong_sign_in(proxy().await.unwrap(), "198.51.100.1").await,
        401
    );
    assert_eq!(
        wrong_sign_in(proxy().await.unwrap(), "127.0.0.1").await,
        429
    );
    server.abort();
}
