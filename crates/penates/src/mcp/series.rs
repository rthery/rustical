//! Changes to an event as its text: one date, a date and the next ones, or the whole series.
//! They are made on content lines, so that what Diarium does not know stays as other apps
//! wrote it. What cannot be changed safely is refused with a [`Why`]. See Lific PEN-DOC-27.

use caldata::ContentLineParser;
use caldata::parser::ContentLine;
use caldata::types::get_proprietary_tzid;
use caldata::{CalendarInnerData, types::CalDateOrDateTime};
use chrono::{
    DateTime, Datelike, Days, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc,
};
use chrono_tz::Tz;

use super::{
    When, date_line, escape, generate, guest_lines, import_event, invitations, line, line_with,
    stamp, unescape, value_tz,
};
use crate::agenda::Why;

/// Most lines of an event that can be changed here.
const MAX_LINES: usize = 5000;
/// Most dates worked out to count or to find those of a series.
const MAX_SLOTS: u16 = 20_000;
/// Dates compared before and after a move.
const COMPARED: u16 = 500;
const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

type Result<T> = std::result::Result<T, Why>;

/// How a date-time is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    Date,
    /// No time zone: the reader's.
    Local,
    Utc,
    Zone(Tz),
}

/// A date or a time as an event writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct At {
    pub wall: NaiveDateTime,
    pub form: Form,
}

/// `wall` in `tz`. A time that a clock change skips is the one after the change.
pub(super) fn place(wall: NaiveDateTime, tz: Tz) -> DateTime<Utc> {
    tz.from_local_datetime(&wall)
        .earliest()
        .or_else(|| {
            tz.from_local_datetime(&(wall + TimeDelta::hours(1)))
                .earliest()
        })
        .map_or_else(|| wall.and_utc(), |t| t.with_timezone(&Utc))
}

impl At {
    pub fn utc(self, home: Tz) -> DateTime<Utc> {
        match self.form {
            Form::Date | Form::Local => place(self.wall, home),
            Form::Utc => self.wall.and_utc(),
            Form::Zone(tz) => place(self.wall, tz),
        }
    }

    pub fn from_utc(t: DateTime<Utc>, form: Form, home: Tz) -> Self {
        let wall = match form {
            Form::Date => t.with_timezone(&home).date_naive().and_time(NaiveTime::MIN),
            Form::Local => t.with_timezone(&home).naive_local(),
            Form::Utc => t.naive_utc(),
            Form::Zone(tz) => t.with_timezone(&tz).naive_local(),
        };
        Self { wall, form }
    }

    const fn date(day: NaiveDate) -> Self {
        Self {
            wall: day.and_time(NaiveTime::MIN),
            form: Form::Date,
        }
    }

    pub fn typed(value: &CalDateOrDateTime) -> Self {
        match value {
            CalDateOrDateTime::Date(d) => Self::date(d.0),
            CalDateOrDateTime::DateTime(dt) => {
                let utc = dt.utc().naive_utc();
                if dt.timezone().is_local() {
                    return Self {
                        wall: utc,
                        form: Form::Local,
                    };
                }
                let form = value_tz(value).map_or(Form::Utc, Form::Zone);
                Self::from_utc(utc.and_utc(), form, Tz::UTC)
            }
        }
    }

    /// Names a date of a series in addresses: its instant, or its day.
    pub fn key(self) -> String {
        match self.form {
            Form::Date => self.wall.format("%Y%m%d").to_string(),
            Form::Local => self.wall.format("%Y%m%dT%H%M%S").to_string(),
            Form::Utc | Form::Zone(_) => self.utc(Tz::UTC).format("%Y%m%dT%H%M%SZ").to_string(),
        }
    }

    pub fn from_key(key: &str, like: Form) -> Option<Self> {
        match like {
            Form::Date => NaiveDate::parse_from_str(key, "%Y%m%d")
                .ok()
                .map(Self::date),
            Form::Local => Some(Self {
                wall: NaiveDateTime::parse_from_str(key, "%Y%m%dT%H%M%S").ok()?,
                form: Form::Local,
            }),
            form => {
                let utc = NaiveDateTime::parse_from_str(key, "%Y%m%dT%H%M%SZ").ok()?;
                Some(Self::from_utc(utc.and_utc(), form, Tz::UTC))
            }
        }
    }

    fn value(self) -> String {
        let format = match self.form {
            Form::Date => "%Y%m%d",
            Form::Utc => "%Y%m%dT%H%M%SZ",
            Form::Local | Form::Zone(_) => "%Y%m%dT%H%M%S",
        };
        self.wall.format(format).to_string()
    }

    fn line(self, name: &str) -> ContentLine {
        match self.form {
            Form::Date => date_line(name, self.wall.date()),
            Form::Zone(tz) => line_with(name, "TZID", tz.name(), self.value()),
            Form::Local | Form::Utc => line(name, self.value()),
        }
    }

    fn read(value: &str, l: &ContentLine) -> Result<Self> {
        let value = value.trim();
        if let Ok(day) = NaiveDate::parse_from_str(value, "%Y%m%d") {
            return Ok(Self::date(day));
        }
        let (text, utc) = value
            .strip_suffix(['Z', 'z'])
            .map_or((value, false), |v| (v, true));
        let wall =
            NaiveDateTime::parse_from_str(text, "%Y%m%dT%H%M%S").map_err(|_| Why::Unreadable)?;
        let form = match l.params.get_tzid() {
            _ if utc => Form::Utc,
            None => Form::Local,
            Some(id) => zone(id)
                .map(|tz| {
                    if tz == Tz::UTC {
                        Form::Utc
                    } else {
                        Form::Zone(tz)
                    }
                })
                .ok_or(Why::Zone)?,
        };
        Ok(Self { wall, form })
    }

