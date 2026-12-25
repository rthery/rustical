//! Events and contacts for Atrium's search page, with the access rules and the matching of
//! the MCP tools. Only the objects whose text holds the words are parsed. See Lific
//! PEN-DOC-11.

use std::sync::Arc;
use std::time::{Duration, Instant};

use caldata::types::CalDateOrDateTime;
use caldata::{CalendarInnerData, IcalEvent};
use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use penates_core::search::{Ask, Hit, Hits, Kind, MAX_HITS};
use penates_core::text::is_hidden;
use penates_ui::i18n::Lang;
use rusqlite::{Connection, OptionalExtension, params};
use rustical_ical::CalendarObject;
use rustical_store::auth::{AuthenticationProvider, PrincipalType};
use rustical_store::{
    AddressbookStore, Calendar, CalendarStore, CombinedCalendarStore, PrefixedCalendarStore,
};
use tokio::sync::Semaphore;

use super::{
    MAX_OCCURRENCES, MAX_WORDS, Span, Tools, base_name, contact_matches, contact_summary,
    event_haystack, parse_lines, prop, span, text_matches, unescape, value_tz, words,
};
use crate::Penates;

/// Longest wait behind another search. With [`READ_TIME`], the answer still comes before
/// Atrium gives up, after 1.5 s.
const TURN_WAIT: Duration = Duration::from_millis(700);
/// The search answers with what it found after this long.
const READ_TIME: Duration = Duration::from_millis(500);
/// Matching events parsed to find which come next.
const MAX_PARSED: usize = 200;
/// Rows kept for contacts when events could fill the answer.
const CONTACT_ROWS: usize = 2;

impl<AP: AuthenticationProvider> Penates<AP> {
    /// Answers Atrium's searches over `RustiCal`'s stores. Call once.
    pub fn serve_search<AS, CS>(self: &Arc<Self>, addr_store: Arc<AS>, cal_store: Arc<CS>)
    where
        AS: AddressbookStore + PrefixedCalendarStore,
        CS: CalendarStore,
    {
        let tools = Arc::new(Tools {
            penates: Arc::clone(self),
            cal: CombinedCalendarStore::new(cal_store).with_store(Arc::clone(&addr_store)),
            addr: addr_store,
        });
        let turn = Arc::new(Semaphore::new(1));
        self.sessions.serve_search(move |ask| {
            let (tools, turn) = (Arc::clone(&tools), Arc::clone(&turn));
            async move {
                tools.find(ask, turn).await.map_err(|step| {
                    // An error's own text may quote an event or a contact.
                    tracing::error!(step, "search failed");
                    "internal".to_owned()
                })
            }
        });
    }
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Tools<AP, AS> {
    /// The step that failed as the error. The turn is kept until the last read ends.
    async fn find(&self, ask: Ask, turn: Arc<Semaphore>) -> Result<Hits, &'static str> {
        let turn = tokio::time::timeout(TURN_WAIT, turn.acquire_owned());
        let turn = turn.await.ok().and_then(Result::ok).ok_or("busy")?;
        // The words past the most are ignored, as in a search of the mail.
        let first: Vec<&str> = ask.query.split_whitespace().take(MAX_WORDS).collect();
        let Ok(words) = words(&first.join(" ")) else {
            return Ok(Hits::default());
        };
        let user = ask.user_id;
        let name = self
            .penates
            .db
            .read(move |c| -> penates_core::Result<Option<String>> {
                Ok(c.prepare_cached("SELECT name FROM user WHERE id = ?1")?
                    .query_row([user], |r| r.get(0))
                    .optional()?)
            })
            .await
            .map_err(|_| "member")?;
        let Some(name) = name else {
            return Ok(Hits::default());
        };
        let principal = self
            .penates
            .auth_provider
            .get_principal(&name)
            .await
            .map_err(|_| "principal")?;
        let Some(principal) = principal.filter(|p| p.principal_type == PrincipalType::Individual)
        else {
            return Ok(Hits::default());
        };
        let cals = self
            .event_calendars(&principal, None)
            .await
            .map_err(|_| "calendars")?;
        let books: Vec<(String, String)> = self
            .addressbooks(&principal)
            .await
            .map_err(|_| "address books")?
            .into_iter()
            .map(|b| (b.principal, b.id))
            .collect();
        let lang = Lang::from_code(&ask.lang).unwrap_or_default();
        self.penates
            .db
            .read(move |c| -> penates_core::Result<Option<Hits>> {
                let _turn = turn;
                let until = Instant::now() + READ_TIME;
                // Photos make the contacts the slower ones to read.
                let events = events(c, &cals, &words, lang, until)?;
                let contacts = contacts(c, &books, &words, until)?;
                let found = share(events, contacts);
                if Instant::now() > until {
                    tracing::warn!("search stopped before its last events or contacts");
                    if found.hits.is_empty() {
                        return Ok(None);
                    }
                }
                Ok(Some(found))
            })
            .await
            .map_err(|_| "read")?
            .ok_or("too slow")
    }
}

