//! Calendars list and one calendar.

use axum::response::Response;
use maud::{Html as Markup, html};
use rustical_store::{Calendar, CollectionMetadata, auth::Principal};

use super::{
    Section, Shell, color_name, copy_field, dialog_button, empty, facts, icon, is_birthday, note,
    owned_sections, page_head, plural, row, size, technical, thousands, trash_button,
};

fn name(cal: &Calendar) -> &str {
    cal.meta.displayname.as_deref().unwrap_or(&cal.id)
}

fn glyph(cal: &Calendar) -> &'static str {
    if cal.subscription_url.is_some() {
        "globe"
    } else if is_birthday(&cal.id) {
        "cake"
    } else {
        "calendar"
    }
}

fn dav(cal: &Calendar) -> String {
    format!("/caldav/principal/{}/{}", cal.principal, cal.id)
}

fn page_url(cal: &Calendar) -> String {
    format!("/frontend/user/{}/calendar/{}", cal.principal, cal.id)
}

fn components(cal: &Calendar) -> Vec<&'static str> {
    cal.components
        .iter()
        .map(|c| match c.as_str() {
            "VEVENT" => "Events",
            "VTODO" => "Tasks",
            _ => "Journal",
        })
        .collect()
}

fn help(meta: &CollectionMetadata, cal: &Calendar) -> String {
    if cal.subscription_url.is_some() {
        "Subscription".to_owned()
    } else if is_birthday(&cal.id) {
        "Birthdays from an address book".to_owned()
    } else {
        format!(
            "{} · {}",
            plural(meta.len, "entry", "entries"),
            components(cal).join(", ").to_lowercase()
        )
    }
}

/// The edit dialog of `cal`, opened by a button targeting `id`.
fn edit_dialog(id: &str, cal: &Calendar) -> Markup {
    let components = cal
        .components
        .iter()
        .map(rustical_ical::CalendarObjectType::as_str)
        .collect::<Vec<_>>();
    html! {
        edit-calendar-form dialog-id=(id) principal=(cal.principal) cal_id=(cal.id)
            timezone_id=(cal.timezone_id.as_deref().unwrap_or_default())
            displayname=(name(cal))
            description=(cal.meta.description.as_deref().unwrap_or_default())
            color=(cal.meta.color.as_deref().unwrap_or_default())
            components=(serde_json::to_string(&components).unwrap_or_default())
            plain[cal.subscription_url.is_none() && !is_birthday(&cal.id)] {}
    }
}

fn menu_row(meta: &CollectionMetadata, cal: &Calendar) -> (Markup, Markup) {
    let key = format!("{}-{}", cal.principal, cal.id);
    let menu = format!("menu-{key}");
    let edit = format!("edit-{key}");
    let name = name(cal);
    let trailing = html! {
        @if cal.subscription_url.is_some() || is_birthday(&cal.id) { span class="tag only-desk" { "Read only" } }
        button class="icon-btn" type="button" popovertarget=(menu) aria-label={ "Actions for " (name) } { (icon("ellipsis-vertical")) }
        div class="popover menu" id=(menu) popover {
            p class="menu__label only-phone" { (name) }
            button class="menu__item" type="button" commandfor=(edit) command="show-modal" { (icon("pencil")) "Edit" }
            @if cal.subscription_url.is_none() {
                a class="menu__item" href=(dav(cal)) download={ (name) ".ics" } { (icon("download")) "Export .ics file" }
            }
            div class="menu__sep" {}
            (trash_button("menu__item", &dav(cal), &format!("{}/restore", page_url(cal)), name, "", "Move to trash"))
        }
    };
    (
        row(
            &page_url(cal),
            glyph(cal),
            name,
            &help(meta, cal),
            &trailing,
        ),
        edit_dialog(&edit, cal),
    )
}

fn create_dialogs(user: &Principal) -> Markup {
    html! {
        import-calendar-form user=(user.id) dialog-id="import-calendar" {}
        create-calendar-form user=(user.id) dialog-id="new-calendar" {}
    }
}

fn create_actions() -> Markup {
    html! {
        (dialog_button("btn btn--secondary", "import-calendar", "upload", "Import"))
        (dialog_button("btn btn--primary", "new-calendar", "plus", "New calendar"))
    }
}

