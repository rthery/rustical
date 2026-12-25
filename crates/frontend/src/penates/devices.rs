//! Devices: how to connect one, and the app tokens.

use axum::response::Response;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_store::auth::{AppToken, Principal};

use super::{Section, Shell, copy_field, dialog_button, empty, icon, note, page_head, since, t};

fn step(body: &Markup) -> Markup {
    html! { li { div class="steps__body" { (body) } } }
}

fn value(l: Lang, label: &str, text: &str) -> Markup {
    html! { div { span { (label) } (copy_field(l, text)) } }
}

fn android(shell: &Shell, davx5: bool) -> Markup {
    let l = shell.lang();
    html! {
        ol class="steps" {
            (step(&html! { span { (t(l, "Install", "Installe")) " " strong { "DAVx⁵" } " " (t(l, "from F-Droid. It syncs with the calendar and contacts apps already on the phone.", "depuis F-Droid. Il se synchronise avec les applications d'agenda et de contacts déjà sur le téléphone.")) } }))
            (step(&html! {
                span { (t(l, "Start the setup in DAVx⁵.", "Lance la configuration dans DAVx⁵.")) }
                @if davx5 {
                    a class="btn btn--primary" href={ "intent://" (shell.host()) "#Intent;action=android.intent.action.VIEW;component=at.bitfire.davdroid.ui.setup.LoginActivity;scheme=davx5;package=at.bitfire.davdroid;S.loginFlow=1;end" } { (icon("external-link")) (t(l, "Open DAVx⁵", "Ouvrir DAVx⁵")) }
                    span class="help" { (t(l, "If nothing happens, add an account in DAVx⁵, choose Nextcloud and enter this address.", "S'il ne se passe rien, ajoute un compte dans DAVx⁵, choisis Nextcloud et entre cette adresse.")) }
                } @else {
                    span class="help" { (t(l, "Open this page on the phone to start it with one button. Or add an account in DAVx⁵, choose Nextcloud and enter this address.", "Ouvre cette page sur le téléphone pour la lancer avec un bouton. Ou ajoute un compte dans DAVx⁵, choisis Nextcloud et entre cette adresse.")) }
                }
                (copy_field(l, &shell.origin()))
            }))
            (step(&html! { span { (t(l, "Your browser opens. Sign in with your passkey, then approve DAVx⁵.", "Ton navigateur s'ouvre. Connecte-toi avec ta clé d'accès, puis autorise DAVx⁵.")) } }))
            (step(&html! { span { (t(l, "Back in DAVx⁵, turn on the calendars and address books you want on the phone.", "De retour dans DAVx⁵, active les agendas et les carnets d'adresses que tu veux sur le téléphone.")) } }))
        }
    }
}

fn apple(shell: &Shell, user: &Principal) -> Markup {
    let l = shell.lang();
    html! {
        ol class="steps" {
            (step(&html! {
                span { (t(l, "Name the device and download its profile. Open this page on the device itself.", "Donne un nom à l'appareil et télécharge son profil. Ouvre cette page sur l'appareil lui-même.")) }
                form class="field-action" method="post" action={ "/frontend/user/" (user.id) "/app_token" } data-reload {
                    input type="hidden" name="apple" value="true";
                    label class="field" {
                        span class="field__label" { (t(l, "Device name", "Nom de l'appareil")) }
                        input class="text-field" name="name" value="iPhone" required;
                    }
                    button class="btn btn--primary" { (icon("download")) (t(l, "Download profile", "Télécharger le profil")) }
                }
            }))
            (step(&html! {
                span { strong { (t(l, "iPhone and iPad:", "iPhone et iPad :")) } " " (t(l, "open Settings, tap Profile Downloaded, then Install.", "ouvre Réglages, touche Profil téléchargé, puis Installer.")) }
                span { strong { (t(l, "Mac:", "Mac :")) } " " (t(l, "open the file, then install it in System Settings, General, Device Management.", "ouvre le fichier, puis installe-le dans Réglages Système, Général, Gestion des appareils.")) }
            }))
            (step(&html! { span { (t(l, "Calendar and Contacts fill up within a few minutes.", "Calendrier et Contacts se remplissent en quelques minutes.")) } }))
        }
        (note("key-round", &html! { (t(l, "This file opens your calendars and contacts. Don't send it to anyone, and delete it once it is installed.", "Ce fichier ouvre tes agendas et tes contacts. Ne l'envoie à personne, et supprime-le une fois installé.")) }))
        details class="tech" {
            summary { (icon("chevron-right")) (t(l, "Set it up by hand instead", "Le configurer à la main")) }
            div class="kv" {
                p class="help" { (t(l, "Add one CalDAV and one CardDAV account with these values and a new app password.", "Ajoute un compte CalDAV et un compte CardDAV avec ces valeurs et un nouveau mot de passe d'application.")) }
                (value(l, t(l, "Server", "Serveur"), shell.host()))
                (value(l, t(l, "User name", "Nom d'utilisateur"), &user.id))
            }
        }
    }
}

