//! The contacts pages: who may open and change what, and what is left as it was.

use super::*;
use penates_core::auth::Push;
use rustical_ical::AddressObject;
use rustical_store::{AddressbookReadStore, AddressbookWriteStore};

const HOME: &str = "/frontend/contacts";
const PAGES: [&str; 14] = [
    "",
    "?q=hana",
    "/contact?c=ann%2Fcontacts&o=hana",
    "/with?c=ann%2Fcontacts&o=hana",
    "/new?q=Milo%20Hart",
    "/edit?c=ann%2Fcontacts&o=hana",
    "/pick",
    "/birthdays",
    "/doubles",
    "/doubles?c=ann%2Fcontacts&o=hana&c2=ann%2Fcontacts&o2=karl",
    "/settings",
    "/trash",
    "/photo?c=ann%2Fcontacts&o=hana",
    "/export",
];
const WRITES: [&str; 11] = [
    "save",
    "delete",
    "undo",
    "star",
    "group",
    "regroup",
    "apart",
    "merge",
    "restore",
    "prefs",
    "import?b=ann%2Fcontacts",
];

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAAElFTkSuQmCC";
/// As a phone writes it, with what no page knows.
const HANA: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Phone//EN\r\nUID:hana-uid\r\n\
N:Sato;Hana;;;\r\nFN:Hana Sato\r\nNICKNAME:Hanako\r\n\
EMAIL;type=INTERNET;type=HOME;type=pref:hana@example.org\r\n\
item1.EMAIL;type=INTERNET:hana@books.example.org\r\nitem1.X-ABLabel:Shop\r\n\
TEL;type=CELL;type=VOICE:+44 7700 900136\r\nBDAY:1990-02-28\r\nCATEGORIES:Friends\r\n\
NOTE:<script>alert(1)</script>\r\nX-SOCIALPROFILE;type=x:https://social.example/@hana\r\n\
PHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAAElFTkSuQmCC\r\n\
END:VCARD\r\n";

fn vcf(uid: &str, fields: &str) -> String {
    format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\n{fields}\r\nEND:VCARD\r\n")
}

async fn open(app: &axum::Router, cookie: &str, path: &str) -> Response {
    let req = Request::get(format!("{HOME}{path}"))
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::ACCEPT_LANGUAGE, "en")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    send(app, req).await
}

async fn page(app: &axum::Router, cookie: &str, path: &str) -> String {
    let res = open(app, cookie, path).await;
    assert_eq!(res.status(), StatusCode::OK, "{path}");
    body_text(res).await
}

async fn post_from(
    app: &axum::Router,
    cookie: &str,
    origin: &str,
    path: &str,
    body: String,
) -> Response {
    let req = Request::post(format!("{HOME}/{path}"))
        .header(header::HOST, "127.0.0.1:7105")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, origin);
    send(app, req.body(Body::from(body)).unwrap()).await
}

impl Ctx {
    async fn card(&self, book: &str, object: &str, vcf: String) {
        let (owner, book) = book.split_once('/').unwrap();
        let object_of = AddressObject::from_vcf(vcf).unwrap();
        let store = &*self.addr_store;
        AddressbookWriteStore::put_object(store, owner, book, object, object_of, true)
            .await
            .unwrap();
    }

    async fn delete_all(&self, book: &str, objects: &[&str]) {
        let (owner, book) = book.split_once('/').unwrap();
        for object in objects {
            let store = &*self.addr_store;
            AddressbookWriteStore::delete_object(store, owner, book, object, false)
                .await
                .unwrap();
        }
    }

    /// The text of a contact, unfolded; `None` once deleted.
    async fn text(&self, book: &str, object: &str) -> Option<String> {
        let (owner, book) = book.split_once('/').unwrap();
        let store = &*self.addr_store;
        let found = AddressbookReadStore::get_object(store, owner, book, object, false).await;
        found.ok().map(|o| o.get_vcf().replace("\r\n ", ""))
    }

    /// Ann's only contact beside those named.
    async fn new_one(&self, known: &[&str]) -> String {
        let store = &*self.addr_store;
        let all = AddressbookReadStore::get_objects(store, "ann", "contacts")
            .await
            .unwrap();
        let mut new = all
            .into_iter()
            .map(|o| o.0)
            .filter(|o| !known.contains(&&**o));
        let one = new.next().unwrap();
        assert_eq!(new.next(), None);
        one
    }
}

struct Ann {
    ctx: Ctx,
    cookie: String,
}

impl Ann {
    async fn new() -> Self {
        let ctx = setup().await;
        let cookie = ctx.ann().await;
        ctx.addressbook("ann", "contacts").await;
        ctx.card("ann/contacts", "hana", HANA.into()).await;
        let karl = "FN:Karl Weber\r\nTEL:+44 7700 900146\r\nEMAIL:karl@example.org";
        ctx.card("ann/contacts", "karl", vcf("karl-uid", karl))
            .await;
        Self { ctx, cookie }
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let body = body.to_string();
        let res = post_from(&self.ctx.app, &self.cookie, ORIGIN, path, body).await;
        let status = res.status();
        let text = body_text(res).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn done(&self, path: &str, body: Value) -> Value {
        let (status, answer) = self.post(path, body).await;
        assert!(status.is_success(), "{path} {status} {answer}");
        answer
    }

    async fn get(&self, path: &str) -> Response {
        let req = Request::get(path)
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::ACCEPT_LANGUAGE, "en")
            .header(header::COOKIE, &self.cookie);
        send(&self.ctx.app, req.body(Body::empty()).unwrap()).await
    }

    /// A page of any part of Diarium.
    async fn any_page(&self, path: &str) -> String {
        let res = self.get(path).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        body_text(res).await
    }

