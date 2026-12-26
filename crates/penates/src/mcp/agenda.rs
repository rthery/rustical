//! The calendar pages' reads and writes, with the access rules of the MCP tools. See Lific
//! PEN-DOC-27.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use caldata::component::GetContentLines;
use caldata::{CalendarInnerData, IcalEvent};
use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};
use chrono_tz::Tz;
use penates_core::auth::McpCaller;
use penates_core::mcp::ToolError;
use penates_core::words::Query;
use rusqlite::{OptionalExtension, params};
use rustical_ical::CalendarObject;
use rustical_store::auth::{AuthenticationProvider, Principal};
use rustical_store::{
    AddressbookStore, Calendar, CalendarQuery, CalendarReadStore, CalendarStore,
    CalendarWriteStore, CombinedCalendarStore, Edit, ObjectEdit, PrefixedCalendarStore,
};
use serde_json::{Value, json};

use super::meaning::{Texts, find};
use super::series::{At, Change, Form, Rule, Series, nth_weekday, reminders};
use super::{
    MAX_EVENT_DAYS, MAX_OCCURRENCES, MAX_TEXT, MAX_TITLE, PRODID, Span, Tools, When, calendar_id,
    event_texts, generate, holds_events, import_event, invitations, is_emoji, is_invisible,
    is_recurring, line, prop, raw_prop, rrule_arg, span, stamp, text, value_tz,
};
use crate::Penates;
use crate::agenda::{
    Agenda, Answer, Cal, Date, Dates, Detail, Done, Every, Guest, ICONS, Invitation, Invitations,
    Mail, Prefs, Ref, Repeat, Repeats, Result, Save, Scope, Search, Shade, Shared, Tell, Times,
    User, Why,
};

/// Per person: the icon and shade of each calendar and whether it is hidden, settings, and the
/// mails asked for.
pub const SCHEMA: &str = "
CREATE TABLE calendar_look (
    user_id INTEGER NOT NULL,
    owner TEXT NOT NULL,
    calendar TEXT NOT NULL,
    icon TEXT NOT NULL,
    shade TEXT NOT NULL,
    hidden INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, owner, calendar)
) STRICT, WITHOUT ROWID;
CREATE TABLE calendar_prefs (
    user_id INTEGER PRIMARY KEY,
    week_start INTEGER NOT NULL,
    week_numbers INTEGER NOT NULL,
    length INTEGER NOT NULL,
    reminder INTEGER
) STRICT;
CREATE TABLE mail_asked (
    user_id INTEGER NOT NULL,
    send TEXT NOT NULL,
    at INTEGER NOT NULL,
    ended INTEGER NOT NULL,
    PRIMARY KEY (user_id, send)
) STRICT, WITHOUT ROWID;
";

/// Longest range of dates of one page.
const MAX_DAYS: i64 = 62;
/// Most dates of one page.
const MAX_DATES: usize = 3000;
const MAX_FOUND: usize = 100;
/// Working out dates stops after this long, with what it has.
const MAX_WORK: Duration = Duration::from_secs(2);
/// How far a search looks at the dates of a series.
const SEARCH_DAYS: i64 = 400;
const MAX_REMINDERS: usize = 10;
const MAX_REMINDER: i64 = 60 * 24 * 60;
/// Changes that can be undone, per person.
const MAX_UNDO: usize = 10;
const MAX_UNDO_BYTES: usize = 1 << 20;
const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
const ADDRESS_KEPT: Duration = Duration::from_secs(600);
/// Characters of a title or a place shown in a list.
const SHOWN: usize = 300;

/// One object written, as it was and as it became; `None` where it was not there.
struct Step {
    owner: String,
    calendar: String,
    object: String,
    before: Option<String>,
    after: Option<String>,
}

impl Step {
    fn changing(cal: &Calendar, id: &str, old: &CalendarObject, after: Option<String>) -> Self {
        Self {
            owner: cal.principal.clone(),
            calendar: cal.id.clone(),
            object: id.to_owned(),
            before: Some(old.get_ics().to_owned()),
            after,
        }
    }

    fn edit(&self, back: bool) -> Result<ObjectEdit> {
        let read =
            |ics: &str| CalendarObject::from_ics(ics.to_owned()).map_err(|_| Why::Unreadable);
        let (from, to) = if back {
            (&self.after, &self.before)
        } else {
            (&self.before, &self.after)
        };
        let edit = match (from, to) {
            (Some(old), Some(new)) => Edit::Replace {
                object: read(new)?,
                old: old.clone(),
            },
            (Some(old), None) => Edit::Trash { old: old.clone() },
            // What was sent to the guests since is in the trashed copy.
            (None, Some(_)) if back => Edit::Restore,
            (None, Some(new)) => Edit::Add(read(new)?),
            (None, None) => return Err(Why::Internal),
        };
        Ok(ObjectEdit {
            principal: self.owner.clone(),
            collection: self.calendar.clone(),
            object_id: self.object.clone(),
            edit,
        })
    }
}

/// How long a mail that was asked for is remembered.
const ASKED_DAYS: i64 = 30;
/// How it ended, in `mail_asked`. One that a stop cut short stays unsure.
const UNSURE: i64 = 0;
const LEFT: i64 = 1;
const NOT_KEPT: i64 = 2;
/// Invitations shown at once.
const MAX_INVITATIONS: usize = 50;

struct Undoable {
    id: String,
    steps: Vec<Step>,
}

struct Pages<AP: AuthenticationProvider, AS> {
    tools: Tools<AP, AS>,
    undo: Mutex<HashMap<i64, VecDeque<Undoable>>>,
    /// Each person's own address, asked of the mail service.
    addresses: Mutex<HashMap<i64, (Instant, Option<String>)>>,
}

impl<AP: AuthenticationProvider> Penates<AP> {
    /// The calendars for the pages, over `RustiCal`'s stores.
    pub fn agenda<AS, CS>(self: &Arc<Self>, addr_store: Arc<AS>, cal_store: Arc<CS>) -> Shared
    where
        AS: AddressbookStore + PrefixedCalendarStore,
        CS: CalendarStore,
    {
        Arc::new(Pages {
            tools: Tools {
                penates: Arc::clone(self),
                cal: CombinedCalendarStore::new(cal_store).with_store(Arc::clone(&addr_store)),
                addr: addr_store,
            },
            undo: Mutex::default(),
            addresses: Mutex::default(),
        })
    }
}

fn why(e: ToolError) -> Why {
    match e {
        ToolError::NotFound => Why::Gone,
        ToolError::Forbidden => Why::ReadOnly,
        ToolError::Invalid(_) => Why::Unreadable,
        ToolError::Internal(e) => {
            tracing::error!(error = %e, "calendar page failed");
            Why::Internal
        }
    }
}

fn store(e: rustical_store::Error) -> Why {
    match e {
        rustical_store::Error::Changed | rustical_store::Error::AlreadyExists => Why::Changed,
        e => why(super::store_err(e)),
    }
}

fn database(e: impl std::fmt::Display) -> Why {
    tracing::error!(error = %e, "calendar settings failed");
    Why::Internal
}

/// What the mail service refused.
fn mail(e: ToolError) -> Why {
    match e {
        ToolError::Invalid(m) if m.contains("mail account") => Why::Mailbox,
        ToolError::Invalid(m) if m == invitations::UNSEEN => Why::Unseen,
        ToolError::Invalid(m) => {
            tracing::warn!(reason = %m, "invitation refused");
            Why::Mail
        }
        e => why(e),
    }
}

/// Text from an event with nothing that hides or reorders it.
pub fn plain(value: &str) -> String {
    let mut last = ' ';
    value
        .chars()
        .filter(|&c| {
            let joins = matches!(c, '\u{200d}' | '\u{fe0f}' | '\u{fe0e}' | '\u{20e3}')
                && (is_emoji(last) || last == '\u{fe0f}' || last.is_ascii_digit());
            let keep = joins || (!is_invisible(c) && (!c.is_control() || c == '\n'));
            if keep {
                last = c;
            }
            keep
        })
        .collect()
}

/// [`plain`] on one line, cut to what a list shows.
fn short(value: &str) -> String {
    let cut = value
        .char_indices()
        .nth(SHOWN)
        .map_or(value, |(i, _)| &value[..i]);
    plain(cut).replace('\n', " ").trim().to_owned()
}

fn tag(object: &CalendarObject) -> String {
    let etag = object.get_etag();
    etag.trim_matches('"').chars().take(24).collect()
}

const fn event(object: &CalendarObject) -> Option<(&IcalEvent, &Vec<IcalEvent>)> {
    match object.get_inner().get_inner() {
        CalendarInnerData::Event(master, overrides) => Some((master, overrides)),
        _ => None,
    }
}

/// How the person stands to an event: whether it is off, and whether it is unsure.
fn standing(ev: &IcalEvent, me: Option<&str>) -> (bool, bool) {
    let status = raw_prop(ev, "STATUS")
        .unwrap_or_default()
        .to_ascii_uppercase();
    let organizer = organizer(ev);
    let mine = organizer.is_none() || organizer.as_deref() == me;
    let answer = me.filter(|_| !mine).and_then(|me| {
        ev.get_named_content_line("ATTENDEE")
            .iter()
            .find(|l| invitations::address(l).as_deref() == Some(me))
            .map(|l| l.params.get_param("PARTSTAT").map(str::to_ascii_uppercase))
    });
    let answer = answer.map(|a| a.unwrap_or_else(|| "NEEDS-ACTION".into()));
    let off = status == "CANCELLED" || answer.as_deref() == Some("DECLINED");
    let unsure =
        status == "TENTATIVE" || matches!(answer.as_deref(), Some("NEEDS-ACTION" | "TENTATIVE"));
    (off, unsure && !off)
}

