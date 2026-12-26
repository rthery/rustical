//! Invitations by mail through Nuntium, which holds the user's mailbox: `invitation_send`
//! (PEN-161), `invitations_list` and `invitation_respond` (PEN-162). Nothing is sent
//! outside these tools: a `CalDAV` write never leaves the house. Received calendars are
//! untrusted, and so is the sender of the mail that carried them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::time::Duration;

use penates_core::peer;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{
    AddressbookStore, AuthenticationProvider, Calendar, CalendarInnerData, CalendarObject,
    CalendarObjectType, CalendarReadStore, CalendarWriteStore, ContentLine, ContentLineParser,
    Deserialize, IcalEvent, MAX_TITLE, McpCaller, PRODID, Principal, Span, TimeDelta, ToolError,
    ToolOutput, Tools, Utc, Value, args, calendar_id, check_edited, date_arg, edited, fmt_value,
    generate, holds_events, id_arg, import_event, invalid, is_recurring, json, line, parse_lines,
    raw_prop, span, span_fields, stamp, store_err, unescape, value_tz,
};

const NUNTIUM: &str = "nuntium";
pub(super) const MAX_RECIPIENTS: usize = 50;
const DEFAULT_DAYS: i64 = 30;
/// How far back an answered invitation may have been received.
const MAX_DAYS: i64 = 180;
/// Of a calendar from the mail.
const MAX_LINES: usize = 5000;
pub(super) const MAX_EVENTS: usize = 50;
/// Nuntium's answer for a user without a mailbox.
const NO_MAILBOX: &str = "no mail account is connected";
/// Longest wait for the members' addresses when events are listed.
const HOUSEHOLD_TIMEOUT: Duration = Duration::from_secs(2);
/// On the user's own copy: the DTSTAMP of the last answer applied to an attendee.
const APPLIED: &str = "X-PENATES-REPLY";
/// Next to it: the times that answer was for.
const APPLIED_TIMES: &str = "X-PENATES-TIMES";
/// Longest address shown to a model.
const MAX_SHOWN: usize = 80;
/// On a stored invitation: the address that mailed it, the only one besides the
/// organizer's that can change or cancel it (calendar services mail for their users).
pub(super) const SENDER: &str = rustical_ical::SENDER;
/// On it: Nuntium said that the mail may not come from there.
pub(super) const UNVERIFIED: &str = "X-PENATES-UNVERIFIED";
/// On the user's own event: an address an invitation was mailed to, kept when the guest is
/// removed so that they can be told.
pub(super) const INVITED: &str = "X-PENATES-INVITED";
/// On it, once a removed guest was sent a cancellation: its SEQUENCE.
pub(super) const UNINVITED: &str = "X-PENATES-CANCELLED";
/// On it, once that guest was invited again.
pub(super) const BACK: &str = "X-PENATES-BACK";
/// On it: the lowest SEQUENCE to mail that address, past a cancellation it got. The event's
/// own stays, so that the other guests' answers still count.
const FLOOR: &str = "X-PENATES-AFTER";

/// What an event says to other people. Alarms, notes and vendor fields stay home, and
/// those of a received event are not stored.
const SHARED: [&str; 19] = [
    "UID",
    "DTSTART",
    "DTEND",
    "DURATION",
    "SUMMARY",
    "DESCRIPTION",
    "LOCATION",
    "GEO",
    "URL",
    "STATUS",
    "PRIORITY",
    "RRULE",
    "RDATE",
    "EXDATE",
    "RECURRENCE-ID",
    "SEQUENCE",
    "DTSTAMP",
    "ORGANIZER",
    "ATTENDEE",
];
/// Repeated, these read differently in each app.
const SINGLE: [&str; 17] = [
    "UID",
    "DTSTART",
    "DTEND",
    "DURATION",
    "SUMMARY",
    "DESCRIPTION",
    "LOCATION",
    "GEO",
    "URL",
    "STATUS",
    "PRIORITY",
    "RRULE",
    "RECURRENCE-ID",
    "SEQUENCE",
    "DTSTAMP",
    "ORGANIZER",
    "TRANSP",
];
/// What a time zone needs; the rest is free text.
const ZONE: [&str; 9] = [
    "BEGIN",
    "END",
    "TZID",
    "X-LIC-LOCATION",
    "DTSTART",
    "TZOFFSETFROM",
    "TZOFFSETTO",
    "RRULE",
    "RDATE",
];
const PERSON_PARAMS: [&str; 5] = ["CN", "CUTYPE", "ROLE", "PARTSTAT", "RSVP"];
const VALUE_PARAMS: [&str; 2] = ["TZID", "VALUE"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
enum Method {
    Request,
    Reply,
    Cancel,
}

impl Method {
    const fn name(self) -> &'static str {
        match self {
            Self::Request => "REQUEST",
            Self::Reply => "REPLY",
            Self::Cancel => "CANCEL",
        }
    }
}

#[derive(Debug, Serialize)]
struct Send<'a> {
    method: Method,
    ics: &'a str,
    recipients: &'a [String],
}

/// An entry of Nuntium's `list_itip`.
#[derive(Debug, Deserialize)]
struct Received {
    id: String,
    date: String,
    from: String,
    method: Method,
    ics: String,
    /// The provider checked that the mail comes from the domain of `from`. `None` when
    /// Nuntium does not say.
    #[serde(default)]
    from_verified: Option<bool>,
}

impl Received {
    /// Proven, not only unsaid: what changes something without the user asks for this.
    fn proven(&self) -> bool {
        self.from_verified == Some(true)
    }
}

/// Nuntium's `list_itip` with `complete`.
#[derive(Debug, Deserialize)]
struct Inbox {
    invitations: Vec<Received>,
    /// False when a mail was left out: too large, out of time or budget, or a full list.
    complete: bool,
}

/// Said to the model when [`Inbox::complete`] is false.
const INCOMPLETE: &str = "Not every mail could be read, so invitations, answers or cancellations \
                          may be missing. Tell the user to check their mail for them.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Invitation,
    Cancellation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer {
    Accepted,
    Declined,
    Tentative,
}

