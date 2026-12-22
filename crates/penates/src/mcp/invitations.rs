//! Invitations by mail through Nuntium, which holds the user's mailbox: `invitation_send`
//! (PEN-161), `invitations_list` and `invitation_respond` (PEN-162). Nothing is sent
//! outside these tools: a `CalDAV` write never leaves the house. Received calendars are
//! untrusted, and so is the sender of the mail that carried them.

use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;

use penates_core::peer;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::{
    AddressbookStore, AuthenticationProvider, Calendar, CalendarInnerData, CalendarObject,
    CalendarObjectType, CalendarReadStore, CalendarWriteStore, ContentLine, ContentLineParser,
    Deserialize, IcalEvent, MAX_TITLE, McpCaller, PRODID, Principal, Span, TimeDelta, ToolError,
    ToolOutput, Tools, Utc, Value, args, calendar_id, date_arg, generate, holds_events, id_arg,
    import_event, invalid, is_recurring, json, line, parse_lines, span, span_fields, stamp,
    store_err, unescape, value_tz,
};

const NUNTIUM: &str = "nuntium";
pub(super) const MAX_RECIPIENTS: usize = 50;
const DEFAULT_DAYS: i64 = 30;
/// How far back an answered invitation may have been received.
const MAX_DAYS: i64 = 180;
const MAX_LINES: usize = 5000;
const MAX_EVENTS: usize = 50;
/// On the user's own copy: the DTSTAMP of the last answer applied to an attendee.
const APPLIED: &str = "X-PENATES-REPLY";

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
}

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
    organizer: String,
}

/// One VEVENT: its own lines, and its alarms whole.
#[derive(Debug, Default)]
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

    fn cancelled(&self) -> bool {
        self.value("STATUS")
            .is_some_and(|s| s.eq_ignore_ascii_case("CANCELLED"))
    }
}

/// An iCalendar object taken apart.
#[derive(Debug, Default)]
struct Parsed {
    methods: Vec<String>,
    /// VTIMEZONE blocks by TZID.
    zones: Vec<(String, Vec<ContentLine>)>,
    events: Vec<Event>,
}

