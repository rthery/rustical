//! The month, the week, the day and the list.

use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use maud::{Html as Markup, html};
use penates_ui::Lang;
use rustical_penates::agenda::{Cal, Date, Dates};
use serde_json::json;

use super::super::{empty, icon, note, plural, t};
use super::{Ctx, HOME, View, words};

/// Days of the list view.
pub const LISTED: u64 = 31;
/// Rows of events written per week of a month; the script shows those that fit.
const LANES: usize = 12;
/// Rows shown without the script.
const SHOWN: usize = 4;
/// Events side by side at most.
const COLUMNS: usize = 8;
/// Shortest event drawn, in minutes, so that its title can be read.
const SHORTEST: i64 = 25;

/// The icon and shade of a calendar.
pub fn tile(cal: &Cal, class: &str) -> Markup {
    html! { span class={ "tile m-" (cal.shade.name()) " " (class) } aria-hidden="true" { (icon(cal.icon)) } }
}

pub const fn title(l: Lang, title: &str) -> &str {
    if title.is_empty() {
        t(l, "(No title)", "(Sans titre)")
    } else {
        title
    }
}

fn link(ctx: &Ctx, d: &Date) -> String {
    super::event_url("event", &ctx.cals[d.cal].id, &d.object, &d.key)
}

/// What the script needs to change the event, for those that can be.
pub fn data(cal: &str, d: &Date) -> Option<String> {
    d.movable.then(|| {
        let minutes = |at: NaiveDateTime| at.hour() * 60 + at.minute();
        let (first, last) = d.days.unwrap_or_else(|| (d.start.date(), d.end.date()));
        json!({
            "c": cal,
            "o": d.object,
            "k": d.key,
            "tag": d.tag,
            "repeats": d.repeats,
            "times": {
                "all_day": d.days.is_some(),
                "first": first,
                "last": last,
                "from": minutes(d.start),
                "to": minutes(d.end),
            },
        })
        .to_string()
    })
}

fn mark(cal: &Cal, d: &Date) -> String {
    format!(
        "m-{}{}{}",
        cal.shade.name(),
        if d.unsure { " is-asked" } else { "" },
        if d.off { " is-off" } else { "" }
    )
}

/// What a screen reader says of an event in a grid.
fn spoken(ctx: &Ctx, d: &Date) -> String {
    let l = ctx.l;
    let state = if d.off {
        t(l, ", off", ", annulé")
    } else if d.unsure {
        t(l, ", not sure", ", à confirmer")
    } else {
        ""
    };
    format!(
        "{}, {}, {}{state}",
        title(l, &d.title),
        words::when(l, d, ctx.today()),
        ctx.cals[d.cal].name
    )
}

/// An event over whole days, or one of a month: `x` is its first column and `z` its last.
struct Bar<'a> {
    d: &'a Date,
    x: usize,
    z: usize,
    lane: usize,
}

/// Puts the events that touch the `n` days from `from` in rows without overlap.
fn lanes<'a>(dates: impl Iterator<Item = &'a Date>, from: NaiveDate, n: usize) -> Vec<Bar<'a>> {
    let column = |day: NaiveDate| (day - from).num_days();
    let end = i64::try_from(n).unwrap_or(7) - 1;
    let mut bars: Vec<Bar> = dates
        .filter_map(|d| {
            let (first, last) = d.on();
            let (x, z) = (column(first), column(last));
            (z >= 0 && x <= end).then(|| Bar {
                d,
                x: usize::try_from(x.max(0)).unwrap_or(0),
                z: usize::try_from(z.min(end)).unwrap_or(0),
                lane: 0,
            })
        })
        .collect();
    bars.sort_by_key(|b| (b.x, !b.d.is_long(), std::cmp::Reverse(b.z), b.d.start));
    // For each row, the first column still free: bars come by first column.
    let mut free: Vec<usize> = Vec::new();
    for b in &mut bars {
        b.lane = free.iter().position(|f| *f <= b.x).unwrap_or(free.len());
        if b.lane == free.len() {
            free.push(0);
        }
        free[b.lane] = b.z + 1;
    }
    bars
}

fn chip(ctx: &Ctx, b: &Bar, hidden: bool, row: usize) -> Markup {
    let (d, cal) = (b.d, &ctx.cals[b.d.cal]);
    html! {
        a class={ "ev mchip " (mark(cal, d)) " x" (b.x) " s" (b.z - b.x + 1) " r" (b.lane + row) }
            href=(link(ctx, d)) data-card data-ev=[data(&cal.id, d)] data-x=(b.x) data-z=(b.z) data-r=(b.lane)
            aria-label=(spoken(ctx, d)) hidden[hidden] draggable="false" {
            (icon(cal.icon))
            @if d.days.is_none() { span class="tnum" { (words::time(d.start)) } }
            span class="ell" { (title(ctx.l, &d.title)) }
        }
    }
}

