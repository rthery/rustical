//! An event's card, the form, and the dialogs that ask before a change.

use axum::{extract::Query, response::Response};
use chrono::{NaiveDate, NaiveDateTime, TimeDelta, Timelike};
use http::HeaderMap;
use maud::{Html as Markup, html};
use penates_ui::Lang;
use penates_ui::components::avatar;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rustical_penates::agenda::{Answer, Cal, Detail, Every, Guest, Prefs, Repeat, Why};
use rustical_penates::contacts;
use serde::Deserialize;

use super::super::{Shell, icon, note, plural, t};
use super::{
    Ctx, EventQuery, HOME, Place, Signed, View, day_of, event_url, failed, grid, others::sent_by,
    page, words,
};

/// What the server saves at most; longer texts of other apps are not edited here.
const MAX_LINE: usize = 500;
const MAX_NOTE: usize = 8000;

fn is_web(text: &str) -> bool {
    let lower = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

fn outside(href: &str, text: &str) -> Markup {
    html! { a class="link" href=(href) target="_blank" rel="noopener noreferrer" { (text) } }
}

/// The text with its web addresses as links, and nothing else.
fn linked(text: &str) -> Markup {
    html! {
        @for (i, line) in text.lines().enumerate() {
            @if i > 0 { br; }
            @for part in line.split_inclusive(char::is_whitespace) {
                @let word = part.trim_end();
                @let address = word.trim_end_matches(['.', ',', ';', ')', '!', '?', '>']);
                @if is_web(address) && address.len() < 2000 {
                    (outside(address, address)) (&part[address.len()..])
                } @else { (part) }
            }
        }
    }
}

fn fact(glyph: &str, body: &Markup) -> Markup {
    html! { div class="fact" { (icon(glyph)) div { (body) } } }
}

fn guest(l: Lang, g: &Guest) -> Markup {
    let (glyph, answer) = match g.answer {
        Answer::Yes => ("circle-check", t(l, "Yes", "Oui")),
        Answer::Maybe => ("circle-question-mark", t(l, "Maybe", "Peut-être")),
        Answer::No => ("x", t(l, "No", "Non")),
        Answer::Waiting => ("clock", t(l, "No answer yet", "Pas encore de réponse")),
    };
    html! {
        li class="guest" {
            (avatar(&g.name))
            span class="ell" title=(g.address) {
                (if g.me { t(l, "You", "Toi") } else { &g.name })
                @if g.organizer { span class="muted small" { " " (t(l, "organizer", "organise")) } }
            }
            @if !g.organizer { span class="guest__st small muted" { (icon(glyph)) (answer) } }
        }
    }
}

fn whose(l: Lang, c: &Cal) -> Markup {
    html! {
        @if c.birthdays { (t(l, "From your contacts", "D'après tes contacts")) }
        @else if c.subscription { (t(l, "Subscription, nobody can change it here", "Abonnement, personne ne peut le modifier ici")) }
        @else if let Some(group) = &c.group { (t(l, "Shared with the group ", "Partagé avec le groupe ")) (group) }
        @else { (t(l, "Only you", "Toi seul")) }
    }
}

fn card_of(ctx: &Ctx, d: &Detail) -> Markup {
    let l = ctx.l;
    let cal = &ctx.cals[d.date.cal];
    let title = grid::title(l, &d.title);
    let url = |page: &str| event_url(page, &cal.id, &d.date.object, &d.date.key);
    let mut shown = d.date.clone();
    shown.movable = d.deletable;
    let data = grid::data(&cal.id, &shown);
    let (day, _) = d.date.on();
    html! {
        article class="card-ev" aria-label=(title) data-ev=[&data] data-title=(title) data-locked[d.locked.is_some()] {
            div class="card-ev__bar" {
                @if d.locked.is_none() {
                    a class="icon-btn" href=(url("edit")) data-key="e" aria-label=(t(l, "Edit", "Modifier")) data-tooltip=(t(l, "Edit", "Modifier")) { (icon("pencil")) }
                }
                @if d.deletable {
                    button class="icon-btn" type="button" data-delete aria-label=(t(l, "Delete", "Supprimer")) data-tooltip=(t(l, "Delete", "Supprimer")) { (icon("trash")) }
                }
                a class="icon-btn" data-close href=(ctx.url(View::Day, day)) aria-label=(t(l, "Close", "Fermer")) data-tooltip=(t(l, "Close", "Fermer")) { (icon("x")) }
            }
            div class="card-ev__body" {
                div class="card-ev__title" {
                    (grid::tile(cal, "tile--l"))
                    div {
                        h2 { (title) }
                        p class="muted small" { (words::when(l, &d.date, ctx.today())) }
                        @if let Some(r) = &d.repeat { p class="muted small" { (words::repeat(l, r, day)) } }
                        @if let Some(zone) = d.zone { p class="muted small" { (t(l, "Written in the time of ", "Écrit à l'heure de ")) (zone.name()) } }
                    }
                }
                @if d.date.off { (note("info", &html! { (t(l, "This event is off, or you said no.", "Cet événement est annulé, ou tu as dit non.")) })) }
                @if !d.place.is_empty() {
                    (fact("map-pin", &html! {
                        @if is_web(&d.place) { (linked(&d.place)) } @else {
                            div { (d.place) }
                            div class="small" { (outside(&format!("https://www.openstreetmap.org/search?query={}", utf8_percent_encode(&d.place, NON_ALPHANUMERIC)), t(l, "Open the map", "Ouvrir la carte"))) }
                        }
                    }))
                }
                @if let Some(link) = &d.link { (fact("link", &outside(link, link))) }
                @if !d.guests.is_empty() { (guests(ctx, d)) }
                @if !d.reminders.is_empty() || d.other_reminders > 0 {
                    (fact("bell", &html! {
                        @for m in &d.reminders { div { (words::reminder(l, *m, d.date.days.is_some())) } }
                        @if d.other_reminders > 0 { div class="muted small" { (plural(l, d.other_reminders, t(l, "reminder of another kind", "rappel d'une autre sorte"), t(l, "reminders of another kind", "rappels d'une autre sorte"))) } }
                    }))
                }
                @if !d.note.is_empty() { (fact("file-text", &html! { div class="note-text" { (linked(&d.note)) } })) }
                (fact("calendar-days", &html! { div { (cal.name) } div class="muted small" { (whose(l, cal)) } }))
                @if let Some(why) = d.locked {
                    @if !cal.read_only { (note("lock", &html! { (why.text(l)) })) }
                }
                div class="card-ev__more" {
                    @if ctx.writable().next().is_some() { a class="btn btn--ghost btn--s" href=(url("new")) { (icon("copy")) (t(l, "Copy to another day", "Copier un autre jour")) } }
                    a class="btn btn--ghost btn--s" download href={ "/caldav/principal/" (cal.id) "/" (utf8_percent_encode(&d.date.object, NON_ALPHANUMERIC)) ".ics" } { (icon("download")) (t(l, "Save as a file", "Enregistrer un fichier")) }
                }
            }
        }
    }
}

fn guests(ctx: &Ctx, d: &Detail) -> Markup {
    let l = ctx.l;
    let invited = || d.guests.iter().filter(|g| !g.organizer);
    let count = |a: Answer| invited().filter(|g| g.answer == a).count();
    let counts = [
        (count(Answer::Yes), t(l, "yes", "oui")),
        (count(Answer::Maybe), t(l, "maybe", "peut-être")),
        (count(Answer::No), t(l, "no", "non")),
        (count(Answer::Waiting), t(l, "waiting", "en attente")),
    ];
    let sentence: Vec<String> = counts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, word)| format!("{n} {word}"))
        .collect();
    let untold: Vec<&str> = invited()
        .filter(|g| !g.me)
        .map(|g| g.address.as_str())
        .collect();
    html! {
        (fact("users", &html! {
            div { (plural(l, invited().count(), t(l, "guest", "invité"), t(l, "guests", "invités"))) }
            div class="muted small" { (sentence.join(", ")) }
            @if let Some(organizer) = &d.organizer {
                div class="muted small" { (t(l, "Organized by ", "Organisé par ")) (organizer) }
                @if let Some(by) = &d.sent_by { div class="small" { (sent_by(l, by)) } }
                @if d.unverified { div class="muted small" { (t(l, "Nothing proves that this mail came from them.", "Rien ne prouve que ce mail vient de cette personne.")) } }
            }
            ul class="guests" { @for g in &d.guests { (guest(l, g)) } }
            @if d.untold > 0 && ctx.has_mail && d.locked.is_none() {
                div class="untold" {
                    span class="small" { (t(l, "Some guests were not told yet.", "Des invités ne sont pas encore prévenus.")) }
                    button class="btn btn--secondary btn--s" type="button" data-tell=(serde_json::json!(untold)) data-version=(d.version) { (icon("send")) (t(l, "Send the invitation", "Envoyer l'invitation")) }
                }
            }
        }))
    }
}

