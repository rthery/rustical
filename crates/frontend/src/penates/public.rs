//! Nextcloud login pages (`DAVx5` setup).

use axum::response::Response;
use http::StatusCode;
use maud::html;
use rustical_store::auth::Principal;

use super::{Shell, note};

pub fn approve(shell: &Shell, user: &Principal, app: &str) -> Response {
    let who = user.displayname.as_deref().unwrap_or(&user.id);
    let body = html! {
        form class="form" method="post" {
            label class="field" {
                span class="field__label" { "Name for this connection" }
                input class="text-field" name="app_name" value=(app) required;
                span class="field__help" { "Shown under Devices, where you can revoke it." }
            }
            button class="btn btn--primary btn--block" { "Connect" }
            (note("info", &html! { "Signed in as " (who) ". If you didn't start this from an app, close this page: nothing is shared until you tap Connect." }))
        }
    };
    shell.public(
        "Connect",
        &format!("Connect {app}?"),
        "It will be able to see and change your calendars and contacts, including those shared with your group.",
        &body,
    )
}

pub fn success(shell: &Shell, user: &Principal, app: &str) -> Response {
    let body = html! {
        a class="btn btn--secondary btn--block" href={ "/frontend/user/" (user.id) } { "See your devices" }
    };
    shell.public(
        "Connected",
        &format!("{app} is connected"),
        &format!("Go back to {app} to choose what to sync. You can close this page."),
        &body,
    )
}

pub fn expired(shell: &Shell) -> Response {
    let body = html! { a class="btn btn--secondary btn--block" href="/frontend/user" { "How to connect a device" } };
    let mut res = shell.public(
        "Expired",
        "This request has expired",
        "A connection request lasts 10 minutes and works once. Go back to the app and start again.",
        &body,
    );
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}