/// [`MAX_HITS`] rows of both kinds.
fn share(mut events: Vec<Hit>, mut contacts: Vec<Hit>) -> Hits {
    contacts.truncate(CONTACT_ROWS.max(MAX_HITS.saturating_sub(events.len())));
    events.truncate(MAX_HITS - contacts.len());
    events.append(&mut contacts);
    Hits {
        hits: events,
        more: String::new(),
    }
}

fn contacts(
    c: &Connection,
    books: &[(String, String)],
    words: &[String],
    until: Instant,
) -> rusqlite::Result<Vec<Hit>> {
    let mut query = c.prepare_cached(
        "SELECT vcf FROM addressobjects
         WHERE principal = ?1 AND addressbook_id = ?2 AND deleted_at IS NULL",
    )?;
    let mut found = Vec::new();
    let mut card = String::new();
    for (owner, book) in books {
        let mut rows = query.query((owner, book))?;
        while let Some(row) = rows.next()? {
            if Instant::now() > until {
                break;
            }
            let Ok(vcf) = row.get_ref(0)?.as_str() else {
                continue;
            };
            keep_searched(vcf, &mut card);
            let contact = contact_summary(&parse_lines(&card));
            if !contact_matches(words, &contact) {
                continue;
            }
            let org = contact.org.unwrap_or_default();
            let (title, detail) = if is_blank(&contact.name) {
                (org, String::new())
            } else {
                (contact.name, org)
            };
            // One with an address or a phone number only: neither is shown.
            if !is_blank(&title) {
                found.push((title.to_lowercase(), title, detail));
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found.truncate(MAX_HITS);
    let hit = |(_, title, detail)| Hit {
        kind: Kind::Contact,
        title,
        detail,
        path: String::new(),
    };
    Ok(found.into_iter().map(hit).collect())
}

/// The lines of `vcf` that [`contact_summary`] reads, in `card`: a photo is most of the
/// others.
fn keep_searched(vcf: &str, card: &mut String) {
    card.clear();
    let mut keep = false;
    for line in vcf.split_inclusive('\n') {
        if !line.starts_with([' ', '\t']) {
            let name = line.split([':', ';']).next().unwrap_or_default();
            keep = ["FN", "N", "EMAIL", "TEL", "ORG"]
                .iter()
                .any(|n| base_name(name).eq_ignore_ascii_case(n));
        }
        if keep {
            card.push_str(line);
        }
    }
}

/// Whether nothing of `text` would show.
fn is_blank(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_whitespace() || c.is_control() || is_hidden(c))
}

/// An event whose text holds the words, not parsed yet.
struct Candidate<'a> {
    cal: &'a Calendar,
    ics: String,
    first: Option<NaiveDate>,
    /// `None` when its dates have no known end.
    last: Option<NaiveDate>,
    /// A series that is over, or may be.
    ending: bool,
}

/// The next ones first, then the latest past ones.
fn events(
    c: &Connection,
    cals: &[Calendar],
    words: &[String],
    lang: Lang,
    until: Instant,
) -> rusqlite::Result<Vec<Hit>> {
    let now = Utc::now();
    let yesterday = (now - TimeDelta::days(1)).date_naive();
    let (mut next, mut past) = candidates(c, cals, words, yesterday, until)?;
    // A series that began long ago may have the very next date.
    next.sort_by_key(|e| (e.ending, e.first.unwrap_or(yesterday).max(yesterday)));
    past.sort_by_key(|e| std::cmp::Reverse(e.last));
    next.truncate(MAX_PARSED);
    past.truncate(MAX_HITS);

    let mut found: Vec<(Span, Hit)> = Vec::with_capacity(next.len() + past.len());
    for event in next.into_iter().chain(past) {
        if Instant::now() > until {
            break;
        }
        found.extend(shown(event, words, lang, now));
    }
    found.sort_by_key(|(s, _)| {
        let start = s.start.timestamp();
        if s.end >= now {
            (0, start)
        } else {
            (1, -start)
        }
    });
    found.truncate(MAX_HITS);
    Ok(found.into_iter().map(|(_, hit)| hit).collect())
}

/// Those that may still take place on `day` or later, and the others.
fn candidates<'a>(
    c: &Connection,
    cals: &'a [Calendar],
    words: &[String],
    day: NaiveDate,
    until: Instant,
) -> rusqlite::Result<(Vec<Candidate<'a>>, Vec<Candidate<'a>>)> {
    let mut query = c.prepare_cached(
        "SELECT ics, first_occurence, last_occurence FROM calendarobjects
         WHERE principal = ?1 AND cal_id = ?2 AND object_type = 0 AND deleted_at IS NULL",
    )?;
    let (mut next, mut past) = (Vec::new(), Vec::new());
    let mut text = EventText::default();
    for cal in cals {
        let mut rows = query.query(params![cal.principal, cal.id])?;
        while let Some(row) = rows.next()? {
            if Instant::now() > until {
                break;
            }
            let Ok(ics) = row.get_ref(0)?.as_str() else {
                continue;
            };
            if !text.matches(ics, words) {
                continue;
            }
            let date = |i| -> rusqlite::Result<Option<NaiveDate>> {
                let text = row.get_ref(i)?.as_str_or_null().ok().flatten();
                Ok(text.and_then(|t| t.parse().ok()))
            };
            let (first, mut last) = (date(1)?, date(2)?);
            // Neither a series nor an event without an end has its last date stored.
            if last.is_none() && !text.series {
                last = first;
            }
            let event = Candidate {
                cal,
                ics: ics.to_owned(),
                first,
                last,
                ending: text.may_be_over(day),
            };
            if event.last.is_none_or(|last| last >= day) {
                next.push(event);
            } else {
                past.push(event);
            }
        }
    }
    Ok((next, past))
}