fn thunderbird(shell: &Shell, user: &Principal) -> Markup {
    let l = shell.lang();
    html! {
        ol class="steps" {
            (step(&html! {
                span { (t(l, "Create an app password for this computer and keep it at hand.", "Crée un mot de passe d'application pour cet ordinateur et garde-le sous la main.")) }
                (dialog_button("btn btn--primary", "new-token", "plus", t(l, "New app password", "Nouveau mot de passe d'application")))
            }))
            (step(&html! {
                span { (t(l, "In Thunderbird, choose New Calendar, then On the Network, and enter:", "Dans Thunderbird, choisis Nouvel agenda, puis Sur le réseau, et entre :")) }
                div class="kv" {
                    (value(l, t(l, "User name", "Nom d'utilisateur"), &user.id))
                    (value(l, t(l, "Location", "Adresse"), &format!("{}/caldav/", shell.origin())))
                }
            }))
            (step(&html! { span { (t(l, "Paste the app password when Thunderbird asks for one, then pick your calendars.", "Colle le mot de passe d'application quand Thunderbird le demande, puis choisis tes agendas.")) } }))
        }
    }
}

fn token_row(l: Lang, user: &Principal, token: &AppToken) -> Markup {
    let created = token.created_at.map_or_else(String::new, |d| {
        format!("{} {}, ", t(l, "Created", "Créé"), since(l, d))
    });
    let last = token.last_used.map_or_else(
        || t(l, "never used", "jamais utilisé").to_owned(),
        |d| format!("{} {}", t(l, "last used", "utilisé"), since(l, d)),
    );
    let dialog = format!("revoke-{}", token.id);
    html! {
        div class="list-row" {
            span class="list-row__lead" aria-hidden="true" { (icon("key-round")) }
            div class="list-row__text" {
                span class="list-row__label" { (token.name) }
                span class="list-row__help tnum" { (created) (last) }
            }
            div class="list-row__trailing" {
                button class="btn btn--ghost btn--destructive" type="button" commandfor=(dialog) command="show-modal" aria-label={ (t(l, "Disconnect", "Déconnecter")) " " (token.name) } { (t(l, "Disconnect", "Déconnecter")) }
            }
        }
        dialog class="dialog confirm" id=(dialog) aria-labelledby={ (dialog) "-title" } {
            h2 class="dialog__title" id={ (dialog) "-title" } { (t(l, "Disconnect", "Déconnecter")) " " (token.name) (t(l, "?", " ?")) }
            p class="muted" { (t(l, "It stops updating right away. What is already on the device stays until you remove the account there.", "Il n'est plus mis à jour, dès maintenant. Ce qui est déjà dessus y reste tant que tu n'y retires pas le compte.")) }
            form class="dialog__actions" method="post" action={ "/frontend/user/" (user.id) "/app_token/" (token.id) "/delete" } data-toast={ (token.name) " " (t(l, "disconnected", "déconnecté")) } {
                button class="btn btn--ghost" type="button" commandfor=(dialog) command="close" { (t(l, "Cancel", "Annuler")) }
                button class="btn btn--secondary" { (icon("trash")) (t(l, "Disconnect", "Déconnecter")) }
            }
        }
    }
}

pub fn page(
    shell: &Shell,
    user: &Principal,
    tokens: &[AppToken],
    android_ua: bool,
    apple_ua: bool,
) -> Response {
    let l = shell.lang();
    let selected = if apple_ua { "apple" } else { "android" };
    let choices = [
        ("android", "Android", "smartphone"),
        ("apple", "Apple", "tablet-smartphone"),
        ("thunderbird", "Thunderbird", "laptop"),
    ];
    let new_token = || {
        dialog_button(
            "btn btn--secondary",
            "new-token",
            "plus",
            t(l, "New app password", "Nouveau mot de passe d'application"),
        )
    };
    let main = html! {
        (page_head(Section::Devices.label(l), None, &html! {}))
        section class="section" {
            h2 { (t(l, "Connect a device", "Connecter un appareil")) }
            div class="seg" role="group" aria-label=(t(l, "Kind of device", "Type d'appareil")) {
                @for (id, label, glyph) in choices {
                    button type="button" data-tab=(id) aria-pressed=(if id == selected { "true" } else { "false" }) { (icon(glyph)) (label) }
                }
            }
            div data-panel="android" hidden[selected != "android"] { (android(shell, android_ua)) }
            div data-panel="apple" hidden[selected != "apple"] { (apple(shell, user)) }
            div data-panel="thunderbird" hidden { (thunderbird(shell, user)) }
        }
        section class="section" {
            div class="section__head" {
                h2 { (t(l, "App passwords", "Mots de passe d'application")) }
                @if !tokens.is_empty() { (new_token()) }
            }
            p class="help" { (t(l, "One per device. Deleting a passkey or recovering your account disconnects them all.", "Un par appareil. Supprimer une clé d'accès ou récupérer ton compte les déconnecte tous.")) }
            @if tokens.is_empty() {
                (empty("key-round", t(l, "No connected devices.", "Aucun appareil connecté."), &new_token()))
            } @else {
                div class="list list--divided" { @for token in tokens { (token_row(l, user, token)) } }
            }
        }
        generate-app-token-form user=(user.id) {}
    };
    shell.page(user, Section::Devices, Section::Devices.label(l), &main)
}