pub async fn card(
    shell: Shell,
    by: Signed,
    Query(q): Query<EventQuery>,
    headers: HeaderMap,
) -> Response {
    let opened = async {
        let mut ctx = Ctx::load(&shell, &by, &headers, None, None).await?;
        let detail = by.agenda.open(&by.user, &ctx.cals, &q.into()).await?;
        ctx.day = detail.date.on().0;
        Ok((ctx, detail))
    };
    let (ctx, detail) = match opened.await {
        Ok(opened) => opened,
        Err(e) => return failed(&shell, &by, e),
    };
    let main = html! { div class="scroll pad" { div class="alone" { (card_of(&ctx, &detail)) } } };
    let title = grid::title(ctx.l, &detail.title);
    page(&shell, &by, &ctx, &Place::Calendar(ctx.day), title, &main)
}

/// What the form starts with.
struct Form {
    /// The event changed, as the script sends it back.
    data: Option<String>,
    title: String,
    place: String,
    note: String,
    cal: String,
    start: NaiveDateTime,
    end: NaiveDateTime,
    days: Option<(NaiveDate, NaiveDate)>,
    repeat: Option<Repeat>,
    reminders: Vec<i64>,
    other_reminders: usize,
    free: bool,
    guests: Vec<Guest>,
    /// Whether the guests may be changed: the person's own event, and a mailbox.
    may_invite: bool,
}