enum Field {
    Text,
    Rule,
}

/// Reads the title, place, description and rule of the events of iCalendar text.
#[derive(Default)]
struct EventText {
    /// Value of the property being read, folded lines joined.
    value: String,
    text: String,
    /// The last repeat rule read, in capitals.
    rule: String,
    /// Whether the event has more than one date.
    series: bool,
}

impl EventText {
    /// Whether one event of `ics` holds every word.
    fn matches(&mut self, ics: &str, words: &[String]) -> bool {
        self.value.clear();
        self.text.clear();
        self.rule.clear();
        self.series = false;
        let (mut in_event, mut inner, mut found) = (false, 0_u32, false);
        let mut wanted = None;
        for line in ics.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if let Some(rest) = line.strip_prefix([' ', '\t']) {
                if wanted.is_some() {
                    self.value.push_str(rest);
                }
                continue;
            }
            match wanted.take() {
                Some(Field::Text) => {
                    self.text.push_str(&unescape(&self.value).to_lowercase());
                    self.text.push('\n');
                }
                Some(Field::Rule) => self.rule = self.value.to_ascii_uppercase(),
                None => {}
            }
            self.value.clear();
            let Some(end) = line.find([':', ';']) else {
                continue;
            };
            let (name, rest) = line.split_at(end);
            let is = |other: &str| name.eq_ignore_ascii_case(other);
            if is("BEGIN") {
                if in_event {
                    inner += 1;
                } else {
                    in_event = rest[1..].trim().eq_ignore_ascii_case("VEVENT");
                }
            } else if is("END") {
                if inner > 0 {
                    inner -= 1;
                } else if in_event {
                    found = found || text_matches(words, &self.text);
                    self.text.clear();
                    in_event = false;
                }
            } else if in_event && inner == 0 {
                let field = if is("SUMMARY") || is("LOCATION") || is("DESCRIPTION") {
                    Field::Text
                } else if is("RRULE") {
                    self.series = true;
                    Field::Rule
                } else {
                    self.series |= is("RDATE");
                    continue;
                };
                if let Some(value) = after_parameters(rest) {
                    self.value.push_str(value);
                    wanted = Some(field);
                }
            }
        }
        found
    }

    /// Whether the series read last may have no date on `day` or later. How long a number
    /// of dates lasts is known only once they are worked out.
    fn may_be_over(&self, day: NaiveDate) -> bool {
        if !self.series {
            return false;
        }
        let until = self.rule.split(';').find_map(|p| p.strip_prefix("UNTIL="));
        let until = until.and_then(|u| NaiveDate::parse_from_str(u.get(..8)?, "%Y%m%d").ok());
        self.rule.is_empty()
            || self.rule.contains("COUNT=")
            || until.is_some_and(|until| until < day)
    }
}

