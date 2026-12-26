//! The form of a contact. The script sends only the fields that changed.

use axum::extract::Query;
use axum::response::Response;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_penates::contacts::{Address, Birthday, Item, Kind, Other, Person, Ref, Why};
use serde::Deserialize;

use super::super::agenda::words;
use super::super::{icon, plural, t};
use super::one::{ContactQuery, field_name, kind_name};
use super::{
    Ctx, HOME, Place, Shell, Signed, book_select, data, failed, group_url, page, picture, url,
};

const MAX_LINE: usize = 500;
const MAX_NOTE: usize = 8000;

/// What the form starts with.
#[derive(Default)]
struct Form {
    /// The contact changed, none for a new one.
    person: Option<Person>,
    first: String,
    last: String,
    own_name: Option<String>,
    org: String,
    job: String,
    emails: Vec<Item<String>>,
    phones: Vec<Item<String>>,
    addresses: Vec<Item<Address>>,
    birthday: Option<Birthday>,
    odd_birthday: Option<String>,
    groups: Vec<String>,
    note: String,
    others: Vec<Other>,
    book: String,
    back: String,
}

#[derive(Deserialize)]
pub struct NewQuery {
    /// What was searched and not found.
    #[serde(default)]
    q: String,
    /// The id of the group it starts in.
    #[serde(default)]
    g: String,
}

pub async fn new(shell: Shell, by: Signed, Query(q): Query<NewQuery>) -> Response {
    let ctx = match Ctx::load(&shell, &by).await {
        Ok(ctx) if ctx.books.is_empty() => return failed(&shell, &by, Why::NoBook),
        Ok(ctx) => ctx,
        Err(e) => return failed(&shell, &by, e),
    };
    let own = ctx.books.iter().find(|b| b.group.is_none());
    let chosen = ctx.books.iter().find(|b| b.id == ctx.prefs.book);
    let book = chosen.or(own).or_else(|| ctx.books.first());
    let name: String = q.q.trim().chars().take(200).collect();
    let is_number = |c: char| c.is_ascii_digit() || " +-./()".contains(c);
    let mut form = Form {
        book: book.map_or_else(String::new, |b| b.id.clone()),
        back: HOME.to_owned(),
        ..Form::default()
    };
    let item = |value: String, kind: Kind| Item {
        at: usize::MAX,
        kind,
        label: None,
        value,
    };
    // What was looked for and not found.
    if name.contains('@') && !name.contains(' ') {
        form.emails.push(item(name, Kind::Home));
    } else if !name.is_empty() && name.chars().all(is_number) {
        form.phones.push(item(name, Kind::Mobile));
    } else if let Some((first, last)) = name.split_once(' ') {
        form.first = first.to_owned();
        form.last = last.trim().to_owned();
    } else {
        form.first = name;
    }
    if let Some(group) = ctx.group(&q.g) {
        form.back = group_url(group);
        form.groups.push(group.name.clone());
    }
    let title = t(ctx.l, "New contact", "Nouveau contact");
    page(&shell, &by, &ctx, Place::Form, title, "", &form.page(&ctx))
}

pub async fn edit(shell: Shell, by: Signed, Query(q): Query<ContactQuery>) -> Response {
    let at = Ref::from(q);
    let opened =
        async { tokio::try_join!(Ctx::load(&shell, &by), by.contacts.open(&by.user, &at)) };
    let (ctx, d) = match opened.await {
        Ok(opened) => opened,
        Err(e) => return failed(&shell, &by, e),
    };
    let form = Form {
        first: d.first,
        last: d.last,
        own_name: d.own_name,
        org: d.person.org.clone(),
        job: d.person.job.clone(),
        emails: d.emails,
        phones: d.phones,
        addresses: d.addresses,
        birthday: d.person.birthday,
        odd_birthday: d.odd_birthday,
        groups: d.person.groups.clone(),
        note: d.note,
        others: d.others,
        book: at.book.clone(),
        back: url("contact", &at),
        person: Some(d.person),
    };
    let title = t(ctx.l, "Edit contact", "Modifier un contact");
    page(&shell, &by, &ctx, Place::Form, title, "", &form.page(&ctx))
}

