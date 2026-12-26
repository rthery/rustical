//! The calendar pages: who may open and change what, and what is saved.

use super::*;
use chrono_tz::Europe::Paris;
use penates_core::auth::Push;

const HOME: &str = "/frontend/agenda";
const PAGES: [&str; 11] = [
    "",
    "?v=month&d=2026-10-01",
    "/day?d=2026-10-06",
    "/event?c=ann%2Fhome&o=lesson",
    "/new?d=2026-10-06",
    "/edit?c=ann%2Fhome&o=lesson",
    "/search?q=piano",
    "/calendar?c=ann%2Fhome",
    "/settings",
    "/invitations",
    "/people?q=ann",
];

/// A weekly lesson with a date removed and one changed, and a property nothing here knows.
const LESSON: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Google Inc//EN\r\nBEGIN:VEVENT\r\n\
UID:lesson\r\nDTSTAMP:20260901T080000Z\r\nDTSTART;TZID=Europe/Paris:20261006T170000\r\n\
DTEND;TZID=Europe/Paris:20261006T174500\r\nRRULE:FREQ=WEEKLY;BYDAY=TU;UNTIL=20261124T225959Z\r\n\
EXDATE;TZID=Europe/Paris:20261020T170000\r\nSUMMARY:Piano\r\nLOCATION:Room 1\r\n\
X-GOOGLE-CONFERENCE:https://meet.example/abc\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:lesson\r\n\
DTSTAMP:20260901T080000Z\r\nRECURRENCE-ID;TZID=Europe/Paris:20261103T170000\r\n\
DTSTART;TZID=Europe/Paris:20261104T180000\r\nDTEND;TZID=Europe/Paris:20261104T184500\r\n\
SUMMARY:Piano\\, moved\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

struct Page {
    status: StatusCode,
    text: String,
}

async fn open(app: &axum::Router, cookie: &str, path: &str) -> Page {
    open_in(app, cookie, path, "en").await
}

async fn open_in(app: &axum::Router, cookie: &str, path: &str, lang: &str) -> Page {
    let req = Request::get(format!("{HOME}{path}"))
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::ACCEPT_LANGUAGE, lang)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    let res = send(app, req).await;
    Page {
        status: res.status(),
        text: body_text(res).await,
    }
}

async fn post_from(
    app: &axum::Router,
    cookie: Option<&str>,
    origin: Option<&str>,
    path: &str,
    body: String,
) -> Response {
    let mut req = Request::post(format!("{HOME}/{path}"))
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        req = req.header(header::COOKIE, cookie);
    }
    if let Some(origin) = origin {
        req = req.header(header::ORIGIN, origin);
    }
    send(app, req.body(Body::from(body)).unwrap()).await
}

