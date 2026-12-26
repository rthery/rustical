#![warn(clippy::all, clippy::pedantic, clippy::nursery)]
#![allow(clippy::missing_errors_doc, clippy::missing_panics_doc)]
mod timestamp;
use caldata::parser::ParserError;
pub use timestamp::*;

mod calendar_object;
pub use calendar_object::*;

mod origin;
pub use origin::{FORMER_ORGANIZER, SENDER};

mod address_object;
pub use address_object::AddressObject;

pub type Error = ParserError;

/// Whether a rule repeats more than once an hour on average over a day: expanding one from
/// an old start keeps a core busy for minutes.
#[must_use]
pub fn repeats_too_often(ics: &str) -> bool {
    let unfolded = ics
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "")
        .to_ascii_uppercase();
    unfolded
        .lines()
        .filter(|l| l.starts_with("RRULE") || l.starts_with("EXRULE"))
        .any(|l| {
            if l.contains("SECONDLY") || l.contains("MINUTELY") {
                return true;
            }
            let values = |part: &str| {
                l.split([';', ':'])
                    .filter_map(|p| p.trim().strip_prefix(part))
                    .map(|v| v.split(',').count())
                    .max()
                    .unwrap_or(1)
            };
            let hours = if l.contains("HOURLY") {
                24
            } else {
                values("BYHOUR=")
            };
            hours * values("BYMINUTE=") * values("BYSECOND=") > 24
        })
}

/// Whether a length or a date is so far off that reading or adding it would panic.
#[must_use]
pub fn is_out_of_range(ics: &str) -> bool {
    /// A century, in seconds.
    const MAX: i64 = 36_525 * 86_400;
    // A folded line may cut a number.
    let unfolded = ics
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let names = [
        "DTSTART",
        "DTEND",
        "DUE",
        "DURATION",
        "TRIGGER",
        "RDATE",
        "EXDATE",
        "RECURRENCE-ID",
        "RRULE",
        "EXRULE",
        "FREEBUSY",
        "REFRESH-INTERVAL",
    ];
    let is_long = |part: &str| {
        let Some(rest) = part
            .trim_start_matches(['+', '-'])
            .strip_prefix(['P', 'p'])
            .filter(|r| r.starts_with(|c: char| c.is_ascii_digit() || c == 'T' || c == 't'))
        else {
            // A year with a sign may have more than four digits.
            return part.starts_with(['+', '-'])
                && part[1..].bytes().take_while(u8::is_ascii_digit).count() > 8;
        };
        let (mut total, mut number) = (0_i64, 0_i64);
        for c in rest.bytes() {
            if c.is_ascii_digit() {
                number = number
                    .saturating_mul(10)
                    .saturating_add(i64::from(c - b'0'));
                continue;
            }
            let unit = match c.to_ascii_uppercase() {
                b'W' => 604_800,
                b'D' => 86_400,
                b'H' => 3600,
                b'M' => 60,
                _ => 1,
            };
            total = total.saturating_add(number.saturating_mul(unit));
            number = 0;
        }
        total.saturating_add(number) > MAX
    };
    unfolded
        .lines()
        .filter(|l| {
            let name = l.split([':', ';']).next().unwrap_or_default();
            names.iter().any(|n| name.eq_ignore_ascii_case(n))
        })
        .any(|l| {
            l.split([':', ';', ',', '/', '='])
                .skip(1)
                .any(|p| is_long(p.trim()))
        })
}

#[cfg(test)]
mod tests {
    #[test]
    fn far_lengths_and_dates_are_found() {
        for line in [
            "DURATION:PT99999999999999999S",
            "DURATION:P99999999999999999999D",
            "TRIGGER;RELATED=END:-P999999999W",
            "RDATE;VALUE=PERIOD:20261201T080000Z/PT99999999999999999S",
            "duration:PT9999\r\n 9999999999S",
            "DTSTART:+2621421231T230000Z",
        ] {
            assert!(super::is_out_of_range(line), "{line}");
        }
        for line in [
            "DURATION:P1W",
            "TRIGGER:-P0DT0H30M0S",
            "TRIGGER;VALUE=DATE-TIME:19760401T005545Z",
            "SUMMARY:P99999999999999999999D",
            "RRULE:FREQ=MONTHLY;BYDAY=-1TU",
            "DTSTART;TZID=Etc/GMT+12:20261201T080000",
            "DURATION:é",
        ] {
            assert!(!super::is_out_of_range(line), "{line}");
        }
    }

    #[test]
    fn rules_below_an_hour_are_found() {
        for rule in [
            "RRULE:FREQ=SECONDLY",
            "RRULE:FREQ=DAILY;BYHOUR=1,2,3,4,5;BYMINUTE=0,10,20,30,40",
            "RRULE:FREQ=HOURLY;BYMINUTE=0,30",
            "x\r\nrrule;X=1:INTERVAL=2;FREQ=MIN\r\n UTELY",
        ] {
            assert!(super::repeats_too_often(rule), "{rule}");
        }
        for rule in [
            "RRULE:FREQ=HOURLY",
            "RRULE:FREQ=DAILY;BYHOUR=8,20;BYMINUTE=30",
            "SUMMARY:RRULE SECONDLY",
        ] {
            assert!(!super::repeats_too_often(rule), "{rule}");
        }
    }
}