pub fn list(
    shell: &Shell,
    user: &Principal,
    calendars: &[(CollectionMetadata, Calendar)],
) -> Response {
    let mut mine = Vec::new();
    let mut shared = Vec::new();
    let mut dialogs = Vec::with_capacity(calendars.len());
    for (meta, cal) in calendars {
        let (row, dialog) = menu_row(meta, cal);
        dialogs.push(dialog);
        if cal.principal == user.id {
            mine.push(row);
        } else {
            shared.push(row);
        }
    }
    let empty_list = calendars.is_empty();
    let actions = if empty_list {
        html! {}
    } else {
        create_actions()
    };
    let main = html! {
        (page_head("Calendars", None, &actions))
        @if empty_list {
            (empty("calendar", "No calendars yet. Make one, or import an .ics file from your current calendar.", &create_actions()))
        } @else {
            (owned_sections(&user.memberships_without_self().join(", "), &mine, &shared))
            (note("info", &html! {
                "Add and edit events in your phone's or computer's own app. "
                a class="link" href={ "/frontend/user/" (user.id) } { "Connect a device" }
            }))
        }
        (create_dialogs(user))
        @for d in &dialogs { (d) }
    };
    shell.page(user, Section::Calendars, "Calendars", &main)
}

pub fn one(shell: &Shell, user: &Principal, meta: &CollectionMetadata, cal: &Calendar) -> Response {
    let name = name(cal);
    let is_own = cal.principal == user.id;
    let read_only = cal.subscription_url.is_some() || is_birthday(&cal.id);
    let trashed = cal.deleted_at.is_some();
    let actions = html! {
        @if !trashed {
            (dialog_button("btn btn--secondary", "edit", "pencil", "Edit"))
            @if cal.subscription_url.is_none() {
                a class="btn btn--secondary" href=(dav(cal)) download={ (name) ".ics" } { (icon("download")) "Export" }
            }
            (trash_button("btn btn--ghost btn--destructive", &dav(cal), &format!("{}/restore", page_url(cal)), name,
                &format!("/frontend/user/{}/calendar", user.id), "Move to trash"))
        }
    };
    let owner = if is_own {
        ("Belongs to", "You".to_owned(), None)
    } else {
        (
            "Belongs to",
            format!("The {} group", cal.principal),
            Some("Everyone in the group can see and change it.".to_owned()),
        )
    };
    let mut items = vec![owner];
    if cal.subscription_url.is_some() {
        items.push((
            "Type",
            "Subscription".to_owned(),
            Some("Read only.".to_owned()),
        ));
    } else if is_birthday(&cal.id) {
        items.push((
            "Type",
            "Birthdays".to_owned(),
            Some("Read only. Follows an address book.".to_owned()),
        ));
    }
    items.push((
        "Color in calendar apps",
        color_name(cal.meta.color.as_deref()).to_owned(),
        None,
    ));
    if !read_only {
        items.push(("Can hold", components(cal).join(", "), None));
        items.push((
            "Time zone",
            cal.timezone_id
                .clone()
                .unwrap_or_else(|| "No time zone".to_owned()),
            None,
        ));
    }
    if cal.subscription_url.is_none() {
        items.push((
            "Entries",
            format!("{} ({})", thousands(meta.len), size(meta.size)),
            (meta.deleted_len > 0).then(|| {
                format!(
                    "{} still kept on the server.",
                    plural(meta.deleted_len, "deleted one", "deleted ones")
                )
            }),
        ));
    }
    let main = html! {
        a class="btn btn--ghost back" href={ "/frontend/user/" (user.id) "/calendar" } { (icon("arrow-left")) "Calendars" }
        (page_head(name, cal.meta.description.as_deref(), &actions))
        @if trashed {
            (note("trash", &html! { "This calendar is in the " a class="link" href={ "/frontend/user/" (user.id) "/trash" } { "trash" } "." }))
        }
        (facts(&items))
        @if let Some(url) = &cal.subscription_url {
            section class="section" {
                h2 { "Subscribed address" }
                (copy_field(url))
                p class="help" { "Diarium only keeps this address. Each calendar app downloads the events from it, so nobody can edit them here." }
            }
        }
        section class="section" {
            h2 { "Address for apps" }
            (copy_field(&format!("{}{}", shell.origin(), dav(cal))))
            p class="help" { "Connected devices find this by themselves. Copy it only for an app that asks for one calendar." }
        }
        (technical(&cal.id, cal.synctoken, &cal.push_topic))
        (edit_dialog("edit", cal))
    };
    shell.page(user, Section::Calendars, name, &main)
}