    fn same(self, other: Self, home: Tz) -> bool {
        if self.form == Form::Date || other.form == Form::Date {
            return self.form == other.form && self.wall == other.wall;
        }
        self.utc(home) == other.utc(home)
    }

    fn plus(self, by: TimeDelta) -> Result<Self> {
        let wall = self.wall.checked_add_signed(by).ok_or(Why::Time)?;
        Ok(Self { wall, ..self })
    }
}

fn zone(id: &str) -> Option<Tz> {
    id.trim_start_matches('/')
        .parse()
        .ok()
        .or_else(|| get_proprietary_tzid(id))
}

/// The parts of an RRULE, in their order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rule(Vec<(String, String)>);

impl Rule {
    pub fn read(value: &str) -> Self {
        Self(
            value
                .split(';')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.trim().to_ascii_uppercase(), v.trim().to_ascii_uppercase()))
                .collect(),
        )
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, key: &str, value: String) {
        if let Some(part) = self.0.iter_mut().find(|(k, _)| k == key) {
            part.1 = value;
        } else {
            self.0.push((key.to_owned(), value));
        }
    }

    fn remove(&mut self, key: &str) {
        self.0.retain(|(k, _)| k != key);
    }

    pub fn has_any(&self, keys: &[&str]) -> bool {
        self.0.iter().any(|(k, _)| keys.contains(&k.as_str()))
    }

    pub fn text(&self) -> String {
        let parts: Vec<String> = self.0.iter().map(|(k, v)| format!("{k}={v}")).collect();
        parts.join(";")
    }
}

/// What changes in an event; `None` stays.
#[derive(Debug, Default, Clone)]
pub(super) struct Change {
    pub title: Option<String>,
    pub place: Option<String>,
    pub note: Option<String>,
    pub free: Option<bool>,
    /// Minutes before the start.
    pub reminders: Option<Vec<i64>>,
    pub when: Option<When>,
    /// The new rule, or none. An UNTIL is a day.
    #[allow(clippy::option_option)]
    pub rule: Option<Option<String>>,
    /// The guests, and the user's address.
    pub guests: Option<(Vec<String>, String)>,
}

impl Change {
    pub const fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.place.is_none()
            && self.note.is_none()
            && self.free.is_none()
            && self.reminders.is_none()
            && self.when.is_none()
            && self.rule.is_none()
            && self.guests.is_none()
    }

    /// Whether the guests' copies no longer say the same.
    pub const fn revises(&self) -> bool {
        self.title.is_some()
            || self.place.is_some()
            || self.note.is_some()
            || self.when.is_some()
            || self.rule.is_some()
    }
}

fn is(l: &ContentLine, name: &str) -> bool {
    l.name.eq_ignore_ascii_case(name)
}

/// The lines of an event itself, without those of its alarms.
fn own(lines: &[ContentLine]) -> impl Iterator<Item = (usize, &ContentLine)> {
    let mut depth = 0_usize;
    lines.iter().enumerate().filter(move |(_, l)| {
        if is(l, "BEGIN") {
            depth += 1;
            false
        } else if is(l, "END") {
            depth = depth.saturating_sub(1);
            false
        } else {
            depth == 0
        }
    })
}

pub(super) fn one<'a>(lines: &'a [ContentLine], name: &str) -> Option<&'a ContentLine> {
    own(lines).map(|(_, l)| l).find(|l| is(l, name))
}

fn text_of(lines: &[ContentLine], name: &str) -> String {
    one(lines, name).map_or_default(|l| unescape(&l.value))
}

/// Puts `new` where the lines `name` were, or before the alarms.
fn put(lines: &mut Vec<ContentLine>, name: &str, new: Vec<ContentLine>) {
    let old: Vec<usize> = own(lines)
        .filter(|(_, l)| is(l, name))
        .map(|(i, _)| i)
        .collect();
    let at = old.first().copied().unwrap_or_else(|| {
        lines
            .iter()
            .position(|l| is(l, "BEGIN"))
            .unwrap_or(lines.len())
    });
    for i in old.into_iter().rev() {
        lines.remove(i);
    }
    lines.splice(at..at, new);
}

fn put_text(lines: &mut Vec<ContentLine>, name: &str, value: &str) {
    let new = if value.is_empty() {
        Vec::new()
    } else {
        vec![line(name, escape(value))]
    };
    put(lines, name, new);
}

/// Seconds of an iCalendar duration.
fn duration(value: &str) -> Option<i64> {
    let value = value.trim();
    #[allow(clippy::option_if_let_else)]
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut total = 0_i64;
    let mut number = String::new();
    for c in rest.strip_prefix(['P', 'p'])?.chars() {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        let unit = match c.to_ascii_uppercase() {
            'T' if number.is_empty() => continue,
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(number.parse::<i64>().ok()?.checked_mul(unit)?)?;
        number.clear();
    }
    number.is_empty().then_some(sign * total)
}

/// The alarms of an event as line ranges, with their minutes before the start when that is
/// all they say about time.
fn alarms(lines: &[ContentLine]) -> Vec<(std::ops::Range<usize>, Option<i64>)> {
    let mut out = Vec::new();
    let (mut depth, mut from, mut minutes, mut known) = (0_usize, 0, None, false);
    for (i, l) in lines.iter().enumerate() {
        if is(l, "BEGIN") {
            if depth == 0 {
                (from, minutes, known) = (i, None, l.value.eq_ignore_ascii_case("VALARM"));
            }
            depth += 1;
        } else if is(l, "END") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                out.push((from..i + 1, minutes.filter(|_| known)));
            }
        } else if depth == 1 && is(l, "TRIGGER") {
            minutes = (l.params.get_param("RELATED") != Some("END"))
                .then(|| duration(&l.value))
                .flatten()
                .filter(|s| s % 60 == 0)
                .map(|s| -s / 60);
        } else if depth == 1 && is(l, "ACTION") {
            known &=
                !l.value.eq_ignore_ascii_case("EMAIL") && !l.value.eq_ignore_ascii_case("NONE");
        }
    }
    out
}