fn field(name: &str, value: &str, label: &str) -> Markup {
    let long = value.chars().count() > MAX_LINE;
    html! { input class="text-field" name=(name) value=(value) maxlength=(MAX_LINE) disabled[long] placeholder=(label) aria-label=(label); }
}

fn kinds(l: Lang, of: &[Kind], chosen: Kind, label: Option<&str>) -> Markup {
    let other = label.or_else(|| (!of.contains(&chosen)).then(|| kind_name(l, chosen)));
    html! {
        div class="select-wrap w-kind" {
            select class="select" data-kind aria-label=(t(l, "Kind", "Type")) {
                // Another app's name for it, which stays unless one of ours is chosen.
                @if let Some(other) = other { option value="" selected { (other) } }
                @for k in of { option value=(k.name()) selected[other.is_none() && *k == chosen] { (kind_name(l, *k)) } }
            }
        }
    }
}

fn remove(l: Lang) -> Markup {
    let label = t(l, "Remove", "Retirer");
    html! { button class="icon-btn" type="button" data-act="remove-line" aria-label=(label) data-tooltip=(label) { (icon("x")) } }
}

/// The place of a value in the contact, none for one that is not there yet.
fn at<T>(item: Option<&Item<T>>) -> Option<usize> {
    item.map(|i| i.at).filter(|at| *at != usize::MAX)
}

const EMAILS: [Kind; 3] = [Kind::Home, Kind::Work, Kind::Other];
const PHONES: [Kind; 4] = [Kind::Mobile, Kind::Home, Kind::Work, Kind::Other];

fn email(l: Lang, i: Option<&Item<String>>) -> Markup {
    html! {
        div class="fline" data-at=[at(i)] {
            input class="text-field" data-value inputmode="email" autocapitalize="none" spellcheck="false" maxlength="254" value=[i.map(|i| &i.value)] placeholder="Email" aria-label="Email";
            (kinds(l, &EMAILS, i.map_or(Kind::Home, |i| i.kind), i.and_then(|i| i.label.as_deref())))
            (remove(l))
        }
    }
}

fn phone(l: Lang, i: Option<&Item<String>>) -> Markup {
    let label = t(l, "Phone", "Téléphone");
    html! {
        div class="fline" data-at=[at(i)] {
            input class="text-field" data-value inputmode="tel" maxlength="100" value=[i.map(|i| &i.value)] placeholder=(label) aria-label=(label);
            (kinds(l, &PHONES, i.map_or(Kind::Mobile, |i| i.kind), i.and_then(|i| i.label.as_deref())))
            (remove(l))
        }
    }
}

fn address(l: Lang, i: Option<&Item<Address>>) -> Markup {
    let none = Address::default();
    let a = i.map_or(&none, |i| &i.value);
    let part = |name: &str, value: &str, label: &str| {
        html! { input class="text-field" data-part=(name) value=(value) maxlength=(MAX_LINE) placeholder=(label) aria-label=(label); }
    };
    let street = t(l, "Street", "Rue");
    let kept: Vec<&str> = [a.more.as_str(), &a.region]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    html! {
        div class="faddr" data-at=[at(i)] {
            div class="fline" {
                textarea class="text-field" data-part="street" rows="1" maxlength=(MAX_LINE) placeholder=(street) aria-label=(street) { (a.street) }
                (kinds(l, &EMAILS, i.map_or(Kind::Home, |i| i.kind), i.and_then(|i| i.label.as_deref())))
                (remove(l))
            }
            div class="fcol--town" {
                (part("code", &a.code, t(l, "Postcode", "Code postal")))
                (part("town", &a.town, t(l, "Town", "Ville")))
                (part("country", &a.country, t(l, "Country", "Pays")))
            }
            @if !kept.is_empty() { p class="muted small" { (t(l, "Kept as it is: ", "Gardé tel quel : ")) (kept.join(", ")) } }
        }
    }
}

