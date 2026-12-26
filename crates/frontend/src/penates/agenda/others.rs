//! A day's events, the search, a calendar's look, the invitations and the settings.

use axum::{
    Json,
    extract::Query,
    response::{IntoResponse, Response},
};
use http::HeaderMap;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use penates_ui::components::{search_cut, searched_instead};
use rustical_penates::agenda::{Cal, How, ICONS, Invitation, Search, Shade, Why};
use serde::Deserialize;
use serde_json::json;

use super::super::{Section, Shell, empty, icon, t};
use super::{
    Ctx, HOME, Place, Signed, View, day_of, event::look_url, failed, grid, page, refused, words,
};

fn close_link(l: Lang, href: &str) -> Markup {
    html! { a class="icon-btn" data-close href=(href) aria-label=(t(l, "Close", "Fermer")) { (icon("x")) } }
}

#[derive(Deserialize)]
pub struct DayQuery {
    d: Option<String>,
}

pub async fn day(
    shell: Shell,
    by: Signed,
    Query(q): Query<DayQuery>,
    headers: HeaderMap,
) -> Response {
    let opened = async {
        let ctx = Ctx::load(&shell, &by, &headers, None, day_of(q.d.as_deref())).await?;
        let dates = by
            .agenda
            .dates(&by.user, &ctx.cals, ctx.day, ctx.day)
            .await?;
        Ok((ctx, dates))
    };
    let (ctx, dates) = match opened.await {
        Ok(opened) => opened,
        Err(e) => return failed(&shell, &by, e),
    };
    let title = words::capital(&words::long(ctx.l, ctx.day, ctx.today()));
    let main = html! {
        div class="scroll pad" {
            div class="alone" {
                article class="card-ev card-ev--day" aria-label=(title) {
                    div class="card-ev__bar" { h2 { (title) } (close_link(ctx.l, &ctx.url(View::Month, ctx.day))) }
                    div class="card-ev__list" { (grid::day_rows(&ctx, &dates, ctx.day)) }
                }
            }
        }
    };
    page(&shell, &by, &ctx, &Place::Calendar(ctx.day), &title, &main)
}

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    c: String,
    #[serde(default)]
    p: String,
}

pub async fn search(
    shell: Shell,
    by: Signed,
    Query(q): Query<SearchQuery>,
    headers: HeaderMap,
) -> Response {
    let past = q.p == "past";
    let words = q.q.trim();
    let found = async {
        let ctx = Ctx::load(&shell, &by, &headers, None, None).await?;
        let found = if words.is_empty() {
            None
        } else {
            let search = Search {
                words: words.chars().take(200).collect(),
                cal: Some(q.c.clone()).filter(|c| !c.is_empty()),
                past,
            };
            Some(by.agenda.search(&by.user, &ctx.cals, search).await?)
        };
        Ok((ctx, found))
    };
    let (ctx, found) = match found.await {
        Ok(found) => found,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let main = html! {
        div class="scroll pad" {
            div class="wide" {
                h1 class="only-desk" { (t(l, "Search", "Recherche")) }
                form class="filters" action={ (HOME) "/search" } data-filters {
                    label class="search" { (icon("search")) input type="search" name="q" value=(words) maxlength="200" placeholder=(t(l, "Search events", "Chercher un événement")) aria-label=(t(l, "Search events", "Chercher un événement")) autofocus[words.is_empty()]; }
                    div class="select-wrap" {
                        select class="select" name="c" aria-label=(t(l, "Calendar", "Agenda")) {
                            option value="" { (t(l, "Every calendar", "Tous les agendas")) }
                            @for c in &ctx.cals { option value=(c.id) selected[c.id == q.c] { (c.name) } }
                        }
                    }
                    div class="select-wrap" {
                        select class="select" name="p" aria-label=(t(l, "Period", "Période")) {
                            option value="" { (t(l, "From today", "À partir d'aujourd'hui")) }
                            option value="past" selected[past] { (t(l, "Before today", "Avant aujourd'hui")) }
                        }
                    }
                    button class="btn btn--secondary" type="submit" { (t(l, "Search", "Chercher")) }
                }
                @match &found {
                    None => p class="muted" { (t(l, "Looks in titles, places, notes and guests.", "Cherche dans les titres, les lieux, les notes et les invités.")) },
                    Some(found) if found.how == How::Cut => (search_cut(l)),
                    Some(found) if found.list.is_empty() => (empty("search", t(l, "Nothing found. Try another word, or the other period.", "Rien trouvé. Essaie un autre mot, ou l'autre période."), &html! {})),
                    Some(found) => {
                        (searched_instead(l, words, found.how.instead()))
                        @if found.more { p class="muted small" { (t(l, "Only the first ones are shown.", "Seuls les premiers sont affichés.")) } }
                        (grid::by_day(&ctx, &found.list, None))
                    },
                }
            }
        }
    };
    page(
        &shell,
        &by,
        &ctx,
        &Place::Calendar(ctx.day),
        t(l, "Search", "Recherche"),
        &main,
    )
}

#[derive(Deserialize)]
pub struct LookQuery {
    c: String,
}

const fn shade_name(l: Lang, shade: Shade) -> &'static str {
    match shade {
        Shade::Solid => t(l, "Full", "Plein"),
        Shade::Mid => t(l, "Gray", "Gris"),
        Shade::Line => t(l, "Outline", "Contour"),
        Shade::Hatch => t(l, "Lines", "Rayures"),
        Shade::Dots => t(l, "Dots", "Points"),
        Shade::Soft => t(l, "Light", "Clair"),
    }
}