#[derive(Deserialize)]
pub struct NewQuery {
    d: Option<String>,
    /// Minutes of the day.
    a: Option<i64>,
    z: Option<i64>,
    /// All day until then.
    all: Option<String>,
    /// The event to copy.
    c: Option<String>,
    o: Option<String>,
    k: Option<String>,
    /// The contact to invite: its address book and itself.
    wb: Option<String>,
    wo: Option<String>,
}

pub async fn new(
    shell: Shell,
    by: Signed,
    Query(q): Query<NewQuery>,
    headers: HeaderMap,
) -> Response {
    let made = async {
        let ctx = Ctx::load(&shell, &by, &headers, None, day_of(q.d.as_deref())).await?;
        let first = ctx.writable().next().ok_or(Why::ReadOnly)?.id.clone();
        if let (Some(c), Some(o)) = (q.c, q.o) {
            let from = EventQuery {
                c,
                o,
                k: q.k.unwrap_or_default(),
            };
            let detail = by.agenda.open(&by.user, &ctx.cals, &from.into()).await?;
            let mut form = Form::of(&ctx, detail);
            if ctx.writable().all(|c| c.id != form.cal) {
                form.cal = first;
            }
            form.data = None;
            form.repeat = None;
            form.guests.clear();
            form.may_invite = ctx.has_mail;
            form.other_reminders = 0;
            return Ok((ctx, form));
        }
        let hour = if ctx.day == ctx.today() {
            i64::from(ctx.now.hour()) + 1
        } else {
            9
        };
        let from = q.a.unwrap_or_else(|| hour.min(23) * 60).clamp(0, 1439);
        let to = q.z.unwrap_or_else(|| from + i64::from(ctx.prefs.length));
        let midnight = ctx.day.and_time(chrono::NaiveTime::MIN);
        let days = q.all.map(|last| {
            let last = day_of(Some(&last)).unwrap_or(ctx.day);
            (ctx.day, last.max(ctx.day))
        });
        let address = match q.wb.zip(q.wo).filter(|_| ctx.has_mail) {
            Some((book, object)) => {
                let contact = contacts::Ref { book, object };
                let found = by.contacts.open(&by.user, &contact).await;
                let found = found.map_err(|e| match e {
                    contacts::Why::Internal => Why::Internal,
                    _ => Why::Gone,
                })?;
                found.person.emails.into_iter().next()
            }
            None => None,
        };
        let address = address.filter(|a| a.contains('@') && a.len() <= 254);
        let guest = address.map(|address| Guest {
            name: address.clone(),
            address,
            answer: Answer::Waiting,
            organizer: false,
            me: false,
        });
        let form = Form {
            data: None,
            title: String::new(),
            place: String::new(),
            note: String::new(),
            cal: first,
            start: midnight + TimeDelta::minutes(from),
            end: midnight + TimeDelta::minutes(to.clamp(from, from + 1440)),
            days,
            repeat: None,
            reminders: ctx
                .prefs
                .reminder
                .filter(|_| days.is_none())
                .map(i64::from)
                .into_iter()
                .collect(),
            other_reminders: 0,
            free: false,
            guests: guest.into_iter().collect(),
            may_invite: ctx.has_mail,
        };
        Ok((ctx, form))
    };
    match made.await {
        Ok((ctx, form)) => {
            let title = t(ctx.l, "New event", "Nouvel événement");
            page(&shell, &by, &ctx, &Place::Form, title, &form.page(&ctx))
        }
        Err(e) => failed(&shell, &by, e),
    }
}