/// The organizer's address, or their other name when it is not a mail address.
fn organizer(ev: &IcalEvent) -> Option<String> {
    ev.get_named_content_line("ORGANIZER")
        .first()
        .map(|l| invitations::address(l).unwrap_or_else(|| l.value.trim().to_ascii_lowercase()))
}

/// What stays the same for every date of an object.
struct Shown<'a> {
    cal: usize,
    object: &'a str,
    tag: &'a str,
    recurring: bool,
    movable: bool,
    me: Option<&'a str>,
    zone: Tz,
}

impl Shown<'_> {
    fn date(&self, occ: &IcalEvent, s: &Span) -> Date {
        let local = |t: DateTime<Utc>| t.with_timezone(&self.zone).naive_local();
        let (off, unsure) = standing(occ, self.me);
        let title = occ.summary.as_ref().map(|t| super::unescape(&t.0));
        Date {
            cal: self.cal,
            object: self.object.to_owned(),
            key: occ
                .get_recurid()
                .filter(|_| self.recurring)
                .map_or_default(|r| At::typed(&r.0).key()),
            tag: self.tag.to_owned(),
            title: short(&title.unwrap_or_default()),
            place: short(&prop(occ, "LOCATION").unwrap_or_default()),
            start: local(s.start),
            end: local(s.end),
            days: s.days,
            repeats: self.recurring,
            movable: self.movable,
            off,
            unsure,
        }
    }
}

/// Midnight of `day` in `zone`.
fn midnight(day: NaiveDate, zone: Tz) -> DateTime<Utc> {
    super::series::place(day.and_time(NaiveTime::MIN), zone)
}

/// Whether the rule of a series ended before `day`, so that its dates need no working out.
fn is_over(master: &IcalEvent, overrides: &[IcalEvent], day: NaiveDate) -> bool {
    let limit = day - TimeDelta::days(MAX_EVENT_DAYS + 2);
    overrides.is_empty()
        && master.rdate.is_empty()
        && !master.rrule.is_empty()
        && raw_prop(master, "RRULE")
            .and_then(|r| {
                let until = Rule::read(&r).get("UNTIL")?.get(..8)?.to_owned();
                NaiveDate::parse_from_str(&until, "%Y%m%d").ok()
            })
            .is_some_and(|until| {
                let length = master.get_effective_duration().unwrap_or_default();
                until < limit || until + TimeDelta::days(length.num_days() + 2) < day
            })
}

type Objects = Vec<(usize, Calendar, bool, Vec<(String, CalendarObject)>)>;

/// The dates of `objects` that overlap `first..=last`.
fn between(
    objects: &Objects,
    first: NaiveDate,
    last: NaiveDate,
    zone: Tz,
    me: Option<&str>,
) -> Dates {
    let until = Instant::now() + MAX_WORK;
    let (start, end) = (
        midnight(first, zone),
        midnight(last.succ_opt().unwrap_or(last), zone),
    );
    let mut out = Dates::default();
    for (index, _, writable, objects) in objects {
        for (id, object) in objects {
            let Some((master, overrides)) = event(object) else {
                continue;
            };
            if is_over(master, overrides, first) {
                continue;
            }
            if out.list.len() >= MAX_DATES || Instant::now() > until {
                out.more = true;
                return out;
            }
            let owner = organizer(master);
            let tag = tag(object);
            let shown = Shown {
                cal: *index,
                object: id,
                tag: &tag,
                recurring: is_recurring(master, overrides),
                movable: *writable && (owner.is_none() || owner.as_deref() == me),
                me,
                zone,
            };
            let length = master.get_effective_duration().unwrap_or_default();
            let from = start - length.clamp(TimeDelta::zero(), TimeDelta::days(MAX_EVENT_DAYS));
            let dates =
                master.expand_recurrence(Some(from), Some(end), MAX_OCCURRENCES, overrides.clone());
            out.more |= dates.len() >= usize::from(MAX_OCCURRENCES);
            for occ in dates {
                let s = span(&occ, Some(zone));
                if s.overlaps(start, end) {
                    out.list.push(shown.date(&occ, &s));
                }
            }
        }
    }
    out.list.truncate(MAX_DATES);
    out.list.sort_by(|a, b| {
        (a.start, b.days.is_some(), b.end, &a.title).cmp(&(
            b.start,
            a.days.is_some(),
            a.end,
            &b.title,
        ))
    });
    out
}

/// What the search page reads of an event.
fn texts(ev: &IcalEvent) -> Texts {
    let mut out = event_texts(ev);
    for l in ev.get_named_content_line("ATTENDEE") {
        if let Some(name) = l.params.get_param("CN") {
            out.name(name);
        }
        let address = l
            .value
            .get(..7)
            .filter(|s| s.eq_ignore_ascii_case("mailto:"));
        out.address(&l.value[address.map_or(0, str::len)..]);
    }
    out
}

/// The dates of the events that hold the words: of a series, the nearest one.
fn matching(
    objects: &Objects,
    query: &Query,
    today: NaiveDate,
    past: bool,
    zone: Tz,
    me: Option<&str>,
) -> Dates {
    let now = midnight(today, zone);
    let (from, to) = if past {
        (now - TimeDelta::days(SEARCH_DAYS), now)
    } else {
        (now, now + TimeDelta::days(SEARCH_DAYS))
    };
    let events = objects.iter().flat_map(|(_, _, _, objects)| objects);
    let all: Vec<Texts> = events
        .filter_map(|(_, object)| event(object))
        .flat_map(|(master, overrides)| std::iter::once(master).chain(overrides))
        .map(texts)
        .collect();
    let (meant, how) = find(query, all.iter());
    drop(all);
    let mut out = Dates {
        how,
        ..Dates::default()
    };
    let Some(meant) = meant else {
        return out;
    };
    let until = Instant::now() + MAX_WORK;
    let holds = |ev: &IcalEvent| meant.fit(&texts(ev)).is_some();
    for (index, _, _, objects) in objects {
        for (id, object) in objects {
            let Some((master, overrides)) = event(object) else {
                continue;
            };
            if !holds(master) && !overrides.iter().any(holds) {
                continue;
            }
            if Instant::now() > until {
                out.more = true;
                break;
            }
            let recurring = is_recurring(master, overrides);
            let tag = tag(object);
            let shown = Shown {
                cal: *index,
                object: id,
                tag: &tag,
                recurring,
                movable: false,
                me,
                zone,
            };
            let dates = master
                .expand_recurrence(Some(from), Some(to), MAX_OCCURRENCES, overrides.clone())
                .into_iter()
                .filter(|occ| holds(occ))
                .map(|occ| (span(&occ, Some(zone)), occ))
                .filter(|(s, _)| if past { s.end <= now } else { s.end > now });
            let nearest = if past {
                dates.max_by_key(|(s, _)| s.start)
            } else {
                dates.min_by_key(|(s, _)| s.start)
            };
            out.list
                .extend(nearest.map(|(s, occ)| shown.date(&occ, &s)));
        }
    }
    out.list.sort_by_key(|d| d.start);
    if past {
        out.list.reverse();
    }
    out.more |= out.list.len() > MAX_FOUND;
    out.list.truncate(MAX_FOUND);
    out
}

/// What a rule says, as far as the pages can.
/// `start` is the day of a date for the event itself, `ahead` how many days later it is in
/// `zone`, where the pages are.
fn repeat_of(rule: &Rule, start: NaiveDate, ahead: i64, zone: Tz) -> Repeat {
    let mut out = Repeat {
        every: match rule.get("FREQ") {
            Some("DAILY") => Every::Day,
            Some("WEEKLY") => Every::Week,
            Some("MONTHLY") => Every::Month,
            Some("YEARLY") => Every::Year,
            _ => Every::Other,
        },
        interval: rule.get("INTERVAL").map_or(1, |i| i.parse().unwrap_or(1)),
        count: rule.get("COUNT").and_then(|c| c.parse().ok()),
        until: rule.get("UNTIL").and_then(|u| {
            let day = NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok()?;
            let utc = u
                .strip_suffix('Z')
                .and_then(|t| NaiveDateTime::parse_from_str(t, "%Y%m%dT%H%M%S").ok());
            Some(utc.map_or(day, |t| t.and_utc().with_timezone(&zone).date_naive()))
        }),
        ..Repeat::default()
    };
    let named: Option<Vec<u8>> = rule.get("BYDAY").map_or_else(
        || Some(Vec::new()),
        |names| {
            names
                .split(',')
                .map(|n| {
                    let day = (0_i64..).zip(DAYS).find(|(_, d)| *d == n)?.0;
                    u8::try_from((day + ahead).rem_euclid(7)).ok()
                })
                .collect()
        },
    );
    let same_day = rule
        .get("BYMONTHDAY")
        .is_none_or(|d| d == start.day().to_string());
    let same_month = rule
        .get("BYMONTH")
        .is_none_or(|m| m == start.month().to_string());
    let special = [
        "BYSETPOS",
        "BYYEARDAY",
        "BYWEEKNO",
        "BYHOUR",
        "BYMINUTE",
        "BYSECOND",
    ]
    .iter()
    .any(|k| rule.get(k).is_some());
    let by_date = rule.has_any(&["BYMONTHDAY", "BYMONTH"]);
    match (out.every, named) {
        _ if special => out.every = Every::Other,
        (Every::Week, Some(days)) if !by_date => {
            out.weekdays = days;
            out.weekdays.sort_unstable();
        }
        (Every::Day, Some(days)) if !by_date => {
            // Every weekday, as some apps write it.
            if !days.is_empty() && out.interval == 1 {
                out.every = Every::Week;
                out.weekdays = days;
                out.weekdays.sort_unstable();
            } else if !days.is_empty() {
                out.every = Every::Other;
            }
        }
        (Every::Month | Every::Year, Some(days)) if days.is_empty() && same_day && same_month => {}
        (Every::Month, None) if !by_date && ahead == 0 => {
            let name = rule.get("BYDAY").unwrap_or_default();
            if name == nth_weekday(start, false) {
                out.nth = i8::try_from((start.day() - 1) / 7 + 1).ok();
            } else if name == nth_weekday(start, true) && name.starts_with("-1") {
                out.nth = Some(-1);
            } else {
                out.every = Every::Other;
            }
        }
        _ => out.every = Every::Other,
    }
    out
}

