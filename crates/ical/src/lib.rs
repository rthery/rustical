#![warn(clippy::all, clippy::pedantic, clippy::nursery)]
#![allow(clippy::missing_errors_doc, clippy::missing_panics_doc)]
mod timestamp;
use caldata::parser::ParserError;
pub use timestamp::*;

mod calendar_object;
pub use calendar_object::*;

mod address_object;
pub use address_object::AddressObject;

pub type Error = ParserError;

/// Whether a rule repeats every second or minute: expanding one from an old start keeps a
/// core busy for minutes.
#[must_use]
pub fn repeats_too_often(ics: &str) -> bool {
    let unfolded = ics
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "")
        .to_ascii_uppercase();
    unfolded.lines().any(|l| {
        (l.starts_with("RRULE") || l.starts_with("EXRULE"))
            && (l.contains("SECONDLY") || l.contains("MINUTELY"))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn rules_below_an_hour_are_found() {
        for rule in [
            "RRULE:FREQ=SECONDLY",
            "x\r\nrrule;X=1:INTERVAL=2;FREQ=MIN\r\n UTELY",
        ] {
            assert!(super::repeats_too_often(rule), "{rule}");
        }
        for rule in ["RRULE:FREQ=HOURLY", "SUMMARY:RRULE SECONDLY"] {
            assert!(!super::repeats_too_often(rule), "{rule}");
        }
    }
}
