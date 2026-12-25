//! Calendars list and one calendar.

use axum::response::Response;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_store::{Calendar, CollectionMetadata, auth::Principal};

use super::{
    Section, Shell, color_name, copy_field, dialog_button, empty, facts, icon, is_birthday, note,
    owned_sections, page_head, plural, row, size, t, technical, thousands, trash_button,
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

fn components(l: Lang, cal: &Calendar) -> Vec<&'static str> {
    cal.components
        .iter()
        .map(|c| match c.as_str() {
            "VEVENT" => t(l, "Events", "Événements"),
            "VTODO" => t(l, "Tasks", "Tâches"),
            _ => "Journal",
        })
        .collect()
}

fn help(l: Lang, meta: &CollectionMetadata, cal: &Calendar) -> String {
    if cal.subscription_url.is_some() {
        t(l, "Subscription", "Abonnement").to_owned()
    } else if is_birthday(&cal.id) {
        t(
            l,
            "Birthdays from an address book",
            "Anniversaires d'un carnet d'adresses",
        )
        .to_owned()
    } else {
        format!(
            "{} · {}",
            plural(
                l,
                meta.len,
                t(l, "entry", "entrée"),
                t(l, "entries", "entrées")
            ),
            components(l, cal).join(", ").to_lowercase()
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

fn menu_row(l: Lang, meta: &CollectionMetadata, cal: &Calendar) -> (Markup, Markup) {
    let key = format!("{}-{}", cal.principal, cal.id);
    let menu = format!("menu-{key}");
    let edit = format!("edit-{key}");
    let name = name(cal);
    let trailing = html! {
        @if cal.subscription_url.is_some() || is_birthday(&cal.id) { span class="tag only-desk" { (t(l, "Read only", "Lecture seule")) } }
        button class="icon-btn" type="button" popovertarget=(menu) aria-label={ (t(l, "Actions for", "Actions pour")) " " (name) } { (icon("ellipsis-vertical")) }
        div class="popover menu" id=(menu) popover {
            p class="menu__label only-phone" { (name) }
            button class="menu__item" type="button" commandfor=(edit) command="show-modal" { (icon("pencil")) (t(l, "Edit", "Modifier")) }
            @if cal.subscription_url.is_none() {
                a class="menu__item" href=(dav(cal)) download={ (name) ".ics" } { (icon("download")) (t(l, "Export .ics file", "Exporter en fichier .ics")) }
            }
            div class="menu__sep" {}
            (trash_button("menu__item", &dav(cal), &format!("{}/restore", page_url(cal)), name, "", t(l, "Move to trash", "Mettre à la corbeille")))
        }
    };
    (
        row(
            l,
            &page_url(cal),
            glyph(cal),
            name,
            &help(l, meta, cal),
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

fn create_actions(l: Lang) -> Markup {
    html! {
        (dialog_button("btn btn--secondary", "import-calendar", "upload", t(l, "Import", "Importer")))
        (dialog_button("btn btn--primary", "new-calendar", "plus", t(l, "New calendar", "Nouvel agenda")))
    }
}

pub fn list(
    shell: &Shell,
    user: &Principal,
    calendars: &[(CollectionMetadata, Calendar)],
) -> Response {
    let l = shell.lang();
    let mut mine = Vec::new();
    let mut shared = Vec::new();
    let mut dialogs = Vec::with_capacity(calendars.len());
    for (meta, cal) in calendars {
        let (row, dialog) = menu_row(l, meta, cal);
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
        create_actions(l)
    };
    let main = html! {
        (page_head(Section::Calendars.label(l), None, &actions))
        @if empty_list {
            (empty("calendar", t(l, "No calendars yet. Make one, or import an .ics file from your current calendar.", "Pas encore d'agenda. Créez-en un, ou importez un fichier .ics de votre agenda actuel."), &create_actions(l)))
        } @else {
            (owned_sections(l, &user.memberships_without_self().join(", "), &mine, &shared))
            (note("info", &html! {
                (t(l, "Add and edit events in your phone's or computer's own app.", "Ajoutez et modifiez les événements dans l'application de votre téléphone ou de votre ordinateur.")) " "
                a class="link" href={ "/frontend/user/" (user.id) } { (t(l, "Connect a device", "Connecter un appareil")) }
            }))
        }
        (create_dialogs(user))
        @for d in &dialogs { (d) }
    };
    shell.page(user, Section::Calendars, Section::Calendars.label(l), &main)
}

#[allow(clippy::too_many_lines)]
pub fn one(shell: &Shell, user: &Principal, meta: &CollectionMetadata, cal: &Calendar) -> Response {
    let l = shell.lang();
    let name = name(cal);
    let is_own = cal.principal == user.id;
    let read_only = cal.subscription_url.is_some() || is_birthday(&cal.id);
    let trashed = cal.deleted_at.is_some();
    let actions = html! {
        @if !trashed {
            (dialog_button("btn btn--secondary", "edit", "pencil", t(l, "Edit", "Modifier")))
            @if cal.subscription_url.is_none() {
                a class="btn btn--secondary" href=(dav(cal)) download={ (name) ".ics" } { (icon("download")) (t(l, "Export", "Exporter")) }
            }
            (trash_button("btn btn--ghost btn--destructive", &dav(cal), &format!("{}/restore", page_url(cal)), name,
                &format!("/frontend/user/{}/calendar", user.id), t(l, "Move to trash", "Mettre à la corbeille")))
        }
    };
    let owner = if is_own {
        (
            t(l, "Belongs to", "Appartient à"),
            t(l, "You", "Vous").to_owned(),
            None,
        )
    } else {
        (
            t(l, "Belongs to", "Appartient à"),
            format!(
                "{}{}{}",
                t(l, "The ", "Groupe "),
                cal.principal,
                t(l, " group", "")
            ),
            Some(
                t(
                    l,
                    "Everyone in the group can see and change it.",
                    "Tout le groupe peut le voir et le modifier.",
                )
                .to_owned(),
            ),
        )
    };
    let mut items = vec![owner];
    if cal.subscription_url.is_some() {
        items.push((
            "Type",
            t(l, "Subscription", "Abonnement").to_owned(),
            Some(t(l, "Read only.", "Lecture seule.").to_owned()),
        ));
    } else if is_birthday(&cal.id) {
        items.push((
            "Type",
            t(l, "Birthdays", "Anniversaires").to_owned(),
            Some(
                t(
                    l,
                    "Read only. Follows an address book.",
                    "Lecture seule. Suit un carnet d'adresses.",
                )
                .to_owned(),
            ),
        ));
    }
    items.push((
        t(l, "Color in calendar apps", "Couleur dans les applications"),
        color_name(l, cal.meta.color.as_deref()).to_owned(),
        None,
    ));
    if !read_only {
        items.push((
            t(l, "Can hold", "Peut contenir"),
            components(l, cal).join(", "),
            None,
        ));
        items.push((
            t(l, "Time zone", "Fuseau horaire"),
            cal.timezone_id
                .clone()
                .unwrap_or_else(|| t(l, "No time zone", "Aucun fuseau horaire").to_owned()),
            None,
        ));
    }
    if cal.subscription_url.is_none() {
        items.push((
            t(l, "Entries", "Entrées"),
            format!("{} ({})", thousands(l, meta.len), size(l, meta.size)),
            (meta.deleted_len > 0).then(|| {
                format!(
                    "{} {}",
                    plural(
                        l,
                        meta.deleted_len,
                        t(l, "deleted one", "supprimé"),
                        t(l, "deleted ones", "supprimés")
                    ),
                    t(l, "still kept on the server.", "encore sur le serveur.")
                )
            }),
        ));
    }
    let main = html! {
        a class="btn btn--ghost back" href={ "/frontend/user/" (user.id) "/calendar" } { (icon("arrow-left")) (Section::Calendars.label(l)) }
        (page_head(name, cal.meta.description.as_deref(), &actions))
        @if trashed {
            (note("trash", &html! { (t(l, "This calendar is in the", "Cet agenda est dans la")) " " a class="link" href={ "/frontend/user/" (user.id) "/trash" } { (t(l, "trash", "corbeille")) } "." }))
        }
        (facts(&items))
        @if let Some(url) = &cal.subscription_url {
            section class="section" {
                h2 { (t(l, "Subscribed address", "Adresse de l'abonnement")) }
                (copy_field(l, url))
                p class="help" { (t(l, "Diarium only keeps this address. Each calendar app downloads the events from it, so nobody can edit them here.", "Diarium ne garde que cette adresse. Chaque application d'agenda y prend les événements, donc personne ne peut les modifier ici.")) }
            }
        }
        section class="section" {
            h2 { (t(l, "Address for apps", "Adresse pour les applications")) }
            (copy_field(l, &format!("{}{}", shell.origin(), dav(cal))))
            p class="help" { (t(l, "Connected devices find this by themselves. Copy it only for an app that asks for one calendar.", "Les appareils connectés la trouvent seuls. Copiez-la seulement pour une application qui demande un seul agenda.")) }
        }
        (technical(l, &cal.id, cal.synctoken, &cal.push_topic))
        (edit_dialog("edit", cal))
    };
    shell.page(user, Section::Calendars, name, &main)
}