/// Minutes before the start of each plain reminder, and how many others there are.
pub(super) fn reminders(lines: &[ContentLine]) -> (Vec<i64>, usize) {
    let mut plain = Vec::new();
    let mut others = 0;
    for (_, minutes) in alarms(lines) {
        match minutes {
            Some(m) if !plain.contains(&m) => plain.push(m),
            Some(_) => {}
            None => others += 1,
        }
    }
    plain.sort_unstable();
    (plain, others)
}

fn reminder_lines(minutes: i64, title: &str) -> [ContentLine; 5] {
    let sign = if minutes > 0 { "-" } else { "" };
    let size = minutes.unsigned_abs();
    let span = if size > 0 && size.is_multiple_of(1440) {
        format!("{sign}P{}D", size / 1440)
    } else {
        format!("{sign}PT{size}M")
    };
    [
        line("BEGIN", "VALARM".into()),
        line("ACTION", "DISPLAY".into()),
        line(
            "DESCRIPTION",
            escape(if title.is_empty() { "-" } else { title }),
        ),
        line("TRIGGER", span),
        line("END", "VALARM".into()),
    ]
}

fn put_reminders(lines: &mut Vec<ContentLine>, wanted: &[i64]) {
    let title = text_of(lines, "SUMMARY");
    let had = alarms(lines);
    for (range, minutes) in had.iter().rev() {
        if minutes.is_some_and(|m| !wanted.contains(&m)) {
            lines.drain(range.clone());
        }
    }
    for m in wanted {
        if !had.iter().any(|(_, h)| h.as_ref() == Some(m)) {
            lines.extend(reminder_lines(*m, &title));
        }
    }
}

/// Start, end and exact length of an event.
#[derive(Debug, Clone, Copy)]
struct Times {
    start: At,
    end: At,
}

impl Times {
    fn read(lines: &[ContentLine], home: Tz) -> Result<Self> {
        let l = one(lines, "DTSTART").ok_or(Why::Unreadable)?;
        let start = At::read(&l.value, l)?;
        let end = if let Some(l) = one(lines, "DTEND") {
            At::read(&l.value, l)?
        } else if let Some(l) = one(lines, "DURATION") {
            let seconds = duration(&l.value).ok_or(Why::Unreadable)?;
            after(start, TimeDelta::seconds(seconds), start.form, home)?
        } else if start.form == Form::Date {
            start.plus(TimeDelta::days(1))?
        } else {
            start
        };
        Ok(Self { start, end })
    }

    fn length(self, home: Tz) -> TimeDelta {
        if self.start.form == Form::Date && self.end.form == Form::Date {
            self.end.wall - self.start.wall
        } else {
            self.end.utc(home) - self.start.utc(home)
        }
    }

    /// The same length from `start`, the end written as it was.
    fn from(self, start: At, home: Tz) -> Result<Self> {
        let form = if start.form == Form::Date || self.end.form == Form::Date {
            start.form
        } else {
            self.end.form
        };
        Ok(Self {
            start,
            end: after(start, self.length(home), form, home)?,
        })
    }

    fn put(self, lines: &mut Vec<ContentLine>, home: Tz) -> Result<()> {
        let old = Self::read(lines, home)?;
        let write = |lines: &mut Vec<ContentLine>, name: &str, at: At| {
            let new = match one(lines, name) {
                // Another app's name of the zone goes with its VTIMEZONE.
                Some(l) if At::read(&l.value, l).is_ok_and(|o| o.form == at.form) => ContentLine {
                    value: at.value(),
                    ..l.clone()
                },
                _ => at.line(name),
            };
            put(lines, name, vec![new]);
        };
        write(lines, "DTSTART", self.start);
        let kept = one(lines, "DTEND").is_none()
            && old.start.form == self.start.form
            && old.length(home) == self.length(home);
        if !kept {
            put(lines, "DURATION", Vec::new());
            write(lines, "DTEND", self.end);
        }
        Ok(())
    }
}

fn after(start: At, length: TimeDelta, form: Form, home: Tz) -> Result<At> {
    if form == Form::Date {
        return start.plus(length);
    }
    let end = start
        .utc(home)
        .checked_add_signed(length)
        .ok_or(Why::Time)?;
    Ok(At::from_utc(end, form, home))
}

/// `when` in `form`, or in its nearest one when the event becomes or stops being all day.
fn times(when: &When, form: Form, home: Tz) -> Times {
    match *when {
        When::AllDay(first, last) => Times {
            start: At::date(first),
            end: At::date(last.succ_opt().unwrap_or(last)),
        },
        When::Timed(start, end) => {
            let form = match form {
                Form::Date if home == Tz::UTC => Form::Utc,
                Form::Date => Form::Zone(home),
                form => form,
            };
            Times {
                start: At::from_utc(start, form, home),
                end: At::from_utc(end, form, home),
            }
        }
    }
}

const fn is_all_day(when: &When) -> bool {
    matches!(when, When::AllDay(..))
}

/// A date of a series that differs from it.
#[derive(Debug, Clone)]
struct Dated {
    slot: At,
    lines: Vec<ContentLine>,
}

/// An event with all its dates.
#[derive(Debug, Clone)]
pub(super) struct Series {
    /// The calendar's own lines and its time zones.
    head: Vec<ContentLine>,
    master: Vec<ContentLine>,
    dated: Vec<Dated>,
    start: At,
    home: Tz,
}