/// Whether a day under the bar has more events than `max` rows.
fn is_hidden(b: &Bar, counts: &[usize], max: usize) -> bool {
    let crowded = counts[b.x..=b.z].iter().any(|n| *n > max);
    b.lane >= if crowded { max - 1 } else { max }
}

pub fn month(ctx: &Ctx, dates: &Dates) -> Markup {
    let l = ctx.l;
    let (from, rows) = month_range(ctx);
    let first = ctx.day.with_day(1).unwrap_or(ctx.day);
    html! {
        div class="month" data-more=(t(l, "more", "de plus")) {
            div class="mhead" aria-hidden="true" {
                @for i in 0..7 {
                    @let day = words::weekday(l, words::of(from) + i);
                    span { span class="only-desk" { (words::weekday_short(l, words::of(from) + i)) } span class="only-phone" { (day.chars().next().unwrap_or_default().to_uppercase()) } }
                }
            }
            @for row in 0..rows {
                @let start = from + Days::new(row * 7);
                @let bars = lanes(dates.list.iter(), start, 7);
                @let counts: Vec<usize> = (0..7).map(|i| bars.iter().filter(|b| b.x <= i && b.z >= i).count()).collect();
                div class="mrow" {
                    @for (i, count) in counts.iter().enumerate() {
                        @let day = start + Days::new(i as u64);
                        @let more = counts[i] - bars.iter().filter(|b| b.x <= i && b.z >= i && !is_hidden(b, &counts, SHOWN)).count();
                        div class={ "mcell x" (i) @if day.month() != first.month() { " is-out" } @if day == ctx.day { " is-sel" } } data-day=(day) data-n=(count) {
                            a class="mcell__open" href=(ctx.url(View::Month, day)) data-cell aria-current=[(day == ctx.day).then_some("date")]
                                aria-label={ (words::long(l, day, ctx.today())) ", " (plural(l, *count, t(l, "event", "événement"), t(l, "events", "événements"))) } {}
                            a class={ "dnum" @if day == ctx.today() { " is-today" } } href=(ctx.url(View::Day, day)) tabindex="-1" aria-hidden="true" {
                                @if day.day() == 1 { span class="only-desk" { (words::day_month(l, day)) } span class="only-phone" { "1" } } @else { (day.day()) }
                            }
                            span class="mdots" aria-hidden="true" {
                                @for b in bars.iter().filter(|b| b.x <= i && b.z >= i).take(3) { (tile(&ctx.cals[b.d.cal], "tile--dot")) }
                            }
                            a class="more" href={ (HOME) "/day?d=" (day) } data-card hidden[more == 0] { (more) " " (t(l, "more", "de plus")) }
                        }
                    }
                    @for b in bars.iter().filter(|b| b.lane < LANES) { (chip(ctx, b, is_hidden(b, &counts, SHOWN), 2)) }
                }
            }
            section class="dayunder only-phone" {
                h2 { (words::capital(&words::long(l, ctx.day, ctx.today()))) }
                (day_rows(ctx, dates, ctx.day))
            }
        }
    }
}

/// The first day of a month's grid and its weeks.
pub fn month_range(ctx: &Ctx) -> (NaiveDate, u64) {
    let first = ctx.day.with_day(1).unwrap_or(ctx.day);
    let from = ctx.week_start(first);
    let next = first + Months::new(1);
    let days = u64::try_from((next - from).num_days()).unwrap_or(35);
    (from, days.div_ceil(7))
}

/// The events of one day, one below the other.
pub fn day_rows(ctx: &Ctx, dates: &Dates, day: NaiveDate) -> Markup {
    let on: Vec<&Date> = dates
        .list
        .iter()
        .filter(|d| {
            let (first, last) = d.on();
            first <= day && day <= last
        })
        .collect();
    html! {
        @if on.is_empty() {
            p class="muted small nothing" { (t(ctx.l, "Nothing planned.", "Rien de prévu.")) }
        } @else {
            div class="rows" { @for d in on { (row(ctx, d)) } }
        }
    }
}

