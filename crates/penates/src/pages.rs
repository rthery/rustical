//! Error pages a browser gets instead of plain text (Lific PEN-DOC-27).

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use http::header::HeaderMap;
use maud::{Html as Markup, html};
use penates_ui::shell::{Page, Service, glyph};
use penates_ui::{Lang, Prefs};

const fn t(l: Lang, en: &'static str, fr: &'static str) -> &'static str {
    match l {
        Lang::En => en,
        Lang::Fr => fr,
    }
}

fn page(prefs: Prefs, status: StatusCode, heading: &str, lead: &str, body: &Markup) -> Response {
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

/// Without a session: in the browser's language.
pub fn unavailable(headers: &HeaderMap) -> Response {
    let prefs = Prefs::from_headers(headers);
    let l = prefs.lang;
    page(
        prefs,
        StatusCode::SERVICE_UNAVAILABLE,
        t(
            l,
            "Sign-in isn't available",
            "La connexion n'est pas disponible",
        ),
        t(
            l,
            "Atrium, the Penates sign-in service, isn't answering. Your phone and computer keep what they have and sync again once it is back.",
            "Atrium, le service de connexion de Penates, ne répond pas. Votre téléphone et votre ordinateur gardent ce qu'ils ont et se synchroniseront à son retour.",
        ),
        &html! { a class="btn btn--primary btn--block" href="" { (t(l, "Try again", "Réessayer")) } },
    )
}

pub fn name_taken(prefs: Prefs, name: &str, atrium_url: &str) -> Response {
    let l = prefs.lang;
    let lead = match l {
        Lang::En => format!(
            "A group in Diarium is also called “{name}”, so your account can't be opened. Nothing was changed."
        ),
        Lang::Fr => format!(
            "Un groupe de Diarium s'appelle aussi « {name} », donc votre compte ne peut pas s'ouvrir. Rien n'a été modifié."
        ),
    };
    page(
        prefs,
        StatusCode::FORBIDDEN,
        t(
            l,
            "Your user name is taken here",
            "Votre nom d'utilisateur est déjà pris ici",
        ),
        &lead,
        &html! {
            div class="alert" { div class="alert__body" { (t(l, "Ask an admin to rename the group, then open Diarium again.", "Demandez à un administrateur de renommer le groupe, puis rouvrez Diarium.")) } }
            a class="btn btn--secondary btn--block" href={ (atrium_url) "/account" } { (t(l, "Open your Penates account", "Ouvrir votre compte Penates")) }
        },
    )
}
