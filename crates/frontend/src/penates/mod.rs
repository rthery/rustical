//! Diarium's web pages on the shared Penates shell (Lific PEN-DOC-27).

use axum::{
    Extension, RequestPartsExt, Router,
    extract::{FromRequestParts, Request},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, NaiveDateTime, Utc};
use http::{HeaderMap, Method, StatusCode, header, request::Parts};
use maud::{Html as Markup, html};
use penates_ui::assets::Asset;
use penates_ui::shell::{Account, Page, Service, glyph};
use penates_ui::{Lang, Prefs};
use rustical_penates::{Links, ServiceLink};
use rustical_store::auth::Principal;
use std::convert::Infallible;
use std::sync::Arc;

pub mod books;
pub mod calendars;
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
static EXTRA: [&Asset; 3] = [&STYLESHEET, &SCRIPT, &ICONS];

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
    account_url: Option<String>,
    services: Arc<[ServiceLink]>,
    limit_mb: usize,
    host: String,
}

impl<S: Send + Sync> FromRequestParts<S> for Shell {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let mut prefs = Prefs::from_headers(&parts.headers);
        // Pages are English only for now.
        prefs.lang = Lang::En;
        let links = parts.extract::<Extension<Links>>().await.ok();
        let limit = parts.extract::<Extension<PayloadLimit>>().await.ok();
        let (account_url, services) = links.map_or_else(
            || (None, Arc::from([])),
            |Extension(l)| (Some(l.account_url), l.services),
        );
        Ok(Self {
            prefs,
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

    const fn label(self) -> &'static str {
        match self {
            Self::Calendars => "Calendars",
            Self::Books => "Address books",
            Self::Devices => "Devices",
            Self::Trash => "Trash",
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

impl Shell {
    /// Base URL apps reach this server at.
    pub fn origin(&self) -> String {
        format!("https://{}", self.host)
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    /// A signed-in page. `main` sits in the centred column.
    pub fn page(&self, user: &Principal, section: Section, title: &str, main: &Markup) -> Response {
        let home = Section::Calendars.url(&user.id);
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
            format!("{} · in group {groups}", user.id)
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
        let links = |class: &str| {
            html! {
                @for s in Section::ALL {
                    a class=(class) href=(s.url(&user.id)) aria-current=[(s == section).then_some("page")] {
                        span class="tabbar__icon" { (icon(s.icon())) }
                        span class="nav-item__label" { (s.label()) }
                    }
                }
            }
        };
        page.sidebar = Some(links("nav-item"));
        let styles = [STYLESHEET.url()];
        let scripts = [SCRIPT.url()];
        page.stylesheets = &styles;
        page.scripts = &scripts;
        let data = serde_json::json!({
            "id": user.id,
            "memberships": user.memberships_without_self(),
        })
        .to_string();
        let body = html! {
            div class="col" {
                (main)
                footer class="foot" {
                    span { "Based on RustiCal " (env!("CARGO_PKG_VERSION")) }
                    a href=(SOURCE_URL) { "Source code" }
                    a href="/frontend/assets/licenses.html" { "Licenses" }
                    @if self.account_url.is_none() {
                        form method="post" action="/frontend/logout" { button class="link" { "Log out" } }
                    }
                }
            }
            nav class="tabbar" aria-label="Sections" { (links("tabbar__item")) }
            div id="diarium-data" hidden data-user=(data) data-icons=(ICONS.url()) data-limit=(self.limit_mb) {}
            script type="module" src="/frontend/assets/js/bundle.mjs" {}
        };
        axum::response::Html(page.render(&body).into_string()).into_response()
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
                span { strong { "Couldn't load this page." } br; "Nothing is lost, and your devices keep what they already have." }
                div { a class="btn btn--secondary" href="" { (icon("refresh-cw")) "Try again" } }
            }
        }
    };
    let mut page = shell.page(&user, Section::Calendars, "Error", &main);
    *page.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    page
}

/// Apple's calendar colors, offered by the color picker (same list in `lib/penates.ts`).
const COLORS: [(&str, [u8; 3]); 11] = [
    ("Red", [0xff, 0x3b, 0x30]),
    ("Orange", [0xff, 0x95, 0x00]),
    ("Yellow", [0xff, 0xcc, 0x00]),
    ("Green", [0x34, 0xc7, 0x59]),
    ("Teal", [0x30, 0xb0, 0xc7]),
    ("Blue", [0x00, 0x7a, 0xff]),
    ("Indigo", [0x58, 0x56, 0xd6]),
    ("Purple", [0xaf, 0x52, 0xde]),
    ("Pink", [0xff, 0x2d, 0x55]),
    ("Brown", [0xa2, 0x84, 0x5e]),
    ("Gray", [0x8e, 0x8e, 0x93]),
];

/// Name of the offered color closest to `#rrggbb` or `#rrggbbaa`.
pub fn color_name(color: Option<&str>) -> &'static str {
    let parse = |c: &str| {
        let hex = c.strip_prefix('#')?.get(..6)?;
        let v = u32::from_str_radix(hex, 16).ok()?;
        let [_, r, g, b] = v.to_be_bytes();
        Some([r, g, b])
    };
    let Some(rgb) = color.and_then(parse) else {
        return "None";
    };
    let distance = |other: &[u8; 3]| {
        rgb.iter()
            .zip(other)
            .map(|(a, b)| u32::from(a.abs_diff(*b)).pow(2))
            .sum::<u32>()
    };
    COLORS
        .iter()
        .min_by_key(|(_, c)| distance(c))
        .map_or("None", |(name, _)| name)
}

pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

#[allow(clippy::cast_precision_loss)]
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{} kB", bytes / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

pub fn day(date: NaiveDateTime) -> String {
    date.format("%-d %b").to_string()
}

/// "today", "yesterday" or "11 Oct 2026".
pub fn since(date: DateTime<Utc>) -> String {
    match (Utc::now().date_naive() - date.date_naive()).num_days() {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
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
pub fn row(href: &str, glyph: &str, name: &str, help: &str, trailing: &Markup) -> Markup {
    html! {
        div class="list-row d-row" {
            a class="d-row__open" href=(href) aria-label={ "Open " (name) } {}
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
pub fn owned_sections(groups: &str, mine: &[Markup], shared: &[Markup]) -> Markup {
    html! {
        @if !mine.is_empty() {
            section class="section" {
                @if !shared.is_empty() { h2 { "Yours" } }
                div class="list list--divided" { @for r in mine { (r) } }
            }
        }
        @if !shared.is_empty() {
            section class="section" {
                h2 { "Shared with the " (groups) " group" }
                p class="help" { "Everyone in the group can see and change these." }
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
pub fn copy_field(text: &str) -> Markup {
    html! {
        div class="copy" {
            code { (text) }
            button class="btn btn--ghost" type="button" data-copy { (icon("copy")) span { "Copy" } }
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

pub fn technical(id: &str, synctoken: i64, push_topic: &str) -> Markup {
    html! {
        details class="tech" {
            summary { (icon("chevron-right")) "Technical details" }
            (facts(&[
                ("Id", id.to_owned(), None),
                ("Sync token", synctoken.to_string(), None),
                ("Push topic", push_topic.to_owned(), None),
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
    fn colors_map_to_the_nearest_name() {
        assert_eq!(color_name(Some("#007AFF")), "Blue");
        assert_eq!(color_name(Some("#0E7AF0FF")), "Blue");
        assert_eq!(color_name(Some("#fe3a2f")), "Red");
        assert_eq!(color_name(Some("tomato")), "None");
        assert_eq!(color_name(None), "None");
    }

    #[test]
    fn numbers() {
        assert_eq!(plural(1286, "entry", "entries"), "1,286 entries");
        assert_eq!(plural(1, "entry", "entries"), "1 entry");
        assert_eq!(size(704_000), "704 kB");
        assert_eq!(size(3_400_000), "3.4 MB");
    }
}
