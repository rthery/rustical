//! Diarium's web pages on the shared Penates shell (Lific PEN-DOC-27).

use axum::{
    Extension, RequestPartsExt, Router,
    extract::{FromRequestParts, Request},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Datelike, NaiveDateTime, Utc};
use http::{HeaderMap, Method, StatusCode, header, request::Parts};
use maud::{Html as Markup, html};
use penates_ui::assets::Asset;
use penates_ui::shell::{Account, Page, Service, glyph};
use penates_ui::{Lang, Prefs};
use rustical_penates::agenda::Shared;
use rustical_penates::{Links, ServiceLink};
use rustical_store::auth::Principal;
use std::convert::Infallible;
use std::sync::Arc;

pub mod agenda;
pub mod books;
pub mod calendars;
pub mod contacts;
pub mod devices;
pub mod public;
pub mod trash;

pub const SOURCE_URL: &str = "https://github.com/rthery/rustical/tree/penates";
const BIRTHDAY_PREFIX: &str = "_birthdays_";

static STYLESHEET: Asset = Asset::new(
    "diarium",
    "css",
    include_bytes!("../../public/assets/penates/diarium.css"),
    "text/css; charset=utf-8",
);
static SCRIPT: Asset = Asset::new(
    "diarium",
    "js",
    include_bytes!("../../public/assets/penates/diarium.js"),
    "text/javascript; charset=utf-8",
);
static ICONS: Asset = Asset::new(
    "diarium-icons",
    "svg",
    include_bytes!("../../public/assets/penates/icons.svg"),
    "image/svg+xml",
);
static AGENDA_STYLESHEET: Asset = Asset::new(
    "agenda",
    "css",
    include_bytes!("../../public/assets/penates/agenda.css"),
    "text/css; charset=utf-8",
);
static AGENDA_SCRIPT: Asset = Asset::new(
    "agenda",
    "js",
    include_bytes!("../../public/assets/penates/agenda.js"),
    "text/javascript; charset=utf-8",
);
static PAGES_SCRIPT: Asset = Asset::new(
    "diarium-pages",
    "js",
    include_bytes!("../../public/assets/penates/pages.js"),
    "text/javascript; charset=utf-8",
);
static CONTACTS_STYLESHEET: Asset = Asset::new(
    "contacts",
    "css",
    include_bytes!("../../public/assets/penates/contacts.css"),
    "text/css; charset=utf-8",
);
static CONTACTS_SCRIPT: Asset = Asset::new(
    "contacts",
    "js",
    include_bytes!("../../public/assets/penates/contacts.js"),
    "text/javascript; charset=utf-8",
);
static EXTRA: [&Asset; 8] = [
    &STYLESHEET,
    &SCRIPT,
    &ICONS,
    &AGENDA_STYLESHEET,
    &AGENDA_SCRIPT,
    &PAGES_SCRIPT,
    &CONTACTS_STYLESHEET,
    &CONTACTS_SCRIPT,
];

/// The web app manifest and `/_p/{file}`: the shared Penates assets and Diarium's own.
pub fn assets_router() -> Router {
    penates_ui::apps::DIARIUM.router(&EXTRA)
}

/// Upload limit of the server, checked by the import dialogs before sending.
#[derive(Debug, Clone, Copy)]
pub struct PayloadLimit(pub usize);

/// What every page needs from the request.
pub struct Shell {
    prefs: Prefs,
    /// The calendar pages are there.
    has_agenda: bool,
    account_url: Option<String>,
    services: Arc<[ServiceLink]>,
    limit_mb: usize,
    host: String,
}

