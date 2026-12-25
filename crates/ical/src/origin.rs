use crate::CalendarObject;
use caldata::component::GetContentLines;
use caldata::parser::ContentLine;
use caldata::{CalendarInnerData, IcalEvent};
use chrono::{DateTime, Utc};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

/// On a stored invitation: the address that mailed it.
pub const SENDER: &str = "X-PENATES-SENDER";
/// On an event a client saved over: an organizer it named before.
pub const FORMER_ORGANIZER: &str = "X-PENATES-ORGANIZER";
/// Former organizers kept by name. Past it, one line that names nobody: still not a member.
const MAX_FORMER: usize = 8;
const NOBODY: &str = "unknown";

impl CalendarObject {
    /// This object, saved by a client over `old`, with who `old` was from. `None` when it
    /// already says so.
    #[must_use]
    pub fn keeping_origin(&self, old: &Self) -> Option<Self> {
        let CalendarInnerData::Event(old_master, old_dates) = old.get_inner().get_inner() else {
            return None;
        };
        let mut inner = self.get_inner().clone();
        let CalendarInnerData::Event(master, dates) = &mut inner.inner else {
            return None;
        };
        let mut changed = keep(master, old_master);
        if !dates.is_empty() {
            let old_dates: HashMap<_, _> = old_dates.iter().map(|e| (date(e), e)).collect();
            for event in dates {
                if let Some(old) = old_dates.get(&date(event)) {
                    changed |= keep(event, old);
                }
            }
        }
        changed.then(|| inner.into())
    }
}

/// As an instant: a client may write it in another time zone.
fn date(event: &IcalEvent) -> Option<DateTime<Utc>> {
    event.get_recurid().map(|r| r.0.utc())
}

fn organizers(event: &IcalEvent) -> Vec<Cow<'_, ContentLine>> {
    let mut lines = event.get_named_content_line("ORGANIZER");
    lines.extend(event.get_named_content_line(FORMER_ORGANIZER));
    lines
}