    async fn page(&self, path: &str) -> String {
        page(&self.ctx.app, &self.cookie, path).await
    }

    /// The page of a group, from its link in the menu.
    async fn group(&self, name: &str) -> String {
        self.page(&format!("?g={}", group_id(&self.page("").await, name)))
            .await
    }

    async fn text(&self, object: &str) -> String {
        self.ctx.text("ann/contacts", object).await.unwrap()
    }

    async fn undo(&self, answer: &Value) -> StatusCode {
        self.post("undo", json!({"undo": answer["undo"]})).await.0
    }

    /// The version of a contact, as its form has it.
    async fn tag(&self, book: &str, object: &str) -> String {
        let book = book.replace('/', "%2F");
        let page = self.page(&format!("/edit?c={book}&o={object}")).await;
        let at = page.split("data-tag=\"").nth(1).unwrap();
        at.split('"').next().unwrap().to_owned()
    }

    async fn save(&self, object: &str, more: Value) -> Value {
        let mut body =
            json!({"contact": at(object), "tag": self.tag("ann/contacts", object).await});
        for (k, v) in more.as_object().unwrap() {
            body[k] = v.clone();
        }
        self.done("save", body).await
    }
}

/// What the menu of `page` calls a group in its link.
fn group_id(page: &str, name: &str) -> String {
    let mut links = page.split("/contacts?g=").skip(1);
    let is_it = |link: &&str| {
        let link = link.split("</a>").next().unwrap();
        link.contains(&format!(">{name}</span>"))
    };
    let link = links.find(is_it).unwrap_or_else(|| panic!("no {name}"));
    link.split('"').next().unwrap().to_owned()
}

fn at(object: &str) -> Value {
    json!({"c": "ann/contacts", "o": object})
}