/// The rule of a form. Its UNTIL is a day, which [`Series`] completes.
fn rule_of(r: &Repeats, start: NaiveDate) -> Result<String> {
    let mut rule = String::from(match r.every {
        Every::Day => "FREQ=DAILY",
        Every::Week => "FREQ=WEEKLY",
        Every::Month => "FREQ=MONTHLY",
        Every::Year => "FREQ=YEARLY",
        Every::Other => return Err(Why::Rule),
    });
    let interval = r.interval.unwrap_or(1);
    if !(1..=99).contains(&interval) {
        return Err(Why::Time);
    }
    if interval > 1 {
        let _ = write!(rule, ";INTERVAL={interval}");
    }
    if r.every == Every::Week && !r.weekdays.is_empty() {
        let mut days = r.weekdays.clone();
        days.sort_unstable();
        days.dedup();
        let names: Option<Vec<&str>> = days
            .iter()
            .map(|d| DAYS.get(usize::from(*d)).copied())
            .collect();
        let _ = write!(rule, ";BYDAY={}", names.ok_or(Why::Time)?.join(","));
    }
    if r.every == Every::Month && r.same_weekday {
        // A month may have no fifth one.
        let last = start.day() > 28;
        let _ = write!(rule, ";BYDAY={}", nth_weekday(start, last));
    }
    match (r.until, r.count) {
        (Some(until), _) if until < start => return Err(Why::Order),
        (Some(until), _) => {
            let _ = write!(rule, ";UNTIL={}", until.format("%Y%m%d"));
        }
        (None, Some(count)) if (1..=999).contains(&count) => {
            let _ = write!(rule, ";COUNT={count}");
        }
        (None, Some(_)) => return Err(Why::Time),
        (None, None) => {}
    }
    rrule_arg(&rule).map_err(|_| Why::Often)
}

fn when_of(t: &Times, zone: Tz) -> Result<When> {
    let when = if t.all_day {
        When::AllDay(t.first, t.last)
    } else {
        let at = |day: NaiveDate, minutes: u16| {
            let time = NaiveTime::from_hms_opt(u32::from(minutes / 60), u32::from(minutes % 60), 0)
                .ok_or(Why::Time)?;
            Ok(super::series::place(day.and_time(time), zone))
        };
        When::Timed(at(t.first, t.from)?, at(t.last, t.to)?)
    };
    match when {
        When::Timed(start, end) if end < start => return Err(Why::Order),
        When::AllDay(first, last) if last < first => return Err(Why::Order),
        // An event of no length is allowed by the format, and other apps make some.
        When::Timed(start, end) if end == start => {}
        _ => when.check().map_err(|_| Why::Long)?,
    }
    let year = t.first.year();
    if (1900..=2200).contains(&year) {
        Ok(when)
    } else {
        Err(Why::Time)
    }
}

fn reminders_arg(given: &[i64]) -> Result<Vec<i64>> {
    let mut out = given.to_vec();
    out.sort_unstable();
    out.dedup();
    if out.len() > MAX_REMINDERS || out.iter().any(|m| !(-1440..=MAX_REMINDER).contains(m)) {
        return Err(Why::Time);
    }
    Ok(out)
}

/// The icon a calendar's name calls for, in English or French.
fn icon_of(name: &str) -> Option<&'static str> {
    const NAMES: [(&str, &[&str]); 9] = [
        ("house", &["famil", "home", "maison", "foyer"]),
        (
            "briefcase",
            &["work", "travail", "boulot", "bureau", "job", "pro"],
        ),
        (
            "graduation-cap",
            &[
                "school",
                "école",
                "ecole",
                "class",
                "étude",
                "vacances sco",
                "crèche",
            ],
        ),
        (
            "dumbbell",
            &[
                "sport", "gym", "club", "climb", "escalade", "foot", "tennis", "yoga",
            ],
        ),
        ("cake", &["birthday", "anniversaire"]),
        (
            "heart-pulse",
            &["health", "santé", "sante", "médic", "medic", "doctor"],
        ),
        (
            "gift",
            &["holiday", "férié", "fete", "fête", "vacances", "noël"],
        ),
        ("book-open", &["read", "book", "livre", "lecture"]),
        ("soup", &["meal", "menu", "repas", "cuisine", "food"]),
    ];
    let name = name.to_lowercase();
    NAMES
        .iter()
        .find(|(_, words)| words.iter().any(|w| name.contains(w)))
        .map(|(icon, _)| *icon)
}

/// What a calendar is, for the look it gets.
struct Kind<'a> {
    name: &'a str,
    birthdays: bool,
    shared: bool,
}