impl Form {
    /// The name in the lists, empty while it is made of the first and last name.
    fn shown(&self, l: Lang) -> Markup {
        let name = self.own_name.as_deref().unwrap_or_default();
        let label = t(
            l,
            "Shown as: first and last name",
            "Affiché : prénom et nom",
        );
        html! {
            div class="fshown" {
                (field("shown", name, label))
                @if !name.is_empty() { p class="muted small" { (t(l, "The name shown in the lists. Empty it to show the first and last name.", "Le nom affiché dans les listes. Vide-le pour afficher le prénom et le nom.")) } }
            }
        }
    }

    fn birthday_field(&self, l: Lang) -> Markup {
        let b = self.birthday;
        let (day, month, year) = (
            t(l, "Day", "Jour"),
            t(l, "Month", "Mois"),
            t(l, "Year", "Année"),
        );
        html! {
            div class="fcol" {
                div class="fcol--bd" data-birthday {
                    input class="text-field" name="bd-day" inputmode="numeric" pattern="[0-9]{1,2}" maxlength="2" value=[b.map(|b| b.day)] placeholder=(day) aria-label=(t(l, "Day of birth", "Jour de naissance"));
                    div class="select-wrap" {
                        select class="select" name="bd-month" aria-label=(t(l, "Month of birth", "Mois de naissance")) {
                            option value="" { (month) }
                            @for m in 1..=12_u32 {
                                @let first = chrono::NaiveDate::from_ymd_opt(2000, m, 1).unwrap_or_default();
                                option value=(m) selected[b.is_some_and(|b| b.month == m)] { (words::month(l, first)) }
                            }
                        }
                    }
                    input class="text-field" name="bd-year" inputmode="numeric" pattern="[0-9]{4}" maxlength="4" value=[b.and_then(|b| b.year)] placeholder=(year) aria-label=(t(l, "Year of birth, if known", "Année de naissance, si connue"));
                }
                @if let Some(odd) = &self.odd_birthday { p class="muted small" { (t(l, "It has a birthday written as", "Il a un anniversaire écrit")) " “" (odd) "”. " (t(l, "It stays unless you give one here.", "Il reste, sauf si tu en donnes un ici.")) } }
            }
        }
    }

    fn kept(&self, l: Lang) -> Markup {
        let mut names: Vec<String> = self.others.iter().map(|o| field_name(l, &o.name)).collect();
        names.sort_unstable();
        names.dedup();
        let count = plural(
            l,
            self.others.len(),
            t(l, "field", "champ"),
            t(l, "fields", "champs"),
        );
        html! {
            @if !names.is_empty() {
                p class="muted small fkept" {
                    (t(l, "This contact also has", "Ce contact a aussi")) " " (count) " "
                    (t(l, "this page doesn't change", "que cette page ne modifie pas")) " (" (names.join(", ")) "). "
                    (t(l, "They are kept.", "Tout est gardé."))
                }
            }
        }
    }