pub async fn edit(
    shell: Shell,
    by: Signed,
    Query(q): Query<EventQuery>,
    headers: HeaderMap,
) -> Response {
    let opened = async {
        let mut ctx = Ctx::load(&shell, &by, &headers, None, None).await?;
        let detail = by.agenda.open(&by.user, &ctx.cals, &q.into()).await?;
        if let Some(why) = detail.locked {
            return Err(why);
        }
        ctx.day = detail.date.on().0;
        let form = Form::of(&ctx, detail);
        Ok((ctx, form))
    };
    match opened.await {
        Ok((ctx, form)) => {
            let title = t(ctx.l, "Change an event", "Modifier un événement");
            page(&shell, &by, &ctx, &Place::Form, title, &form.page(&ctx))
        }
        Err(e) => failed(&shell, &by, e),
    }
}

impl Form {
    fn of(ctx: &Ctx, d: Detail) -> Self {
        let cal = &ctx.cals[d.date.cal];
        Self {
            data: grid::data(&cal.id, &d.date),
            title: d.title,
            place: d.place,
            note: d.note,
            cal: cal.id.clone(),
            start: d.date.start,
            end: d.date.end,
            days: d.date.days,
            repeat: d.repeat,
            reminders: d.reminders,
            other_reminders: d.other_reminders,
            free: d.free,
            may_invite: ctx.has_mail && d.organizer.is_none(),
            guests: d.guests,
        }
    }

