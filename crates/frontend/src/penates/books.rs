//! Address books list and one address book.

use axum::response::Response;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_store::{Addressbook, CollectionMetadata, auth::Principal};

use super::{
    Section, Shell, copy_field, dialog_button, empty, facts, icon, note, owned_sections, page_head,
    plural, row, size, t, technical, thousands, trash_button,
};

fn name(book: &Addressbook) -> &str {
    book.displayname.as_deref().unwrap_or(&book.id)
}

fn dav(book: &Addressbook) -> String {
    format!("/carddav/principal/{}/{}", book.principal, book.id)
}

fn page_url(book: &Addressbook) -> String {
    format!("/frontend/user/{}/addressbook/{}", book.principal, book.id)
}

fn edit_dialog(id: &str, book: &Addressbook) -> Markup {
    html! {
        edit-addressbook-form dialog-id=(id) principal=(book.principal) addr_id=(book.id)
            displayname=(name(book)) description=(book.description.as_deref().unwrap_or_default()) {}
    }
}

fn birthday_dialog(l: Lang, id: &str, book: &Addressbook) -> Markup {
    html! {
        create-birthday-calendar-form dialog-id=(id) principal=(book.principal) addr_id=(book.id)
            displayname={ (t(l, "", "Anniversaires (")) (name(book)) (t(l, " birthdays", ")")) } book=(name(book)) {}
    }
}

fn menu_row(
    l: Lang,
    meta: &CollectionMetadata,
    has_birthdays: bool,
    book: &Addressbook,
) -> (Markup, Markup) {
    let key = format!("{}-{}", book.principal, book.id);
    let menu = format!("menu-{key}");
    let edit = format!("edit-{key}");
    let birthday = format!("birthday-{key}");
    let name = name(book);
    let trailing = html! {
        button class="icon-btn" type="button" popovertarget=(menu) aria-label={ (t(l, "Actions for", "Actions pour")) " " (name) } { (icon("ellipsis-vertical")) }
        div class="popover menu" id=(menu) popover {
            p class="menu__label only-phone" { (name) }
            button class="menu__item" type="button" commandfor=(edit) command="show-modal" { (icon("pencil")) (t(l, "Edit", "Modifier")) }
            a class="menu__item" href=(dav(book)) download={ (name) ".vcf" } { (icon("download")) (t(l, "Export .vcf file", "Exporter en fichier .vcf")) }
            @if !has_birthdays {
                button class="menu__item" type="button" commandfor=(birthday) command="show-modal" { (icon("cake")) (t(l, "Make a birthday calendar", "Créer un agenda d'anniversaires")) }
            }
            div class="menu__sep" {}
            (trash_button("menu__item", &dav(book), &format!("{}/restore", page_url(book)), name, "", t(l, "Move to trash", "Mettre à la corbeille")))
        }
    };
    let dialogs = html! {
        (edit_dialog(&edit, book))
        @if !has_birthdays { (birthday_dialog(l, &birthday, book)) }
    };
    (
        row(
            l,
            &page_url(book),
            "book-user",
            name,
            &plural(l, meta.len, "contact", "contacts"),
            &trailing,
        ),
        dialogs,
    )
}

fn create_dialogs(user: &Principal) -> Markup {
    html! {
        import-addressbook-form user=(user.id) dialog-id="import-book" {}
        create-addressbook-form user=(user.id) dialog-id="new-book" {}
    }
}

fn create_actions(l: Lang) -> Markup {
    html! {
        (dialog_button("btn btn--secondary", "import-book", "upload", t(l, "Import", "Importer")))
        (dialog_button("btn btn--primary", "new-book", "plus", t(l, "New address book", "Nouveau carnet d'adresses")))
    }
}

