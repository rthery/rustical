//! Everyone, a group, a search, and the people to choose from.

use axum::extract::Query;
use axum::response::Response;
use maud::{Html as Markup, html};
use penates_ui::components::{search_cut, searched_instead};
use rustical_penates::contacts::{Group, How, Person};
use serde::Deserialize;

use super::super::{icon, t};
use super::{
    Ctx, HOME, Place, Shell, Signed, data, failed, head, icon_button, mail_to, menu, menu_button,
    menu_link, page, people_count, picture, safe, url,
};

#[derive(Deserialize)]
pub struct ListQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    g: String,
}

/// The company, unless it is the name already.
fn org_of(p: &Person) -> &str {
    if p.org == p.name { "" } else { &p.org }
}

/// "Buyer, Quay Books".
pub fn job_at(p: &Person) -> String {
    let parts = [p.job.as_str(), org_of(p)];
    let parts: Vec<&str> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    parts.join(", ")
}

fn row(ctx: &Ctx, p: &Person) -> Markup {
    let l = ctx.l;
    let open = url("contact", &p.at);
    let first = |list: &[String]| list.first().cloned().unwrap_or_default();
    let small = [org_of(p).to_owned(), first(&p.phones), first(&p.emails)];
    let small = small.iter().find(|s| !s.is_empty());
    html! {
        div class="prow" data-ref=(data(p)) data-g=(serde_json::json!(p.groups)) data-mail=[p.emails.first()] {
            span class="prow__pic" { (picture(p, "")) input type="checkbox" class="checkbox" data-pick aria-label={ (t(l, "Select", "Sélectionner")) " " (p.name) }; }
            span class="prow__n" {
                a class="prow__b ell" href=(open) { (p.name) }
                @if let Some(small) = small { span class="only-phone muted small ell" { (small) } }
            }
            span class="ell only-desk" { @if let Some(e) = p.emails.first() { (e) } }
            span class="tnum ell only-desk" { @if let Some(n) = p.phones.first() { (n) } }
            span class="only-desk ell muted" { (job_at(p)) }
            span class="prow__a only-desk" {
                @if let Some(e) = p.emails.first() {
                    a class="icon-btn" href=(mail_to([e.as_str()])) aria-label={ (t(l, "Write to", "Écrire à")) " " (p.name) } data-tooltip=(t(l, "Write", "Écrire")) { (icon("mail")) }
                }
                a class="icon-btn" href=(url("edit", &p.at)) aria-label={ (t(l, "Edit", "Modifier")) " " (p.name) } data-tooltip=(t(l, "Edit", "Modifier")) { (icon("pencil")) }
                (star(ctx, p))
            }
        }
    }
}

pub fn star(ctx: &Ctx, p: &Person) -> Markup {
    let label = t(ctx.l, "Favorite", "Favori");
    html! { button class="icon-btn star" type="button" data-act="star" aria-pressed=(if p.star { "true" } else { "false" }) aria-label=(label) data-tooltip=(label) { (icon("star")) } }
}

fn rows(ctx: &Ctx, list: &[&Person], by_letter: bool) -> Markup {
    let l = ctx.l;
    let stars: Vec<&&Person> = list.iter().filter(|p| by_letter && p.star).collect();
    let same = |a: &&Person, b: &&Person| a.letter == b.letter;
    html! {
        div class="phead only-desk" aria-hidden="true" {
            span {} span { (t(l, "Name", "Nom")) } span { "Email" } span { (t(l, "Phone", "Téléphone")) } span { (t(l, "Job and company", "Métier et société")) } span {}
        }
        @if !stars.is_empty() {
            section class="pgroup" {
                h2 class="plet" { (icon("star")) (t(l, "Favorites", "Favoris")) }
                @for p in stars { (row(ctx, p)) }
            }
        }
        @if by_letter {
            @for part in list.chunk_by(same) {
                section class="pgroup" {
                    h2 class="plet" id={ "l-" (if part[0].letter == '#' { '0' } else { part[0].letter }) } { (part[0].letter) }
                    @for p in part { (row(ctx, p)) }
                }
            }
        } @else {
            @for p in list { (row(ctx, p)) }
        }
    }
}