impl Answer {
    const fn partstat(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Declined => "DECLINED",
            Self::Tentative => "TENTATIVE",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SendArgs {
    calendar_id: String,
    uid: String,
    kind: Kind,
    title: String,
    start: String,
    end: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    repeats: bool,
    #[serde(default)]
    edited_occurrences: usize,
    recipients: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    since: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RespondArgs {
    id: String,
    calendar_id: String,
    answer: Answer,
    title: String,
    start: String,
    end: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    repeats: bool,
    #[serde(default)]
    edited_occurrences: usize,
    #[serde(default)]
    changed_dates: Vec<String>,
    organizer: String,
    sent_by: String,
}

/// One VEVENT: its own lines, and its alarms whole.
#[derive(Debug, Default, Clone)]
struct Event {
    lines: Vec<ContentLine>,
    alarms: Vec<ContentLine>,
}

impl Event {
    fn all<'a, 'n>(&'a self, name: &'n str) -> impl Iterator<Item = &'a ContentLine> + use<'a, 'n> {
        self.lines.iter().filter(move |l| l.name == name)
    }

    /// The only `name` line, `None` when missing or repeated.
    fn one(&self, name: &str) -> Option<&ContentLine> {
        let mut all = self.all(name);
        all.next().filter(|_| all.next().is_none())
    }

    fn value(&self, name: &str) -> Option<&str> {
        self.one(name).map(|l| l.value.as_str())
    }

    fn organizer(&self) -> Option<String> {
        self.one("ORGANIZER").and_then(address)
    }

    fn attendees(&self) -> impl Iterator<Item = String> {
        self.all("ATTENDEE").filter_map(address)
    }

    fn sequence(&self) -> u32 {
        self.value("SEQUENCE")
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    }

    fn is_occurrence(&self) -> bool {
        self.all("RECURRENCE-ID").next().is_some()
    }

    /// Whether both are the series, or the same date of it.
    fn same_date(&self, other: &Self) -> bool {
        self.value("RECURRENCE-ID") == other.value("RECURRENCE-ID")
    }

    fn version(&self) -> (u32, &str) {
        (self.sequence(), self.value("DTSTAMP").unwrap_or_default())
    }

    /// A short mark of when the event is.
    fn times_mark(&self) -> String {
        let lines: Vec<ContentLine> = ["DTSTART", "DTEND", "DURATION", "RRULE"]
            .iter()
            .flat_map(|name| self.all(name))
            .cloned()
            .collect();
        let mut mark = penates_core::b64url(&penates_core::sha256(generate(&lines)));
        mark.truncate(16);
        mark
    }

    /// Guests who answered for other times have to answer again.
    fn ask_again(&mut self) {
        let mark = self.times_mark();
        for l in self.lines.iter_mut().filter(|l| l.name == "ATTENDEE") {
            let old = l.params.get_param(APPLIED_TIMES).is_some_and(|m| m != mark);
            if old {
                l.params
                    .replace_param("PARTSTAT".into(), "NEEDS-ACTION".into());
                l.params.remove(APPLIED_TIMES);
            }
        }
    }

    fn open_for(&self, me: &str) -> bool {
        self.all("ATTENDEE")
            .filter(|l| address(l).as_deref() == Some(me))
            .all(needs_action)
    }

    fn mark(&self, who: &str) -> Option<&ContentLine> {
        self.all(INVITED)
            .find(|l| address(l).as_deref() == Some(who))
    }

    fn invited(&self, who: &str) -> bool {
        self.mark(who).is_some()
    }

    /// The lowest SEQUENCE that calendars holding a cancellation of one of `who` take.
    fn floor(&self, who: &[String]) -> u32 {
        let number = |l: &ContentLine, name| l.params.get_param(name)?.parse::<u32>().ok();
        who.iter()
            .filter_map(|w| self.mark(w))
            .flat_map(|l| {
                [
                    number(l, FLOOR),
                    number(l, UNINVITED).map(|n| n.saturating_add(1)),
                ]
            })
            .flatten()
            .max()
            .unwrap_or(0)
    }

    /// Notes that an invitation with SEQUENCE `floor` or more goes to `who`.
    fn invite(&mut self, who: &str, floor: u32) {
        let found = self
            .lines
            .iter()
            .position(|l| l.name == INVITED && address(l).as_deref() == Some(who));
        let at = found.unwrap_or_else(|| {
            self.lines.push(line(INVITED, format!("mailto:{who}")));
            self.lines.len() - 1
        });
        let params = &mut self.lines[at].params;
        if params.get_param(UNINVITED).is_some() {
            params.replace_param(BACK.into(), "TRUE".into());
        }
        if floor > 0 {
            params.replace_param(FLOOR.into(), floor.to_string());
        }
    }

    fn cancelled(&self) -> bool {
        self.value("STATUS")
            .is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"))
    }
}

/// An iCalendar object taken apart.
#[derive(Debug, Default, Clone)]
struct Parsed {
    methods: Vec<String>,
    /// VTIMEZONE blocks by TZID.
    zones: Vec<(String, Vec<ContentLine>)>,
    events: Vec<Event>,
}

impl Parsed {
    /// `None` for anything that is not one well-formed calendar of one event's VEVENTs.
    fn read(ics: &str) -> Option<Self> {
        Self::read_within(ics, MAX_LINES, MAX_EVENTS)
    }

    /// The user's own event, which grows with every changed date.
    fn read_own(ics: &str) -> Option<Self> {
        Self::read_within(ics, MAX_LINES * 20, MAX_EVENTS * 40)
    }

    fn read_within(ics: &str, max_lines: usize, max_events: usize) -> Option<Self> {
        let bare_cr = ics.replace("\r\n", "\n").contains('\r');
        if bare_cr
            || ics
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\r' | '\n' | '\t'))
        {
            return None;
        }
        let mut out = Self::default();
        let mut open: Vec<String> = Vec::with_capacity(4);
        let mut calendars = 0;
        for (count, l) in ContentLineParser::from_slice(ics.as_bytes()).enumerate() {
            let mut l = l.ok()?;
            if count >= max_lines {
                return None;
            }
            l.name.make_ascii_uppercase();
            let begin = l.name == "BEGIN";
            let end = l.name == "END";
            if begin {
                open.push(l.value.trim().to_ascii_uppercase());
                match open.as_slice() {
                    [_] => calendars += 1,
                    [_, kind] if kind == "VEVENT" => out.events.push(Event::default()),
                    [_, kind] if kind == "VTIMEZONE" => {
                        out.zones.push((String::new(), Vec::new()));
                    }
                    _ => {}
                }
            }
            let path: Vec<&str> = open.iter().map(String::as_str).collect();
            match path.as_slice() {
                ["VCALENDAR"] if l.name == "METHOD" => {
                    out.methods.push(l.value.trim().to_ascii_uppercase());
                }
                ["VCALENDAR", "VTIMEZONE", rest @ ..] => {
                    let zone = out.zones.last_mut()?;
                    if rest.is_empty() && l.name == "TZID" {
                        zone.0.clone_from(&l.value);
                    }
                    if ZONE.contains(&l.name.as_str()) {
                        zone.1.push(l.clone());
                    }
                }
                ["VCALENDAR", "VEVENT"] if !begin && !end => {
                    out.events.last_mut()?.lines.push(l.clone());
                }
                ["VCALENDAR", "VEVENT", "VALARM", ..] => {
                    out.events.last_mut()?.alarms.push(l.clone());
                }
                ["VCALENDAR", ..] => {}
                _ => return None,
            }
            if end && open.pop()? != l.value.trim().to_ascii_uppercase() {
                return None;
            }
        }
        let uid = out.events.first()?.value("UID")?.to_owned();
        let one_event = out.events.iter().all(|e| {
            e.value("UID") == Some(&uid) && SINGLE.iter().all(|name| e.all(name).count() <= 1)
        });
        let done = calendars == 1 && open.is_empty();
        (done && one_event && out.events.len() <= max_events).then_some(out)
    }

    /// The series' VEVENT, or the first when only occurrences are given.
    fn master(&self) -> Option<&Event> {
        self.series().or_else(|| self.events.first())
    }

    /// The series' VEVENT, or the only one of a single event.
    fn series(&self) -> Option<&Event> {
        self.events.iter().find(|e| !e.is_occurrence())
    }

    /// The index of [`Self::master`].
    fn master_index(&self) -> usize {
        self.events
            .iter()
            .position(|e| !e.is_occurrence())
            .unwrap_or(0)
    }

    fn uid(&self) -> &str {
        self.events
            .first()
            .and_then(|e| e.value("UID"))
            .unwrap_or_default()
    }

    /// The organizer all VEVENTs agree on.
    fn organizer(&self) -> Option<String> {
        let first = self.events.first()?.organizer()?;
        self.events
            .iter()
            .all(|e| e.organizer().as_ref() == Some(&first))
            .then_some(first)
    }

    fn attends(&self, who: &str) -> bool {
        self.events.iter().any(|e| e.attendees().any(|a| a == who))
    }

    /// Renames every time zone to its IANA name, whose rules are then ours and not the
    /// mail's: everyone sees the time the user approved. `None` for an unknown one.
    fn use_known_zones(&mut self) -> Option<()> {
        let zones = &self.zones;
        let known = |name: &str| vtimezones_rs::VTIMEZONES.contains_key(name);
        for l in self.events.iter_mut().flat_map(|e| &mut e.lines) {
            let Some(tzid) = l.params.get_tzid().filter(|t| !known(t)) else {
                continue;
            };
            let location = zones
                .iter()
                .find(|(id, _)| id == tzid)
                .and_then(|(_, z)| z.iter().find(|l| l.name == "X-LIC-LOCATION"))
                .map(|l| l.value.as_str())
                .filter(|name| known(name));
            let name = match location {
                Some(name) => name,
                None => caldata::types::get_proprietary_tzid(tzid)?.name(),
            };
            l.params.replace_param("TZID".into(), name.to_owned());
        }
        Some(())
    }

    /// The VTIMEZONE of every TZID in `events`, from this calendar or the IANA database.
    fn zones_of(&self, events: &[Vec<ContentLine>]) -> Vec<ContentLine> {
        let mut names: Vec<&str> = Vec::new();
        for tzid in events.iter().flatten().filter_map(|l| l.params.get_tzid()) {
            if !names.contains(&tzid) {
                names.push(tzid);
            }
        }
        let mut out = Vec::new();
        for name in names {
            if let Some(ics) = vtimezones_rs::VTIMEZONES.get(name) {
                let mut inside = false;
                for l in parse_lines(ics) {
                    let zone = l.value == "VTIMEZONE";
                    inside |= zone && l.name == "BEGIN";
                    let last = zone && l.name == "END";
                    if inside {
                        out.push(l);
                    }
                    inside &= !last;
                }
            } else if let Some((_, zone)) = self.zones.iter().find(|(id, _)| id == name) {
                out.extend(zone.iter().cloned());
            }
        }
        out
    }

    /// A calendar of `events` with the time zones they use.
    fn build(&self, method: Option<Method>, events: Vec<Vec<ContentLine>>) -> String {
        let mut out = vec![
            line("BEGIN", "VCALENDAR".into()),
            line("VERSION", "2.0".into()),
            line("PRODID", PRODID.into()),
        ];
        if let Some(method) = method {
            out.push(line("METHOD", method.name().into()));
        }
        out.extend(self.zones_of(&events));
        for event in events {
            out.push(line("BEGIN", "VEVENT".into()));
            out.extend(event);
            out.push(line("END", "VEVENT".into()));
        }
        out.push(line("END", "VCALENDAR".into()));
        generate(&out)
    }
}

/// The lowercase address of an ORGANIZER or ATTENDEE, `None` unless it is a plain one.
pub(super) fn address(l: &ContentLine) -> Option<String> {
    let value = l.value.trim();
    let scheme = value.get(..7)?;
    if !scheme.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    plain_address(&value[7..])
}

/// An organizer as a model may read it: a plain address of a usual length, or nobody by name.
pub(super) fn shown(who: &str) -> &str {
    if who.len() <= MAX_SHOWN && plain_address(who).is_some() {
        who
    } else {
        "someone unknown"
    }
}

/// The members of the household among some organizers.
pub(super) struct Household {
    /// Mail addresses.
    found: HashSet<String>,
    /// Organizers named by their address on this server, and whose calendars they can open.
    members: HashMap<String, Principal>,
    /// Organizers that could not be checked: a mailbox or a member could not be read.
    unread: HashSet<String>,
}

impl Household {
    /// Whether `who` organizes as a member in a calendar of `owner`. Any file can name a
    /// member who never sees that calendar.
    pub(super) fn holds(&self, who: &str, owner: &str) -> bool {
        self.found.contains(who) || self.members.get(who).is_some_and(|m| m.is_principal(owner))
    }

    /// Whether `who`, not held, may still be a member.
    pub(super) fn unsure(&self, who: &str) -> bool {
        self.unread.contains(who)
    }
}

/// What clients name their own events with: the principal's address on this server, a path or
/// a whole URL. `who` is lowercase.
fn principal_name<'a>(who: &'a str, origin: &str) -> Option<&'a str> {
    let path = match who.strip_prefix('/') {
        Some(path) => path,
        None => who
            .strip_prefix(origin.to_ascii_lowercase().as_str())?
            .strip_prefix('/')?,
    };
    let name = path
        .strip_prefix("caldav/principal/")
        .or_else(|| path.strip_prefix("caldav-compat/principal/"))?;
    let name = name.strip_suffix('/').unwrap_or(name);
    (!name.is_empty() && !name.contains('/')).then_some(name)
}