impl Series {
    /// Refuses what the changes below could damage. `home` is where dates and times without
    /// a zone take place.
    pub fn read(ics: &str, home: Tz) -> Result<Self> {
        let (mut head, mut master, mut dated) = (Vec::new(), None, Vec::new());
        let mut current: Option<Vec<ContentLine>> = None;
        let mut depth = 0_usize;
        for (n, l) in ContentLineParser::from_slice(ics.as_bytes()).enumerate() {
            if n >= MAX_LINES {
                return Err(Why::Large);
            }
            let l = l.map_err(|_| Why::Unreadable)?;
            let (begins, ends) = (is(&l, "BEGIN"), is(&l, "END"));
            if begins {
                depth += 1;
                if depth == 2 && l.value.eq_ignore_ascii_case("VEVENT") {
                    current = Some(Vec::new());
                    continue;
                }
            }
            if ends {
                depth = depth.checked_sub(1).ok_or(Why::Unreadable)?;
                if depth == 0 {
                    break;
                }
                if depth == 1
                    && let Some(lines) = current.take()
                {
                    if let Some(id) = one(&lines, "RECURRENCE-ID") {
                        if id.params.get_param("RANGE").is_some() {
                            return Err(Why::Rule);
                        }
                        let slot = At::read(&id.value, id)?;
                        dated.push(Dated { slot, lines });
                    } else if master.replace(lines).is_some() {
                        return Err(Why::Unreadable);
                    }
                    continue;
                }
            }
            match &mut current {
                Some(lines) => lines.push(l),
                None => head.push(l),
            }
        }
        let master = master.ok_or(Why::SomeDates)?;
        let start = Times::read(&master, home)?.start;
        let series = Self {
            head,
            master,
            dated,
            start,
            home,
        };
        series.check()?;
        Ok(series)
    }

    fn check(&self) -> Result<()> {
        let rules = own(&self.master).filter(|(_, l)| is(l, "RRULE")).count();
        let unsafe_rule = self
            .rule()
            .is_some_and(|r| r.has_any(&["RSCALE", "SKIP"]) || r.get("FREQ").is_none());
        let periods = own(&self.master).any(|(_, l)| {
            is(l, "EXRULE") || (is(l, "RDATE") && l.params.get_value_type() == Some("PERIOD"))
        });
        if rules > 1 || unsafe_rule || periods {
            return Err(Why::Rule);
        }
        for (_, l) in own(&self.master).filter(|(_, l)| is(l, "EXDATE") || is(l, "RDATE")) {
            for value in l.value.split(',') {
                At::read(value, l)?;
            }
        }
        for (i, d) in self.dated.iter().enumerate() {
            Times::read(&d.lines, self.home)?;
            if self.dated[..i]
                .iter()
                .any(|o| o.slot.same(d.slot, self.home))
            {
                return Err(Why::Unreadable);
            }
        }
        Ok(())
    }

    pub fn text(&self) -> String {
        let mut lines = self.head.clone();
        let events = std::iter::once(&self.master).chain(self.dated.iter().map(|d| &d.lines));
        for event in events {
            lines.push(line("BEGIN", "VEVENT".into()));
            lines.extend(event.iter().cloned());
            lines.push(line("END", "VEVENT".into()));
        }
        lines.push(line("END", "VCALENDAR".into()));
        generate(&lines)
    }

    pub fn rule(&self) -> Option<Rule> {
        one(&self.master, "RRULE").map(|l| Rule::read(&l.value))
    }

    /// The start of the first date.
    pub const fn start(&self) -> At {
        self.start
    }

    /// Makes it a new event, which nobody has an older version of.
    pub fn restart(&mut self) {
        put(&mut self.master, "SEQUENCE", Vec::new());
    }

    pub const fn form(&self) -> Form {
        self.start.form
    }

    pub fn repeats(&self) -> bool {
        self.has("RRULE") || self.has("RDATE") || !self.dated.is_empty()
    }

    fn has(&self, name: &str) -> bool {
        one(&self.master, name).is_some()
    }

    /// The lines of the date at `slot`, or of the series.
    pub fn lines(&self, slot: Option<At>) -> &[ContentLine] {
        slot.and_then(|slot| self.dated.iter().find(|d| d.slot.same(slot, self.home)))
            .map_or(&self.master, |d| &d.lines)
    }

    /// The first dates of the series, up to `until`, with or without the removed ones.
    fn slots(&self, until: Option<At>, limit: u16, removed: bool) -> Result<Vec<At>> {
        if !self.has("RRULE") && !self.has("RDATE") {
            return Ok(vec![self.start]);
        }
        let mut lines = vec![
            line("BEGIN", "VCALENDAR".into()),
            line("VERSION", "2.0".into()),
            line("PRODID", "-".into()),
        ];
        let zones = self
            .head
            .iter()
            .skip_while(|l| !is(l, "BEGIN") || !l.value.eq_ignore_ascii_case("VTIMEZONE"));
        lines.extend(zones.cloned());
        lines.push(line("BEGIN", "VEVENT".into()));
        lines.push(line("UID", "-".into()));
        lines.push(line("DTSTAMP", stamp()));
        let wanted = ["DTSTART", "RRULE", "RDATE"];
        lines.extend(
            own(&self.master)
                .map(|(_, l)| l)
                .filter(|l| wanted.iter().any(|n| is(l, n)) || (is(l, "EXDATE") && !removed))
                .cloned(),
        );
        lines.push(line("END", "VEVENT".into()));
        lines.push(line("END", "VCALENDAR".into()));
        let object = import_event(&generate(&lines)).map_err(|_| Why::Rule)?;
        let CalendarInnerData::Event(event, _) = object.get_inner().get_inner() else {
            return Err(Why::Unreadable);
        };
        let end = until.map(|u| u.utc(self.home));
        let dates = event
            .get_recurrence_datetimes(None, end, limit)
            .unwrap_or_default();
        let form = self.start.form;
        Ok(dates
            .into_iter()
            .map(|d| match form {
                Form::Date => At::date(d.date_naive()),
                Form::Local => At {
                    wall: d.to_utc().naive_utc(),
                    form,
                },
                form => At::from_utc(d.to_utc(), form, self.home),
            })
            .collect())
    }

