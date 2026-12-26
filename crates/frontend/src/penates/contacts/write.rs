//! The changes the script sends. The same-origin check is in `rustical_penates`.

use axum::Json;
use axum::extract::Query;
use axum::extract::rejection::{JsonRejection, StringRejection};
use axum::response::{IntoResponse, Response};
use http::StatusCode;
use rustical_penates::contacts::{self, Done, Merge, Prefs, Ref, Save, Why};
use serde::Deserialize;
use serde_json::json;

use super::{Shell, Signed, refused};

type Body<T> = Result<Json<T>, JsonRejection>;

fn done(shell: &Shell, result: contacts::Result<Done>) -> Response {
    match result {
        Ok(d) => {
            Json(json!({ "undo": d.undo, "contact": d.contact, "group": d.group })).into_response()
        }
        Err(why) => refused(shell.lang(), why),
    }
}

fn nothing(shell: &Shell, result: contacts::Result<()>) -> Response {
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(why) => refused(shell.lang(), why),
    }
}

/// The body, or why it cannot be read in words of the page.
macro_rules! read {
    ($shell:expr, $body:expr) => {
        match $body {
            Ok(Json(body)) => body,
            Err(JsonRejection::BytesRejection(_)) => return refused($shell.lang(), Why::Many),
            Err(_) => return refused($shell.lang(), Why::Request),
        }
    };
}

pub async fn save(shell: Shell, by: Signed, body: Body<Save>) -> Response {
    let body = match body {
        Err(JsonRejection::BytesRejection(_)) => return refused(shell.lang(), Why::Photo),
        body => read!(shell, body),
    };
    done(&shell, by.contacts.save(&by.user, body).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct These {
    contacts: Vec<Ref>,
}

pub async fn delete(shell: Shell, by: Signed, body: Body<These>) -> Response {
    let body = read!(shell, body);
    done(&shell, by.contacts.delete(&by.user, &body.contacts).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    undo: String,
}

pub async fn undo(shell: Shell, by: Signed, body: Body<Undo>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.contacts.undo(&by.user, &body.undo).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Star {
    contact: Ref,
    on: bool,
}

pub async fn star(shell: Shell, by: Signed, body: Body<Star>) -> Response {
    let body = read!(shell, body);
    let result = by.contacts.set_star(&by.user, &body.contact, body.on).await;
    nothing(&shell, result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    contacts: Vec<Ref>,
    group: String,
    on: bool,
}

pub async fn group(shell: Shell, by: Signed, body: Body<Group>) -> Response {
    let Group {
        contacts,
        group,
        on,
    } = read!(shell, body);
    let result = by.contacts.set_group(&by.user, &contacts, &group, on);
    done(&shell, result.await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Regroup {
    group: String,
    /// Its new name, or none to delete it.
    name: Option<String>,
}

pub async fn regroup(shell: Shell, by: Signed, body: Body<Regroup>) -> Response {
    let body = read!(shell, body);
    let result = by
        .contacts
        .change_group(&by.user, &body.group, body.name.as_deref());
    done(&shell, result.await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apart {
    one: Ref,
    two: Ref,
    apart: bool,
}

pub async fn apart(shell: Shell, by: Signed, body: Body<Apart>) -> Response {
    let body = read!(shell, body);
    let result = by
        .contacts
        .set_apart(&by.user, &body.one, &body.two, body.apart);
    nothing(&shell, result.await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pairs {
    pairs: Vec<Merge>,
}

pub async fn merge(shell: Shell, by: Signed, body: Body<Pairs>) -> Response {
    let body = read!(shell, body);
    done(&shell, by.contacts.merge(&by.user, &body.pairs).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct This {
    contact: Ref,
}

pub async fn restore(shell: Shell, by: Signed, body: Body<This>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.contacts.restore(&by.user, &body.contact).await)
}

pub async fn prefs(shell: Shell, by: Signed, body: Body<Prefs>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.contacts.set_prefs(&by.user, body).await)
}

#[derive(Deserialize)]
pub struct Into {
    b: String,
}

pub async fn import(
    shell: Shell,
    by: Signed,
    Query(q): Query<Into>,
    body: Result<String, StringRejection>,
) -> Response {
    let l = shell.lang();
    let body = match body {
        Ok(body) => body,
        Err(StringRejection::InvalidUtf8(_)) => return refused(l, Why::File),
        Err(_) => return refused(l, Why::Many),
    };
    match by.contacts.import(&by.user, &q.b, &body).await {
        Ok(i) => Json(json!({
            "undo": i.undo, "added": i.added, "known": i.known, "unreadable": i.unreadable,
        }))
        .into_response(),
        Err(why) => refused(l, why),
    }
}
