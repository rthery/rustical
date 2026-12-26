//! `/mcp` in Penates mode: calendars, events and contacts as the token's user.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use axum::body::{Body, to_bytes};
use axum::extract::{ConnectInfo, Request};
use axum::response::Response;
use http::{Method, StatusCode, header};
use penates_core::auth::{
    self, AtriumConfig, AtriumRequest, Grant, Push, Reply, Role, TokenInfo, User, UserState,
    bind_socket, read_message, socket_path, write_message,
};
use penates_core::http::FromProxy;
use penates_core::search::{Ask, Hit, Hits, Kind, MAX_HITS};
use rustical::app::make_app;
use rustical::config::{DataStoreConfig, NextcloudLoginConfig, SqliteDataStoreConfig};
use rustical::get_data_stores;
use rustical_caldav::CalDavConfig;
use rustical_frontend::FrontendConfig;
use rustical_ical::{AddressObject, CalendarObject, CalendarObjectType};
use rustical_penates::{NuntiumConfig, Penates};
use rustical_store::auth::AuthenticationProvider;
use rustical_store::{
    Addressbook, AddressbookWriteStore, Calendar, CalendarMetadata, CalendarReadStore,
    CalendarWriteStore,
};
use serde_json::{Value, json};
use tower::ServiceExt;

#[path = "penates_mcp/contacts.rs"]
mod contacts;
#[path = "penates_mcp/pages.rs"]
mod pages;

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
                        fresh: false,
                        device: None,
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

/// What Nuntium's socket was asked, and what it holds.
#[derive(Default)]
struct Mail {
    sent: Vec<Value>,
    inbox: Vec<Value>,
    refusal: Option<&'static str>,
    /// The answer for Bob's address instead of it.
    bob: Option<&'static str>,
    /// Nuntium left some mail out.
    incomplete: bool,
}

/// Nuntium's socket: every user's mailbox is `<name>@example.org`.
fn fake_nuntium(dir: &Path, mail: Arc<Mutex<Mail>>) -> tokio::task::JoinHandle<()> {
    let listener = bind_socket(&socket_path(dir, "nuntium")).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request: Value = read_message(&mut stream).await.unwrap();
            let reply = {
                let mut mail = mail.lock().unwrap();
                match request["op"].as_str().unwrap() {
                    "itip_address" if request["user_id"] == 1 => {
                        Reply::Ok(json!("Ann@example.org"))
                    }
                    "itip_address" => mail.bob.map_or_else(
                        || Reply::Ok(json!("bob@example.org")),
                        |error| Reply::Error(error.into()),
                    ),
                    "list_itip" if request["args"]["complete"] == true => Reply::Ok(json!({
                        "invitations": mail.inbox,
                        "complete": !mail.incomplete,
                    })),
                    "send_itip" => {
                        if let Some(refusal) = mail.refusal {
                            Reply::Error(refusal.into())
                        } else {
                            mail.sent.push(request["args"].clone());
                            Reply::Ok(json!({"message_id": "x", "saved_to_sent": true}))
                        }
                    }
                    _ => Reply::Error("not_allowed".into()),
                }
            };
            write_message(&mut stream, &reply).await.unwrap();
        }
    })
}

struct Ctx {
    penates: Arc<Penates<rustical_store_sqlite::SqlitePrincipalStore>>,
    mail: Arc<Mutex<Mail>>,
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
    setup_in(None).await
}

/// In a household of the time zone `home`.
async fn setup_in(home: Option<chrono_tz::Tz>) -> Ctx {
    let nuntium = NuntiumConfig {
        uid: penates_core::effective_uid(),
        household_addresses: vec!["Ann.Work@Example.com".into()],
    };
    setup_with(home, Some(nuntium)).await
}

