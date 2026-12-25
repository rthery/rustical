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
                span class="field__help" { (t(l, "Shown under Devices, where you can revoke it.", "Affiché dans Appareils, où vous pouvez la révoquer.")) }
            }
            button class="btn btn--primary btn--block" { (t(l, "Connect", "Connecter")) }
            (note("info", &html! { (t(l, "Signed in as", "Connecté en tant que")) " " (who) ". " (t(l, "If you didn't start this from an app, close this page: nothing is shared until you tap Connect.", "Si vous n'avez pas lancé ceci depuis une application, fermez cette page : rien n'est partagé tant que vous n'avez pas touché Connecter.")) }))
        }
    };
    shell.public(
        t(l, "Connect", "Connecter"),
        &format!("{} {app}{}", t(l, "Connect", "Connecter"), t(l, "?", " ?")),
        t(l, "It will be able to see and change your calendars and contacts, including those shared with your group.", "Il pourra voir et modifier vos agendas et vos contacts, y compris ceux partagés avec votre groupe."),
        &body,
    )
}

pub fn success(shell: &Shell, user: &Principal, app: &str) -> Response {
    let l = shell.lang();
    let body = html! {
        a class="btn btn--secondary btn--block" href={ "/frontend/user/" (user.id) } { (t(l, "See your devices", "Voir vos appareils")) }
    };
    shell.public(
        t(l, "Connected", "Connecté"),
        &format!("{app} {}", t(l, "is connected", "est connecté")),
        &match l {
            Lang::En => {
                format!("Go back to {app} to choose what to sync. You can close this page.")
            }
            Lang::Fr => format!(
                "Revenez dans {app} pour choisir quoi synchroniser. Vous pouvez fermer cette page."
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
        t(l, "A connection request lasts 10 minutes and works once. Go back to the app and start again.", "Une demande de connexion dure 10 minutes et ne sert qu'une fois. Revenez dans l'application et recommencez."),
        &body,
    );
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}
