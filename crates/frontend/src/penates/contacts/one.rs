//! A contact's page, its photo, what is planned with this person, and the files to download.

use axum::extract::Query;
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, NaiveDate, Utc};
use http::{HeaderMap, HeaderValue, StatusCode, header};
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_penates::agenda::{How, Search};
use rustical_penates::contacts::{Birthday, Detail, Item, Kind, Other, Ref, Why};
use serde::Deserialize;

use super::super::agenda::{self, words};
use super::super::{icon, t};
use super::list::{job_at, star};
use super::{
    Ctx, HOME, Place, Shell, Signed, call, data, failed, from_contact, group_url, mail_to, menu,
    menu_button, menu_link, page, picture, refused, safe, url,
};

/// Events shown beside a contact.
const COMING: usize = 5;

#[derive(Deserialize)]
pub struct ContactQuery {
    c: String,
    o: String,
}

impl From<ContactQuery> for Ref {
    fn from(q: ContactQuery) -> Self {
        Self {
            book: q.c,
            object: q.o,
        }
    }
}

pub const fn kind_name(l: Lang, kind: Kind) -> &'static str {
    match kind {
        Kind::Home => t(l, "Home", "Domicile"),
        Kind::Work => t(l, "Work", "Travail"),
        Kind::Mobile => t(l, "Mobile", "Mobile"),
        Kind::Other => t(l, "Other", "Autre"),
    }
}

fn kind_of<T>(l: Lang, item: &Item<T>) -> &str {
    let named = item.label.as_deref();
    named.unwrap_or_else(|| match item.kind {
        Kind::Other => "",
        kind => kind_name(l, kind),
    })
}

/// A field of another app in words, or its own name.
pub fn field_name(l: Lang, name: &str) -> String {
    match name {
        "NICKNAME" => t(l, "nickname", "surnom").to_owned(),
        "URL" => t(l, "website", "site web").to_owned(),
        "ROLE" => t(l, "role", "fonction").to_owned(),
        "ANNIVERSARY" | "X-ANNIVERSARY" | "X-ABDATE" => t(l, "a date", "une date").to_owned(),
        "RELATED" | "X-ABRELATEDNAMES" => t(l, "a relative", "un proche").to_owned(),
        "IMPP" | "X-SOCIALPROFILE" | "X-JABBER" | "X-SKYPE" => {
            t(l, "a chat or social account", "un compte de messagerie").to_owned()
        }
        "PHOTO" | "LOGO" => t(l, "an image", "une image").to_owned(),
        "BDAY" => t(l, "another birthday", "un autre anniversaire").to_owned(),
        "NOTE" => t(l, "another note", "une autre note").to_owned(),
        "KEY" => t(l, "a key", "une clé").to_owned(),
        "GENDER" => t(l, "gender", "genre").to_owned(),
        "LANG" | "X-LANGUAGE" => t(l, "language", "langue").to_owned(),
        "GEO" => t(l, "position", "position").to_owned(),
        "TZ" => t(l, "time zone", "fuseau horaire").to_owned(),
        other => other.to_owned(),
    }
}

fn is_web(text: &str) -> bool {
    let start = |p: &str| {
        text.get(..p.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(p))
    };
    start("https://") || start("http://")
}

fn line(glyph: &str, main: &Markup, detail: &str, end: &Markup) -> Markup {
    html! {
        div class="cline" {
            (icon(glyph))
            div class="cline__t" { span class="cline__v" { (main) } @if !detail.is_empty() { span class="muted small" { (detail) } } }
            (end)
        }
    }
}

fn copy(label: &str, value: &str) -> Markup {
    html! { button class="icon-btn" type="button" data-act="copy" data-value=(value) aria-label=(label) data-tooltip=(label) { (icon("copy")) } }
}

/// The next birthday from `today`, and the age then.
pub fn next(b: Birthday, today: NaiveDate) -> Option<(NaiveDate, Option<i32>)> {
    let on = |year: i32| {
        // 29 February is kept the day before in the other years.
        NaiveDate::from_ymd_opt(year, b.month, b.day)
            .or_else(|| NaiveDate::from_ymd_opt(year, b.month, b.day.checked_sub(1)?))
    };
    let this = on(today.year())?;
    let day = if this < today {
        on(today.year() + 1)?
    } else {
        this
    };
    let age = b
        .year
        .map(|y| day.year() - y)
        .filter(|a| (0..=130).contains(a));
    Some((day, age))
}