    fn repeat_field(&self, l: Lang) -> Markup {
        let day = self.days.map_or_else(|| self.start.date(), |d| d.0);
        let options = [
            ("none", t(l, "Does not repeat", "Ne se répète pas")),
            ("day", t(l, "Every day", "Tous les jours")),
            ("work", t(l, "Every weekday", "Du lundi au vendredi")),
            ("week", t(l, "Every week", "Toutes les semaines")),
            (
                "month",
                t(l, "Every month, same day", "Tous les mois, le même jour"),
            ),
            (
                "nth",
                t(
                    l,
                    "Every month, same weekday",
                    "Tous les mois, le même jour de la semaine",
                ),
            ),
            ("year", t(l, "Every year", "Tous les ans")),
            ("custom", t(l, "Something else", "Autre chose")),
        ];
        let known = self.repeat.as_ref().filter(|r| r.every != Every::Other);
        let every = known.map_or(Every::Week, |r| r.every);
        let weekdays: Vec<usize> = known.filter(|r| !r.weekdays.is_empty()).map_or_else(
            || vec![words::of(day)],
            |r| r.weekdays.iter().map(|d| usize::from(*d)).collect(),
        );
        let until = known.and_then(|r| r.until);
        let count = known.and_then(|r| r.count).filter(|_| until.is_none());
        let unit = |every: Every, name: &str, en: &str, fr: &str, on: Every| html! { option value=(name) selected[every == on] { (t(l, en, fr)) } };
        html! {
            div class="select-wrap" {
                select class="select" name="repeat" aria-label=(t(l, "Repeat", "Répétition")) {
                    @if let Some(r) = &self.repeat { option value="keep" selected { (words::repeat(l, r, day)) } }
                    @for (value, label) in options { option value=(value) { (label) } }
                }
            }
            fieldset class="custom" data-custom hidden {
                div class="fline" {
                    span { (t(l, "Every", "Tous les")) }
                    input class="text-field w-num" type="number" name="interval" min="1" max="99" value=(known.map_or(1, |r| r.interval)) aria-label=(t(l, "Number", "Nombre"));
                    div class="select-wrap" {
                        select class="select" name="unit" aria-label=(t(l, "Unit", "Unité")) {
                            (unit(every, "day", "days", "jours", Every::Day))
                            (unit(every, "week", "weeks", "semaines", Every::Week))
                            (unit(every, "month", "months", "mois", Every::Month))
                            (unit(every, "year", "years", "ans", Every::Year))
                        }
                    }
                }
                div class="wdays" role="group" aria-label=(t(l, "Days", "Jours")) data-weekdays {
                    @for i in 0..7 {
                        label title=(words::weekday(l, i)) {
                            input type="checkbox" name="weekday" value=(i) checked[weekdays.contains(&i)] aria-label=(words::weekday(l, i));
                            span aria-hidden="true" { (words::weekday(l, i).chars().next().unwrap_or_default().to_uppercase()) }
                        }
                    }
                }
            }
            fieldset class="ends" data-ends hidden {
                legend class="small muted" { (t(l, "Ends", "Fin")) }
                label class="check-row" { input type="radio" class="radio" name="ends" value="never" checked[until.is_none() && count.is_none()]; (t(l, "Never", "Jamais")) }
                div class="fline" {
                    label class="check-row" { input type="radio" class="radio" name="ends" value="until" checked[until.is_some()]; (t(l, "On", "Le")) }
                    input class="text-field" type="date" name="until" value=[until] aria-label=(t(l, "Last day", "Dernier jour"));
                }
                div class="fline" {
                    label class="check-row" { input type="radio" class="radio" name="ends" value="count" checked[count.is_some()]; (t(l, "After", "Après")) }
                    input class="text-field w-num" type="number" name="count" min="1" max="999" value=(count.unwrap_or(10)) aria-label=(t(l, "Times", "Nombre de fois"));
                    span { (t(l, "times", "fois")) }
                }
            }
        }
    }

