//! The changes the script sends. The same-origin check is in `rustical_penates`.

use axum::{
    Json,
    extract::rejection::JsonRejection,
    response::{IntoResponse, Response},
};
use http::StatusCode;
use rustical_penates::agenda::{self, Answer, Done, Prefs, Ref, Scope, Shade, Why};
use serde::Deserialize;
use serde_json::json;

use super::super::Shell;
use super::{Signed, refused};

type Body<T> = Result<Json<T>, JsonRejection>;

fn done(shell: &Shell, result: agenda::Result<Done>) -> Response {
    match result {
        Ok(d) => {
            let event = d
                .event
                .map(|e| json!({"c": e.cal, "o": e.object, "k": e.key}));
            Json(json!({ "undo": d.undo, "tell": d.tell, "event": event })).into_response()
        }
        Err(why) => refused(shell.lang(), why),
    }
}

fn nothing(shell: &Shell, result: agenda::Result<()>) -> Response {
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
            Err(JsonRejection::BytesRejection(_)) => return refused($shell.lang(), Why::Text),
            Err(_) => return refused($shell.lang(), Why::Time),
        }
    };
}

pub async fn save(shell: Shell, by: Signed, body: Body<agenda::Save>) -> Response {
    let body = read!(shell, body);
    done(&shell, by.agenda.save(&by.user, body).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delete {
    event: Ref,
    tag: String,
    #[serde(default)]
    scope: Scope,
}

pub async fn delete(shell: Shell, by: Signed, body: Body<Delete>) -> Response {
    let body = read!(shell, body);
    let result = by
        .agenda
        .delete(&by.user, &body.event, &body.tag, body.scope)
        .await;
    done(&shell, result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    undo: String,
}

pub async fn undo(shell: Shell, by: Signed, body: Body<Undo>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.agenda.undo(&by.user, &body.undo).await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tell {
    event: Ref,
    #[serde(default)]
    cancelled: bool,
    guests: Vec<String>,
}

pub async fn tell(shell: Shell, by: Signed, body: Body<Tell>) -> Response {
    let body = read!(shell, body);
    let result = by
        .agenda
        .tell(&by.user, &body.event, body.cancelled, &body.guests)
        .await;
    nothing(&shell, result)
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Said {
    Yes,
    Maybe,
    No,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerTo {
    id: String,
    cal: String,
    answer: Said,
}

pub async fn answer(shell: Shell, by: Signed, body: Body<AnswerTo>) -> Response {
    let body = read!(shell, body);
    let said = match body.answer {
        Said::Yes => Answer::Yes,
        Said::Maybe => Answer::Maybe,
        Said::No => Answer::No,
    };
    let result = by.agenda.answer(&by.user, &body.id, &body.cal, said).await;
    nothing(&shell, result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    cal: String,
    icon: String,
    shade: Shade,
}

pub async fn look(shell: Shell, by: Signed, body: Body<Look>) -> Response {
    let body = read!(shell, body);
    let result = by
        .agenda
        .set_look(&by.user, &body.cal, &body.icon, body.shade)
        .await;
    nothing(&shell, result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hidden {
    hidden: Vec<String>,
}

pub async fn hidden(shell: Shell, by: Signed, body: Body<Hidden>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.agenda.set_hidden(&by.user, &body.hidden).await)
}

pub async fn prefs(shell: Shell, by: Signed, body: Body<Prefs>) -> Response {
    let body = read!(shell, body);
    nothing(&shell, by.agenda.set_prefs(&by.user, body).await)
}
