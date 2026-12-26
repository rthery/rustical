//! The calendar pages (Lific PEN-DOC-27). The pages come whole from the server; the script
//! swaps their parts and sends the changes.

use axum::{
    Extension, Json, RequestPartsExt, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Query},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, Utc};
use http::{HeaderMap, HeaderValue, StatusCode, header, request::Parts};
use maud::{Html as Markup, html};
use penates_ui::Lang;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rustical_penates::agenda::{Cal, Dates, Prefs, Ref, Shared, User, Why};
use rustical_penates::contacts;
use rustical_store::auth::Principal;
use serde::Deserialize;

use super::{Shell, icon, t};

mod event;
pub use event::look_url;
mod grid;
pub use grid::title;
mod others;
pub mod words;
mod write;

/// Where the calendar opens.
pub const HOME: &str = "/frontend/agenda";
/// The last view used on this device.
const VIEW_COOKIE: &str = "diarium_view";
/// Bytes of a saved event: a note of 8,000 characters, 100 guests.
const MAX_EVENT: usize = 64 * 1024;
const MAX_SMALL: usize = 16 * 1024;

/// The calendar pages, for a server with Atrium.
pub fn router() -> Router {
    let save = post(write::save).layer(DefaultBodyLimit::max(MAX_EVENT));
    Router::new()
        .route("/", get(calendar))
        .route("/day", get(others::day))
        .route("/event", get(event::card))
        .route("/new", get(event::new))
        .route("/edit", get(event::edit))
        .route("/search", get(others::search))
        .route("/calendar", get(others::look))
        .route("/settings", get(others::settings))
        .route("/invitations", get(others::invitations))
        .route("/invitations/count", get(others::waiting))
        .route("/people", get(others::people))
        .route("/delete", post(write::delete))
        .route("/undo", post(write::undo))
        .route("/tell", post(write::tell))
        .route("/answer", post(write::answer))
        .route("/look", post(write::look))
        .route("/hidden", post(write::hidden))
        .route("/prefs", post(write::prefs))
        .layer(DefaultBodyLimit::max(MAX_SMALL))
        .route("/save", save)
}

/// Whoever opens a page, and the calendars behind it.
pub struct Signed {
    principal: Principal,
    user: User,
    agenda: Shared,
    contacts: contacts::Shared,
}

impl<S: Send + Sync> FromRequestParts<S> for Signed {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, StatusCode> {
        let agenda = parts.extract::<Extension<Shared>>().await;
        let contacts = parts.extract::<Extension<contacts::Shared>>().await;
        let (Ok(Extension(agenda)), Ok(Extension(contacts))) = (agenda, contacts) else {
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
            agenda,
            contacts,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Day,
    Week,
    Month,
    List,
}

impl View {
    const ALL: [Self; 4] = [Self::Day, Self::Week, Self::Month, Self::List];

    const fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::List => "list",
        }
    }

    const fn label(self, l: Lang) -> &'static str {
        match self {
            Self::Day => t(l, "Day", "Jour"),
            Self::Week => t(l, "Week", "Semaine"),
            Self::Month => t(l, "Month", "Mois"),
            Self::List => t(l, "List", "Liste"),
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == name)
    }

    fn last(headers: &HeaderMap) -> Option<Self> {
        headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|c| c.to_str().ok())
            .flat_map(|c| c.split("; "))
            .find_map(|c| c.strip_prefix(VIEW_COOKIE)?.strip_prefix('='))
            .and_then(Self::from_name)
    }
}

/// What the pages of one request share.
pub struct Ctx {
    l: Lang,
    cals: Vec<Cal>,
    prefs: Prefs,
    has_mail: bool,
    /// Now, where the calendar is.
    now: NaiveDateTime,
    zone: String,
    view: View,
    day: NaiveDate,
}