fn rail(ctx: &Ctx, list: &[&Person]) -> Markup {
    html! {
        nav class="rail" aria-label=(t(ctx.l, "Letters", "Lettres")) {
            @for c in ('A'..='Z').chain(['#']) {
                button type="button" data-jump=(if c == '#' { '0' } else { c }) disabled[list.iter().all(|p| p.letter != c)] { (c) }
            }
        }
    }
}

fn find_on_phone(ctx: &Ctx, query: &str) -> Markup {
    let l = ctx.l;
    html! {
        form class="search only-phone phone-search" action=(HOME) {
            (icon("search"))
            input type="search" name="q" value=(query) maxlength="200" autocomplete="off" data-find placeholder=(t(l, "Search contacts", "Chercher un contact")) aria-label=(t(l, "Search contacts", "Chercher un contact"));
        }
    }
}

fn state(glyph: &str, title: &str, text: &str, actions: &Markup) -> Markup {
    html! {
        div class="state" {
            span class="state__icon" { (icon(glyph)) }
            h2 { (title) }
            p class="state__text" { (text) }
            div class="row state__actions" { (actions) }
        }
    }
}

fn add_button(ctx: &Ctx) -> Markup {
    html! { a class="fab only-phone" href={ (HOME) "/new" } aria-label=(t(ctx.l, "New contact", "Nouveau contact")) { (icon("user-plus")) } }
}

pub async fn contacts(shell: Shell, by: Signed, Query(q): Query<ListQuery>) -> Response {
    let query = q.q.trim();
    let loaded = async {
        let ctx = Ctx::load(&shell, &by).await?;
        let found = if query.is_empty() {
            None
        } else {
            Some(by.contacts.search(&by.user, query).await?)
        };
        Ok((ctx, found))
    };
    let (ctx, found) = match loaded.await {
        Ok(loaded) => loaded,
        Err(e) => return failed(&shell, &by, e),
    };
    let l = ctx.l;
    if let Some((found, how)) = found {
        let list: Vec<&Person> = found.iter().collect();
        let title = format!("{} {query}", t(l, "Results for", "Résultats pour"));
        let named = format!("{HOME}/new?q={}", safe(query));
        let main = html! {
            (find_on_phone(&ctx, query))
            (head(&title, &people_count(l, list.len()), &html! {}))
            div class="scroll pad plist" {
                (searched_instead(l, query, how.instead()))
                @if how == How::Cut {
                    (search_cut(l))
                } @else if list.is_empty() {
                    (state("search", t(l, "Nobody found", "Personne"), t(l, "The search looks in names, companies, addresses, numbers and groups.", "La recherche regarde les noms, les sociétés, les adresses, les numéros et les groupes."), &html! {
                        a class="btn btn--primary" href=(named) { (icon("user-plus")) (t(l, "Create", "Créer")) " “" (query) "”" }
                    }))
                } @else { (rows(&ctx, &list, false)) }
            }
        };
        return page(&shell, &by, &ctx, Place::List, &title, query, &main);
    }
    if !q.g.is_empty() {
        return match ctx.group(&q.g) {
            Some(open) => group(&shell, &by, &ctx, open),
            None => failed(&shell, &by, super::Why::Gone),
        };
    }
    let list: Vec<&Person> = ctx.people.list.iter().collect();
    let actions = menu(
        l,
        "list-menu",
        &html! {
            (menu_button("upload", t(l, "Import a file", "Importer un fichier"), "import"))
            @if !list.is_empty() {
                (menu_link("download", t(l, "Export all", "Tout exporter"), &format!("{HOME}/export")))
                (menu_button("printer", t(l, "Print the list", "Imprimer la liste"), "print"))
            }
            (menu_link("trash", t(l, "Deleted contacts", "Contacts supprimés"), &format!("{HOME}/trash")))
        },
    );
    let main = html! {
        (find_on_phone(&ctx, ""))
        (head("Contacts", &people_count(l, list.len()), &actions))
        @if list.is_empty() {
            div class="scroll pad" {
                (state("contact-round", t(l, "No contact yet", "Pas encore de contact"), t(l, "Create the first one, or bring them from another service with a .vcf file.", "Crée le premier, ou fais-les venir d'un autre service avec un fichier .vcf."), &html! {
                    a class="btn btn--primary" href={ (HOME) "/new" } { (icon("user-plus")) (t(l, "New contact", "Nouveau contact")) }
                    button class="btn btn--secondary" type="button" data-act="import" { (icon("upload")) (t(l, "Import a file", "Importer un fichier")) }
                }))
            }
        } @else {
            div class="plistwrap" { div class="scroll pad plist" { (rows(&ctx, &list, true)) } (rail(&ctx, &list)) }
            (add_button(&ctx))
        }
    };
    page(&shell, &by, &ctx, Place::List, "Contacts", "", &main)
}