pub fn list(
    shell: &Shell,
    user: &Principal,
    books: &[(CollectionMetadata, bool, Addressbook)],
) -> Response {
    let l = shell.lang();
    let mut mine = Vec::new();
    let mut shared = Vec::new();
    let mut dialogs = Vec::with_capacity(books.len());
    for (meta, has_birthdays, book) in books {
        let (row, dialog) = menu_row(l, meta, *has_birthdays, book);
        dialogs.push(dialog);
        if book.principal == user.id {
            mine.push(row);
        } else {
            shared.push(row);
        }
    }
    let empty_list = books.is_empty();
    let actions = if empty_list {
        html! {}
    } else {
        create_actions(l)
    };
    let main = html! {
        (page_head(Section::Books.label(l), None, &actions))
        @if empty_list {
            (empty("book-user", t(l, "No address books yet. Make one, or import a .vcf file from your current contacts app.", "Pas encore de carnet d'adresses. Créez-en un, ou importez un fichier .vcf de votre application de contacts actuelle."), &create_actions(l)))
        } @else {
            (owned_sections(l, &user.memberships_without_self().join(", "), &mine, &shared))
            (note("info", &html! {
                (t(l, "Add and edit contacts in your phone's or computer's own app.", "Ajoutez et modifiez les contacts dans l'application de votre téléphone ou de votre ordinateur.")) " "
                a class="link" href={ "/frontend/user/" (user.id) } { (t(l, "Connect a device", "Connecter un appareil")) }
            }))
        }
        (create_dialogs(user))
        @for d in &dialogs { (d) }
    };
    shell.page(user, Section::Books, Section::Books.label(l), &main)
}

pub fn one(
    shell: &Shell,
    user: &Principal,
    meta: &CollectionMetadata,
    has_birthdays: bool,
    book: &Addressbook,
) -> Response {
    let l = shell.lang();
    let name = name(book);
    let trashed = book.deleted_at.is_some();
    let actions = html! {
        @if !trashed {
            (dialog_button("btn btn--secondary", "edit", "pencil", t(l, "Edit", "Modifier")))
            a class="btn btn--secondary" href=(dav(book)) download={ (name) ".vcf" } { (icon("download")) (t(l, "Export", "Exporter")) }
            (trash_button("btn btn--ghost btn--destructive", &dav(book), &format!("{}/restore", page_url(book)), name,
                &format!("/frontend/user/{}/addressbook", user.id), t(l, "Move to trash", "Mettre à la corbeille")))
        }
    };
    let owner = if book.principal == user.id {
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
                book.principal,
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
    let contacts = (
        "Contacts",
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
    );
    let main = html! {
        a class="btn btn--ghost back" href={ "/frontend/user/" (user.id) "/addressbook" } { (icon("arrow-left")) (Section::Books.label(l)) }
        (page_head(name, book.description.as_deref(), &actions))
        @if trashed {
            (note("trash", &html! { (t(l, "This address book is in the", "Ce carnet d'adresses est dans la")) " " a class="link" href={ "/frontend/user/" (user.id) "/trash" } { (t(l, "trash", "corbeille")) } "." }))
        }
        (facts(&[owner, contacts]))
        section class="section" {
            h2 { (t(l, "Address for apps", "Adresse pour les applications")) }
            (copy_field(l, &format!("{}{}", shell.origin(), dav(book))))
            p class="help" { (t(l, "Connected devices find this by themselves. Copy it only for an app that asks for one address book.", "Les appareils connectés la trouvent seuls. Copiez-la seulement pour une application qui demande un seul carnet d'adresses.")) }
        }
        @if !has_birthdays && !trashed {
            section class="section" {
                h2 { (t(l, "Birthdays", "Anniversaires")) }
                div class="panel" {
                    span { (t(l, "Turn the birthdays and anniversaries in this address book into a calendar that stays up to date.", "Faites des anniversaires de ce carnet d'adresses un agenda qui reste à jour.")) }
                    (dialog_button("btn btn--secondary", "birthday", "cake", t(l, "Make a birthday calendar", "Créer un agenda d'anniversaires")))
                }
            }
            (birthday_dialog(l, "birthday", book))
        }
        (technical(l, &book.id, book.synctoken, &book.push_topic))
        (edit_dialog("edit", book))
    };
    shell.page(user, Section::Books, name, &main)
}
