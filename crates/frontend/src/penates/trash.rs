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
use penates_ui::Lang;
use rustical_store::{AddressbookStore, CalendarStore, auth::Principal};

use super::{Section, Shell, day, empty, icon, page_head, plural, t};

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

fn deleted_on(l: Lang, date: Option<NaiveDateTime>) -> String {
    date.map_or_else(String::new, |d| {
        format!(" · {} {}", t(l, "deleted", "supprimé le"), day(l, d))
    })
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
    let l = shell.lang();
    let mut items = Vec::new();
    for owner in user.memberships() {
        for cal in cal_store.get_deleted_calendars(owner).await? {
            let meta = cal_store.calendar_metadata(&cal.principal, &cal.id).await?;
            let count = plural(
                l,
                meta.len,
                t(l, "entry", "entrée"),
                t(l, "entries", "entrées"),
            );
            items.push(Item {
                glyph: if cal.subscription_url.is_some() {
                    "globe"
                } else {
                    "calendar"
                },
                help: if cal.subscription_url.is_some() {
                    format!(
                        "{}{}",
                        t(l, "Subscription", "Abonnement"),
                        deleted_on(l, cal.deleted_at)
                    )
                } else {
                    format!(
                        "{} · {count}{}",
                        t(l, "Calendar", "Agenda"),
                        deleted_on(l, cal.deleted_at)
                    )
                },
                contents: if cal.subscription_url.is_some() {
                    t(l, "The subscription", "l'abonnement").to_owned()
                } else if meta.len == 0 {
                    t(l, "The empty calendar", "l'agenda vide").to_owned()
                } else {
                    format!("{}{count}", t(l, "Its ", ""))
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
            let count = plural(l, meta.len, "contact", "contacts");
            items.push(Item {
                glyph: "book-user",
                help: format!(
                    "{} · {count}{}",
                    t(l, "Address book", "Carnet d'adresses"),
                    deleted_on(l, book.deleted_at)
                ),
                contents: if meta.len == 0 {
                    t(l, "The empty address book", "le carnet d'adresses vide").to_owned()
                } else {
                    format!("{}{count}", t(l, "Its ", ""))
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

fn item_row(l: Lang, user: &Principal, index: usize, item: &Item) -> Markup {
    let dialog = format!("destroy-{index}");
    let restored = format!("{} {}", item.name, t(l, "restored", "restauré"));
    let everyone = if item.principal == user.id {
        String::new()
    } else {
        format!(
            " {} {}",
            t(l, "for everyone in", "pour tout le groupe"),
            item.principal
        )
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
                    button class="btn btn--secondary only-desk" { (icon("rotate-ccw")) (t(l, "Restore", "Restaurer")) }
                    button class="icon-btn only-phone" aria-label={ (t(l, "Restore", "Restaurer")) " " (item.name) } { (icon("rotate-ccw")) }
                }
                button class="icon-btn" type="button" commandfor=(dialog) command="show-modal" aria-label={ (t(l, "Delete", "Supprimer")) " " (item.name) " " (t(l, "permanently", "définitivement")) } { (icon("trash")) }
            }
        }
        dialog class="dialog confirm" id=(dialog) aria-labelledby={ (dialog) "-title" } {
            h2 class="dialog__title" id={ (dialog) "-title" } { (t(l, "Delete", "Supprimer")) " " (item.name) " " (t(l, "permanently?", "définitivement ?")) }
            p class="muted" { @match l {
                    Lang::En => { (item.contents) " will be deleted from Diarium" (everyone) ". This can't be undone." }
                    Lang::Fr => { "À supprimer de Diarium" (everyone) " : " (item.contents) ". C'est irréversible." }
                } }
            div class="dialog__actions" {
                button class="btn btn--ghost" type="button" commandfor=(dialog) command="close" { (t(l, "Cancel", "Annuler")) }
                button class="btn btn--secondary" type="button" data-destroy=(item.dav) data-name=(item.name) { (icon("trash")) (t(l, "Delete permanently", "Supprimer définitivement")) }
            }
        }
    }
}

fn page(shell: &Shell, user: &Principal, items: &[Item]) -> Response {
    let l = shell.lang();
    let main = html! {
        (page_head(Section::Trash.label(l), None, &html! {}))
        @if items.is_empty() {
            (empty("trash", t(l, "The trash is empty. Calendars and address books you remove come here first.", "La corbeille est vide. Les agendas et carnets d'adresses que vous supprimez passent d'abord ici."), &html! {}))
        } @else {
            p class="help" { (t(l, "Your devices no longer show these. They stay here until you restore them or delete them permanently.", "Vos appareils ne les affichent plus. Ils restent ici jusqu'à ce que vous les restauriez ou les supprimiez définitivement.")) }
            div class="list list--divided" { @for (i, item) in items.iter().enumerate() { (item_row(l, user, i, item)) } }
        }
    };
    shell.page(user, Section::Trash, Section::Trash.label(l), &main)
}