    fn page(&self, ctx: &Ctx) -> Markup {
        let l = ctx.l;
        let (first, last) = self
            .days
            .unwrap_or_else(|| (self.start.date(), self.end.date()));
        let all_day = self.days.is_some();
        let long = |text: &str, max: usize| text.chars().count() > max;
        let back = ctx.url(ctx.view, ctx.day);
        html! {
            form class="formpage scroll" id="form" data-event=[&self.data] data-back=(back) data-guests=[(self.data.is_none() && !self.guests.is_empty()).then_some("changed")] autocomplete="off" {
                div class="form__head" {
                    a class="icon-btn" href=(back) data-leave aria-label=(t(l, "Close without saving", "Fermer sans enregistrer")) { (icon("x")) }
                    input class="bigline" name="title" value=(self.title) maxlength=(MAX_LINE) disabled[long(&self.title, MAX_LINE)] placeholder=(t(l, "Add a title", "Ajoute un titre")) aria-label=(t(l, "Title", "Titre")) autofocus[self.data.is_none()];
                    button class="btn btn--primary" type="submit" { (t(l, "Save", "Enregistrer")) }
                }
                div class="alert" role="alert" data-error hidden { (icon("triangle-exclamation-point")) div class="alert__body" { span {} a class="link" href="" data-again hidden { (t(l, "Open it again", "Le rouvrir")) } } }
                div class="form__grid" {
                    div class="form__main" {
                        div class="frow" {
                            (icon("clock"))
                            div class="fcol" {
                                div class="ftimes" {
                                    input class="text-field" type="date" name="first" value=(first) min="1900-01-01" max="2200-12-31" required aria-label=(t(l, "First day", "Premier jour"));
                                    input class="text-field w-time" type="time" name="from" value=(words::time(self.start)) required aria-label=(t(l, "Start", "Début")) hidden[all_day];
                                    span class="muted" { (t(l, "to", "à")) }
                                    input class="text-field" type="date" name="last" value=(last) min="1900-01-01" max="2200-12-31" required aria-label=(t(l, "Last day", "Dernier jour"));
                                    input class="text-field w-time" type="time" name="to" value=(words::time(self.end)) required aria-label=(t(l, "End", "Fin")) hidden[all_day];
                                }
                                label class="check-row" { input type="checkbox" class="switch" name="all_day" checked[all_day]; (t(l, "All day", "Toute la journée")) }
                            }
                        }
                        div class="frow" { (icon("repeat")) div class="fcol" { (self.repeat_field(l)) } }
                        div class="frow" {
                            (icon("map-pin"))
                            div class="fcol" { input class="text-field" name="place" value=(self.place) maxlength=(MAX_LINE) disabled[long(&self.place, MAX_LINE)] placeholder=(t(l, "Add a place", "Ajoute un lieu")) aria-label=(t(l, "Place", "Lieu")); }
                        }
                        div class="frow" {
                            (icon("bell"))
                            div class="fcol" {
                                div class="rems" data-reminders { @for m in &self.reminders { (reminder_field(l, Some(*m), all_day)) } }
                                @if self.other_reminders > 0 { p class="muted small" { (t(l, "Reminders of another kind stay as they are.", "Les rappels d'une autre sorte restent tels quels.")) } }
                                div { button class="btn btn--ghost btn--s" type="button" data-add-reminder { (icon("plus")) (t(l, "Add a reminder", "Ajouter un rappel")) } }
                                template id="reminder-time" { (reminder_field(l, None, false)) }
                                template id="reminder-day" { (reminder_field(l, None, true)) }
                            }
                        }
                        div class="frow" {
                            (cal_field(ctx, &self.cal, "fcol fline fline--2", &html! {
                                div class="select-wrap" {
                                    select class="select" name="free" aria-label=(t(l, "Shown as", "Affiché comme")) {
                                        option value="" selected[!self.free] { (t(l, "Busy", "Occupé")) }
                                        option value="1" selected[self.free] { (t(l, "Free", "Libre")) }
                                    }
                                }
                            }))
                        }
                        div class="frow" {
                            (icon("file-text"))
                            div class="fcol" {
                                textarea class="text-field area" name="note" maxlength=(MAX_NOTE) disabled[long(&self.note, MAX_NOTE)] aria-label=(t(l, "Note", "Note")) placeholder=(t(l, "Add a note", "Ajoute une note")) { (self.note) }
                                @if long(&self.note, MAX_NOTE) { p class="muted small" { (t(l, "This note is too long to be changed here. It stays as it is.", "Cette note est trop longue pour être modifiée ici. Elle reste telle quelle.")) } }
                            }
                        }
                    }
                    @if self.may_invite { (self.guest_field(l)) }
                }
            }
        }
    }

    fn guest_field(&self, l: Lang) -> Markup {
        html! {
            div class="form__side" data-guests {
                h2 { (t(l, "Guests", "Invités")) }
                div class="fline" {
                    input class="text-field" type="email" data-guest list="people" maxlength="254" placeholder=(t(l, "Add a name or an address", "Ajoute un nom ou une adresse")) aria-label=(t(l, "Add a guest", "Ajouter un invité"));
                    button class="btn btn--secondary" type="button" data-add-guest { (t(l, "Add", "Ajouter")) }
                    datalist id="people" {}
                }
                ul class="guests" {
                    @for g in self.guests.iter().filter(|g| !g.me && !g.organizer) {
                        li class="guest" data-address=(g.address) { (avatar(&g.name)) span class="ell" title=(g.address) { (g.name) } (remove_button(l, &g.name)) }
                    }
                }
                template id="guest" { li class="guest" { span class="avatar" aria-hidden="true" {} span class="ell" {} (remove_button(l, "")) } }
                p class="muted small" { (t(l, "Nothing is sent when you save. You are asked right after.", "Rien ne part quand tu enregistres. La question vient juste après.")) }
            }
        }
    }
}

fn remove_button(l: Lang, name: &str) -> Markup {
    html! { button class="icon-btn guest__del" type="button" data-remove aria-label={ (t(l, "Remove", "Retirer")) " " (name) } { (icon("x")) } }
}

