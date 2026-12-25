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

#[cfg(test)]
mod tests {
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