fn row(ctx: &Ctx, d: &Date) -> Markup {
    let l = ctx.l;
    let cal = &ctx.cals[d.cal];
    html! {
        a class={ "arow" @if d.off { " is-off" } } href=(link(ctx, d)) data-card data-ev=[data(&cal.id, d)] draggable="false" {
            (tile(cal, if d.unsure { "is-asked" } else { "" }))
            span class="arow__time tnum" {
                @if d.days.is_some() { (t(l, "All day", "Toute la journée")) }
                @else { (words::time(d.start)) @if d.end > d.start { span class="muted" { " " (words::hours(l, d).split_once(' ').map_or("", |x| x.1)) } } }
            }
            span class="arow__text" {
                span class="strong" { (title(l, &d.title)) }
                span class="muted small" {
                    @if !d.place.is_empty() { (d.place) " · " }
                    @if d.off { (t(l, "Off", "Annulé")) " · " } @else if d.unsure { (t(l, "Not sure", "À confirmer")) " · " }
                    (cal.name)
                }
            }
        }
    }
}

/// An event of the hours on one day, with its place beside those at the same time.
struct Block<'a> {
    d: &'a Date,
    /// Minutes of that day.
    from: i64,
    to: i64,
    column: usize,
    of: usize,
}

fn blocks(dates: &[Date], day: NaiveDate) -> Vec<Block<'_>> {
    let start = day.and_time(NaiveTime::MIN);
    let mut out: Vec<Block> = dates
        .iter()
        .filter(|d| !d.is_long())
        .filter_map(|d| {
            let from = (d.start - start).num_minutes().max(0);
            let to = (d.end - start).num_minutes().min(1440);
            let on = d.start.date() == day || (d.start.date() < day && to > 0);
            (on && from < 1440).then_some(Block {
                d,
                from,
                to: to.max(from),
                column: 0,
                of: 1,
            })
        })
        .collect();
    out.sort_by_key(|b| (b.from, std::cmp::Reverse(b.to)));
    let drawn = |b: &Block| b.to.max(b.from + SHORTEST);
    let mut i = 0;
    while i < out.len() {
        // Those that overlap in a chain share the width.
        let mut ends: Vec<i64> = Vec::new();
        let mut last = i64::MIN;
        let mut next = i;
        while next < out.len() && (next == i || out[next].from < last) {
            let b = &out[next];
            let (from, end) = (b.from, drawn(b));
            let column = ends.iter().position(|e| *e <= from).unwrap_or(ends.len());
            let column = column.min(COLUMNS - 1);
            if column == ends.len() {
                ends.push(end);
            } else {
                ends[column] = ends[column].max(end);
            }
            out[next].column = column;
            last = last.max(end);
            next += 1;
        }
        for b in &mut out[i..next] {
            b.of = ends.len();
        }
        i = next;
    }
    out
}

fn block(ctx: &Ctx, b: &Block) -> Markup {
    let l = ctx.l;
    let (d, cal) = (b.d, &ctx.cals[b.d.cal]);
    let length = b.to - b.from;
    html! {
        a class={ "ev block " (mark(cal, d)) " h" (b.from / 60) " m" (b.from % 60) " e" (b.to / 60) " f" (b.to % 60)
            " c" (b.column) " of" (b.of) @if length < 45 { " block--s" } }
            href=(link(ctx, d)) data-card data-ev=[data(&cal.id, d)] aria-label=(spoken(ctx, d)) draggable="false" {
            span class="block__t" { (icon(cal.icon)) span { (title(l, &d.title)) } }
            span class="block__h tnum" { (words::hours(l, d)) }
            @if length >= 75 && !d.place.is_empty() { span class="block__h" { (d.place) } }
            @if d.movable && d.start.date() == d.end.date() { i class="grab" {} }
        }
    }
}