fn plain_address(value: &str) -> Option<String> {
    let value = value.trim();
    let (local, domain) = value.split_once('@')?;
    let ok = !local.is_empty()
        && !domain.is_empty()
        && value.len() <= 254
        && value
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"<>()[],;:\\\"".contains(&b))
        && !domain.contains('@');
    ok.then(|| value.to_ascii_lowercase())
}

/// The `attendees` argument of a tool: distinct plain addresses.
pub(super) fn guest_addresses(given: &[String]) -> Result<Vec<String>, ToolError> {
    if given.len() > MAX_RECIPIENTS {
        return Err(invalid(format!("at most {MAX_RECIPIENTS} attendees")));
    }
    let mut out = Vec::with_capacity(given.len());
    for value in given {
        let address = plain_address(value)
            .ok_or_else(|| invalid("attendees must be plain email addresses"))?;
        if !out.contains(&address) {
            out.push(address);
        }
    }
    Ok(out)
}

/// The shared fields of an event, without vendor parameters.
/// Why a mail to guests is refused when [`version`] differs.
pub(super) const UNSEEN: &str = "this event changed since the person saw it";

/// Names what guests are mailed of an event, apart from what sending and answers change.
pub(super) fn version(ics: &str) -> String {
    let events = Parsed::read_own(ics).map_or_default(|c| c.events);
    let mut lines = Vec::new();
    for event in &events {
        lines.push(line("BEGIN", "VEVENT".into()));
        lines.extend(
            shared(event)
                .into_iter()
                .filter(|l| !matches!(l.name.as_str(), "SEQUENCE" | "DTSTAMP"))
                .map(|l| match address(&l) {
                    Some(a) if l.name == "ATTENDEE" => line("ATTENDEE", a),
                    _ => l,
                }),
        );
    }
    let mut name = penates_core::b64url(&penates_core::sha256(generate(&lines)));
    name.truncate(24);
    name
}

fn shared(event: &Event) -> Vec<ContentLine> {
    event
        .lines
        .iter()
        .filter(|l| SHARED.contains(&l.name.as_str()))
        .filter(|l| {
            l.name != "URL" || l.value.starts_with("https://") || l.value.starts_with("http://")
        })
        .map(|l| {
            let kept: &[&str] = if matches!(l.name.as_str(), "ORGANIZER" | "ATTENDEE") {
                &PERSON_PARAMS
            } else {
                &VALUE_PARAMS
            };
            let params: Vec<(String, Vec<String>)> = kept
                .iter()
                .filter_map(|p| Some(((*p).to_owned(), vec![l.params.get_param(p)?.to_owned()])))
                .collect();
            ContentLine {
                name: l.name.clone(),
                params: params.into(),
                value: l.value.clone(),
            }
        })
        .collect()
}

fn set(lines: &mut Vec<ContentLine>, name: &str, value: String) {
    lines.retain(|l| l.name != name);
    lines.push(line(name, value));
}

fn needs_action(l: &ContentLine) -> bool {
    l.params
        .get_param("PARTSTAT")
        .is_none_or(|p| p.eq_ignore_ascii_case("NEEDS-ACTION"))
}

fn short(value: &str) -> String {
    unescape(value).chars().take(MAX_TITLE).collect()
}

fn title(event: &Event) -> String {
    event.value("SUMMARY").map_or_default(short)
}

/// The typed series of an event object, for its times.
fn typed(object: &CalendarObject) -> Option<(&IcalEvent, &[IcalEvent])> {
    match object.get_inner().get_inner() {
        CalendarInnerData::Event(master, overrides) => Some((master, overrides)),
        _ => None,
    }
}

fn times(master: &IcalEvent, cal_tz: Option<chrono_tz::Tz>) -> (Span, String, String, bool) {
    let s = span(master, cal_tz);
    let (start, end, all_day) = span_fields(&s, value_tz(&master.dtstart.0).or(cal_tz));
    (s, start, end, all_day)
}

/// What the approval card shows of an event.
struct Shown<'a> {
    title: &'a str,
    start: &'a str,
    end: &'a str,
    location: &'a str,
    repeats: bool,
    edited_occurrences: usize,
}

fn same_time(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (
                chrono::DateTime::parse_from_rfc3339(a),
                chrono::DateTime::parse_from_rfc3339(b),
            ),
            (Ok(a), Ok(b)) if a == b
        )
}

impl Shown<'_> {
    /// What was approved is what is sent.
    fn check(
        &self,
        event: &Event,
        object: &CalendarObject,
        cal_tz: Option<chrono_tz::Tz>,
    ) -> Result<(), ToolError> {
        let (master, overrides) = typed(object).ok_or(ToolError::NotFound)?;
        let (_, start, end, _) = times(master, cal_tz);
        let location = event.value("LOCATION").map_or_default(short);
        let repeats = is_recurring(master, overrides);
        check_edited(self.edited_occurrences, edited(master, overrides.len()))?;
        if title(event).trim() == self.title.trim()
            && location.trim() == self.location.trim()
            && same_time(&start, self.start.trim())
            && same_time(&end, self.end.trim())
            && repeats == self.repeats
        {
            return Ok(());
        }
        Err(invalid(format!(
            "these must be the event's: title {:?}, start {start}, end {end}, location {location:?}, repeats {repeats}",
            title(event)
        )))
    }
}

/// Each date of a series that differs from it, as the approval card shows it.
fn changed_dates(
    master: &IcalEvent,
    overrides: &[IcalEvent],
    cal_tz: Option<chrono_tz::Tz>,
) -> Vec<String> {
    let mut dates: Vec<(chrono::DateTime<Utc>, String)> = std::iter::once(master)
        .chain(overrides)
        .filter_map(|ev| {
            let id = ev.get_recurid()?;
            let shown = value_tz(&ev.dtstart.0).or(cal_tz);
            let date = fmt_value(&id.0, cal_tz, shown);
            let (s, start, end, _) = times(ev, cal_tz);
            let title = ev.summary.as_ref().map_or_default(|v| short(&v.0));
            let mut line = format!("{date}: {title}, {start} to {end}");
            if let Some(location) = raw_prop(ev, "LOCATION").filter(|l| !l.is_empty()) {
                let _ = write!(line, ", {}", short(&location));
            }
            if raw_prop(ev, "STATUS").is_some_and(|v| v.eq_ignore_ascii_case("CANCELLED")) {
                line.push_str(", cancelled");
            }
            Some((s.start, line))
        })
        .collect();
    dates.sort_unstable();
    dates.into_iter().map(|(_, line)| line).collect()
}

/// An invitation the user can answer.
struct Request {
    calendar: Parsed,
    organizer: String,
    sender: String,
    /// [`Received::from_verified`].
    verified: Option<bool>,
    sequence: u32,
    stamp: String,
    /// The event as it would be stored, unanswered.
    object: CalendarObject,
}

impl Request {
    fn read(received: &Received, me: &str) -> Option<Self> {
        let mut calendar = Parsed::read(&received.ics)?;
        if received.method != Method::Request || calendar.methods != ["REQUEST"] {
            return None;
        }
        id_arg(calendar.uid(), "uid").ok()?;
        let organizer = calendar.organizer().filter(|o| o != me)?;
        let sender = plain_address(&received.from)?;
        if !calendar.attends(me) {
            return None;
        }
        if rustical_ical::repeats_too_often(&received.ics) {
            return None;
        }
        calendar.use_known_zones()?;
        let events = calendar.events.iter().map(shared).collect();
        let object = import_event(&calendar.build(None, events)).ok()?;
        typed(&object)?;
        let master = calendar.master()?;
        Some(Self {
            sequence: master.sequence(),
            stamp: master.value("DTSTAMP").unwrap_or_default().to_owned(),
            organizer,
            sender,
            verified: received.from_verified,
            object,
            calendar,
        })
    }

    fn version(&self) -> (u32, &str) {
        (self.sequence, &self.stamp)
    }

    /// A change to single occurrences, sent without its series.
    fn occurrences_only(&self) -> bool {
        self.calendar.events.iter().all(Event::is_occurrence)
    }

    /// The dates it changes when it comes without its series, empty with it.
    fn only_dates(&self) -> Vec<String> {
        if !self.occurrences_only() {
            return Vec::new();
        }
        let dates = self.calendar.events.iter();
        let mut dates: Vec<String> = dates
            .filter_map(|e| e.value("RECURRENCE-ID"))
            .map(str::to_owned)
            .collect();
        dates.sort_unstable();
        dates
    }
}

/// What an invitation is about: event, organizer, sender and single dates.
type Topic = (String, String, String, Vec<String>);

/// An event of the user's own calendars.
struct Stored {
    cal: Calendar,
    object_id: String,
    ics: String,
    calendar: Parsed,
}