impl Ctx {
    async fn load(
        shell: &Shell,
        by: &Signed,
        headers: &HeaderMap,
        view: Option<View>,
        day: Option<NaiveDate>,
    ) -> Result<Self, Why> {
        let (cals, prefs, zone) = tokio::try_join!(
            by.agenda.calendars(&by.user),
            by.agenda.prefs(&by.user),
            by.agenda.zone(&by.user)
        )?;
        let now = Utc::now().with_timezone(&zone).naive_local();
        Ok(Self {
            l: shell.lang(),
            cals,
            prefs,
            has_mail: by.agenda.has_mail(),
            now,
            zone: zone.name().to_owned(),
            view: view.or_else(|| View::last(headers)).unwrap_or(View::Week),
            day: day.unwrap_or_else(|| now.date()),
        })
    }

    const fn today(&self) -> NaiveDate {
        self.now.date()
    }

    /// How far `day` is in its week.
    fn place(&self, day: NaiveDate) -> u64 {
        let start = u32::from(self.prefs.week_start);
        u64::from((day.weekday().num_days_from_monday() + 7 - start) % 7)
    }

    fn week_start(&self, day: NaiveDate) -> NaiveDate {
        day - Days::new(self.place(day))
    }

    /// The ISO week, that of its Thursday.
    fn week_number(from: NaiveDate) -> u32 {
        let thursday = (0..7)
            .map(|i| from + Days::new(i))
            .find(|d| d.weekday() == chrono::Weekday::Thu);
        thursday.unwrap_or(from).iso_week().week()
    }

    /// First day and number of days of the hours.
    fn hours_range(&self) -> (NaiveDate, usize) {
        match self.view {
            View::Day => (self.day, 1),
            _ => (self.week_start(self.day), 7),
        }
    }

    /// The three days of the week that a phone shows.
    fn near(&self) -> [NaiveDate; 3] {
        let from = self.week_start(self.day) + Days::new(self.place(self.day).min(4));
        [from, from + Days::new(1), from + Days::new(2)]
    }

    #[expect(clippy::unused_self, reason = "the pages have only this")]
    fn url(&self, view: View, day: NaiveDate) -> String {
        format!("{HOME}?v={}&d={day}", view.name())
    }

    fn new_url(&self) -> String {
        format!("{HOME}/new?d={}", self.day)
    }

    /// The calendar a new event goes in, and those it can go in.
    fn writable(&self) -> impl Iterator<Item = &Cal> {
        self.cals.iter().filter(|c| !c.read_only)
    }

    /// [`Self::title`] in the width of a phone.
    fn short_title(&self) -> String {
        let l = self.l;
        let day = words::day_month(l, self.day);
        match self.view {
            View::Day => {
                let name = words::weekday_short(l, words::of(self.day));
                format!("{} {day}", words::capital(name))
            }
            View::List => format!("{} {day}", t(l, "From", "Dès le")),
            View::Month => self.title(),
            View::Week => {
                let from = self.week_start(self.day);
                let to = from + Days::new(6);
                if from.month() == to.month() {
                    self.title()
                } else {
                    let name = words::capital(words::month_short(l, from));
                    let to = words::month_short(l, to);
                    format!("{name} {} {to}", t(l, "to", "à"))
                }
            }
        }
    }

    fn title(&self) -> String {
        let l = self.l;
        match self.view {
            View::Day => words::capital(&words::long(l, self.day, self.today())),
            View::Month => words::month_year(l, self.day),
            View::List => format!(
                "{} {}",
                t(l, "From", "À partir du"),
                words::long(l, self.day, self.today())
            ),
            View::Week => {
                let from = self.week_start(self.day);
                let to = from + Days::new(6);
                if from.month() == to.month() {
                    words::month_year(l, from)
                } else {
                    let name = if from.year() == to.year() {
                        words::capital(words::month(l, from))
                    } else {
                        words::month_year(l, from)
                    };
                    let (to, year) = (words::month(l, to), to.year());
                    format!("{name} {} {to} {year}", t(l, "to", "à"))
                }
            }
        }
    }
}

