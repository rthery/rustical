//! `/mcp` in Penates mode: calendars, events and contacts as the token's user.

use std::path::Path;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::response::Response;
use http::{Method, StatusCode, header};
use penates_core::auth::{
    AtriumConfig, AtriumRequest, Grant, Reply, Role, TokenInfo, User, UserState, bind_socket,
    read_message, socket_path, write_message,
};
use rustical::app::make_app;
use rustical::config::{DataStoreConfig, NextcloudLoginConfig, SqliteDataStoreConfig};
use rustical::get_data_stores;
use rustical_caldav::CalDavConfig;
use rustical_frontend::FrontendConfig;
use rustical_ical::CalendarObjectType;
use rustical_penates::Penates;
use rustical_store::auth::AuthenticationProvider;
use rustical_store::{
    Addressbook, AddressbookWriteStore, Calendar, CalendarMetadata, CalendarReadStore,
    CalendarWriteStore,
};
use serde_json::{Value, json};
use tower::ServiceExt;

const ORIGIN: &str = "http://127.0.0.1:7105";

fn user(token: &str) -> Option<User> {
    let id = match token {
        "ann" => 1,
        "bob" => 2,
        "cyd" => 3,
        _ => return None,
    };
    Some(User {
        id,
        name: token.into(),
        display_name: token.to_uppercase(),
        role: Role::Member,
    })
}