fn birthday(l: Lang, b: Birthday, today: NaiveDate) -> Markup {
    let day = NaiveDate::from_ymd_opt(b.year.unwrap_or(2000), b.month, b.day).unwrap_or(today);
    let year = b.year.map_or_else(String::new, |y| format!(" {y}"));
    let text = format!("{} {}{year}", words::number(l, day), words::month(l, day));
    let detail = match next(b, today) {
        Some((day, _)) if day == today => t(l, "Today", "Aujourd'hui").to_owned(),
        Some((day, Some(age))) => {
            let on = words::long(l, day, today);
            match l {
                Lang::En => format!("{age} on {on}"),
                Lang::Fr => format!("{age} ans le {on}"),
            }
        }
        Some((day, None)) => words::capital(&words::long(l, day, today)),
        None => String::new(),
    };
    line("cake", &html! { (text) }, &detail, &html! {})
}

fn quick(l: Lang, d: &Detail) -> Markup {
    let p = &d.person;
    let action = |glyph: &str, label: &str, href: &str| {
        html! { a href=(href) { span { (icon(glyph)) } (label) } }
    };
    let place = d.addresses.first().map(|a| a.value.line());
    html! {
        div class="cquick" {
            @if let Some(e) = p.emails.first() { (action("mail", t(l, "Write", "Écrire"), &mail_to([e.as_str()]))) }
            @if let Some(n) = p.phones.first() {
                (action("phone", t(l, "Call", "Appeler"), &call("tel", n)))
                (action("message-square", "Message", &call("sms", n)))
            }
            @if !p.emails.is_empty() { (action("calendar-plus", t(l, "Invite", "Inviter"), &format!("{}/new?wb={}&wo={}", agenda::HOME, safe(&p.at.book), safe(&p.at.object)))) }
            @if let Some(place) = place {
                a href={ "https://www.openstreetmap.org/search?query=" (safe(&place)) } target="_blank" rel="noopener noreferrer" { span { (icon("map-pin")) } (t(l, "Map", "Carte")) }
            }
        }
    }
}

fn details(l: Lang, d: &Detail, today: NaiveDate) -> Markup {
    let shown = |o: &&Other| o.text.is_some() && matches!(o.name.as_str(), "NICKNAME" | "URL");
    html! {
        section class="cbox" {
            h2 { (t(l, "Contact details", "Coordonnées")) }
            @for e in &d.emails { (line("mail", &html! { a class="link link--nav" href=(mail_to([e.value.as_str()])) { (e.value) } }, kind_of(l, e), &copy(t(l, "Copy the address", "Copier l'adresse"), &e.value))) }
            @for n in &d.phones { (line("phone", &html! { a class="link link--nav tnum" href=(call("tel", &n.value)) { (n.value) } }, kind_of(l, n), &copy(t(l, "Copy the number", "Copier le numéro"), &n.value))) }
            @for a in &d.addresses { @let text = a.value.line(); (line("map-pin", &html! { (text) }, kind_of(l, a), &copy(t(l, "Copy the address", "Copier l'adresse"), &text))) }
            @if let Some(b) = d.person.birthday { (birthday(l, b, today)) }
            @if let Some(b) = &d.odd_birthday { (line("cake", &html! { (b) }, t(l, "Birthday", "Anniversaire"), &html! {})) }
            @for o in d.others.iter().filter(shown) {
                @let text = o.text.as_deref().unwrap_or_default();
                @let name = words::capital(&field_name(l, &o.name));
                @if o.name == "NICKNAME" { (line("user", &html! { (text) }, &name, &html! {})) }
                @else if is_web(text) { (line("globe", &html! { a class="link link--nav" href=(text) target="_blank" rel="noopener noreferrer" { (text) } }, &name, &html! {})) }
                @else { (line("globe", &html! { (text) }, &name, &html! {})) }
            }
            @if !d.note.is_empty() { (line("file-text", &html! { span class="cnote" { (d.note) } }, "Note", &html! {})) }
            @if d.person.birthday.is_none() && d.odd_birthday.is_none() && d.note.is_empty() {
                a class="btn btn--ghost btn--s" href=(url("edit", &d.person.at)) { (icon("plus")) (t(l, "Add a birthday or a note", "Ajouter un anniversaire ou une note")) }
            }
        }
    }
}

