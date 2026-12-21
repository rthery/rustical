//! Address books list and one address book.

use axum::response::Response;
use maud::{Html as Markup, html};
use rustical_store::{Addressbook, CollectionMetadata, auth::Principal};

use super::{
    Section, Shell, copy_field, dialog_button, empty, facts, icon, note, owned_sections, page_head,
    plural, row, size, technical, thousands, trash_button,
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

fn birthday_dialog(id: &str, book: &Addressbook) -> Markup {
    html! {
        create-birthday-calendar-form dialog-id=(id) principal=(book.principal) addr_id=(book.id)
            displayname={ (name(book)) " birthdays" } book=(name(book)) {}
    }
}

fn menu_row(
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
        button class="icon-btn" type="button" popovertarget=(menu) aria-label={ "Actions for " (name) } { (icon("ellipsis-vertical")) }
        div class="popover menu" id=(menu) popover {
            p class="menu__label only-phone" { (name) }
            button class="menu__item" type="button" commandfor=(edit) command="show-modal" { (icon("pencil")) "Edit" }
            a class="menu__item" href=(dav(book)) download={ (name) ".vcf" } { (icon("download")) "Export .vcf file" }
            @if !has_birthdays {
                button class="menu__item" type="button" commandfor=(birthday) command="show-modal" { (icon("cake")) "Make a birthday calendar" }
            }
            div class="menu__sep" {}
            (trash_button("menu__item", &dav(book), &format!("{}/restore", page_url(book)), name, "", "Move to trash"))
        }
    };
    let dialogs = html! {
        (edit_dialog(&edit, book))
        @if !has_birthdays { (birthday_dialog(&birthday, book)) }
    };
    (
        row(
            &page_url(book),
            "book-user",
            name,
            &plural(meta.len, "contact", "contacts"),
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

fn create_actions() -> Markup {
    html! {
        (dialog_button("btn btn--secondary", "import-book", "upload", "Import"))
        (dialog_button("btn btn--primary", "new-book", "plus", "New address book"))
    }
}

pub fn list(
    shell: &Shell,
    user: &Principal,
    books: &[(CollectionMetadata, bool, Addressbook)],
) -> Response {
    let mut mine = Vec::new();
    let mut shared = Vec::new();
    let mut dialogs = Vec::with_capacity(books.len());
    for (meta, has_birthdays, book) in books {
        let (row, dialog) = menu_row(meta, *has_birthdays, book);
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
        create_actions()
    };
    let main = html! {
        (page_head("Address books", None, &actions))
        @if empty_list {
            (empty("book-user", "No address books yet. Make one, or import a .vcf file from your current contacts app.", &create_actions()))
        } @else {
            (owned_sections(&user.memberships_without_self().join(", "), &mine, &shared))
            (note("info", &html! {
                "Add and edit contacts in your phone's or computer's own app. "
                a class="link" href={ "/frontend/user/" (user.id) } { "Connect a device" }
            }))
        }
        (create_dialogs(user))
        @for d in &dialogs { (d) }
    };
    shell.page(user, Section::Books, "Address books", &main)
}

pub fn one(
    shell: &Shell,
    user: &Principal,
    meta: &CollectionMetadata,
    has_birthdays: bool,
    book: &Addressbook,
) -> Response {
    let name = name(book);
    let trashed = book.deleted_at.is_some();
    let actions = html! {
        @if !trashed {
            (dialog_button("btn btn--secondary", "edit", "pencil", "Edit"))
            a class="btn btn--secondary" href=(dav(book)) download={ (name) ".vcf" } { (icon("download")) "Export" }
            (trash_button("btn btn--ghost btn--destructive", &dav(book), &format!("{}/restore", page_url(book)), name,
                &format!("/frontend/user/{}/addressbook", user.id), "Move to trash"))
        }
    };
    let owner = if book.principal == user.id {
        ("Belongs to", "You".to_owned(), None)
    } else {
        (
            "Belongs to",
            format!("The {} group", book.principal),
            Some("Everyone in the group can see and change it.".to_owned()),
        )
    };
    let contacts = (
        "Contacts",
        format!("{} ({})", thousands(meta.len), size(meta.size)),
        (meta.deleted_len > 0).then(|| {
            format!(
                "{} still kept on the server.",
                plural(meta.deleted_len, "deleted one", "deleted ones")
            )
        }),
    );
    let main = html! {
        a class="btn btn--ghost back" href={ "/frontend/user/" (user.id) "/addressbook" } { (icon("arrow-left")) "Address books" }
        (page_head(name, book.description.as_deref(), &actions))
        @if trashed {
            (note("trash", &html! { "This address book is in the " a class="link" href={ "/frontend/user/" (user.id) "/trash" } { "trash" } "." }))
        }
        (facts(&[owner, contacts]))
        section class="section" {
            h2 { "Address for apps" }
            (copy_field(&format!("{}{}", shell.origin(), dav(book))))
            p class="help" { "Connected devices find this by themselves. Copy it only for an app that asks for one address book." }
        }
        @if !has_birthdays && !trashed {
            section class="section" {
                h2 { "Birthdays" }
                div class="panel" {
                    span { "Turn the birthdays and anniversaries in this address book into a calendar that stays up to date." }
                    (dialog_button("btn btn--secondary", "birthday", "cake", "Make a birthday calendar"))
                }
            }
            (birthday_dialog("birthday", book))
        }
        (technical(&book.id, book.synctoken, &book.push_topic))
        (edit_dialog("edit", book))
    };
    shell.page(user, Section::Books, name, &main)
}