    /// Whether the series has a date at `slot`.
    pub fn takes_place(&self, slot: At) -> Result<bool> {
        if self.dated.iter().any(|d| d.slot.same(slot, self.home)) {
            return Ok(true);
        }
        let slots = self.slots(Some(slot), MAX_SLOTS, false)?;
        Ok(slots.iter().any(|s| s.same(slot, self.home)))
    }

    fn is_before(&self, at: At, slot: At) -> bool {
        at.utc(self.home) < slot.utc(self.home)
    }

    /// Changes the date at `slot` alone.
    pub fn change_one(&mut self, slot: At, change: &Change) -> Result<()> {
        if change.rule.is_some() {
            return Err(Why::OneRule);
        }
        if let Some(when) = &change.when
            && is_all_day(when) != (self.start.form == Form::Date)
        {
            return Err(Why::OneKind);
        }
        let home = self.home;
        let index = if let Some(i) = self.dated.iter().position(|d| d.slot.same(slot, home)) {
            i
        } else {
            if !self.takes_place(slot)? {
                return Err(Why::Gone);
            }
            let mut lines = self.master.clone();
            Times::read(&lines, home)?
                .from(slot, home)?
                .put(&mut lines, home)?;
            for name in ["RRULE", "RDATE", "EXDATE"] {
                put(&mut lines, name, Vec::new());
            }
            let id = one(&self.master, "DTSTART").map(|l| ContentLine {
                name: "RECURRENCE-ID".into(),
                value: slot.value(),
                params: l.params.clone(),
            });
            put(&mut lines, "RECURRENCE-ID", id.into_iter().collect());
            self.dated.push(Dated { slot, lines });
            self.dated.len() - 1
        };
        let lines = &mut self.dated[index].lines;
        if let Some(when) = &change.when {
            let form = Times::read(lines, home)?.start.form;
            times(when, form, home).put(lines, home)?;
        }
        describe(lines, change, None)?;
        touch(lines, change.revises());
        Ok(())
    }

    /// Removes the date at `slot`. False when the series has none left.
    pub fn remove_one(&mut self, slot: At) -> Result<bool> {
        if !self.takes_place(slot)? {
            return Err(Why::Gone);
        }
        self.dated.retain(|d| !d.slot.same(slot, self.home));
        let removed = one(&self.master, "DTSTART")
            .map(|l| ContentLine {
                name: "EXDATE".into(),
                value: slot.value(),
                params: l.params.clone(),
            })
            .ok_or(Why::Unreadable)?;
        let mut all: Vec<ContentLine> = own(&self.master)
            .map(|(_, l)| l)
            .filter(|l| is(l, "EXDATE"))
            .cloned()
            .collect();
        all.push(removed);
        put(&mut self.master, "EXDATE", all);
        touch(&mut self.master, true);
        Ok(!self.dated.is_empty() || !self.slots(None, 1, false)?.is_empty())
    }

    /// Whether `slot` is the first date left, so that "this and the next ones" is all.
    pub fn is_first(&self, slot: At) -> Result<bool> {
        if self.dated.iter().any(|d| self.is_before(d.slot, slot)) {
            return Ok(false);
        }
        let first = self.slots(None, 1, false)?;
        Ok(first.first().is_none_or(|f| !self.is_before(*f, slot)))
    }

    /// Ends the series before `slot` and returns the dates from there as another one.
    pub fn split(&mut self, slot: At) -> Result<Self> {
        let rule = self.rule().ok_or(Why::Rule)?;
        if self.has("RDATE") {
            return Err(Why::Rule);
        }
        if !self.takes_place(slot)? {
            return Err(Why::Gone);
        }
        let old = self.slots(None, COMPARED, false)?;
        let mut tail = self.clone();
        let mut ending = rule.clone();
        let mut rest = rule;
        if let Some(count) = rest.get("COUNT") {
            let count: usize = count.parse().map_err(|_| Why::Rule)?;
            let before = self
                .slots(Some(slot), MAX_SLOTS, true)?
                .iter()
                .filter(|s| self.is_before(**s, slot))
                .count();
            let left = count
                .checked_sub(before)
                .filter(|n| *n > 0 && before < usize::from(MAX_SLOTS))
                .ok_or(Why::Rule)?;
            rest.set("COUNT", left.to_string());
        }
        ending.remove("COUNT");
        ending.set("UNTIL", self.last_before(slot)?);
        put(
            &mut self.master,
            "RRULE",
            vec![line("RRULE", ending.text())],
        );
        put(&mut tail.master, "RRULE", vec![line("RRULE", rest.text())]);

        let home = self.home;
        Times::read(&tail.master, home)?
            .from(slot, home)?
            .put(&mut tail.master, home)?;
        tail.start = slot;
        keep_removed(&mut self.master, |at| at.utc(home) < slot.utc(home))?;
        keep_removed(&mut tail.master, |at| at.utc(home) >= slot.utc(home))?;
        self.dated.retain(|d| d.slot.utc(home) < slot.utc(home));
        tail.dated.retain(|d| d.slot.utc(home) >= slot.utc(home));

        let uid = uuid::Uuid::new_v4().to_string();
        for lines in tail.events_mut() {
            put(lines, "UID", vec![line("UID", uid.clone())]);
            put(lines, "SEQUENCE", Vec::new());
            put(lines, "CREATED", vec![line("CREATED", stamp())]);
            put(lines, invitations::INVITED, Vec::new());
            ask_again(lines);
        }
        touch(&mut self.master, true);

        let (first, second) = (
            self.slots(None, COMPARED, false)?,
            tail.slots(None, COMPARED, false)?,
        );
        let joined = first.iter().chain(&second).take(old.len());
        if first.len() + second.len() < old.len()
            || !joined.zip(&old).all(|(a, b)| a.same(*b, home))
        {
            return Err(Why::Rule);
        }
        Ok(tail)
    }

