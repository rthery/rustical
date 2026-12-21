//! Trash: deleted calendars and address books, to restore or delete for good.

use std::sync::Arc;

use axum::{
    Extension,
    extract::Path,
    response::{IntoResponse, Response},
};
use chrono::NaiveDateTime;
use http::StatusCode;
use maud::{Html as Markup, html};
use rustical_store::{AddressbookStore, CalendarStore, auth::Principal};

use super::{Section, Shell, day, empty, icon, page_head, plural};

struct Item {
    glyph: &'static str,
    name: String,
    help: String,
    /// What a permanent delete removes.
    contents: String,
    principal: String,
    dav: String,
    restore: String,
}

fn deleted_on(date: Option<NaiveDateTime>) -> String {
    date.map_or_else(String::new, |d| format!(" · deleted {}", day(d)))
}

pub async fn route_trash<CS: CalendarStore, AS: AddressbookStore>(
    Path(user_id): Path<String>,
    Extension(cal_store): Extension<Arc<CS>>,
    Extension(addr_store): Extension<Arc<AS>>,
    shell: Shell,
    user: Principal,
) -> Result<Response, rustical_store::Error> {
    if user_id != user.id {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }
    let mut items = Vec::new();
    for owner in user.memberships() {
        for cal in cal_store.get_deleted_calendars(owner).await? {
            let meta = cal_store.calendar_metadata(&cal.principal, &cal.id).await?;
            let count = plural(meta.len, "entry", "entries");
            items.push(Item {
                glyph: if cal.subscription_url.is_some() {
                    "globe"
                } else {
                    "calendar"
                },
                help: if cal.subscription_url.is_some() {
                    format!("Subscription{}", deleted_on(cal.deleted_at))
                } else {
                    format!("Calendar · {count}{}", deleted_on(cal.deleted_at))
                },
                contents: if cal.subscription_url.is_some() {
                    "The subscription".to_owned()
                } else if meta.len == 0 {
                    "The empty calendar".to_owned()
                } else {
                    format!("Its {count}")
                },
                name: cal
                    .meta
                    .displayname
                    .clone()
                    .unwrap_or_else(|| cal.id.clone()),
                dav: format!("/caldav/principal/{}/{}", cal.principal, cal.id),
                restore: format!(
                    "/frontend/user/{}/calendar/{}/restore",
                    cal.principal, cal.id
                ),
                principal: cal.principal,
            });
        }
        for book in addr_store.get_deleted_addressbooks(owner).await? {
            let meta = addr_store
                .addressbook_metadata(&book.principal, &book.id)
                .await?;
            let count = plural(meta.len, "contact", "contacts");
            items.push(Item {
                glyph: "book-user",
                help: format!("Address book · {count}{}", deleted_on(book.deleted_at)),
                contents: if meta.len == 0 {
                    "The empty address book".to_owned()
                } else {
                    format!("Its {count}")
                },
                name: book.displayname.clone().unwrap_or_else(|| book.id.clone()),
                dav: format!("/carddav/principal/{}/{}", book.principal, book.id),
                restore: format!(
                    "/frontend/user/{}/addressbook/{}/restore",
                    book.principal, book.id
                ),
                principal: book.principal,
            });
        }
    }
    Ok(page(&shell, &user, &items))
}

fn item_row(user: &Principal, index: usize, item: &Item) -> Markup {
    let dialog = format!("destroy-{index}");
    let restored = format!("{} restored", item.name);
    let everyone = if item.principal == user.id {
        String::new()
    } else {
        format!(" for everyone in {}", item.principal)
    };
    html! {
        div class="list-row" {
            span class="list-row__lead" aria-hidden="true" { (icon(item.glyph)) }
            div class="list-row__text" {
                span class="list-row__label" { (item.name) }
                span class="list-row__help tnum" { (item.help) }
            }
            div class="list-row__trailing" {
                form method="post" action=(item.restore) data-toast=(restored) {
                    button class="btn btn--secondary only-desk" { (icon("rotate-ccw")) "Restore" }
                    button class="icon-btn only-phone" aria-label={ "Restore " (item.name) } { (icon("rotate-ccw")) }
                }
                button class="icon-btn" type="button" commandfor=(dialog) command="show-modal" aria-label={ "Delete " (item.name) " permanently" } { (icon("trash")) }
            }
        }
        dialog class="dialog confirm" id=(dialog) aria-labelledby={ (dialog) "-title" } {
            h2 class="dialog__title" id={ (dialog) "-title" } { "Delete " (item.name) " permanently?" }
            p class="muted" { (item.contents) " will be deleted from Diarium" (everyone) ". This can't be undone." }
            div class="dialog__actions" {
                button class="btn btn--ghost" type="button" commandfor=(dialog) command="close" { "Cancel" }
                button class="btn btn--secondary" type="button" data-destroy=(item.dav) data-name=(item.name) { (icon("trash")) "Delete permanently" }
            }
        }
    }
}

fn page(shell: &Shell, user: &Principal, items: &[Item]) -> Response {
    let main = html! {
        (page_head("Trash", None, &html! {}))
        @if items.is_empty() {
            (empty("trash", "The trash is empty. Calendars and address books you remove come here first.", &html! {}))
        } @else {
            p class="help" { "Your devices no longer show these. They stay here until you restore them or delete them permanently." }
            div class="list list--divided" { @for (i, item) in items.iter().enumerate() { (item_row(user, i, item)) } }
        }
    };
    shell.page(user, Section::Trash, "Trash", &main)
}
