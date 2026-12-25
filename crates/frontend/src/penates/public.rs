//! Nextcloud login pages (`DAVx5` setup).

use axum::response::Response;
use http::StatusCode;
use maud::html;
use penates_ui::Lang;
use rustical_store::auth::Principal;

use super::{Shell, note, t};

pub fn approve(shell: &Shell, user: &Principal, app: &str) -> Response {
    let l = shell.lang();
    let who = user.displayname.as_deref().unwrap_or(&user.id);
    let body = html! {
        form class="form" method="post" {
            label class="field" {
                span class="field__label" { (t(l, "Name for this connection", "Nom de cette connexion")) }
                input class="text-field" name="app_name" value=(app) required;
                span class="field__help" { (t(l, "Shown under Devices, where you can disconnect it.", "Affiché dans Appareils, où tu peux la couper.")) }
            }
            button class="btn btn--primary btn--block" { (t(l, "Connect", "Connecter")) }
            (note("info", &html! { (t(l, "Signed in as", "Avec le compte")) " " (who) ". " (t(l, "If you didn't ask for this in an app, close this page. Nothing is shared until you tap Connect.", "Si tu ne l'as pas demandé dans une application, ferme cette page. Rien n'est partagé tant que tu ne touches pas Connecter.")) }))
        }
    };
    shell.public(
        t(l, "Connect", "Connecter"),
        &format!("{} {app}{}", t(l, "Connect", "Connecter"), t(l, "?", " ?")),
        t(l, "It will be able to see and change your calendars and contacts, including those shared with your group.", "Il pourra voir et modifier tes agendas et tes contacts, y compris ceux partagés avec ton groupe."),
        &body,
    )
}

pub fn success(shell: &Shell, user: &Principal, app: &str) -> Response {
    let l = shell.lang();
    let body = html! {
        a class="btn btn--secondary btn--block" href={ "/frontend/user/" (user.id) } { (t(l, "See your devices", "Voir tes appareils")) }
    };
    shell.public(
        t(l, "Connected", "Connecté"),
        &format!("{app} {}", t(l, "is connected", "est connecté")),
        &match l {
            Lang::En => {
                format!("Go back to {app} to choose what to sync. You can close this page.")
            }
            Lang::Fr => format!(
                "Retourne dans {app} pour choisir quoi synchroniser. Tu peux fermer cette page."
            ),
        },
        &body,
    )
}

pub fn expired(shell: &Shell) -> Response {
    let l = shell.lang();
    let body = html! { a class="btn btn--secondary btn--block" href="/frontend/user" { (t(l, "How to connect a device", "Comment connecter un appareil")) } };
    let mut res = shell.public(
        t(l, "Expired", "Expiré"),
        t(l, "This request has expired", "Cette demande a expiré"),
        t(
            l,
            "Go back to the app and start again.",
            "Retourne dans l'application et recommence.",
        ),
        &body,
    );
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}