    fn events_mut(&mut self) -> impl Iterator<Item = &mut Vec<ContentLine>> {
        std::iter::once(&mut self.master).chain(self.dated.iter_mut().map(|d| &mut d.lines))
    }

    /// The UNTIL of a series whose next date would be `slot`.
    fn last_before(&self, slot: At) -> Result<String> {
        Ok(match self.start.form {
            Form::Date => slot.plus(TimeDelta::days(-1))?,
            Form::Local => slot.plus(TimeDelta::seconds(-1))?,
            Form::Utc | Form::Zone(_) => At::from_utc(
                slot.utc(self.home) - TimeDelta::seconds(1),
                Form::Utc,
                self.home,
            ),
        }
        .value())
    }

    /// The UNTIL of a series whose last day is `day`.
    fn last_on(&self, day: NaiveDate) -> String {
        let wall = day.and_time(NaiveTime::MIN) + TimeDelta::seconds(86_399);
        let form = self.start.form;
        match form {
            Form::Date => At::date(day).value(),
            Form::Local => At { wall, form }.value(),
            Form::Utc | Form::Zone(_) => {
                At::from_utc(At { wall, form }.utc(self.home), Form::Utc, self.home).value()
            }
        }
    }

    /// Changes every date. `slot` is the date the new time was given for.
    pub fn change_all(&mut self, slot: At, change: &Change) -> Result<()> {
        let before = self.master.clone();
        if let Some(when) = &change.when {
            self.move_all(slot, when)?;
        }
        match &change.rule {
            Some(Some(rule)) => self.repeat(&Rule::read(rule))?,
            Some(None) => {
                if !self.dated.is_empty() {
                    return Err(Why::Dates);
                }
                for name in ["RRULE", "RDATE", "EXDATE"] {
                    put(&mut self.master, name, Vec::new());
                }
            }
            None => {}
        }
        describe(&mut self.master, change, None)?;
        touch(&mut self.master, change.revises());
        for d in &mut self.dated {
            describe(&mut d.lines, change, Some(&before))?;
            touch(&mut d.lines, change.revises());
        }
        Ok(())
    }

    /// Moves every date as `slot` moves to `when`, which also gives the length.
    fn move_all(&mut self, slot: At, when: &When) -> Result<()> {
        let home = self.home;
        let old = Times::read(&self.master, home)?;
        let new = times(when, self.start.form, home);
        let excepted = self.has("EXDATE") || !self.dated.is_empty();
        if self.has("RDATE") {
            return Err(Why::Rule);
        }
        let same_kind = new.start.form == self.start.form;
        if !same_kind && excepted {
            return Err(Why::Dates);
        }
        let by = if same_kind {
            new.start.wall - slot.wall
        } else {
            new.start.wall - slot.wall.date().and_time(NaiveTime::MIN)
        };
        let base = if same_kind {
            old.start
        } else {
            At {
                wall: old.start.wall.date().and_time(NaiveTime::MIN),
                form: new.start.form,
            }
        };
        let start = base.plus(by)?;
        let days = (start.wall.date() - old.start.wall.date()).num_days();
        let slots = if self.has("RRULE") {
            self.slots(None, COMPARED, true)?
        } else {
            Vec::new()
        };
        let mut steady = true;
        if let Some(mut rule) = self.rule()
            && (by != TimeDelta::zero() || !same_kind)
        {
            if rule.has_any(&["BYHOUR", "BYMINUTE", "BYSECOND"])
                || (!same_kind && rule.get("FREQ") == Some("HOURLY"))
            {
                return Err(Why::Rule);
            }
            steady = shift_days(&mut rule, old.start.wall.date(), days, excepted)?;
            if let Some(until) = rule.get("UNTIL") {
                let until = self.moved_until(until, by, days, start.form)?;
                rule.set("UNTIL", until);
            }
            put(&mut self.master, "RRULE", vec![line("RRULE", rule.text())]);
        }
        new.from(start, home)?.put(&mut self.master, home)?;
        self.start = start;
        if same_kind && by != TimeDelta::zero() {
            self.move_dates(by, old)?;
        } else if new.length(home) != old.length(home) {
            for d in &mut self.dated {
                let own = Times::read(&d.lines, home)?;
                if own.length(home) == old.length(home) {
                    new.from(own.start, home)?.put(&mut d.lines, home)?;
                }
            }
        }
        // A clock change can move the time of one date, never its day.
        let moved = if steady && !slots.is_empty() {
            self.slots(None, COMPARED, true)?
        } else {
            return Ok(());
        };
        let same = moved.len() == slots.len()
            && moved.iter().zip(&slots).all(|(m, s)| {
                (m.wall.date() - s.wall.date()).num_days() == days
                    || (same_kind && m.wall == s.wall + by)
            });
        if same { Ok(()) } else { Err(Why::Rule) }
    }