impl<S: Send + Sync> FromRequestParts<S> for Shell {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let links = parts.extract::<Extension<Links>>().await.ok();
        let limit = parts.extract::<Extension<PayloadLimit>>().await.ok();
        let (account_url, services) = links.map_or_else(
            || (None, Arc::from([])),
            |Extension(l)| (Some(l.account_url), l.services),
        );
        // None without Atrium or until the person chose: the browser decides.
        let own = services.iter().find(|s| s.id == rustical_penates::SERVICE);
        let prefs = Prefs::signed_in(&parts.headers, own.and_then(|s| s.lang.as_deref()));
        Ok(Self {
            prefs,
            has_agenda: parts.extensions.get::<Shared>().is_some(),
            account_url,
            services,
            limit_mb: limit.map_or(4, |Extension(l)| l.0),
            host: host(&parts.headers),
        })
    }
}

fn host(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Calendars,
    Books,
    Devices,
    Trash,
}

impl Section {
    const ALL: [Self; 4] = [Self::Calendars, Self::Books, Self::Devices, Self::Trash];

    pub const fn label(self, l: Lang) -> &'static str {
        match self {
            Self::Calendars => t(l, "Calendars", "Agendas"),
            Self::Books => t(l, "Address books", "Carnets d'adresses"),
            Self::Devices => t(l, "Devices", "Appareils"),
            Self::Trash => t(l, "Trash", "Corbeille"),
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::Calendars => "calendar",
            Self::Books => "book-user",
            Self::Devices => "tablet-smartphone",
            Self::Trash => "trash",
        }
    }

    fn url(self, user: &str) -> String {
        match self {
            Self::Calendars => format!("/frontend/user/{user}/calendar"),
            Self::Books => format!("/frontend/user/{user}/addressbook"),
            Self::Devices => format!("/frontend/user/{user}"),
            Self::Trash => format!("/frontend/user/{user}/trash"),
        }
    }
}

/// The text in the language of the page.
pub const fn t<'a>(l: Lang, en: &'a str, fr: &'a str) -> &'a str {
    match l {
        Lang::En => en,
        Lang::Fr => fr,
    }
}

/// What a signed-in page has around its content.
struct Around<'a> {
    sidebar: Markup,
    search: Option<Markup>,
    actions: Option<Markup>,
    styles: &'a [&'a str],
    scripts: &'a [&'a str],
}

impl Shell {
    pub const fn lang(&self) -> Lang {
        self.prefs.lang
    }