/// The user's events with the UIDs of received calendars.
#[derive(Default)]
struct Own {
    events: HashMap<String, Stored>,
    /// UIDs of objects that are not readable events: never replaced.
    taken: HashSet<String>,
}

impl Stored {
    /// Whether `sender` can change this event for `organizer`.
    fn trusts(&self, organizer: &str, sender: &str) -> bool {
        self.calendar.organizer().as_deref() == Some(organizer)
            && (sender == organizer
                || self.calendar.master().and_then(|e| e.value(SENDER)) == Some(sender))
    }

    /// The user's copy of `event`: of the series, or of one date of it.
    fn copy_of(&self, event: &Event) -> Option<&Event> {
        self.calendar.events.iter().find(|e| e.same_date(event))
    }

    /// Whether the user has a later version of what `request` is about.
    fn is_past(&self, request: &Request) -> bool {
        let series = self.calendar.series();
        if request.occurrences_only() {
            return request.calendar.events.iter().any(|e| {
                let copy = self.copy_of(e).or(series);
                copy.is_some_and(|c| c.sequence() > e.sequence())
            });
        }
        series.is_some_and(|e| e.sequence() > request.sequence)
    }

    /// Whether the user answered `request`, or a later version of it.
    fn answered(&self, request: &Request, me: &str) -> bool {
        if request.occurrences_only() {
            return request.calendar.events.iter().all(|e| {
                self.copy_of(e)
                    .is_some_and(|c| c.version() >= e.version() && !c.open_for(me))
            });
        }
        self.calendar
            .series()
            .is_some_and(|e| e.version() >= request.version() && !e.open_for(me))
    }

    fn sequence(&self) -> u32 {
        self.calendar.master().map_or(0, Event::sequence)
    }
}

enum Applied {
    Changed,
    Same,
    /// The event changed since the answer.
    Outdated,
    /// Not an attendee, or not the user's event.
    Unknown,
}

/// Sets the PARTSTAT of the attendee answering in `reply`, on the user's own event.
fn apply_reply(stored: &mut Parsed, reply: &Event, who: &str, me: &str) -> Applied {
    let occurrence = reply.value("RECURRENCE-ID");
    // What a guest said before their cancellation is void, also once they are back.
    let void = stored.master().and_then(|m| m.mark(who)).is_some_and(|l| {
        l.params.get_param(UNINVITED).is_some_and(|told| {
            l.params.get_param(BACK).is_none()
                || told.parse().is_ok_and(|told: u32| reply.sequence() <= told)
        })
    });
    if void {
        return Applied::Unknown;
    }
    let Some(event) = stored
        .events
        .iter_mut()
        .find(|e| e.value("RECURRENCE-ID") == occurrence)
    else {
        return Applied::Unknown;
    };
    if event.organizer().as_deref() != Some(me) {
        return Applied::Unknown;
    }
    let outdated = reply.sequence() < event.sequence();
    let mark = event.times_mark();
    let answer = reply
        .one("ATTENDEE")
        .and_then(|l| l.params.get_param("PARTSTAT"))
        .map(str::to_ascii_uppercase)
        .filter(|p| matches!(p.as_str(), "ACCEPTED" | "DECLINED" | "TENTATIVE"));
    let when = reply.value("DTSTAMP").unwrap_or_default();
    let latest = (Utc::now() + TimeDelta::minutes(15))
        .format("%Y%m%dT%H%M%SZ")
        .to_string();
    let valid = when.len() == latest.len() && when.ends_with('Z') && when <= latest.as_str();
    let (Some(answer), true) = (answer, valid) else {
        return Applied::Unknown;
    };
    let Some(l) = event
        .lines
        .iter_mut()
        .find(|l| l.name == "ATTENDEE" && address(l).as_deref() == Some(who))
    else {
        return Applied::Unknown;
    };
    if l.params.get_param(APPLIED).is_some_and(|last| last >= when) {
        return Applied::Same;
    }
    if outdated {
        return Applied::Outdated;
    }
    l.params.replace_param(APPLIED.into(), when.to_owned());
    l.params.replace_param(APPLIED_TIMES.into(), mark);
    l.params.replace_param("PARTSTAT".into(), answer);
    Applied::Changed
}

/// Nuntium's answer to a send.
enum Sent {
    Yes(Value),
    /// The mail may have left.
    Uncertain(String),
}

fn io_kind(e: &penates_core::Error) -> Option<ErrorKind> {
    match e {
        penates_core::Error::Io(e) => Some(e.kind()),
        _ => None,
    }
}

fn not_running(e: &penates_core::Error) -> bool {
    matches!(
        io_kind(e),
        Some(ErrorKind::NotFound | ErrorKind::ConnectionRefused | ErrorKind::PermissionDenied)
    )
}

