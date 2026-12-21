use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use http::{Method, StatusCode, header};
use penates_core::auth::{
    AtriumConfig, AtriumRequest, Grant, Push, Reply, Role, User, UserState, bind_socket, call,
    read_message, write_message,
};
use rustical::app::make_app;
use rustical::config::{DataStoreConfig, NextcloudLoginConfig, SqliteDataStoreConfig};
use rustical::get_data_stores;
use rustical_caldav::CalDavConfig;
use rustical_frontend::FrontendConfig;
use rustical_penates::Penates;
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

/// Answers exchanges and user states on `<dir>/atrium.sock` until aborted.
fn fake_atrium(dir: &Path) -> tokio::task::JoinHandle<()> {
    let listener = bind_socket(&dir.join("atrium.sock")).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            match read_message::<AtriumRequest>(&mut stream).await.unwrap() {
                AtriumRequest::Exchange { .. } => {
                    let grant = Grant {
                        user: romain(),
                        revocation: 1,
                        mcp: None,
                    };
                    write_message(&mut stream, &Reply::Ok(grant)).await.unwrap();
                }
                AtriumRequest::UserState { .. } => {
                    let state = UserState {
                        revocation: 1,
                        epoch: 0,
                        disabled: false,
                        role: Role::Member,
                    };
                    write_message(&mut stream, &Reply::Ok(state)).await.unwrap();
                }
                _ => write_message(&mut stream, &Reply::<()>::Error("unsupported".into()))
                    .await
                    .unwrap(),
            }
        }
    })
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
    let app = make_app(
        addr_store,
        cal_store,
        dav_push_store,
        principals.clone(),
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
    let app = penates.wrap(app, None).unwrap();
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
            &format!("/auth/callback?code=c&state={state}"),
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

    // An app token opens DAV but not the frontend.
    ctx.principals
        .add_app_token("alice", "phone".into(), "tok3n".into())
        .await
        .unwrap();
    let token_auth = "Basic YWxpY2U6dG9rM24=";
    let propfind = Request::builder()
        .method(Method::from_bytes(b"PROPFIND").unwrap())
        .uri("/caldav/principal/alice")
        .header(header::AUTHORIZATION, token_auth)
        .header("Depth", "0")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        send(&ctx.app, propfind).await.status(),
        StatusCode::MULTI_STATUS
    );
    let basic = Request::get("/frontend/user/alice")
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::AUTHORIZATION, token_auth)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&ctx.app, basic).await.status(), StatusCode::SEE_OTHER);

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
async fn atrium_down_answers_503() {
    let ctx = setup().await;
    let atrium = fake_atrium(ctx.dir.path());
    let cookie = sign_in(&ctx.app).await;
    atrium.abort();
    let _ = atrium.await;
    std::fs::remove_file(ctx.dir.path().join("atrium.sock")).unwrap();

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
                     AND name IN ('principals', 'calendars', 'session', 'user', '_sqlx_migrations')",
                    [],
                    |r| r.get(0),
                )?;
                let version = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
                Ok((mode, tables, version))
            })
            .await
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(tables, 5);
        assert_eq!(
            version,
            i64::try_from(rustical_penates::MIGRATIONS.len()).unwrap()
        );
        pool.close().await;
        pool2.close().await;
    }
}