pub async fn today(by: &Signed) -> Result<NaiveDate, Why> {
    let zone = by.agenda.zone(&by.user).await.map_err(|_| Why::Internal)?;
    Ok(Utc::now().with_timezone(&zone).date_naive())
}

pub async fn contact(shell: Shell, by: Signed, Query(q): Query<ContactQuery>) -> Response {
    let at = Ref::from(q);
    let opened = async {
        tokio::try_join!(
            Ctx::load(&shell, &by),
            by.contacts.open(&by.user, &at),
            today(&by)
        )
    };
    let (ctx, d, today) = match opened.await {
        Ok(opened) => opened,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let p = &d.person;
    let mut work = d.departments.clone();
    work.insert(0, job_at(p));
    work.retain(|w| !w.is_empty());
    let first = if d.first.is_empty() {
        &p.name
    } else {
        &d.first
    };
    let more = menu(
        l,
        "contact-menu",
        &html! {
            (menu_button("tags", t(l, "Groups", "Groupes"), "groups"))
            (menu_link("download", t(l, "Export", "Exporter"), &url("export", &p.at)))
            (menu_button("merge", t(l, "Merge with another contact", "Fusionner avec un autre contact"), "merge-with"))
            div class="menu__sep" {}
            (menu_button("trash", t(l, "Delete", "Supprimer"), "delete"))
        },
    );
    let main = html! {
        div class="scroll" data-ref=(data(p)) data-g=(serde_json::json!(p.groups)) data-name=(p.name) {
            div class="cbarline" {
                a class="icon-btn" href=(HOME) data-back aria-label=(t(l, "Back to the list", "Retour à la liste")) { (icon("arrow-left")) }
                span class="bar__end" {
                    a class="btn btn--primary" href=(url("edit", &p.at)) data-key="e" { (icon("pencil")) (t(l, "Edit", "Modifier")) }
                    (star(&ctx, p))
                    (more)
                }
            }
            div class="cpage" {
                header class="chead" {
                    (picture(p, "avatar--xl"))
                    div {
                        h1 { (p.name) }
                        @if !work.is_empty() { p class="muted" { (work.join(", ")) } }
                        @if !p.groups.is_empty() { div class="chips" { @for g in ctx.people.groups.iter().filter(|g| p.groups.contains(&g.name)) { a class="tagchip" href=(group_url(g)) { (g.name) } } } }
                    }
                }
                (quick(l, &d))
                div class="cgrid" {
                    (details(l, &d, today))
                    section class="cbox" {
                        h2 { (t(l, "With", "Avec")) " " (first) }
                        div data-with=(url("with", &p.at)) aria-busy="true" { p class="muted small" { (t(l, "Looking in the calendar…", "Recherche dans l'agenda…")) } }
                    }
                }
                @if ctx.books.len() > 1 { p class="muted small" { (t(l, "In the address book ", "Dans le carnet ")) (ctx.book_name(&p.at.book)) } }
            }
        }
    };
    page(&shell, &by, &ctx, Place::List, &p.name, "", &main)
}

/// The next events with this person, which the script puts in the page once it is open.
pub async fn with(shell: Shell, by: Signed, Query(q): Query<ContactQuery>) -> Response {
    let l = shell.lang();
    let at = Ref::from(q);
    let (d, today) = match tokio::try_join!(by.contacts.open(&by.user, &at), today(&by)) {
        Ok(opened) => opened,
        Err(e) => return refused(l, e),
    };
    let mut words_of: Vec<String> = d.person.emails.iter().take(2).cloned().collect();
    // A name of one word would find other people.
    if d.person.name.contains(' ') {
        words_of.push(d.person.name.clone());
    }
    let found = async {
        let cals = by.agenda.calendars(&by.user).await?;
        let mut all = Vec::new();
        for words in words_of {
            let search = Search {
                words,
                cal: None,
                past: false,
            };
            let found = by.agenda.search(&by.user, &cals, search).await?;
            // Other words are somebody else.
            if found.how != How::Typed {
                continue;
            }
            for d in found.list {
                // The birthday is on the page already.
                if !cals[d.cal].birthdays
                    && !all.iter().any(|a: &rustical_penates::agenda::Date| {
                        (a.cal, &a.object, &a.key) == (d.cal, &d.object, &d.key)
                    })
                {
                    all.push(d);
                }
            }
        }
        all.sort_by_key(|d| d.start);
        all.truncate(COMING);
        Ok::<_, rustical_penates::agenda::Why>((cals, all))
    };
    let Ok((cals, all)) = found.await else {
        return refused(l, Why::Internal);
    };
    let body = html! {
        @for d in &all {
            a class="cline" href=(agenda::event_url("event", &cals[d.cal].id, &d.object, &d.key)) {
                (icon("calendar-days"))
                div class="cline__t" { span { (agenda::title(l, &d.title)) } span class="muted small" { (words::when(l, d, today)) } }
            }
        }
        @if all.is_empty() { p class="muted small" { (t(l, "Nothing planned in the calendar.", "Rien de prévu dans l'agenda.")) } }
    };
    axum::response::Html(body.into_string()).into_response()
}

pub async fn photo(
    shell: Shell,
    by: Signed,
    headers: HeaderMap,
    Query(q): Query<ContactQuery>,
) -> Response {
    // Kept, and asked again each time: a session that ended shows it no more.
    const KEEP: &str = "private, no-cache";
    let seen = headers.get(header::IF_NONE_MATCH);
    let seen = seen.and_then(|v| v.to_str().ok()).unwrap_or_default();
    let seen = seen.trim_start_matches("W/").trim_matches('"');
    match by.contacts.photo(&by.user, &q.into(), seen).await {
        Ok(Some(photo)) => {
            let mut res = from_contact(photo.mime, KEEP, photo.bytes);
            if let Ok(tag) = HeaderValue::try_from(format!("\"{}\"", photo.tag)) {
                res.headers_mut().insert(header::ETAG, tag);
            }
            res
        }
        Ok(None) => {
            let keep = [(header::CACHE_CONTROL, KEEP)];
            (StatusCode::NOT_MODIFIED, keep).into_response()
        }
        Err(e) => refused(shell.lang(), e),
    }
}

#[derive(Deserialize)]
pub struct ExportQuery {
    c: Option<String>,
    o: Option<String>,
}

/// One contact, or all of them.
pub async fn export(shell: Shell, by: Signed, Query(q): Query<ExportQuery>) -> Response {
    let at = q.c.zip(q.o).map(|(book, object)| Ref { book, object });
    match by.contacts.export(&by.user, at.as_ref()).await {
        Ok(vcf) => {
            let mut res = from_contact("text/vcard; charset=utf-8", "private, no-store", vcf);
            let name = if at.is_some() {
                "attachment; filename=\"contact.vcf\""
            } else {
                "attachment; filename=\"contacts.vcf\""
            };
            let name = HeaderValue::from_static(name);
            res.headers_mut().insert(header::CONTENT_DISPOSITION, name);
            res
        }
        Err(e) => failed(&shell, &by, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn birthdays_come_back_every_year() {
        let on = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let b = |year, month, day| Birthday { year, month, day };
        let today = on(2026, 12, 26);
        assert_eq!(next(b(Some(1990), 12, 26), today), Some((today, Some(36))));
        assert_eq!(
            next(b(Some(1990), 12, 25), today),
            Some((on(2027, 12, 25), Some(37)))
        );
        assert_eq!(next(b(None, 1, 2), today), Some((on(2027, 1, 2), None)));
        assert_eq!(
            next(b(Some(1992), 2, 29), today),
            Some((on(2027, 2, 28), Some(35)))
        );
        assert_eq!(
            next(b(Some(1992), 2, 29), on(2028, 1, 1)),
            Some((on(2028, 2, 29), Some(36)))
        );
        assert_eq!(
            next(b(Some(1604), 1, 2), today),
            Some((on(2027, 1, 2), None))
        );
    }

    #[test]
    fn numbers_are_safe_in_an_address() {
        assert_eq!(call("tel", "+44 (0)7700 900-136"), "tel:+4407700900136");
        assert_eq!(call("sms", "*31#\"><x"), "sms:*31%23");
        assert_eq!(
            mail_to(["a@b.c?bcc=x", "d@e.f"]),
            "mailto:a%40b%2Ec%3Fbcc%3Dx,d%40e%2Ef"
        );
    }
}