async fn post(app: &axum::Router, cookie: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let res = post_from(app, Some(cookie), Some(ORIGIN), path, body.to_string()).await;
    let status = res.status();
    let text = body_text(res).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn done(app: &axum::Router, cookie: &str, path: &str, body: Value) -> Value {
    let (status, answer) = post(app, cookie, path, body).await;
    assert!(status.is_success(), "{path} {status} {answer}");
    answer
}

/// The `data-ev` of the event titled `title` on a page.
fn event_on(page: &str, title: &str) -> Value {
    let at = page
        .find(&format!(">{title}<"))
        .unwrap_or_else(|| panic!("no {title}"));
    let start = page[..at].rfind("data-ev=\"").unwrap() + 9;
    let end = start + page[start..].find('"').unwrap();
    serde_json::from_str(&page[start..end].replace("&quot;", "\"")).unwrap()
}

fn target(event: &Value) -> Value {
    json!({"c": event["c"], "o": event["o"], "k": event["k"]})
}

/// `event` changed by `more`.
fn save(event: &Value, more: Value) -> Value {
    let mut body = json!({"event": target(event), "tag": event["tag"]});
    for (k, v) in more.as_object().unwrap() {
        body[k] = v.clone();
    }
    body
}

fn timed(day: &str, from: u16, to: u16) -> Value {
    json!({"all_day": false, "first": day, "last": day, "from": from, "to": to})
}

/// The times and titles of a week, as the page draws them.
async fn week(app: &axum::Router, cookie: &str, day: &str) -> Vec<String> {
    let page = open(app, cookie, &format!("?v=week&d={day}")).await;
    assert_eq!(page.status, StatusCode::OK);
    page.text
        .split("class=\"ev block ")
        .skip(1)
        .map(|b| {
            let label = b.split("aria-label=\"").nth(1).unwrap();
            label.split('"').next().unwrap().to_owned()
        })
        .collect()
}

async fn paris() -> (Ctx, String) {
    let ctx = setup_in(Some(Paris)).await;
    let cookie = ctx.ann().await;
    put(&ctx.app, &cookie, "lesson", LESSON).await;
    (ctx, cookie)
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_opens_or_changes_anything_without_a_session() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let writes = [
        "save", "delete", "undo", "tell", "answer", "look", "hidden", "prefs",
    ];
    for path in PAGES.iter().chain(&["/invitations/count"]) {
        let page = open(a, &cookie, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(!page.text.contains(" style="), "{path}");
        assert_eq!(open(a, "", path).await.status, StatusCode::SEE_OTHER);
    }
    for path in writes {
        for (cookie, origin, status) in [
            (None, Some(ORIGIN), StatusCode::SEE_OTHER),
            (
                Some(&*cookie),
                Some("https://evil.example"),
                StatusCode::FORBIDDEN,
            ),
        ] {
            let res = post_from(a, cookie, origin, path, "{}".into()).await;
            assert_eq!(res.status(), status, "{path}");
        }
        // Read before anything else: neither a huge body nor another shape is taken.
        let huge = format!("{{\"x\":\"{}\"}}", "a".repeat(80_000));
        for body in [huge, "{}".repeat(2), "[".repeat(9000), "null".into()] {
            let res = post_from(a, Some(&cookie), Some(ORIGIN), path, body).await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        }
    }

    let push = Push::Revoke {
        user_id: 1,
        revocation: 2,
        epoch: 0,
    };
    let reply: Reply<()> = penates_core::auth::call(
        &ctx.penates.sessions().push_socket_path(),
        penates_core::effective_uid(),
        &push,
    )
    .await
    .unwrap();
    assert_eq!(reply, Reply::Ok(()));
    for path in PAGES {
        assert_eq!(open(a, &cookie, path).await.status, StatusCode::SEE_OTHER);
    }
    for path in writes {
        let res = post_from(a, Some(&cookie), Some(ORIGIN), path, "{}".into()).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_sees_and_changes_only_what_is_shared_with_them() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    ok(a, "bob", "calendars_list", json!({})).await;
    ok(a, "cyd", "calendars_list", json!({})).await;
    ctx.calendar("bob", "private", None).await;
    ctx.calendar("cyd", "family", None).await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let (from, to) = ("2026-10-06T09:00:00+02:00", "2026-10-06T10:00:00+02:00");
    let secret = create(a, "bob", "bob/private", "Secret", from, to).await;
    create(a, "cyd", "cyd/family", "Shared", from, to).await;

    let page = open(a, &cookie, "?v=week&d=2026-10-06").await.text;
    assert!(page.contains(">Shared<") && !page.contains("Secret"));
    for path in ["day?d=2026-10-06", "search?q=secret&p=past"] {
        let page = open(a, &cookie, &format!("/{path}")).await.text;
        assert!(!page.contains(">Secret<"), "{path}");
    }
    let theirs = json!({"c": "bob/private", "o": secret, "k": ""});
    let query = format!("c=bob%2Fprivate&o={secret}");
    for path in ["event", "edit"] {
        let page = open(a, &cookie, &format!("/{path}?{query}")).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!page.text.contains("Secret"));
    }
    let look = open(a, &cookie, "/calendar?c=bob%2Fprivate").await;
    assert_eq!(look.status, StatusCode::NOT_FOUND);
    for (path, body) in [
        (
            "save",
            json!({"event": theirs, "tag": "x", "title": "Mine"}),
        ),
        ("delete", json!({"event": theirs, "tag": "x"})),
        (
            "save",
            json!({"cal": "bob/private", "times": timed("2026-10-06", 540, 600)}),
        ),
        (
            "tell",
            json!({"event": theirs, "tag": "x", "send": "x", "guests": ["x@example.net"]}),
        ),
        (
            "look",
            json!({"cal": "bob/private", "icon": "star", "shade": "dots"}),
        ),
    ] {
        let (status, answer) = post(a, &cookie, path, body).await;
        assert!(status.is_client_error(), "{path} {status} {answer}");
    }
    // An event cannot go to a calendar of someone else either.
    let mine = event_on(&page, "Shared");
    let (status, _) = post(
        a,
        &cookie,
        "save",
        save(&mine, json!({"cal": "bob/private"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    done(a, &cookie, "save", save(&mine, json!({"title": "Ours"}))).await;
    let page = open(a, &cookie, "?v=week&d=2026-10-06").await.text;
    let ours = event_on(&page, "Ours");
    let undo = done(
        a,
        &cookie,
        "delete",
        json!({"event": target(&ours), "tag": ours["tag"]}),
    )
    .await;
    // Out of the group, nothing of it can be brought back.
    ctx.principals
        .remove_membership("ann", "cyd")
        .await
        .unwrap();
    let (status, _) = post(a, &cookie, "undo", json!({"undo": undo["undo"]})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_calendar_nobody_changes_is_read_only() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    ctx.cal_store
        .insert_calendar(Calendar {
            principal: "ann".into(),
            id: "club".into(),
            push_topic: "club".into(),
            components: vec![CalendarObjectType::Event],
            ..Default::default()
        })
        .await
        .unwrap();
    let ics = LESSON
        .replace("UID:lesson", "UID:climb")
        .replace("Piano", "Climbing")
        .replace(";TZID=Europe/Paris:20261006T17", ":20261006T15")
        .replace(";TZID=Europe/Paris", "")
        .replace("0000\r\n", "0000Z\r\n")
        .replace("4500\r\n", "4500Z\r\n");
    let climb = CalendarObject::from_ics(ics).unwrap();
    ctx.cal_store
        .put_object("ann", "club", "climb", climb, false)
        .await
        .unwrap();
    // A subscription, which nothing here writes to.
    rustical_penates::open_db(&ctx._dir.path().join("rustical.sqlite3"))
        .unwrap()
        .write(|c| -> penates_core::Result<usize> {
            Ok(c.execute(
                "UPDATE calendars SET subscription_url = 'https://club.example/a.ics' WHERE id = 'club'",
                [],
            )?)
        })
        .await
        .unwrap();
    let page = open(a, &cookie, "?v=week&d=2026-10-06").await.text;
    assert!(page.contains(">Climbing<"));
    assert!(!page.contains("&quot;climb&quot;"), "it cannot be dragged");
    let query = "c=ann%2Fclub&o=climb&k=20261006T150000Z";
    let card = open(a, &cookie, &format!("/event?{query}")).await;
    assert_eq!(card.status, StatusCode::OK);
    assert!(!card.text.contains("data-delete aria-label") && !card.text.contains("/edit?"));
    let edit = open(a, &cookie, &format!("/edit?{query}")).await;
    assert_eq!(edit.status, StatusCode::FORBIDDEN);
    let climb = json!({"c": "ann/club", "o": "climb", "k": ""});
    for (path, body) in [
        ("save", json!({"event": climb, "tag": "x", "title": "Mine"})),
        ("delete", json!({"event": climb, "tag": "x"})),
        (
            "save",
            json!({"cal": "ann/club", "times": timed("2026-10-06", 540, 600)}),
        ),
    ] {
        let (status, _) = post(a, &cookie, path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    // Its icon and shade are the person's own.
    done(
        a,
        &cookie,
        "look",
        json!({"cal": "ann/club", "icon": "dumbbell", "shade": "dots"}),
    )
    .await;
    let page = open(a, &cookie, "").await.text;
    assert!(page.contains("tile m-dots"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_is_made_changed_moved_and_brought_back() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    ctx.calendar("ann", "work", None).await;
    let made = done(
        a,
        &cookie,
        "save",
        json!({"cal": "ann/home", "title": "Dentist; at <9>", "place": "Harbour St, 4",
               "note": "Bring\nthe card", "times": timed("2027-03-28", 60, 240),
               "reminders": [60, 15], "free": true}),
    )
    .await;
    let id = made["event"]["o"].as_str().unwrap();
    let stored = ctx.stored(id).await;
    // The night summer time starts: 01:00 to 04:00 lasts two hours.
    for line in [
        "DTSTART;TZID=Europe/Paris:20270328T010000",
        "DTEND;TZID=Europe/Paris:20270328T040000",
        "SUMMARY:Dentist\\; at <9>",
        "LOCATION:Harbour St\\, 4",
        "DESCRIPTION:Bring\\nthe card",
        "TRANSP:TRANSPARENT",
        "TRIGGER:-PT60M",
        "TRIGGER:-PT15M",
        "BEGIN:VTIMEZONE",
    ] {
        assert!(stored.contains(line), "{line} in {stored}");
    }
    assert_eq!(ctx.sent().len(), 0);

    let page = open(a, &cookie, "?v=week&d=2027-03-28").await.text;
    assert!(page.contains("Dentist; at &lt;9&gt;") && !page.contains("<9>"));
    let event = event_on(&page, "Dentist; at &lt;9&gt;");
    assert_eq!(event["times"], timed("2027-03-28", 60, 240));

    // The form as it was opened changes nothing.
    let same = json!({"cal": "ann/home", "title": "Dentist; at <9>", "place": "Harbour St, 4",
        "note": "Bring\nthe card", "times": event["times"], "reminders": [15, 60],
        "free": true, "repeat": null});
    let answer = done(a, &cookie, "save", save(&event, same)).await;
    assert_eq!(answer["undo"], Value::Null);
    assert_eq!(ctx.stored(id).await, stored);

    // All day, over two days.
    let days = json!({"all_day": true, "first": "2027-03-29", "last": "2027-03-30"});
    let answer = done(
        a,
        &cookie,
        "save",
        save(&event, json!({"times": days, "reminders": [900]})),
    )
    .await;
    let changed = ctx.stored(id).await;
    assert!(changed.contains("DTSTART;VALUE=DATE:20270329"), "{changed}");
    assert!(changed.contains("DTEND;VALUE=DATE:20270331"), "{changed}");
    let undo = json!({"undo": answer["undo"]});
    done(a, &cookie, "undo", undo.clone()).await;
    assert_eq!(ctx.stored(id).await, stored);
    let (status, _) = post(a, &cookie, "undo", undo).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // To another calendar and back.
    let answer = done(
        a,
        &cookie,
        "save",
        save(&event, json!({"cal": "ann/work", "title": "Dentist"})),
    )
    .await;
    assert_eq!(answer["event"]["c"], "ann/work");
    assert!(ctx.find(id).await.is_none());
    done(a, &cookie, "undo", json!({"undo": answer["undo"]})).await;
    assert_eq!(ctx.stored(id).await, stored);
    let list = ctx.cal_store.get_objects("ann", "work").await.unwrap();
    assert!(list.is_empty());

    // Deleted, and back.
    let body = json!({"event": target(&event), "tag": event["tag"]});
    let answer = done(a, &cookie, "delete", body).await;
    assert!(ctx.find(id).await.is_none());
    done(a, &cookie, "undo", json!({"undo": answer["undo"]})).await;
    assert_eq!(ctx.stored(id).await, stored);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_phone_changed_meanwhile_is_not_overwritten() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let page = open(a, &cookie, "?v=week&d=2026-10-06").await.text;
    let event = event_on(&page, "Piano");
    let mine = done(
        a,
        &cookie,
        "save",
        save(&event, json!({"title": "Violin", "scope": "all"})),
    )
    .await;
    // The phone writes after the page.
    let theirs = LESSON.replace("SUMMARY:Piano\r\n", "SUMMARY:Cello\r\n");
    put(a, &cookie, "lesson", &theirs).await;
    let stored = ctx.stored("lesson").await;
    for (path, body) in [
        ("save", save(&event, json!({"title": "Drums"}))),
        (
            "save",
            save(&event, json!({"title": "Drums", "scope": "next"})),
        ),
        (
            "delete",
            json!({"event": target(&event), "tag": event["tag"]}),
        ),
        ("undo", json!({"undo": mine["undo"]})),
    ] {
        let (status, answer) = post(a, &cookie, path, body).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}");
        assert_eq!(answer["changed"], json!(true));
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("changed meanwhile")
        );
        assert_eq!(ctx.stored("lesson").await, stored);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_split_is_taken_back_whole_or_not_at_all() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let page = open(a, &cookie, "?v=week&d=2026-10-13").await.text;
    let event = event_on(&page, "Piano");
    let next = save(&event, json!({"title": "Violin", "scope": "next"}));
    let answer = done(a, &cookie, "save", next).await;
    // A phone changes the new half.
    let page = open(a, &cookie, "?v=week&d=2026-10-13").await.text;
    let half = event_on(&page, "Violin")["o"].as_str().unwrap().to_owned();
    let theirs = ctx.stored(&half).await.replace("Room 1", "Room 9");
    put(a, &cookie, &half, &theirs).await;
    let before = ctx.stored("lesson").await;
    let (status, _) = post(a, &cookie, "undo", json!({"undo": answer["undo"]})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(ctx.stored("lesson").await, before);
    assert!(ctx.stored(&half).await.contains("Room 9"));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_date_the_next_ones_and_the_whole_series() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    // After summer time: still 17:00 at home.
    let page = open(a, &cookie, "?v=week&d=2026-10-27").await.text;
    let event = event_on(&page, "Piano");
    assert_eq!(event["k"], "20261027T160000Z");
    assert_eq!(event["times"], timed("2026-10-27", 1020, 1065));

    let one = save(
        &event,
        json!({"times": timed("2026-10-28", 600, 660), "scope": "one"}),
    );
    let answer = done(a, &cookie, "save", one).await;
    assert_eq!(
        week(a, &cookie, "2026-10-27").await,
        ["Piano, Wednesday 28 October, 10:00 to 11:00, ann home"]
    );
    done(a, &cookie, "undo", json!({"undo": answer["undo"]})).await;

    let next = save(
        &event,
        json!({"times": timed("2026-10-27", 540, 600), "title": "Violin", "scope": "next"}),
    );
    let answer = done(a, &cookie, "save", next).await;
    for (day, shown) in [
        (
            "2026-10-13",
            "Piano, Tuesday 13 October, 17:00 to 17:45, ann home",
        ),
        (
            "2026-10-27",
            "Violin, Tuesday 27 October, 09:00 to 10:00, ann home",
        ),
        (
            "2026-11-03",
            "Piano, moved, Wednesday 4 November, 18:00 to 18:45, ann home",
        ),
        (
            "2026-11-24",
            "Violin, Tuesday 24 November, 09:00 to 10:00, ann home",
        ),
    ] {
        assert_eq!(week(a, &cookie, day).await, [shown], "{day}");
    }
    assert!(week(a, &cookie, "2026-10-20").await.is_empty());
    let objects = ctx.cal_store.get_objects("ann", "home").await.unwrap();
    assert_eq!(objects.len(), 2);
    for (_, o) in &objects {
        assert!(o.get_ics().contains("X-GOOGLE-CONFERENCE"));
    }
    done(a, &cookie, "undo", json!({"undo": answer["undo"]})).await;
    let objects = ctx.cal_store.get_objects("ann", "home").await.unwrap();
    assert_eq!(objects.len(), 1);

    // Two dates gone, then the rest from one on, then all.
    let event = event_on(
        &open(a, &cookie, "?v=week&d=2026-10-27").await.text,
        "Piano",
    );
    let delete = |event: &Value, scope: &str| json!({"event": target(event), "tag": event["tag"], "scope": scope});
    done(a, &cookie, "delete", delete(&event, "one")).await;
    assert!(week(a, &cookie, "2026-10-27").await.is_empty());
    let event = event_on(
        &open(a, &cookie, "?v=week&d=2026-11-10").await.text,
        "Piano",
    );
    done(a, &cookie, "delete", delete(&event, "next")).await;
    assert!(week(a, &cookie, "2026-11-17").await.is_empty());
    assert_eq!(week(a, &cookie, "2026-11-04").await.len(), 1);
    let event = event_on(
        &open(a, &cookie, "?v=week&d=2026-10-06").await.text,
        "Piano",
    );
    done(a, &cookie, "delete", delete(&event, "all")).await;
    assert!(ctx.find("lesson").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn events_that_cannot_be_changed_safely_say_why() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let strange = LESSON
        .replace("UID:lesson", "UID:odd")
        .replace("Piano", "Odd")
        .replace("SUMMARY:Odd\r\n", "SUMMARY:Odd\r\nEXRULE:FREQ=MONTHLY\r\n");
    put(a, &cookie, "odd", &strange).await;
    let query = "c=ann%2Fhome&o=odd&k=20261013T150000Z";
    let card = open(a, &cookie, &format!("/event?{query}")).await.text;
    assert!(card.contains("It repeats in a way"), "{card}");
    assert!(!card.contains("/edit?") && card.contains("data-delete aria-label"));
    let edit = open(a, &cookie, &format!("/edit?{query}")).await;
    assert_eq!(edit.status, StatusCode::UNPROCESSABLE_ENTITY);
    let page = open(a, &cookie, "?v=week&d=2026-10-13").await.text;
    let event = event_on(&page, "Odd");
    let stored = ctx.stored("odd").await;
    for scope in ["one", "next", "all"] {
        let body = save(&event, json!({"title": "Mine", "scope": scope}));
        let (status, _) = post(a, &cookie, "save", body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(ctx.stored("odd").await, stored);
}

#[tokio::test(flavor = "multi_thread")]
async fn text_from_outside_stays_text() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:bad\r\n\
DTSTAMP:20260901T080000Z\r\nDTSTART:20261007T080000Z\r\nDTEND:20261007T090000Z\r\n\
SUMMARY:<script>alert(1)</script>\u{202e}\r\nLOCATION:javascript:alert(1)\r\n\
DESCRIPTION:<img src=x onerror=alert(1)> https://ok.example/\"><b>\\njavascript:alert(2)\r\n\
URL:javascript:alert(3)\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    put(a, &cookie, "bad", ics).await;
    for path in [
        "?v=week&d=2026-10-07",
        "?v=month&d=2026-10-07",
        "?v=list&d=2026-10-07",
        "/event?c=ann%2Fhome&o=bad",
        "/edit?c=ann%2Fhome&o=bad",
        "/search?q=%3Cscript%3E&p=past",
    ] {
        let text = open(a, &cookie, path).await.text;
        assert!(!text.contains("<script>alert"), "{path}");
        assert!(
            !text.contains("<img") && !text.contains('\u{202e}'),
            "{path}"
        );
        assert!(!text.contains("href=\"javascript"), "{path}");
        assert!(!text.contains("\"><b>"), "{path}");
    }
    // Neither do addresses of pages.
    for path in [
        "?v=%3Cb%3E&d=2026-13-45",
        "?v=week&d=9999-12-31",
        "?v=month&d=1900-01-01",
        "?v=month&d=2200-12-31&mini=x",
        "/new?d=2026-10-07&a=-5&z=999999999999",
        "/new?d=2026-10-07&a=1439&z=1&all=x",
        "/search?q=%22%3E%3Cb%3E&c=%22%3E%3Cb%3E",
        "/day?d=-1",
    ] {
        let page = open(a, &cookie, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(!page.text.contains("<b>"), "{path}");
    }
    let gone = open(a, &cookie, "/event?c=ann%2Fhome&o=..%2F..%2Fx&k=zz").await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn endless_and_huge_events_do_not_hold_a_page() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let ics = |uid: &str, start: &str, rule: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20260101T000000Z\r\nDTSTART:{start}\r\nDURATION:PT1M\r\nRRULE:{rule}\r\nSUMMARY:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
            "x".repeat(20_000)
        )
    };
    for (uid, start, rule) in [
        ("second", "20260101T000000Z", "FREQ=SECONDLY"),
        ("old", "19000101T000000Z", "FREQ=DAILY"),
        (
            "never",
            "20260101T000000Z",
            "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30",
        ),
    ] {
        // The store refuses some of them itself.
        let req = Request::put(format!("/caldav/principal/ann/home/{uid}.ics"))
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "text/calendar")
            .header(header::ORIGIN, ORIGIN)
            .body(Body::from(ics(uid, start, rule)))
            .unwrap();
        send(a, req).await;
    }
    let start = std::time::Instant::now();
    for view in ["month", "week", "day", "list"] {
        let page = open(a, &cookie, &format!("?v={view}&d=2026-10-07")).await;
        assert_eq!(page.status, StatusCode::OK);
        assert!(!page.text.contains(&"x".repeat(400)));
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

#[tokio::test(flavor = "multi_thread")]
async fn looks_ticks_and_settings_are_each_persons_own() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    ctx.calendar("ann", "work", None).await;
    let page = open(a, &cookie, "").await.text;
    // Two calendars are never alike.
    assert!(page.contains("tile m-solid") && page.contains("tile m-mid"));
    assert!(!page.contains("#3366ff"));
    done(
        a,
        &cookie,
        "look",
        json!({"cal": "ann/home", "icon": "soup", "shade": "hatch"}),
    )
    .await;
    let (status, _) = post(
        a,
        &cookie,
        "look",
        json!({"cal": "ann/home", "icon": "\"><b>", "shade": "hatch"}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let page = open(a, &cookie, "").await.text;
    assert!(page.contains("tile m-hatch") && page.contains("#soup"));
    // The color that the phones show is still there.
    let cal = ctx.cal_store.get_calendar("ann", "home", false).await;
    assert_eq!(cal.unwrap().meta.color.as_deref(), Some("#3366ff"));

    done(a, &cookie, "hidden", json!({"hidden": ["ann/home"]})).await;
    assert!(week(a, &cookie, "2026-10-06").await.is_empty());
    done(a, &cookie, "hidden", json!({"hidden": []})).await;
    assert_eq!(week(a, &cookie, "2026-10-06").await.len(), 1);

    let prefs = json!({"week_start": 6, "week_numbers": true, "length": 30, "reminder": null});
    done(a, &cookie, "prefs", prefs).await;
    let page = open(a, &cookie, "?v=week&d=2026-10-04").await.text;
    // Sunday is with the days after it.
    assert!(page.contains("data-day=\"2026-10-10\"") && page.contains(">Piano<"));
    assert!(!page.contains("data-day=\"2026-10-03\" data-slot"));
    let bad = json!({"week_start": 3, "week_numbers": true, "length": 30, "reminder": null});
    let (status, _) = post(a, &cookie, "prefs", bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // The view of last time opens.
    let res = send(
        a,
        Request::get(format!("{HOME}?v=month"))
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    let view = res.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(view.starts_with("diarium_view=month;"), "{view}");
    let page = open(a, &format!("{cookie}; diarium_view=month"), "").await;
    assert!(page.text.contains("class=\"month\""));
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_hear_of_it_only_when_the_person_says_so() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let made = done(
        a,
        &cookie,
        "save",
        json!({"cal": "ann/home", "title": "Party", "times": timed("2035-06-12", 1200, 1320),
               "guests": ["Bob@example.net", "dan@example.net"]}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 0);
    let tell = &made["tell"][0];
    assert_eq!(
        tell["guests"],
        json!(["bob@example.net", "dan@example.net"])
    );
    assert_eq!(tell["cancelled"], json!(false));
    let event = json!({"c": tell["c"], "o": tell["o"]});
    done(
        a,
        &cookie,
        "tell",
        json!({"event": event, "tag": tell["tag"], "send": "a1", "guests": tell["guests"]}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 1);
    assert_eq!(ctx.sent()[0]["method"], "REQUEST");
    // Nobody but a guest of the event.
    let (status, _) = post(
        a,
        &cookie,
        "tell",
        json!({"event": event, "tag": tell["tag"], "send": "a2", "guests": ["eve@example.net"]}),
    )
    .await;
    assert!(!status.is_success());

    let page = open(a, &cookie, "?v=week&d=2035-06-12").await.text;
    let party = event_on(&page, "Party");
    let answer = done(
        a,
        &cookie,
        "save",
        save(&party, json!({"guests": ["bob@example.net"]})),
    )
    .await;
    assert_eq!(answer["tell"].as_array().unwrap().len(), 1);
    assert_eq!(answer["tell"][0]["cancelled"], json!(true));
    assert_eq!(answer["tell"][0]["guests"], json!(["dan@example.net"]));
    let page = open(a, &cookie, "?v=week&d=2035-06-12").await.text;
    let party = event_on(&page, "Party");
    let answer = done(
        a,
        &cookie,
        "save",
        save(&party, json!({"times": timed("2035-06-13", 1200, 1320)})),
    )
    .await;
    assert_eq!(answer["tell"][0]["guests"], json!(["bob@example.net"]));
    assert_eq!(ctx.sent().len(), 1);

    let page = open(a, &cookie, "?v=week&d=2035-06-12").await.text;
    let party = event_on(&page, "Party");
    let gone = done(
        a,
        &cookie,
        "delete",
        json!({"event": target(&party), "tag": party["tag"]}),
    )
    .await;
    let tell = &gone["tell"][0];
    assert_eq!(tell["cancelled"], json!(true), "{gone}");
    done(
        a,
        &cookie,
        "tell",
        json!({"event": {"c": tell["c"], "o": tell["o"]}, "tag": tell["tag"], "send": "a3", "cancelled": true, "guests": tell["guests"]}),
    )
    .await;
    assert_eq!(ctx.sent()[1]["method"], "CANCEL");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_invitation_is_answered_from_its_page() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    let page = open(a, &cookie, "/invitations").await.text;
    assert!(
        page.contains("Lunch") && page.contains("12:00 to 13:00"),
        "{page}"
    );
    let count = open(a, &cookie, "/invitations/count").await.text;
    assert_eq!(count, "{\"waiting\":1}");
    assert_eq!(ctx.sent().len(), 0);
    done(
        a,
        &cookie,
        "answer",
        json!({"id": id, "cal": "ann/home", "answer": "yes", "send": "b1"}),
    )
    .await;
    assert_eq!(ctx.sent().len(), 1);
    assert_eq!(ctx.sent()[0]["method"], "REPLY");
    let page = open(a, &cookie, "/invitations").await.text;
    assert!(!page.contains(">Lunch<"));

    // It is Bob's: only Bob changes it, but it can leave Ann's calendar.
    let (id, _) = ctx.find("lunch-1").await.unwrap();
    let card = open(a, &cookie, &format!("/event?c=ann%2Fhome&o={id}")).await;
    let text = card.text;
    assert!(text.contains("Someone else organizes this event"), "{text}");
    assert!(!text.contains("/edit?") && text.contains("data-delete aria-label"));
    let event = event_on(&text, "Lunch");
    let (status, _) = post(a, &cookie, "save", save(&event, json!({"title": "Brunch"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let answer = done(
        a,
        &cookie,
        "delete",
        json!({"event": target(&event), "tag": event["tag"]}),
    )
    .await;
    assert_eq!(answer["tell"], json!([]));
    let (status, _) = post(
        a,
        &cookie,
        "answer",
        json!({"id": "other", "cal": "ann/home", "answer": "no", "send": "b2"}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn pages_speak_french_and_the_old_ones_stay() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let page = open_in(a, &cookie, "?v=week&d=2026-10-27", "fr").await.text;
    for text in [
        "Octobre à novembre 2026",
        "Aujourd&#39;hui",
        "Semaine",
        "Nouvel événement",
    ] {
        assert!(
            page.contains(text) || page.contains(&text.replace("&#39;", "'")),
            "{text}"
        );
    }
    for (path, to) in [
        ("/frontend", HOME),
        ("/frontend/user", "/frontend/user/ann"),
    ] {
        let req = Request::get(path)
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(a, req).await.headers()[header::LOCATION], to);
    }
    for path in [
        "ann",
        "ann/calendar",
        "ann/calendar/home",
        "ann/addressbook",
    ] {
        let req = Request::get(format!("/frontend/user/{path}"))
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap();
        let res = send(a, req).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        assert!(body_text(res).await.contains("href=\"/frontend/agenda\""));
    }
    // Without the mail service nothing asks for it.
    let quiet = setup_with(Some(Paris), None).await;
    let cookie = quiet.ann().await;
    let page = open(&quiet.app, &cookie, "").await.text;
    assert!(!page.contains("/invitations"));
}

/// Monday evening in Los Angeles, which is Tuesday morning in Paris.
#[tokio::test(flavor = "multi_thread")]
async fn a_rule_from_another_zone_names_the_days_the_page_shows() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let ics = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:call\r\n\
        DTSTAMP:20260901T080000Z\r\nDTSTART;TZID=America/Los_Angeles:20261005T200000\r\n\
        DTEND;TZID=America/Los_Angeles:20261005T210000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\n\
        SUMMARY:Call\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    put(a, &cookie, "call", ics).await;
    let card = open(a, &cookie, "/event?c=ann%2Fhome&o=call").await.text;
    assert!(card.contains("Every week on Tuesday"), "{card}");
    let event = event_on(&card, "Call");
    let repeat = json!({"every": "week", "interval": 1, "weekdays": [1]});
    done(
        a,
        &cookie,
        "save",
        save(&event, json!({"title": "Long call", "repeat": repeat})),
    )
    .await;
    let (_, ics) = ctx.find("call").await.unwrap();
    assert!(ics.contains("SUMMARY:Long call"), "{ics}");
    assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=MO\r\n"), "{ics}");

    // The same day of the month is not the same one for both.
    let monthly = ics
        .replace("FREQ=WEEKLY;BYDAY=MO", "FREQ=MONTHLY;BYDAY=1MO")
        .replace("UID:call", "UID:board");
    put(a, &cookie, "board", &monthly).await;
    let card = open(a, &cookie, "/event?c=ann%2Fhome&o=board").await.text;
    assert!(card.contains("Repeats, set in another app"), "{card}");
}

#[tokio::test(flavor = "multi_thread")]
async fn who_really_sent_an_invitation_is_shown() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    // Mallory's mail is proven to be hers, and names Bob as the organizer.
    let id = ctx.receive("mallory@evil.example", "REQUEST", LUNCH);
    let page = open(a, &cookie, "/invitations").await.text;
    assert!(page.contains("mallory@evil.example"), "{page}");
    assert!(page.contains("was sent by someone else"), "{page}");
    let body = json!({"id": id, "cal": "ann/home", "answer": "yes", "send": "one"});
    done(a, &cookie, "answer", body).await;
    let (id, _) = ctx.find("lunch-1").await.unwrap();
    let card = open(a, &cookie, &format!("/event?c=ann%2Fhome&o={id}")).await;
    assert!(card.text.contains("mallory@evil.example"), "{}", card.text);

    ctx.receive(
        "bob@example.net",
        "REQUEST",
        &LUNCH.replace("lunch-1", "lunch-2"),
    );
    let page = open(a, &cookie, "/invitations").await.text;
    assert!(!page.contains("was sent by someone else"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn guests_get_only_what_the_person_saw_and_once() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let made = done(
        a,
        &cookie,
        "save",
        json!({"cal": "ann/home", "title": "Party", "times": timed("2035-06-12", 1200, 1320),
               "guests": ["bob@example.net", "dan@example.net"]}),
    )
    .await;
    let tell = &made["tell"][0];
    let body = |tag: &Value, send: &str| {
        json!({"event": {"c": tell["c"], "o": tell["o"]}, "tag": tag, "send": send,
               "guests": tell["guests"]})
    };
    // A phone writes another note while the question is on the screen.
    let (id, ics) = ctx.find(tell["o"].as_str().unwrap()).await.unwrap();
    let edited = ics.replace("SUMMARY:Party", "DESCRIPTION:Bring money\r\nSUMMARY:Party");
    put(a, &cookie, &id, &edited).await;
    let (status, answer) = post(a, &cookie, "tell", body(&tell["tag"], "one")).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("nothing was sent")
    );
    assert_eq!(ctx.sent().len(), 0);

    // Refused for sure, so the same question may be answered again.
    let card = open(a, &cookie, &format!("/event?c=ann%2Fhome&o={id}"))
        .await
        .text;
    let tag = card.split("data-version=\"").nth(1).unwrap();
    let tag = json!(tag.split('"').next().unwrap());
    ctx.mail.lock().unwrap().refusal = Some("rate_limited");
    let (status, _) = post(a, &cookie, "tell", body(&tag, "two")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    ctx.mail.lock().unwrap().refusal = None;
    done(a, &cookie, "tell", body(&tag, "two")).await;
    assert_eq!(ctx.sent().len(), 1);
    // The answer was lost on the way: asked again, it does not leave again.
    done(a, &cookie, "tell", body(&tag, "two")).await;
    assert_eq!(ctx.sent().len(), 1);
    // Sending does not make another event of it.
    done(a, &cookie, "tell", body(&tag, "three")).await;
    assert_eq!(ctx.sent().len(), 2);

    // The mail service stopped while sending.
    ctx.mail.lock().unwrap().refusal = Some("the mail may have left");
    for _ in 0..2 {
        let (_, answer) = post(a, &cookie, "tell", body(&tag, "four")).await;
        assert!(answer["error"].as_str().unwrap().contains("may have left"));
        ctx.mail.lock().unwrap().refusal = None;
    }
    assert_eq!(ctx.sent().len(), 2);
    for send in [String::new(), "x".repeat(65), "a b".into()] {
        let (status, _) = post(a, &cookie, "tell", body(&tag, &send)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

/// The mail that the person was asked about in `made`.
fn asked(tell: &Value, tag: &Value, send: &str) -> Value {
    json!({"event": {"c": tell["c"], "o": tell["o"]}, "tag": tag, "send": send,
           "cancelled": tell["cancelled"], "guests": tell["guests"]})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_mail_that_may_have_left_can_be_sent_again_on_purpose() {
    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let unsure = |on: bool| {
        ctx.mail.lock().unwrap().refusal = on.then_some("the mail may have left");
    };
    let made = done(
        a,
        &cookie,
        "save",
        json!({"cal": "ann/home", "title": "Party", "times": timed("2035-06-12", 1200, 1320),
               "guests": ["bob@example.net", "dan@example.net"]}),
    )
    .await;
    // The invitation, a guest taken off, then the event itself cancelled.
    let mut tell = made["tell"][0].clone();
    for (step, method) in ["REQUEST", "CANCEL", "CANCEL"].into_iter().enumerate() {
        let before = ctx.sent().len();
        let body = |send: &str| asked(&tell, &tell["tag"], &format!("{send}-{step}"));
        unsure(true);
        let (status, answer) = post(a, &cookie, "tell", body("one")).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(answer["unsure"], true, "{answer}");
        assert!(answer["error"].as_str().unwrap().contains("twice"));
        unsure(false);
        let (_, answer) = post(a, &cookie, "tell", body("one")).await;
        assert_eq!(answer["unsure"], true, "{answer}");
        assert_eq!(ctx.sent().len(), before);
        done(a, &cookie, "tell", body("two")).await;
        let sent = ctx.sent();
        assert_eq!(sent.len(), before + 1, "step {step}");
        assert_eq!(sent[before]["method"], method);

        let object = tell["o"].as_str().unwrap();
        let path = format!("/event?c=ann%2Fhome&o={object}");
        if step == 2 {
            break;
        }
        let event = event_on(&open(a, &cookie, &path).await.text, "Party");
        let next = if step == 0 {
            let guests = json!({"guests": ["bob@example.net"]});
            done(a, &cookie, "save", save(&event, guests)).await
        } else {
            let body = json!({"event": target(&event), "tag": event["tag"]});
            done(a, &cookie, "delete", body).await
        };
        let list = next["tell"].as_array().unwrap();
        tell = list
            .iter()
            .find(|t| t["cancelled"] == true)
            .unwrap()
            .clone();
    }

    // An answer to an invitation too, which is no longer in the list by then.
    let id = ctx.receive("bob@example.net", "REQUEST", LUNCH);
    let body = |send: &str| json!({"id": id, "cal": "ann/home", "answer": "yes", "send": send});
    unsure(true);
    let (_, answer) = post(a, &cookie, "answer", body("three")).await;
    assert_eq!(answer["unsure"], true, "{answer}");
    unsure(false);
    let before = ctx.sent().len();
    let (status, _) = post(a, &cookie, "answer", body("four")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let mut again = body("five");
    again["again"] = json!(true);
    done(a, &cookie, "answer", again).await;
    assert_eq!(ctx.sent().len(), before + 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_does_not_send_a_mail_twice() {
    use rustical_penates::agenda::{Mail, Why};

    let (ctx, cookie) = paris().await;
    let a = &ctx.app;
    let made = done(
        a,
        &cookie,
        "save",
        json!({"cal": "ann/home", "title": "Party", "times": timed("2035-06-12", 1200, 1320),
               "guests": ["bob@example.net"]}),
    )
    .await;
    let tell = &made["tell"][0];
    done(a, &cookie, "tell", asked(tell, &tell["tag"], "one")).await;
    ctx.mail.lock().unwrap().refusal = Some("the mail may have left");
    let (_, answer) = post(a, &cookie, "tell", asked(tell, &tell["tag"], "two")).await;
    assert!(answer["error"].is_string());
    ctx.mail.lock().unwrap().refusal = None;
    assert_eq!(ctx.sent().len(), 1);

    let person = |id, name: &str| penates_core::auth::User {
        id,
        name: name.into(),
        display_name: name.into(),
        role: penates_core::auth::Role::Member,
    };
    let user = person(1, "ann");
    let restarted = ctx
        .penates
        .agenda(ctx.addr_store.clone(), ctx.cal_store.clone());
    let mail = |send| serde_json::from_value::<Mail>(asked(tell, &tell["tag"], send)).unwrap();
    assert_eq!(restarted.tell(&user, &mail("one")).await, Ok(()));
    assert_eq!(
        restarted.tell(&user, &mail("two")).await,
        Err(Why::MailUnsure)
    );
    assert_eq!(ctx.sent().len(), 1);
    // The names of someone else are theirs.
    let bob = person(2, "bob");
    assert!(restarted.tell(&bob, &mail("one")).await.is_err());
    restarted.tell(&user, &mail("three")).await.unwrap();
    assert_eq!(ctx.sent().len(), 2);
}

thread_local! {
    static LOG: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Keeps what each thread logs apart: the tests beside this one log too.
struct Log;

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        LOG.with_borrow_mut(|log| log.extend_from_slice(bytes));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_log_has_no_words_that_were_searched() {
    let lines = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(|| Log)
        .finish();
    tracing::subscriber::set_global_default(lines).unwrap();
    tracing::callsite::rebuild_interest_cache();
    let ctx = setup().await;
    let cookie = ctx.ann().await;
    for path in [
        "/search?q=oncology",
        "/nowhere?q=oncology&mail=eve%40example.net",
    ] {
        open(&ctx.app, &cookie, path).await;
    }
    let log = String::from_utf8(LOG.take()).unwrap();
    assert!(log.contains("GET /frontend/agenda/nowhere"), "{log}");
    assert!(!log.contains("oncology") && !log.contains("eve%"), "{log}");
}