    /// Base URL apps reach this server at.
    pub fn origin(&self) -> String {
        format!("https://{}", self.host)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    fn signed_in(&self, user: &Principal, title: &str, main: &Markup, around: Around) -> Response {
        let l = self.lang();
        let home = if self.has_agenda {
            agenda::HOME.to_owned()
        } else {
            Section::Calendars.url(&user.id)
        };
        let service = Service {
            id: "diarium",
            name: "Diarium",
            url: &home,
        };
        let launcher = Service::list(self.services.iter().map(ServiceLink::parts));
        let mut page = Page::new(self.prefs, title, service);
        page.launcher = &launcher;
        page.app = Some(penates_ui::apps::DIARIUM.links());
        let groups = user.memberships_without_self().join(", ");
        let detail = if groups.is_empty() {
            user.id.clone()
        } else {
            format!("{} · {} {groups}", user.id, t(l, "in group", "groupe"))
        };
        let settings = self.account_url.as_ref().map(|u| format!("{u}/account"));
        if let Some(settings) = &settings {
            page.account = Some(Account {
                name: user.displayname.as_deref().unwrap_or(&user.id),
                detail: &detail,
                settings_url: settings,
                signout_url: "/auth/logout",
            });
        }
        page.sidebar = Some(around.sidebar);
        page.search = around.search;
        page.actions = around.actions;
        page.stylesheets = around.styles;
        page.scripts = around.scripts;
        axum::response::Html(page.render(main).into_string()).into_response()
    }

    /// A page of the calendar, whose `main` fills the window.
    fn calendar_page(
        &self,
        user: &Principal,
        title: &str,
        sidebar: Markup,
        search: Markup,
        actions: Markup,
        main: &Markup,
    ) -> Response {
        let around = Around {
            sidebar,
            search: Some(search),
            actions: Some(actions),
            styles: &[STYLESHEET.url(), AGENDA_STYLESHEET.url()],
            scripts: &[PAGES_SCRIPT.url(), AGENDA_SCRIPT.url()],
        };
        self.signed_in(user, title, main, around)
    }

    /// A page of the contacts, laid out like those of the calendar.
    fn contacts_page(
        &self,
        user: &Principal,
        title: &str,
        sidebar: Markup,
        search: Markup,
        actions: Markup,
        main: &Markup,
    ) -> Response {
        let around = Around {
            sidebar,
            search: Some(search),
            actions: Some(actions),
            styles: &[
                STYLESHEET.url(),
                AGENDA_STYLESHEET.url(),
                CONTACTS_STYLESHEET.url(),
            ],
            scripts: &[PAGES_SCRIPT.url(), CONTACTS_SCRIPT.url()],
        };
        self.signed_in(user, title, main, around)
    }

    /// A signed-in page. `main` sits in the centred column.
    pub fn page(&self, user: &Principal, section: Section, title: &str, main: &Markup) -> Response {
        let l = self.lang();
        let links = |class: &str| {
            html! {
                @if self.has_agenda {
                    a class=(class) href=(agenda::HOME) {
                        span class="tabbar__icon" { (icon("calendar-days")) }
                        span class="nav-item__label" { (t(l, "Calendar", "Agenda")) }
                    }
                    // The bar of a phone has no room for it.
                    @if class == "nav-item" {
                        a class=(class) href=(contacts::HOME) {
                            span class="tabbar__icon" { (icon("contact-round")) }
                            span class="nav-item__label" { "Contacts" }
                        }
                    }
                }
                @for s in Section::ALL {
                    a class=(class) href=(s.url(&user.id)) aria-current=[(s == section).then_some("page")] {
                        span class="tabbar__icon" { (icon(s.icon())) }
                        span class="nav-item__label" { (s.label(l)) }
                    }
                }
            }
        };
        let data = serde_json::json!({
            "id": user.id,
            "memberships": user.memberships_without_self(),
        })
        .to_string();
        let body = html! {
            div class="col" {
                (main)
                footer class="foot" {
                    span { (t(l, "Based on RustiCal", "Basé sur RustiCal")) " " (env!("CARGO_PKG_VERSION")) }
                    a href=(SOURCE_URL) { (t(l, "Source code", "Code source")) }
                    a href="/frontend/assets/licenses.html" { (t(l, "Licenses", "Licences")) }
                    @if self.account_url.is_none() {
                        form method="post" action="/frontend/logout" { button class="link" { (t(l, "Sign out", "Se déconnecter")) } }
                    }
                }
            }
            nav class="tabbar" aria-label=(t(l, "Sections", "Rubriques")) { (links("tabbar__item")) }
            div id="diarium-data" hidden data-user=(data) data-icons=(ICONS.url()) data-limit=(self.limit_mb) {}
            script type="module" src="/frontend/assets/js/bundle.mjs" {}
        };
        let around = Around {
            sidebar: links("nav-item"),
            search: None,
            actions: None,
            styles: &[STYLESHEET.url()],
            scripts: &[SCRIPT.url()],
        };
        self.signed_in(user, title, &body, around)
    }

    /// A centred page without navigation (Nextcloud login, errors).
    pub fn public(&self, title: &str, heading: &str, lead: &str, body: &Markup) -> Response {
        let service = Service {
            id: "diarium",
            name: "Diarium",
            url: "/frontend",
        };
        let mut page = Page::new(self.prefs, title, service);
        page.public_bar = false;
        let styles = [STYLESHEET.url()];
        page.stylesheets = &styles;
        let main = html! {
            div class="auth" {
                div class="auth__head" {
                    (glyph("diarium", "Diarium", page.icons()))
                    h1 { (heading) }
                    p class="auth__lead" { (lead) }
                }
                (body)
            }
        };
        axum::response::Html(page.render_public(&main).into_string()).into_response()
    }
}

pub fn icon(name: &str) -> Markup {
    html! {
        svg class="icon" aria-hidden="true" { use href={ (ICONS.url()) "#" (name) } {} }
    }
}

/// Shown instead of the empty body of a failed or panicked page load.
pub async fn load_error(
    shell: Shell,
    user: Option<Principal>,
    req: Request,
    next: Next,
) -> Response {
    let l = shell.lang();
    let get = req.method() == Method::GET;
    let res = next.run(req).await;
    let (Some(user), true) = (
        user,
        get && res.status() == StatusCode::INTERNAL_SERVER_ERROR,
    ) else {
        return res;
    };
    let main = html! {
        div class="alert" role="alert" {
            (icon("triangle-exclamation-point"))
            div class="alert__body" {
                span { strong { (t(l, "This page didn't load.", "Cette page ne s'est pas chargée.")) } br; (t(l, "Your devices keep what they already have.", "Tes appareils gardent ce qu'ils ont déjà.")) }
                div { a class="btn btn--secondary" href="" { (icon("refresh-cw")) (t(l, "Try again", "Réessayer")) } }
            }
        }
    };
    let mut page = shell.page(&user, Section::Calendars, t(l, "Error", "Erreur"), &main);
    *page.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    page
}

pub fn thousands(l: Lang, n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(if l == Lang::Fr { '\u{202f}' } else { ',' });
        }
        out.push(c);
    }
    out
}