/// Atrium's socket: tokens `ann`, `bob` and `cyd` are those users; a sign-in is Ann.
fn fake_atrium(dir: &Path) -> tokio::task::JoinHandle<()> {
    let listener = bind_socket(&socket_path(dir, "atrium")).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            match read_message::<AtriumRequest>(&mut stream).await.unwrap() {
                AtriumRequest::CheckToken { token } => {
                    let reply = user(&token).map_or_else(
                        || Reply::Error("invalid_token".into()),
                        |user| {
                            Reply::Ok(TokenInfo {
                                user,
                                client_id: "mcp_test".into(),
                                epoch: 0,
                                expires_at: penates_core::now() + 3600,
                            })
                        },
                    );
                    write_message(&mut stream, &reply).await.unwrap();
                }
                AtriumRequest::Exchange { .. } => {
                    let grant = Grant {
                        user: user("ann").unwrap(),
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
    principals: Arc<rustical_store_sqlite::SqlitePrincipalStore>,
    cal_store: Arc<rustical_store_sqlite::SqliteCalendarStore>,
    addr_store: Arc<rustical_store_sqlite::SqliteAddressbookStore>,
    _dir: tempfile::TempDir,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Drop for Ctx {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

async fn setup() -> Ctx {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("rustical.sqlite3");
    let db_url = db_path.to_str().unwrap().to_owned();
    let (_, _, dav_push_store, _, _recv) = get_data_stores(
        true,
        &DataStoreConfig::Sqlite(SqliteDataStoreConfig {
            db_url: db_url.clone(),
            run_repairs: true,
            skip_broken: false,
        }),
    )
    .await
    .unwrap();
    let pool = rustical_store_sqlite::create_db_pool(&db_url, false)
        .await
        .unwrap();
    let (send, _) = tokio::sync::mpsc::channel(1000);
    let cal_store = Arc::new(rustical_store_sqlite::SqliteCalendarStore::new(
        pool.clone(),
        send.clone(),
        false,
    ));
    let addr_store = Arc::new(rustical_store_sqlite::SqliteAddressbookStore::new(
        pool.clone(),
        send,
        false,
    ));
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
        addr_store.clone(),
        cal_store.clone(),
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
    let app = penates.wrap(app, Some(mcp), None).unwrap();
    let atrium = fake_atrium(dir.path());
    Ctx {
        app,
        principals,
        cal_store,
        addr_store,
        _dir: dir,
        tasks: vec![push, atrium],
    }
}

impl Ctx {
    async fn calendar(&self, owner: &str, id: &str, tz: Option<&str>) {
        self.cal_store
            .insert_calendar(Calendar {
                meta: CalendarMetadata {
                    displayname: Some(format!("{owner} {id}")),
                    color: Some("#3366ff".into()),
                    ..Default::default()
                },
                principal: owner.into(),
                id: id.into(),
                timezone_id: tz.map(str::to_owned),
                push_topic: format!("{owner}-{id}"),
                components: vec![CalendarObjectType::Event, CalendarObjectType::Todo],
                ..Default::default()
            })
            .await
            .unwrap();
    }

    async fn addressbook(&self, owner: &str, id: &str) {
        self.addr_store
            .insert_addressbook(Addressbook {
                id: id.into(),
                principal: owner.into(),
                displayname: Some(format!("{owner} {id}")),
                description: None,
                deleted_at: None,
                synctoken: 0,
                push_topic: format!("ab-{owner}-{id}"),
            })
            .await
            .unwrap();
    }
}

async fn send(app: &axum::Router, req: Request) -> Response {
    app.clone().oneshot(req).await.unwrap()
}

async fn body_text(res: Response) -> String {
    String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap()
}

/// The JSON-RPC `result` of `method` sent with `token`.
async fn rpc(app: &axum::Router, token: &str, method: &str, params: Value) -> Value {
    let req = Request::post("/mcp")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(),
        ))
        .unwrap();
    let res = send(app, req).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value = serde_json::from_str(&body_text(res).await).unwrap();
    body["result"].clone()
}

/// A tool's structured result, or `Err` with its error text.
async fn call(app: &axum::Router, token: &str, tool: &str, args: Value) -> Result<Value, String> {
    let result = rpc(
        app,
        token,
        "tools/call",
        json!({"name": tool, "arguments": args}),
    )
    .await;
    if result["isError"] == json!(true) {
        Err(result["content"][0]["text"].as_str().unwrap().to_owned())
    } else {
        Ok(result["structuredContent"].clone())
    }
}

async fn ok(app: &axum::Router, token: &str, tool: &str, args: Value) -> Value {
    call(app, token, tool, args)
        .await
        .unwrap_or_else(|e| panic!("{tool} failed: {e}"))
}

fn titles(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|e| e["title"].as_str().unwrap())
        .collect()
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect()
}

const JANUARY: (&str, &str) = ("2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z");

async fn create(
    app: &axum::Router,
    token: &str,
    calendar: &str,
    title: &str,
    start: &str,
    end: &str,
) -> String {
    ok(
        app,
        token,
        "event_create",
        json!({"calendar_id": calendar, "title": title, "start": start, "end": end}),
    )
    .await["uid"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn tools_list_marks_reads_and_confirms_writes() {
    let ctx = setup().await;
    let res = send(
        &ctx.app,
        Request::post("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(res.headers().contains_key(header::WWW_AUTHENTICATE));
    let res = send(
        &ctx.app,
        Request::get("/.well-known/oauth-protected-resource/mcp")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let metadata: Value = serde_json::from_str(&body_text(res).await).unwrap();
    assert_eq!(metadata["resource"], "http://127.0.0.1:7105/mcp");

    let tools = rpc(&ctx.app, "ann", "tools/list", json!({})).await["tools"].clone();
    let reads = [
        "calendars_list",
        "addressbooks_list",
        "events_list",
        "event_get",
        "events_search",
        "free_busy",
        "contacts_search",
        "contact_get",
    ];
    let writes = [
        "event_create",
        "event_update",
        "event_delete",
        "contact_create",
        "contact_update",
    ];
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), reads.len() + writes.len());
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        if reads.contains(&name) {
            assert_eq!(tool["annotations"]["readOnlyHint"], json!(true), "{name}");
            assert!(tool.get("_meta").is_none(), "{name}");
        } else {
            assert!(writes.contains(&name), "{name}");
            assert_eq!(tool["annotations"]["readOnlyHint"], json!(false), "{name}");
            assert!(tool["_meta"]["penates/confirm"].is_string(), "{name}");
        }
    }
    assert!(
        call(
            &ctx.app,
            "ann",
            "events_list",
            json!({"start": JANUARY.0, "end": JANUARY.1, "extra": 1})
        )
        .await
        .unwrap_err()
        .contains("unknown field")
    );
    assert!(
        call(
            &ctx.app,
            "ann",
            "events_list",
            json!({"start": "2026-01-01T00:00:00Z", "end": "2026-06-01T00:00:00Z"})
        )
        .await
        .unwrap_err()
        .contains("92 days")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn users_see_only_their_own_and_shared_collections() {
    let ctx = setup().await;
    for token in ["ann", "bob", "cyd"] {
        ok(&ctx.app, token, "calendars_list", json!({})).await;
    }
    ctx.calendar("ann", "home", None).await;
    ctx.calendar("bob", "private", None).await;
    ctx.calendar("cyd", "family", None).await;
    ctx.addressbook("bob", "contacts").await;
    let a = &ctx.app;
    create(
        a,
        "ann",
        "ann/home",
        "Ann work",
        "2026-01-12T09:00:00Z",
        "2026-01-12T11:00:00Z",
    )
    .await;
    create(
        a,
        "ann",
        "ann/home",
        "Ann call",
        "2026-01-12T10:30:00Z",
        "2026-01-12T12:00:00Z",
    )
    .await;
    let bob_uid = create(
        a,
        "bob",
        "bob/private",
        "Bob secret",
        "2026-01-13T09:00:00Z",
        "2026-01-13T10:00:00Z",
    )
    .await;
    let cyd_uid = create(
        a,
        "cyd",
        "cyd/family",
        "Family dinner",
        "2026-01-14T18:00:00Z",
        "2026-01-14T20:00:00Z",
    )
    .await;
    let bob_contact = ok(
        a,
        "bob",
        "contact_create",
        json!({"addressbook_id": "bob/contacts", "name": "Zed Secret", "emails": ["zed@example.com"]}),
    )
    .await["uid"]
        .as_str()
        .unwrap()
        .to_owned();

    let range = json!({"start": JANUARY.0, "end": JANUARY.1});
    assert_eq!(
        ids(&ok(a, "ann", "calendars_list", json!({})).await["calendars"]),
        ["ann/home"]
    );
    let events = ok(a, "ann", "events_list", range.clone()).await;
    assert_eq!(titles(&events["events"]), ["Ann work", "Ann call"]);
    let not_found = Err("not found".to_owned());
    assert_eq!(
        call(
            a,
            "ann",
            "event_get",
            json!({"calendar_id": "bob/private", "uid": bob_uid})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "events_list",
            json!({"start": JANUARY.0, "end": JANUARY.1, "calendar_ids": ["bob/private"]})
        )
        .await,
        not_found
    );
    let found = ok(a, "ann", "events_search", json!({"query": "secret"})).await;
    assert_eq!(found["events"], json!([]));
    assert_eq!(
        call(
            a,
            "ann",
            "events_search",
            json!({"query": "secret", "calendar_ids": ["bob/private"]})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "free_busy",
            json!({"start": JANUARY.0, "end": JANUARY.1, "calendar_ids": ["bob/private"]})
        )
        .await,
        not_found
    );
    let busy = ok(a, "ann", "free_busy", range.clone()).await;
    assert_eq!(
        busy["busy"],
        json!([{"start": "2026-01-12T09:00:00Z", "end": "2026-01-12T12:00:00Z"}])
    );
    assert_eq!(
        call(a, "ann", "event_create", json!({"calendar_id": "bob/private", "title": "x", "start": "2026-01-13T09:00:00Z", "end": "2026-01-13T10:00:00Z"})).await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "event_update",
            json!({"calendar_id": "bob/private", "uid": bob_uid, "title": "x"})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "event_delete",
            json!({"calendar_id": "bob/private", "uid": bob_uid})
        )
        .await,
        not_found
    );
    assert_eq!(
        ok(a, "ann", "contacts_search", json!({"query": "zed"})).await["contacts"],
        json!([])
    );
    assert_eq!(
        ok(a, "ann", "addressbooks_list", json!({})).await["addressbooks"],
        json!([])
    );
    assert_eq!(
        call(
            a,
            "ann",
            "contact_get",
            json!({"addressbook_id": "bob/contacts", "uid": bob_contact})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "contact_create",
            json!({"addressbook_id": "bob/contacts", "name": "Mallory"})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "contact_update",
            json!({"addressbook_id": "bob/contacts", "uid": bob_contact, "name": "Mallory"})
        )
        .await,
        not_found
    );
    // Bob's event is untouched.
    assert_eq!(
        ok(
            a,
            "bob",
            "event_get",
            json!({"calendar_id": "bob/private", "uid": bob_uid})
        )
        .await["title"],
        "Bob secret"
    );

    // Cyd shares their calendars with Ann (RustiCal membership).
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let calendars = ok(a, "ann", "calendars_list", json!({})).await["calendars"].clone();
    assert_eq!(ids(&calendars), ["ann/home", "cyd/family"]);
    assert_eq!(calendars[1]["shared"], json!(true));
    assert_eq!(calendars[1]["holds"], "both");
    let events = ok(a, "ann", "events_list", range.clone()).await;
    assert_eq!(
        titles(&events["events"]),
        ["Ann work", "Ann call", "Family dinner"]
    );
    assert_eq!(
        ok(
            a,
            "ann",
            "event_get",
            json!({"calendar_id": "cyd/family", "uid": cyd_uid})
        )
        .await["title"],
        "Family dinner"
    );
    assert_eq!(
        titles(&ok(a, "ann", "events_search", json!({"query": "DINNER family"})).await["events"]),
        ["Family dinner"]
    );
    assert_eq!(
        ok(a, "ann", "free_busy", range).await["busy"][1],
        json!({"start": "2026-01-14T18:00:00Z", "end": "2026-01-14T20:00:00Z"})
    );
    // Still nothing of Bob's.
    assert_eq!(
        ok(a, "ann", "events_search", json!({"query": "secret"})).await["events"],
        json!([])
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn weekly_events_expand_in_the_range() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.calendar("ann", "paris", Some("Europe/Paris")).await;
    let a = &ctx.app;
    let uid = ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/home", "title": "Swim", "start": "2026-01-05T09:00:00Z",
               "end": "2026-01-05T10:00:00Z", "rrule": "FREQ=WEEKLY;COUNT=10", "location": "Pool, lane 2"}),
    )
    .await["uid"]
        .as_str()
        .unwrap()
        .to_owned();
    let events = ok(
        a,
        "ann",
        "events_list",
        json!({"start": "2026-01-10T00:00:00Z", "end": "2026-02-01T00:00:00Z"}),
    )
    .await["events"]
        .clone();
    let starts: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["start"].as_str().unwrap())
        .collect();
    assert_eq!(
        starts,
        [
            "2026-01-12T09:00:00Z",
            "2026-01-19T09:00:00Z",
            "2026-01-26T09:00:00Z"
        ]
    );
    assert_eq!(events[0]["end"], "2026-01-12T10:00:00Z");
    assert_eq!(events[0]["uid"], uid.as_str());
    assert_eq!(events[0]["recurrence_id"], "2026-01-12T09:00:00Z");
    assert_eq!(events[0]["location"], "Pool, lane 2");
    let limited = ok(
        a,
        "ann",
        "events_list",
        json!({"start": "2026-01-10T00:00:00Z", "end": "2026-02-01T00:00:00Z", "limit": 2}),
    )
    .await;
    assert_eq!(limited["events"].as_array().unwrap().len(), 2);
    assert_eq!(limited["truncated"], json!(true));
    let detail = ok(
        a,
        "ann",
        "event_get",
        json!({"calendar_id": "ann/home", "uid": uid}),
    )
    .await;
    assert_eq!(detail["rrule"], "FREQ=WEEKLY;COUNT=10");
    // Ten occurrences from January 5: none after March 9.
    let late = ok(
        a,
        "ann",
        "events_list",
        json!({"start": "2026-03-10T00:00:00Z", "end": "2026-04-01T00:00:00Z"}),
    )
    .await;
    assert_eq!(late["events"], json!([]));

    // A calendar with a time zone keeps the wall time across the DST change.
    ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/paris", "title": "Choir", "start": "2026-03-23T19:00:00+01:00",
               "end": "2026-03-23T21:00:00+01:00", "rrule": "FREQ=WEEKLY"}),
    )
    .await;
    let events = ok(
        a,
        "ann",
        "events_list",
        json!({"start": "2026-03-20T00:00:00Z", "end": "2026-04-05T00:00:00Z", "calendar_ids": ["ann/paris"]}),
    )
    .await["events"]
        .clone();
    let starts: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["start"].as_str().unwrap())
        .collect();
    assert_eq!(
        starts,
        ["2026-03-23T19:00:00+01:00", "2026-03-30T19:00:00+02:00"]
    );

    // All-day events give their first and last day.
    ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/home", "title": "Trip", "all_day": true, "start": "2026-02-02", "end": "2026-02-04"}),
    )
    .await;
    let trip = ok(
        a,
        "ann",
        "events_search",
        json!({"query": "trip", "start": "2026-02-01T00:00:00Z", "end": "2026-03-01T00:00:00Z"}),
    )
    .await["events"][0]
        .clone();
    assert_eq!(
        (
            trip["start"].as_str(),
            trip["end"].as_str(),
            trip["all_day"].as_bool()
        ),
        (Some("2026-02-02"), Some("2026-02-04"), Some(true))
    );
    // Single occurrences cannot be edited.
    assert!(
        call(a, "ann", "event_update", json!({"calendar_id": "ann/home", "uid": uid, "recurrence_id": "2026-01-12T09:00:00Z", "title": "x"}))
            .await
            .unwrap_err()
            .contains("single occurrence")
    );
}

