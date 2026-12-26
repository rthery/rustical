//! The birthdays, the contacts that look like one person, the settings and the trash.

use axum::extract::Query;
use axum::response::Response;
use maud::{Html as Markup, html};
use rustical_penates::contacts::{Alike, Double, Person, Ref, Why, same_number};
use serde::Deserialize;
use serde_json::json;

use super::super::agenda::words;
use super::super::{Section, empty, icon, plural, since, t};
use super::list::job_at;
use super::one::{next, today};
use super::{
    Ctx, HOME, Place, Shell, Signed, book_select, error_line, failed, head, letters, mail_to, page,
    picture, url,
};

pub async fn birthdays(shell: Shell, by: Signed) -> Response {
    let (ctx, today) = match tokio::try_join!(Ctx::load(&shell, &by), today(&by)) {
        Ok(loaded) => loaded,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let known = ctx.people.list.iter();
    let mut list: Vec<_> = known
        .filter_map(|p| next(p.birthday?, today).map(|(day, age)| (day, age, p)))
        .collect();
    list.sort_by_key(|(day, ..)| *day);
    let soon = |days: i64| match days {
        0 => t(l, "today", "aujourd'hui").to_owned(),
        1 => t(l, "tomorrow", "demain").to_owned(),
        n if n <= 31 => format!("{} {n} {}", t(l, "in", "dans"), t(l, "days", "jours")),
        _ => String::new(),
    };
    let title = t(l, "Birthdays", "Anniversaires");
    let count = plural(
        l,
        list.len(),
        t(l, "known", "connu"),
        t(l, "known", "connus"),
    );
    let main = html! {
        (head(title, &count, &html! {}))
        div class="scroll pad" {
            div class="narrow2" {
                @if list.is_empty() { (empty("cake", t(l, "No birthday yet. Add one on a contact's page.", "Pas encore d'anniversaire. Ajoute-en un sur la page d'un contact."), &html! {})) }
                @for month in list.chunk_by(|a, b| words::month_year(l, a.0) == words::month_year(l, b.0)) {
                    h2 class="plet" { (words::month_year(l, month[0].0)) }
                    @for (day, age, p) in month {
                        @let age = age.map(|a| plural(l, usize::try_from(a).unwrap_or(0), t(l, "year", "an"), t(l, "years", "ans")));
                        @let detail: Vec<String> = age.into_iter().chain([soon((*day - today).num_days())]).filter(|s| !s.is_empty()).collect();
                        div class="bdrow" {
                            span class="bdrow__d" { strong class="tnum" { (chrono::Datelike::day(day)) } span class="tiny muted" { (words::weekday_short(l, words::of(*day))) } }
                            (picture(p, "avatar--m"))
                            span class="bdrow__n" { a class="prow__b ell" href=(url("contact", &p.at)) { (p.name) } span class="muted small" { (detail.join(", ")) } }
                            @if let Some(e) = p.emails.first() { a class="icon-btn" href=(mail_to([e.as_str()])) aria-label={ (t(l, "Write to", "Écrire à")) " " (p.name) } data-tooltip=(t(l, "Write", "Écrire")) { (icon("mail")) } }
                        }
                    }
                }
            }
        }
    };
    page(&shell, &by, &ctx, Place::Birthdays, title, "", &main)
}

#[derive(Deserialize)]
pub struct DoubleQuery {
    c: Option<String>,
    o: Option<String>,
    /// The second one, for two chosen contacts.
    c2: Option<String>,
    o2: Option<String>,
}

fn one_side(ctx: &Ctx, p: &Person) -> Markup {
    html! {
        div class="dup__p" {
            div class="dup__h" { (picture(p, "avatar--m")) div { a class="prow__b" href=(url("contact", &p.at)) { (p.name) } div class="muted tiny" { (ctx.book_name(&p.at.book)) } } }
            @for v in p.emails.iter().chain(&p.phones) { div class="small dup__v" { (v) } }
            @let job = job_at(p);
            @if !job.is_empty() { div class="small dup__v" { (job) } }
        }
    }
}

/// Two contacts, and the question before they are merged.
fn pair(ctx: &Ctx, i: usize, d: &Double, chosen: bool) -> Markup {
    let l = ctx.l;
    let why = match d.why {
        Alike::Phone => t(l, "Same phone number", "Même numéro"),
        Alike::Email => t(l, "Same email", "Même email"),
        Alike::Name => t(l, "Same name", "Même nom"),
    };
    let data = json!({
        "one": d.one.at, "one_tag": d.one.tag, "two": d.two.at, "two_tag": d.two.tag,
    })
    .to_string();
    let mut kept: Vec<(&str, &str)> = Vec::new();
    for p in [&d.one, &d.two] {
        let rows = p.emails.iter().map(|v| ("mail", v));
        let rows = rows.chain(p.phones.iter().map(|v| ("phone", v)));
        let rows = rows.chain([("building", &p.org)]);
        for (glyph, v) in rows.chain(p.groups.iter().map(|v| ("tag", v))) {
            let known = |(_, k): &(&str, &str)| {
                k.eq_ignore_ascii_case(v) || glyph == "phone" && same_number(k, v)
            };
            if !v.is_empty() && !kept.iter().any(known) {
                kept.push((glyph, v));
            }
        }
    }
    let id = format!("merge-{i}");
    let name = |second: bool, p: &Person| {
        html! { label class="optrow" { input type="radio" class="radio" name="name" value=(if second { "two" } else { "one" }) checked[!second]; span { (p.name) } } }
    };
    html! {
        article class="dup" data-pair=(data) {
            @if !chosen { p class="small muted" { (why) } }
            div class="dup__c" { (one_side(ctx, &d.one)) (one_side(ctx, &d.two)) }
            div class="dup__a" {
                @if !chosen { button class="btn btn--ghost btn--s" type="button" data-act="apart" { (t(l, "Not the same person", "Pas la même personne")) } }
                button class="btn btn--primary btn--s" type="button" data-act="merge" { (t(l, "Merge", "Fusionner")) }
            }
            dialog class="dialog confirm" aria-labelledby=(id) {
                form {
                    h2 class="dialog__title" id=(id) { (t(l, "Merge into one contact", "Fusionner en un contact")) }
                    p class="field__label" { (t(l, "Name to keep", "Nom à garder")) }
                    div { (name(false, &d.one)) @if d.one.name != d.two.name { (name(true, &d.two)) } }
                    p class="field__label" { (t(l, "Everything else is kept", "Tout le reste est gardé")) }
                    div { @for (glyph, v) in kept { div class="mline" { (icon(glyph)) span { (v) } } } }
                    @if d.one.at.book != d.two.at.book { p class="muted small" { (t(l, "It stays in the address book", "Il reste dans le carnet")) " " (ctx.book_name(&d.one.at.book)) "." } }
                    (error_line())
                    div class="dialog__actions" {
                        button class="btn btn--ghost" type="button" data-close { (t(l, "Cancel", "Annuler")) }
                        button class="btn btn--primary" type="submit" { (icon("merge")) (t(l, "Merge", "Fusionner")) }
                    }
                }
            }
        }
    }
}

pub async fn doubles(shell: Shell, by: Signed, Query(q): Query<DoubleQuery>) -> Response {
    let at =
        |c: Option<String>, o: Option<String>| c.zip(o).map(|(book, object)| Ref { book, object });
    let chosen = at(q.c, q.o).zip(at(q.c2, q.o2));
    let loaded = async {
        let ctx = Ctx::load(&shell, &by).await?;
        let list = match &chosen {
            Some((one, two)) => {
                let open = |r: &Ref| {
                    let found = ctx.people.list.iter().find(|p| p.at == *r);
                    found.cloned().ok_or(Why::Gone)
                };
                let (one, two) = (open(one)?, open(two)?);
                let why = Alike::Name;
                vec![Double { why, one, two }]
            }
            None => by.contacts.doubles(&by.user).await?,
        };
        Ok((ctx, list))
    };
    let (ctx, list) = match loaded.await {
        Ok(loaded) => loaded,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let title = if chosen.is_some() {
        t(l, "Merge two contacts", "Fusionner deux contacts")
    } else {
        t(l, "Merge doubles", "Fusionner les doublons")
    };
    let count = if chosen.is_some() || list.is_empty() {
        String::new()
    } else {
        plural(
            l,
            list.len(),
            t(
                l,
                "pair looks like the same person",
                "paire semble être la même personne",
            ),
            t(
                l,
                "pairs look like the same person",
                "paires semblent être la même personne",
            ),
        )
    };
    let all = t(l, "Merge all", "Tout fusionner");
    let actions = html! {
        @if list.len() > 1 { button class="btn btn--secondary" type="button" data-act="merge-all" { (icon("merge")) (all) } }
    };
    let main = html! {
        (head(title, &count, &actions))
        div class="scroll pad" {
            div class="narrow2" {
                @if list.is_empty() {
                    (empty("circle-check", t(l, "No double left. New contacts are looked at too.", "Plus de doublon. Les nouveaux contacts sont regardés aussi."), &html! {
                        a class="btn btn--secondary" href=(HOME) { (t(l, "Back to the contacts", "Retour aux contacts")) }
                    }))
                }
                @for (i, d) in list.iter().enumerate() { (pair(&ctx, i, d, chosen.is_some())) }
            }
        }
        @if list.len() > 1 {
            dialog class="dialog confirm" id="merge-all" aria-labelledby="merge-all-title" {
                form {
                    h2 class="dialog__title" id="merge-all-title" { (all) }
                    p { (plural(l, list.len(), t(l, "pair becomes one contact.", "paire devient un contact."), t(l, "pairs become one contact each.", "paires deviennent un contact chacune."))) " " (t(l, "Each keeps the name on the left and everything else from both.", "Chacun garde le nom de gauche et tout le reste des deux.")) }
                    (error_line())
                    div class="dialog__actions" {
                        button class="btn btn--ghost" type="button" data-close { (t(l, "Cancel", "Annuler")) }
                        button class="btn btn--primary" type="submit" { (icon("merge")) (all) }
                    }
                }
            }
        }
    };
    page(&shell, &by, &ctx, Place::Doubles, title, "", &main)
}

pub async fn settings(shell: Shell, by: Signed) -> Response {
    let ctx = match Ctx::load(&shell, &by).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let link = |href: &str, glyph: &str, label: &str, help: &str| {
        html! {
            a class="setrow" href=(href) {
                (icon(glyph))
                span class="setrow__text" { span { (label) } small { (help) } }
                (icon("chevron-right"))
            }
        }
    };
    let title = t(l, "Contacts settings", "Réglages des contacts");
    let old = |s: Section| s.url(&by.principal.id);
    let main = html! {
        div class="scroll" {
            div class="settings" {
                h1 { (title) }
                form data-prefs {
                    section {
                        h2 { (t(l, "What you see", "Ce que tu vois")) }
                        label class="setrow" {
                            span class="setrow__text" { (t(l, "Sorted by", "Triés par")) }
                            span class="select-wrap" {
                                select class="select" name="by_last" {
                                    option value="" { (t(l, "First name", "Prénom")) }
                                    option value="1" selected[ctx.prefs.by_last] { (t(l, "Last name", "Nom")) }
                                }
                            }
                        }
                        @if !ctx.books.is_empty() {
                            div class="setrow" { span class="setrow__text" { (t(l, "New contacts go to", "Les nouveaux contacts vont dans")) } (book_select(&ctx, "book", &ctx.prefs.book)) }
                        }
                    }
                }
                section {
                    h2 { (t(l, "Address books and devices", "Carnets et appareils")) }
                    (link(&old(Section::Books), "book-user", t(l, "Address books", "Carnets d'adresses"), t(l, "Add, import, export, and the birthday calendar", "Ajouter, importer, exporter, et l'agenda des anniversaires")))
                    (link(&old(Section::Devices), "tablet-smartphone", t(l, "Devices", "Appareils"), t(l, "Connect a phone or a computer", "Connecter un téléphone ou un ordinateur")))
                    (link(&format!("{HOME}/trash"), "trash", t(l, "Deleted contacts", "Contacts supprimés"), t(l, "Bring back a contact", "Récupérer un contact")))
                }
            }
        }
    };
    page(&shell, &by, &ctx, Place::Settings, title, "", &main)
}

pub async fn trash(shell: Shell, by: Signed) -> Response {
    let loaded = tokio::try_join!(Ctx::load(&shell, &by), by.contacts.trash(&by.user));
    let (ctx, list) = match loaded {
        Ok(loaded) => loaded,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    let title = t(l, "Deleted contacts", "Contacts supprimés");
    let main = html! {
        (head(title, "", &html! {}))
        div class="scroll pad" {
            div class="narrow2" {
                @if list.is_empty() { (empty("trash", t(l, "Nothing here.", "Rien ici."), &html! {})) }
                @for c in &list {
                    div class="bdrow" data-ref=(json!({"c": c.at.book, "o": c.at.object})) data-name=(c.name) {
                        (letters(&c.name))
                        span class="bdrow__n" { span class="ell" { (c.name) } span class="muted small" { (t(l, "Deleted", "Supprimé")) " " (since(l, c.deleted.and_utc())) ", " (ctx.book_name(&c.at.book)) } }
                        button class="btn btn--secondary btn--s" type="button" data-act="restore" { (t(l, "Restore", "Restaurer")) }
                    }
                }
            }
        }
    };
    page(&shell, &by, &ctx, Place::Settings, title, "", &main)
}