    fn page(&self, ctx: &Ctx) -> Markup {
        let l = ctx.l;
        let long_note = self.note.chars().count() > MAX_NOTE;
        let title = if self.person.is_some() {
            t(l, "Edit contact", "Modifier le contact")
        } else {
            t(l, "New contact", "Nouveau contact")
        };
        let add = |what: &str, label: &str| {
            html! { div { button class="btn btn--ghost btn--s" type="button" data-act="add-line" data-line=(what) { (icon("plus")) (label) } } }
        };
        html! {
            form class="formpage scroll" id="form" data-contact=[self.person.as_ref().map(data)] data-tag=[self.person.as_ref().map(|p| &p.tag)] autocomplete="off" novalidate {
                div class="cedit" {
                    div class="form__head" {
                        a class="icon-btn" href=(self.back) data-leave aria-label=(t(l, "Close without saving", "Fermer sans enregistrer")) { (icon("x")) }
                        h1 class="etitle ell" { (title) }
                        button class="btn btn--primary" type="submit" { (t(l, "Save", "Enregistrer")) }
                    }
                    div class="alert" role="alert" data-error hidden { (icon("triangle-exclamation-point")) div class="alert__body" { span {} a class="link" href="" data-again hidden { (t(l, "Open it again", "Le rouvrir")) } } }
                    div class="epic" {
                        span class="epic__p" {
                            canvas width="224" height="224" hidden {}
                            @match &self.person {
                                Some(p) => (picture(p, "avatar--xl")),
                                None => span class="avatar--xl" { span class="avatar" { (icon("user")) } },
                            }
                        }
                        div class="row" {
                            label class="btn btn--secondary" { (icon("camera")) (if self.person.as_ref().is_some_and(|p| p.photo) { t(l, "Change the photo", "Changer la photo") } else { t(l, "Add a photo", "Ajouter une photo") }) input class="visually-hidden" type="file" name="photo" accept="image/*"; }
                            button class="btn btn--ghost" type="button" data-act="no-photo" hidden[!self.person.as_ref().is_some_and(|p| p.photo)] { (t(l, "Remove", "Retirer")) }
                        }
                    }
                    div class="form__main" {
                        div class="frow" { (icon("user")) div class="fcol fcol--2" { (field("first", &self.first, t(l, "First name", "Prénom"))) (field("last", &self.last, t(l, "Last name", "Nom"))) (self.shown(l)) } }
                        div class="frow" { (icon("building")) div class="fcol fcol--2" { (field("org", &self.org, t(l, "Company", "Société"))) (field("job", &self.job, t(l, "Job", "Métier"))) } }
                        div class="frow" {
                            (icon("mail"))
                            div class="fcol" {
                                div class="flines" data-lines="emails" { @for i in &self.emails { (email(l, Some(i))) } @if self.emails.is_empty() { (email(l, None)) } }
                                (add("emails", t(l, "Add an email", "Ajouter un email")))
                                template id="line-emails" { (email(l, None)) }
                            }
                        }
                        div class="frow" {
                            (icon("phone"))
                            div class="fcol" {
                                div class="flines" data-lines="phones" { @for i in &self.phones { (phone(l, Some(i))) } @if self.phones.is_empty() { (phone(l, None)) } }
                                (add("phones", t(l, "Add a phone", "Ajouter un téléphone")))
                                template id="line-phones" { (phone(l, None)) }
                            }
                        }
                        div class="frow" {
                            (icon("map-pin"))
                            div class="fcol" {
                                div class="flines" data-lines="addresses" { @for i in &self.addresses { (address(l, Some(i))) } @if self.addresses.is_empty() { (address(l, None)) } }
                                (add("addresses", t(l, "Add an address", "Ajouter une adresse")))
                                template id="line-addresses" { (address(l, None)) }
                            }
                        }
                        div class="frow" { (icon("cake")) (self.birthday_field(l)) }
                        div class="frow" {
                            (icon("tags"))
                            div class="fcol" {
                                div class="chips" data-chips {
                                    @for g in ctx.people.groups.iter().map(|g| &g.name) { button class="chip" type="button" data-act="chip" data-group=(g) aria-pressed=(if self.groups.contains(g) { "true" } else { "false" }) { (g) } }
                                    button class="chip" type="button" data-act="new-chip" { (icon("plus")) (t(l, "New group", "Nouveau groupe")) }
                                }
                            }
                        }
                        div class="frow" {
                            (icon("file-text"))
                            div class="fcol" {
                                textarea class="text-field area" name="note" maxlength=(MAX_NOTE) disabled[long_note] aria-label="Note" placeholder="Note" { (self.note) }
                                @if long_note { p class="muted small" { (t(l, "This note is too long to be changed here. It stays as it is.", "Cette note est trop longue pour être modifiée ici. Elle reste telle quelle.")) } }
                            }
                        }
                        div class="frow" { (icon("book-user")) div class="fcol" { (book_select(ctx, "book", &self.book)) } }
                        (self.kept(l))
                    }
                }
            }
        }
    }
}