/// Runs the Atrium redirect dance and returns Ann's session cookie.
async fn sign_in(app: &axum::Router) -> String {
    let get = |uri: String, cookie: Option<String>| {
        let mut req = Request::get(uri).header(header::HOST, "127.0.0.1:7105");
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        req.body(Body::empty()).unwrap()
    };
    let cookie_of = |res: &Response, name: &str| {
        res.headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with(&format!("{name}=")))
            .and_then(|v| v.split(';').next())
            .unwrap()
            .to_owned()
    };
    let res = send(app, get("/auth/login?next=/frontend/user".into(), None)).await;
    let authorize: reqwest::Url = res.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    let state = authorize
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    let login = cookie_of(&res, "__Host-diarium-login");
    let res = send(
        app,
        get(format!("/auth/callback?code=c&state={state}"), Some(login)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    cookie_of(&res, "__Host-diarium")
}

/// The `sync-collection` REPORT on Ann's home calendar: hrefs with their status, and the
/// new sync token.
async fn sync(app: &axum::Router, cookie: &str, token: &str) -> (String, String) {
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<d:sync-collection xmlns:d="DAV:"><d:sync-token>{token}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#
    );
    let req = Request::builder()
        .method(Method::from_bytes(b"REPORT").unwrap())
        .uri("/caldav/principal/ann/home")
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/xml")
        .header("Depth", "1")
        .body(Body::from(body))
        .unwrap();
    let res = send(app, req).await;
    assert_eq!(res.status(), StatusCode::MULTI_STATUS);
    let text = body_text(res).await;
    let new_token = text
        .split("sync-token>")
        .nth(1)
        .and_then(|s| s.split('<').next())
        .unwrap()
        .to_owned();
    (text, new_token)
}