fn keep(event: &mut IcalEvent, old: &IcalEvent) -> bool {
    let mut changed = false;
    let sender = old.get_named_content_line(SENDER);
    if !sender.is_empty() && sender != event.get_named_content_line(SENDER) {
        event.other_properties.retain(|l| l.name != SENDER);
        event
            .other_properties
            .extend(sender.into_iter().map(Cow::into_owned));
        changed = true;
    }
    let mut said: HashSet<String> = organizers(event)
        .iter()
        .map(|l| l.value.trim().to_ascii_lowercase())
        .collect();
    let mut lost: Vec<String> = organizers(old)
        .iter()
        .map(|l| l.value.trim())
        .filter(|who| !who.is_empty() && said.insert(who.to_ascii_lowercase()))
        .map(str::to_owned)
        .collect();
    if lost.len() > MAX_FORMER {
        lost.clear();
        lost.push(NOBODY.to_owned());
    }
    changed |= !lost.is_empty();
    event
        .other_properties
        .extend(lost.into_iter().map(|value| ContentLine {
            name: FORMER_ORGANIZER.to_owned(),
            params: Vec::new().into(),
            value,
        }));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use caldata::parser::ParserOptions;
    use std::fmt::Write;

    fn event(lines: &str) -> CalendarObject {
        CalendarObject::import(
            &format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:test\r\n{}END:VCALENDAR\r\n",
                part(lines)
            ),
            None,
        )
        .unwrap()
    }

    fn part(lines: &str) -> String {
        format!(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTAMP:20260101T080000Z\r\nDTSTART:20350701T100000Z\r\n{lines}END:VEVENT\r\n"
        )
    }

    #[test]
    fn an_edit_keeps_who_the_event_was_from() {
        let eve = event("ORGANIZER:mailto:eve@example.net\r\n");
        assert!(eve.keeping_origin(&eve).is_none());
        let same = event("ORGANIZER;CN=Eve:MAILTO:Eve@example.net\r\n");
        assert!(same.keeping_origin(&eve).is_none());

        let ann = event("ORGANIZER:/caldav/principal/ann/\r\n");
        let kept = ann.keeping_origin(&eve).unwrap();
        assert!(
            kept.get_ics()
                .contains("X-PENATES-ORGANIZER:mailto:eve@example.net")
        );
        // The next edit drops the line: it comes back, once.
        let again = ann.keeping_origin(&kept).unwrap();
        assert_eq!(again.get_ics().matches("eve@example.net").count(), 1);
        assert!(again.keeping_origin(&kept).is_none());

        let mailed = event("X-PENATES-SENDER;X-PENATES-UNVERIFIED=1:eve@example.net\r\n");
        for sent in ["", "X-PENATES-SENDER:ann@example.org\r\n"] {
            let kept = event(sent).keeping_origin(&mailed).unwrap();
            assert!(
                kept.get_ics()
                    .contains("X-PENATES-SENDER;X-PENATES-UNVERIFIED=1:eve@example.net")
            );
            assert!(!kept.get_ics().contains("ann@"));
        }
        // An event that says nothing gains nothing.
        assert!(ann.keeping_origin(&event("")).is_none());
    }

    #[test]
    fn a_changed_date_keeps_its_own_origin() {
        let series = |by: &str| {
            event(&format!(
                "RRULE:FREQ=DAILY;COUNT=3\r\nEND:VEVENT\r\n{}",
                part(&format!("RECURRENCE-ID:20350702T100000Z\r\n{by}"))
                    .strip_suffix("END:VEVENT\r\n")
                    .unwrap()
            ))
        };
        let kept = series("")
            .keeping_origin(&series("ORGANIZER:mailto:eve@example.net\r\n"))
            .unwrap();
        let CalendarInnerData::Event(master, dates) = kept.get_inner().get_inner() else {
            panic!("an event");
        };
        assert_eq!(organizers(master).len(), 0);
        assert_eq!(organizers(&dates[0])[0].value, "mailto:eve@example.net");
    }

    #[test]
    fn a_changed_date_is_found_in_another_time_zone() {
        let series = |zone: &str, utc: &str, by: &str| {
            let one = |date: u32, more: &str| {
                format!(
                    "BEGIN:VEVENT\r\nUID:a\r\nDTSTAMP:20260101T080000Z\r\nDTSTART{zone}:2035070{date}T{utc}\r\n{more}END:VEVENT\r\n"
                )
            };
            CalendarObject::import(
                &format!(
                    "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:test\r\n{}{}END:VCALENDAR\r\n",
                    one(1, "RRULE:FREQ=DAILY;COUNT=3\r\n"),
                    one(2, &format!("RECURRENCE-ID{zone}:20350702T{utc}\r\n{by}"))
                ),
                Some(ParserOptions { rfc7809: true }),
            )
            .unwrap()
        };
        let paris = series(
            ";TZID=Europe/Paris",
            "120000",
            "ORGANIZER:mailto:eve@example.net\r\n",
        );
        let kept = series("", "100000Z", "").keeping_origin(&paris).unwrap();
        assert_eq!(kept.get_ics().matches("eve@example.net").count(), 1);
        assert!(series("", "110000Z", "").keeping_origin(&paris).is_none());
    }

    #[test]
    fn many_former_organizers_are_one_line() {
        let mut lines = String::new();
        for i in 0..50_000 {
            write!(lines, "X-PENATES-ORGANIZER:mailto:{i}@example.org\r\n").unwrap();
        }
        let kept = event("").keeping_origin(&event(&lines)).unwrap();
        assert_eq!(kept.get_ics().matches("X-PENATES-ORGANIZER").count(), 1);
        assert!(kept.get_ics().contains("X-PENATES-ORGANIZER:unknown"));
    }
}