fn icon_name(l: Lang, name: &str) -> &'static str {
    match name {
        "user" => t(l, "Person", "Personne"),
        "house" => t(l, "House", "Maison"),
        "briefcase" => t(l, "Briefcase", "Mallette"),
        "graduation-cap" => t(l, "School", "École"),
        "dumbbell" => t(l, "Sport", "Sport"),
        "cake" => t(l, "Cake", "Gâteau"),
        "heart-pulse" => t(l, "Health", "Santé"),
        "users" => t(l, "People", "Groupe"),
        "gift" => t(l, "Gift", "Cadeau"),
        "book-open" => t(l, "Book", "Livre"),
        "soup" => t(l, "Meal", "Repas"),
        _ => t(l, "Star", "Étoile"),
    }
}

/// How one calendar looks, for this person only.
pub async fn look(
    shell: Shell,
    by: Signed,
    Query(q): Query<LookQuery>,
    headers: HeaderMap,
) -> Response {
    let ctx = match Ctx::load(&shell, &by, &headers, None, None).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let Some(cal) = ctx.cals.iter().find(|c| c.id == q.c) else {
        return failed(&shell, &by, Why::Gone);
    };
    let main = html! { div class="scroll pad" { div class="alone" { (look_card(&ctx, cal)) } } };
    page(
        &shell,
        &by,
        &ctx,
        &Place::Calendar(ctx.day),
        &cal.name,
        &main,
    )
}

fn look_card(ctx: &Ctx, cal: &Cal) -> Markup {
    let l = ctx.l;
    let choice = |shade: Shade, name: &str, on: bool, label: &str, body: &Markup| {
        html! { button class="sw" type="button" data-look=(json!({"cal": cal.id, "icon": name, "shade": shade})) aria-pressed=(if on { "true" } else { "false" }) aria-label=(label) title=(label) { (body) } }
    };
    html! {
        article class="card-ev opt" aria-label=(cal.name) data-again=(look_url(&cal.id)) {
            div class="card-ev__bar" { (close_link(l, HOME)) }
            div class="opt__head" { (grid::tile(cal, "tile--l")) h2 { (cal.name) } }
            p class="menu__label" { (t(l, "Shade", "Style")) }
            div class="sws" {
                @for shade in Shade::ALL {
                    (choice(shade, cal.icon, shade == cal.shade, shade_name(l, shade), &html! { span class={ "tile m-" (shade.name()) } { (icon(cal.icon)) } }))
                }
            }
            p class="menu__label" { (t(l, "Icon", "Icône")) }
            div class="sws" {
                @for name in ICONS { (choice(cal.shade, name, name == cal.icon, icon_name(l, name), &icon(name))) }
            }
            @if cal.group.is_some() { p class="muted small opt__note" { (t(l, "Only you see it like this.", "Toi seul le vois ainsi.")) } }
            div class="menu__sep" {}
            button class="menu__item" type="button" data-only=(cal.id) { (icon("eye")) (t(l, "Show only this one", "Afficher seulement celui-ci")) }
            a class="menu__item" href={ "/frontend/user/" (cal.id.replacen('/', "/calendar/", 1)) } data-out { (icon("settings")) (t(l, "More about this calendar", "Plus sur cet agenda")) }
        }
    }
}