fn reminder_field(l: Lang, given: Option<i64>, all_day: bool) -> Markup {
    let usual: &[i64] = if all_day {
        &[-540, 360, 900, 2340, 9540]
    } else {
        &[0, 5, 10, 15, 30, 60, 120, 1440, 2880, 10080]
    };
    let chosen = given.unwrap_or(if all_day { 900 } else { 60 });
    html! {
        div class="fline" {
            div class="select-wrap" {
                select class="select" data-reminder aria-label=(t(l, "Reminder", "Rappel")) {
                    @if !usual.contains(&chosen) { option value=(chosen) selected { (words::reminder(l, chosen, all_day)) } }
                    @for m in usual { option value=(m) selected[*m == chosen] { (words::reminder(l, *m, all_day)) } }
                }
            }
            button class="icon-btn" type="button" data-remove aria-label=(t(l, "Remove this reminder", "Retirer ce rappel")) { (icon("x")) }
        }
    }
}

/// The choice of a calendar, with its icon beside it.
pub fn cal_field(ctx: &Ctx, chosen: &str, class: &str, more: &Markup) -> Markup {
    let shown = ctx
        .writable()
        .find(|c| c.id == chosen)
        .or_else(|| ctx.writable().next());
    html! {
        @if let Some(shown) = shown {
            (grid::tile(shown, ""))
            div class=(class) {
                div class="select-wrap" {
                    select class="select" name="cal" aria-label=(t(ctx.l, "Calendar", "Agenda")) {
                        @for c in ctx.writable() {
                            option value=(c.id) selected[c.id == shown.id] data-icon=(c.icon) data-shade=(c.shade.name()) {
                                (c.name) @if let Some(group) = &c.group { " (" (group) ")" }
                            }
                        }
                    }
                }
                (more)
            }
        }
    }
}

fn close_button(l: Lang) -> Markup {
    html! { button class="icon-btn" type="button" data-close aria-label=(t(l, "Close", "Fermer")) { (icon("x")) } }
}

fn error_line() -> Markup {
    html! { p class="dialog-error small" role="alert" data-error hidden { (icon("triangle-exclamation-point")) span {} } }
}

