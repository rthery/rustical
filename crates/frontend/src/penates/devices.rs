//! Devices: how to connect one, and the app tokens.

use axum::response::Response;
use maud::{Html as Markup, html};
use rustical_store::auth::{AppToken, Principal};

use super::{Section, Shell, copy_field, dialog_button, empty, icon, note, page_head, since};

fn step(body: &Markup) -> Markup {
    html! { li { div class="steps__body" { (body) } } }
}

fn value(label: &str, text: &str) -> Markup {
    html! { div { span { (label) } (copy_field(text)) } }
}

fn android(shell: &Shell, davx5: bool) -> Markup {
    html! {
        ol class="steps" {
            (step(&html! { span { "Install " strong { "DAVx⁵" } " from F-Droid. It syncs with the calendar and contacts apps already on the phone." } }))
            (step(&html! {
                span { "Start the setup in DAVx⁵." }
                @if davx5 {
                    a class="btn btn--primary" href={ "intent://" (shell.host()) "#Intent;action=android.intent.action.VIEW;component=at.bitfire.davdroid.ui.setup.LoginActivity;scheme=davx5;package=at.bitfire.davdroid;S.loginFlow=1;end" } { (icon("external-link")) "Open DAVx⁵" }
                    span class="help" { "If the button does nothing, add an account in DAVx⁵ yourself: choose Nextcloud and enter this address." }
                } @else {
                    span class="help" { "Open this page on the phone to start it with one button, or add an account in DAVx⁵ yourself: choose Nextcloud and enter this address." }
                }
                (copy_field(&shell.origin()))
            }))
            (step(&html! { span { "Your browser opens. Sign in with your passkey, then approve DAVx⁵." } }))
            (step(&html! { span { "Back in DAVx⁵, turn on the calendars and address books you want on the phone." } }))
        }
    }
}

fn apple(shell: &Shell, user: &Principal) -> Markup {
    html! {
        ol class="steps" {
            (step(&html! {
                span { "Name the device and download its profile. Open this page on the device itself." }
                form class="field-action" method="post" action={ "/frontend/user/" (user.id) "/app_token" } data-reload {
                    input type="hidden" name="apple" value="true";
                    label class="field" {
                        span class="field__label" { "Device name" }
                        input class="text-field" name="name" value="iPhone" required;
                    }
                    button class="btn btn--primary" { (icon("download")) "Download profile" }
                }
            }))
            (step(&html! {
                span { strong { "iPhone and iPad:" } " open Settings, tap Profile Downloaded, then Install." }
                span { strong { "Mac:" } " open the file, then install it in System Settings, General, Device Management." }
            }))
            (step(&html! { span { "Calendar and Contacts fill up within a few minutes." } }))
        }
        (note("key-round", &html! { "The profile contains a new app token. Don't send it to anyone, and delete the file once it is installed." }))
        details class="tech" {
            summary { (icon("chevron-right")) "Set it up by hand instead" }
            div class="kv" {
                p class="help" { "Add one CalDAV and one CardDAV account with these values and a new app token as the password." }
                (value("Server", shell.host()))
                (value("User name", &user.id))
            }
        }
    }
}

fn thunderbird(shell: &Shell, user: &Principal) -> Markup {
    html! {
        ol class="steps" {
            (step(&html! {
                span { "Create an app token for this computer and keep it at hand. It replaces your password." }
                (dialog_button("btn btn--primary", "new-token", "plus", "New app token"))
            }))
            (step(&html! {
                span { "In Thunderbird, choose New Calendar, then On the Network, and enter:" }
                div class="kv" {
                    (value("User name", &user.id))
                    (value("Location", &format!("{}/caldav/", shell.origin())))
                }
            }))
            (step(&html! { span { "Paste the token when Thunderbird asks for a password, then pick your calendars." } }))
        }
    }
}

fn token_row(user: &Principal, token: &AppToken) -> Markup {
    let created = token
        .created_at
        .map_or_else(String::new, |d| format!("Created {}, ", since(d)));
    let last = token.last_used.map_or_else(
        || "never used".to_owned(),
        |d| format!("last used {}", since(d)),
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
                button class="btn btn--ghost btn--destructive" type="button" commandfor=(dialog) command="show-modal" aria-label={ "Revoke " (token.name) } { "Revoke" }
            }
        }
        dialog class="dialog confirm" id=(dialog) aria-labelledby={ (dialog) "-title" } {
            h2 class="dialog__title" id={ (dialog) "-title" } { "Revoke " (token.name) "?" }
            p class="muted" { "It stops syncing right away. What is already on the device stays there until you remove the account from it." }
            form class="dialog__actions" method="post" action={ "/frontend/user/" (user.id) "/app_token/" (token.id) "/delete" } data-toast={ (token.name) " revoked" } {
                button class="btn btn--ghost" type="button" commandfor=(dialog) command="close" { "Cancel" }
                button class="btn btn--secondary" { (icon("trash")) "Revoke token" }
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
    let selected = if apple_ua { "apple" } else { "android" };
    let choices = [
        ("android", "Android", "smartphone"),
        ("apple", "Apple", "tablet-smartphone"),
        ("thunderbird", "Thunderbird", "laptop"),
    ];
    let new_token = || dialog_button("btn btn--secondary", "new-token", "plus", "New app token");
    let main = html! {
        (page_head("Devices", None, &html! {}))
        section class="section" {
            h2 { "Connect a device" }
            div class="seg" role="group" aria-label="Kind of device" {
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
                h2 { "App tokens" }
                @if !tokens.is_empty() { (new_token()) }
            }
            p class="help" { "One for each device or app, so you can cut off a single one. Removing a passkey or recovering your account revokes them all." }
            @if tokens.is_empty() {
                (empty("key-round", "No device is connected yet. DAVx⁵ and the Apple profile create their token for you.", &new_token()))
            } @else {
                div class="list list--divided" { @for t in tokens { (token_row(user, t)) } }
            }
        }
        generate-app-token-form user=(user.id) {}
    };
    shell.page(user, Section::Devices, "Devices", &main)
}