/// Nuntium's refusals: its own words for the user, or codes of the service call.
fn refusal(message: &str) -> ToolError {
    match message {
        "busy" | "unavailable" => invalid("the mail service is busy, try again in a minute"),
        "not_allowed" => {
            invalid("the mail service does not take invitations from the calendar yet")
        }
        "internal" | "bad_arguments" | "unknown_user" => {
            ToolError::Internal(format!("nuntium: {message}").into())
        }
        _ => invalid(format!("mail: {message}")),
    }
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Tools<AP, AS> {
    async fn nuntium<A: Serialize + Sync, R: DeserializeOwned>(
        &self,
        user: i64,
        op: &str,
        arguments: &A,
    ) -> penates_core::Result<R> {
        let Some(uid) = self.penates.nuntium_uid else {
            return Err(penates_core::Error::Io(ErrorKind::NotFound.into()));
        };
        peer::call(&self.penates.socket_dir, NUNTIUM, uid, op, user, arguments).await
    }

    async fn ask<A: Serialize + Sync, R: DeserializeOwned>(
        &self,
        user: i64,
        op: &str,
        arguments: &A,
    ) -> Result<R, ToolError> {
        self.nuntium(user, op, arguments)
            .await
            .map_err(|e| match e {
                penates_core::Error::Peer(message) => refusal(&message),
                e if not_running(&e) => invalid("the mail service is not running"),
                e => e.into(),
            })
    }

    /// The address of the user's mailbox: who they are in an invitation.
    pub(super) async fn own_address(&self, user: i64) -> Result<String, ToolError> {
        let address: String = self.ask(user, "itip_address", &json!({})).await?;
        plain_address(&address).ok_or_else(|| invalid("the mail address cannot be used"))
    }

    /// The organizers among `named` that are members of the household: by their mailbox, by
    /// another address of the config, or by their address on this server.
    pub(super) async fn household_among(&self, caller: i64, named: &HashSet<&str>) -> Household {
        let mut found: HashSet<String> = named
            .iter()
            .filter(|who| self.penates.household_addresses.iter().any(|a| a == *who))
            .map(|who| (*who).to_owned())
            .collect();
        let mut members = HashMap::new();
        let origin = self.penates.public_origin.as_str();
        let paths: Vec<(&str, &str)> = named
            .iter()
            .filter(|who| !found.contains(**who))
            .filter_map(|who| Some((*who, principal_name(who, origin)?)))
            .collect();
        let mut unread: HashSet<String> = named
            .iter()
            .filter(|who| !found.contains(**who))
            .map(|who| (*who).to_owned())
            .collect();
        if unread.is_empty() {
            return Household {
                found,
                members,
                unread,
            };
        }
        let ask = async {
            let mut users = match self.penates.users().await {
                Ok(users) => users,
                Err(e) => {
                    tracing::error!(error = %e, "cannot read the household's members");
                    return;
                }
            };
            // No mailbox tells more about a path.
            let mut left = unread.len() - paths.len();
            for (who, name) in &paths {
                if let Some((_, name)) = users.iter().find(|(_, n)| n.eq_ignore_ascii_case(name)) {
                    match self.penates.auth_provider.get_principal(name).await {
                        Ok(Some(member)) => {
                            members.insert((*who).to_owned(), member);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::error!(error = %e, "cannot read a member's calendars");
                            continue;
                        }
                    }
                }
                unread.remove(*who);
            }
            if self.penates.nuntium_uid.is_none() {
                return;
            }
            let mut complete = true;
            users.sort_by_key(|(id, _)| *id != caller);
            for (user, _) in users {
                if left == 0 {
                    break;
                }
                match self
                    .nuntium::<_, String>(user, "itip_address", &json!({}))
                    .await
                {
                    Ok(address) => {
                        if let Some(address) = plain_address(&address)
                            && unread.remove(&address)
                        {
                            found.insert(address);
                            left -= 1;
                        }
                    }
                    Err(penates_core::Error::Peer(m)) if m == NO_MAILBOX || m == "unknown_user" => {
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, user, "a member's address cannot be read");
                        complete = false;
                    }
                }
            }
            if complete {
                unread.retain(|who| paths.iter().any(|(path, _)| path == who));
            }
        };
        if tokio::time::timeout(HOUSEHOLD_TIMEOUT, ask).await.is_err() {
            tracing::warn!("the household's addresses took too long");
        }
        Household {
            found,
            members,
            unread,
        }
    }

    async fn send_itip(&self, user: i64, message: &Send<'_>) -> Result<Sent, ToolError> {
        match self.nuntium(user, "send_itip", message).await {
            Ok(sent) => Ok(Sent::Yes(sent)),
            Err(penates_core::Error::Peer(m))
                if m == "timed_out" || m.ends_with("timed out") || m.contains("may have left") =>
            {
                Ok(Sent::Uncertain(
                    "no answer while sending: the mail may have left. Tell the user, and do not \
                     send it again unless they ask"
                        .into(),
                ))
            }
            Err(penates_core::Error::Peer(message)) => Err(refusal(&message)),
            Err(e) if not_running(&e) => {
                Err(invalid("the mail service is not running: nothing was sent"))
            }
            Err(e) => {
                tracing::error!(error = %e, user, "no answer from nuntium while sending");
                Ok(Sent::Uncertain(
                    "the mail service stopped answering: the mail may have left. Tell the user, \
                     and do not send it again unless they ask"
                        .into(),
                ))
            }
        }
    }

    async fn received(&self, user: i64, days: i64) -> Result<Inbox, ToolError> {
        let since = (Utc::now() - TimeDelta::days(days))
            .format("%Y-%m-%d")
            .to_string();
        self.ask(
            user,
            "list_itip",
            &json!({ "since": since, "complete": true }),
        )
        .await
    }

    /// The user's own events with one of `uids`, writable calendars only. With `organizer`,
    /// also those they organize in a shared calendar, so that answers to them count.
    async fn own_events(
        &self,
        p: &Principal,
        uids: &[&str],
        organizer: Option<&str>,
    ) -> Result<Own, ToolError> {
        let mut out = Own::default();
        if uids.is_empty() {
            return Ok(out);
        }
        let mut calendars = self.calendars(p).await?;
        // The user's own copy of an event wins.
        calendars.sort_by_key(|c| c.principal != p.id);
        for cal in calendars {
            let shared = cal.principal != p.id;
            if (shared && organizer.is_none())
                || !holds_events(&cal)
                || cal.subscription_url.is_some()
                || self.cal.is_read_only(&cal.id)
            {
                continue;
            }
            let objects = self
                .cal
                .get_objects(&cal.principal, &cal.id)
                .await
                .map_err(store_err)?;
            for (object_id, object) in objects {
                let uid = object.get_uid();
                if !uids.contains(&uid) || out.events.contains_key(uid) {
                    continue;
                }
                let calendar = Parsed::read_own(object.get_ics())
                    .filter(|_| object.get_object_type() == CalendarObjectType::Event);
                if shared && calendar.as_ref().and_then(Parsed::organizer).as_deref() != organizer {
                    continue;
                }
                let uid = uid.to_owned();
                let Some(calendar) = calendar else {
                    out.taken.insert(uid);
                    continue;
                };
                out.events.insert(
                    uid,
                    Stored {
                        cal: cal.clone(),
                        object_id,
                        ics: object.get_ics().to_owned(),
                        calendar,
                    },
                );
            }
        }
        Ok(out)
    }

    /// The object holding `uid`, trashed ones included: its id and text. The store keeps one
    /// object per UID, whatever its id (phones pick their own).
    pub(super) async fn stored_object(
        &self,
        cal: &Calendar,
        uid: &str,
    ) -> Result<Option<(String, String)>, ToolError> {
        let key = (cal.principal.clone(), cal.id.clone(), uid.to_owned());
        Ok(self
            .penates
            .db
            .read(move |c| -> penates_core::Result<_> {
                let mut found = c.prepare_cached(
                    "SELECT id, ics FROM calendarobjects
                     WHERE principal = ?1 AND cal_id = ?2 AND uid = ?3",
                )?;
                let mut rows = found.query(key)?;
                Ok(match rows.next()? {
                    Some(r) => Some((r.get(0)?, r.get(1)?)),
                    None => None,
                })
            })
            .await?)
    }

    /// The event `uid` and its object id, or its copy in the calendar's trash (`true`).
    async fn event_or_deleted(
        &self,
        cal: &Calendar,
        uid: &str,
    ) -> Result<(String, CalendarObject, bool), ToolError> {
        match self.find_event(cal, uid).await {
            Ok((id, object)) => return Ok((id, object, false)),
            Err(ToolError::NotFound) => {}
            Err(e) => return Err(e),
        }
        let (id, _) = self
            .stored_object(cal, uid)
            .await?
            .ok_or(ToolError::NotFound)?;
        let object = self
            .cal
            .get_object(&cal.principal, &cal.id, &id, true)
            .await
            .map_err(store_err)?;
        let event =
            object.get_uid() == uid && object.get_object_type() == CalendarObjectType::Event;
        event
            .then_some((id, object, true))
            .ok_or(ToolError::NotFound)
    }

    #[allow(clippy::too_many_lines)]
    pub(super) async fn invitation_send(
        &self,
        caller: &McpCaller,
        arguments: Value,
    ) -> Result<ToolOutput, ToolError> {
        self.send_seen(caller, arguments, None).await
    }

    /// With `seen`, only while the event says what [`version`] was made of.
    #[allow(clippy::too_many_lines)]
    async fn send_seen(
        &self,
        caller: &McpCaller,
        arguments: Value,
        seen: Option<&str>,
    ) -> Result<ToolOutput, ToolError> {
        let a: SendArgs = args(arguments)?;
        let uid = id_arg(&a.uid, "uid")?;
        let mut recipients: Vec<String> = Vec::with_capacity(a.recipients.len());
        for r in &a.recipients {
            let r = plain_address(r)
                .ok_or_else(|| invalid("recipients must be plain email addresses"))?;
            if !recipients.contains(&r) {
                recipients.push(r);
            }
        }
        if recipients.is_empty() || recipients.len() > MAX_RECIPIENTS {
            return Err(invalid(format!("1 to {MAX_RECIPIENTS} recipients")));
        }
        let p = self.principal(caller).await?;
        let cal = self.calendar(&p, &a.calendar_id).await?;
        let (object_id, object, deleted) = self.event_or_deleted(&cal, uid).await?;
        if seen.is_some_and(|seen| version(object.get_ics()) != seen) {
            return Err(invalid(UNSEEN));
        }
        let mut calendar = Parsed::read_own(object.get_ics())
            .ok_or_else(|| invalid("this event cannot be read"))?;
        let master = calendar.master().ok_or(ToolError::NotFound)?;
        let me = self.own_address(caller.user.id).await?;
        if calendar.organizer().as_ref() != Some(&me) {
            return Err(invalid(format!(
                "only the organizer sends invitations, and this event's is not {me}"
            )));
        }
        let cancelled = deleted || master.cancelled();
        // Guests taken off the list since they were mailed are told alone.
        let removed = recipients
            .iter()
            .all(|r| *r != me && !calendar.attends(r) && master.invited(r));
        let kind = if cancelled || removed {
            Kind::Cancellation
        } else {
            Kind::Invitation
        };
        if a.kind != kind {
            return Err(invalid(match kind {
                Kind::Cancellation if !cancelled => {
                    "these recipients were removed from the guests: kind must be cancellation"
                }
                Kind::Cancellation => {
                    "this event is cancelled or deleted: kind must be cancellation"
                }
                Kind::Invitation => {
                    "this event is still planned: delete it first, or send kind invitation"
                }
            }));
        }
        Shown {
            title: &a.title,
            start: &a.start,
            end: &a.end,
            location: &a.location,
            repeats: a.repeats,
            edited_occurrences: a.edited_occurrences,
        }
        .check(master, &object, cal.get_timezone())?;
        let description = master.value("DESCRIPTION").map_or_default(unescape);
        if description.trim() != a.description.trim() {
            return Err(invalid(format!(
                "description must be the event's, which guests receive: {description:?}"
            )));
        }
        if !removed
            && let Some(stranger) = recipients
                .iter()
                .find(|r| **r == me || !calendar.attends(r))
        {
            return Err(invalid(if master.invited(stranger) {
                format!("{stranger} was removed from the guests: send their cancellation alone")
            } else {
                format!("{stranger} is not a guest of this event")
            }));
        }
        let now = stamp();
        let index = calendar.master_index();
        if removed {
            let (ics, mailed) = removal(&calendar, index, &recipients, cancelled, &now);
            let sent = self
                .mail(caller.user.id, Method::Cancel, &ics, &recipients)
                .await?;
            for l in &mut calendar.events[index].lines {
                if l.name == INVITED && address(l).is_some_and(|a| recipients.contains(&a)) {
                    l.params.replace_param(UNINVITED.into(), mailed.to_string());
                    l.params.remove(BACK);
                    l.params.remove(FLOOR);
                }
            }
            self.keep_sent(
                caller.user.id,
                &cal,
                &object_id,
                &object,
                deleted,
                &calendar,
            )
            .await;
            return Ok(sent_output(sent, &recipients));
        }
        let floor = calendar.events[index].floor(&recipients);
        match kind {
            Kind::Invitation => {
                calendar.events.iter_mut().for_each(Event::ask_again);
                for r in &recipients {
                    calendar.events[index].invite(r, floor);
                }
            }
            Kind::Cancellation => {
                for e in &mut calendar.events {
                    let next = e.sequence().saturating_add(1).max(floor);
                    set(&mut e.lines, "SEQUENCE", next.to_string());
                }
            }
        }
        let events = calendar
            .events
            .iter()
            .map(|e| {
                let mut lines = shared(e);
                set(&mut lines, "DTSTAMP", now.clone());
                if floor > e.sequence() {
                    set(&mut lines, "SEQUENCE", floor.to_string());
                }
                if kind == Kind::Cancellation {
                    set(&mut lines, "STATUS", "CANCELLED".into());
                }
                for l in &mut lines {
                    if l.name == "ATTENDEE" && needs_action(l) && address(l).as_ref() != Some(&me) {
                        l.params.replace_param("RSVP".into(), "TRUE".into());
                    }
                }
                lines
            })
            .collect();
        let method = match kind {
            Kind::Invitation => Method::Request,
            Kind::Cancellation => Method::Cancel,
        };
        let ics = calendar.build(Some(method), events);
        let sent = self.mail(caller.user.id, method, &ics, &recipients).await?;
        self.keep_sent(
            caller.user.id,
            &cal,
            &object_id,
            &object,
            deleted,
            &calendar,
        )
        .await;
        Ok(sent_output(sent, &recipients))
    }

    /// [`Self::invitation_send`] for the pages, where the person sees the event itself.
    pub(super) async fn tell_guests(
        &self,
        caller: &McpCaller,
        cal: &Calendar,
        object: &CalendarObject,
        cancelled: bool,
        recipients: &[String],
        seen: &str,
    ) -> Result<Value, ToolError> {
        let calendar = Parsed::read_own(object.get_ics())
            .ok_or_else(|| invalid("this event cannot be read"))?;
        let event = calendar.master().ok_or(ToolError::NotFound)?;
        let (master, overrides) = typed(object).ok_or(ToolError::NotFound)?;
        let (_, start, end, _) = times(master, cal.get_timezone());
        let arguments = json!({
            "calendar_id": calendar_id(cal),
            "uid": object.get_uid(),
            "kind": if cancelled { "cancellation" } else { "invitation" },
            "title": title(event),
            "start": start,
            "end": end,
            "location": event.value("LOCATION").map_or_default(short),
            "description": event.value("DESCRIPTION").map_or_default(unescape),
            "repeats": is_recurring(master, overrides),
            "edited_occurrences": edited(master, overrides.len()),
            "recipients": recipients,
        });
        let sent = self.send_seen(caller, arguments, Some(seen)).await?;
        Ok(sent.structured.unwrap_or_default())
    }

    async fn mail(
        &self,
        user: i64,
        method: Method,
        ics: &str,
        recipients: &[String],
    ) -> Result<Sent, ToolError> {
        let message = Send {
            method,
            ics,
            recipients,
        };
        let sent = self.send_itip(user, &message).await?;
        tracing::info!(user, method = method.name(), "invitation handed to nuntium");
        Ok(sent)
    }

    /// [`Self::save_sent`] after a send, which a failure to save does not undo: the guests'
    /// calendars compare the next mail with this one.
    async fn keep_sent(
        &self,
        user: i64,
        cal: &Calendar,
        object_id: &str,
        object: &CalendarObject,
        deleted: bool,
        calendar: &Parsed,
    ) {
        if let Err(e) = self
            .save_sent(cal, object_id, object, deleted, calendar)
            .await
        {
            tracing::warn!(error = ?e, user, "sent event not updated");
        }
    }

    /// Keeps what was sent of `calendar` in the event: sequences and statuses.
    async fn save_sent(
        &self,
        cal: &Calendar,
        object_id: &str,
        object: &CalendarObject,
        deleted: bool,
        calendar: &Parsed,
    ) -> Result<(), ToolError> {
        let old = object.get_ics();
        let Some(lines) = with_answers(old, calendar).map(|l| with_sent(l, calendar)) else {
            return Ok(());
        };
        let new = generate(&lines);
        if new == generate(&parse_lines(old)) {
            return Ok(());
        }
        self.cal
            .replace_object(
                &cal.principal,
                &cal.id,
                object_id,
                import_event(&new)?,
                old,
                deleted,
            )
            .await
            .map_err(store_err)
    }

    /// Applies the answers in `received` to the user's own events, oldest first.
    async fn apply_replies(
        &self,
        received: &[Received],
        stored: &mut HashMap<String, Stored>,
        me: &str,
    ) -> Result<Vec<Value>, ToolError> {
        let mut out = Vec::new();
        let mut changed: Vec<String> = Vec::new();
        for r in received.iter().rev() {
            if r.method != Method::Reply {
                continue;
            }
            let Some(reply) = Parsed::read(&r.ics).filter(|c| c.methods == ["REPLY"]) else {
                continue;
            };
            let Some(event) = stored.get_mut(reply.uid()) else {
                continue;
            };
            for answer in &reply.events {
                let who = answer.one("ATTENDEE").and_then(address);
                let Some(who) = who.filter(|w| plain_address(&r.from).as_ref() == Some(w)) else {
                    continue;
                };
                // Anyone can write a guest's address as the sender: such an answer is
                // tried on a copy, and only named.
                let applied = if r.proven() {
                    apply_reply(&mut event.calendar, answer, &who, me)
                } else {
                    apply_reply(&mut event.calendar.clone(), answer, &who, me)
                };
                if !matches!(applied, Applied::Changed | Applied::Outdated) {
                    continue;
                }
                let done = r.proven() && matches!(applied, Applied::Changed);
                if done && !changed.iter().any(|u| u == reply.uid()) {
                    changed.push(reply.uid().to_owned());
                }
                out.push(json!({
                    "uid": reply.uid(),
                    "calendar_id": calendar_id(&event.cal),
                    "title": event.calendar.master().map(title),
                    "attendee": who,
                    "answer": answer.one("ATTENDEE").and_then(|l| l.params.get_param("PARTSTAT")).map(str::to_ascii_lowercase),
                    "applied": done,
                    "verified": r.proven(),
                }));
            }
        }
        for uid in changed {
            let Some(event) = stored.get(&uid) else {
                continue;
            };
            self.save_answers(event).await?;
        }
        Ok(out)
    }

    /// Writes the attendees' new answers into the stored event, every other line kept.
    async fn save_answers(&self, event: &Stored) -> Result<(), ToolError> {
        let Some(lines) = with_answers(&event.ics, &event.calendar) else {
            return Ok(());
        };
        let updated = import_event(&generate(&lines))?;
        self.cal
            .replace_object(
                &event.cal.principal,
                &event.cal.id,
                &event.object_id,
                updated,
                &event.ics,
                false,
            )
            .await
            // The next listing applies them.
            .or_else(|e| match e {
                rustical_store::Error::Changed => Ok(()),
                e => Err(store_err(e)),
            })
    }

    pub(super) async fn invitations_list(
        &self,
        caller: &McpCaller,
        arguments: Value,
    ) -> Result<ToolOutput, ToolError> {
        self.list_invitations(caller, arguments, false).await
    }

    /// [`Self::invitations_list`], with those answered already in `open` when `answered`.
    pub(super) async fn list_invitations(
        &self,
        caller: &McpCaller,
        arguments: Value,
        answered: bool,
    ) -> Result<ToolOutput, ToolError> {
        let a: ListArgs = args(arguments)?;
        let days = match a.since.as_deref() {
            Some(since) => (Utc::now().date_naive() - date_arg(since, "since")?)
                .num_days()
                .clamp(0, MAX_DAYS),
            None => DEFAULT_DAYS,
        };
        let p = self.principal(caller).await?;
        let me = self.own_address(caller.user.id).await?;
        let Inbox {
            invitations: received,
            complete,
        } = self.received(caller.user.id, days).await?;
        let calendars: Vec<Option<Parsed>> =
            received.iter().map(|r| Parsed::read(&r.ics)).collect();
        let uids: Vec<&str> = calendars.iter().flatten().map(Parsed::uid).collect();
        let Own {
            events: mut stored,
            taken,
        } = self.own_events(&p, &uids, Some(&me)).await?;
        let answers = self.apply_replies(&received, &mut stored, &me).await?;

        let mut unreadable = 0;
        // The latest version of each invitation, by event, organizer and sender: a forged
        // mail does not hide the real one.
        let mut open: BTreeMap<Topic, (&Received, Request)> = BTreeMap::new();
        let mut cancelled = Vec::new();
        for (r, calendar) in received.iter().zip(&calendars) {
            match r.method {
                Method::Reply => {}
                Method::Request => {
                    let Some(request) = Request::read(r, &me) else {
                        unreadable += 1;
                        continue;
                    };
                    let key = (
                        request.calendar.uid().to_owned(),
                        request.organizer.clone(),
                        request.sender.clone(),
                        request.only_dates(),
                    );
                    if open
                        .get(&key)
                        .is_none_or(|(_, o)| request.version() > o.version())
                    {
                        open.insert(key, (r, request));
                    }
                }
                Method::Cancel => {
                    let read = calendar
                        .as_ref()
                        .filter(|c| c.methods == ["CANCEL"])
                        .and_then(|c| Some((c, c.organizer()?, plain_address(&r.from)?)));
                    let Some((c, organizer, sender)) = read else {
                        unreadable += 1;
                        continue;
                    };
                    if let Some(s) = stored.get(c.uid())
                        && let Some(entry) = cancelled_entry(c, &organizer, &sender, s, &me)
                    {
                        cancelled.push(entry);
                    }
                }
            }
        }
        let mut listed: Vec<(chrono::DateTime<Utc>, Value)> = open
            .iter()
            .filter(|(_, (_, request))| !cancelled_since(&received, request))
            .filter_map(|((uid, ..), (r, request))| {
                // A shared calendar's event is for answers only, as `invitation_respond`
                // looks in the user's own.
                let known = stored.get(uid).filter(|s| s.cal.principal == p.id);
                open_entry(r, request, known, taken.contains(uid), &me, answered)
            })
            .collect();
        listed.sort_by_key(|(start, _)| *start);
        let open: Vec<Value> = listed.into_iter().map(|(_, v)| v).collect();
        let mut out = json!({
            "open": open,
            "answers": answers,
            "cancelled": cancelled,
            "unreadable": unreadable,
            "complete": complete,
        });
        if !complete {
            out["note"] = INCOMPLETE.into();
        }
        Ok(ToolOutput::json(out))
    }

    /// The user's copy of an invitation, refused when the mail may not change it.
    async fn replaced(
        &self,
        p: &Principal,
        request: &Request,
    ) -> Result<Option<Stored>, ToolError> {
        let uid = request.calendar.uid();
        let mut own = self.own_events(p, &[uid], None).await?;
        let stored = own.events.remove(uid);
        if own.taken.contains(uid) {
            return Err(invalid("the calendar has something else with the same id"));
        }
        if let Some(s) = &stored {
            if s.calendar.organizer().as_ref() != Some(&request.organizer) {
                return Err(invalid("another event of the user has the same id"));
            }
            if !s.trusts(&request.organizer, &request.sender) {
                return Err(invalid(format!(
                    "this change was mailed by {}, not by the event's organizer",
                    request.sender
                )));
            }
            if s.is_past(request) {
                return Err(invalid(
                    "this invitation is outdated: the calendar has a later version",
                ));
            }
        }
        Ok(stored)
    }

    /// The object id for a new invitation, and whether it takes back a trashed copy of it:
    /// the store keeps one object per UID, trash included. Refused when the trash has
    /// something else under that UID.
    async fn new_object_id(
        &self,
        cal: &Calendar,
        request: &Request,
    ) -> Result<(String, bool), ToolError> {
        let uid = request.calendar.uid();
        let own_id = penates_core::b64url(&penates_core::sha256(uid));
        let trashed = self.stored_object(cal, uid).await?;
        if let Some((id, ics)) = trashed {
            if request.occurrences_only() {
                return Err(invalid(
                    "the series is in the trash: the user has to restore it first",
                ));
            }
            let copy = Parsed::read_own(&ics).and_then(|c| c.organizer());
            if copy.as_ref() != Some(&request.organizer) {
                return Err(invalid("the trash has something else with the same id"));
            }
            return Ok((id, true));
        }
        Ok((own_id, false))
    }

    /// Stores the answered event over a fresh read: sending takes a while, and the user
    /// may have edited it from a phone meanwhile.
    async fn store_answer(
        &self,
        p: &Principal,
        cal: &Calendar,
        request: &Request,
        me: &str,
        answer: Answer,
    ) -> Result<(), ToolError> {
        let stored = self.replaced(p, request).await?;
        let object = import_event(&answered(request, stored.as_ref(), me, answer))?;
        if let Some(s) = &stored {
            return self
                .cal
                .replace_object(
                    &s.cal.principal,
                    &s.cal.id,
                    &s.object_id,
                    object,
                    &s.ics,
                    false,
                )
                .await
                .map_err(store_err);
        }
        let (object_id, overwrite) = self.new_object_id(cal, request).await?;
        self.cal
            .put_object(&cal.principal, &cal.id, &object_id, object, overwrite)
            .await
            .map_err(store_err)
    }

    #[allow(clippy::too_many_lines)]
    pub(super) async fn invitation_respond(
        &self,
        caller: &McpCaller,
        arguments: Value,
    ) -> Result<ToolOutput, ToolError> {
        let a: RespondArgs = args(arguments)?;
        let id = id_arg(&a.id, "id")?;
        let p = self.principal(caller).await?;
        let cal = self.writable_calendar(&p, &a.calendar_id).await?;
        if cal.principal != p.id {
            return Err(invalid("choose one of the user's own calendars"));
        }
        let user = caller.user.id;
        let me = self.own_address(user).await?;
        let Inbox {
            invitations: received,
            complete,
        } = self.received(user, MAX_DAYS).await?;
        let mail = received.iter().find(|r| r.id == id).ok_or_else(|| {
            if complete {
                ToolError::NotFound
            } else {
                invalid("this invitation was not read, because not every mail could be: tell the user to answer it from their mail")
            }
        })?;
        let request = Request::read(mail, &me)
            .ok_or_else(|| invalid("this is not an invitation to the user"))?;
        let uid = request.calendar.uid();
        let later = received
            .iter()
            .filter(|r| r.id != id)
            .filter_map(|r| Request::read(r, &me))
            .any(|o| {
                o.calendar.uid() == uid
                    && o.organizer == request.organizer
                    && o.sender == request.sender
                    && o.only_dates() == request.only_dates()
                    && o.version() > request.version()
            });
        if later {
            return Err(invalid(
                "this invitation is outdated: answer the later one of invitations_list",
            ));
        }
        if cancelled_since(&received, &request) {
            return Err(invalid("the organizer cancelled this event"));
        }
        let stored = self.replaced(&p, &request).await?;
        let cal = stored.as_ref().map_or(&cal, |s| &s.cal);
        if stored.is_none() {
            self.new_object_id(cal, &request).await?;
        }
        let master = request.calendar.master().ok_or(ToolError::NotFound)?;
        // Floating times and dates are shown as `invitations_list` does.
        let shown_tz = stored.as_ref().and_then(|s| s.cal.get_timezone());
        Shown {
            title: &a.title,
            start: &a.start,
            end: &a.end,
            location: &a.location,
            repeats: a.repeats,
            edited_occurrences: a.edited_occurrences,
        }
        .check(master, &request.object, shown_tz)?;
        let (first, overrides) = typed(&request.object).ok_or(ToolError::NotFound)?;
        let dates = changed_dates(first, overrides, shown_tz);
        if a.changed_dates != dates {
            return Err(invalid(format!(
                "changed_dates must be the invitation's: {}",
                json!(dates)
            )));
        }
        if plain_address(&a.sent_by).as_ref() != Some(&request.sender) {
            return Err(invalid(format!(
                "sent_by must be the invitation's: {}",
                request.sender
            )));
        }
        if plain_address(&a.organizer).as_ref() != Some(&request.organizer) {
            return Err(invalid(format!(
                "organizer must be the invitation's: {}",
                request.organizer
            )));
        }

        import_event(&answered(&request, stored.as_ref(), &me, a.answer))?;
        let reply = reply(&request, &me, a.answer);
        let message = Send {
            method: Method::Reply,
            ics: &reply,
            recipients: std::slice::from_ref(&request.organizer),
        };
        // Sent first: after a refusal the invitation is still open.
        let sent = self.send_itip(user, &message).await?;
        let mut done = self.store_answer(&p, cal, &request, &me, a.answer).await;
        if done.is_err() {
            // A phone may have saved the event at that very moment.
            done = self.store_answer(&p, cal, &request, &me, a.answer).await;
        }
        if let Err(e) = done {
            tracing::error!(error = ?e, user, "invitation answered but not stored");
            return Ok(ToolOutput::json(json!({
                "sent": if matches!(sent, Sent::Yes(_)) { json!(true) } else { json!("unknown") },
                "stored": false,
                "note": "the answer was mailed but the event could not be saved. Tell the user, and do not answer again",
            })));
        }
        tracing::info!(user, calendar = %calendar_id(cal), "invitation answered over MCP");
        let mut out = json!({
            "answer": a.answer.partstat().to_ascii_lowercase(),
            "uid": uid,
            "calendar_id": calendar_id(cal),
            "organizer": request.organizer,
        });
        match sent {
            Sent::Yes(_) => out["sent"] = json!(true),
            Sent::Uncertain(note) => {
                out["sent"] = json!("unknown");
                out["note"] = json!(note);
            }
        }
        Ok(ToolOutput::json(out))
    }
}