/// The icon and shade of each calendar: those kept, and for the others ones that no other
/// has, or at least not the calendars beside it.
fn looks(cals: &[Kind], kept: &[Option<(&'static str, Shade)>]) -> Vec<(&'static str, Shade)> {
    let mut out: Vec<Option<(&'static str, Shade)>> = kept.to_vec();
    for (i, cal) in cals.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        let used = |icon: &str, out: &[Option<(&str, Shade)>]| {
            out.iter().flatten().any(|(o, _)| *o == icon)
        };
        let usual = if cal.birthdays {
            Some("cake")
        } else {
            icon_of(cal.name).or(Some(if cal.shared { "users" } else { "user" }))
        };
        let icon = usual
            .filter(|u| !used(u, &out))
            .or_else(|| ICONS.into_iter().find(|n| *n != "cake" && !used(n, &out)))
            .or(usual)
            .unwrap_or("star");
        let times = |shade: Shade| out.iter().flatten().filter(|(_, s)| *s == shade).count();
        let beside = |shade: Shade| {
            [i.checked_sub(1), Some(i + 1)]
                .into_iter()
                .flatten()
                .filter_map(|n| out.get(n).copied().flatten())
                .any(|(_, s)| s == shade)
        };
        let shade = Shade::ALL
            .into_iter()
            .min_by_key(|s| (beside(*s), times(*s)))
            .unwrap_or(Shade::Solid);
        out[i] = Some((icon, shade));
    }
    out.into_iter()
        .map(|l| l.unwrap_or(("star", Shade::Solid)))
        .collect()
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Pages<AP, AS> {
    fn caller(user: &User) -> McpCaller {
        McpCaller {
            user: user.clone(),
            client_id: "pages".into(),
        }
    }

    async fn principal(&self, user: &User) -> Result<Principal> {
        self.tools.principal(&Self::caller(user)).await.map_err(why)
    }

    /// Calendars in the order of the pages, and whether each can be changed.
    async fn listed(&self, p: &Principal) -> Result<Vec<(Calendar, bool)>> {
        let mut cals: Vec<(Calendar, bool)> = self
            .tools
            .calendars(p)
            .await
            .map_err(why)?
            .into_iter()
            .filter(holds_events)
            .map(|c| {
                let writable = c.subscription_url.is_none() && !self.tools.cal.is_read_only(&c.id);
                (c, writable)
            })
            .collect();
        cals.sort_by_key(|(c, writable)| (!writable, c.principal != p.id, c.meta.order));
        Ok(cals)
    }

    fn home(&self, cals: &[Calendar]) -> Tz {
        self.tools
            .penates
            .timezone
            .or_else(|| self.tools.first_tz(cals))
            .unwrap_or(Tz::UTC)
    }

    async fn zone_of(&self, p: &Principal) -> Result<Tz> {
        if let Some(home) = self.tools.penates.timezone {
            return Ok(home);
        }
        Ok(self.home(&self.tools.calendars(p).await.map_err(why)?))
    }

    /// The person's own mail address, `None` without a mailbox.
    async fn me(&self, user: i64) -> Option<String> {
        self.tools.penates.nuntium_uid?;
        let known = |kept: &HashMap<i64, (Instant, Option<String>)>| {
            kept.get(&user)
                .filter(|(at, _)| at.elapsed() < ADDRESS_KEPT)
                .map(|(_, a)| a.clone())
        };
        let kept = known(
            &self
                .addresses
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        if let Some(address) = kept {
            return address;
        }
        let address = match self.tools.own_address(user).await {
            Ok(address) => Some(address),
            Err(ToolError::Invalid(m)) if m.contains("mail account") => None,
            // Asked again on the next page.
            Err(_) => return None,
        };
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(user, (Instant::now(), address.clone()));
        address
    }

    /// The events of the calendars of `cals` that may have a date in `query`.
    async fn objects(
        &self,
        p: &Principal,
        cals: &[Cal],
        query: CalendarQuery,
        wanted: impl Fn(&Cal) -> bool + Send + Sync,
    ) -> Result<Objects> {
        let mut out = Vec::new();
        for (index, cal) in cals.iter().enumerate().filter(|(_, c)| wanted(c)) {
            let known = self.tools.calendar(p, &cal.id).await.map_err(why)?;
            let objects = self
                .tools
                .cal
                .calendar_query(&known.principal, &known.id, query.clone())
                .await
                .map_err(store)?;
            out.push((index, known, !cal.read_only, objects));
        }
        Ok(out)
    }

    async fn find(&self, p: &Principal, event_ref: &Ref) -> Result<(Calendar, CalendarObject)> {
        super::id_arg(&event_ref.object, "o").map_err(|_| Why::Gone)?;
        let cal = self
            .tools
            .calendar(p, &event_ref.cal)
            .await
            .map_err(|_| Why::Gone)?;
        let object = self
            .tools
            .cal
            .get_object(&cal.principal, &cal.id, &event_ref.object, false)
            .await
            .map_err(store)?;
        if event(&object).is_none() {
            return Err(Why::Gone);
        }
        Ok((cal, object))
    }

    /// An event to change, whose version must be `tag`.
    async fn changeable(
        &self,
        p: &Principal,
        event_ref: &Ref,
        version: &str,
    ) -> Result<(Calendar, CalendarObject)> {
        let (cal, object) = self.find(p, event_ref).await?;
        let cal = self
            .tools
            .writable_calendar(p, &calendar_id(&cal))
            .await
            .map_err(|_| Why::ReadOnly)?;
        if tag(&object) != version {
            return Err(Why::Changed);
        }
        Ok((cal, object))
    }

    /// Whether the household organizes the event, so that its copy is the one to change.
    async fn is_ours(&self, user: i64, cal: &Calendar, ev: &IcalEvent, me: Option<&str>) -> bool {
        let Some(who) = organizer(ev) else {
            return ev.get_named_content_line(invitations::SENDER).is_empty();
        };
        if me == Some(who.as_str()) {
            return true;
        }
        let household = self
            .tools
            .household_among(user, &HashSet::from([who.as_str()]))
            .await;
        household.holds(&who, &cal.principal)
    }

    fn remember(&self, user: i64, steps: Vec<Step>) -> Option<String> {
        let size: usize = steps
            .iter()
            .flat_map(|s| [&s.before, &s.after])
            .flatten()
            .map(String::len)
            .sum();
        if size > MAX_UNDO_BYTES {
            return None;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mut undo = self.undo.lock().unwrap_or_else(PoisonError::into_inner);
        let list = undo.entry(user).or_default();
        list.push_back(Undoable {
            id: id.clone(),
            steps,
        });
        if list.len() > MAX_UNDO {
            list.pop_front();
        }
        drop(undo);
        Some(id)
    }

    /// Adds an event under `id`. A copy in the trash of that calendar makes place for it.
    async fn adding(&self, cal: &Calendar, id: &str, object: &CalendarObject) -> Result<Step> {
        let trashed = self
            .tools
            .stored_object(cal, object.get_uid())
            .await
            .map_err(why)?;
        Ok(Step {
            owner: cal.principal.clone(),
            calendar: cal.id.clone(),
            object: trashed.map_or_else(|| id.to_owned(), |(id, _)| id),
            before: None,
            after: Some(object.get_ics().to_owned()),
        })
    }

    /// Does all of `steps`, or takes them all back, or changes nothing.
    async fn write(&self, steps: &[Step], back: bool) -> Result<()> {
        let mut edits = steps
            .iter()
            .map(|s| s.edit(back))
            .collect::<Result<Vec<_>>>()?;
        if back {
            edits.reverse();
        }
        self.tools.cal.write_all(edits).await.map_err(store)
    }

    async fn create(&self, user: &User, p: &Principal, save: Save) -> Result<Done> {
        let target = save.cal.as_deref().ok_or(Why::Gone)?;
        let cal = self
            .tools
            .writable_calendar(p, target)
            .await
            .map_err(|e| match e {
                ToolError::NotFound => Why::Gone,
                _ => Why::ReadOnly,
            })?;
        let zone = self.zone_of(p).await?;
        let times = save.times.ok_or(Why::Time)?;
        let when = when_of(&times, zone)?;
        let title = written(save.title.as_deref(), MAX_TITLE, false)?.unwrap_or_default();
        let uid = uuid::Uuid::new_v4().to_string();
        let now = stamp();
        let mut lines = vec![
            line("BEGIN", "VCALENDAR".into()),
            line("VERSION", "2.0".into()),
            line("PRODID", PRODID.into()),
            line("BEGIN", "VEVENT".into()),
            line("UID", uid.clone()),
            line("DTSTAMP", now.clone()),
            line("CREATED", now),
        ];
        when.lines(Some(zone), &mut lines);
        lines.push(line("END", "VEVENT".into()));
        lines.push(line("END", "VCALENDAR".into()));
        let mut series = Series::read(&generate(&lines), zone)?;
        let reminders = match &save.reminders {
            Some(given) => reminders_arg(given)?,
            None if times.all_day => Vec::new(),
            None => self
                .prefs(user)
                .await?
                .reminder
                .map(i64::from)
                .into_iter()
                .collect(),
        };
        let guests = self
            .guests(user, save.guests.as_deref().filter(|g| !g.is_empty()))
            .await?;
        let change = Change {
            title: Some(title).filter(|t| !t.is_empty()),
            place: written(save.place.as_deref(), MAX_TITLE, false)?.filter(|t| !t.is_empty()),
            note: written(save.note.as_deref(), MAX_TEXT, true)?.filter(|t| !t.is_empty()),
            free: save.free.filter(|f| *f),
            reminders: Some(reminders),
            when: None,
            rule: save
                .repeat
                .flatten()
                .map(|r| rule_of(&r, times.first).map(Some))
                .transpose()?,
            guests,
        };
        let slot = series.start();
        series.change_all(slot, &change)?;
        series.restart();
        let object = import_event(&series.text()).map_err(why)?;
        let steps = vec![self.adding(&cal, &uid, &object).await?];
        self.write(&steps, false).await?;
        tracing::info!(user = user.id, calendar = %calendar_id(&cal), "event created on the pages");
        let made = Ref {
            cal: calendar_id(&cal),
            object: steps[0].object.clone(),
            key: String::new(),
        };
        let tell = change
            .guests
            .filter(|_| self.tools.penates.nuntium_uid.is_some())
            .map(|(guests, _)| Tell {
                c: made.cal.clone(),
                o: made.object.clone(),
                tag: invitations::version(object.get_ics()),
                cancelled: false,
                guests,
            });
        Ok(Done {
            undo: self.remember(user.id, steps),
            tell: tell.into_iter().collect(),
            event: Some(made),
        })
    }

    async fn guests(
        &self,
        user: &User,
        given: Option<&[String]>,
    ) -> Result<Option<(Vec<String>, String)>> {
        let Some(given) = given else { return Ok(None) };
        let guests = invitations::guest_addresses(given).map_err(|_| Why::Guests)?;
        let me = self.me(user.id).await.ok_or(Why::Mailbox)?;
        if guests.contains(&me) {
            return Err(Why::Guests);
        }
        Ok(Some((guests, me)))
    }

    /// Only what `save` changes of the date shown.
    async fn change(
        &self,
        user: &User,
        save: &Save,
        shown: &Date,
        series: &Series,
        slot: Option<At>,
        zone: Tz,
    ) -> Result<Change> {
        let lines = series.lines(slot);
        let was = |name: &str| {
            super::series::one(lines, name).map_or_default(|l| super::unescape(&l.value))
        };
        let differs = |new: Option<String>, name: &str| {
            new.filter(|new| {
                let old = was(name);
                *new != old && *new != plain(&old).trim()
            })
        };
        let times = save.times.filter(|t| {
            let minutes = |t: NaiveDateTime| (t - t.date().and_time(NaiveTime::MIN)).num_minutes();
            let unchanged = shown.days.map_or_else(
                || {
                    !t.all_day
                        && (t.first, t.last) == (shown.start.date(), shown.end.date())
                        && i64::from(t.from) == minutes(shown.start)
                        && i64::from(t.to) == minutes(shown.end)
                },
                |days| t.all_day && (t.first, t.last) == days,
            );
            !unchanged
        });
        let first = save.times.map_or_else(|| shown.on().0, |t| t.first);
        let old_rule = series.rule();
        let rule = match &save.repeat {
            None => None,
            Some(None) => old_rule.is_some().then_some(None),
            Some(Some(new)) => {
                let new = rule_of(new, first)?;
                let kept = old_rule.is_some_and(|old| {
                    let at = slot.unwrap_or_else(|| series.start());
                    let ahead = super::series::days_ahead(at, zone);
                    let written = repeat_of(&Rule::read(&new), first, 0, zone);
                    let had = repeat_of(&old, at.wall.date(), ahead, zone);
                    had.every != Every::Other && written == had
                });
                (!kept).then_some(Some(new))
            }
        };
        let free = save
            .free
            .filter(|free| *free != was("TRANSP").eq_ignore_ascii_case("TRANSPARENT"));
        let reminders = save
            .reminders
            .as_deref()
            .map(reminders_arg)
            .transpose()?
            .filter(|new| *new != reminders(lines).0);
        let guests = match &save.guests {
            Some(given) => {
                let had: HashSet<String> = lines
                    .iter()
                    .filter(|l| l.name.eq_ignore_ascii_case("ATTENDEE"))
                    .filter_map(invitations::address)
                    .collect();
                if given.is_empty() && had.is_empty() {
                    None
                } else {
                    let (new, me) = self.guests(user, Some(given)).await?.ok_or(Why::Internal)?;
                    let kept = new.iter().all(|g| had.contains(g))
                        && had.iter().all(|g| *g == me || new.contains(g));
                    (!kept).then_some((new, me))
                }
            }
            None => None,
        };
        Ok(Change {
            title: differs(written(save.title.as_deref(), MAX_TITLE, false)?, "SUMMARY"),
            place: differs(
                written(save.place.as_deref(), MAX_TITLE, false)?,
                "LOCATION",
            ),
            note: differs(
                written(save.note.as_deref(), MAX_TEXT, true)?,
                "DESCRIPTION",
            ),
            free,
            reminders,
            when: times.map(|t| when_of(&t, zone)).transpose()?,
            rule,
            guests,
        })
    }

    async fn update(&self, user: &User, p: &Principal, event_ref: Ref, save: Save) -> Result<Done> {
        let (cal, object) = self.changeable(p, &event_ref, &save.tag).await?;
        let (master, _) = event(&object).ok_or(Why::Gone)?;
        let me = self.me(user.id).await;
        if !self.is_ours(user.id, &cal, master, me.as_deref()).await {
            return Err(Why::Organizer);
        }
        let zone = self.zone_of(p).await?;
        let mut series = Series::read(object.get_ics(), zone)?;
        let slot = slot_of(&series, &event_ref)?;
        let (occ, s) = occurrence(&object, &event_ref.key, zone).ok_or(Why::Gone)?;
        let shown = Shown {
            cal: 0,
            object: &event_ref.object,
            tag: &save.tag,
            recurring: series.repeats(),
            movable: true,
            me: me.as_deref(),
            zone,
        }
        .date(&occ, &s);
        let change = self
            .change(user, &save, &shown, &series, slot, zone)
            .await?;
        let scope = if series.repeats() {
            save.scope
        } else {
            Scope::All
        };
        let target = match save.cal.as_deref() {
            Some(id) if id != calendar_id(&cal) => {
                if scope != Scope::All {
                    return Err(Why::OneCalendar);
                }
                let target = self.tools.writable_calendar(p, id).await;
                Some(target.map_err(|_| Why::ReadOnly)?)
            }
            _ => None,
        };
        let mut done = Done {
            event: Some(event_ref.clone()),
            ..Done::default()
        };
        if change.is_empty() && target.is_none() {
            return Ok(done);
        }
        let at = slot.unwrap_or_else(|| series.start());
        let mut tail = None;
        if !change.is_empty() {
            match scope {
                Scope::One => series.change_one(at, &change)?,
                Scope::Next if !series.is_first(at)? => {
                    let mut rest = series.split(at)?;
                    rest.change_all(at, &change)?;
                    tail = Some(rest);
                }
                Scope::Next | Scope::All => series.change_all(at, &change)?,
            }
        }
        let mut steps = Vec::with_capacity(2);
        if let Some(target) = &target {
            let moved = import_event(&series.text()).map_err(why)?;
            let step = self.adding(target, &event_ref.object, &moved).await?;
            done.event = Some(Ref {
                cal: calendar_id(target),
                object: step.object.clone(),
                key: event_ref.key.clone(),
            });
            steps.push(step);
            steps.push(Step::changing(&cal, &event_ref.object, &object, None));
        } else {
            if let Some(tail) = &tail {
                let rest = import_event(&tail.text()).map_err(why)?;
                steps.push(self.adding(&cal, rest.get_uid(), &rest).await?);
            }
            steps.push(rewrite(&cal, &event_ref.object, &series, &object)?);
        }
        self.write(&steps, false).await?;
        tracing::info!(user = user.id, calendar = %calendar_id(&cal), "event changed on the pages");
        if change.revises() || change.guests.is_some() {
            done.tell = self.to_tell(me.as_deref(), &steps, &object, &change);
        }
        done.undo = self.remember(user.id, steps);
        Ok(done)
    }

    /// Which guests may be told about what was written over `old`.
    fn to_tell(
        &self,
        me: Option<&str>,
        steps: &[Step],
        old: &CalendarObject,
        change: &Change,
    ) -> Vec<Tell> {
        if self.tools.penates.nuntium_uid.is_none() {
            return Vec::new();
        }
        let had = event(old).map_or_default(|(m, _)| guests_of(m, me));
        let mut out = Vec::new();
        for step in steps {
            let Some(object) = step
                .after
                .as_ref()
                .and_then(|ics| CalendarObject::from_ics(ics.clone()).ok())
            else {
                continue;
            };
            let Some((master, _)) = event(&object) else {
                continue;
            };
            if organizer(master).as_deref() != me || me.is_none() {
                continue;
            }
            let now = guests_of(master, me);
            let told = told(master);
            let left: Vec<String> = had
                .iter()
                .filter(|g| !now.contains(g) && told.contains(g))
                .cloned()
                .collect();
            let version = invitations::version(object.get_ics());
            let tell = |cancelled, guests: Vec<String>| Tell {
                c: format!("{}/{}", step.owner, step.calendar),
                o: step.object.clone(),
                tag: version.clone(),
                cancelled,
                guests,
            };
            if !left.is_empty() {
                out.push(tell(true, left));
            }
            let news: Vec<String> = now
                .into_iter()
                .filter(|g| change.revises() || !told.contains(g))
                .collect();
            if !news.is_empty() {
                out.push(tell(false, news));
            }
        }
        out
    }

    /// Checks `cal` is one the person sees.
    async fn seen(&self, user: &User, cal: &str) -> Result<(String, String)> {
        let p = self.principal(user).await?;
        let cal = self.tools.calendar(&p, cal).await.map_err(|_| Why::Gone)?;
        Ok((cal.principal, cal.id))
    }
}

/// The object `id` as `new`.
fn rewrite(cal: &Calendar, id: &str, new: &Series, old: &CalendarObject) -> Result<Step> {
    let object = import_event(&new.text()).map_err(why)?;
    if object.get_uid() != old.get_uid() {
        return Err(Why::Unreadable);
    }
    let after = Some(object.get_ics().to_owned());
    Ok(Step::changing(cal, id, old, after))
}

/// `value` as it is stored, `None` when it was left out.
fn written(value: Option<&str>, max: usize, multiline: bool) -> Result<Option<String>> {
    value
        .map(|v| text(v, "text", max, multiline).map_err(|_| Why::Text))
        .transpose()
}

fn slot_of(series: &Series, event_ref: &Ref) -> Result<Option<At>> {
    if event_ref.key.is_empty() {
        return Ok(None);
    }
    At::from_key(&event_ref.key, series.form())
        .map(Some)
        .ok_or(Why::Gone)
}

/// The date `key` of an event as it takes place, or its first one.
fn occurrence(object: &CalendarObject, key: &str, zone: Tz) -> Option<(IcalEvent, Span)> {
    let (master, overrides) = event(object)?;
    if key.is_empty() || !is_recurring(master, overrides) && master.get_recurid().is_none() {
        let s = span(master, Some(zone));
        return Some((master.clone(), s));
    }
    let form = match At::typed(&master.dtstart.0).form {
        Form::Zone(_) => Form::Utc,
        form => form,
    };
    let at = At::from_key(key, form)?.utc(zone);
    let day = TimeDelta::days(1);
    master
        .expand_recurrence(
            Some(at - day),
            Some(at + day),
            MAX_OCCURRENCES,
            overrides.clone(),
        )
        .into_iter()
        .find(|occ| {
            occ.get_recurid()
                .is_some_and(|r| At::typed(&r.0).key() == key)
        })
        .map(|occ| {
            let s = span(&occ, Some(zone));
            (occ, s)
        })
}

fn guests_of(ev: &IcalEvent, me: Option<&str>) -> Vec<String> {
    ev.get_named_content_line("ATTENDEE")
        .iter()
        .filter_map(|l| invitations::address(l))
        .filter(|a| Some(a.as_str()) != me)
        .collect()
}

/// The guests who were mailed an invitation.
fn told(ev: &IcalEvent) -> Vec<String> {
    ev.get_named_content_line(invitations::INVITED)
        .iter()
        .filter(|l| {
            l.params.get_param(invitations::UNINVITED).is_none()
                || l.params.get_param(invitations::BACK).is_some()
        })
        .filter_map(|l| invitations::address(l))
        .collect()
}

fn answer_of(partstat: Option<&str>) -> Answer {
    match partstat.map(str::to_ascii_uppercase).as_deref() {
        Some("ACCEPTED") => Answer::Yes,
        Some("DECLINED") => Answer::No,
        Some("TENTATIVE") => Answer::Maybe,
        _ => Answer::Waiting,
    }
}

#[async_trait::async_trait]
impl<AP: AuthenticationProvider, AS: AddressbookStore> Agenda for Pages<AP, AS> {
    fn has_mail(&self) -> bool {
        self.tools.penates.nuntium_uid.is_some()
    }

    async fn zone(&self, user: &User) -> Result<Tz> {
        let p = self.principal(user).await?;
        self.zone_of(&p).await
    }

    async fn calendars(&self, user: &User) -> Result<Vec<Cal>> {
        let p = self.principal(user).await?;
        let cals = self.listed(&p).await?;
        let id = user.id;
        let rows: Vec<(String, String, String, String, bool)> = self
            .tools
            .penates
            .db
            .read(move |c| -> penates_core::Result<_> {
                let mut query = c.prepare_cached(
                    "SELECT owner, calendar, icon, shade, hidden FROM calendar_look
                     WHERE user_id = ?1",
                )?;
                let rows = query.query_map([id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?;
                Ok(rows.collect::<std::result::Result<_, _>>()?)
            })
            .await
            .map_err(database)?;
        let row = |c: &Calendar| rows.iter().find(|r| r.0 == c.principal && r.1 == c.id);
        let kept: Vec<Option<(&'static str, Shade)>> = cals
            .iter()
            .map(|(c, _)| {
                let r = row(c)?;
                Some((
                    ICONS.into_iter().find(|i| *i == r.2)?,
                    Shade::from_name(&r.3)?,
                ))
            })
            .collect();
        let name = |c: &Calendar| {
            let name = short(c.meta.displayname.as_deref().unwrap_or(&c.id));
            if name.is_empty() { c.id.clone() } else { name }
        };
        let names: Vec<String> = cals.iter().map(|(c, _)| name(c)).collect();
        let kinds: Vec<Kind> = cals
            .iter()
            .zip(&names)
            .map(|((c, _), name)| Kind {
                name,
                birthdays: c.id.starts_with("_birthdays_"),
                shared: c.principal != p.id,
            })
            .collect();
        let looks = looks(&kinds, &kept);
        // Kept from the first time on, so that a new calendar changes no other.
        let new: Vec<(String, String, &str, &str)> = cals
            .iter()
            .zip(&kept)
            .zip(&looks)
            .filter(|((_, kept), _)| kept.is_none())
            .map(|(((c, _), _), (icon, shade))| {
                (c.principal.clone(), c.id.clone(), *icon, shade.name())
            })
            .collect();
        if !new.is_empty() {
            self.tools
                .penates
                .db
                .write(move |c| -> penates_core::Result<()> {
                    let mut add = c.prepare_cached(
                        "INSERT OR IGNORE INTO calendar_look (user_id, owner, calendar, icon, shade)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                    )?;
                    for (owner, calendar, icon, shade) in &new {
                        add.execute(params![id, owner, calendar, icon, shade])?;
                    }
                    Ok(())
                })
                .await
                .map_err(database)?;
        }
        Ok(cals
            .iter()
            .zip(names)
            .zip(looks)
            .map(|(((c, writable), name), (icon, shade))| Cal {
                id: calendar_id(c),
                name,
                group: (c.principal != p.id).then(|| c.principal.clone()),
                read_only: !writable,
                subscription: c.subscription_url.is_some(),
                birthdays: c.id.starts_with("_birthdays_"),
                icon,
                shade,
                hidden: row(c).is_some_and(|r| r.4),
            })
            .collect())
    }

    async fn prefs(&self, user: &User) -> Result<Prefs> {
        let id = user.id;
        let prefs = self
            .tools
            .penates
            .db
            .read(move |c| -> penates_core::Result<Option<Prefs>> {
                Ok(c.prepare_cached(
                    "SELECT week_start, week_numbers, length, reminder FROM calendar_prefs
                     WHERE user_id = ?1",
                )?
                .query_row([id], |r| {
                    Ok(Prefs {
                        week_start: r.get(0)?,
                        week_numbers: r.get(1)?,
                        length: r.get(2)?,
                        reminder: r.get(3)?,
                    })
                })
                .optional()?)
            })
            .await
            .map_err(database)?;
        Ok(prefs.filter(Prefs::is_valid).unwrap_or_default())
    }

    async fn set_prefs(&self, user: &User, prefs: Prefs) -> Result<()> {
        if !prefs.is_valid() {
            return Err(Why::Time);
        }
        let id = user.id;
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(c.prepare_cached(
                    "INSERT OR REPLACE INTO calendar_prefs
                     (user_id, week_start, week_numbers, length, reminder)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                )?
                .execute(params![
                    id,
                    prefs.week_start,
                    prefs.week_numbers,
                    prefs.length,
                    prefs.reminder
                ])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }

    async fn set_look(&self, user: &User, cal: &str, icon: &str, shade: Shade) -> Result<()> {
        let icon = ICONS.into_iter().find(|i| *i == icon).ok_or(Why::Text)?;
        let (owner, calendar) = self.seen(user, cal).await?;
        let id = user.id;
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(c.prepare_cached(
                    "INSERT INTO calendar_look (user_id, owner, calendar, icon, shade)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT DO UPDATE SET icon = excluded.icon, shade = excluded.shade",
                )?
                .execute(params![id, owner, calendar, icon, shade.name()])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }

    async fn set_hidden(&self, user: &User, hidden: &[String]) -> Result<()> {
        // Every calendar has a row since it was first listed.
        let cals = self.calendars(user).await?;
        let rows: Vec<(String, bool)> = cals
            .into_iter()
            .map(|c| {
                let off = hidden.contains(&c.id);
                (c.id, off)
            })
            .collect();
        let id = user.id;
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<()> {
                let mut set = c.prepare_cached(
                    "UPDATE calendar_look SET hidden = ?2
                     WHERE user_id = ?1 AND owner || '/' || calendar = ?3 AND hidden != ?2",
                )?;
                for (cal, off) in &rows {
                    set.execute(params![id, off, cal])?;
                }
                Ok(())
            })
            .await
            .map_err(database)
    }

    async fn dates(
        &self,
        user: &User,
        cals: &[Cal],
        first: NaiveDate,
        last: NaiveDate,
    ) -> Result<Dates> {
        if last < first || (last - first).num_days() > MAX_DAYS {
            return Err(Why::Time);
        }
        let p = self.principal(user).await?;
        let zone = self.zone_of(&p).await?;
        let day = TimeDelta::days(1);
        let query = CalendarQuery {
            time_start: Some(first - day),
            time_end: Some(last + day),
        };
        let objects = self.objects(&p, cals, query, |c| !c.hidden).await?;
        let me = self.me(user.id).await;
        tokio::task::spawn_blocking(move || between(&objects, first, last, zone, me.as_deref()))
            .await
            .map_err(database)
    }

    async fn search(&self, user: &User, cals: &[Cal], search: Search) -> Result<Dates> {
        let query = Query::new(&search.words);
        let p = self.principal(user).await?;
        let zone = self.zone_of(&p).await?;
        let today = Utc::now().with_timezone(&zone).date_naive();
        let range = if search.past {
            CalendarQuery {
                time_start: None,
                time_end: Some(today),
            }
        } else {
            CalendarQuery {
                time_start: Some(today - TimeDelta::days(1)),
                time_end: None,
            }
        };
        let objects = self
            .objects(&p, cals, range, |c| {
                search.cal.as_ref().is_none_or(|wanted| *wanted == c.id)
            })
            .await?;
        let me = self.me(user.id).await;
        tokio::task::spawn_blocking(move || {
            matching(&objects, &query, today, search.past, zone, me.as_deref())
        })
        .await
        .map_err(database)
    }

    #[allow(clippy::too_many_lines)]
    async fn open(&self, user: &User, cals: &[Cal], event_ref: &Ref) -> Result<Detail> {
        let p = self.principal(user).await?;
        let (cal, object) = self.find(&p, event_ref).await?;
        let index = cals
            .iter()
            .position(|c| c.id == event_ref.cal)
            .ok_or(Why::Gone)?;
        let zone = self.zone_of(&p).await?;
        let (master, overrides) = event(&object).ok_or(Why::Gone)?;
        let (occ, s) = occurrence(&object, &event_ref.key, zone).ok_or(Why::Gone)?;
        let me = self.me(user.id).await;
        let me = me.as_deref();
        let read = Series::read(object.get_ics(), zone);
        let locked = if cals[index].read_only {
            Some(Why::ReadOnly)
        } else if !self.is_ours(user.id, &cal, master, me).await {
            Some(Why::Organizer)
        } else {
            read.as_ref().err().copied()
        };
        let version = tag(&object);
        let date = Shown {
            cal: index,
            object: &event_ref.object,
            tag: &version,
            recurring: is_recurring(master, overrides),
            movable: locked.is_none(),
            me,
            zone,
        }
        .date(&occ, &s);
        let (known, other_reminders) = read.as_ref().map_or_else(
            |_| (Vec::new(), occ.alarms.len()),
            |series| {
                let slot = slot_of(series, event_ref).ok().flatten();
                reminders(series.lines(slot))
            },
        );
        let organizer_address = organizer(&occ).or_else(|| organizer(master));
        let ours = organizer_address.is_none() || organizer_address.as_deref() == me;
        let people = occ.get_named_content_line("ATTENDEE");
        let mut guests: Vec<Guest> = people
            .iter()
            .take(200)
            .map(|l| {
                let address = invitations::address(l)
                    .unwrap_or_else(|| short(l.value.trim_start_matches("mailto:")));
                let name = l.params.get_param("CN").map_or_default(short);
                Guest {
                    organizer: organizer_address.as_ref() == Some(&address),
                    me: me == Some(address.as_str()),
                    name: if name.is_empty() {
                        address.clone()
                    } else {
                        name
                    },
                    address,
                    answer: answer_of(l.params.get_param("PARTSTAT")),
                }
            })
            .collect();
        guests.sort_by_key(|g| !g.organizer);
        let origin = occ
            .get_named_content_line(invitations::SENDER)
            .iter()
            .any(|l| l.params.get_param(invitations::UNVERIFIED).is_some());
        let told = told(master);
        let untold = if ours && me.is_some() {
            guests_of(master, me)
                .iter()
                .filter(|g| !told.contains(g))
                .count()
        } else {
            0
        };
        let organizer_name = occ
            .get_named_content_line("ORGANIZER")
            .first()
            .and_then(|l| l.params.get_param("CN").map(short))
            .filter(|n| !n.is_empty());
        let whole = |name: &str| plain(&prop(&occ, name).unwrap_or_default());
        Ok(Detail {
            title: whole("SUMMARY"),
            place: whole("LOCATION"),
            note: plain(&prop(&occ, "DESCRIPTION").unwrap_or_default()),
            zone: value_tz(&master.dtstart.0).filter(|tz| *tz != zone),
            link: raw_prop(&occ, "URL").filter(|u| is_web(u)),
            repeat: raw_prop(master, "RRULE").map(|r| {
                let first = At::typed(&master.dtstart.0);
                let at = occ.get_recurid().map_or(first, |r| At::typed(&r.0));
                // Some apps name the dates in UTC.
                let at = At::from_utc(at.utc(zone), first.form, zone);
                let ahead = super::series::days_ahead(at, zone);
                repeat_of(&Rule::read(&r), at.wall.date(), ahead, zone)
            }),
            reminders: known,
            other_reminders,
            free: raw_prop(&occ, "TRANSP").is_some_and(|t| t.eq_ignore_ascii_case("TRANSPARENT")),
            guests,
            organizer: organizer_address
                .clone()
                .filter(|_| !ours)
                .map(|a| match organizer_name {
                    Some(name) if name != a => format!("{name} ({})", short(&a)),
                    _ => short(&a),
                }),
            sent_by: raw_prop(&occ, invitations::SENDER)
                .or_else(|| raw_prop(master, invitations::SENDER))
                .map(|a| short(a.trim_start_matches("mailto:")))
                .filter(|a| !ours && Some(a) != organizer_address.as_ref()),
            unverified: origin,
            locked,
            deletable: !cals[index].read_only,
            untold,
            version: invitations::version(object.get_ics()),
            date,
        })
    }

    async fn save(&self, user: &User, mut save: Save) -> Result<Done> {
        let p = self.principal(user).await?;
        match save.event.take() {
            Some(event_ref) => self.update(user, &p, event_ref, save).await,
            None => self.create(user, &p, save).await,
        }
    }

    async fn delete(
        &self,
        user: &User,
        event_ref: &Ref,
        version: &str,
        scope: Scope,
    ) -> Result<Done> {
        let p = self.principal(user).await?;
        let (cal, object) = self.changeable(&p, event_ref, version).await?;
        let (master, overrides) = event(&object).ok_or(Why::Gone)?;
        let me = self.me(user.id).await;
        let scope = if is_recurring(master, overrides) {
            scope
        } else {
            Scope::All
        };
        let left = if scope == Scope::All {
            None
        } else {
            if !self.is_ours(user.id, &cal, master, me.as_deref()).await {
                return Err(Why::Organizer);
            }
            let zone = self.zone_of(&p).await?;
            let mut series = Series::read(object.get_ics(), zone)?;
            let slot = slot_of(&series, event_ref)?.ok_or(Why::Gone)?;
            let stays = if scope == Scope::One {
                series.remove_one(slot)?
            } else if series.is_first(slot)? {
                false
            } else {
                series.split(slot)?;
                true
            };
            stays.then_some(series)
        };
        let id = &event_ref.object;
        let steps = vec![match &left {
            Some(series) => rewrite(&cal, id, series, &object)?,
            None => Step::changing(&cal, id, &object, None),
        }];
        self.write(&steps, false).await?;
        tracing::info!(user = user.id, calendar = %calendar_id(&cal), "event deleted on the pages");
        let mut tell = Vec::new();
        if self.tools.penates.nuntium_uid.is_some() && me.is_some() && organizer(master) == me {
            // A guest taken off earlier who was never told gets a mail of their own.
            let now = guests_of(master, me.as_deref());
            let (guests, removed): (Vec<_>, Vec<_>) =
                told(master).into_iter().partition(|g| now.contains(g));
            let removed = if left.is_none() { removed } else { Vec::new() };
            let after = steps[0]
                .after
                .as_deref()
                .unwrap_or_else(|| object.get_ics());
            let version = invitations::version(after);
            for guests in [guests, removed] {
                if !guests.is_empty() {
                    tell.push(Tell {
                        c: calendar_id(&cal),
                        o: event_ref.object.clone(),
                        tag: version.clone(),
                        cancelled: left.is_none(),
                        guests,
                    });
                }
            }
        }
        Ok(Done {
            undo: self.remember(user.id, steps),
            tell,
            event: None,
        })
    }

    async fn undo(&self, user: &User, change: &str) -> Result<()> {
        let found = {
            let mut undo = self.undo.lock().unwrap_or_else(PoisonError::into_inner);
            undo.get_mut(&user.id).and_then(|list| {
                let i = list.iter().position(|u| u.id == change)?;
                list.remove(i)
            })
        };
        let steps = found.ok_or(Why::Undo)?.steps;
        // The person may have left the group since.
        let p = self.principal(user).await?;
        for s in &steps {
            let id = format!("{}/{}", s.owner, s.calendar);
            self.tools
                .writable_calendar(&p, &id)
                .await
                .map_err(|_| Why::ReadOnly)?;
        }
        self.write(&steps, true).await
    }

    async fn tell(&self, user: &User, mail: &Mail) -> Result<()> {
        self.once(user.id, &mail.send, self.mail_guests(user, mail))
            .await
    }

    async fn waiting(&self, user: &User) -> Result<usize> {
        let zone = self.zone(user).await?;
        let list = self.received(user, false).await?;
        Ok(waiting(&list, zone).count())
    }

    async fn invitations(&self, user: &User) -> Result<Invitations> {
        let zone = self.zone(user).await?;
        let list = self.received(user, false).await?;
        let mut out = Invitations {
            partial: list["complete"] != json!(true),
            open: Vec::new(),
        };
        let cals = self.calendars(user).await?;
        for (v, (start, end, days)) in waiting(&list, zone) {
            let word = |name: &str| short(v[name].as_str().unwrap_or_default());
            let from = word("organizer_name");
            let address = word("organizer");
            let mut invitation = Invitation {
                id: v["id"].as_str().unwrap_or_default().to_owned(),
                title: word("title"),
                place: word("location"),
                start,
                end,
                days,
                repeats: v["repeats"] == json!(true),
                from: if from.is_empty() {
                    address.clone()
                } else {
                    from
                },
                sent_by: Some(word("sent_by")).filter(|by| *by != address),
                address,
                verified: v["verified"] == json!(true),
                answerable: v["answerable"] == json!(true),
                changes: v["changes_event_in"].is_string(),
                meets: None,
            };
            if days.is_none() && !invitation.changes {
                let day = self.dates(user, &cals, start.date(), start.date()).await?;
                invitation.meets = day
                    .list
                    .into_iter()
                    .find(|d| d.days.is_none() && !d.off && d.start < end && d.end > start)
                    .map(|d| d.title);
            }
            out.open.push(invitation);
        }
        Ok(out)
    }

    async fn answer(
        &self,
        user: &User,
        id: &str,
        cal: &str,
        answer: Answer,
        send: &str,
        again: bool,
    ) -> Result<()> {
        self.once(
            user.id,
            send,
            self.mail_answer(user, id, cal, answer, again),
        )
        .await
    }

    async fn people(&self, user: &User, query: &str) -> Result<Vec<(String, String)>> {
        let found = self
            .tools
            .contacts_search(&Self::caller(user), json!({"query": query, "limit": 20}))
            .await
            .map_err(why)?
            .structured
            .unwrap_or_default();
        let mut out = Vec::new();
        for c in found["contacts"].as_array().into_iter().flatten() {
            for address in c["emails"].as_array().into_iter().flatten() {
                if let Some(address) = address.as_str().filter(|a| a.contains('@')) {
                    out.push((
                        short(c["name"].as_str().unwrap_or_default()),
                        short(address),
                    ));
                }
            }
        }
        out.truncate(8);
        Ok(out)
    }
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Pages<AP, AS> {
    /// How the mail `send` ended when it was asked for before, else keeps that it is now.
    async fn asked(&self, user: i64, send: &str) -> Result<Option<Result<()>>> {
        let send = send.to_owned();
        let now = Utc::now().timestamp();
        let known = self
            .tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<Option<i64>> {
                c.prepare_cached("DELETE FROM mail_asked WHERE at < ?1")?
                    .execute([now - ASKED_DAYS * 24 * 60 * 60])?;
                let known = c
                    .prepare_cached(
                        "SELECT ended FROM mail_asked WHERE user_id = ?1 AND send = ?2",
                    )?
                    .query_row(params![user, send], |r| r.get(0))
                    .optional()?;
                if known.is_none() {
                    c.prepare_cached(
                        "INSERT INTO mail_asked (user_id, send, at, ended) VALUES (?1, ?2, ?3, ?4)",
                    )?
                    .execute(params![user, send, now, UNSURE])?;
                }
                Ok(known)
            })
            .await
            .map_err(database)?;
        Ok(known.map(|ended| match ended {
            LEFT => Ok(()),
            NOT_KEPT => Err(Why::NotKept),
            _ => Err(Why::MailUnsure),
        }))
    }

    /// A mail that did not leave for sure may be asked for again.
    async fn ended(&self, user: i64, send: &str, ended: Result<()>) {
        let ended = match ended {
            Ok(()) => Some(LEFT),
            Err(Why::NotKept) => Some(NOT_KEPT),
            Err(Why::MailUnsure) => return,
            Err(_) => None,
        };
        let send = send.to_owned();
        let kept = self
            .tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(match ended {
                    Some(ended) => c
                        .prepare_cached(
                            "UPDATE mail_asked SET ended = ?3 WHERE user_id = ?1 AND send = ?2",
                        )?
                        .execute(params![user, send, ended])?,
                    None => c
                        .prepare_cached("DELETE FROM mail_asked WHERE user_id = ?1 AND send = ?2")?
                        .execute(params![user, send])?,
                })
            })
            .await;
        if let Err(e) = kept {
            tracing::error!(error = %e, user, "the end of a mail was not kept");
        }
    }

    /// Runs `mail` unless `send` was asked for already, whose end is told instead.
    async fn once(
        &self,
        user: i64,
        send: &str,
        mail: impl Future<Output = Result<()>> + Send,
    ) -> Result<()> {
        let fits = |c: u8| c.is_ascii_alphanumeric() || c == b'-';
        if !(1..=64).contains(&send.len()) || !send.bytes().all(fits) {
            return Err(Why::Text);
        }
        if let Some(known) = self.asked(user, send).await? {
            return known;
        }
        let ended = mail.await;
        self.ended(user, send, ended).await;
        ended
    }

    async fn mail_guests(&self, user: &User, mail: &Mail) -> Result<()> {
        let p = self.principal(user).await?;
        let cal = self
            .tools
            .writable_calendar(&p, &mail.event.cal)
            .await
            .map_err(|_| Why::ReadOnly)?;
        super::id_arg(&mail.event.object, "o").map_err(|_| Why::Gone)?;
        let object = self
            .tools
            .cal
            .get_object(&cal.principal, &cal.id, &mail.event.object, true)
            .await
            .map_err(store)?;
        let sent = self
            .tools
            .tell_guests(
                &Self::caller(user),
                &cal,
                &object,
                mail.cancelled,
                &mail.guests,
                &mail.tag,
            )
            .await
            .map_err(self::mail)?;
        if sent["sent"] == json!(true) {
            Ok(())
        } else {
            Err(Why::MailUnsure)
        }
    }

    async fn mail_answer(
        &self,
        user: &User,
        id: &str,
        cal: &str,
        answer: Answer,
        again: bool,
    ) -> Result<()> {
        let list = self.received(user, again).await?;
        let v = list["open"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| v["id"].as_str() == Some(id))
            .ok_or(Why::Gone)?;
        let mut arguments = json!({
            "id": id,
            "calendar_id": cal,
            "answer": match answer {
                Answer::Yes => "accepted",
                Answer::Maybe => "tentative",
                Answer::No => "declined",
                Answer::Waiting => return Err(Why::Text),
            },
        });
        for name in [
            "title",
            "start",
            "end",
            "location",
            "repeats",
            "edited_occurrences",
            "changed_dates",
            "organizer",
            "sent_by",
        ] {
            arguments[name] = v[name].clone();
        }
        let done = self
            .tools
            .invitation_respond(&Self::caller(user), arguments)
            .await
            .map_err(mail)?
            .structured
            .unwrap_or_default();
        if done["stored"] == json!(false) {
            return Err(Why::NotKept);
        }
        if done["sent"] == json!(true) {
            Ok(())
        } else {
            Err(Why::MailUnsure)
        }
    }

    /// What came by mail, with the invitations answered already when `answered`.
    async fn received(&self, user: &User, answered: bool) -> Result<Value> {
        if self.tools.penates.nuntium_uid.is_none() {
            return Err(Why::Mailbox);
        }
        let list = self
            .tools
            .list_invitations(&Self::caller(user), json!({}), answered)
            .await
            .map_err(mail)?;
        Ok(list.structured.unwrap_or_default())
    }
}

type Shows = (NaiveDateTime, NaiveDateTime, Option<(NaiveDate, NaiveDate)>);

/// The invitations of a list that the pages show.
fn waiting(list: &Value, zone: Tz) -> impl Iterator<Item = (&Value, Shows)> {
    let open = list["open"].as_array().into_iter().flatten();
    open.filter_map(move |v| Some((v, shown_times(v, zone)?)))
        .take(MAX_INVITATIONS)
}

/// The times of an invitation as [`invitations`] lists it.
fn shown_times(v: &Value, zone: Tz) -> Option<Shows> {
    let (start, end) = (v["start"].as_str()?, v["end"].as_str()?);
    if v["all_day"] == json!(true) {
        let day = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
        let (first, last) = (day(start)?, day(end)?);
        let at = |d: NaiveDate| d.and_time(NaiveTime::MIN);
        return Some((at(first), at(last), Some((first, last))));
    }
    let time = |s: &str| {
        let t = DateTime::parse_from_rfc3339(s).ok()?;
        Some(t.with_timezone(&zone).naive_local())
    };
    Some((time(start)?, time(end)?, None))
}

/// Whether a page may link to `url`.
#[must_use]
fn is_web(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendars_get_different_looks_and_keep_theirs() {
        let cal = |name| Kind {
            name,
            birthdays: name == "Anniversaires",
            shared: false,
        };
        let cals = [
            "Nora",
            "Famille",
            "Travail",
            "École",
            "Autre",
            "Anniversaires",
        ]
        .map(cal);
        let first = looks(&cals, &[None; 6]);
        let icons: Vec<&str> = first.iter().map(|l| l.0).collect();
        assert_eq!(
            icons,
            [
                "user",
                "house",
                "briefcase",
                "graduation-cap",
                "dumbbell",
                "cake"
            ]
        );
        let shades: Vec<Shade> = first.iter().map(|l| l.1).collect();
        assert_eq!(shades, Shade::ALL);

        let many: Vec<Kind> = (0..20).map(|_| cal("x")).collect();
        let out = looks(&many, &[None; 20]);
        assert!(out.windows(2).all(|w| w[0].1 != w[1].1), "{out:?}");

        let mut kept = [None; 6];
        kept[4] = Some(("star", Shade::Solid));
        let out = looks(&cals, &kept);
        assert_eq!(out[4], ("star", Shade::Solid));
        assert_eq!(out[0], ("user", Shade::Mid));
    }

    #[test]
    fn rules_read_back_as_they_were_given() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        for (rule, every, weekdays, nth) in [
            ("FREQ=DAILY", Every::Day, vec![], None),
            (
                "FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR",
                Every::Week,
                vec![0, 1, 2, 3, 4],
                None,
            ),
            (
                "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU,MO",
                Every::Week,
                vec![0, 1],
                None,
            ),
            ("FREQ=MONTHLY;BYMONTHDAY=29", Every::Month, vec![], None),
            ("FREQ=MONTHLY;BYMONTHDAY=1", Every::Other, vec![], None),
            ("FREQ=MONTHLY;BYDAY=5TU", Every::Month, vec![], Some(5)),
            ("FREQ=MONTHLY;BYDAY=-1TU", Every::Month, vec![], Some(-1)),
            (
                "FREQ=MONTHLY;BYDAY=MO;BYSETPOS=1",
                Every::Other,
                vec![],
                None,
            ),
            ("FREQ=HOURLY", Every::Other, vec![], None),
        ] {
            let r = repeat_of(&Rule::read(rule), day, 0, Tz::UTC);
            assert_eq!(
                (r.every, r.weekdays, r.nth),
                (every, weekdays, nth),
                "{rule}"
            );
        }
    }

    #[test]
    fn hidden_characters_go_and_emoji_stay() {
        assert_eq!(plain("a\u{202e}b\u{200b}c\u{7}"), "abc");
        assert_eq!(
            plain("👩\u{200d}👧 1\u{fe0f}\u{20e3}"),
            "👩\u{200d}👧 1\u{fe0f}\u{20e3}"
        );
    }
}