/// Where a page is reached from, with nothing in it that could end a value.
pub fn event_url(page: &str, cal: &str, object: &str, key: &str) -> String {
    let safe = |v: &str| utf8_percent_encode(v, NON_ALPHANUMERIC).to_string();
    let key = if key.is_empty() {
        String::new()
    } else {
        format!("&k={}", safe(key))
    };
    format!("{HOME}/{page}?c={}&o={}{key}", safe(cal), safe(object))
}

/// A day of the address, `None` when it is not one that can be shown.
pub fn day_of(text: Option<&str>) -> Option<NaiveDate> {
    let day = NaiveDate::parse_from_str(text?, "%Y-%m-%d").ok()?;
    (1900..=2200).contains(&day.year()).then_some(day)
}

pub const fn status(why: Why) -> StatusCode {
    match why {
        Why::Gone => StatusCode::NOT_FOUND,
        Why::Changed | Why::Unseen => StatusCode::CONFLICT,
        Why::ReadOnly | Why::Organizer => StatusCode::FORBIDDEN,
        Why::Mail | Why::MailUnsure | Why::NotKept => StatusCode::BAD_GATEWAY,
        Why::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

#[derive(Deserialize)]
pub struct ViewQuery {
    v: Option<String>,
    d: Option<String>,
    mini: Option<String>,
}

async fn calendar(
    shell: Shell,
    by: Signed,
    Query(q): Query<ViewQuery>,
    headers: HeaderMap,
) -> Response {
    let view = q.v.as_deref().and_then(View::from_name);
    let ctx = match Ctx::load(&shell, &by, &headers, view, day_of(q.d.as_deref())).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let (first, last) = match ctx.view {
        View::Month => {
            let (from, weeks) = grid::month_range(&ctx);
            (from, from + Days::new(weeks * 7 - 1))
        }
        View::List => (ctx.day, ctx.day + Days::new(grid::LISTED - 1)),
        View::Day | View::Week => {
            let (from, n) = ctx.hours_range();
            (from, from + Days::new(n as u64 - 1))
        }
    };
    let dates = match by.agenda.dates(&by.user, &ctx.cals, first, last).await {
        Ok(dates) => dates,
        Err(e) => return failed(&shell, &by, e),
    };
    let main = html! {
        (bar(&ctx))
        @if dates.more { (grid::too_many(ctx.l)) }
        (view_of(&ctx, &dates))
        a class="fab only-phone" href=(ctx.new_url()) aria-label=(t(ctx.l, "New event", "Nouvel événement")) { (icon("plus")) }
    };
    let mini = day_of(q.mini.as_deref()).unwrap_or(ctx.day);
    let mut page = page(
        &shell,
        &by,
        &ctx,
        &Place::Calendar(mini),
        &ctx.title(),
        &main,
    );
    let cookie = format!(
        "{VIEW_COOKIE}={}; Path={HOME}; Max-Age=31536000; HttpOnly; SameSite=Lax",
        ctx.view.name()
    );
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        page.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    page
}

fn view_of(ctx: &Ctx, dates: &Dates) -> Markup {
    match ctx.view {
        View::Month => grid::month(ctx, dates),
        View::List => grid::list(ctx, dates),
        View::Day | View::Week => grid::hours(ctx, dates),
    }
}

/// Today, before, after, and the four views.
fn bar(ctx: &Ctx) -> Markup {
    let l = ctx.l;
    let step = |back: bool, days: u64| {
        let to = match (ctx.view, back) {
            (View::Month, true) => ctx.day.checked_sub_months(Months::new(1)),
            (View::Month, false) => ctx.day.checked_add_months(Months::new(1)),
            (_, true) => ctx.day.checked_sub_days(Days::new(days)),
            (_, false) => ctx.day.checked_add_days(Days::new(days)),
        };
        ctx.url(ctx.view, to.unwrap_or(ctx.day))
    };
    let arrows = |days: u64, class: &str, keys: bool| {
        html! {
            a class={ "icon-btn " (class) } href=(step(true, days)) data-key=[keys.then_some("k p")] aria-label=(t(l, "Before", "Avant")) data-tooltip=(t(l, "Before", "Avant")) { (icon("chevron-left")) }
            a class={ "icon-btn " (class) } href=(step(false, days)) data-key=[keys.then_some("j n")] aria-label=(t(l, "After", "Après")) data-tooltip=(t(l, "After", "Après")) { (icon("chevron-right")) }
        }
    };
    html! {
        div class="bar" {
            a class="btn btn--line btn--s bar__today" href=(ctx.url(ctx.view, ctx.today())) data-key="t" { (t(l, "Today", "Aujourd'hui")) }
            @match ctx.view {
                View::Week => { (arrows(7, "only-desk", true)) (arrows(3, "only-phone", false)) },
                View::Day => (arrows(1, "", true)),
                _ => (arrows(grid::LISTED - 1, "", true)),
            }
            h1 class="ell" { span class="only-desk" { (ctx.title()) } span class="only-phone" { (ctx.short_title()) } }
        }
        nav class="vseg" aria-label=(t(l, "View", "Vue")) {
            @for v in View::ALL {
                a href=(ctx.url(v, ctx.day)) aria-current=[(v == ctx.view).then_some("true")]
                    data-key=(match v { View::List => "a", v => &v.name()[..1] }) { (v.label(l)) }
            }
        }
    }
}

/// Which page is open, for the menus.
pub enum Place {
    /// With the month shown beside it.
    Calendar(NaiveDate),
    Invitations,
    Settings,
    Form,
}

fn sidebar(ctx: &Ctx, by: &Signed, place: &Place) -> Markup {
    let l = ctx.l;
    let shown = match place {
        Place::Calendar(day) => *day,
        _ => ctx.day,
    };
    let row = |c: &Cal| {
        html! {
            div class="calrow" {
                label {
                    input type="checkbox" class="checkbox" data-tick=(c.id) checked[!c.hidden];
                    (grid::tile(c, ""))
                    span class="ell" { (c.name) }
                }
                a class="icon-btn" data-card href={ (HOME) "/calendar?c=" (utf8_percent_encode(&c.id, NON_ALPHANUMERIC)) }
                    aria-label={ (t(l, "Options of", "Options de")) " " (c.name) } { (icon("ellipsis-vertical")) }
            }
        }
    };
    html! {
        a class="btn btn--primary side__new only-desk" href=(ctx.new_url()) data-new data-key="c" { (icon("plus")) (t(l, "New event", "Nouvel événement")) }
        (grid::mini(ctx, shown))
        @if ctx.has_mail {
            a class="nav-item only-desk" href={ (HOME) "/invitations" } aria-current=[matches!(place, Place::Invitations).then_some("page")] {
                (icon("mail-question-mark")) span class="nav-item__label" { (t(l, "Invitations", "Invitations")) } span class="nav-item__count" data-waiting {}
            }
        }
        @if ctx.writable().next().is_some() {
            div class="side__head" {
                span { (t(l, "My calendars", "Mes agendas")) }
                a class="icon-btn" href={ "/frontend/user/" (by.principal.id) "/calendar" } aria-label=(t(l, "Add a calendar", "Ajouter un agenda")) data-tooltip=(t(l, "Add a calendar", "Ajouter un agenda")) { (icon("plus")) }
            }
            @for c in ctx.writable() { (row(c)) }
        }
        @if ctx.cals.iter().any(|c| c.read_only) {
            div class="side__head" { span { (t(l, "Others", "Autres")) } }
            @for c in ctx.cals.iter().filter(|c| c.read_only) { (row(c)) }
        }
        div class="side__sep" {}
        a class="nav-item" href=(super::contacts::HOME) { (icon("contact-round")) span class="nav-item__label" { "Contacts" } }
        @if ctx.cals.is_empty() {
            a class="nav-item" href={ "/frontend/user/" (by.principal.id) "/calendar" } { (icon("plus")) span class="nav-item__label" { (t(l, "Add a calendar", "Ajouter un agenda")) } }
        }
    }
}

fn tabs(ctx: &Ctx, place: &Place) -> Markup {
    let l = ctx.l;
    let tab = |href: &str, glyph: &str, label: &str, on: bool, count: bool| {
        html! {
            a class="tabbar__item" href=(href) aria-current=[on.then_some("page")] {
                span class="tabbar__icon" { (icon(glyph)) @if count { span class="tabbar__count" data-waiting {} } }
                span { (label) }
            }
        }
    };
    html! {
        nav class="tabbar" aria-label=(t(l, "Sections", "Rubriques")) {
            (tab(HOME, "calendar-days", t(l, "Calendar", "Agenda"), matches!(place, Place::Calendar(_)), false))
            @if ctx.has_mail {
                (tab(&format!("{HOME}/invitations"), "mail-question-mark", t(l, "Invitations", "Invitations"), matches!(place, Place::Invitations), true))
            }
            button class="tabbar__item" type="button" popovertarget="sidebar" {
                span class="tabbar__icon" { (icon("eye")) }
                span { (t(l, "Calendars", "Agendas")) }
            }
            (tab(super::contacts::HOME, "contact-round", "Contacts", false, false))
            (tab(&format!("{HOME}/settings"), "settings", t(l, "Settings", "Réglages"), matches!(place, Place::Settings), false))
        }
    }
}

/// A page of the calendar. Its `main` fills the window.
pub fn page(
    shell: &Shell,
    by: &Signed,
    ctx: &Ctx,
    place: &Place,
    title: &str,
    main: &Markup,
) -> Response {
    let l = ctx.l;
    let search = html! {
        form class="search" role="search" action={ (HOME) "/search" } {
            (icon("search"))
            input type="search" name="q" maxlength="200" placeholder=(t(l, "Search events, places, guests", "Chercher un événement, un lieu, un invité")) aria-label=(t(l, "Search events", "Chercher un événement"));
        }
    };
    let actions = html! {
        a class="icon-btn only-phone" href={ (HOME) "/search" } aria-label=(t(l, "Search", "Chercher")) { (icon("search")) }
        a class="icon-btn only-desk" href={ (HOME) "/settings" } aria-label=(t(l, "Settings", "Réglages")) data-tooltip=(t(l, "Settings", "Réglages")) { (icon("settings")) }
    };
    let data = serde_json::json!({
        "zone": ctx.zone,
        "home": ctx.url(ctx.view, ctx.day),
        "mail": ctx.has_mail,
    });
    let body = html! {
        div class={ "cal" @if matches!(place, Place::Form) { " cal--form" } } id="cal" data-cal=(data) { (main) }
        (event::dialogs(ctx))
        (tabs(ctx, place))
    };
    shell.calendar_page(
        &by.principal,
        title,
        sidebar(ctx, by, place),
        search,
        actions,
        &body,
    )
}

/// A page that says why there is nothing to show.
pub fn failed(shell: &Shell, by: &Signed, why: Why) -> Response {
    let l = shell.lang();
    let main = html! {
        div class="cal" id="cal" {
            div class="state" {
                span class="state__icon" { (icon("triangle-exclamation-point")) }
                p class="state__text" { (why.text(l)) }
                a class="btn btn--secondary" href=(HOME) { (t(l, "Open the calendar", "Ouvrir l'agenda")) }
            }
        }
    };
    let mut page = shell.calendar_page(
        &by.principal,
        t(l, "Calendar", "Agenda"),
        html! {},
        html! {},
        html! {},
        &main,
    );
    *page.status_mut() = status(why);
    page
}

/// The answer to a change that was refused.
pub fn refused(l: Lang, why: Why) -> Response {
    let body = serde_json::json!({
        "error": why.text(l), "changed": why.is_conflict(), "unsure": why == Why::MailUnsure,
    });
    (status(why), Json(body)).into_response()
}

#[derive(Deserialize)]
pub struct EventQuery {
    c: String,
    o: String,
    #[serde(default)]
    k: String,
}

impl From<EventQuery> for Ref {
    fn from(q: EventQuery) -> Self {
        Self {
            cal: q.c,
            object: q.o,
            key: q.k,
        }
    }
}
