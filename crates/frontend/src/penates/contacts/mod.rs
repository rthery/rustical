//! The contacts pages (Lific PEN-DOC-27). The pages come whole from the server; the script
//! swaps their parts and sends the changes.

use axum::{
    Extension, Json, RequestPartsExt, Router,
    extract::{DefaultBodyLimit, FromRequestParts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use http::{HeaderValue, StatusCode, header, request::Parts};
use maud::{Html as Markup, html};
use penates_ui::Lang;
use penates_ui::components::avatar;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rustical_penates::agenda;
use rustical_penates::contacts::{Book, Group, People, Person, Prefs, Ref, Shared, User, Why};
use rustical_store::auth::Principal;
use serde_json::json;

use super::{Shell, icon, plural, t};

mod form;
mod list;
mod one;
mod others;
mod write;

/// Where the contacts open.
pub const HOME: &str = "/frontend/contacts";
/// Bytes of a saved contact: a photo of 400 kB in base64, a long note.
const MAX_SAVE: usize = 700 * 1024;
/// Bytes of a list of contacts to change.
const MAX_MANY: usize = 512 * 1024;
const MAX_SMALL: usize = 16 * 1024;

/// The contacts pages, for a server with Atrium.
pub fn router() -> Router {
    let many = || DefaultBodyLimit::max(MAX_MANY);
    Router::new()
        .route("/", get(list::contacts))
        .route("/contact", get(one::contact))
        .route("/with", get(one::with))
        .route("/photo", get(one::photo))
        .route("/new", get(form::new))
        .route("/edit", get(form::edit))
        .route("/pick", get(list::pick))
        .route("/birthdays", get(others::birthdays))
        .route("/doubles", get(others::doubles))
        .route("/settings", get(others::settings))
        .route("/trash", get(others::trash))
        .route("/export", get(one::export))
        .route("/undo", post(write::undo))
        .route("/star", post(write::star))
        .route("/regroup", post(write::regroup))
        .route("/apart", post(write::apart))
        .route("/restore", post(write::restore))
        .route("/prefs", post(write::prefs))
        .layer(DefaultBodyLimit::max(MAX_SMALL))
        .route("/delete", post(write::delete).layer(many()))
        .route("/group", post(write::group).layer(many()))
        .route("/merge", post(write::merge).layer(many()))
        .route(
            "/save",
            post(write::save).layer(DefaultBodyLimit::max(MAX_SAVE)),
        )
        // The limit of the server, the same as for a file sent by an app.
        .route("/import", post(write::import))
}

/// Whoever opens a page, and what is behind it.
pub struct Signed {
    principal: Principal,
    user: User,
    contacts: Shared,
    agenda: agenda::Shared,
}

impl<S: Send + Sync> FromRequestParts<S> for Signed {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, StatusCode> {
        let contacts = parts.extract::<Extension<Shared>>().await;
        let agenda = parts.extract::<Extension<agenda::Shared>>().await;
        let (Ok(Extension(contacts)), Ok(Extension(agenda))) = (contacts, agenda) else {
            return Err(StatusCode::NOT_FOUND);
        };
        let principal = parts.extract::<Principal>().await;
        let user = parts.extract::<Extension<User>>().await;
        let (Ok(principal), Ok(Extension(user))) = (principal, user) else {
            return Err(StatusCode::UNAUTHORIZED);
        };
        Ok(Self {
            principal,
            user,
            contacts,
            agenda,
        })
    }
}

/// What the pages of one request share.
pub struct Ctx {
    l: Lang,
    people: People,
    books: Vec<Book>,
    prefs: Prefs,
    /// Pairs that look like one person.
    doubles: usize,
}

impl Ctx {
    async fn load(shell: &Shell, by: &Signed) -> Result<Self, Why> {
        let (people, books, prefs, doubles) = tokio::try_join!(
            by.contacts.people(&by.user),
            by.contacts.books(&by.user),
            by.contacts.prefs(&by.user),
            by.contacts.doubles(&by.user)
        )?;
        Ok(Self {
            l: shell.lang(),
            people,
            books,
            prefs,
            doubles: doubles.len(),
        })
    }

    fn group(&self, id: &str) -> Option<&Group> {
        self.people.groups.iter().find(|g| g.id == id)
    }

    fn book_name(&self, id: &str) -> String {
        let book = self.books.iter().find(|b| b.id == id);
        book.map_or_else(String::new, book_name)
    }
}

fn book_name(book: &Book) -> String {
    let group = book.group.as_ref();
    group.map_or_else(|| book.name.clone(), |g| format!("{} ({g})", book.name))
}

/// `text` with nothing in it that could end a value of an address.
fn safe(text: &str) -> String {
    utf8_percent_encode(text, NON_ALPHANUMERIC).to_string()
}

/// The page of a contact.
pub fn url(page: &str, at: &Ref) -> String {
    format!("{HOME}/{page}?c={}&o={}", safe(&at.book), safe(&at.object))
}

fn group_url(group: &Group) -> String {
    format!("{HOME}?g={}", group.id)
}

/// A mail to these addresses, in the mail app of the device.
fn mail_to<'a>(addresses: impl IntoIterator<Item = &'a str>) -> String {
    let list: Vec<String> = addresses.into_iter().map(safe).collect();
    format!("mailto:{}", list.join(","))
}

fn call(scheme: &str, number: &str) -> String {
    let kept = |c: &char| c.is_ascii_digit() || matches!(c, '+' | '*' | '#');
    let number: String = number.chars().filter(kept).collect();
    format!("{scheme}:{}", number.replace('#', "%23"))
}

/// The first letters of a name: "HB" for "Hana (books)".
fn letters(name: &str) -> Markup {
    let marks = |c: char| !c.is_alphanumeric();
    let words: Vec<&str> = name
        .split_whitespace()
        .map(|w| w.trim_start_matches(marks))
        .collect();
    avatar(words.join(" ").trim())
}

/// The picture of a contact, or the first letters of the name.
fn picture(p: &Person, class: &str) -> Markup {
    if !p.photo {
        return html! { span class=(class) { (letters(&p.name)) } };
    }
    let src = format!("{}&t={}", url("photo", &p.at), safe(&p.tag));
    html! {
        span class=(class) { span class="avatar" { img src=(src) alt="" loading="lazy" decoding="async" width="36" height="36"; } }
    }
}

/// What the script needs to change contacts from where they are shown.
fn data(p: &Person) -> String {
    json!({ "c": p.at.book, "o": p.at.object }).to_string()
}

fn icon_button(glyph: &str, label: &str, act: &str) -> Markup {
    html! { button class="icon-btn" type="button" data-act=(act) aria-label=(label) data-tooltip=(label) { (icon(glyph)) } }
}

/// The three dots and what they open.
fn menu(l: Lang, id: &str, items: &Markup) -> Markup {
    html! {
        button class="icon-btn" type="button" popovertarget=(id) aria-label=(t(l, "More", "Plus")) data-tooltip=(t(l, "More", "Plus")) { (icon("ellipsis-vertical")) }
        div class="popover menu" id=(id) popover { (items) }
    }
}

fn menu_button(glyph: &str, label: &str, act: &str) -> Markup {
    html! { button class="menu__item" type="button" data-act=(act) { (icon(glyph)) (label) } }
}

fn menu_link(glyph: &str, label: &str, href: &str) -> Markup {
    html! { a class="menu__item" href=(href) { (icon(glyph)) (label) } }
}

/// Title and actions over a page.
fn head(title: &str, detail: &str, actions: &Markup) -> Markup {
    html! {
        div class="bar cbar" {
            div class="cbar__t" {
                h1 class="ell" { (title) }
                @if !detail.is_empty() { p class="muted small" { (detail) } }
            }
            div class="bar__end" { (actions) }
        }
    }
}

fn people_count(l: Lang, n: usize) -> String {
    plural(l, n, t(l, "contact", "contact"), "contacts")
}

const fn status(why: Why) -> StatusCode {
    match why {
        Why::Gone => StatusCode::NOT_FOUND,
        Why::Changed | Why::Undo => StatusCode::CONFLICT,
        Why::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// Which page is open, for the menus.
#[derive(Debug, Clone, Copy)]
pub enum Place<'a> {
    List,
    Group(&'a Group),
    Birthdays,
    Doubles,
    Settings,
    Form,
}

fn sidebar(ctx: &Ctx, place: Place) -> Markup {
    let l = ctx.l;
    let row = |href: &str, glyph: &str, label: &str, on: bool, count: usize| {
        html! {
            a class="nav-item" href=(href) aria-current=[on.then_some("page")] {
                (icon(glyph)) span class="nav-item__label ell" { (label) }
                span class="nav-item__count" { @if count > 0 { (count) } }
            }
        }
    };
    let add = if let Place::Group(group) = place {
        format!("{HOME}/new?g={}", group.id)
    } else {
        format!("{HOME}/new")
    };
    html! {
        a class="btn btn--primary side__new only-desk" href=(add) data-key="c" { (icon("user-plus")) (t(l, "New contact", "Nouveau contact")) }
        (row(HOME, "contact-round", "Contacts", matches!(place, Place::List), ctx.people.list.len()))
        (row(&format!("{HOME}/birthdays"), "cake", t(l, "Birthdays", "Anniversaires"), matches!(place, Place::Birthdays), 0))
        (row(&format!("{HOME}/doubles"), "merge", t(l, "Merge doubles", "Fusionner les doublons"), matches!(place, Place::Doubles), ctx.doubles))
        div class="side__head" { span { (t(l, "Groups", "Groupes")) } (icon_button("plus", t(l, "New group", "Nouveau groupe"), "new-group")) }
        @for g in &ctx.people.groups { (row(&group_url(g), "tag", &g.name, matches!(place, Place::Group(open) if open.id == g.id), g.count)) }
        div class="side__sep" {}
        (row(super::agenda::HOME, "calendar-days", t(l, "Calendar", "Agenda"), false, 0))
    }
}

fn tabs(ctx: &Ctx, place: Place) -> Markup {
    let l = ctx.l;
    let tab = |href: &str, glyph: &str, label: &str, on: bool| {
        html! {
            a class="tabbar__item" href=(href) aria-current=[on.then_some("page")] {
                span class="tabbar__icon" { (icon(glyph)) } span { (label) }
            }
        }
    };
    html! {
        nav class="tabbar" aria-label=(t(l, "Sections", "Rubriques")) {
            (tab(super::agenda::HOME, "calendar-days", t(l, "Calendar", "Agenda"), false))
            (tab(HOME, "contact-round", "Contacts", !matches!(place, Place::Settings)))
            button class="tabbar__item" type="button" popovertarget="sidebar" { span class="tabbar__icon" { (icon("tag")) } span { (t(l, "Groups", "Groupes")) } }
            (tab(&format!("{HOME}/settings"), "settings", t(l, "Settings", "Réglages"), matches!(place, Place::Settings)))
        }
    }
}

fn error_line() -> Markup {
    html! { p class="dialog-error small" role="alert" data-error hidden { (icon("triangle-exclamation-point")) span {} } }
}

fn book_select(ctx: &Ctx, name: &str, chosen: &str) -> Markup {
    html! {
        div class="select-wrap" {
            select class="select" name=(name) aria-label=(t(ctx.l, "Address book", "Carnet d'adresses")) {
                @for b in &ctx.books { option value=(b.id) selected[b.id == chosen] { (book_name(b)) } }
            }
        }
    }
}

/// What the script opens: groups, people to choose, a file to import.
fn dialogs(ctx: &Ctx, limit: usize) -> Markup {
    let l = ctx.l;
    let cancel = html! { button class="btn btn--ghost" type="button" data-close { (t(l, "Cancel", "Annuler")) } };
    html! {
        dialog class="dialog confirm" id="name" aria-labelledby="name-title" {
            form {
                h2 class="dialog__title" id="name-title" {
                    span data-new { (t(l, "New group", "Nouveau groupe")) }
                    span data-rename { (t(l, "Rename the group", "Renommer le groupe")) }
                }
                label class="field" { span class="field__label" { (t(l, "Name", "Nom")) } input class="text-field" name="name" required maxlength="100" autocomplete="off" autofocus; }
                (error_line())
                div class="dialog__actions" {
                    (cancel)
                    button class="btn btn--primary" type="submit" { span data-new { (t(l, "Create", "Créer")) } span data-rename { (t(l, "Rename", "Renommer")) } }
                }
            }
        }
        dialog class="dialog confirm" id="people" aria-labelledby="people-title" {
            form {
                h2 class="dialog__title" id="people-title" {}
                label class="search" { (icon("search")) input type="search" data-narrow placeholder=(t(l, "Search", "Chercher")) aria-label=(t(l, "Search", "Chercher")); }
                div class="pick" data-list {}
                (error_line())
                div class="dialog__actions" { (cancel) button class="btn btn--primary" type="submit" disabled { (t(l, "Add", "Ajouter")) } }
            }
        }
        dialog class="dialog confirm" id="groups" aria-labelledby="groups-title" {
            form {
                h2 class="dialog__title" id="groups-title" { (t(l, "Groups", "Groupes")) }
                div class="pick" {
                    @for g in &ctx.people.groups { label class="check-row" { input type="checkbox" class="checkbox" value=(g.name); span class="ell" { (g.name) } } }
                    @if ctx.people.groups.is_empty() { p class="muted" { (t(l, "No group yet.", "Pas encore de groupe.")) } }
                }
                (error_line())
                div class="dialog__actions" {
                    button class="btn btn--ghost" type="button" data-act="group-them" { (icon("plus")) (t(l, "New group", "Nouveau groupe")) }
                    button class="btn btn--primary" type="submit" { (t(l, "Done", "Terminé")) }
                }
            }
        }
        dialog class="dialog confirm" id="import" aria-labelledby="import-title" data-limit=(limit) {
            form {
                h2 class="dialog__title" id="import-title" { (t(l, "Import contacts", "Importer des contacts")) }
                @if ctx.books.is_empty() {
                    p { (Why::NoBook.text(l)) }
                } @else {
                    div class="dropzone" data-drop {
                        (icon("upload"))
                        strong { (t(l, "Drop a .vcf file here", "Dépose un fichier .vcf ici")) }
                        span class="muted small" { (t(l, "Phones and most address books can save one.", "Les téléphones et la plupart des carnets savent en créer un.")) }
                        label class="btn btn--secondary" { (t(l, "Choose a file", "Choisir un fichier")) input class="visually-hidden" type="file" name="file" accept=".vcf,text/vcard,text/x-vcard"; }
                    }
                    p class="muted small" { (t(l, "They go in this address book. Contacts it has already stay as they are.", "Ils vont dans ce carnet. Les contacts qu'il a déjà restent tels quels.")) }
                    (book_select(ctx, "book", &ctx.prefs.book))
                }
                (error_line())
                div class="dialog__actions" { (cancel) }
            }
        }
    }
}

/// The bar over the page while contacts are chosen.
fn selection(l: Lang) -> Markup {
    html! {
        div class="selection-bar" id="selection" hidden {
            (icon_button("x", t(l, "Clear the selection", "Tout désélectionner"), "clear"))
            span class="selection-bar__count tnum" data-selected=(t(l, "selected", "sélectionnés")) {}
            div class="selection-bar__actions" {
                a class="icon-btn" href="mailto:" data-write aria-label=(t(l, "Write to them", "Leur écrire")) data-tooltip=(t(l, "Write to them", "Leur écrire")) { (icon("mail")) }
                (icon_button("tags", t(l, "Groups", "Groupes"), "groups"))
                (icon_button("merge", t(l, "Merge these two", "Fusionner ces deux-là"), "merge-two"))
                (icon_button("trash", t(l, "Delete", "Supprimer"), "delete"))
            }
        }
    }
}

/// A page of the contacts. Its `main` fills the window.
fn page(
    shell: &Shell,
    by: &Signed,
    ctx: &Ctx,
    place: Place,
    title: &str,
    query: &str,
    main: &Markup,
) -> Response {
    let l = ctx.l;
    let search = html! {
        form class="search" role="search" action=(HOME) {
            (icon("search"))
            input type="search" name="q" value=(query) maxlength="200" autocomplete="off" data-find placeholder=(t(l, "Search names, companies, numbers", "Chercher un nom, une société, un numéro")) aria-label=(t(l, "Search contacts", "Chercher un contact"));
        }
    };
    let actions = html! {
        a class="icon-btn only-desk" href={ (HOME) "/settings" } aria-label=(t(l, "Settings", "Réglages")) data-tooltip=(t(l, "Settings", "Réglages")) { (icon("settings")) }
    };
    let body = html! {
        div class={ "cal" @if matches!(place, Place::Form) { " cal--form" } } id="cal" { (main) }
        (selection(l))
        (dialogs(ctx, shell.limit_mb))
        (tabs(ctx, place))
    };
    shell.contacts_page(
        &by.principal,
        title,
        sidebar(ctx, place),
        search,
        actions,
        &body,
    )
}

/// A page that says why there is nothing to show.
fn failed(shell: &Shell, by: &Signed, why: Why) -> Response {
    let l = shell.lang();
    let main = html! {
        div class="cal" id="cal" {
            div class="state" {
                span class="state__icon" { (icon("triangle-exclamation-point")) }
                p class="state__text" { (why.text(l)) }
                a class="btn btn--secondary" href=(HOME) { (t(l, "Open the contacts", "Ouvrir les contacts")) }
            }
        }
    };
    let none = || html! {};
    let mut page = shell.contacts_page(&by.principal, "Contacts", none(), none(), none(), &main);
    *page.status_mut() = status(why);
    page
}

/// The answer to a change that was refused.
fn refused(l: Lang, why: Why) -> Response {
    let body = json!({ "error": why.text(l), "changed": why.is_conflict() });
    (status(why), Json(body)).into_response()
}

/// An answer that is a file or a picture from a contact, which can hold anything.
fn from_contact(kind: &'static str, cache: &'static str, body: impl IntoResponse) -> Response {
    let mut res = body.into_response();
    let headers = res.headers_mut();
    let fixed = HeaderValue::from_static;
    headers.insert(header::CONTENT_TYPE, fixed(kind));
    headers.insert(header::CACHE_CONTROL, fixed(cache));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, fixed("nosniff"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        fixed("default-src 'none'; sandbox"),
    );
    res
}