pub async fn settings(shell: Shell, by: Signed, headers: HeaderMap) -> Response {
    let ctx = match Ctx::load(&shell, &by, &headers, None, None).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let prefs = ctx.prefs;
    let choice = |name: &str, label: &str, options: &[(i64, String)], on: Option<i64>| {
        html! {
            label class="setrow" {
                span class="setrow__text" { (label) }
                span class="select-wrap" {
                    select class="select" name=(name) {
                        @if on.is_some_and(|on| options.iter().all(|o| o.0 != on)) { option value=[on] selected { (on.unwrap_or_default()) " min" } }
                        @for (value, text) in options { option value=(if *value < 0 { String::new() } else { value.to_string() }) selected[on.unwrap_or(-1) == *value] { (text) } }
                    }
                }
            }
        }
    };
    let first = [0_usize, 6, 5].map(|d| {
        (
            i64::try_from(d).unwrap_or(0),
            words::capital(words::weekday(l, d)),
        )
    });
    let lengths = [15_i64, 30, 45, 60, 90, 120].map(|m| {
        let text = if m < 60 {
            format!("{m} minutes")
        } else {
            format!("{} h{}", m / 60, if m % 60 == 0 { "" } else { " 30" })
        };
        (m, text)
    });
    let mut reminders = vec![(-1_i64, t(l, "None", "Aucun").to_owned())];
    reminders.extend([0, 5, 10, 15, 30, 60, 1440].map(|m| (m, words::reminder(l, m, false))));
    let link = |s: Section, help: &str| {
        html! {
            a class="setrow" href=(s.url(&by.principal.id)) {
                (icon(s.icon()))
                span class="setrow__text" { span { (s.label(l)) } small { (help) } }
                (icon("chevron-right"))
            }
        }
    };
    let main = html! {
        div class="scroll" {
            div class="settings" {
                h1 { (t(l, "Calendar settings", "Réglages de l'agenda")) }
                form data-prefs {
                    section {
                        h2 { (t(l, "What you see", "Ce que tu vois")) }
                        (choice("week_start", t(l, "First day of the week", "Premier jour de la semaine"), &first, Some(i64::from(prefs.week_start))))
                        label class="setrow" { span class="setrow__text" { (t(l, "Week numbers", "Numéros des semaines")) } input type="checkbox" class="switch" name="week_numbers" checked[prefs.week_numbers]; }
                    }
                    section {
                        h2 { (t(l, "New events", "Nouveaux événements")) }
                        (choice("length", t(l, "Length", "Durée"), &lengths, Some(i64::from(prefs.length))))
                        (choice("reminder", t(l, "Reminder", "Rappel"), &reminders, prefs.reminder.map(i64::from)))
                    }
                }
                section {
                    h2 { (t(l, "Calendars and devices", "Agendas et appareils")) }
                    (link(Section::Calendars, t(l, "Add, subscribe, import and export", "Ajouter, s'abonner, importer et exporter")))
                    (link(Section::Books, t(l, "Add, import and export", "Ajouter, importer et exporter")))
                    (link(Section::Devices, t(l, "Connect a phone or a computer", "Connecter un téléphone ou un ordinateur")))
                    (link(Section::Trash, t(l, "Bring back a calendar or an event", "Récupérer un agenda ou un événement")))
                }
            }
        }
    };
    let title = t(l, "Calendar settings", "Réglages de l'agenda");
    page(&shell, &by, &ctx, &Place::Settings, title, &main)
}

/// That the mail came from someone else than the organizer it names.
pub fn sent_by(l: Lang, address: &str) -> Markup {
    html! { (t(l, "It was sent by someone else than the organizer: ", "Elle a été envoyée par une autre personne que l'organisateur : ")) (address) }
}

