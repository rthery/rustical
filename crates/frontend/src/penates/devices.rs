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
            (step(&html! { span { (t(l, "Install", "Installez")) " " strong { "DAVx⁵" } " " (t(l, "from F-Droid. It syncs with the calendar and contacts apps already on the phone.", "depuis F-Droid. Il se synchronise avec les applications d'agenda et de contacts déjà sur le téléphone.")) } }))
            (step(&html! {
                span { (t(l, "Start the setup in DAVx⁵.", "Lancez la configuration dans DAVx⁵.")) }
                @if davx5 {
                    a class="btn btn--primary" href={ "intent://" (shell.host()) "#Intent;action=android.intent.action.VIEW;component=at.bitfire.davdroid.ui.setup.LoginActivity;scheme=davx5;package=at.bitfire.davdroid;S.loginFlow=1;end" } { (icon("external-link")) (t(l, "Open DAVx⁵", "Ouvrir DAVx⁵")) }
                    span class="help" { (t(l, "If the button does nothing, add an account in DAVx⁵ yourself: choose Nextcloud and enter this address.", "Si le bouton ne fait rien, ajoutez vous-même un compte dans DAVx⁵ : choisissez Nextcloud et entrez cette adresse.")) }
                } @else {
                    span class="help" { (t(l, "Open this page on the phone to start it with one button, or add an account in DAVx⁵ yourself: choose Nextcloud and enter this address.", "Ouvrez cette page sur le téléphone pour la lancer avec un bouton, ou ajoutez vous-même un compte dans DAVx⁵ : choisissez Nextcloud et entrez cette adresse.")) }
                }
                (copy_field(l, &shell.origin()))
            }))
            (step(&html! { span { (t(l, "Your browser opens. Sign in with your passkey, then approve DAVx⁵.", "Votre navigateur s'ouvre. Connectez-vous avec votre clé d'accès, puis autorisez DAVx⁵.")) } }))
            (step(&html! { span { (t(l, "Back in DAVx⁵, turn on the calendars and address books you want on the phone.", "De retour dans DAVx⁵, activez les agendas et les carnets d'adresses que vous voulez sur le téléphone.")) } }))
        }
    }
}

fn apple(shell: &Shell, user: &Principal) -> Markup {
    let l = shell.lang();
    html! {
        ol class="steps" {
            (step(&html! {
                span { (t(l, "Name the device and download its profile. Open this page on the device itself.", "Nommez l'appareil et téléchargez son profil. Ouvrez cette page sur l'appareil lui-même.")) }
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
                span { strong { (t(l, "iPhone and iPad:", "iPhone et iPad :")) } " " (t(l, "open Settings, tap Profile Downloaded, then Install.", "ouvrez Réglages, touchez Profil téléchargé, puis Installer.")) }
                span { strong { (t(l, "Mac:", "Mac :")) } " " (t(l, "open the file, then install it in System Settings, General, Device Management.", "ouvrez le fichier, puis installez-le dans Réglages Système, Général, Gestion des appareils.")) }
            }))
            (step(&html! { span { (t(l, "Calendar and Contacts fill up within a few minutes.", "Calendrier et Contacts se remplissent en quelques minutes.")) } }))
        }
        (note("key-round", &html! { (t(l, "The profile contains a new app token. Don't send it to anyone, and delete the file once it is installed.", "Le profil contient un nouveau jeton d'application. Ne l'envoyez à personne, et supprimez le fichier une fois installé.")) }))
        details class="tech" {
            summary { (icon("chevron-right")) (t(l, "Set it up by hand instead", "Le configurer à la main")) }
            div class="kv" {
                p class="help" { (t(l, "Add one CalDAV and one CardDAV account with these values and a new app token as the password.", "Ajoutez un compte CalDAV et un compte CardDAV avec ces valeurs et un nouveau jeton d'application comme mot de passe.")) }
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
                span { (t(l, "Create an app token for this computer and keep it at hand. It replaces your password.", "Créez un jeton d'application pour cet ordinateur et gardez-le sous la main. Il remplace votre mot de passe.")) }
                (dialog_button("btn btn--primary", "new-token", "plus", t(l, "New app token", "Nouveau jeton d'application")))
            }))
            (step(&html! {
                span { (t(l, "In Thunderbird, choose New Calendar, then On the Network, and enter:", "Dans Thunderbird, choisissez Nouvel agenda, puis Sur le réseau, et entrez :")) }
                div class="kv" {
                    (value(l, t(l, "User name", "Nom d'utilisateur"), &user.id))
                    (value(l, t(l, "Location", "Adresse"), &format!("{}/caldav/", shell.origin())))
                }
            }))
            (step(&html! { span { (t(l, "Paste the token when Thunderbird asks for a password, then pick your calendars.", "Collez le jeton quand Thunderbird demande un mot de passe, puis choisissez vos agendas.")) } }))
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
                button class="btn btn--ghost btn--destructive" type="button" commandfor=(dialog) command="show-modal" aria-label={ (t(l, "Revoke", "Révoquer")) " " (token.name) } { (t(l, "Revoke", "Révoquer")) }
            }
        }
        dialog class="dialog confirm" id=(dialog) aria-labelledby={ (dialog) "-title" } {
            h2 class="dialog__title" id={ (dialog) "-title" } { (t(l, "Revoke", "Révoquer")) " " (token.name) (t(l, "?", " ?")) }
            p class="muted" { (t(l, "It stops syncing right away. What is already on the device stays there until you remove the account from it.", "Il cesse aussitôt de se synchroniser. Ce qui est déjà sur l'appareil y reste jusqu'à ce que vous en retiriez le compte.")) }
            form class="dialog__actions" method="post" action={ "/frontend/user/" (user.id) "/app_token/" (token.id) "/delete" } data-toast={ (token.name) " " (t(l, "revoked", "révoqué")) } {
                button class="btn btn--ghost" type="button" commandfor=(dialog) command="close" { (t(l, "Cancel", "Annuler")) }
                button class="btn btn--secondary" { (icon("trash")) (t(l, "Revoke token", "Révoquer le jeton")) }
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
            t(l, "New app token", "Nouveau jeton d'application"),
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
                h2 { (t(l, "App tokens", "Jetons d'application")) }
                @if !tokens.is_empty() { (new_token()) }
            }
            p class="help" { (t(l, "One for each device or app, so you can cut off a single one. Removing a passkey or recovering your account revokes them all.", "Un par appareil ou application, pour pouvoir en couper un seul. Supprimer une clé d'accès ou récupérer votre compte les révoque tous.")) }
            @if tokens.is_empty() {
                (empty("key-round", t(l, "No device is connected yet. DAVx⁵ and the Apple profile create their token for you.", "Aucun appareil n'est encore connecté. DAVx⁵ et le profil Apple créent leur jeton pour vous."), &new_token()))
            } @else {
                div class="list list--divided" { @for token in tokens { (token_row(l, user, token)) } }
            }
        }
        generate-app-token-form user=(user.id) {}
    };
    shell.page(user, Section::Devices, Section::Devices.label(l), &main)
}