impl Parsed {
    /// `None` for anything that is not one well-formed calendar of one event's VEVENTs.
    fn read(ics: &str) -> Option<Self> {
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
            if count >= MAX_LINES {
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
                    zone.1.push(l.clone());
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
        let one_event = out.events.iter().all(|e| e.value("UID") == Some(&uid));
        let done = calendars == 1 && open.is_empty();
        (done && one_event && out.events.len() <= MAX_EVENTS).then_some(out)
    }

    /// The series' VEVENT, or the first when only occurrences are given.
    fn master(&self) -> Option<&Event> {
        self.events
            .iter()
            .find(|e| !e.is_occurrence())
            .or_else(|| self.events.first())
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
            if let Some((_, zone)) = self.zones.iter().find(|(id, _)| id == name) {
                out.extend(zone.iter().cloned());
            } else if let Some(ics) = vtimezones_rs::VTIMEZONES.get(name) {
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
fn address(l: &ContentLine) -> Option<String> {
    let value = l.value.trim();
    let scheme = value.get(..7)?;
    if !scheme.eq_ignore_ascii_case("mailto:") {
        return None;
    }
    plain_address(&value[7..])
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

/// The shared fields of an event, without vendor parameters.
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

/// Whether the approval card showed this event: what was approved is what is sent.
fn check_shown(
    event: &Event,
    start: &str,
    shown_title: &str,
    shown_start: &str,
) -> Result<(), ToolError> {
    let same_start = start == shown_start.trim()
        || matches!(
            (
                chrono::DateTime::parse_from_rfc3339(start),
                chrono::DateTime::parse_from_rfc3339(shown_start.trim()),
            ),
            (Ok(a), Ok(b)) if a == b
        );
    if title(event).trim() != shown_title.trim() || !same_start {
        return Err(invalid(format!(
            "title and start must be the event's: {:?}, {start}",
            title(event)
        )));
    }
    Ok(())
}

/// An invitation the user can answer.
struct Request {
    calendar: Parsed,
    organizer: String,
    sequence: u32,
    stamp: String,
    /// The event as it would be stored, unanswered.
    object: CalendarObject,
}

impl Request {
    fn read(received: &Received, me: &str) -> Option<Self> {
        let calendar = Parsed::read(&received.ics)?;
        if received.method != Method::Request || calendar.methods != ["REQUEST"] {
            return None;
        }
        id_arg(calendar.uid(), "uid").ok()?;
        let organizer = calendar.organizer().filter(|o| o != me)?;
        if !calendar.attends(me) {
            return None;
        }
        let events = calendar.events.iter().map(shared).collect();
        let object = import_event(&calendar.build(None, events)).ok()?;
        typed(&object)?;
        let master = calendar.master()?;
        Some(Self {
            sequence: master.sequence(),
            stamp: master.value("DTSTAMP").unwrap_or_default().to_owned(),
            organizer,
            object,
            calendar,
        })
    }

    /// A change to single occurrences, sent without its series.
    fn occurrences_only(&self) -> bool {
        self.calendar.events.iter().all(Event::is_occurrence)
    }
}

/// An event of the user's own calendars.
struct Stored {
    cal: Calendar,
    object_id: String,
    calendar: Parsed,
}

impl Stored {
    fn partstat_open(&self, me: &str) -> bool {
        self.calendar.master().is_none_or(|e| {
            e.all("ATTENDEE")
                .filter(|l| address(l).as_deref() == Some(me))
                .all(needs_action)
        })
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
    let answer = reply
        .one("ATTENDEE")
        .and_then(|l| l.params.get_param("PARTSTAT"))
        .map(str::to_ascii_uppercase)
        .filter(|p| matches!(p.as_str(), "ACCEPTED" | "DECLINED" | "TENTATIVE"));
    let when = reply.value("DTSTAMP").unwrap_or_default();
    let latest = (Utc::now() + TimeDelta::days(1))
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
    async fn own_address(&self, user: i64) -> Result<String, ToolError> {
        let address: String = self.ask(user, "itip_address", &json!({})).await?;
        plain_address(&address).ok_or_else(|| invalid("the mail address cannot be used"))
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

    async fn received(&self, user: i64, days: i64) -> Result<Vec<Received>, ToolError> {
        let since = (Utc::now() - TimeDelta::days(days))
            .format("%Y-%m-%d")
            .to_string();
        self.ask(user, "list_itip", &json!({ "since": since }))
            .await
    }

    /// The user's own events with one of `uids`, writable calendars only.
    async fn own_events(
        &self,
        p: &Principal,
        uids: &[&str],
    ) -> Result<HashMap<String, Stored>, ToolError> {
        let mut out: HashMap<String, Stored> = HashMap::with_capacity(uids.len());
        if uids.is_empty() {
            return Ok(out);
        }
        for cal in self.calendars(p).await? {
            if cal.principal != p.id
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
                if object.get_object_type() != CalendarObjectType::Event
                    || !uids.contains(&uid)
                    || out.contains_key(uid)
                {
                    continue;
                }
                let Some(calendar) = Parsed::read(object.get_ics()) else {
                    tracing::warn!(calendar = %calendar_id(&cal), "stored event cannot be read");
                    continue;
                };
                let uid = uid.to_owned();
                out.insert(
                    uid,
                    Stored {
                        cal: cal.clone(),
                        object_id,
                        calendar,
                    },
                );
            }
        }
        Ok(out)
    }

    /// The event `uid`, or its copy in the calendar's trash (`true`).
    async fn event_or_deleted(
        &self,
        cal: &Calendar,
        uid: &str,
    ) -> Result<(CalendarObject, bool), ToolError> {
        match self.find_event(cal, uid).await {
            Ok((_, object)) => return Ok((object, false)),
            Err(ToolError::NotFound) => {}
            Err(e) => return Err(e),
        }
        let object = self
            .cal
            .get_object(&cal.principal, &cal.id, uid, true)
            .await
            .map_err(store_err)?;
        let event =
            object.get_uid() == uid && object.get_object_type() == CalendarObjectType::Event;
        event.then_some((object, true)).ok_or(ToolError::NotFound)
    }

    pub(super) async fn invitation_send(
        &self,
        caller: &McpCaller,
        arguments: Value,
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
        let (object, deleted) = self.event_or_deleted(&cal, uid).await?;
        let (typed_master, _) = typed(&object).ok_or(ToolError::NotFound)?;
        let calendar =
            Parsed::read(object.get_ics()).ok_or_else(|| invalid("this event cannot be read"))?;
        let master = calendar.master().ok_or(ToolError::NotFound)?;
        let me = self.own_address(caller.user.id).await?;
        if calendar.organizer().as_ref() != Some(&me) {
            return Err(invalid(format!(
                "only the organizer sends invitations, and this event's is not {me}"
            )));
        }
        let kind = if deleted || master.cancelled() {
            Kind::Cancellation
        } else {
            Kind::Invitation
        };
        if a.kind != kind {
            return Err(invalid(match kind {
                Kind::Cancellation => {
                    "this event is cancelled or deleted: kind must be cancellation"
                }
                Kind::Invitation => {
                    "this event is still planned: delete it first, or send kind invitation"
                }
            }));
        }
        let (_, start, _, _) = times(typed_master, cal.get_timezone());
        check_shown(master, &start, &a.title, &a.start)?;
        if let Some(stranger) = recipients
            .iter()
            .find(|r| **r == me || !calendar.attends(r))
        {
            return Err(invalid(format!("{stranger} is not a guest of this event")));
        }
        let now = stamp();
        let events = calendar
            .events
            .iter()
            .map(|e| {
                let mut lines = shared(e);
                set(&mut lines, "DTSTAMP", now.clone());
                if kind == Kind::Cancellation {
                    set(&mut lines, "STATUS", "CANCELLED".into());
                    let next = e.sequence().saturating_add(1);
                    set(&mut lines, "SEQUENCE", next.to_string());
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
        let message = Send {
            method,
            ics: &ics,
            recipients: &recipients,
        };
        let sent = self.send_itip(caller.user.id, &message).await?;
        tracing::info!(
            user = caller.user.id,
            method = method.name(),
            "invitation handed to nuntium"
        );
        Ok(ToolOutput::json(match sent {
            Sent::Yes(mail) => json!({
                "sent": true,
                "recipients": recipients,
                "saved_to_sent": mail["saved_to_sent"],
            }),
            Sent::Uncertain(note) => json!({"sent": "unknown", "note": note}),
        }))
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
                // Weak, since a sender can be forged, but an honest reply always passes.
                let who = answer.one("ATTENDEE").and_then(address);
                let Some(who) = who.filter(|w| plain_address(&r.from).as_ref() == Some(w)) else {
                    continue;
                };
                let applied = apply_reply(&mut event.calendar, answer, &who, me);
                if !matches!(applied, Applied::Changed | Applied::Outdated) {
                    continue;
                }
                if matches!(applied, Applied::Changed) && !changed.iter().any(|u| u == reply.uid())
                {
                    changed.push(reply.uid().to_owned());
                }
                out.push(json!({
                    "uid": reply.uid(),
                    "calendar_id": calendar_id(&event.cal),
                    "title": event.calendar.master().map(title),
                    "attendee": who,
                    "answer": answer.one("ATTENDEE").and_then(|l| l.params.get_param("PARTSTAT")).map(str::to_ascii_lowercase),
                    "applied": matches!(applied, Applied::Changed),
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
        let object = self
            .cal
            .get_object(&event.cal.principal, &event.cal.id, &event.object_id, false)
            .await
            .map_err(store_err)?;
        let Some(lines) = with_answers(object.get_ics(), &event.calendar) else {
            return Ok(());
        };
        let updated = import_event(&generate(&lines))?;
        self.cal
            .put_object(
                &event.cal.principal,
                &event.cal.id,
                &event.object_id,
                updated,
                true,
            )
            .await
            .map_err(store_err)
    }

    pub(super) async fn invitations_list(
        &self,
        caller: &McpCaller,
        arguments: Value,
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
        let received = self.received(caller.user.id, days).await?;
        let calendars: Vec<Option<Parsed>> =
            received.iter().map(|r| Parsed::read(&r.ics)).collect();
        let uids: Vec<&str> = calendars.iter().flatten().map(Parsed::uid).collect();
        let mut stored = self.own_events(&p, &uids).await?;
        let answers = self.apply_replies(&received, &mut stored, &me).await?;

        let mut unreadable = 0;
        // The latest version of each invitation, with what cancels it.
        let mut open: BTreeMap<(String, String), (&Received, Request)> = BTreeMap::new();
        let mut cancelled = Vec::new();
        let mut cancels: HashMap<(&str, String), u32> = HashMap::new();
        for (r, calendar) in received.iter().zip(&calendars) {
            match r.method {
                Method::Reply => {}
                Method::Request => {
                    let Some(request) = Request::read(r, &me) else {
                        unreadable += 1;
                        continue;
                    };
                    let key = (request.calendar.uid().to_owned(), request.organizer.clone());
                    let version = (request.sequence, request.stamp.as_str());
                    if open
                        .get(&key)
                        .is_none_or(|(_, o)| version > (o.sequence, o.stamp.as_str()))
                    {
                        open.insert(key, (r, request));
                    }
                }
                Method::Cancel => {
                    let Some(c) = calendar.as_ref().filter(|c| c.methods == ["CANCEL"]) else {
                        unreadable += 1;
                        continue;
                    };
                    let organizer = c.organizer();
                    let whole = c.events.iter().any(|e| !e.is_occurrence());
                    let Some(organizer) =
                        organizer.filter(|o| whole && plain_address(&r.from).as_ref() == Some(o))
                    else {
                        continue;
                    };
                    let sequence = c.master().map_or(0, Event::sequence);
                    if let Some(s) = stored.get(c.uid()).filter(|s| {
                        s.calendar.organizer().as_ref() == Some(&organizer)
                            && organizer != me
                            && s.sequence() <= sequence
                            && !s.calendar.master().is_some_and(Event::cancelled)
                    }) {
                        cancelled.push(json!({
                            "uid": c.uid(),
                            "calendar_id": calendar_id(&s.cal),
                            "title": s.calendar.master().map(title),
                            "organizer": organizer,
                        }));
                    }
                    let latest = cancels.entry((c.uid(), organizer)).or_default();
                    *latest = sequence.max(*latest);
                }
            }
        }
        let mut listed: Vec<(chrono::DateTime<Utc>, Value)> = open
            .iter()
            .filter(|((uid, by), (_, request))| {
                cancels
                    .get(&(uid.as_str(), by.clone()))
                    .is_none_or(|sequence| *sequence < request.sequence)
            })
            .filter_map(|((uid, _), (r, request))| open_entry(r, request, stored.get(uid), &me))
            .collect();
        listed.sort_by_key(|(start, _)| *start);
        let open: Vec<Value> = listed.into_iter().map(|(_, v)| v).collect();
        Ok(ToolOutput::json(json!({
            "open": open,
            "answers": answers,
            "cancelled": cancelled,
            "unreadable": unreadable,
        })))
    }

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
        let received = self.received(user, MAX_DAYS).await?;
        let received = received
            .iter()
            .find(|r| r.id == id)
            .ok_or(ToolError::NotFound)?;
        let request = Request::read(received, &me)
            .ok_or_else(|| invalid("this is not an invitation to the user"))?;
        if request.occurrences_only() {
            return Err(invalid(
                "changes to single occurrences cannot be answered here",
            ));
        }
        let uid = request.calendar.uid();
        let stored = self.own_events(&p, &[uid]).await?.remove(uid);
        if let Some(s) = &stored {
            if s.calendar.organizer().as_ref() != Some(&request.organizer) {
                return Err(invalid("another event of the user has the same id"));
            }
            if s.sequence() > request.sequence {
                return Err(invalid(
                    "this invitation is outdated: the calendar has a later version",
                ));
            }
        }
        let cal = stored.as_ref().map_or(&cal, |s| &s.cal);
        let master = request.calendar.master().ok_or(ToolError::NotFound)?;
        let (typed_master, _) = typed(&request.object).ok_or(ToolError::NotFound)?;
        // Floating times and dates are shown as `invitations_list` does.
        let shown_tz = stored.as_ref().and_then(|s| s.cal.get_timezone());
        let (_, start, _, _) = times(typed_master, shown_tz);
        check_shown(master, &start, &a.title, &a.start)?;
        if plain_address(&a.organizer).as_ref() != Some(&request.organizer) {
            return Err(invalid(format!(
                "organizer must be the invitation's: {}",
                request.organizer
            )));
        }

        let object = import_event(&answered(&request, stored.as_ref(), &me, a.answer))?;
        let reply = reply(&request, &me, a.answer);
        let message = Send {
            method: Method::Reply,
            ics: &reply,
            recipients: std::slice::from_ref(&request.organizer),
        };
        // Sent first: after a refusal the invitation is still open.
        let sent = self.send_itip(user, &message).await?;
        let object_id = stored.as_ref().map_or_else(
            || {
                let plain = uid.len() <= 128
                    && uid
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_@.".contains(&b))
                    && !uid.starts_with('.');
                if plain {
                    uid.to_owned()
                } else {
                    uuid::Uuid::new_v4().to_string()
                }
            },
            |s| s.object_id.clone(),
        );
        self.cal
            .put_object(&cal.principal, &cal.id, &object_id, object, true)
            .await
            .map_err(store_err)?;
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

/// An invitation for the list with its start, `None` once answered or over.
fn open_entry(
    received: &Received,
    request: &Request,
    known: Option<&Stored>,
    me: &str,
) -> Option<(chrono::DateTime<Utc>, Value)> {
    let foreign =
        known.is_some_and(|s| s.calendar.organizer().as_ref() != Some(&request.organizer));
    if known.is_some_and(|s| !foreign && s.sequence() >= request.sequence && !s.partstat_open(me)) {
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
            "recurring": recurring,
            "location": event.value("LOCATION").map(short),
            "organizer": request.organizer,
            "organizer_name": organizer_name,
            "sent_by": received.from,
            "guests": event.all("ATTENDEE").count(),
            "changes_event_in": known.filter(|_| !foreign).map(|s| calendar_id(&s.cal)),
            "answerable": !foreign && !request.occurrences_only(),
        }),
    ))
}

/// The lines of `ics` with the attendees' answers of `calendar`, `None` when they changed
/// from another device meanwhile: the next listing applies them.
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

/// The event to store: the invitation's own fields, the user's answer and their alarms.
fn answered(request: &Request, stored: Option<&Stored>, me: &str, answer: Answer) -> String {
    let events = request
        .calendar
        .events
        .iter()
        .map(|e| {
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
            let alarms = stored
                .and_then(|s| {
                    s.calendar
                        .events
                        .iter()
                        .find(|o| o.value("RECURRENCE-ID") == e.value("RECURRENCE-ID"))
                })
                .map(|o| o.alarms.clone());
            lines.extend(alarms.into_iter().flatten());
            lines
        })
        .collect();
    request.calendar.build(None, events)
}

/// The REPLY to the organizer: the event's identity and the user's line only.
fn reply(request: &Request, me: &str, answer: Answer) -> String {
    let now = stamp();
    let events = request
        .calendar
        .events
        .iter()
        .filter(|e| !e.is_occurrence())
        .map(|e| {
            let mut lines: Vec<ContentLine> = shared(e)
                .into_iter()
                .filter(|l| {
                    matches!(
                        l.name.as_str(),
                        "UID"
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