fn without_rev(vcf: &str) -> Vec<&str> {
    vcf.lines().filter(|l| !l.starts_with("REV")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_opens_or_changes_anything_without_a_session() {
    let ann = Ann::new().await;
    let a = &ann.ctx.app;
    for path in PAGES {
        let res = open(a, &ann.cookie, path).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        if !path.starts_with("/photo") {
            let text = body_text(res).await;
            assert!(!text.contains(" style="), "{path}");
            assert!(
                path == "/export" || !text.contains("<script>alert"),
                "{path}"
            );
        }
        assert_eq!(open(a, "", path).await.status(), StatusCode::SEE_OTHER);
    }
    for path in WRITES {
        let res = post_from(a, "", ORIGIN, path, "{}".into()).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
        let evil = "https://evil.example";
        let res = post_from(a, &ann.cookie, evil, path, "{}".into()).await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
        let huge = format!("{{\"x\":\"{}\"}}", "a".repeat(5_000_000));
        for body in [huge, "{}".repeat(2), "[".repeat(9000), "null".into()] {
            let res = post_from(a, &ann.cookie, ORIGIN, path, body).await;
            assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        }
    }
    let push = Push::Revoke {
        user_id: 1,
        revocation: 2,
        epoch: 0,
    };
    let reply: Reply<()> = penates_core::auth::call(
        &ann.ctx.penates.sessions().push_socket_path(),
        penates_core::effective_uid(),
        &push,
    )
    .await
    .unwrap();
    assert_eq!(reply, Reply::Ok(()));
    for path in PAGES {
        let res = open(a, &ann.cookie, path).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
    }
    for path in WRITES {
        let res = post_from(a, &ann.cookie, ORIGIN, path, "{}".into()).await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER, "{path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_sees_and_changes_only_what_is_shared_with_them() {
    let ann = Ann::new().await;
    let ctx = &ann.ctx;
    ok(&ctx.app, "bob", "calendars_list", json!({})).await;
    ok(&ctx.app, "cyd", "calendars_list", json!({})).await;
    ctx.addressbook("bob", "private").await;
    ctx.addressbook("cyd", "family").await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let secret = vcf(
        "s",
        &format!("FN:Secret Sam\r\nTEL:+44 7700 900136\r\nPHOTO;ENCODING=b:{PNG}"),
    );
    ctx.card("bob/private", "sam", secret.clone()).await;
    ctx.card("cyd/family", "sue", vcf("t", "FN:Shared Sue"))
        .await;

    for path in ["", "?q=su", "/pick", "/doubles", "/export"] {
        let text = ann.page(path).await;
        assert!(!text.contains("Secret Sam"), "{path}");
        assert!(path == "/doubles" || text.contains("Shared Sue"), "{path}");
    }
    let theirs = json!({"c": "bob/private", "o": "sam"});
    let query = "c=bob%2Fprivate&o=sam";
    for path in ["contact", "edit", "photo", "export", "with"] {
        let res = open(&ctx.app, &ann.cookie, &format!("/{path}?{query}")).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        assert!(!body_text(res).await.contains("Secret"));
    }
    let path = format!("/doubles?{query}&c2=ann%2Fcontacts&o2=hana");
    assert_eq!(
        open(&ctx.app, &ann.cookie, &path).await.status(),
        StatusCode::NOT_FOUND
    );
    let tag = ann.tag("ann/contacts", "hana").await;
    let pair = json!({"one": at("hana"), "one_tag": tag, "two": theirs, "two_tag": "x"});
    for (path, body) in [
        (
            "save",
            json!({"contact": theirs, "tag": "x", "first": "Mine"}),
        ),
        ("save", json!({"book": "bob/private", "first": "Mine"})),
        (
            "save",
            json!({"contact": at("hana"), "tag": tag, "book": "bob/private"}),
        ),
        ("delete", json!({"contacts": [at("hana"), theirs]})),
        ("star", json!({"contact": theirs, "on": true})),
        (
            "group",
            json!({"contacts": [theirs], "group": "Mine", "on": true}),
        ),
        (
            "apart",
            json!({"one": at("hana"), "two": theirs, "apart": true}),
        ),
        ("merge", json!({"pairs": [pair]})),
        ("restore", json!({"contact": theirs})),
        ("prefs", json!({"by_last": false, "book": "bob/private"})),
        ("import?b=bob%2Fprivate", json!("x")),
    ] {
        let (status, answer) = ann.post(path, body).await;
        assert!(status.is_client_error(), "{path} {status} {answer}");
    }
    // A shared book can be changed, but its contacts are not merged with one's own.
    let sue = json!({"c": "cyd/family", "o": "sue"});
    let sue_tag = ann.tag("cyd/family", "sue").await;
    let pair = json!({"one": at("hana"), "one_tag": tag, "two": sue, "two_tag": sue_tag});
    let (status, _) = ann.post("merge", json!({"pairs": [pair]})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = json!({"contact": sue, "tag": sue_tag, "org": "Tern"});
    ann.done("save", body).await;
    // Undo is of the one who did it, and stops with the access.
    let gone = ann.done("delete", json!({"contacts": [sue]})).await;
    ctx.principals
        .remove_membership("ann", "cyd")
        .await
        .unwrap();
    assert_ne!(ann.undo(&gone).await, StatusCode::NO_CONTENT);
    assert_eq!(ctx.text("cyd/family", "sue").await, None);

    assert_eq!(ctx.text("bob/private", "sam").await, Some(secret));
    assert_eq!(ann.text("hana").await, HANA);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_leaves_the_rest_as_the_phone_wrote_it() {
    let ann = Ann::new().await;
    // Nothing sent, nothing written.
    let answer = ann.save("hana", json!({})).await;
    assert_eq!(answer["undo"], Value::Null);
    assert_eq!(ann.text("hana").await, HANA);

    ann.save("hana", json!({"org": "Quay Books", "last": "Tern"}))
        .await;
    let text = ann.text("hana").await;
    let expected = HANA
        .replace(
            "N:Sato;Hana;;;\r\nFN:Hana Sato",
            "N:Tern;Hana;;;\r\nFN:Hana Tern",
        )
        .replace("END:VCARD", "ORG:Quay Books\r\nEND:VCARD");
    assert_eq!(without_rev(&text), without_rev(&expected));

    // A phone changes it while a form is open.
    let tag = ann.tag("ann/contacts", "hana").await;
    let moved = text.replace("Quay Books", "Other Books");
    ann.ctx.card("ann/contacts", "hana", moved.clone()).await;
    let body = json!({"contact": at("hana"), "tag": tag, "job": "Buyer"});
    let (status, answer) = ann.post("save", body).await;
    assert_eq!(
        (status, &answer["changed"]),
        (StatusCode::CONFLICT, &json!(true))
    );
    assert_eq!(ann.undo(&answer).await, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(ann.text("hana").await, moved);

    // Undo puts back the very text.
    let answer = ann
        .save(
            "hana",
            json!({"note": "New", "birthday": null, "photo": null}),
        )
        .await;
    let text = ann.text("hana").await;
    assert!(!text.contains("BDAY") && !text.contains("PHOTO") && text.contains("NOTE:New"));
    assert_eq!(ann.undo(&answer).await, StatusCode::NO_CONTENT);
    assert_eq!(ann.text("hana").await, moved);
    assert_eq!(ann.undo(&answer).await, StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread")]
async fn contacts_are_made_moved_deleted_and_brought_back() {
    let ann = Ann::new().await;
    let made = json!({
        "first": "Milo", "last": "Hart", "book": "ann/contacts", "groups": ["Friends"],
        "emails": [{"kind": "work", "value": "milo@example.org"}],
        "phones": [{"kind": "mobile", "value": "+44 7700 900111"}],
        "addresses": [{"kind": "home", "value": {"street": "1 Mill Lane", "town": "Leeds"}}],
        "birthday": {"day": 29, "month": 2}, "photo": PNG,
    });
    let answer = ann.done("save", made).await;
    let milo = answer["contact"]["o"].as_str().unwrap().to_owned();
    let text = ann.text(&milo).await;
    for line in [
        "N:Hart;Milo;;;",
        "FN:Milo Hart",
        "TEL;TYPE=CELL:+44 7700 900111",
        "ADR;TYPE=HOME:;;1 Mill Lane;Leeds;;;",
        "BDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29",
        "CATEGORIES:Friends",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }
    let page = ann.group("Friends").await;
    assert!(
        page.contains("Milo Hart") && page.contains("Hana Sato") && !page.contains("Karl Weber")
    );

    for wrong in [
        json!({}),
        json!({"first": " "}),
        json!({"first": "A", "emails": [{"value": "nope"}]}),
        json!({"first": "A", "phones": [{"value": "call me"}]}),
        json!({"first": "A", "birthday": {"day": 30, "month": 2}}),
        json!({"first": "A", "birthday": {"day": 29, "month": 2, "year": 2023}}),
        json!({"first": "A\u{7}"}),
        json!({"first": "A".repeat(501)}),
        json!({"first": "A", "photo": "PHN2Zy8+"}),
        json!({"first": "A", "photo": "%"}),
        json!({"first": "A", "groups": [""]}),
        json!({"first": "A", "what": 1}),
        json!({"first": "A", "phones": vec![json!({"value": "123"}); 21]}),
    ] {
        let (status, _) = ann.post("save", wrong.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{wrong}");
    }

    // To another book: the same contact there, this one in the trash, and still a favorite.
    ann.ctx.addressbook("ann", "work").await;
    ann.done("star", json!({"contact": at("hana"), "on": true}))
        .await;
    let moved = ann.save("hana", json!({"book": "ann/work"})).await;
    let there = moved["contact"]["o"].as_str().unwrap();
    let text = ann.ctx.text("ann/work", there).await.unwrap();
    assert_eq!(without_rev(&text), without_rev(HANA));
    assert_eq!(ann.ctx.text("ann/contacts", "hana").await, None);
    assert!(ann.page("").await.contains("Favorites"));
    assert_eq!(ann.undo(&moved).await, StatusCode::NO_CONTENT);
    assert_eq!(ann.text("hana").await, HANA);
    assert_eq!(ann.ctx.text("ann/work", there).await, None);

    let gone = ann
        .done("delete", json!({"contacts": [at("hana"), at("karl")]}))
        .await;
    let page = ann.page("").await;
    assert!(!page.contains("Hana Sato") && !page.contains("Karl Weber"));
    assert!(ann.page("/trash").await.contains("Karl Weber"));
    ann.done("restore", json!({"contact": at("karl")})).await;
    // One of the two is back already: nothing is done by halves.
    assert_eq!(ann.undo(&gone).await, StatusCode::CONFLICT);
    assert_eq!(ann.ctx.text("ann/contacts", "hana").await, None);
    ann.done("restore", json!({"contact": at("hana")})).await;
    assert_eq!(ann.text("hana").await, HANA);
}

#[tokio::test(flavor = "multi_thread")]
async fn groups_are_kept_the_way_each_phone_has_them() {
    let ann = Ann::new().await;
    let both = json!([at("hana"), at("karl")]);
    let answer = ann
        .done(
            "group",
            json!({"contacts": both, "group": "Book, club", "on": true}),
        )
        .await;
    assert!(
        ann.text("hana")
            .await
            .contains("CATEGORIES:Friends,Book\\, club")
    );
    assert!(ann.text("karl").await.contains("CATEGORIES:Book\\, club"));
    assert!(ann.group("Book, club").await.contains("2 contacts"));
    assert_eq!(ann.undo(&answer).await, StatusCode::NO_CONTENT);
    assert_eq!(ann.text("hana").await, HANA);

    // An iPhone has groups as objects of their own.
    let ctx = &ann.ctx;
    ctx.addressbook("ann", "iphone").await;
    let club = "X-ADDRESSBOOKSERVER-KIND:group\r\nN:Climbing\r\nFN:Climbing\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zoe-uid";
    ctx.card("ann/iphone", "club", vcf("club-uid", club)).await;
    ctx.card("ann/iphone", "zoe", vcf("zoe-uid", "FN:Zoe Lind"))
        .await;
    ctx.card("ann/iphone", "adam", vcf("adam-uid", "FN:Adam Fischer"))
        .await;
    let zoe = ctx.text("ann/iphone", "zoe").await;
    let page = ann.group("Climbing").await;
    assert!(page.contains("Zoe Lind") && page.contains("1 contact<"));
    let pick = ann.page("/pick").await;
    assert_eq!(pick.matches("name=\"who\"").count(), 4);
    let adam = json!({"c": "ann/iphone", "o": "adam"});
    ann.done(
        "group",
        json!({"contacts": [adam], "group": "Climbing", "on": true}),
    )
    .await;
    ann.done(
        "group",
        json!({"contacts": [adam], "group": "New one", "on": true}),
    )
    .await;
    assert!(
        ctx.text("ann/iphone", "club")
            .await
            .unwrap()
            .contains("MEMBER:urn:uuid:adam-uid")
    );
    assert!(
        !ctx.text("ann/iphone", "adam")
            .await
            .unwrap()
            .contains("CATEGORIES")
    );
    assert!(ann.group("New one").await.contains("Adam Fischer"));

    let taken = json!({"group": "Climbing", "name": "Friends"});
    assert_eq!(
        ann.post("regroup", taken).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    ann.done("regroup", json!({"group": "Climbing", "name": "Rocks"}))
        .await;
    assert!(
        ctx.text("ann/iphone", "club")
            .await
            .unwrap()
            .contains("FN:Rocks")
    );
    ann.done("regroup", json!({"group": "Rocks"})).await;
    assert_eq!(ctx.text("ann/iphone", "club").await, None);
    assert_eq!(ctx.text("ann/iphone", "zoe").await, zoe);
    ann.done("regroup", json!({"group": "Friends", "name": "Pals"}))
        .await;
    let hana = ann.text("hana").await;
    assert_eq!(
        without_rev(&hana),
        without_rev(&HANA.replace("Friends", "Pals"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn doubles_are_merged_only_when_asked_and_can_be_undone() {
    let ann = Ann::new().await;
    let ctx = &ann.ctx;
    let import = "FN:Hana (books)\r\nTEL:07700 900136\r\nTEL:+44 20 7946 0999\r\nBDAY:1991-02-28\r\nURL:https://books.example.org";
    ctx.card("ann/contacts", "import", vcf("import-uid", import))
        .await;
    // A couple with one landline is two people.
    ctx.card(
        "ann/contacts",
        "anna",
        vcf("anna-uid", "FN:Anna Weber\r\nTEL:+44 7700 900146"),
    )
    .await;
    let before = ann.text("import").await;
    let page = ann.page("/doubles").await;
    assert!(page.contains("1 pair looks") && page.contains("Hana (books)"));
    assert!(!page.contains("Anna Weber"));

    ann.done(
        "apart",
        json!({"one": at("import"), "two": at("hana"), "apart": true}),
    )
    .await;
    assert!(ann.page("/doubles").await.contains("No double left"));
    ann.done(
        "apart",
        json!({"one": at("hana"), "two": at("import"), "apart": false}),
    )
    .await;

    let pair = |one_tag: &str, two_tag: &str, second: bool| json!({"pairs": [{"one": at("hana"), "one_tag": one_tag, "two": at("import"), "two_tag": two_tag, "second_name": second}]});
    let one = ann.tag("ann/contacts", "hana").await;
    let two = ann.tag("ann/contacts", "import").await;
    assert_eq!(
        ann.post("merge", pair(&one, "old", false)).await.0,
        StatusCode::CONFLICT
    );
    ann.done("star", json!({"contact": at("import"), "on": true}))
        .await;
    let answer = ann.done("merge", pair(&one, &two, false)).await;
    let text = ann.text("hana").await;
    let lines: Vec<&str> = text.lines().collect();
    for line in HANA.lines().filter(|l| !l.starts_with("NOTE")) {
        assert!(lines.contains(&line), "{line}");
    }
    for more in [
        "TEL:+44 20 7946 0999",
        "URL:https://books.example.org",
        "1991-02-28",
    ] {
        assert!(text.contains(more), "{more} in {text}");
    }
    assert!(!text.contains("07700"));
    assert_eq!(ctx.text("ann/contacts", "import").await, None);
    assert!(ann.page("").await.contains("Favorites"));
    assert_eq!(ann.undo(&answer).await, StatusCode::NO_CONTENT);
    assert_eq!(ann.text("hana").await, HANA);
    assert_eq!(ann.text("import").await, before);

    let answer = ann.done("merge", pair(&one, &two, true)).await;
    assert!(ann.text("hana").await.contains("FN:Hana (books)"));
    // Changed since: the merge stays as it is.
    ctx.card("ann/contacts", "hana", HANA.into()).await;
    assert_eq!(ann.undo(&answer).await, StatusCode::CONFLICT);
    assert_eq!(ann.text("hana").await, HANA);
}

#[tokio::test(flavor = "multi_thread")]
async fn files_are_imported_beside_what_is_there() {
    let ann = Ann::new().await;
    let a = &ann.ctx.app;
    let old = HANA.replace("Hana Sato", "Old Hana");
    let file = format!(
        "{old}BEGIN:VCARD\r\nVERSION:3.0\r\nFN:New Nora\r\nX-KEEP:1\r\nEND:VCARD\r\n\
         BEGIN:VCARD\r\nVERSION:3.0\r\nTEL;broken\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Cut"
    );
    let path = "import?b=ann%2Fcontacts";
    let res = post_from(a, &ann.cookie, ORIGIN, path, file).await;
    assert_eq!(res.status(), StatusCode::OK);
    let answer: Value = serde_json::from_str(&body_text(res).await).unwrap();
    assert_eq!(
        (&answer["added"], &answer["known"], &answer["unreadable"]),
        (&json!(1), &json!(1), &json!(1))
    );
    assert_eq!(ann.text("hana").await, HANA);
    let nora = ann.ctx.new_one(&["hana", "karl"]).await;
    assert!(ann.text(&nora).await.contains("X-KEEP:1"));
    let export = open(a, &ann.cookie, "/export").await;
    let kind = &export.headers()[header::CONTENT_DISPOSITION];
    assert_eq!(kind, "attachment; filename=\"contacts.vcf\"");
    let all = body_text(export).await;
    assert_eq!(all.matches("BEGIN:VCARD").count(), 3);
    assert!(all.contains(HANA));
    assert_eq!(ann.undo(&answer).await, StatusCode::NO_CONTENT);
    assert_eq!(ann.ctx.text("ann/contacts", &nora).await, None);

    for bad in ["", "hello", "BEGIN:VCALENDAR\r\nEND:VCALENDAR"] {
        let res = post_from(a, &ann.cookie, ORIGIN, path, bad.into()).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_photo_is_only_ever_a_picture() {
    let ann = Ann::new().await;
    let a = &ann.ctx.app;
    let res = open(a, &ann.cookie, "/photo?c=ann%2Fcontacts&o=hana").await;
    let headers = res.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(policy.contains("default-src 'none'"), "{policy}");
    // Asked again each time, so that a session that ended shows it no more.
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    let version = headers[header::ETAG].clone();
    let again = |cookie: String, version: axum::http::HeaderValue| {
        let req = Request::get(format!("{HOME}/photo?c=ann%2Fcontacts&o=hana"))
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::COOKIE, cookie)
            .header(header::IF_NONE_MATCH, version);
        send(a, req.body(Body::empty()).unwrap())
    };
    let res = again(ann.cookie.clone(), version.clone()).await;
    assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(res.headers()[header::CACHE_CONTROL], "private, no-cache");
    assert_eq!(body_text(res).await, "");
    let res = again("penates_session=none".into(), version.clone()).await;
    assert!(res.status().is_redirection() || res.status().is_client_error());
    ann.save("hana", json!({"job": "Baker"})).await;
    let res = again(ann.cookie.clone(), version).await;
    assert_eq!(res.status(), StatusCode::OK);

    for (id, photo) in [
        (
            "svg",
            "PHOTO;ENCODING=b;TYPE=PNG:PHN2ZyBvbmxvYWQ9ImFsZXJ0KDEpIi8+",
        ),
        ("far", "PHOTO;VALUE=uri:https://tracker.example/me.png"),
    ] {
        let fields = format!("FN:{id}\r\n{photo}");
        ann.ctx.card("ann/contacts", id, vcf(id, &fields)).await;
        let query = format!("?c=ann%2Fcontacts&o={id}");
        let res = open(a, &ann.cookie, &format!("/photo{query}")).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{id}");
        assert!(
            !ann.page(&format!("/contact{query}"))
                .await
                .contains("tracker.example")
        );
        // And it stays in the contact.
        ann.save(id, json!({"job": "Baker"})).await;
        assert!(ann.text(id).await.contains(photo), "{id}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_found_sorted_and_linked() {
    let ann = Ann::new().await;
    let ctx = &ann.ctx;
    ctx.card(
        "ann/contacts",
        "zoe",
        vcf("z", "N:Álvarez;Zoé;;;\r\nFN:Zoé Álvarez"),
    )
    .await;
    let order = |page: &str| {
        let mut at: Vec<(usize, &str)> = ["Hana Sato", "Karl Weber", "Zoé Álvarez"]
            .map(|n| (page.find(&format!(">{n}<")).unwrap(), n))
            .into();
        at.sort_unstable();
        at.map_names()
    };
    assert_eq!(
        order(&ann.page("").await),
        ["Hana Sato", "Karl Weber", "Zoé Álvarez"]
    );
    ann.done("prefs", json!({"by_last": true, "book": "ann/contacts"}))
        .await;
    assert_eq!(
        order(&ann.page("").await),
        ["Zoé Álvarez", "Hana Sato", "Karl Weber"]
    );
    for (query, name) in [
        ("alvarez%20zoe", "Zoé Álvarez"),
        ("07700%20900146", "Karl Weber"),
        ("friends", "Hana Sato"),
        ("books.example", "Hana Sato"),
    ] {
        let page = ann.page(&format!("?q={query}")).await;
        assert!(
            page.contains(&format!(">{name}<")) && page.contains("1 contact<"),
            "{query}"
        );
    }
    assert!(
        ann.page("?q=%3Cb%3Enobody")
            .await
            .contains("“&lt;b&gt;nobody”")
    );
    let page = ann.page("/contact?c=ann%2Fcontacts&o=hana").await;
    for part in [
        ">Shop<",
        ">Mobile<",
        "Hanako",
        "/frontend/agenda/new?wb=ann%2Fcontacts&amp;wo=hana",
    ] {
        assert!(page.contains(part), "{part}");
    }
    let form = ann.page("/edit?c=ann%2Fcontacts&o=hana").await;
    assert!(
        form.contains("2 fields this page doesn't change (a chat or social account, nickname)")
    );

    let from = "2035-06-12T12:00:00+02:00";
    create(
        &ctx.app,
        "ann",
        "ann/home",
        "Lunch with Hana Sato",
        from,
        "2035-06-12T13:00:00+02:00",
    )
    .await;
    let with = ann.page("/with?c=ann%2Fcontacts&o=hana").await;
    assert!(with.contains("Lunch with Hana Sato") && with.contains("/frontend/agenda/event?"));
}

trait Names<'a> {
    fn map_names(self) -> Vec<&'a str>;
}

impl<'a> Names<'a> for Vec<(usize, &'a str)> {
    fn map_names(self) -> Vec<&'a str> {
        self.into_iter().map(|(_, n)| n).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn vesta_changes_a_contact_without_losing_the_rest() {
    let ann = Ann::new().await;
    let change = json!({
        "addressbook_id": "ann/contacts", "uid": "hana-uid", "current_name": "Hana Sato",
        "emails": ["hana@books.example.org", "new@example.org"], "note": "Tea",
    });
    ok(&ann.ctx.app, "ann", "contact_update", change).await;
    let expected = HANA
        .replace(
            "EMAIL;type=INTERNET;type=HOME;type=pref:hana@example.org\r\n",
            "",
        )
        .replace(
            "Shop\r\n",
            "Shop\r\nEMAIL;TYPE=INTERNET:new@example.org\r\n",
        )
        .replace("NOTE:<script>alert(1)</script>", "NOTE:Tea");
    let text = ann.text("hana").await;
    let sorted = |text: &str| {
        let mut lines: Vec<String> = without_rev(text).into_iter().map(str::to_owned).collect();
        lines.sort_unstable();
        lines
    };
    assert_eq!(sorted(&text), sorted(&expected));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pages_say_which_words_were_searched() {
    let ann = Ann::new().await;
    let ctx = &ann.ctx;
    let books = ctx.addressbook("ann", "found");
    books.await;
    let card = |uid: &str, fields: &str| vcf(uid, fields);
    let zoe = "FN:Zoé Martin\r\nTEL:+33 6 12 34 56 78\r\nNICKNAME:Zouzou\r\nCATEGORIES:Choir";
    ctx.card("ann/found", "z", card("z", zoe)).await;
    let martine = card("m", "FN:Aline Durand\r\nORG:Martinet");
    ctx.card("ann/found", "m", martine).await;
    for q in ["zoe", "zouzou", "choir", "0612345678", "martin%20zo"] {
        let text = ann.page(&format!("?q={q}")).await;
        assert!(text.contains("Zoé Martin"), "{q}");
        assert!(!text.contains("Nothing for"), "{q}");
    }
    let text = ann.page("?q=martin").await;
    let at = |name: &str| text.find(&format!(">{name}<")).expect(name);
    assert!(at("Zoé Martin") < at("Aline Durand"), "whole words first");
    let text = ann.page("?q=zouzuo").await;
    assert!(text.contains("Zoé Martin") && text.contains("Nothing for “zouzuo”"));
    let text = ann.page("?q=nobodyhere").await;
    assert!(text.contains("Nobody found") && !text.contains("Nothing for"));

    let event = format!(
        "DTSTART;VALUE=DATE:{}\r\nSUMMARY:Dentist\r\nATTENDEE;CN=Hana Lee:mailto:hana@example.net",
        crate::day(2).0
    );
    ctx.calendar("ann", "found", None).await;
    ctx.event("ann", "found", "d", &event).await;
    let search = async |q: &str| {
        let req = Request::get(format!("/frontend/agenda/search?q={q}"))
            .header(header::HOST, "127.0.0.1:7105")
            .header(header::COOKIE, &ann.cookie)
            .body(Body::empty())
            .unwrap();
        body_text(send(&ctx.app, req).await).await
    };
    for q in ["dentist", "the%20dentist", "hana", "hana@example.net"] {
        let text = search(q).await;
        assert!(
            text.contains("Dentist") && !text.contains("Nothing for"),
            "{q}"
        );
    }
    for q in ["dentsit", "dentist%20tomorrow"] {
        let text = search(q).await;
        assert!(text.contains("is what “dentist” finds"), "{q}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_never_writes_over_a_phone() {
    let ann = Ann::new().await;
    let phone = vcf("karl-uid", "FN:Karl from the phone");
    for round in 0..150 {
        let was = vcf("karl-uid", &format!("FN:Karl {round}"));
        ann.ctx.card("ann/contacts", "karl", was).await;
        let answer = ann.save("karl", json!({"job": "Baker"})).await;
        // At another point of the undo each time.
        let write = async {
            tokio::time::sleep(std::time::Duration::from_micros(round * 20)).await;
            ann.ctx.card("ann/contacts", "karl", phone.clone()).await;
        };
        let (undone, ()) = tokio::join!(ann.undo(&answer), write);
        assert_eq!(ann.text("karl").await, phone, "round {round}, {undone}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_given_on_a_phone_is_shown_and_stays() {
    let ann = Ann::new().await;
    let fields = "N:Martin;Claire;;;\r\nFN:Mum\r\nADR:PO Box 12;;;;;;";
    ann.ctx
        .card("ann/contacts", "mum", vcf("mum-uid", fields))
        .await;
    let form = ann.page("/edit?c=ann%2Fcontacts&o=mum").await;
    assert!(form.contains(r#"name="shown" value="Mum""#));
    assert!(form.contains("PO Box 12"));
    let form = ann.page("/edit?c=ann%2Fcontacts&o=hana").await;
    assert!(form.contains(r#"name="shown" value="""#));
    ann.save("mum", json!({"last": "Durand"})).await;
    let text = ann.text("mum").await;
    assert!(text.contains("N:Durand;Claire;;;\r\nFN:Mum\r\n"), "{text}");
    ann.save("mum", json!({"shown": "Mama"})).await;
    assert!(ann.text("mum").await.contains("FN:Mama\r\n"));
    ann.save("mum", json!({"shown": ""})).await;
    assert!(ann.text("mum").await.contains("FN:Claire Durand\r\n"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_an_older_phone_is_imported() {
    let ann = Ann::new().await;
    let file = "BEGIN:VCARD\r\nVERSION:2.1\r\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=B6rg;;;\r\n\
TEL;CELL:+44 7700 900155\r\nNOTE;ENCODING=QUOTED-PRINTABLE:one=\r\n two\r\nEND:VCARD\r\n";
    let path = "import?b=ann%2Fcontacts";
    let res = post_from(&ann.ctx.app, &ann.cookie, ORIGIN, path, file.into()).await;
    let answer: Value = serde_json::from_str(&body_text(res).await).unwrap();
    assert_eq!(answer["added"], json!(1), "{answer}");
    let text = ann.text(&ann.ctx.new_one(&["hana", "karl"]).await).await;
    for line in [
        "VERSION:3.0",
        "N:Müller;Jörg;;;",
        "FN:Jörg Müller",
        "TEL;TYPE=CELL:+44 7700 900155",
        "NOTE:one two",
    ] {
        assert!(text.contains(&format!("{line}\r\n")), "{line} in {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_contact_whose_id_is_a_uri_keeps_its_groups() {
    let ann = Ann::new().await;
    let book = "ann/contacts";
    let one = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:kim-1\r\nFN:Kim\r\nEND:VCARD\r\n";
    ann.ctx.card(book, "kim", one.into()).await;
    let group = "FN:Climbing\r\nX-ADDRESSBOOKSERVER-KIND:group\r\n\
X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:kim-1";
    ann.ctx.card(book, "group", vcf("g-1", group)).await;
    let page = ann.page("/contact?c=ann%2Fcontacts&o=kim").await;
    assert!(page.contains("Climbing"));
    let body = json!({"pairs": [{
        "one": at("karl"), "one_tag": ann.tag(book, "karl").await,
        "two": at("kim"), "two_tag": ann.tag(book, "kim").await, "second_name": false,
    }]});
    ann.done("merge", body).await;
    let text = ann.text("group").await;
    assert!(text.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:karl-uid\r\n"));
    assert!(!text.contains("kim-1"), "{text}");
}

/// The values in the query of each address in `page`, decoded, with that address and their name.
fn queries(page: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for attribute in [
        " href=\"",
        " src=\"",
        " action=\"",
        " data-url=\"",
        " data-href=\"",
    ] {
        for link in page.split(attribute).skip(1) {
            let link = link.split('"').next().unwrap().replace("&amp;", "&");
            let Some((path, query)) = link.split_once('?') else {
                continue;
            };
            for part in query.split('&') {
                let (name, value) = part.split_once('=').unwrap_or((part, ""));
                let mut bytes = Vec::new();
                let mut rest = value.bytes();
                while let Some(b) = rest.next() {
                    bytes.push(match b {
                        b'+' => b' ',
                        b'%' => {
                            let hex = [rest.next().unwrap(), rest.next().unwrap()];
                            u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap()
                        }
                        b => b,
                    });
                }
                let value = String::from_utf8(bytes).unwrap().to_lowercase();
                out.push((path.to_owned(), name.to_owned(), value));
            }
        }
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn no_link_says_who_or_which_group() {
    let ann = Ann::new().await;
    let book = "ann/contacts";
    ann.ctx.delete_all(book, &["hana", "karl"]).await;
    for (id, name) in [("c1", "Iris Okafor"), ("c2", "Iris J Okafor")] {
        let fields = format!(
            "FN:{name}\r\nEMAIL:iris@clinic.example\r\nTEL:+44 7700 900188\r\nORG:Tern Clinic\r\n\
ADR:;;9 Heron Way;Leeds;;;\r\nCATEGORIES:Oncology,Night shift\r\nPHOTO;ENCODING=b;TYPE=PNG:{PNG}"
        );
        ann.ctx.card(book, id, vcf(id, &fields)).await;
    }
    let of = "c=ann%2Fcontacts&o=c1";
    let group = group_id(&ann.page("").await, "Oncology");
    let mut paths: Vec<String> = [
        "",
        "?q=iris",
        "?q=nobody+at+all",
        "/new",
        "/new?q=Iris",
        "/pick",
        "/birthdays",
        "/doubles",
        "/settings",
        "/trash",
    ]
    .map(|p| format!("{HOME}{p}"))
    .into();
    for page in ["contact", "with", "edit"] {
        paths.push(format!("{HOME}/{page}?{of}"));
    }
    paths.push(format!("{HOME}?g={group}"));
    paths.push(format!("{HOME}/new?g={group}"));
    paths.push("/frontend/agenda".into());
    paths.push("/frontend/agenda/new?wb=ann%2Fcontacts&wo=c1".into());
    let words = [
        "iris", "okafor", "clinic", "tern", "heron", "leeds", "900188", "oncology", "night",
        "shift", "nobody", "@",
    ];
    let mut seen = 0;
    for path in paths {
        let page = ann.any_page(&path).await;
        for (to, name, value) in queries(&page) {
            // What was searched has its own name, which no log keeps. The map is another site.
            if name == "q" && to.starts_with(HOME) || to.starts_with("https://www.openstreetmap") {
                continue;
            }
            seen += 1;
            let said = words.iter().find(|w| value.contains(**w));
            assert_eq!(said, None, "{to}?{name}={value} in {path}");
        }
    }
    assert!(seen > 100, "{seen}");
    let script = include_str!("../../crates/frontend/public/assets/penates/contacts.js");
    assert!(!script.contains("{ g: "));

    // A group is still found after each change, by the answer.
    let to = json!({"contacts": [at("c1")], "group": "Chess", "on": true});
    let answer = ann.done("group", to).await;
    let chess = answer["group"].as_str().unwrap();
    assert!(
        ann.page(&format!("?g={chess}"))
            .await
            .contains(">Chess</h1>")
    );
    let answer = ann
        .done("regroup", json!({"group": "Chess", "name": "Go"}))
        .await;
    let go = answer["group"].as_str().unwrap();
    assert_ne!(go, chess);
    let same = ann
        .done("regroup", json!({"group": "Go", "name": "Go"}))
        .await;
    assert_eq!(same["group"], answer["group"]);
    assert!(ann.page(&format!("?g={go}")).await.contains(">Go</h1>"));
    for gone in [chess, "Go", "0", "é"] {
        let gone = gone.replace('é', "%C3%A9");
        let res = open(&ann.ctx.app, &ann.cookie, &format!("?g={gone}")).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{gone}");
    }
    let form = ann.page(&format!("/new?g={group}")).await;
    assert!(form.contains(r#"data-group="Oncology" aria-pressed="true""#));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_starts_with_a_guest_only_from_a_contact_one_may_read() {
    let ann = Ann::new().await;
    let ctx = &ann.ctx;
    ok(&ctx.app, "bob", "calendars_list", json!({})).await;
    ok(&ctx.app, "cyd", "calendars_list", json!({})).await;
    ctx.addressbook("bob", "private").await;
    ctx.addressbook("cyd", "family").await;
    ctx.principals.add_membership("ann", "cyd").await.unwrap();
    let sam = "FN:Sam\r\nEMAIL:sam@secret.example";
    ctx.card("bob/private", "sam", vcf("s", sam)).await;
    let sue = "FN:Sue\r\nEMAIL:sue@shared.example\r\nEMAIL:sue2@shared.example";
    ctx.card("cyd/family", "sue", vcf("t", sue)).await;
    ctx.card("ann/contacts", "deaf", vcf("d", "FN:No Mail"))
        .await;

    let new = |book: &str, object: &str| {
        format!(
            "/frontend/agenda/new?wb={}&wo={object}",
            book.replace('/', "%2F")
        )
    };
    let own = ann.any_page(&new("ann/contacts", "hana")).await;
    assert!(own.contains("hana@example.org"));
    let shared = new("cyd/family", "sue");
    let page = ann.any_page(&shared).await;
    assert!(page.contains("sue@shared.example") && !page.contains("sue2@"));
    assert!(
        ann.any_page(&new("ann/contacts", "deaf"))
            .await
            .contains("id=\"form\"")
    );
    ctx.principals
        .remove_membership("ann", "cyd")
        .await
        .unwrap();
    for path in [
        shared,
        new("bob/private", "sam"),
        new("ann/contacts", "nobody"),
        new("bob", "sam"),
    ] {
        let res = ann.get(&path).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{path}");
        let text = body_text(res).await;
        assert!(!text.contains("secret.example") && !text.contains("shared.example"));
    }
    // An address in the link is not read.
    let page = ann
        .any_page("/frontend/agenda/new?g=eve%40example.net")
        .await;
    assert!(!page.contains("eve@example.net"));
}