pub fn plural(l: Lang, n: usize, one: &str, many: &str) -> String {
    let single = n == 1 || (n == 0 && l == Lang::Fr);
    format!("{} {}", thousands(l, n), if single { one } else { many })
}

#[allow(clippy::cast_precision_loss)]
pub fn size(l: Lang, bytes: u64) -> String {
    let fr = l == Lang::Fr;
    match bytes {
        0..1_000 if fr => format!("{bytes} o"),
        1_000..1_000_000 if fr => format!("{} ko", bytes / 1_000),
        _ if fr => format!("{:.1} Mo", bytes as f64 / 1e6).replace('.', ","),
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} kB", bytes / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

const MONTHS: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];

pub fn day(l: Lang, date: NaiveDateTime) -> String {
    match l {
        Lang::En => date.format("%-d %b").to_string(),
        Lang::Fr => format!("{} {}", date.day(), MONTHS[date.month0() as usize]),
    }
}

/// "today", "yesterday" or "11 Oct 2026".
pub fn since(l: Lang, date: DateTime<Utc>) -> String {
    match (Utc::now().date_naive() - date.date_naive()).num_days() {
        0 => t(l, "today", "aujourd'hui").to_owned(),
        1 => t(l, "yesterday", "hier").to_owned(),
        _ if l == Lang::Fr => format!("le {} {}", day(l, date.naive_utc()), date.year()),
        _ => date.format("%-d %b %Y").to_string(),
    }
}

/// Title and one-button actions at the top of a list or detail page.
pub fn page_head(title: &str, description: Option<&str>, actions: &Markup) -> Markup {
    html! {
        div class="pagehead" {
            div class="pagehead__title" {
                h1 { (title) }
                @if let Some(d) = description.filter(|d| !d.is_empty()) { p class="muted" { (d) } }
            }
            @if !actions.clone().into_string().is_empty() { div class="row pagehead__actions" { (actions) } }
        }
    }
}

pub fn dialog_button(class: &str, target: &str, glyph: &str, label: &str) -> Markup {
    html! {
        button class=(class) type="button" commandfor=(target) command="show-modal" { (icon(glyph)) (label) }
    }
}

/// A row that opens `href`, with a trailing control.
pub fn row(l: Lang, href: &str, glyph: &str, name: &str, help: &str, trailing: &Markup) -> Markup {
    html! {
        div class="list-row d-row" {
            a class="d-row__open" href=(href) aria-label={ (t(l, "Open", "Ouvrir")) " " (name) } {}
            span class="list-row__lead" aria-hidden="true" { (icon(glyph)) }
            div class="list-row__text" {
                span class="list-row__label" { (name) }
                span class="list-row__help tnum" { (help) }
            }
            div class="list-row__trailing" { (trailing) }
        }
    }
}