fn group(shell: &Shell, by: &Signed, ctx: &Ctx, open: &Group) -> Response {
    let l = ctx.l;
    let name = open.name.as_str();
    let is_in = |p: &&Person| p.groups.iter().any(|g| g == name);
    let list: Vec<&Person> = ctx.people.list.iter().filter(is_in).collect();
    let to: Vec<&str> = list
        .iter()
        .filter_map(|p| p.emails.first().map(String::as_str))
        .collect();
    let write = t(l, "Write to the group", "Écrire au groupe");
    let add = t(l, "Add people", "Ajouter des personnes");
    let actions = html! {
        @if !to.is_empty() {
            a class="btn btn--secondary only-desk" href=(mail_to(to.iter().copied())) { (icon("mail")) (write) }
            a class="icon-btn only-phone" href=(mail_to(to.iter().copied())) aria-label=(write) { (icon("mail")) }
        }
        (icon_button("user-plus", add, "add-people"))
        (menu(l, "group-menu", &html! {
            (menu_button("pencil", t(l, "Rename the group", "Renommer le groupe"), "rename-group"))
            (menu_button("trash", t(l, "Delete the group", "Supprimer le groupe"), "delete-group"))
        }))
    };
    let main = html! {
        (head(name, &people_count(l, list.len()), &actions))
        div class="scroll pad plist" data-group=(name) {
            @if list.is_empty() {
                (state("users", t(l, "Nobody in this group", "Personne dans ce groupe"), t(l, "Add people from here or from their page.", "Ajoute des personnes d'ici ou depuis leur page."), &html! {
                    button class="btn btn--primary" type="button" data-act="add-people" { (icon("user-plus")) (add) }
                }))
            } @else { (rows(ctx, &list, false)) }
        }
    };
    page(shell, by, ctx, Place::Group(open), name, "", &main)
}

#[derive(Deserialize)]
pub struct PickQuery {
    /// One person instead of several.
    #[serde(default)]
    one: String,
}

/// Everyone, to choose from: the script puts it in a dialog.
pub async fn pick(shell: Shell, by: Signed, Query(q): Query<PickQuery>) -> Response {
    let ctx = match Ctx::load(&shell, &by).await {
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let kind = if q.one.is_empty() {
        "checkbox"
    } else {
        "radio"
    };
    let main = html! {
        div class="scroll pad" {
            div class="pick" {
                @for p in &ctx.people.list {
                    label class="check-row" data-g=(serde_json::json!(p.groups)) {
                        input type=(kind) class=(kind) name="who" value=(data(p));
                        (picture(p, "")) span class="ell" { (p.name) }
                    }
                }
            }
        }
    };
    page(&shell, &by, &ctx, Place::List, "Contacts", "", &main)
}