    /// Moves the removed dates and those that differ, `by` on the clock of the series.
    fn move_dates(&mut self, by: TimeDelta, old: Times) -> Result<()> {
        let (home, form) = (self.home, old.start.form);
        let moved = |at: At| -> Result<At> {
            if at.form == Form::Date || at.form == Form::Local {
                return at.plus(by);
            }
            let on_clock = At::from_utc(at.utc(home), form, home).plus(by)?;
            Ok(At::from_utc(on_clock.utc(home), at.form, home))
        };
        let length = Times::read(&self.master, home)?;
        let mut removed = Vec::new();
        for (_, l) in own(&self.master).filter(|(_, l)| is(l, "EXDATE")) {
            let values: Vec<String> = l
                .value
                .split(',')
                .map(|v| Ok(moved(At::read(v, l)?)?.value()))
                .collect::<Result<_>>()?;
            removed.push(ContentLine {
                value: values.join(","),
                ..l.clone()
            });
        }
        put(&mut self.master, "EXDATE", removed);
        for d in &mut self.dated {
            let own = Times::read(&d.lines, home)?;
            let slot = moved(d.slot)?;
            if let Some(id) = one(&d.lines, "RECURRENCE-ID").cloned() {
                let id = ContentLine {
                    value: slot.value(),
                    ..id
                };
                put(&mut d.lines, "RECURRENCE-ID", vec![id]);
            }
            // A date given its own time keeps it.
            if own.start.same(d.slot, home) {
                let new = if own.length(home) == old.length(home) {
                    length.from(moved(own.start)?, home)?
                } else {
                    own.from(moved(own.start)?, home)?
                };
                new.put(&mut d.lines, home)?;
            }
            d.slot = slot;
        }
        Ok(())
    }

    fn moved_until(&self, until: &str, by: TimeDelta, days: i64, form: Form) -> Result<String> {
        let l = line("UNTIL", until.to_owned());
        let at = At::read(until, &l)?;
        let day = match at.form {
            Form::Utc => At::from_utc(at.utc(self.home), self.start.form, self.home)
                .wall
                .date(),
            _ => at.wall.date(),
        };
        let last = day
            .checked_add_signed(TimeDelta::days(days))
            .ok_or(Why::Time)?;
        if form != self.start.form && (form == Form::Date || self.start.form == Form::Date) {
            let new = Self {
                start: At { form, ..self.start },
                head: Vec::new(),
                master: Vec::new(),
                dated: Vec::new(),
                home: self.home,
            };
            return Ok(new.last_on(last));
        }
        Ok(match at.form {
            Form::Date => At::date(last),
            Form::Utc => {
                let on_clock = At::from_utc(at.utc(self.home), self.start.form, self.home);
                At::from_utc(on_clock.plus(by)?.utc(self.home), Form::Utc, self.home)
            }
            _ => at.plus(by)?,
        }
        .value())
    }

    /// Gives the series another rule. It starts on the first date of it.
    fn repeat(&mut self, rule: &Rule) -> Result<()> {
        if self.has("RDATE") {
            return Err(Why::Rule);
        }
        let mut rule = rule.clone();
        if let Some(day) = rule.get("UNTIL") {
            let day = NaiveDate::parse_from_str(day, "%Y%m%d").map_err(|_| Why::Time)?;
            rule.set("UNTIL", self.last_on(day));
        }
        let kept: Vec<At> = if self.dated.is_empty() {
            Vec::new()
        } else {
            let last = self
                .dated
                .iter()
                .map(|d| d.slot)
                .max_by_key(|s| s.utc(self.home));
            let slots = self.slots(last, MAX_SLOTS, false)?;
            self.dated
                .iter()
                .map(|d| d.slot)
                .filter(|d| slots.iter().any(|s| s.same(*d, self.home)))
                .collect()
        };
        put(&mut self.master, "RRULE", vec![line("RRULE", rule.text())]);
        let first = *self.slots(None, 1, true)?.first().ok_or(Why::NoDate)?;
        if !first.same(self.start, self.home) {
            Times::read(&self.master, self.home)?
                .from(first, self.home)?
                .put(&mut self.master, self.home)?;
            self.start = first;
        }
        for slot in kept {
            if !self
                .slots(Some(slot), MAX_SLOTS, false)?
                .iter()
                .any(|s| s.same(slot, self.home))
            {
                return Err(Why::Dates);
            }
        }
        Ok(())
    }
}

/// Moves the days a rule names by `days`. False when the dates no longer follow one another
/// as before, which a series without exceptions can do.
fn shift_days(rule: &mut Rule, old: NaiveDate, days: i64, excepted: bool) -> Result<bool> {
    if days == 0 {
        return Ok(true);
    }
    let new = old
        .checked_add_signed(TimeDelta::days(days))
        .ok_or(Why::Time)?;
    let index = |d: &str| WEEKDAYS.iter().position(|w| *w == d);
    match rule.get("FREQ") {
        Some("DAILY" | "WEEKLY" | "HOURLY") => {
            if rule.has_any(&["BYMONTH", "BYMONTHDAY", "BYYEARDAY", "BYWEEKNO", "BYSETPOS"]) {
                return Err(Why::Rule);
            }
            if let Some(names) = rule.get("BYDAY") {
                let mut moved: Vec<usize> = names
                    .split(',')
                    .map(|d| {
                        let i = i64::try_from(index(d).ok_or(Why::Rule)?).unwrap_or(0);
                        Ok(usize::try_from((i + days).rem_euclid(7)).unwrap_or(0))
                    })
                    .collect::<Result<_>>()?;
                moved.sort_unstable();
                let names: Vec<&str> = moved.into_iter().map(|i| WEEKDAYS[i]).collect();
                rule.set("BYDAY", names.join(","));
            }
            Ok(true)
        }
        Some("MONTHLY" | "YEARLY") => {
            if excepted {
                return Err(Why::Dates);
            }
            if rule.has_any(&["BYYEARDAY", "BYWEEKNO", "BYSETPOS"]) {
                return Err(Why::Rule);
            }
            if let Some(day) = rule.get("BYMONTHDAY") {
                if day != old.day().to_string() {
                    return Err(Why::Rule);
                }
                rule.set("BYMONTHDAY", new.day().to_string());
            }
            if let Some(month) = rule.get("BYMONTH") {
                if month != old.month().to_string() {
                    return Err(Why::Rule);
                }
                rule.set("BYMONTH", new.month().to_string());
            }
            if let Some(names) = rule.get("BYDAY") {
                let last = names.starts_with('-');
                if names != nth_weekday(old, last) {
                    return Err(Why::Rule);
                }
                let last = last && new.day() + 7 > days_in_month(new);
                rule.set("BYDAY", nth_weekday(new, last));
            }
            Ok(false)
        }
        _ => Err(Why::Rule),
    }
}