/// "Yours" and "Shared with the group" sections; no headings when nothing is shared.
pub fn owned_sections(l: Lang, groups: &str, mine: &[Markup], shared: &[Markup]) -> Markup {
    html! {
        @if !mine.is_empty() {
            section class="section" {
                @if !shared.is_empty() { h2 { (t(l, "Yours", "Les tiens")) } }
                div class="list list--divided" { @for r in mine { (r) } }
            }
        }
        @if !shared.is_empty() {
            section class="section" {
                h2 { (t(l, "Shared with the ", "Partagés avec le groupe ")) (groups) (t(l, " group", "")) }
                p class="help" { (t(l, "Everyone in the group can see and change these.", "Tout le groupe peut les voir et les modifier.")) }
                div class="list list--divided" { @for r in shared { (r) } }
            }
        }
    }
}

/// Trash button: the script moves the collection to the trash and offers Undo.
pub fn trash_button(
    class: &str,
    dav: &str,
    restore: &str,
    name: &str,
    then: &str,
    label: &str,
) -> Markup {
    html! {
        button class=(class) type="button" data-trash=(dav) data-restore=(restore) data-name=(name) data-then=(then) {
            (icon("trash")) (label)
        }
    }
}

/// Value with a copy button.
pub fn copy_field(l: Lang, text: &str) -> Markup {
    html! {
        div class="copy" {
            code { (text) }
            button class="btn btn--ghost" type="button" data-copy { (icon("copy")) span { (t(l, "Copy", "Copier")) } }
        }
    }
}

pub fn facts(items: &[(&str, String, Option<String>)]) -> Markup {
    html! {
        dl class="facts" {
            @for (key, value, small) in items {
                dt { (key) }
                dd class="tnum" { (value) @if let Some(small) = small { small { (small) } } }
            }
        }
    }
}

pub fn technical(l: Lang, id: &str, synctoken: i64, push_topic: &str) -> Markup {
    html! {
        details class="tech" {
            summary { (icon("chevron-right")) (t(l, "Technical details", "Détails techniques")) }
            (facts(&[
                (t(l, "Id", "Identifiant"), id.to_owned(), None),
                (t(l, "Sync token", "Jeton de synchronisation"), synctoken.to_string(), None),
                (t(l, "Push topic", "Sujet des notifications"), push_topic.to_owned(), None),
            ]))
        }
    }
}

pub fn note(glyph: &str, body: &Markup) -> Markup {
    html! { p class="note" { (icon(glyph)) span { (body) } } }
}

pub fn empty(glyph: &str, text: &str, actions: &Markup) -> Markup {
    html! {
        div class="state" {
            span class="state__icon" { (icon(glyph)) }
            p class="state__text" { (text) }
            @if !actions.clone().into_string().is_empty() { div class="row state__actions" { (actions) } }
        }
    }
}

pub fn is_birthday(id: &str) -> bool {
    id.starts_with(BIRTHDAY_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(plural(Lang::En, 1286, "entry", "entries"), "1,286 entries");
        assert_eq!(plural(Lang::En, 1, "entry", "entries"), "1 entry");
        assert_eq!(size(Lang::En, 704_000), "704 kB");
        assert_eq!(size(Lang::En, 3_400_000), "3.4 MB");
        assert_eq!(
            plural(Lang::Fr, 1286, "entrée", "entrées"),
            "1\u{202f}286 entrées"
        );
        assert_eq!(plural(Lang::Fr, 0, "entrée", "entrées"), "0 entrée");
        assert_eq!(size(Lang::Fr, 3_400_000), "3,4 Mo");
    }

    #[test]
    fn dates() {
        let at = DateTime::from_timestamp(1_791_712_800, 0).unwrap();
        assert_eq!(since(Lang::En, at), "11 Oct 2026");
        assert_eq!(since(Lang::Fr, at), "le 11 oct. 2026");
    }
}