/// What the script opens: the short form, and the questions before a change.
pub fn dialogs(ctx: &Ctx) -> Markup {
    let l = ctx.l;
    let radio = |value: &str, on: bool, label: &str| {
        html! {
            label class="optrow" {
                input type="radio" class="radio" name="scope" value=(value) checked[on];
                span { (label) }
            }
        }
    };
    let cancel = html! { button class="btn btn--ghost" type="button" data-close { (t(l, "Cancel", "Annuler")) } };
    let Prefs {
        length, reminder, ..
    } = ctx.prefs;
    html! {
        dialog class="float" id="card" aria-label=(t(l, "Details", "Détails")) {}
        @if ctx.writable().next().is_some() {
            dialog class="float quick" id="quick" aria-label=(t(l, "New event", "Nouvel événement")) data-length=(length) data-reminder=[reminder] {
                form {
                    div class="quick__head" { (close_button(l)) }
                    div class="quick__body" {
                        input class="bigline" name="title" maxlength=(MAX_LINE) placeholder=(t(l, "Add a title", "Ajoute un titre")) aria-label=(t(l, "Title", "Titre")) autofocus autocomplete="off";
                        div class="fact" {
                            (icon("clock"))
                            div class="qtime" {
                                input class="text-field" type="date" name="first" required aria-label=(t(l, "Day", "Jour"));
                                div class="qtime__h" data-hours {
                                    input class="text-field" type="time" name="from" required aria-label=(t(l, "Start", "Début"));
                                    span class="muted" { (t(l, "to", "à")) }
                                    input class="text-field" type="time" name="to" required aria-label=(t(l, "End", "Fin"));
                                }
                                span class="muted small" data-whole { (t(l, "All day", "Toute la journée")) }
                            }
                        }
                        div class="fact" { (cal_field(ctx, "", "grow", &html! {})) }
                        div class="fact" { (icon("map-pin")) div class="grow" { input class="text-field" name="place" maxlength=(MAX_LINE) placeholder=(t(l, "Add a place", "Ajoute un lieu")) aria-label=(t(l, "Place", "Lieu")) autocomplete="off"; } }
                        (error_line())
                    }
                    div class="quick__foot" {
                        button class="btn btn--ghost" type="button" data-full { (t(l, "More options", "Plus d'options")) }
                        button class="btn btn--primary" type="submit" { (t(l, "Save", "Enregistrer")) }
                    }
                }
            }
        }
        dialog class="dialog confirm" id="scope" aria-labelledby="scope-title" {
            form {
                h2 class="dialog__title" id="scope-title" {
                    span data-change { (t(l, "Change a repeated event", "Modifier un événement qui se répète")) }
                    span data-delete { (t(l, "Delete a repeated event", "Supprimer un événement qui se répète")) }
                }
                (radio("one", true, t(l, "This date only", "Cette date seulement")))
                (radio("next", false, t(l, "This date and the next ones", "Cette date et les suivantes")))
                (radio("all", false, t(l, "The whole series", "Toute la série")))
                p class="muted small" data-change { (t(l, "Dates changed one by one keep what was changed.", "Les dates modifiées une par une gardent leurs changements.")) }
                (error_line())
                div class="dialog__actions" {
                    (cancel)
                    button class="btn btn--primary" type="submit" {
                        span data-change { (t(l, "Save", "Enregistrer")) }
                        span data-delete { (t(l, "Delete", "Supprimer")) }
                    }
                }
            }
        }
        @if ctx.has_mail {
            dialog class="dialog confirm" id="tell" aria-labelledby="tell-title" {
                form {
                    h2 class="dialog__title" id="tell-title" { (t(l, "Tell the guests?", "Prévenir les invités ?")) }
                    p data-invite { (t(l, "They get the invitation by mail, as the event is now:", "Ils reçoivent l'invitation par mail, telle qu'est l'événement maintenant :")) }
                    p data-cancel { (t(l, "They get a mail that says it is off for them:", "Ils reçoivent un mail qui dit que c'est annulé pour eux :")) }
                    p class="strong" data-who {}
                    (error_line())
                    div class="dialog__actions" {
                        button class="btn btn--ghost" type="button" data-close { (t(l, "Send nothing", "Ne rien envoyer")) }
                        button class="btn btn--primary" type="submit" data-first { (icon("send")) (t(l, "Send", "Envoyer")) } (send_again(l))
                    }
                }
            }
            dialog class="dialog confirm" id="answer" aria-labelledby="answer-title" {
                form {
                    h2 class="dialog__title" id="answer-title" { (t(l, "Send your answer?", "Envoyer ta réponse ?")) }
                    p { strong data-answer {} " · " span data-title {} }
                    p class="muted small" { (t(l, "It goes by mail to", "Elle part par mail à")) " " span data-who {} ". " (t(l, "The event goes in this calendar:", "L'événement va dans cet agenda :")) }
                    div class="fact" { (cal_field(ctx, "", "grow", &html! {})) }
                    (error_line())
                    div class="dialog__actions" { (cancel) button class="btn btn--primary" type="submit" data-first { (icon("send")) (t(l, "Send", "Envoyer")) } (send_again(l)) }
                }
            }
        }
    }
}

/// The page of a calendar's look, which links here.
pub fn look_url(cal: &str) -> String {
    format!(
        "{HOME}/calendar?c={}",
        utf8_percent_encode(cal, NON_ALPHANUMERIC)
    )
}

/// Shown instead of "Send" once a mail may have left.
fn send_again(l: Lang) -> Markup {
    html! { button class="btn btn--primary" type="submit" data-anyway hidden { (icon("send")) (t(l, "Send again anyway", "Renvoyer quand même")) } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_become_links() {
        let html = linked("See https://a.example/x?y=1&z=\"2\", or\njavascript:alert(1) <b>")
            .into_string();
        assert!(
            html.contains("href=\"https://a.example/x?y=1&amp;z=&quot;2&quot;\""),
            "{html}"
        );
        assert!(
            !html.contains("href=\"javascript") && html.contains("&lt;b&gt;"),
            "{html}"
        );
        assert_eq!(html.matches("<a ").count(), 1);
        assert_eq!(linked("é").into_string(), "é");
        assert!(linked("HTTPS://é.example").into_string().contains("<a "));
        assert!(!linked("httpé://").into_string().contains("<a "));
    }
}