/// Whether the sender of `request` cancelled it since: the series, or all its dates.
fn cancelled_since(received: &[Received], request: &Request) -> bool {
    let cancels: Vec<Parsed> = received
        .iter()
        .filter(|r| {
            r.method == Method::Cancel && plain_address(&r.from).as_ref() == Some(&request.sender)
        })
        .filter_map(|r| Parsed::read(&r.ics))
        .filter(|c| {
            c.methods == ["CANCEL"]
                && c.uid() == request.calendar.uid()
                && c.organizer().as_ref() == Some(&request.organizer)
        })
        .collect();
    let ended = |e: &Event| {
        cancels
            .iter()
            .flat_map(|c| &c.events)
            .any(|c| (!c.is_occurrence() || c.same_date(e)) && c.sequence() >= e.sequence())
    };
    if request.occurrences_only() {
        request.calendar.events.iter().all(ended)
    } else {
        request.calendar.master().is_some_and(ended)
    }
}

/// A cancellation of an event the user has, `None` when it changes nothing.
fn cancelled_entry(
    cancel: &Parsed,
    organizer: &str,
    sender: &str,
    stored: &Stored,
    me: &str,
) -> Option<Value> {
    let sequence = cancel.master().map_or(0, Event::sequence);
    let applies = organizer != me
        && stored.trusts(organizer, sender)
        && stored.sequence() <= sequence
        && !stored.calendar.master().is_some_and(Event::cancelled);
    let occurrences: Vec<&str> = if cancel.events.iter().any(|e| !e.is_occurrence()) {
        Vec::new()
    } else {
        cancel
            .events
            .iter()
            .filter_map(|e| e.value("RECURRENCE-ID"))
            .collect()
    };
    applies.then(|| {
        json!({
            "uid": cancel.uid(),
            "calendar_id": calendar_id(&stored.cal),
            "title": stored.calendar.master().map(title),
            "organizer": organizer,
            "only_dates": occurrences,
        })
    })
}