#[tokio::test(flavor = "multi_thread")]
async fn event_writes_show_in_dav_sync() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    let a = &ctx.app;
    let cookie = sign_in(a).await;
    let (_, token) = sync(a, &cookie, "").await;

    let created = ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/home", "title": "Dentist", "start": "2026-01-20T08:00:00Z",
               "end": "2026-01-20T08:30:00Z", "description": "Bring the card;\nfloor 2"}),
    )
    .await;
    let uid = created["uid"].as_str().unwrap().to_owned();
    let href = format!("/caldav/principal/ann/home/{uid}.ics");
    let (report, token) = sync(a, &cookie, &token).await;
    assert!(report.contains(&href), "{report}");
    assert_eq!(created["description"], "Bring the card;\nfloor 2");

    let moved = ok(
        a,
        "ann",
        "event_update",
        json!({"calendar_id": "ann/home", "uid": uid, "start": "2026-01-21T14:00:00Z"}),
    )
    .await;
    assert_eq!(moved["start"], "2026-01-21T14:00:00Z");
    assert_eq!(moved["end"], "2026-01-21T14:30:00Z");
    assert_eq!(moved["title"], "Dentist");
    assert_eq!(moved["description"], "Bring the card;\nfloor 2");
    let events = ok(
        a,
        "ann",
        "events_list",
        json!({"start": JANUARY.0, "end": JANUARY.1}),
    )
    .await;
    assert_eq!(events["events"][0]["start"], "2026-01-21T14:00:00Z");
    let (report, token) = sync(a, &cookie, &token).await;
    assert!(report.contains(&href), "{report}");
    let ics = ctx
        .cal_store
        .get_object("ann", "home", &uid, false)
        .await
        .unwrap()
        .get_ics()
        .to_owned();
    assert!(ics.contains("DTSTART:20260121T140000Z"), "{ics}");
    assert!(ics.contains("SEQUENCE:1"), "{ics}");

    let deleted = ok(
        a,
        "ann",
        "event_delete",
        json!({"calendar_id": "ann/home", "uid": uid}),
    )
    .await;
    assert_eq!(deleted["deleted"], uid.as_str());
    let events = ok(
        a,
        "ann",
        "events_list",
        json!({"start": JANUARY.0, "end": JANUARY.1}),
    )
    .await;
    assert_eq!(events["events"], json!([]));
    let (report, _) = sync(a, &cookie, &token).await;
    assert!(report.contains(&href) && report.contains("404"), "{report}");
    assert_eq!(
        call(
            a,
            "ann",
            "event_get",
            json!({"calendar_id": "ann/home", "uid": uid})
        )
        .await,
        Err("not found".to_owned())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_create_search_get_update() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.addressbook("ann", "contacts").await;
    let a = &ctx.app;
    assert_eq!(
        ids(&ok(a, "ann", "addressbooks_list", json!({})).await["addressbooks"]),
        ["ann/contacts"]
    );
    let created = ok(
        a,
        "ann",
        "contact_create",
        json!({"addressbook_id": "ann/contacts", "name": "Marie Curie", "emails": ["marie@example.org"],
               "phones": ["+33 1 23 45 67 89"], "org": "Institut du Radium", "note": "Two prizes"}),
    )
    .await;
    let uid = created["uid"].as_str().unwrap().to_owned();
    assert_eq!(created["name"], "Marie Curie");
    ok(
        a,
        "ann",
        "contact_create",
        json!({"addressbook_id": "ann/contacts", "name": "Pierre Curie"}),
    )
    .await;

    let names = |v: &Value| -> Vec<String> {
        v["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        names(&ok(a, "ann", "contacts_search", json!({"query": "curie"})).await).len(),
        2
    );
    assert_eq!(
        names(&ok(a, "ann", "contacts_search", json!({"query": "radium"})).await),
        ["Marie Curie"]
    );
    assert_eq!(
        names(
            &ok(
                a,
                "ann",
                "contacts_search",
                json!({"query": "marie@example"})
            )
            .await
        ),
        ["Marie Curie"]
    );
    assert_eq!(
        names(&ok(a, "ann", "contacts_search", json!({"query": "0123456789"})).await),
        Vec::<String>::new()
    );
    assert_eq!(
        names(&ok(a, "ann", "contacts_search", json!({"query": "4567"})).await),
        ["Marie Curie"]
    );
    assert_eq!(
        ok(
            a,
            "ann",
            "contacts_search",
            json!({"query": "curie", "limit": 1})
        )
        .await["truncated"],
        json!(true)
    );

    let contact = ok(
        a,
        "ann",
        "contact_get",
        json!({"addressbook_id": "ann/contacts", "uid": uid}),
    )
    .await;
    assert_eq!(contact["emails"], json!(["marie@example.org"]));
    assert_eq!(contact["phones"], json!(["+33 1 23 45 67 89"]));
    assert_eq!(contact["org"], "Institut du Radium");
    assert!(
        contact["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "NOTE" && f["value"] == "Two prizes")
    );

    let updated = ok(
        a,
        "ann",
        "contact_update",
        json!({"addressbook_id": "ann/contacts", "uid": uid, "name": "Marie Skłodowska-Curie",
               "emails": ["marie@example.org", "msc@example.org"], "org": ""}),
    )
    .await;
    assert_eq!(updated["name"], "Marie Skłodowska-Curie");
    assert_eq!(
        updated["emails"],
        json!(["marie@example.org", "msc@example.org"])
    );
    assert_eq!(updated["phones"], json!(["+33 1 23 45 67 89"]));
    assert_eq!(updated["org"], Value::Null);
    let contact = ok(
        a,
        "ann",
        "contact_get",
        json!({"addressbook_id": "ann/contacts", "uid": uid}),
    )
    .await;
    assert!(
        contact["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "NOTE" && f["value"] == "Two prizes")
    );
    assert!(
        call(
            a,
            "ann",
            "contact_create",
            json!({"addressbook_id": "ann/contacts", "name": "X", "emails": ["not an email"]})
        )
        .await
        .unwrap_err()
        .contains("not an email")
    );
}