fn invitation(ctx: &Ctx, i: &Invitation) -> Markup {
    let l = ctx.l;
    let day = i.start.date();
    let title = grid::title(l, &i.title);
    let answers = [
        ("yes", t(l, "Yes", "Oui")),
        ("maybe", t(l, "Maybe", "Peut-être")),
        ("no", t(l, "No", "Non")),
    ];
    html! {
        article class="invite" data-id=(i.id) data-title=(title) data-who=(i.address) {
            div class="invite__date" aria-hidden="true" {
                span class="tiny strong" { (words::weekday_short(l, words::of(day))) }
                span class="dnum--xl" { (chrono::Datelike::day(&day)) }
                span class="tiny muted" { (words::day_month(l, day).split_once(' ').map_or("", |m| m.1)) }
            }
            div class="invite__b" {
                h2 { (title) }
                p class="muted small" {
                    (words::span(l, i.start, i.end, i.days, ctx.today()))
                    @if i.repeats { " · " (t(l, "repeats", "se répète")) }
                    @if !i.place.is_empty() { " · " (i.place) }
                }
                p class="small" { (t(l, "From", "De")) " " (i.from) @if i.from != i.address { ", " (i.address) } }
                @if let Some(by) = &i.sent_by { p class="small invite__free" { (icon("triangle-exclamation-point")) (sent_by(l, by)) } }
                @if !i.verified { p class="small invite__free" { (icon("triangle-exclamation-point")) (t(l, "Nothing proves that this mail came from them.", "Rien ne prouve que ce mail vient de cette personne.")) } }
                @if i.changes { p class="small invite__free" { (icon("info")) (t(l, "You have this event already, and it changes.", "Tu as déjà cet événement, et il change.")) } }
                @else if let Some(meets) = &i.meets { p class="small invite__free" { (icon("circle-exclamation-point")) (t(l, "At the same time as ", "En même temps que ")) (grid::title(l, meets)) } }
                @else if i.days.is_none() { p class="small invite__free" { (icon("circle-check")) (t(l, "You are free then", "Tu es libre à ce moment")) } }
                div class="invite__a" {
                    @if i.answerable {
                        div class="vseg vseg--answer" role="group" aria-label=(t(l, "Will you come?", "Tu viens ?")) {
                            @for (value, label) in answers { button type="button" data-answer=(value) { (label) } }
                        }
                    } @else {
                        p class="muted small" { (t(l, "This one can only be answered from your mail.", "On ne peut répondre à celle-ci que depuis tes mails.")) }
                    }
                    a class="btn btn--ghost btn--s" href=(ctx.url(View::Day, day)) { (t(l, "See the day", "Voir le jour")) }
                }
            }
        }
    }
}

pub async fn invitations(shell: Shell, by: Signed, headers: HeaderMap) -> Response {
    let ctx = match Ctx::load(&shell, &by, &headers, None, None).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let list = by.agenda.invitations(&by.user).await;
    let main = html! {
        div class="scroll pad" {
            div class="narrow" {
                h1 { "Invitations" }
                @match &list {
                    Err(why) => (empty("mail", why.text(l), &html! {})),
                    Ok(list) => {
                        p class="muted" { (t(l, "They come from your mail. Your answer goes to the organizer.", "Elles viennent de tes mails. Ta réponse va à la personne qui organise.")) }
                        @if list.partial { p class="muted small" { (t(l, "Some of your mail could not be read, so one may be missing.", "Une partie de tes mails n'a pas pu être lue, il peut en manquer.")) } }
                        @if list.open.is_empty() { (empty("mail-question-mark", t(l, "No invitation waits for an answer.", "Aucune invitation n'attend de réponse."), &html! {})) }
                        @for i in &list.open { (invitation(&ctx, i)) }
                    },
                }
            }
        }
    };
    page(&shell, &by, &ctx, &Place::Invitations, "Invitations", &main)
}

/// How many invitations wait, for the menus.
pub async fn waiting(shell: Shell, by: Signed) -> Response {
    match by.agenda.waiting(&by.user).await {
        Ok(waiting) => Json(json!({ "waiting": waiting })).into_response(),
        Err(e) => refused(shell.lang(), e),
    }
}

#[derive(Deserialize)]
pub struct PeopleQuery {
    q: String,
}

/// Contacts whose name or address matches, to invite them.
pub async fn people(shell: Shell, by: Signed, Query(q): Query<PeopleQuery>) -> Response {
    let words = q.q.trim();
    if words.is_empty() || words.chars().count() > 100 {
        return Json(json!([])).into_response();
    }
    match by.agenda.people(&by.user, words).await {
        Ok(people) => Json(people).into_response(),
        Err(e) => refused(shell.lang(), e),
    }
}