/// The hours of one day or of a week. A phone shows three days of the week.
pub fn hours(ctx: &Ctx, dates: &Dates) -> Markup {
    let l = ctx.l;
    let (from, n) = ctx.hours_range();
    let days: Vec<NaiveDate> = (0..n as u64).map(|i| from + Days::new(i)).collect();
    let near = ctx.near();
    let week = ctx.week_start(ctx.day);
    let long = || dates.list.iter().filter(|d| d.is_long());
    let all_day = |from: NaiveDate, n: usize, class: &str| {
        html! {
            div class={ "wk__all " (class) } {
                span class="tiny muted wk__alll" { (t(l, "All day", "Journée")) }
                div class="wk__allg" {
                    @for i in 0..n { span class={ "wk__allc x" (i) } data-day=(from + Days::new(i as u64)) data-cell {} }
                    @for b in lanes(long(), from, n) { (chip(ctx, &b, false, 1)) }
                }
            }
        }
    };
    html! {
        div class={ "wk wk--" (n) } {
            nav class="strip only-phone" aria-label=(t(l, "Days of the week", "Jours de la semaine")) {
                @for i in 0..7 {
                    @let day = week + Days::new(i);
                    @let on = if n == 1 { day == ctx.day } else { near.contains(&day) };
                    a href=(ctx.url(ctx.view, day)) class=[on.then_some("is-on")] aria-label=(words::long(l, day, ctx.today())) {
                        span { (words::weekday(l, words::of(day)).chars().next().unwrap_or_default().to_uppercase()) }
                        span class={ "dnum" @if day == ctx.today() { " is-today" } } { (day.day()) }
                    }
                }
            }
            div class="wk__head only-desk" {
                span class="wk__no tiny muted" { @if n == 7 && ctx.prefs.week_numbers { (t(l, "Week", "Sem.")) " " (Ctx::week_number(from)) } }
                @for day in &days {
                    @let now = *day == ctx.today();
                    a class="wk__day" href=(ctx.url(View::Day, *day)) aria-label=(words::long(l, *day, ctx.today())) {
                        span class={ "tiny " (if now { "strong" } else { "muted" }) } { (if n == 1 { words::weekday(l, words::of(*day)) } else { words::weekday_short(l, words::of(*day)) }) }
                        span class={ "dnum dnum--l" @if now { " is-today" } } { (day.day()) }
                    }
                }
            }
            @if n == 1 { (all_day(from, 1, "")) } @else {
                (all_day(from, n, "only-desk"))
                (all_day(near[0], near.len(), "wk__all--near only-phone"))
            }
            div class="scroll wk__scroll" tabindex="0" aria-label=(t(l, "Hours", "Heures")) {
                div class="wk__body" {
                    div class="wk__hours tiny muted tnum" aria-hidden="true" { @for h in 1..24 { span class={ "h" (h) } { (format!("{h:02}:00")) } } }
                    @for day in &days {
                        div class={ "wk__col" @if n > 1 && !near.contains(day) { " is-far" } } data-day=(day) data-slot {
                            @for b in blocks(&dates.list, *day) { (block(ctx, &b)) }
                            @if *day == ctx.today() { i class={ "nowline h" (ctx.now.hour()) " m" (ctx.now.minute()) } {} }
                        }
                    }
                }
            }
        }
    }
}

/// Events below their day, for the list and the search.
pub fn by_day(ctx: &Ctx, dates: &[Date], from: Option<NaiveDate>) -> Markup {
    let l = ctx.l;
    let on = |d: &Date| from.map_or_else(|| d.on().0, |from| d.on().0.max(from));
    let mut order: Vec<&Date> = dates.iter().collect();
    if from.is_some() {
        order.sort_by_key(|d| (on(d), d.days.is_none(), d.start));
    }
    let groups: Vec<&[&Date]> = order.chunk_by(|a, b| on(a) == on(b)).collect();
    let month = |i: usize| on(groups[i][0]).with_day(1);
    html! {
        @for (i, group) in groups.iter().copied().enumerate() {
            @let day = on(group[0]);
            @if i == 0 || month(i) != month(i - 1) {
                h2 class="amonth" { (words::month_year(l, day)) }
            }
            section class="aday" {
                a class="aday__d" href=(ctx.url(View::Day, day)) aria-label=(words::long(l, day, ctx.today())) {
                    span class={ "dnum dnum--l" @if day == ctx.today() { " is-today" } } { (day.day()) }
                    span class={ "small " (if day == ctx.today() { "strong" } else { "muted" }) } {
                        (if day == ctx.today() { t(l, "Today", "Auj.") } else { words::weekday_short(l, words::of(day)) })
                    }
                }
                div class="rows" { @for d in group { (row(ctx, d)) } }
            }
        }
    }
}

pub fn list(ctx: &Ctx, dates: &Dates) -> Markup {
    let l = ctx.l;
    html! {
        div class="scroll pad" {
            @if dates.list.is_empty() {
                @let none = ctx.cals.iter().all(|c| c.hidden);
                (empty("calendar-days", if none {
                    t(l, "No calendar is ticked in the menu.", "Aucun agenda n'est coché dans le menu.")
                } else {
                    t(l, "Nothing planned for the next 30 days.", "Rien de prévu les 30 prochains jours.")
                }, &html! { a class="btn btn--primary" href=(ctx.new_url()) { (icon("plus")) (t(l, "New event", "Nouvel événement")) } }))
            } @else { (by_day(ctx, &dates.list, Some(ctx.day))) }
        }
    }
}