/// An invitation for the list with its start, `None` once over, or answered unless those are
/// asked for.
fn open_entry(
    received: &Received,
    request: &Request,
    known: Option<&Stored>,
    taken: bool,
    me: &str,
    answered: bool,
) -> Option<(chrono::DateTime<Utc>, Value)> {
    let foreign = taken || known.is_some_and(|s| !s.trusts(&request.organizer, &request.sender));
    if !answered && known.is_some_and(|s| !foreign && s.answered(request, me)) {
        return None;
    }
    let (master, overrides) = typed(&request.object)?;
    let event = request.calendar.master()?;
    let recurring = is_recurring(master, overrides);
    let (s, start, end, all_day) = times(master, known.and_then(|s| s.cal.get_timezone()));
    if s.end < Utc::now() && !recurring {
        return None;
    }
    let organizer_name = event
        .one("ORGANIZER")
        .and_then(|l| l.params.get_param("CN"))
        .map(short);
    Some((
        s.start,
        json!({
            "id": received.id,
            "received": received.date,
            "title": title(event),
            "start": start,
            "end": end,
            "all_day": all_day,
            "repeats": recurring,
            "location": event.value("LOCATION").map_or_default(short),
            "organizer": request.organizer,
            "organizer_name": organizer_name,
            "sent_by": request.sender,
            "guests": event.all("ATTENDEE").count(),
            "changes_event_in": known.filter(|_| !foreign).map(|s| calendar_id(&s.cal)),
            "edited_occurrences": edited(master, overrides.len()),
            "only_dates": request.only_dates(),
            "changed_dates": changed_dates(master, overrides, known.and_then(|s| s.cal.get_timezone())),
            "verified": received.proven(),
            "answerable": !foreign,
        }),
    ))
}