fn days_in_month(day: NaiveDate) -> u32 {
    day.with_day(1)
        .and_then(|d| d.checked_add_months(Months::new(1)))
        .and_then(|d| d.checked_sub_days(Days::new(1)))
        .map_or(31, |d| d.day())
}

/// Which weekday of its month `day` is, such as `2TU`, or `-1TU` for the last one.
pub(super) fn nth_weekday(day: NaiveDate, last: bool) -> String {
    let name = WEEKDAYS[day.weekday().num_days_from_monday() as usize];
    if last {
        format!("-{}{name}", (days_in_month(day) - day.day()) / 7 + 1)
    } else {
        format!("{}{name}", (day.day() - 1) / 7 + 1)
    }
}

fn keep_removed(lines: &mut Vec<ContentLine>, keep: impl Fn(At) -> bool) -> Result<()> {
    let mut kept = Vec::new();
    for (_, l) in own(lines).filter(|(_, l)| is(l, "EXDATE")) {
        let mut values = Vec::new();
        for value in l.value.split(',') {
            if keep(At::read(value, l)?) {
                values.push(value);
            }
        }
        if !values.is_empty() {
            kept.push(ContentLine {
                value: values.join(","),
                ..l.clone()
            });
        }
    }
    put(lines, "EXDATE", kept);
    Ok(())
}

/// The guests of an event nobody was told about have not answered it.
fn ask_again(lines: &mut [ContentLine]) {
    let organizer = one(lines, "ORGANIZER").and_then(invitations::address);
    let guests: Vec<usize> = own(lines)
        .filter(|(_, l)| is(l, "ATTENDEE") && invitations::address(l) != organizer)
        .map(|(i, _)| i)
        .collect();
    for i in guests {
        lines[i]
            .params
            .replace_param("PARTSTAT".into(), "NEEDS-ACTION".into());
    }
}

/// Changes what an event says. With `base`, the series before the change, only what the date
/// had like it.
fn describe(
    lines: &mut Vec<ContentLine>,
    change: &Change,
    base: Option<&[ContentLine]>,
) -> Result<()> {
    let follows = |lines: &[ContentLine], name: &str| {
        base.is_none_or(|b| text_of(b, name) == text_of(lines, name))
    };
    if let Some(title) = &change.title
        && follows(lines, "SUMMARY")
    {
        put_text(lines, "SUMMARY", title);
    }
    if let Some(place) = &change.place
        && follows(lines, "LOCATION")
    {
        put_text(lines, "LOCATION", place);
        // They would still point at the old place.
        put(lines, "GEO", Vec::new());
        put(lines, "X-APPLE-STRUCTURED-LOCATION", Vec::new());
    }
    if let Some(note) = &change.note
        && follows(lines, "DESCRIPTION")
    {
        put_text(lines, "DESCRIPTION", note);
        // The same text in HTML.
        put(lines, "X-ALT-DESC", Vec::new());
    }
    if let Some(free) = change.free
        && follows(lines, "TRANSP")
    {
        let value = if free { "TRANSPARENT" } else { "OPAQUE" };
        put(lines, "TRANSP", vec![line("TRANSP", value.into())]);
    }
    if let Some(wanted) = &change.reminders
        && base.is_none_or(|b| reminders(b).0 == reminders(lines).0)
    {
        put_reminders(lines, wanted);
    }
    if let Some((guests, me)) = &change.guests {
        let named = |lines: &[ContentLine]| {
            let mut all: Vec<_> = own(lines)
                .filter(|(_, l)| is(l, "ATTENDEE"))
                .map(|(_, l)| invitations::address(l))
                .collect();
            all.sort_unstable();
            all
        };
        if base.is_none_or(|b| named(b) == named(lines)) {
            let (new, alone) = guest_lines(lines, guests, me).map_err(|_| Why::Organizer)?;
            put(lines, "ATTENDEE", Vec::new());
            if alone {
                put(lines, "ORGANIZER", Vec::new());
            }
            let at = lines
                .iter()
                .position(|l| is(l, "BEGIN"))
                .unwrap_or(lines.len());
            lines.splice(at..at, new);
        }
    }
    Ok(())
}

fn touch(lines: &mut Vec<ContentLine>, revised: bool) {
    let now = stamp();
    put(lines, "DTSTAMP", vec![line("DTSTAMP", now.clone())]);
    put(lines, "LAST-MODIFIED", vec![line("LAST-MODIFIED", now)]);
    if revised {
        let sequence = one(lines, "SEQUENCE")
            .and_then(|l| l.value.trim().parse::<u32>().ok())
            .unwrap_or(0);
        let next = sequence.saturating_add(1).to_string();
        put(lines, "SEQUENCE", vec![line("SEQUENCE", next)]);
    }
}

#[cfg(test)]
mod tests;