/// The value after the parameters, whose quoted ones may hold a colon.
fn after_parameters(rest: &str) -> Option<&str> {
    let mut quoted = false;
    let colon = rest.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    Some(&rest[colon + 1..])
}

/// The date of `event` to show and its row: the next one, or the last. `None` for one that
/// is called off or cannot be read.
fn shown(
    event: Candidate<'_>,
    words: &[String],
    lang: Lang,
    now: DateTime<Utc>,
) -> Option<(Span, Hit)> {
    let object = CalendarObject::from_ics(event.ics).ok()?;
    let CalendarInnerData::Event(master, overrides) = object.get_inner().get_inner() else {
        return None;
    };
    let first = &master.dtstart.0;
    // A calendar without a zone shows the event in its own.
    let tz = event.cal.get_timezone();
    let zone = match (tz.or_else(|| value_tz(first)), first) {
        (Some(tz), _) => Zone::Named(tz),
        (None, CalDateOrDateTime::DateTime(at)) if !at.timezone().is_local() => Zone::Utc,
        (None, _) => Zone::None,
    };
    let day = TimeDelta::days(1);
    let year = TimeDelta::days(366);
    let dates = |start, end| {
        let dates =
            master.expand_recurrence(Some(start), Some(end), MAX_OCCURRENCES, overrides.clone());
        dates.into_iter().filter_map(|occ| {
            let called_off =
                prop(&occ, "STATUS").is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"));
            (!called_off && text_matches(words, &event_haystack(&occ)))
                .then(|| (span(&occ, tz), occ))
        })
    };
    // Outside a series, the event comes back whatever the period.
    let latest = |start, end| dates(start, end).max_by_key(|(s, _)| s.start);
    let found = dates(now - day, now + year)
        .filter(|(s, _)| s.end >= now)
        .min_by_key(|(s, _)| s.start)
        .or_else(|| latest(now - year, now))
        .or_else(|| {
            let first = event.first?.and_time(NaiveTime::MIN).and_utc();
            latest(first - day, first + year)
        });
    let (when, occ) = found?;
    let hit = row(event.cal, &occ, &when, zone, lang);
    Some((when, hit))
}

#[derive(Clone, Copy)]
enum Zone {
    Named(chrono_tz::Tz),
    Utc,
    /// A time that is the same everywhere.
    None,
}

fn row(cal: &Calendar, occ: &IcalEvent, when: &Span, zone: Zone, lang: Lang) -> Hit {
    let title = occ.summary.as_ref().map_or_default(|s| unescape(&s.0));
    let title = match lang {
        Lang::Fr if is_blank(&title) => "(Sans titre)",
        Lang::En if is_blank(&title) => "(No title)",
        _ => &title,
    };
    let date = match (when.days, zone) {
        (Some((first, _)), _) => first.format("%Y-%m-%d").to_string(),
        (None, Zone::Named(tz)) => {
            let start = when.start.with_timezone(&tz);
            start.format("%Y-%m-%d %H:%M").to_string()
        }
        (None, Zone::Utc) => when.start.format("%Y-%m-%d %H:%M UTC").to_string(),
        (None, Zone::None) => when.start.format("%Y-%m-%d %H:%M").to_string(),
    };
    let calendar = cal.meta.displayname.as_deref().unwrap_or(&cal.id);
    Hit {
        kind: Kind::Event,
        title: title.to_owned(),
        detail: format!("{date} · {calendar}"),
        path: String::new(),
    }
}