/// The lines of `ics` with the attendees' answers of `calendar`, `None` when they are not
/// the same attendees.
fn with_answers(ics: &str, calendar: &Parsed) -> Option<Vec<ContentLine>> {
    let mut new = calendar
        .events
        .iter()
        .flat_map(|e| e.lines.iter().filter(|l| l.name == "ATTENDEE"));
    let mut lines = parse_lines(ics);
    let mut depth = 0usize;
    for l in &mut lines {
        match l.name.to_ascii_uppercase().as_str() {
            "BEGIN" => depth += 1,
            "END" => depth = depth.saturating_sub(1),
            "ATTENDEE" if depth == 2 => {
                l.params = new.next().filter(|n| n.value == l.value)?.params.clone();
            }
            _ => {}
        }
    }
    new.next().is_none().then_some(lines)
}

fn sent_output(sent: Sent, recipients: &[String]) -> ToolOutput {
    ToolOutput::json(match sent {
        Sent::Yes(mail) => json!({
            "sent": true,
            "recipients": recipients,
            "saved_to_sent": mail["saved_to_sent"],
        }),
        Sent::Uncertain(note) => json!({"sent": "unknown", "note": note}),
    })
}

/// The cancellation for guests no longer on the list: of the series, naming them only, and
/// without what was written since they left.
fn removal(
    calendar: &Parsed,
    index: usize,
    recipients: &[String],
    cancelled: bool,
    now: &str,
) -> (String, u32) {
    let event = &calendar.events[index];
    let mut lines = shared(event);
    lines.retain(|l| {
        !matches!(
            l.name.as_str(),
            "ATTENDEE" | "DESCRIPTION" | "LOCATION" | "GEO" | "URL"
        )
    });
    lines.extend(
        recipients
            .iter()
            .map(|r| line("ATTENDEE", format!("mailto:{r}"))),
    );
    set(&mut lines, "DTSTAMP", now.to_owned());
    set(&mut lines, "STATUS", "CANCELLED".into());
    let mailed = event
        .sequence()
        .saturating_add(u32::from(cancelled))
        .max(event.floor(recipients));
    set(&mut lines, "SEQUENCE", mailed.to_string());
    (calendar.build(Some(Method::Cancel), vec![lines]), mailed)
}

/// `lines` with the SEQUENCE and the mailed addresses of each event of `calendar`, which
/// has the same ones.
fn with_sent(lines: Vec<ContentLine>, calendar: &Parsed) -> Vec<ContentLine> {
    let mut events = calendar.events.iter();
    let mut out = Vec::with_capacity(lines.len() + calendar.events.len());
    let mut depth = 0usize;
    let mut inside = false;
    for l in lines {
        let name = l.name.to_ascii_uppercase();
        if name == "END" {
            inside &= depth != 2;
            depth = depth.saturating_sub(1);
        }
        if inside && depth == 2 && (name == "SEQUENCE" || name == INVITED) {
            continue;
        }
        let begins = name == "BEGIN";
        let event = begins && depth == 1 && l.value.trim().eq_ignore_ascii_case("VEVENT");
        depth += usize::from(begins);
        out.push(l);
        if event {
            inside = true;
            if let Some(e) = events.next() {
                out.extend(e.one("SEQUENCE").cloned());
                out.extend(e.all(INVITED).cloned());
            }
        }
    }
    out
}

/// The event to store: the invitation's own fields, the user's answer, and what the user
/// added to their copy (alarms, private fields, changed dates of an unchanged series).
fn answered(request: &Request, stored: Option<&Stored>, me: &str, answer: Answer) -> String {
    let copies: &[Event] = stored.map_or(&[], |s| &s.calendar.events);
    // An update from the organizer does not end the calendar service's.
    let kept = stored.and_then(|s| s.calendar.master()?.one(SENDER));
    let sender = kept.map_or(request.sender.as_str(), |l| l.value.as_str());
    // Only a proven mail from the same address takes the mark off.
    let marked = kept.is_some_and(|l| l.params.get_param(UNVERIFIED).is_some());
    let unproven = request.verified == Some(false)
        || (marked && (sender != request.sender || request.verified.is_none()));
    let mut events: Vec<Vec<ContentLine>> = Vec::with_capacity(request.calendar.events.len());
    for e in &request.calendar.events {
        let mut lines = shared(e);
        for l in &mut lines {
            if l.name == "ATTENDEE" && address(l).as_deref() == Some(me) {
                l.params
                    .replace_param("PARTSTAT".into(), answer.partstat().into());
                l.params.remove("RSVP");
            }
        }
        if answer == Answer::Declined {
            lines.push(line("TRANSP", "TRANSPARENT".into()));
        }
        let mut from = line(SENDER, sender.to_owned());
        if unproven {
            from.params.replace_param(UNVERIFIED.into(), "1".into());
        }
        lines.push(from);
        if let Some(copy) = copies
            .iter()
            .find(|c| c.value("RECURRENCE-ID") == e.value("RECURRENCE-ID"))
            // A date that changes for the first time keeps what the user added to the series.
            .or_else(|| stored?.calendar.series())
        {
            lines.extend(
                copy.lines
                    .iter()
                    .filter(|l| {
                        !SHARED.contains(&l.name.as_str())
                            && !matches!(l.name.as_str(), "TRANSP" | SENDER)
                    })
                    .cloned(),
            );
            lines.extend(copy.alarms.iter().cloned());
        }
        events.push(lines);
    }
    let same_series = |c: &Parsed, name: &str| {
        c.master().and_then(|e| e.value(name))
            == request.calendar.master().and_then(|e| e.value(name))
    };
    if request.occurrences_only() {
        for copy in copies {
            if !request.calendar.events.iter().any(|e| e.same_date(copy)) {
                let mut lines = copy.lines.clone();
                lines.extend(copy.alarms.iter().cloned());
                events.push(lines);
            }
        }
    } else if let Some(s) = stored
        && (s.calendar.series().is_none()
            || (same_series(&s.calendar, "DTSTART") && same_series(&s.calendar, "RRULE")))
    {
        for copy in copies.iter().filter(|c| c.is_occurrence()) {
            let id = copy.value("RECURRENCE-ID");
            if !request
                .calendar
                .events
                .iter()
                .any(|e| e.value("RECURRENCE-ID") == id)
            {
                let mut lines = copy.lines.clone();
                lines.extend(copy.alarms.iter().cloned());
                events.push(lines);
            }
        }
    }
    let mut calendar = Parsed {
        zones: request.calendar.zones.clone(),
        ..Parsed::default()
    };
    if let Some(s) = stored {
        calendar.zones.extend(s.calendar.zones.iter().cloned());
    }
    calendar.build(None, events)
}

/// The REPLY to the organizer: the event's identity and the user's line only.
fn reply(request: &Request, me: &str, answer: Answer) -> String {
    let now = stamp();
    let events = request
        .calendar
        .events
        .iter()
        .filter(|e| request.occurrences_only() || !e.is_occurrence())
        .map(|e| {
            let mut lines: Vec<ContentLine> = shared(e)
                .into_iter()
                .filter(|l| {
                    matches!(
                        l.name.as_str(),
                        "UID"
                            | "RECURRENCE-ID"
                            | "DTSTART"
                            | "DTEND"
                            | "DURATION"
                            | "SUMMARY"
                            | "SEQUENCE"
                            | "ORGANIZER"
                    )
                })
                .collect();
            lines.push(line("DTSTAMP", now.clone()));
            let mut own = line("ATTENDEE", format!("mailto:{me}"));
            own.params
                .replace_param("PARTSTAT".into(), answer.partstat().into());
            lines.push(own);
            lines
        })
        .collect();
    request.calendar.build(Some(Method::Reply), events)
}