async fn setup_with(home: Option<chrono_tz::Tz>, nuntium: Option<NuntiumConfig>) -> Ctx {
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
    let penates = Arc::new(
        Penates::new(db, atrium, principals.clone(), ORIGIN)
            .unwrap()
            .with_nuntium(nuntium)
            .with_timezone(home),
    );
    penates.serve_search(addr_store.clone(), cal_store.clone());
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
    let pages = penates.agenda(addr_store.clone(), cal_store.clone());
    let contacts = penates.contacts(addr_store.clone(), cal_store.clone());
    let app = penates
        .wrap(
            app.layer(axum::Extension(pages))
                .layer(axum::Extension(contacts)),
            Some(mcp),
        )
        .unwrap();
    let atrium = fake_atrium(dir.path());
    let mail = Arc::new(Mutex::new(Mail::default()));
    let nuntium = fake_nuntium(dir.path(), Arc::clone(&mail));
    Ctx {
        penates,
        mail,
        app,
        principals,
        cal_store,
        addr_store,
        _dir: dir,
        tasks: vec![push, atrium, nuntium],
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

fn placeholders(text: &str) -> Vec<&str> {
    let mut names: Vec<_> = text
        .split('{')
        .skip(1)
        .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
        .collect();
    names.sort_unstable();
    names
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
        "invitations_list",
    ];
    let writes = [
        "event_create",
        "event_update",
        "event_delete",
        "contact_create",
        "contact_update",
        "invitation_send",
        "invitation_respond",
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
            let confirm = tool["_meta"]["penates/confirm"].as_str().unwrap();
            let french = &tool["_meta"]["penates/fr"];
            let title = french["title"].as_str().expect(name);
            let french = french["confirm"].as_str().expect(name);
            assert!(title.chars().count() <= 80, "{name}");
            assert!(french.chars().count() <= 200, "{name}");
            assert!(!title.contains(char::is_control), "{name}");
            assert!(!french.contains(char::is_control), "{name}");
            assert_eq!(placeholders(french), placeholders(confirm), "{name}");
            let open_world = name.starts_with("invitation_");
            assert_eq!(
                tool["annotations"]["openWorldHint"],
                json!(open_world),
                "{name}"
            );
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
    let no_calendar =
        Err("no such calendar: leave calendar_ids out to read all of them".to_owned());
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
        no_calendar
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
        no_calendar
    );
    assert_eq!(
        call(
            a,
            "ann",
            "free_busy",
            json!({"start": JANUARY.0, "end": JANUARY.1, "calendar_ids": ["bob/private"]})
        )
        .await,
        no_calendar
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
            json!({"calendar_id": "bob/private", "uid": bob_uid, "current_title": "x", "title": "x"})
        )
        .await,
        not_found
    );
    assert_eq!(
        call(
            a,
            "ann",
            "event_delete",
            json!({"calendar_id": "bob/private", "uid": bob_uid, "current_title": "x"})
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
            json!({"addressbook_id": "bob/contacts", "uid": bob_contact, "current_name": "x", "name": "Mallory"})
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
        call(a, "ann", "event_update", json!({"calendar_id": "ann/home", "uid": uid, "current_title": "x", "recurrence_id": "2026-01-12T09:00:00Z", "title": "x"}))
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
        json!({"calendar_id": "ann/home", "uid": uid, "current_title": "Dentist", "start": "2026-01-21T14:00:00Z"}),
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
        json!({"calendar_id": "ann/home", "uid": uid, "current_title": "Dentist"}),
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
        ["Marie Curie"]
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
        json!({"addressbook_id": "ann/contacts", "uid": uid, "current_name": "Marie Curie", "name": "Marie Skłodowska-Curie",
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

/// An event of Ann's with two guests, as a phone writes it.
const DINNER: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Phone//EN\r\n\
BEGIN:VEVENT\r\nUID:dinner-1\r\nDTSTAMP:20260101T080000Z\r\n\
DTSTART;TZID=Europe/Paris:20350612T193000\r\nDTEND;TZID=Europe/Paris:20350612T220000\r\n\
SUMMARY:Dinner\\, at home\r\nLOCATION:Kitchen\r\nSEQUENCE:2\r\n\
ORGANIZER;CN=Ann:mailto:ann@example.org\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:ann@example.org\r\n\
ATTENDEE;CN=Bob;X-PHONE=1;PARTSTAT=NEEDS-ACTION:mailto:Bob@example.net\r\n\
ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:cyd@example.net\r\n\
X-PRIVATE:secret\r\nCOMMENT:for me\r\n\
BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nDESCRIPTION:buy wine\r\nEND:VALARM\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";
const DINNER_START: &str = "2035-06-12T19:30:00+02:00";

async fn put(app: &axum::Router, cookie: &str, uid: &str, ics: &str) {
    put_in(app, cookie, "ann/home", uid, ics).await;
}

/// Returns the ETag of the answer.
async fn put_in(
    app: &axum::Router,
    cookie: &str,
    calendar: &str,
    uid: &str,
    ics: &str,
) -> Option<String> {
    let req = Request::put(format!("/caldav/principal/{calendar}/{uid}.ics"))
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "text/calendar")
        .header(header::ORIGIN, ORIGIN)
        .body(Body::from(ics.to_owned()))
        .unwrap();
    let res = send(app, req).await;
    assert!(res.status().is_success(), "{}", res.status());
    let etag = res.headers().get(header::ETAG)?;
    Some(etag.to_str().unwrap().to_owned())
}

impl Ctx {
    /// Ann signed in with her calendar; returns her cookie.
    async fn ann(&self) -> String {
        ok(&self.app, "ann", "calendars_list", json!({})).await;
        self.calendar("ann", "home", None).await;
        sign_in(&self.app).await
    }

    /// The live object `uid` of Ann's calendar: its id and text.
    async fn find(&self, uid: &str) -> Option<(String, String)> {
        let objects = self.cal_store.get_objects("ann", "home").await.unwrap();
        objects
            .into_iter()
            .find(|(_, o)| o.get_uid() == uid)
            .map(|(id, o)| (id, o.get_ics().replace("\r\n ", "")))
    }

    async fn stored(&self, uid: &str) -> String {
        self.find(uid).await.unwrap().1
    }

    fn sent(&self) -> Vec<Value> {
        self.mail.lock().unwrap().sent.clone()
    }

    fn receive(&self, from: &str, method: &str, ics: &str) -> String {
        let mut mail = self.mail.lock().unwrap();
        let id = format!("m{}", mail.inbox.len());
        // Newest first, as Nuntium lists them.
        mail.inbox.insert(
            0,
            json!({"id": id, "date": "2026-12-20T10:00:00Z", "from": from, "method": method, "ics": ics, "from_verified": true}),
        );
        id
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invitation_leaves_only_from_the_tool() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    put(a, &cookie, "dinner-1", &DINNER.replace("Kitchen", "Garden")).await;
    ok(
        a,
        "ann",
        "event_update",
        json!({"calendar_id": "ann/home", "uid": "dinner-1", "current_title": "Dinner, at home", "location": "Terrace"}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 0);

    let args = |change: Value| {
        let mut args = json!({
            "calendar_id": "ann/home", "uid": "dinner-1", "kind": "invitation",
            "title": "Dinner, at home", "start": DINNER_START, "end": "2035-06-12T22:00:00+02:00",
        "location": "Terrace", "recipients": ["bob@example.net"],
        });
        for (k, v) in change.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    for (change, reason) in [
        (json!({"title": "Lunch"}), "must be the event's"),
        (
            json!({"start": "2035-06-12T19:30:00Z"}),
            "must be the event's",
        ),
        (
            json!({"recipients": ["bob@example.net", "eve@example.net"]}),
            "not a guest",
        ),
        (json!({"recipients": ["ann@example.org"]}), "not a guest"),
        (json!({"recipients": []}), "recipients"),
        (
            json!({"recipients": ["bob@example.net\r\nBcc: x@y"]}),
            "plain email",
        ),
        (json!({"kind": "cancellation"}), "still planned"),
    ] {
        let refused = call(a, "ann", "invitation_send", args(change))
            .await
            .unwrap_err();
        assert!(refused.contains(reason), "{refused}");
    }
    // Bob reads Ann's calendar as a member, but the event is not his.
    assert!(
        call(a, "bob", "invitation_send", args(json!({})))
            .await
            .is_err()
    );
    assert_eq!(ctx.sent().len(), 0);

    let sent = ok(
        a,
        "ann",
        "invitation_send",
        args(json!({"start": "2035-06-12T17:30:00Z"})),
    )
    .await;
    assert_eq!(sent["sent"], json!(true));
    let mail = ctx.sent().remove(0);
    assert_eq!(mail["method"], "REQUEST");
    assert_eq!(mail["recipients"], json!(["bob@example.net"]));
    let ics = mail["ics"].as_str().unwrap().replace("\r\n ", "");
    for part in [
        "METHOD:REQUEST\r\n",
        "UID:dinner-1",
        "SEQUENCE:3",
        "LOCATION:Terrace",
        "BEGIN:VTIMEZONE",
        "TZID:Europe/Paris",
        "DTSTART;TZID=Europe/Paris:20350612T193000",
        "ORGANIZER;CN=Ann:mailto:ann@example.org",
        "ATTENDEE;CN=Bob;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:Bob@example.net",
    ] {
        assert!(ics.contains(part), "{part} missing in {ics}");
    }
    for private in ["VALARM", "buy wine", "X-PRIVATE", "X-PHONE", "COMMENT"] {
        assert!(!ics.contains(private), "{private} in {ics}");
    }
    assert!(!ics.contains("20260101T080000Z"), "{ics}");

    ok(
        a,
        "ann",
        "event_delete",
        json!({"calendar_id": "ann/home", "uid": "dinner-1", "current_title": "Dinner, at home"}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 1);
    assert!(
        call(a, "ann", "invitation_send", args(json!({})))
            .await
            .unwrap_err()
            .contains("cancelled or deleted")
    );
    ok(
        a,
        "ann",
        "invitation_send",
        args(json!({"kind": "cancellation"})),
    )
    .await;
    let mail = ctx.sent().remove(1);
    assert_eq!(mail["method"], "CANCEL");
    let ics = mail["ics"].as_str().unwrap();
    assert!(
        ics.contains("METHOD:CANCEL")
            && ics.contains("STATUS:CANCELLED")
            && ics.contains("SEQUENCE:4"),
        "{ics}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_send_without_an_answer_is_not_called_a_failure() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    put(&ctx.app, &cookie, "dinner-1", DINNER).await;
    let args = json!({
        "calendar_id": "ann/home", "uid": "dinner-1", "kind": "invitation",
        "title": "Dinner, at home", "start": DINNER_START, "end": "2035-06-12T22:00:00+02:00",
        "location": "Kitchen", "recipients": ["bob@example.net"],
    });
    ctx.mail.lock().unwrap().refusal = Some("timed_out");
    let sent = ok(&ctx.app, "ann", "invitation_send", args.clone()).await;
    assert_eq!(sent["sent"], "unknown");
    ctx.mail.lock().unwrap().refusal = Some("too many invitations today: nothing was sent");
    let refused = call(&ctx.app, "ann", "invitation_send", args)
        .await
        .unwrap_err();
    assert!(refused.contains("nothing was sent"), "{refused}");
}

/// Bob's answer to the dinner.
fn answer(partstat: &str, sequence: u32, stamp: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Mail//EN\r\nMETHOD:REPLY\r\nBEGIN:VEVENT\r\n\
         UID:dinner-1\r\nDTSTAMP:{stamp}\r\nSEQUENCE:{sequence}\r\nORGANIZER:mailto:ann@example.org\r\n\
         ATTENDEE;PARTSTAT={partstat}:mailto:bob@example.net\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guests_answer_updates_their_status_once() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    let before = ctx.stored("dinner-1").await;
    let list = || ok(a, "ann", "invitations_list", json!({}));

    // Someone else's mail, a stranger, an answer to an older version, a date in the future.
    ctx.receive(
        "eve@example.net",
        "REPLY",
        &answer("DECLINED", 2, "20260102T080000Z"),
    );
    ctx.receive(
        "eve@example.net",
        "REPLY",
        &answer("DECLINED", 2, "20260102T080000Z").replace("bob@", "eve@"),
    );
    ctx.receive(
        "bob@example.net",
        "REPLY",
        &answer("DECLINED", 2, "20990102T080000Z"),
    );
    assert_eq!(list().await["answers"], json!([]));
    ctx.receive(
        "bob@example.net",
        "REPLY",
        &answer("DECLINED", 1, "20260102T080000Z"),
    );
    assert_eq!(list().await["answers"][0]["applied"], json!(false));
    assert_eq!(ctx.stored("dinner-1").await, before);

    ctx.mail.lock().unwrap().inbox.clear();
    // Delivered in the wrong order: the later answer stands.
    ctx.receive(
        "Bob@example.net",
        "REPLY",
        &answer("ACCEPTED", 2, "20260104T080000Z"),
    );
    ctx.receive(
        "bob@example.net",
        "REPLY",
        &answer("TENTATIVE", 2, "20260103T080000Z"),
    );
    let listed = list().await;
    assert_eq!(listed["answers"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["answers"][0]["answer"], "accepted");
    let after = ctx.stored("dinner-1").await;
    assert!(
        after.contains("PARTSTAT=ACCEPTED;X-PENATES-REPLY=20260104T080000Z;X-PENATES-TIMES="),
        "{after}"
    );
    assert!(
        after.contains("PARTSTAT=NEEDS-ACTION:mailto:cyd@example.net"),
        "{after}"
    );
    assert!(
        after.contains("buy wine") && after.contains("X-PRIVATE:secret"),
        "{after}"
    );
    let shown = ok(
        a,
        "ann",
        "event_get",
        json!({"calendar_id": "ann/home", "uid": "dinner-1"}),
    )
    .await;
    assert_eq!(shown["attendees"][1]["status"], "ACCEPTED");
    assert_eq!(list().await["answers"], json!([]));
    assert_eq!(ctx.stored("dinner-1").await, after);
    assert_eq!(ctx.sent().len(), 0);
}

/// Bob invites Ann.
const LUNCH: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Mail//EN\r\nMETHOD:REQUEST\r\n\
BEGIN:VEVENT\r\nUID:lunch-1\r\nDTSTAMP:20260101T080000Z\r\nDTSTART:20350701T100000Z\r\n\
DTEND:20350701T110000Z\r\nSUMMARY:Lunch\r\nSEQUENCE:0\r\nATTACH:https://evil.example/x\r\n\
ORGANIZER;CN=Bob:mailto:bob@example.net\r\n\
ATTENDEE;RSVP=TRUE;PARTSTAT=NEEDS-ACTION:mailto:ann@example.org\r\n\
ATTENDEE;PARTSTAT=ACCEPTED:mailto:bob@example.net\r\n\
BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n\
END:VEVENT\r\nEND:VCALENDAR\r\n";

fn respond(id: &str, answer: &str) -> Value {
    json!({"id": id, "calendar_id": "ann/home", "answer": answer, "title": "Lunch",
           "start": "2035-07-01T10:00:00Z", "end": "2035-07-01T11:00:00Z",
           "organizer": "bob@example.net", "sent_by": "bob@example.net"})
}

#[tokio::test(flavor = "multi_thread")]
async fn an_accepted_invitation_lands_in_the_calendar() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    let list = || ok(a, "ann", "invitations_list", json!({"since": "2026-12-01"}));
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    ctx.receive(
        "eve@example.net",
        "REQUEST",
        &LUNCH
            .replace("ann@example.org", "cyd@example.net")
            .replace("lunch-1", "other"),
    );
    ctx.receive(
        "eve@example.net",
        "REQUEST",
        "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\n",
    );
    let listed = list().await;
    assert_eq!(listed["open"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["unreadable"], 2);
    let open = &listed["open"][0];
    assert_eq!(
        (&open["id"], &open["title"], &open["organizer"]),
        (&json!(id), &json!("Lunch"), &json!("bob@example.net"))
    );
    assert_eq!(open["start"], "2035-07-01T10:00:00Z");

    for (key, wrong) in [
        ("title", "Party"),
        ("start", "2035-07-02T10:00:00Z"),
        ("organizer", "eve@example.net"),
        ("sent_by", "eve@example.net"),
        ("end", "2035-07-01T12:00:00Z"),
        ("location", "Elsewhere"),
    ] {
        let mut args = respond(&id, "accepted");
        args[key] = json!(wrong);
        assert!(
            call(a, "ann", "invitation_respond", args).await.is_err(),
            "{key}"
        );
    }
    ctx.mail.lock().unwrap().refusal = Some("the mail server cannot be reached");
    assert!(
        call(a, "ann", "invitation_respond", respond(&id, "accepted"))
            .await
            .is_err()
    );
    ctx.mail.lock().unwrap().refusal = None;
    assert_eq!(list().await["open"].as_array().unwrap().len(), 1);
    assert!(ctx.find("lunch-1").await.is_none());

    let done = ok(a, "ann", "invitation_respond", respond(&id, "accepted")).await;
    assert_eq!(
        (&done["sent"], &done["answer"]),
        (&json!(true), &json!("accepted"))
    );
    let mail = ctx.sent().remove(0);
    assert_eq!(mail["method"], "REPLY");
    assert_eq!(mail["recipients"], json!(["bob@example.net"]));
    let ics = mail["ics"].as_str().unwrap();
    assert!(
        ics.contains("ATTENDEE;PARTSTAT=ACCEPTED:mailto:ann@example.org"),
        "{ics}"
    );
    assert_eq!(ics.matches("ATTENDEE").count(), 1, "{ics}");
    let stored = ctx.stored("lunch-1").await;
    assert!(
        stored.contains("PARTSTAT=ACCEPTED:mailto:ann@example.org"),
        "{stored}"
    );
    for foreign in ["METHOD", "VALARM", "ATTACH", "RSVP"] {
        assert!(!stored.contains(foreign), "{foreign} in {stored}");
    }
    assert_eq!(list().await["open"], json!([]));

    // Ann adds an alarm, Bob moves the lunch, Ann declines.
    let alarm = "CATEGORIES:Friends\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nDESCRIPTION:go\r\nEND:VALARM\r\nEND:VEVENT";
    let (object_id, copy) = ctx.find("lunch-1").await.unwrap();
    put(a, &cookie, &object_id, &copy.replace("END:VEVENT", alarm)).await;
    let moved = LUNCH
        .replace("SEQUENCE:0", "SEQUENCE:1")
        .replace("0701T1", "0702T1");
    let later = ctx.receive("bob@example.net", "REQUEST", &moved);
    let listed = list().await;
    assert_eq!(listed["open"][0]["id"], json!(later));
    assert_eq!(listed["open"][0]["changes_event_in"], "ann/home");
    let mut args = respond(&later, "declined");
    args["start"] = json!("2035-07-02T10:00:00Z");
    args["end"] = json!("2035-07-02T11:00:00Z");
    let moved_args = args.clone();
    ok(a, "ann", "invitation_respond", args).await;
    let stored = ctx.stored("lunch-1").await;
    for part in [
        "20350702T100000Z",
        "PARTSTAT=DECLINED:mailto:ann",
        "TRANSP:TRANSPARENT",
        "DESCRIPTION:go",
        "CATEGORIES:Friends",
    ] {
        assert!(stored.contains(part), "{part} missing in {stored}");
    }
    let old = call(a, "ann", "invitation_respond", respond(&id, "accepted"))
        .await
        .unwrap_err();
    assert!(old.contains("outdated"), "{old}");

    // Bob cancels: Ann is told, nothing is deleted. Eve cannot cancel for him.
    let cancel = moved
        .replace("METHOD:REQUEST", "METHOD:CANCEL")
        .replace("SEQUENCE:1", "SEQUENCE:2");
    ctx.receive("eve@example.net", "CANCEL", &cancel);
    assert_eq!(list().await["cancelled"], json!([]));
    ctx.receive("bob@example.net", "CANCEL", &cancel);
    assert_eq!(list().await["cancelled"][0]["uid"], "lunch-1");
    ctx.stored("lunch-1").await;

    let late = call(a, "ann", "invitation_respond", moved_args)
        .await
        .unwrap_err();
    assert!(late.contains("cancelled"), "{late}");

    // Deleted, then invited again.
    ok(
        a,
        "ann",
        "event_delete",
        json!({"calendar_id": "ann/home", "uid": "lunch-1", "current_title": "Lunch"}),
    )
    .await;
    let again = ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("SEQUENCE:0", "SEQUENCE:3"),
    );
    let done = ok(a, "ann", "invitation_respond", respond(&again, "tentative")).await;
    assert_eq!(done["answer"], "tentative", "{done}");
    assert!(
        ctx.stored("lunch-1")
            .await
            .contains("PARTSTAT=TENTATIVE:mailto:ann")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invitation_cannot_take_over_another_event() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    let before = ctx.stored("dinner-1").await;
    let id = ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("lunch-1", "dinner-1"),
    );
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["open"][0]["answerable"], json!(false));
    let refused = call(a, "ann", "invitation_respond", respond(&id, "accepted"))
        .await
        .unwrap_err();
    assert!(refused.contains("same id"), "{refused}");
    assert_eq!(ctx.sent().len(), 0);
    assert_eq!(ctx.stored("dinner-1").await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forged_change_neither_replaces_nor_hides_the_real_one() {
    let ctx = setup().await;
    ctx.ann().await;
    let a = &ctx.app;
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    let forged = LUNCH
        .replace("SEQUENCE:0", "SEQUENCE:999")
        .replace("0701T1", "0705T1");
    let eve = ctx.receive("eve@example.net", "REQUEST", &forged);
    let list = || ok(a, "ann", "invitations_list", json!({}));
    let listed = list().await;
    assert_eq!(listed["open"].as_array().unwrap().len(), 2, "{listed}");
    ok(a, "ann", "invitation_respond", respond(&id, "accepted")).await;
    let before = ctx.stored("lunch-1").await;

    let listed = list().await;
    assert_eq!(listed["open"][0]["sent_by"], "eve@example.net");
    assert_eq!(listed["open"][0]["answerable"], json!(false));
    let mut args = respond(&eve, "accepted");
    args["start"] = json!("2035-07-05T10:00:00Z");
    args["end"] = json!("2035-07-05T11:00:00Z");
    args["sent_by"] = json!("eve@example.net");
    let refused = call(a, "ann", "invitation_respond", args)
        .await
        .unwrap_err();
    assert!(
        refused.contains("not by the event's organizer"),
        "{refused}"
    );
    assert_eq!(ctx.stored("lunch-1").await, before);
    assert_eq!(ctx.sent().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_calendar_service_can_change_what_it_mailed() {
    let ctx = setup().await;
    ctx.ann().await;
    let a = &ctx.app;
    let mut args = respond(
        &ctx.receive("service@calendar.example", "REQUEST", LUNCH),
        "accepted",
    );
    args["sent_by"] = json!("service@calendar.example");
    ok(a, "ann", "invitation_respond", args.clone()).await;
    let later = LUNCH.replace("SEQUENCE:0", "SEQUENCE:1\r\nLOCATION:Park");
    args["id"] = json!(ctx.receive("service@calendar.example", "REQUEST", &later));
    args["location"] = json!("Park");
    ok(a, "ann", "invitation_respond", args).await;
    assert!(ctx.stored("lunch-1").await.contains("LOCATION:Park"));
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_invitations_carry_nothing_into_the_answer() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    let zone = "BEGIN:VTIMEZONE\r\nTZID:Europe/Paris\r\nSUMMARY:evil\r\nBEGIN:STANDARD\r\n\
                TZNAME:evil\r\nDTSTART:19700101T000000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0100\r\n\
                END:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID";
    for tzid in ["Europe/Paris", "Romance Standard Time", "Bob's own"] {
        let ics = LUNCH
            .replace("BEGIN:VEVENT\r\nUID", &zone.replace("Europe/Paris", tzid))
            .replace("lunch-1", tzid)
            .replace(
                "DTSTART:20350701T100000Z",
                &format!("DTSTART;TZID={tzid}:20350701T120000"),
            )
            .replace(
                "DTEND:20350701T110000Z",
                &format!("DTEND;TZID={tzid}:20350701T130000"),
            );
        ctx.receive("bob@example.net", "REQUEST", &ics);
    }
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    let open = listed["open"].as_array().unwrap();
    // Never a time computed from the mail's own rules.
    assert_eq!(
        (open.len(), &listed["unreadable"]),
        (2, &json!(1)),
        "{listed}"
    );
    for i in open {
        let mut args = respond(i["id"].as_str().unwrap(), "accepted");
        args["start"] = i["start"].clone();
        args["end"] = i["end"].clone();
        ok(a, "ann", "invitation_respond", args).await;
    }
    for mail in ctx.sent() {
        let ics = mail["ics"].as_str().unwrap();
        assert!(
            ics.contains("DTSTART;TZID=Europe/Paris:") && !ics.contains("evil"),
            "{ics}"
        );
    }

    // Read differently by each app, or slow to expand.
    ctx.mail.lock().unwrap().inbox.clear();
    ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("SEQUENCE:0", "SUMMARY:Party"),
    );
    ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("SEQUENCE:0", "RRULE:FREQ=SECONDLY"),
    );
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(
        (&listed["open"], &listed["unreadable"]),
        (&json!([]), &json!(2))
    );

    // The id of something that is not an event.
    let todo = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VTODO\r\nUID:lunch-1\r\n\
                DTSTAMP:20260101T080000Z\r\nSUMMARY:Mine\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
    put(a, &cookie, "lunch-1", todo).await;
    let sent = ctx.sent().len();
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    let refused = call(a, "ann", "invitation_respond", respond(&id, "accepted"))
        .await
        .unwrap_err();
    assert!(refused.contains("same id"), "{refused}");
    assert_eq!(ctx.sent().len(), sent);
    assert!(ctx.stored("lunch-1").await.contains("SUMMARY:Mine"));
}

#[tokio::test(flavor = "multi_thread")]
async fn dav_writes_with_a_session_come_from_our_pages_only() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let request = |origin: &str, body: String| {
        Request::put("/caldav/principal/ann/home/dinner-1.ics")
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "text/calendar")
            .header(header::ORIGIN, origin)
            .body(Body::from(body))
            .unwrap()
    };
    let res = send(&ctx.app, request("https://jellyfin.example", DINNER.into())).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let every_second = DINNER.replace("SEQUENCE:2", "RRULE:FREQ=SECONDLY");
    let res = send(&ctx.app, request(ORIGIN, every_second)).await;
    assert!(res.status().is_client_error(), "{}", res.status());
    assert!(ctx.find("dinner-1").await.is_none());

    let deep = "<C:comp-filter name=\"VEVENT\">".repeat(50_000);
    let req = Request::builder()
        .method("REPORT")
        .uri("/caldav/principal/ann/home")
        .header(header::COOKIE, &cookie)
        .body(Body::from(format!(
            "<C:calendar-query xmlns:C=\"urn:ietf:params:xml:ns:caldav\"><C:filter>{deep}"
        )))
        .unwrap();
    assert!(send(&ctx.app, req).await.status().is_client_error());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invitation_does_not_replace_the_trash() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "phone-name", DINNER).await;
    let gone =
        json!({"calendar_id": "ann/home", "uid": "dinner-1", "current_title": "Dinner, at home"});
    ok(a, "ann", "event_delete", gone).await;
    let id = ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("lunch-1", "dinner-1"),
    );
    let refused = call(a, "ann", "invitation_respond", respond(&id, "accepted"))
        .await
        .unwrap_err();
    assert!(refused.contains("the trash"), "{refused}");
    assert_eq!(ctx.sent().len(), 0);

    // The trashed event is found by its uid, whatever a phone named it.
    ok(
        a,
        "ann",
        "invitation_send",
        dinner("cancellation", &json!({})),
    )
    .await;
    assert_eq!(ctx.sent()[0]["method"], "CANCEL");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_card_names_every_changed_date() {
    let ctx = setup().await;
    ctx.ann().await;
    let a = &ctx.app;
    let date = |day: &str, title: &str, status: &str| {
        let event = LUNCH
            .split_once("BEGIN:VEVENT\r\n")
            .unwrap()
            .1
            .split_once("END:VCALENDAR")
            .unwrap()
            .0
            .replace("20350701T100000Z", &format!("2035{day}T140000Z"))
            .replace("20350701T110000Z", &format!("2035{day}T150000Z"))
            .replace("SUMMARY:Lunch", &format!("SUMMARY:{title}{status}"))
            .replace(
                "SEQUENCE:0",
                &format!("SEQUENCE:1\r\nRECURRENCE-ID:2035{day}T100000Z"),
            );
        format!("BEGIN:VEVENT\r\n{event}")
    };
    let head = LUNCH.split_once("BEGIN:VEVENT").unwrap().0;
    let mail = format!(
        "{head}{}{}END:VCALENDAR\r\n",
        date("0708", "Lunch", ""),
        date("0715", "Pay me", "\r\nSTATUS:CANCELLED"),
    );
    let id = ctx.receive("bob@example.net", "REQUEST", &mail);
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    let entry = &listed["open"][0];
    let dates = entry["changed_dates"].as_array().unwrap();
    assert_eq!(dates.len(), 2, "{listed}");
    let second = dates[1].as_str().unwrap();
    for part in ["2035-07-15", "Pay me", "14:00", "15:00", "cancelled"] {
        assert!(second.contains(part), "{part} missing in {second}");
    }

    let mut args = respond(&id, "accepted");
    for field in ["title", "start", "end", "repeats", "edited_occurrences"] {
        args[field] = entry[field].clone();
    }
    args["location"] = entry["location"].clone();
    args["changed_dates"] = json!([dates[0]]);
    let refused = call(a, "ann", "invitation_respond", args.clone())
        .await
        .unwrap_err();
    assert!(refused.contains("changed_dates must be"), "{refused}");
    assert_eq!(ctx.sent().len(), 0);
    args["changed_dates"] = entry["changed_dates"].clone();
    ok(a, "ann", "invitation_respond", args).await;
    assert_eq!(ctx.sent().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_are_stored_without_a_mail() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    let create = |attendees: Value| {
        json!({"calendar_id": "ann/home", "title": "Party", "start": "2035-06-12T20:00:00+02:00",
               "end": "2035-06-12T22:00:00+02:00", "attendees": attendees})
    };
    for (bad, why) in [
        (json!(["not an address"]), "plain email"),
        (json!(["bob@example.net\r\nSUMMARY:x"]), "plain email"),
        (json!(["ANN@example.org"]), "own address"),
        (json!(vec!["a@example.net"; 51]), "at most 50"),
    ] {
        let refused = call(a, "ann", "event_create", create(bad))
            .await
            .unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
    let guests = json!(["bob@example.net", "cyd@example.net", "Bob@example.net"]);
    let made = ok(a, "ann", "event_create", create(guests)).await;
    let uid = made["uid"].as_str().unwrap().to_owned();
    let stored = ctx.stored(&uid).await;
    assert!(
        stored.contains("ORGANIZER:mailto:ann@example.org"),
        "{stored}"
    );
    assert_eq!(stored.matches("ATTENDEE").count(), 2, "{stored}");
    assert_eq!(ctx.sent().len(), 0);

    // Bob answered; a new list keeps that and drops Cyd.
    let (object, ics) = ctx.find(&uid).await.unwrap();
    let answered = ics.replace(
        "PARTSTAT=NEEDS-ACTION:mailto:bob",
        "PARTSTAT=ACCEPTED:mailto:bob",
    );
    put(a, &cookie, &object, &answered).await;
    let change = |attendees: Value| json!({"calendar_id": "ann/home", "uid": uid, "current_title": "Party", "attendees": attendees});
    let list = json!(["bob@example.net", "dan@example.net"]);
    ok(a, "ann", "event_update", change(list)).await;
    let stored = ctx.stored(&uid).await;
    assert!(stored.contains("PARTSTAT=ACCEPTED:mailto:bob"), "{stored}");
    assert!(stored.contains("mailto:dan@example.net"), "{stored}");
    assert!(!stored.contains("cyd@"), "{stored}");
    assert_eq!(stored.matches("ORGANIZER").count(), 1, "{stored}");
    assert!(!stored.contains("SEQUENCE:1"), "{stored}");
    assert_eq!(ctx.sent().len(), 0);

    ok(
        a,
        "ann",
        "invitation_send",
        json!({"calendar_id": "ann/home", "uid": uid, "kind": "invitation", "title": "Party",
               "start": "2035-06-12T20:00:00+02:00", "end": "2035-06-12T22:00:00+02:00",
               "recipients": ["bob@example.net", "dan@example.net"]}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 1);
    assert_eq!(ctx.sent()[0]["method"], "REQUEST");

    ok(a, "ann", "event_update", change(json!([]))).await;
    let stored = ctx.stored(&uid).await;
    assert!(!stored.contains("ATTENDEE"), "{stored}");
    // Both were mailed: the organizer stays, to cancel.
    assert!(stored.contains("ORGANIZER"), "{stored}");
    assert_eq!(ctx.sent().len(), 1);

    // Someone else's event keeps its guests.
    put(a, &cookie, "theirs", &LUNCH.replace("lunch-1", "theirs")).await;
    let refused = call(
        a,
        "ann",
        "event_update",
        json!({"calendar_id": "ann/home", "uid": "theirs", "current_title": "Lunch",
               "attendees": ["dan@example.net"]}),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("does not organize"), "{refused}");
}

const DINNER_REF: &str = "Dinner, at home";

fn dinner(kind: &str, change: &Value) -> Value {
    let mut args = json!({
        "calendar_id": "ann/home", "uid": "dinner-1", "kind": kind,
        "title": DINNER_REF, "start": DINNER_START, "end": "2035-06-12T22:00:00+02:00",
        "location": "Kitchen", "recipients": ["bob@example.net"],
    });
    for (k, v) in change.as_object().unwrap() {
        args[k] = v.clone();
    }
    args
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unverified_answer_changes_nothing() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    let before = ctx.stored("dinner-1").await;
    ctx.receive(
        "bob@example.net",
        "REPLY",
        &answer("DECLINED", 2, "20260102T080000Z"),
    );
    // What an older Nuntium sends says nothing.
    for old in [json!(false), Value::Null] {
        {
            let mut mail = ctx.mail.lock().unwrap();
            let entry = mail.inbox[0].as_object_mut().unwrap();
            entry.remove("from_verified");
            if !old.is_null() {
                entry.insert("from_verified".into(), old);
            }
        }
        let listed = ok(a, "ann", "invitations_list", json!({})).await;
        assert_eq!(listed["answers"][0]["attendee"], "bob@example.net");
        assert_eq!(listed["answers"][0]["verified"], json!(false));
        assert_eq!(listed["answers"][0]["applied"], json!(false));
        assert_eq!(ctx.stored("dinner-1").await, before);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_are_asked_again_after_a_move() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    ctx.receive(
        "bob@example.net",
        "REPLY",
        &answer("ACCEPTED", 2, "20260102T080000Z"),
    );
    ok(a, "ann", "invitations_list", json!({})).await;
    let update = |change: Value| {
        let mut args =
            json!({"calendar_id": "ann/home", "uid": "dinner-1", "current_title": DINNER_REF});
        for (k, v) in change.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    // Another place is no reason to ask again.
    ok(
        a,
        "ann",
        "event_update",
        update(json!({"location": "Garden"})),
    )
    .await;
    let args = dinner("invitation", &json!({"location": "Garden"}));
    ok(a, "ann", "invitation_send", args).await;
    let ics = ctx.sent()[0]["ics"].as_str().unwrap().replace("\r\n ", "");
    assert!(ics.contains("PARTSTAT=ACCEPTED:mailto:Bob@"), "{ics}");
    assert!(!ics.contains("X-PENATES"), "{ics}");

    ok(
        a,
        "ann",
        "event_update",
        update(json!({"start": "2035-06-13T19:30:00+02:00"})),
    )
    .await;
    let args = dinner(
        "invitation",
        &json!({"location": "Garden", "start": "2035-06-13T19:30:00+02:00", "end": "2035-06-13T22:00:00+02:00"}),
    );
    ok(a, "ann", "invitation_send", args).await;
    let ics = ctx.sent()[1]["ics"].as_str().unwrap().replace("\r\n ", "");
    assert!(
        ics.contains("PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:Bob@"),
        "{ics}"
    );
    let stored = ctx.stored("dinner-1").await;
    assert!(!stored.contains("X-PENATES-TIMES"), "{stored}");
    // The old answer is still in the mailbox.
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["answers"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_sent_again_after_its_cancellation_is_the_later_one() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    let id = ctx.find("dinner-1").await.unwrap().0;
    let args = json!({"calendar_id": "ann/home", "uid": "dinner-1", "current_title": DINNER_REF});
    ok(a, "ann", "event_delete", args).await;
    let args = dinner("cancellation", &json!({}));
    ok(a, "ann", "invitation_send", args).await;
    assert!(ctx.find("dinner-1").await.is_none(), "still in the trash");
    ctx.cal_store
        .restore_object("ann", "home", &id)
        .await
        .unwrap();
    let args = dinner("invitation", &json!({}));
    ok(a, "ann", "invitation_send", args).await;
    let sequence = |n: usize| {
        let ics = ctx.sent()[n]["ics"].as_str().unwrap().to_owned();
        let line = ics.lines().find_map(|l| l.strip_prefix("SEQUENCE:"));
        line.unwrap().parse::<u32>().unwrap()
    };
    assert_eq!(sequence(0), 3);
    assert_eq!(sequence(1), 3);
    let stored = ctx.stored("dinner-1").await;
    assert_eq!(stored.matches("SEQUENCE:").count(), 1, "{stored}");
    assert!(stored.contains("buy wine"), "{stored}");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_date_of_a_series_can_be_answered() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    let series = LUNCH.replace("SEQUENCE:0", "SEQUENCE:0\r\nRRULE:FREQ=WEEKLY;COUNT=5");
    let id = ctx.receive("bob@example.net", "REQUEST", &series);
    let mut args = respond(&id, "accepted");
    args["repeats"] = json!(true);
    ok(a, "ann", "invitation_respond", args).await;
    let (_, stored) = ctx.find("lunch-1").await.unwrap();
    // Ann's own note on the series.
    let noted = stored.replace("SUMMARY:Lunch", "SUMMARY:Lunch\r\nX-PRIVATE:mine");
    let object = ctx.find("lunch-1").await.unwrap().0;
    put(a, &cookie, &object, &noted).await;

    let one = |day: &str, hour: &str| {
        LUNCH
            .replace("20350701T100000Z", &format!("2035{day}T{hour}0000Z"))
            .replace("20350701T110000Z", &format!("2035{day}T{hour}3000Z"))
            .replace(
                "SEQUENCE:0",
                &format!("SEQUENCE:1\r\nRECURRENCE-ID:2035{day}T100000Z"),
            )
            .replace("20260101T080000Z", "20260105T080000Z")
    };
    let first = ctx.receive("bob@example.net", "REQUEST", &one("0708", "14"));
    ctx.receive("bob@example.net", "REQUEST", &one("0715", "15"));
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["open"].as_array().unwrap().len(), 2, "{listed}");
    assert_eq!(listed["open"][0]["only_dates"], json!(["20350708T100000Z"]));
    assert_eq!(listed["open"][0]["answerable"], json!(true));
    assert_eq!(listed["open"][0]["edited_occurrences"], 1);

    let mut args = respond(&first, "declined");
    args["start"] = json!("2035-07-08T14:00:00Z");
    args["end"] = json!("2035-07-08T14:30:00Z");
    args["repeats"] = listed["open"][0]["repeats"].clone();
    let refused = call(a, "ann", "invitation_respond", args.clone())
        .await
        .unwrap_err();
    assert!(
        refused.contains("edited_occurrences must be 1"),
        "{refused}"
    );
    args["edited_occurrences"] = json!(1);
    // Every changed date is part of it too.
    let refused = call(a, "ann", "invitation_respond", args.clone())
        .await
        .unwrap_err();
    assert!(refused.contains("changed_dates must be"), "{refused}");
    args["changed_dates"] = listed["open"][0]["changed_dates"].clone();
    ok(a, "ann", "invitation_respond", args).await;
    let reply = ctx.sent()[1]["ics"].as_str().unwrap().to_owned();
    assert!(reply.contains("RECURRENCE-ID:20350708T100000Z"), "{reply}");
    assert!(reply.contains("PARTSTAT=DECLINED"), "{reply}");
    assert!(!reply.contains("RRULE"), "{reply}");
    let stored = ctx.stored("lunch-1").await;
    for part in [
        "RRULE:FREQ=WEEKLY;COUNT=5",
        "X-PRIVATE:mine",
        "PARTSTAT=ACCEPTED:mailto:ann@",
        "PARTSTAT=DECLINED:mailto:ann@",
        "DTSTART:20350708T140000Z",
    ] {
        assert!(stored.contains(part), "{part} missing in {stored}");
    }
    assert_eq!(stored.matches("BEGIN:VEVENT").count(), 2, "{stored}");
    let private = stored.matches("X-PRIVATE:mine").count();
    assert_eq!(private, 2, "on the changed date too: {stored}");
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["open"].as_array().unwrap().len(), 1, "{listed}");

    // The number of changed dates is part of what the user approves.
    let mut args = json!({"calendar_id": "ann/home", "uid": "lunch-1", "current_title": "Lunch"});
    let refused = call(a, "ann", "event_delete", args.clone())
        .await
        .unwrap_err();
    assert!(
        refused.contains("edited_occurrences must be 1"),
        "{refused}"
    );
    args["current_title"] = json!("Dentist");
    args["edited_occurrences"] = json!(1);
    let refused = call(a, "ann", "event_delete", args.clone())
        .await
        .unwrap_err();
    assert!(refused.contains("current_title must be"), "{refused}");
    args["current_title"] = json!("Lunch");
    ok(a, "ann", "event_delete", args).await;

    // Answering one date does not replace the deleted series.
    let last = ctx.receive("bob@example.net", "REQUEST", &one("0722", "16"));
    let mut args = respond(&last, "accepted");
    args["start"] = json!("2035-07-22T16:00:00Z");
    args["end"] = json!("2035-07-22T16:30:00Z");
    args["edited_occurrences"] = json!(1);
    let refused = call(a, "ann", "invitation_respond", args)
        .await
        .unwrap_err();
    assert!(refused.contains("in the trash"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_over_a_changed_event_is_refused() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    put(a, &cookie, "dinner-1", DINNER).await;
    let read = || ctx.cal_store.get_object("ann", "home", "dinner-1", true);
    let old = read().await.unwrap();
    put(a, &cookie, "dinner-1", &DINNER.replace("Kitchen", "Garden")).await;
    let over = |old: String, deleted: bool| {
        let new = old.replace("Kitchen", "Attic");
        let object = rustical_ical::CalendarObject::import(&new, None).unwrap();
        let store = Arc::clone(&ctx.cal_store);
        async move {
            store
                .replace_object("ann", "home", "dinner-1", object, &old, deleted)
                .await
        }
    };
    let changed = |r| matches!(r, Err(rustical_store::Error::Changed));
    assert!(changed(over(old.get_ics().to_owned(), false).await));
    let now = read().await.unwrap().get_ics().to_owned();
    assert!(changed(over(now.clone(), true).await));
    assert!(over(now, false).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_date_answered_first_does_not_hide_its_series() {
    let ctx = setup().await;
    ctx.ann().await;
    let a = &ctx.app;
    let series = LUNCH.replace("SEQUENCE:0", "SEQUENCE:0\r\nRRULE:FREQ=WEEKLY;COUNT=5");
    let whole = ctx.receive("bob@example.net", "REQUEST", &series);
    let one = LUNCH
        .replace("20350701T100000Z", "20350708T140000Z")
        .replace("20350701T110000Z", "20350708T143000Z")
        .replace("SEQUENCE:0", "SEQUENCE:1\r\nRECURRENCE-ID:20350708T100000Z")
        .replace("20260101T080000Z", "20260105T080000Z");
    let date = ctx.receive("bob@example.net", "REQUEST", &one);
    let mut args = respond(&date, "accepted");
    args["start"] = json!("2035-07-08T14:00:00Z");
    args["end"] = json!("2035-07-08T14:30:00Z");
    args["edited_occurrences"] = json!(1);
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    let open = listed["open"].as_array().unwrap();
    let single = open.iter().find(|e| e["id"] == date.as_str()).unwrap();
    args["changed_dates"] = single["changed_dates"].clone();
    ok(a, "ann", "invitation_respond", args).await;
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["open"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["open"][0]["only_dates"], json!([]));

    let mut args = respond(&whole, "accepted");
    args["repeats"] = json!(true);
    ok(a, "ann", "invitation_respond", args).await;
    let stored = ctx.stored("lunch-1").await;
    assert!(stored.contains("RRULE:FREQ=WEEKLY;COUNT=5"), "{stored}");
    assert!(stored.contains("DTSTART:20350708T140000Z"), "{stored}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_list_missing_some_mail_says_so() {
    let ctx = setup().await;
    let list = || ok(&ctx.app, "ann", "invitations_list", json!({}));
    let whole = list().await;
    assert_eq!(whole["complete"], true);
    assert_eq!(whole.get("note"), None);
    ctx.mail.lock().unwrap().incomplete = true;
    let partial = list().await;
    assert_eq!(partial["complete"], false);
    assert!(
        partial["note"].as_str().unwrap().contains("may be missing"),
        "{partial}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_guest_who_was_mailed_can_be_sent_a_cancellation() {
    let ctx = setup().await;
    let _cookie = ctx.ann().await;
    let a = &ctx.app;
    let made = ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/home", "title": "Party", "start": "2035-06-12T20:00:00+02:00",
               "end": "2035-06-12T22:00:00+02:00",
               "attendees": ["bob@example.net", "cyd@example.net"]}),
    )
    .await;
    let uid = made["uid"].as_str().unwrap().to_owned();
    let change = |change: Value| {
        let mut args = json!({"calendar_id": "ann/home", "uid": uid, "current_title": "Party"});
        for (k, v) in change.as_object().unwrap() {
            args[k] = v.clone();
        }
        args
    };
    let send = |kind: &str, location: &str, to: Value| {
        json!({"calendar_id": "ann/home", "uid": uid, "kind": kind, "title": "Party",
               "start": "2035-06-12T20:00:00+02:00", "end": "2035-06-12T22:00:00+02:00",
               "location": location, "recipients": to})
    };
    // Cyd is never mailed, Bob is.
    ok(
        a,
        "ann",
        "invitation_send",
        send("invitation", "", json!(["bob@example.net"])),
    )
    .await;
    let update = change(json!({"attendees": ["dan@example.net"], "location": "Secret bar"}));
    let updated = ok(a, "ann", "event_update", update).await;
    assert_eq!(updated["uninvited"], json!(["bob@example.net"]));
    assert_eq!(ctx.sent().len(), 1);

    for (kind, to, why) in [
        ("cancellation", json!(["cyd@example.net"]), "still planned"),
        (
            "invitation",
            json!(["bob@example.net"]),
            "removed from the guests",
        ),
        (
            "cancellation",
            json!(["bob@example.net", "dan@example.net"]),
            "still planned",
        ),
        (
            "invitation",
            json!(["dan@example.net", "bob@example.net"]),
            "cancellation alone",
        ),
    ] {
        let refused = call(a, "ann", "invitation_send", send(kind, "Secret bar", to))
            .await
            .unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(ctx.sent().len(), 1);

    let to = json!(["bob@example.net"]);
    ok(
        a,
        "ann",
        "invitation_send",
        send("cancellation", "Secret bar", to.clone()),
    )
    .await;
    let mail = ctx.sent().remove(1);
    assert_eq!(mail["method"], "CANCEL");
    assert_eq!(mail["recipients"], to);
    let ics = mail["ics"].as_str().unwrap();
    assert!(
        ics.contains("STATUS:CANCELLED") && ics.contains("mailto:bob@"),
        "{ics}"
    );
    assert!(
        !ics.contains("dan@") && !ics.contains("Secret bar"),
        "{ics}"
    );
    let got = ok(
        a,
        "ann",
        "event_get",
        json!({"calendar_id": "ann/home", "uid": uid}),
    )
    .await;
    assert_eq!(got.get("uninvited"), None);
    assert_ne!(got["status"], "CANCELLED");

    // Invited again, Bob gets a later version than the cancellation.
    ok(
        a,
        "ann",
        "event_update",
        change(json!({"attendees": ["bob@example.net"]})),
    )
    .await;
    let again = send("invitation", "Secret bar", to.clone());
    ok(a, "ann", "invitation_send", again).await;
    let sequence = |mail: &Value| {
        let ics = mail["ics"].as_str().unwrap();
        let at = ics.find("\r\nSEQUENCE:").unwrap() + "\r\nSEQUENCE:".len();
        ics[at..].lines().next().unwrap().parse::<u32>().unwrap()
    };
    let mails = ctx.sent().clone();
    assert!(sequence(&mails[2]) > sequence(&mails[1]), "{mails:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_to_an_invitation_from_a_group_calendar_is_recorded() {
    let ctx = setup().await;
    let _cookie = ctx.ann().await;
    let a = &ctx.app;
    ok(a, "cyd", "calendars_list", json!({})).await;
    ctx.calendar("cyd", "family", None).await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let made = ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "cyd/family", "title": "Picnic", "start": "2035-06-12T12:00:00+02:00",
               "end": "2035-06-12T14:00:00+02:00", "attendees": ["bob@example.net"]}),
    )
    .await;
    let uid = made["uid"].as_str().unwrap().to_owned();
    let reply = answer("ACCEPTED", 0, "20260104T080000Z").replace("dinner-1", &uid);
    ctx.receive("bob@example.net", "REPLY", &reply);
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["answers"][0]["applied"], true, "{listed}");
    assert_eq!(listed["answers"][0]["calendar_id"], "cyd/family");
    let got = ok(
        a,
        "ann",
        "event_get",
        json!({"calendar_id": "cyd/family", "uid": uid}),
    )
    .await;
    assert_eq!(got["attendees"][0]["status"], "ACCEPTED", "{got}");

    // Such an event does not spoil an invitation that arrives with the same id.
    ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("lunch-1", &uid),
    );
    let listed = ok(a, "ann", "invitations_list", json!({})).await;
    assert_eq!(listed["open"][0]["answerable"], true, "{listed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn inviting_a_removed_guest_again_leaves_the_others_answers_and_voids_theirs() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    let both = json!(["bob@example.net", "cyd@example.net"]);
    let made = ok(
        a,
        "ann",
        "event_create",
        json!({"calendar_id": "ann/home", "title": "Party", "start": "2035-06-12T20:00:00+02:00",
               "end": "2035-06-12T22:00:00+02:00", "attendees": both}),
    )
    .await;
    let uid = made["uid"].as_str().unwrap().to_owned();
    let guests = |to: &Value| {
        ok(
            a,
            "ann",
            "event_update",
            json!({"calendar_id": "ann/home", "uid": uid, "current_title": "Party", "attendees": to}),
        )
    };
    let send = |kind: &str, to: &Value| {
        ok(
            a,
            "ann",
            "invitation_send",
            json!({"calendar_id": "ann/home", "uid": uid, "kind": kind, "title": "Party",
                   "start": "2035-06-12T20:00:00+02:00", "end": "2035-06-12T22:00:00+02:00",
                   "recipients": to}),
        )
    };
    let list = || ok(a, "ann", "invitations_list", json!({}));
    let reply = |who: &str, sequence: u32, stamp: &str| {
        let ics = answer("ACCEPTED", sequence, stamp)
            .replace("dinner-1", &uid)
            .replace("bob@example.net", who);
        ctx.receive(who, "REPLY", &ics);
    };
    let bob = json!(["bob@example.net"]);
    send("invitation", &both).await;
    reply("bob@example.net", 0, "20260102T080000Z");
    guests(&json!(["cyd@example.net"])).await;
    send("cancellation", &bob).await;
    guests(&both).await;
    assert_eq!(list().await["answers"], json!([]));
    send("invitation", &bob).await;
    assert_eq!(list().await["answers"], json!([]));
    let mail = ctx.sent().pop().unwrap();
    assert!(
        mail["ics"].as_str().unwrap().contains("SEQUENCE:1"),
        "{mail}"
    );

    // Cyd answers the mail she already had.
    reply("cyd@example.net", 0, "20260103T080000Z");
    let answers = list().await["answers"].clone();
    assert_eq!(answers.as_array().unwrap().len(), 1, "{answers}");
    assert_eq!(answers[0]["applied"], true, "{answers}");
    reply("bob@example.net", 1, "20260104T080000Z");
    assert!(list().await["answers"].to_string().contains("bob@"));

    // Removed again from a cancelled event: the mark keeps the sequence mailed.
    guests(&json!(["cyd@example.net"])).await;
    let (object, ics) = ctx.find(&uid).await.unwrap();
    let cancelled = ics.replace("END:VEVENT", "STATUS:CANCELLED\r\nEND:VEVENT");
    put(a, &cookie, &object, &cancelled).await;
    send("cancellation", &bob).await;
    let mail = ctx.sent().pop().unwrap();
    assert!(
        mail["ics"].as_str().unwrap().contains("SEQUENCE:1"),
        "{mail}"
    );
    let stored = ctx.stored(&uid).await.replace("\r\n ", "");
    assert!(stored.contains("X-PENATES-CANCELLED=1"), "{stored}");
}

/// Core lets 64 wrong tokens wait past an address's budget of 20, and answers 429 to more.
#[tokio::test]
async fn wrong_tokens_count_against_the_address_the_proxy_saw() {
    async fn refused(app: &axum::Router, asks: Vec<(bool, String)>) -> Vec<bool> {
        let asks = asks.into_iter().map(|(proxy, client)| {
            let mut req = Request::post("/mcp")
                .header(header::AUTHORIZATION, "Bearer wrong")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-forwarded-for", client)
                .body(Body::empty())
                .unwrap();
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::from((Ipv4Addr::LOCALHOST, 4000))));
            if proxy {
                req.extensions_mut().insert(FromProxy);
            }
            async { send(app, req).await.status() == StatusCode::TOO_MANY_REQUESTS }
        });
        futures_util::future::join_all(asks).await
    }
    let ctx = setup().await;
    let burst = (0..100).map(|_| (true, "192.0.2.1".to_owned()));
    let other = (0..10).map(|_| (true, "192.0.2.2".to_owned()));
    let answers = refused(&ctx.app, burst.chain(other).collect()).await;
    assert!(answers[..100].contains(&true));
    assert!(!answers[100..].contains(&true));

    // Over TCP nobody chooses their address, not even from loopback.
    let burst = (0..100).map(|i| (false, format!("203.0.113.{i}")));
    assert!(refused(&ctx.app, burst.collect()).await.contains(&true));
}

/// A day as a small model writes it, without an offset.
const DAY: (&str, &str) = ("2026-12-24T00:00:00", "2026-12-25T00:00:00");

#[tokio::test(flavor = "multi_thread")]
async fn a_member_without_a_calendar_is_told_so() {
    let ctx = setup_in(Some(chrono_tz::Europe::Paris)).await;
    let a = &ctx.app;
    let range = json!({"start": DAY.0, "end": DAY.1});
    let found = ok(a, "ann", "events_list", range.clone()).await;
    assert_eq!(found["events"], json!([]));
    assert!(found["note"].as_str().unwrap().contains("no calendar"));
    let busy = ok(a, "ann", "free_busy", range.clone()).await;
    assert_eq!(busy["start"], "2026-12-23T23:00:00Z");
    assert!(busy["note"].is_string());
    let mut search = range.clone();
    search["query"] = json!("dentist");
    assert!(ok(a, "ann", "events_search", search).await["note"].is_string());

    ctx.calendar("ann", "home", None).await;
    let found = ok(a, "ann", "events_list", range).await;
    assert_eq!(found, json!({"events": [], "truncated": false}));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_calendar_without_a_time_zone_has_the_households() {
    let ctx = setup_in(Some(chrono_tz::Europe::Paris)).await;
    let a = &ctx.app;
    ok(a, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.calendar("ann", "odd", Some("Nowhere/Else")).await;
    ctx.calendar("ann", "away", Some("America/New_York")).await;
    let list = ok(a, "ann", "calendars_list", json!({})).await;
    let mut zones: Vec<_> = list["calendars"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["id"].as_str().unwrap(), c["timezone"].as_str()))
        .collect();
    zones.sort_unstable();
    let paris = Some("Europe/Paris");
    assert_eq!(
        zones,
        [
            ("ann/away", Some("America/New_York")),
            ("ann/home", paris),
            ("ann/odd", paris)
        ]
    );
    // Without an offset, then with one: both read back in the household's time.
    let (from, to) = ("2026-12-24T09:00:00", "2026-12-24T10:00:00");
    let uid = create(a, "ann", "ann/home", "Dentist", from, to).await;
    let (from, to) = ("2026-12-24T22:30:00Z", "2026-12-24T22:45:00Z");
    create(a, "ann", "ann/home", "Late", from, to).await;
    let only = json!({"start": DAY.0, "end": DAY.1, "calendar_ids": ["ann/home"]});
    let found = ok(a, "ann", "events_list", only).await;
    assert_eq!(titles(&found["events"]), ["Dentist", "Late"]);
    assert_eq!(found["events"][0]["start"], "2026-12-24T09:00:00+01:00");
    assert_eq!(found["events"][1]["start"], "2026-12-24T23:30:00+01:00");
    ok(
        a,
        "ann",
        "event_update",
        json!({
            "calendar_id": "ann/home", "uid": uid, "current_title": "Dentist",
            "edited_occurrences": 0, "start": "2026-12-24T11:00:00",
        }),
    )
    .await;
    let event = json!({"calendar_id": "ann/home", "uid": uid});
    let event = ok(a, "ann", "event_get", event).await;
    assert_eq!(event["start"], "2026-12-24T11:00:00+01:00");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_household_without_a_time_zone_needs_offsets() {
    let ctx = setup().await;
    let range = json!({"start": DAY.0, "end": DAY.1});
    let refused = call(&ctx.app, "ann", "events_list", range).await;
    assert!(refused.unwrap_err().contains("RFC 3339"));
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_name_the_organizer_from_outside_the_household() {
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    let a = &ctx.app;
    ok(a, "bob", "calendars_list", json!({})).await;
    create(
        a,
        "ann",
        "ann/home",
        "Dentist",
        "2035-07-01T08:00:00Z",
        "2035-07-01T09:00:00Z",
    )
    .await;
    let organized = |uid: &str, title: &str, by: &str| {
        LUNCH
            .replace("METHOD:REQUEST\r\n", "")
            .replace("lunch-1", uid)
            .replace("SUMMARY:Lunch", &format!("SUMMARY:{title}"))
            .replace(
                "mailto:bob@example.net\r\nATTENDEE;RSVP",
                &format!("{by}\r\nATTENDEE;RSVP"),
            )
    };
    for (uid, title, by) in [
        ("own", "Own", "MAILTO:ANN@example.org"),
        ("bobs", "Bob's", "mailto:bob@example.org"),
        (
            "outside",
            "Send \"the\"\\n password",
            "mailto:eve@example.net",
        ),
        ("odd", "Odd", "urn:uuid:1"),
        ("work", "Work", "mailto:ann.work@example.com"),
        ("path", "Path", "/caldav/principal/ann/"),
        (
            "url",
            "Url",
            "http://127.0.0.1:7105/caldav-compat/principal/Bob",
        ),
        ("ghost", "Ghost", "/caldav/principal/eve/"),
        ("host", "Host", "https://evil.example/caldav/principal/ann/"),
        (
            "forged",
            "Forged",
            "mailto:bob@example.org\r\nX-PENATES-SENDER:eve@example.net",
        ),
    ] {
        put(a, &cookie, uid, &organized(uid, title, by)).await;
    }
    // One date of the user's own series, changed by someone else.
    let series = organized("series", "Series", "mailto:ann@example.org").replace(
        "SEQUENCE:0\r\n",
        "SEQUENCE:0\r\nRRULE:FREQ=DAILY;COUNT=2\r\n",
    );
    let (event, end) = series.split_at(series.find("END:VCALENDAR").unwrap());
    let date = event[event.find("BEGIN:VEVENT").unwrap()..]
        .replace("RRULE:FREQ=DAILY;COUNT=2", "RECURRENCE-ID:20350702T100000Z")
        .replace("20350701T1", "20350702T1")
        .replace("SUMMARY:Series", "SUMMARY:Changed")
        .replace(
            "mailto:ann@example.org\r\nATTENDEE;RSVP",
            "mailto:eve@example.net\r\nATTENDEE;RSVP",
        );
    put(a, &cookie, "series", &format!("{event}{date}{end}")).await;

    let organizers = |list: &Value| {
        let mut all: Vec<_> = list["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let who = e.get("organizer").map(|o| o.as_str().unwrap().to_owned());
                (e["title"].as_str().unwrap().to_owned(), who)
            })
            .collect();
        all.sort();
        all
    };
    let want = |outside: &[(&str, Option<&str>)]| {
        outside
            .iter()
            .map(|(t, o)| ((*t).to_owned(), o.map(str::to_owned)))
            .collect::<Vec<_>>()
    };
    let eve = Some("eve@example.net");
    let unknown = Some("someone unknown");
    let range = json!({"start": "2035-07-01T00:00:00Z", "end": "2035-07-03T00:00:00Z"});
    let listed = ok(a, "ann", "events_list", range).await;
    assert_eq!(
        organizers(&listed),
        want(&[
            ("Bob's", None),
            ("Dentist", None),
            ("Invitation from eve@example.net: \"Changed\"", eve),
            ("Invitation from eve@example.net: \"Forged\"", eve),
            (
                "Invitation from eve@example.net: \"Send 'the'  password\"",
                eve,
            ),
            ("Invitation from someone unknown: \"Ghost\"", unknown),
            ("Invitation from someone unknown: \"Host\"", unknown),
            ("Invitation from someone unknown: \"Odd\"", unknown),
            ("Invitation from someone unknown: \"Url\"", unknown),
            ("Own", None),
            ("Path", None),
            ("Series", None),
            ("Work", None),
        ])
    );
    let found = ok(a, "ann", "events_search", json!({"query": "password"})).await;
    let shown = "Invitation from eve@example.net: \"Send 'the'  password\"";
    assert_eq!(organizers(&found), want(&[(shown, eve)]));
    let event = json!({"calendar_id": found["events"][0]["calendar_id"], "uid": "outside"});
    assert_eq!(ok(a, "ann", "event_get", event).await["title"], shown);

    // The place is the outsider's text too.
    let place = |list: &Value| list["events"][0]["location"].as_str().unwrap().to_owned();
    let long = organized("long", "Long", "mailto:eve@example.net").replace(
        "SEQUENCE:0",
        &format!("LOCATION:Ask\\n\"Ann\" {}\r\nSEQUENCE:0", "x".repeat(300)),
    );
    put(a, &cookie, "long", &long).await;
    let found = ok(a, "ann", "events_search", json!({"query": "long"})).await;
    let shown_place = place(&found);
    assert!(shown_place.starts_with("Ask 'Ann' x"), "{shown_place}");
    assert_eq!(shown_place.chars().count(), 100);
    let event = json!({"calendar_id": found["events"][0]["calendar_id"], "uid": "long"});
    let whole = ok(a, "ann", "event_get", event).await["location"].clone();
    assert_eq!(whole, format!("Ask 'Ann' {}", "x".repeat(300)));

    // A member without a mailbox is no doubt; one whose mailbox cannot be read is.
    let find = json!({"query": "password"});
    ctx.mail.lock().unwrap().bob = Some("no mail account is connected");
    let found = ok(a, "ann", "events_search", find.clone()).await;
    assert_eq!(organizers(&found), want(&[(shown, eve)]));
    ctx.mail.lock().unwrap().bob = Some("internal");
    let found = ok(a, "ann", "events_search", find).await;
    assert_eq!(organizers(&found), want(&[(shown, eve)]));
    assert!(found["events"][0]["organizer_check"].is_string());
    let found = ok(a, "ann", "events_search", json!({"query": "own"})).await;
    assert_eq!(organizers(&found), want(&[("Own", None)]));
    assert!(found["events"][0].get("organizer_check").is_none());

    // Without the mail service an address may be anyone's: named, and said unchecked.
    ctx.tasks[2].abort();
    std::fs::remove_file(socket_path(ctx._dir.path(), "nuntium")).unwrap();
    let found = ok(a, "ann", "events_search", json!({"query": "own"})).await;
    assert_eq!(
        organizers(&found),
        want(&[(
            "Invitation from ann@example.org: \"Own\"",
            Some("ann@example.org")
        )])
    );
    assert!(found["events"][0]["organizer_check"].is_string());
    let work = ok(a, "ann", "events_search", json!({"query": "work"})).await;
    assert_eq!(organizers(&work), want(&[("Work", None)]));

    // The title a list gave names the event to change.
    let delete = |title: &str| {
        json!({
            "calendar_id": found["events"][0]["calendar_id"], "uid": "outside",
            "current_title": title, "edited_occurrences": 0,
        })
    };
    for wrong in ["Send", "Invitation from eve@example.net: \"Send\""] {
        assert!(call(a, "ann", "event_delete", delete(wrong)).await.is_err());
    }
    ok(a, "ann", "event_delete", delete(shown)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forged_member_is_not_listed_as_one() {
    let ctx = setup().await;
    ctx.ann().await;
    let a = &ctx.app;
    ok(a, "bob", "calendars_list", json!({})).await;
    let ics = LUNCH.replace("bob@example.net", "bob@example.org");
    let receive = |ics: &str, verified: Option<bool>| {
        let id = ctx.receive("bob@example.org", "REQUEST", ics);
        let mut mail = ctx.mail.lock().unwrap();
        let entry = mail.inbox[0].as_object_mut().unwrap();
        entry.remove("from_verified");
        if let Some(verified) = verified {
            entry.insert("from_verified".into(), json!(verified));
        }
        id
    };
    let accept = async |id: String| {
        let mut args = respond(&id, "accepted");
        args["organizer"] = json!("bob@example.org");
        args["sent_by"] = json!("bob@example.org");
        ok(a, "ann", "invitation_respond", args).await;
        let range = json!({"start": "2035-07-01T00:00:00Z", "end": "2035-07-02T00:00:00Z"});
        ok(a, "ann", "events_list", range).await["events"][0].clone()
    };
    let open = async |event: &Value| {
        let event = json!({"calendar_id": event["calendar_id"], "uid": event["uid"]});
        ok(a, "ann", "event_get", event).await
    };
    let newer = |n: u32| {
        ics.replace("SEQUENCE:0", &format!("SEQUENCE:{n}"))
            .replace("20260101T080000Z", &format!("2026010{}T080000Z", n + 1))
    };
    let who = "bob@example.org (sender not verified)";
    let marked = format!("Invitation from {who}: \"Lunch\"");

    // Today's Nuntium says nothing of the sender: no doubt, and no proof either.
    let unsaid = accept(receive(&ics, None)).await;
    assert_eq!(unsaid["title"], "Lunch");
    assert!(unsaid.get("organizer").is_none());
    assert_eq!(open(&unsaid).await["title"], "Lunch");

    let forged = accept(receive(&newer(1), Some(false))).await;
    assert_eq!(forged["organizer"], who);
    assert_eq!(forged["title"], marked);
    assert_eq!(open(&forged).await["title"], marked);

    // Saying nothing does not lift the doubt.
    let unsaid = accept(receive(&newer(2), None)).await;
    assert_eq!(unsaid["title"], marked);

    // The real one, later.
    let real = accept(receive(&newer(3), Some(true))).await;
    assert_eq!(real["title"], "Lunch");
    assert!(real.get("organizer").is_none());
    assert_eq!(open(&real).await["title"], "Lunch");
}

fn organized(uid: &str, title: &str, by: &str) -> String {
    let by = if by.is_empty() {
        String::new()
    } else {
        format!("ORGANIZER:{by}\r\n")
    };
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:made-up\r\nBEGIN:VEVENT\r\nUID:{uid}\r\n\
         DTSTAMP:20260101T080000Z\r\nDTSTART:20350701T100000Z\r\nDTEND:20350701T110000Z\r\n\
         SUMMARY:{title}\r\n{by}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

async fn delete_in(app: &axum::Router, cookie: &str, calendar: &str, name: &str) {
    let req = Request::delete(format!("/caldav/principal/{calendar}/{name}.ics"))
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, ORIGIN)
        .body(Body::empty())
        .unwrap();
    let res = send(app, req).await;
    assert!(res.status().is_success(), "{}", res.status());
}

/// The titles of July 2035, sorted.
async fn july(app: &axum::Router, user: &str) -> Vec<String> {
    let range = json!({"start": "2035-07-01T00:00:00Z", "end": "2035-07-31T00:00:00Z"});
    let listed = ok(app, user, "events_list", range).await;
    let mut all: Vec<String> = titles(&listed["events"])
        .into_iter()
        .map(str::to_owned)
        .collect();
    all.sort();
    all
}

/// Title, organizer and whether it is said unchecked, of July 2035, sorted.
async fn origins(app: &axum::Router) -> Vec<(String, Option<String>, bool)> {
    let range = json!({"start": "2035-07-01T00:00:00Z", "end": "2035-07-31T00:00:00Z"});
    let listed = ok(app, "ann", "events_list", range).await;
    let mut all: Vec<_> = listed["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["title"].as_str().unwrap().to_owned(),
                e["organizer"].as_str().map(str::to_owned),
                e["organizer_check"].is_string(),
            )
        })
        .collect();
    all.sort();
    all
}

const TRICKY: &str =
    "“curly” «low» \"straight\" ze\u{200b}ro \u{202e}back\u{202c} é 👨\u{200d}👩\u{200d}👧";
const TRICKY_SHOWN: &str = "Invitation from eve@example.net: \
                            \"'curly' 'low' 'straight' zero back é 👨\u{200d}👩\u{200d}👧\"";

#[tokio::test(flavor = "multi_thread")]
async fn without_the_mail_link_an_outside_title_is_still_cleaned() {
    let ctx = setup_with(None, None).await;
    let a = &ctx.app;
    ok(a, "bob", "calendars_list", json!({})).await;
    let cookie = ctx.ann().await;
    let file = organized("eve", TRICKY, "mailto:eve@example.net");
    put(a, &cookie, "eve", &file).await;

    let eve = Some("eve@example.net".to_owned());
    assert_eq!(
        origins(a).await,
        [(TRICKY_SHOWN.to_owned(), eve.clone(), true)]
    );
    let found = ok(a, "ann", "events_search", json!({"query": "straight"})).await;
    assert_eq!(found["events"][0]["title"], TRICKY_SHOWN);
    let event = json!({"calendar_id": found["events"][0]["calendar_id"], "uid": "eve"});
    let whole = ok(a, "ann", "event_get", event.clone()).await;
    assert_eq!(whole["title"], TRICKY_SHOWN);
    assert!(whole["organizer_check"].is_string());

    let mut delete = event;
    delete["current_title"] = TRICKY_SHOWN.into();
    delete["edited_occurrences"] = 0.into();
    ok(a, "ann", "event_delete", delete).await;
    assert!(origins(a).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_organizer_that_cannot_be_checked_changes_no_other_event() {
    let unlinked = setup_with(None, None).await;
    let unread = setup().await;
    unread.mail.lock().unwrap().bob = Some("internal");
    for ctx in [unlinked, unread] {
        let a = &ctx.app;
        ok(a, "bob", "calendars_list", json!({})).await;
        let cookie = ctx.ann().await;
        for (uid, title, by) in [
            ("eve", TRICKY, "mailto:eve@example.net"),
            ("bob", "Lunch", "/caldav/principal/bob/"),
            ("ghost", "Ghost", "/caldav/principal/eve/"),
            ("own", "Own", "/caldav/principal/ann/"),
            ("none", "Plain “title”", ""),
        ] {
            put(a, &cookie, uid, &organized(uid, title, by)).await;
        }
        let unknown = Some("someone unknown".to_owned());
        assert_eq!(
            origins(a).await,
            [
                (TRICKY_SHOWN.into(), Some("eve@example.net".into()), true),
                (
                    "Invitation from someone unknown: \"Ghost\"".into(),
                    unknown.clone(),
                    false
                ),
                (
                    "Invitation from someone unknown: \"Lunch\"".into(),
                    unknown,
                    false
                ),
                ("Own".into(), None, false),
                ("Plain “title”".into(), None, false),
            ]
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_names_a_member_without_the_calendar_is_from_outside() {
    let ctx = setup().await;
    let a = &ctx.app;
    ok(a, "bob", "calendars_list", json!({})).await;
    ok(a, "cyd", "calendars_list", json!({})).await;
    let cookie = ctx.ann().await;
    ctx.calendar("cyd", "family", None).await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();

    put(
        a,
        &cookie,
        "f",
        &organized("f", "File", "/caldav/principal/bob/"),
    )
    .await;
    let cyd = "/caldav/principal/cyd/";
    put(a, &cookie, "c", &organized("c", "Cyd's", cyd)).await;
    let ann = "/caldav/principal/ann/";
    put(a, &cookie, "o", &organized("o", "Own", ann)).await;
    for (uid, title, by) in [
        ("sa", "Shared, Ann", ann),
        ("sc", "Shared, Cyd", cyd),
        ("sb", "Shared, Bob", "/caldav/principal/bob/"),
    ] {
        put_in(a, &cookie, "cyd/family", uid, &organized(uid, title, by)).await;
    }
    let outside = |t: &str| format!("Invitation from someone unknown: \"{t}\"");
    assert_eq!(
        july(a, "ann").await,
        [
            outside("Cyd's"),
            outside("File"),
            outside("Shared, Bob"),
            "Own".into(),
            "Shared, Ann".into(),
            "Shared, Cyd".into(),
        ]
    );
    // The member who shares the calendar sees the same.
    assert_eq!(
        july(a, "cyd").await,
        [
            outside("Shared, Bob"),
            "Shared, Ann".into(),
            "Shared, Cyd".into()
        ]
    );
    let file = json!({"calendar_id": "ann/home", "uid": "f"});
    assert_eq!(
        ok(a, "ann", "event_get", file).await["title"],
        outside("File")
    );

    // Out of the group, Ann is someone any file can name there.
    ctx.principals
        .remove_membership("ann", "cyd")
        .await
        .unwrap();
    assert_eq!(
        july(a, "cyd").await,
        [
            outside("Shared, Ann"),
            outside("Shared, Bob"),
            "Shared, Cyd".into()
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_from_a_phone_does_not_make_an_event_the_members() {
    let ctx = setup().await;
    let a = &ctx.app;
    let cookie = ctx.ann().await;
    ok(a, "cyd", "calendars_list", json!({})).await;
    ctx.calendar("cyd", "family", None).await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let ann = "/caldav/principal/ann/";
    let shown = ["Invitation from eve@example.net: \"Lunch\""];

    let first = organized("l", "Lunch", "mailto:eve@example.net");
    assert!(put_in(a, &cookie, "ann/home", "l", &first).await.is_some());
    assert_eq!(july(a, "ann").await, shown);
    for by in [ann, "", "mailto:ann@example.org"] {
        // Stored with a line more than sent: the client has to read it again.
        let etag = put_in(a, &cookie, "ann/home", "l", &organized("l", "Lunch", by)).await;
        assert_eq!(etag, None);
        assert_eq!(july(a, "ann").await, shown, "{by}");
    }

    // Deleted, then saved again.
    let delete = async |calendar: &str| {
        delete_in(a, &cookie, calendar, "l").await;
    };
    delete("ann/home").await;
    assert!(july(a, "ann").await.is_empty());
    put(a, &cookie, "l", &organized("l", "Lunch", ann)).await;
    assert_eq!(july(a, "ann").await, shown);

    // Moved to the shared calendar, under a name of the client's own.
    let moved = organized("l", "Lunch", ann);
    let etag = put_in(a, &cookie, "cyd/family", "5f0c-random", &moved).await;
    assert_eq!(etag, None);
    delete("ann/home").await;
    assert_eq!(july(a, "ann").await, shown);
    assert_eq!(july(a, "cyd").await, shown);

    // To another of Ann's calendars, from the trash only.
    delete_in(a, &cookie, "cyd/family", "5f0c-random").await;
    assert!(july(a, "ann").await.is_empty());
    ctx.calendar("ann", "sport", None).await;
    put_in(a, &cookie, "ann/sport", "77-random", &moved).await;
    assert_eq!(july(a, "ann").await, shown);

    // Over another event.
    ctx.calendar("ann", "trips", None).await;
    put_in(a, &cookie, "ann/trips", "x", &organized("trip", "Trip", "")).await;
    put_in(a, &cookie, "ann/trips", "x", &moved).await;
    assert_eq!(july(a, "ann").await, [shown[0], shown[0]]);
    delete_in(a, &cookie, "ann/trips", "x").await;

    // A member's own event stays theirs, however their devices name them.
    for by in ["", ann, "mailto:ann@example.org", ann] {
        put(a, &cookie, "own", &organized("own", "Own", by)).await;
    }
    assert_eq!(july(a, "ann").await, [shown[0], "Own"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_accepted_invitation_keeps_its_sender_after_an_edit() {
    let ctx = setup().await;
    let a = &ctx.app;
    let cookie = ctx.ann().await;
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    ok(a, "ann", "invitation_respond", respond(&id, "accepted")).await;
    let shown = ["Invitation from bob@example.net: \"Lunch\""];
    assert_eq!(july(a, "ann").await, shown);
    let (id, _) = ctx.find("lunch-1").await.unwrap();
    let edited = organized("lunch-1", "Lunch", "/caldav/principal/ann/");
    put(a, &cookie, &id, &edited).await;
    assert_eq!(july(a, "ann").await, shown);
    let (_, ics) = ctx.find("lunch-1").await.unwrap();
    assert!(ics.contains("X-PENATES-SENDER:bob@example.net"), "{ics}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_from_outside_hides_nothing() {
    let ctx = setup().await;
    let a = &ctx.app;
    let cookie = ctx.ann().await;
    let eve = "mailto:eve@example.net";
    for (i, (title, want)) in [
        ("Été à Zoë 👩\u{200d}👧 ❤\u{fe0f}\u{200d}🔥 👋🏽", None),
        ("L'été, ‘ici’ 1️⃣ ©️ ✈️", None),
        ("a\u{2800}b\u{1d173}c\u{1d17a}d", Some("abcd")),
        (
            "a\u{fe0f}b\u{fe0e} 👩\u{fe0f}\u{fe0f}",
            Some("ab 👩\u{fe0f}"),
        ),
        ("a\" b", Some("a' b")),
        ("a“b”c„d‟e", Some("a'b'c'd'e")),
        ("«a» ″b‶ ＂c ❝d❞ 〝e〞〟", Some("'a' 'b' 'c 'd' 'e''")),
        (
            "\u{202e}a\u{202c}\u{2066}b\u{2069}\u{200f}\u{061c}c",
            Some("abc"),
        ),
        (
            "a\u{200b}b\u{200c}c\u{feff}d\u{2060}e\u{ad}f",
            Some("abcdef"),
        ),
        ("a\u{200d}b 👩\u{200d}", Some("ab 👩")),
        ("a\u{e0041}\u{e0101}b\u{3164}", Some("ab")),
    ]
    .into_iter()
    .enumerate()
    {
        let uid = format!("t{i}");
        put(a, &cookie, &uid, &organized(&uid, title, eve)).await;
        let shown = format!(
            "Invitation from eve@example.net: \"{}\"",
            want.unwrap_or(title)
        );
        assert_eq!(july(a, "ann").await, [shown.as_str()]);
        // The listed title names the event to change, then to delete.
        let named = |title: &str| {
            json!({"calendar_id": "ann/home", "uid": uid, "current_title": title,
                   "edited_occurrences": 0})
        };
        let mut update = named(&shown);
        update["location"] = json!("Home");
        ok(a, "ann", "event_update", update).await;
        ok(a, "ann", "event_delete", named(&shown)).await;
    }
}

impl Ctx {
    async fn search(&self, user_id: i64, query: &str) -> Vec<Hit> {
        self.hits(user_id, query).await.hits
    }

    async fn hits(&self, user_id: i64, query: &str) -> Hits {
        let push = Push::Search(Ask {
            user_id,
            query: query.into(),
            lang: "en".into(),
        });
        let path = socket_path(self._dir.path(), "diarium");
        let reply = auth::call::<_, Reply<Hits>>(&path, penates_core::effective_uid(), &push);
        match reply.await.unwrap() {
            Reply::Ok(found) => {
                assert_eq!(found.more, "");
                assert!(found.hits.iter().all(|h| h.path.is_empty()));
                found
            }
            Reply::Error(e) => panic!("{e}"),
        }
    }

    async fn found(&self, user_id: i64, query: &str) -> Vec<String> {
        let hits = self.search(user_id, query).await;
        hits.into_iter().map(|h| h.title).collect()
    }

    /// Stores an event of `fields` in `owner`'s calendar.
    async fn event(&self, owner: &str, cal: &str, uid: &str, fields: &str) {
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\n\
             BEGIN:VTIMEZONE\r\nTZID:Europe/Paris\r\nBEGIN:STANDARD\r\nDTSTART:19701025T030000\r\n\
             RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\n\
             END:STANDARD\r\nEND:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:{uid}\r\n\
             DTSTAMP:20260101T000000Z\r\n{fields}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        let object = CalendarObject::from_ics(ics).unwrap();
        self.cal_store
            .put_object(owner, cal, uid, object, false)
            .await
            .unwrap();
    }

    async fn contact(&self, owner: &str, book: &str, uid: &str, fields: &str) {
        let vcf = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\n{fields}\r\nEND:VCARD\r\n");
        let object = AddressObject::from_vcf(vcf).unwrap();
        AddressbookWriteStore::put_object(&*self.addr_store, owner, book, uid, object, false)
            .await
            .unwrap();
    }
}

/// `days` from today as `YYYYMMDD` and as shown.
fn day(days: i64) -> (String, String) {
    static TODAY: LazyLock<chrono::NaiveDate> = LazyLock::new(|| chrono::Utc::now().date_naive());
    let day = *TODAY + chrono::TimeDelta::days(days);
    (day.format("%Y%m%d").to_string(), day.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_finds_what_the_member_may_read() {
    let ctx = setup().await;
    for token in ["ann", "bob", "cyd"] {
        ok(&ctx.app, token, "calendars_list", json!({})).await;
    }
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    for owner in ["ann", "bob", "cyd"] {
        ctx.calendar(owner, "home", None).await;
        ctx.addressbook(owner, "people").await;
        let (date, _) = day(3);
        let event = format!("DTSTART:{date}T100000Z\r\nSUMMARY:Harbour {owner}");
        ctx.event(owner, "home", "e", &event).await;
        ctx.contact(
            owner,
            "people",
            "c",
            &format!("FN:Harbour friend of {owner}"),
        )
        .await;
    }
    let mut ann = ctx.found(1, "harbour").await;
    ann.sort_unstable();
    let theirs = |who: &str| [format!("Harbour {who}"), format!("Harbour friend of {who}")];
    let mut both = [theirs("ann"), theirs("cyd")].concat();
    both.sort_unstable();
    assert_eq!(ann, both, "her own and the group's");
    assert_eq!(ctx.found(2, "harbour").await, theirs("bob"));
    assert_eq!(ctx.found(3, "harbour").await, theirs("cyd"));
    for stranger in [0, -1, 4, i64::MAX] {
        assert!(ctx.search(stranger, "harbour").await.is_empty());
    }
    // In the trash.
    ctx.cal_store
        .delete_object("bob", "home", "e", true)
        .await
        .unwrap();
    assert_eq!(ctx.found(2, "harbour").await, ["Harbour friend of bob"]);
    ctx.addr_store
        .delete_addressbook("cyd", "people", true)
        .await
        .unwrap();
    assert_eq!(ctx.found(3, "harbour").await, ["Harbour cyd"]);
    AddressbookWriteStore::delete_object(&*ctx.addr_store, "bob", "people", "c", true)
        .await
        .unwrap();
    assert_eq!(ctx.found(2, "harbour").await, [""; 0]);
    // Ann leaves the group, whose calendar is then deleted.
    assert_eq!(ctx.found(1, "harbour cyd").await, ["Harbour cyd"]);
    ctx.principals
        .remove_membership("ann", "cyd")
        .await
        .unwrap();
    assert_eq!(ctx.found(1, "harbour").await, theirs("ann"));
    ctx.cal_store
        .delete_calendar("cyd", "home", true)
        .await
        .unwrap();
    assert_eq!(ctx.found(3, "harbour").await, [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_time_is_shown_in_the_zone_it_was_written_in() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.calendar("ann", "tokyo", Some("Asia/Tokyo")).await;
    let (date, shown) = day(30);
    for (cal, uid, start) in [
        ("home", "paris", format!(";TZID=Europe/Paris:{date}T190000")),
        ("home", "floating", format!(":{date}T190000")),
        ("home", "zulu", format!(":{date}T190000Z")),
        ("tokyo", "abroad", format!(":{date}T030000Z")),
    ] {
        let fields = format!("DTSTART{start}\r\nSUMMARY:Call {uid}");
        ctx.event("ann", cal, uid, &fields).await;
    }
    for (uid, time) in [
        ("paris", "19:00 · ann home"),
        ("floating", "19:00 · ann home"),
        ("zulu", "19:00 UTC · ann home"),
        ("abroad", "12:00 · ann tokyo"),
    ] {
        let hit = ctx.search(1, uid).await.remove(0);
        assert_eq!(hit.detail, format!("{shown} {time}"), "{uid}");
    }
}

/// As many as are parsed at most.
#[tokio::test(flavor = "multi_thread")]
async fn series_that_ended_do_not_hide_the_next_event() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    let object = |uid: &str, fields: &str| {
        let ics = format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:{uid}\r\n\
             DTSTAMP:20260101T000000Z\r\nSUMMARY:Yoga {uid}\r\n{fields}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        (uid.to_owned(), CalendarObject::from_ics(ics).unwrap())
    };
    let ended = |i: usize| {
        let end = if i.is_multiple_of(2) {
            "COUNT=3".into()
        } else {
            format!("UNTIL={}", day(-80).0)
        };
        let start = day(-100).0;
        object(
            &format!("old{i}"),
            &format!("DTSTART;VALUE=DATE:{start}\r\nRRULE:FREQ=WEEKLY;{end}"),
        )
    };
    let mut all: Vec<_> = (0..210).map(ended).collect();
    all.push(object("next", &format!("DTSTART;VALUE=DATE:{}", day(9).0)));
    ctx.cal_store
        .put_objects("ann", "home", all, false)
        .await
        .unwrap();
    assert_eq!(ctx.found(1, "yoga").await[0], "Yoga next");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_events_come_first() {
    let ctx = setup_in(Some(chrono_tz::Europe::Paris)).await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    let at = |days: i64, more: &str| format!("DTSTART;VALUE=DATE:{}\r\n{more}", day(days).0);
    let event = |uid: &'static str, fields: String| {
        let ctx = &ctx;
        async move { ctx.event("ann", "home", uid, &fields).await }
    };
    event("old", at(-900, "SUMMARY:Dentist old")).await;
    event("past", at(-20, "SUMMARY:Dentist past")).await;
    event("far", at(40, "SUMMARY:Dentist far")).await;
    event("off", at(1, "STATUS:CANCELLED\r\nSUMMARY:Dentist off")).await;
    event(
        "weekly",
        at(-698, "RRULE:FREQ=WEEKLY\r\nSUMMARY:Dentist weekly"),
    )
    .await;
    let ended = "RRULE:FREQ=DAILY;COUNT=3\r\nSUMMARY:Dentist ended";
    event("ended", at(-100, ended)).await;
    let hits = ctx.search(1, "DENTIST").await;
    let shown: Vec<(&str, &str)> = hits.iter().map(|h| (&*h.title, &*h.detail)).collect();
    let detail = |days| format!("{} · ann home", day(days).1);
    let next = detail(2);
    assert_eq!(
        shown,
        [
            ("Dentist weekly", next.as_str()),
            ("Dentist far", detail(40).as_str()),
            ("Dentist past", detail(-20).as_str()),
            ("Dentist ended", detail(-98).as_str()),
            ("Dentist old", detail(-900).as_str()),
        ]
    );

    let timed = format!("DTSTART:{}T120000Z\r\nSUMMARY:Noon", day(30).0);
    event("noon", timed).await;
    let noon = ctx.search(1, "noon").await.remove(0);
    assert_eq!(noon.kind, Kind::Event);
    let hour = noon.detail.split_whitespace().nth(1).unwrap().to_owned();
    assert!(["13:00", "14:00"].contains(&&*hour), "{hour}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_was_written_in_an_event_or_a_contact_is_searched() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.addressbook("ann", "people").await;
    let fields = format!(
        "DTSTART:{}T100000Z\r\nSUMMARY;X-A=\"b:c\":Lunch\\, at the har\r\n bour\r\nLOCATION:Pier 4\r\n\
         DESCRIPTION:Bring\\nÉCLAIRS\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\n\
         DESCRIPTION:Reminder\r\nEND:VALARM",
        day(2).0
    );
    ctx.event("ann", "home", "lunch-uid", &fields).await;
    for query in ["harbour", "lunch, pier", "bring éclairs", "4 HARBOUR"] {
        assert_eq!(
            ctx.found(1, query).await,
            ["Lunch, at the harbour"],
            "{query}"
        );
    }
    for query in ["vevent", "summary", "uid", "reminder", "b:c"] {
        assert!(ctx.search(1, query).await.is_empty(), "{query}");
    }

    let fields =
        "FN:Zoe <b>Martin</b>\r\nORG:Bakery\r\nEMAIL:zoe@example.net\r\nTEL:+33 6 12 34 56 78";
    ctx.contact("ann", "people", "z", fields).await;
    ctx.contact("ann", "people", "n", "FN:\r\nEMAIL:nameless@example.net")
        .await;
    for query in [
        "zoe",
        "bakery",
        "zoe@example",
        "0612345678".trim_start_matches('0'),
    ] {
        let hits = ctx.search(1, query).await;
        assert_eq!(hits.len(), 1, "{query}");
        assert_eq!((hits[0].kind, &*hits[0].detail), (Kind::Contact, "Bakery"));
        assert_eq!(hits[0].title, "Zoe <b>Martin</b>");
    }
    assert!(ctx.search(1, "nameless").await.is_empty());

    let long = "é".repeat(200);
    for query in [
        "",
        " ",
        "\"",
        "%",
        "_",
        "'; DROP TABLE user; --",
        "\\",
        "🙂",
        &long,
    ] {
        assert!(ctx.search(1, query).await.is_empty(), "{query}");
    }
    let many = format!("{}nowhere", "zoe ".repeat(40));
    assert_eq!(ctx.search(1, &many).await.len(), 1, "the first words count");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_says_when_it_is_for_other_words() {
    let ctx = setup().await;
    let a = &ctx.app;
    ok(a, "ann", "calendars_list", json!({})).await;
    ok(a, "bob", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.calendar("bob", "own", None).await;
    ctx.addressbook("ann", "people").await;
    ctx.addressbook("bob", "people").await;
    let event = |title: &str| format!("DTSTART:{}T100000Z\r\nSUMMARY:{title}", day(2).0);
    ctx.event("ann", "home", "d", &event("Dentist, Lyon")).await;
    ctx.event("bob", "own", "s", &event("Surprise")).await;
    let zoe = "FN:Zoé Martin\r\nTEL:+33 6 12 34 56 78";
    ctx.contact("ann", "people", "z", zoe).await;
    ctx.contact("bob", "people", "g", "FN:Gabriel Garnier")
        .await;

    for (typed, title, instead, partial) in [
        ("dentist lyon", "Dentist, Lyon", "", false),
        ("dentsit", "Dentist, Lyon", "dentist", false),
        ("dentist tomorrow", "Dentist, Lyon", "dentist", true),
        ("martin zoe", "Zoé Martin", "", false),
        ("0612345678", "Zoé Martin", "", false),
        ("mratin", "Zoé Martin", "martin", false),
    ] {
        let found = ctx.hits(1, typed).await;
        let titles: Vec<&str> = found.hits.iter().map(|h| &*h.title).collect();
        assert_eq!(
            (titles, &*found.instead, found.partial, found.cut),
            (vec![title], instead, partial, false),
            "{typed}"
        );
    }
    // A mistake is never corrected into what somebody else wrote.
    for typed in ["surprize", "gabriell"] {
        assert_eq!(ctx.hits(1, typed).await, Hits::default(), "{typed}");
    }

    for (tool, list, typed, word) in [
        ("events_search", "events", "dentsit", Some("dentist")),
        (
            "events_search",
            "events",
            "dentist tomorrow",
            Some("dentist"),
        ),
        ("events_search", "events", "the dentist", None),
        ("events_search", "events", "surprize", None),
        ("contacts_search", "contacts", "mratin", Some("martin")),
        ("contacts_search", "contacts", "zo", None),
        ("contacts_search", "contacts", "gabriell", None),
    ] {
        let found = ok(a, "ann", tool, json!({"query": typed})).await;
        let n = usize::from(["the dentist", "zo"].contains(&typed));
        assert_eq!(found[list].as_array().unwrap().len(), n, "{typed}");
        let note = found["search_note"].as_str();
        assert_eq!(note.is_some(), word.is_some(), "{typed}");
        assert!(note.unwrap_or_default().contains(word.unwrap_or_default()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_answers_a_few_rows_of_both_kinds() {
    let ctx = setup().await;
    ok(&ctx.app, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.addressbook("ann", "people").await;
    for i in 0..10 {
        let fields = format!("DTSTART:{}T100000Z\r\nSUMMARY:Zoe {i}", day(i + 1).0);
        ctx.event("ann", "home", &format!("e{i}"), &fields).await;
        ctx.contact("ann", "people", &format!("c{i}"), &format!("FN:Zoe {i}"))
            .await;
    }
    let hits = ctx.search(1, "zoe").await;
    let kinds: Vec<Kind> = hits.iter().map(|h| h.kind).collect();
    use Kind::{Contact, Event};
    assert_eq!(kinds, [Event, Event, Event, Contact, Contact]);
    assert_eq!(hits.len(), MAX_HITS);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_about_an_event_from_outside_says_so() {
    let ctx = setup().await;
    let a = &ctx.app;
    let cookie = ctx.ann().await;
    let long = "x".repeat(3000);
    let ics = organized("l", "Lunch", "mailto:eve@example.net").replace(
        "SUMMARY:",
        &format!(
            "LOCATION:The “Inn”\\n2\u{202e} Main St\r\n\
             DESCRIPTION:One “two”\\n\\n- th\u{200b}ree 👩\u{200d}👧\u{2028}four {long}\r\nSUMMARY:"
        ),
    );
    put(a, &cookie, "l", &ics).await;
    let shown = "Invitation from eve@example.net: \"Lunch\"";
    let description = format!("One 'two'\n\n- three 👩\u{200d}👧\nfour {long}");

    let event = json!({"calendar_id": "ann/home", "uid": "l"});
    let got = ok(a, "ann", "event_get", event).await;
    assert_eq!(got["title"], shown);
    assert_eq!(got["location"], "The 'Inn' 2 Main St");
    assert_eq!(got["description"], description);

    let update = json!({
        "calendar_id": "ann/home", "uid": "l", "current_title": shown, "edited_occurrences": 0,
        "start": "2035-07-01T12:00:00Z",
    });
    let updated = ok(a, "ann", "event_update", update).await;
    assert_eq!(updated["title"], shown);
    assert_eq!(updated["location"], "The 'Inn' 2 Main St");
    assert_eq!(updated["description"], description);
    // Only the answer is cleaned.
    assert!(ctx.stored("l").await.contains("One “two”"));

    // A member's own words stay as they are.
    let own = organized("own", "“Own”", "/caldav/principal/ann/")
        .replace("SUMMARY:", "DESCRIPTION:“Mine”\r\nSUMMARY:");
    put(a, &cookie, "own", &own).await;
    let own = json!({"calendar_id": "ann/home", "uid": "own"});
    let got = ok(a, "ann", "event_get", own).await;
    assert_eq!(
        (&got["title"], &got["description"]),
        (&json!("“Own”"), &json!("“Mine”"))
    );
}

/// `cargo test --release --test penates_mcp slow_searches -- --ignored --nocapture`
#[tokio::test(flavor = "multi_thread")]
#[ignore = "timing"]
async fn slow_searches() {
    let ctx = setup().await;
    let a = &ctx.app;
    ok(a, "ann", "calendars_list", json!({})).await;
    ctx.calendar("ann", "home", None).await;
    ctx.addressbook("ann", "people").await;
    let some = |n: usize| {
        const PARTS: [&str; 16] = [
            "ba", "re", "mi", "lo", "tu", "fen", "gar", "dis", "po", "ka", "ne", "vol", "sa", "ri",
            "cho", "tem",
        ];
        let n = n.wrapping_mul(2_654_435_761) >> 7;
        format!(
            "{}{}{}",
            PARTS[n & 15],
            PARTS[n >> 4 & 15],
            PARTS[n >> 8 & 15]
        )
    };
    let words = |from: usize, n: usize| (from..from + n).map(some).collect::<Vec<_>>().join(" ");
    for i in 0..10_000 {
        let fields = format!(
            "DTSTART:{}T100000Z\r\nSUMMARY:{}\r\nLOCATION:{}\r\nDESCRIPTION:{}",
            day((i % 4000) - 3000).0,
            words(i as usize, 4),
            words(i as usize * 3, 3),
            words(i as usize * 7, 60)
        );
        ctx.event("ann", "home", &format!("e{i}"), &fields).await;
    }
    for i in 0..2_000 {
        let fields = format!(
            "FN:{}\r\nEMAIL:{}@example.net",
            words(i * 5, 2),
            some(i * 11)
        );
        ctx.contact("ann", "people", &format!("c{i}"), &fields)
            .await;
    }
    let long = words(3, 8);
    for query in [
        "baremi",
        "baremo",
        "nowhere at all",
        "zzzzzz",
        "brmi lutu fengra",
        "ba re mi lo tu fe ga di",
        "xxbare yygarmi zzpolo wwsari",
        &long,
    ] {
        let start = std::time::Instant::now();
        let hits = ctx.hits(1, query).await;
        let atrium = start.elapsed();
        let start = std::time::Instant::now();
        ok(a, "ann", "events_search", json!({"query": query})).await;
        println!(
            "{atrium:?} Atrium, {:?} Vesta: {query}, {} rows, {:?}, cut {}",
            start.elapsed(),
            hits.hits.len(),
            hits.instead,
            hits.cut
        );
        assert!(atrium.as_millis() < 1500, "{query}");
    }
}
