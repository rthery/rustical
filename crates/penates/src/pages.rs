//! Error pages a browser gets instead of plain text (Lific PEN-DOC-27).

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use http::header::HeaderMap;
use maud::{Html as Markup, html};
use penates_ui::shell::{Page, Service, glyph};
use penates_ui::{Lang, Prefs};

fn page(
    headers: &HeaderMap,
    status: StatusCode,
    heading: &str,
    lead: &str,
    body: &Markup,
) -> Response {
    let mut prefs = Prefs::from_headers(headers);
    prefs.lang = Lang::En;
    let service = Service {
        id: crate::SERVICE,
        name: "Diarium",
        url: "/frontend",
    };
    let mut page = Page::new(prefs, heading, service);
    page.public_bar = false;
    let main = html! {
        div class="auth" {
            div class="auth__head" {
                (glyph(crate::SERVICE, "Diarium", page.icons()))
                h1 { (heading) }
                p class="auth__lead" { (lead) }
            }
            (body)
        }
    };
    (status, Html(page.render_public(&main).into_string())).into_response()
}

pub fn unavailable(headers: &HeaderMap) -> Response {
    page(
        headers,
        StatusCode::SERVICE_UNAVAILABLE,
        "Sign-in isn't available",
        "Atrium, the Penates sign-in service, isn't answering. Your phone and computer keep what they have and sync again once it is back.",
        &html! { a class="btn btn--primary btn--block" href="" { "Try again" } },
    )
}

pub fn name_taken(headers: &HeaderMap, name: &str, atrium_url: &str) -> Response {
    let lead = format!(
        "A group in Diarium is also called “{name}”, so your account can't be opened. Nothing was changed."
    );
    page(
        headers,
        StatusCode::FORBIDDEN,
        "Your user name is taken here",
        &lead,
        &html! {
            div class="alert" { div class="alert__body" { "Ask an admin to rename the group, then open Diarium again." } }
            a class="btn btn--secondary btn--block" href={ (atrium_url) "/account" } { "Open your Penates account" }
        },
    )
}