/// Said when some events were left out.
pub fn too_many(l: Lang) -> Markup {
    note(
        "info",
        &html! { (t(l, "There are too many events here to show them all. Untick a calendar.", "Il y a trop d'événements ici pour tous les montrer. Décoche un agenda.")) },
    )
}

/// The month beside the calendars, with the days of `view`.
pub fn mini(ctx: &Ctx, shown: NaiveDate) -> Markup {
    let l = ctx.l;
    let first = shown.with_day(1).unwrap_or(shown);
    let from = ctx.week_start(first);
    let turn = |to: Option<NaiveDate>, glyph: &str, label: &str| {
        html! {
            @if let Some(to) = to {
                a class="icon-btn" href={ (ctx.url(ctx.view, ctx.day)) "&mini=" (to) } aria-label=(label) { (icon(glyph)) }
            }
        }
    };
    html! {
        div class="mini only-desk" {
            div class="mini__head" {
                span class="strong small" { (words::month_year(l, first)) }
                span {
                    (turn(first.checked_sub_months(Months::new(1)), "chevron-left", t(l, "Month before", "Mois précédent")))
                    (turn(first.checked_add_months(Months::new(1)), "chevron-right", t(l, "Month after", "Mois suivant")))
                }
            }
            div class="mini__g" {
                @for i in 0..7 { span class="tiny muted" aria-hidden="true" { (words::weekday(l, words::of(from) + i).chars().next().unwrap_or_default().to_uppercase()) } }
                @for i in 0..42 {
                    @let day = from + TimeDelta::days(i);
                    a href=(ctx.url(ctx.view, day)) aria-label=(words::long(l, day, ctx.today())) aria-current=[(day == ctx.day).then_some("date")]
                        class={ @if day == ctx.today() { "is-today" } @else if day == ctx.day { "is-sel" } @if day.month() != first.month() { " is-out" } } { (day.day()) }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn date(from: (u32, u32), to: (u32, u32), days: bool) -> Date {
        Date {
            cal: 0,
            object: String::new(),
            key: String::new(),
            tag: String::new(),
            title: String::new(),
            place: String::new(),
            start: on(from.0).and_hms_opt(from.1, 0, 0).unwrap(),
            end: on(to.0).and_hms_opt(to.1, 0, 0).unwrap(),
            days: days.then(|| (on(from.0), on(to.0))),
            repeats: false,
            movable: true,
            off: false,
            unsure: false,
        }
    }

    #[test]
    fn events_at_the_same_time_stand_side_by_side() {
        let dates = [
            date((1, 9), (1, 12), false),
            date((1, 9), (1, 10), false),
            date((1, 10), (1, 11), false),
            date((1, 13), (1, 14), false),
        ];
        let out: Vec<_> = blocks(&dates, on(1))
            .iter()
            .map(|b| (b.column, b.of))
            .collect();
        assert_eq!(out, [(0, 2), (1, 2), (1, 2), (0, 1)]);

        let many: Vec<Date> = (0..40).map(|_| date((1, 9), (1, 10), false)).collect();
        assert!(
            blocks(&many, on(1))
                .iter()
                .all(|b| b.of == COLUMNS && b.column < COLUMNS)
        );
    }

    #[test]
    fn a_night_is_on_both_days() {
        let dates = [date((1, 22), (2, 6), false), date((1, 20), (2, 0), false)];
        let day = |d| -> Vec<_> {
            blocks(&dates, on(d))
                .iter()
                .map(|b| (b.from, b.to))
                .collect()
        };
        assert_eq!(day(1), [(1200, 1440), (1320, 1440)]);
        assert_eq!(day(2), [(0, 360)]);
        assert_eq!(day(3), []);
    }

    #[test]
    fn long_events_come_first_and_never_overlap() {
        let dates = [
            date((8, 9), (8, 10), false),
            date((5, 0), (9, 0), true),
            date((7, 0), (7, 0), true),
            date((9, 0), (20, 0), true),
        ];
        let out: Vec<_> = lanes(dates.iter(), on(7), 7)
            .iter()
            .map(|b| (b.x, b.z, b.lane))
            .collect();
        assert_eq!(out, [(0, 2, 0), (0, 0, 1), (1, 1, 1), (2, 6, 1)]);
    }
}
