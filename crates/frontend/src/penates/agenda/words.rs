//! Dates, repeats and reminders in words.

use std::fmt::Write as _;

use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike};
use penates_ui::Lang;
use rustical_penates::agenda::{Date, Every, Repeat};

use super::super::t;

const DAYS: [(&str, &str); 7] = [
    ("Monday", "lundi"),
    ("Tuesday", "mardi"),
    ("Wednesday", "mercredi"),
    ("Thursday", "jeudi"),
    ("Friday", "vendredi"),
    ("Saturday", "samedi"),
    ("Sunday", "dimanche"),
];
const MONTHS: [(&str, &str); 12] = [
    ("January", "janvier"),
    ("February", "février"),
    ("March", "mars"),
    ("April", "avril"),
    ("May", "mai"),
    ("June", "juin"),
    ("July", "juillet"),
    ("August", "août"),
    ("September", "septembre"),
    ("October", "octobre"),
    ("November", "novembre"),
    ("December", "décembre"),
];

fn cut(word: &str, letters: usize) -> &str {
    word.char_indices()
        .nth(letters)
        .map_or(word, |(i, _)| &word[..i])
}

/// The name of a day, 0 for Monday.
pub const fn weekday(l: Lang, day: usize) -> &'static str {
    let (en, fr) = DAYS[day % 7];
    t(l, en, fr)
}

/// "Mon" or "lun".
pub fn weekday_short(l: Lang, day: usize) -> &'static str {
    cut(weekday(l, day), 3)
}

pub fn of(day: NaiveDate) -> usize {
    day.weekday().num_days_from_monday() as usize
}

pub fn month(l: Lang, day: NaiveDate) -> &'static str {
    let (en, fr) = MONTHS[day.month0() as usize];
    t(l, en, fr)
}

/// "Dec".
pub fn month_short(l: Lang, day: NaiveDate) -> &'static str {
    match l {
        Lang::En => cut(month(l, day), 3),
        Lang::Fr => super::super::MONTHS[day.month0() as usize],
    }
}

/// "December 2026".
pub fn month_year(l: Lang, day: NaiveDate) -> String {
    let mut name = format!("{} {}", month(l, day), day.year());
    if l == Lang::Fr {
        name = capital(&name);
    }
    name
}

/// The first letter in upper case, for the start of a line in French.
pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

pub fn number(l: Lang, day: NaiveDate) -> String {
    match (l, day.day()) {
        (Lang::Fr, 1) => "1er".to_owned(),
        (_, n) => n.to_string(),
    }
}

fn year(day: NaiveDate, today: NaiveDate) -> String {
    if day.year() == today.year() {
        String::new()
    } else {
        format!(" {}", day.year())
    }
}

/// "Tuesday 29 December", with the year when it is another one.
pub fn long(l: Lang, day: NaiveDate, today: NaiveDate) -> String {
    format!(
        "{} {} {}{}",
        weekday(l, of(day)),
        number(l, day),
        month(l, day),
        year(day, today)
    )
}

/// "29 Dec".
pub fn day_month(l: Lang, day: NaiveDate) -> String {
    format!("{} {}", number(l, day), month_short(l, day))
}

/// "29 December 2026".
fn full(l: Lang, day: NaiveDate) -> String {
    format!("{} {} {}", number(l, day), month(l, day), day.year())
}

pub fn time(at: NaiveDateTime) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

/// When an event is, in one line.
pub fn when(l: Lang, d: &Date, today: NaiveDate) -> String {
    span(l, d.start, d.end, d.days, today)
}

pub fn span(
    l: Lang,
    start: NaiveDateTime,
    end: NaiveDateTime,
    days: Option<(NaiveDate, NaiveDate)>,
    today: NaiveDate,
) -> String {
    let to = t(l, "to", "à");
    let text = match days {
        Some((first, last)) if first == last => long(l, first, today),
        Some((first, last)) => format!(
            "{}{} {} {}",
            t(l, "", "du "),
            long(l, first, today),
            t(l, "to", "au"),
            long(l, last, today)
        ),
        None if start == end => format!("{}, {}", long(l, start.date(), today), time(start)),
        None if start.date() == end.date() => format!(
            "{}, {} {to} {}",
            long(l, start.date(), today),
            time(start),
            time(end)
        ),
        None => format!(
            "{}, {} {to} {}, {}",
            long(l, start.date(), today),
            time(start),
            long(l, end.date(), today),
            time(end)
        ),
    };
    capital(&text)
}

/// "10:00 to 11:30", or the day it ends when that is another one.
pub fn hours(l: Lang, d: &Date) -> String {
    let to = t(l, "to", "à");
    if d.start.date() == d.end.date() {
        format!("{} {to} {}", time(d.start), time(d.end))
    } else {
        format!(
            "{} {to} {} {}",
            time(d.start),
            time(d.end),
            weekday_short(l, of(d.end.date()))
        )
    }
}

fn joined(l: Lang, words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{}{}{last}", first.join(", "), t(l, " and ", " et ")),
    }
}

/// How a series repeats. `day` is the date shown.
pub fn repeat(l: Lang, r: &Repeat, day: NaiveDate) -> String {
    let n = r.interval;
    let every = |one: &str, many: &str| {
        if n > 1 {
            many.replace('#', &n.to_string())
        } else {
            one.to_owned()
        }
    };
    let fr = l == Lang::Fr;
    let mut out = match r.every {
        Every::Day if fr => every("Tous les jours", "Tous les # jours"),
        Every::Day => every("Every day", "Every # days"),
        Every::Week if n == 1 && r.weekdays == [0, 1, 2, 3, 4] => {
            t(l, "Every weekday", "Du lundi au vendredi").to_owned()
        }
        Every::Week => {
            let days: Vec<String> = if r.weekdays.is_empty() {
                vec![of(day)]
            } else {
                r.weekdays.iter().map(|d| usize::from(*d)).collect()
            }
            .into_iter()
            .map(|d| format!("{}{}", t(l, "", "le "), weekday(l, d)))
            .collect();
            let days = joined(l, &days);
            if fr {
                format!(
                    "{}, {days}",
                    every("Toutes les semaines", "Toutes les # semaines")
                )
            } else {
                format!("{} on {days}", every("Every week", "Every # weeks"))
            }
        }
        Every::Month => {
            let which = match r.nth {
                None if fr => format!("le {}", number(l, day)),
                None => format!("day {}", day.day()),
                Some(nth) => {
                    let (en, french) = match nth {
                        1 => ("first", "premier"),
                        2 => ("second", "deuxième"),
                        3 => ("third", "troisième"),
                        4 => ("fourth", "quatrième"),
                        5 => ("fifth", "cinquième"),
                        _ => ("last", "dernier"),
                    };
                    format!(
                        "{}{} {}",
                        t(l, "the ", "le "),
                        t(l, en, french),
                        weekday(l, of(day))
                    )
                }
            };
            if fr {
                format!("{}, {which}", every("Tous les mois", "Tous les # mois"))
            } else {
                format!("{} on {which}", every("Every month", "Every # months"))
            }
        }
        Every::Year if fr => format!(
            "{}, le {} {}",
            every("Tous les ans", "Tous les # ans"),
            number(l, day),
            month(l, day)
        ),
        Every::Year => format!(
            "{} on {} {}",
            every("Every year", "Every # years"),
            day.day(),
            month(l, day)
        ),
        Every::Other => t(
            l,
            "Repeats, set in another app",
            "Se répète, réglé dans une autre application",
        )
        .to_owned(),
    };
    if r.every != Every::Other {
        if let Some(until) = r.until {
            let _ = write!(out, ", {} {}", t(l, "until", "jusqu'au"), full(l, until));
        } else if let Some(count) = r.count {
            let _ = write!(out, ", {count} {}", t(l, "times", "fois"));
        }
    }
    out
}

/// A reminder `minutes` before the start, midnight for a whole day.
pub fn reminder(l: Lang, minutes: i64, all_day: bool) -> String {
    if all_day {
        let at = NaiveDate::default().and_time(NaiveTime::MIN) - TimeDelta::minutes(minutes);
        let days = (NaiveDate::default() - at.date()).num_days();
        let hour = time(at);
        return match days {
            ..=0 => format!("{} {hour}", t(l, "That day at", "Le jour même à")),
            1 => format!("{} {hour}", t(l, "The day before at", "La veille à")),
            7 => format!(
                "{} {hour}",
                t(l, "One week before at", "Une semaine avant à")
            ),
            n => format!("{n} {} {hour}", t(l, "days before at", "jours avant à")),
        };
    }
    let one = |n: i64, unit: (&str, &str), units: (&str, &str)| {
        let (en, fr) = if n == 1 { unit } else { units };
        format!("{n} {} {}", t(l, en, fr), t(l, "before", "avant"))
    };
    match minutes {
        0 => t(l, "At the start", "Au début").to_owned(),
        ..0 => format!(
            "{} min {}",
            -minutes,
            t(l, "after the start", "après le début")
        ),
        m if m % 10080 == 0 => one(m / 10080, ("week", "semaine"), ("weeks", "semaines")),
        m if m % 1440 == 0 => one(m / 1440, ("day", "jour"), ("days", "jours")),
        m if m % 60 == 0 => one(m / 60, ("hour", "heure"), ("hours", "heures")),
        m => one(m, ("minute", "minute"), ("minutes", "minutes")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, d).unwrap()
    }

    #[test]
    fn repeats_in_words() {
        let day = on(12, 29);
        let r = |every, interval, weekdays: &[u8], nth| Repeat {
            every,
            interval,
            weekdays: weekdays.to_vec(),
            nth,
            ..Repeat::default()
        };
        for (rule, en, fr) in [
            (r(Every::Day, 1, &[], None), "Every day", "Tous les jours"),
            (
                r(Every::Week, 2, &[0, 2], None),
                "Every 2 weeks on Monday and Wednesday",
                "Toutes les 2 semaines, le lundi et le mercredi",
            ),
            (
                r(Every::Week, 1, &[0, 1, 2, 3, 4], None),
                "Every weekday",
                "Du lundi au vendredi",
            ),
            (
                r(Every::Month, 1, &[], Some(-1)),
                "Every month on the last Tuesday",
                "Tous les mois, le dernier mardi",
            ),
            (
                r(Every::Year, 1, &[], None),
                "Every year on 29 December",
                "Tous les ans, le 29 décembre",
            ),
        ] {
            assert_eq!(repeat(Lang::En, &rule, day), en);
            assert_eq!(repeat(Lang::Fr, &rule, day), fr);
        }
        let mut until = r(Every::Month, 1, &[], None);
        until.until = Some(on(12, 31));
        assert_eq!(
            repeat(Lang::En, &until, day),
            "Every month on day 29, until 31 December 2026"
        );
    }

    #[test]
    fn reminders_in_words() {
        for (minutes, all_day, en, fr) in [
            (0, false, "At the start", "Au début"),
            (90, false, "90 minutes before", "90 minutes avant"),
            (120, false, "2 hours before", "2 heures avant"),
            (10080, false, "1 week before", "1 semaine avant"),
            (-540, true, "That day at 09:00", "Le jour même à 09:00"),
            (900, true, "The day before at 09:00", "La veille à 09:00"),
            (1440, true, "The day before at 00:00", "La veille à 00:00"),
        ] {
            assert_eq!(reminder(Lang::En, minutes, all_day), en);
            assert_eq!(reminder(Lang::Fr, minutes, all_day), fr);
        }
    }

    #[test]
    fn dates_in_words() {
        let at = |h| on(12, 29).and_hms_opt(h, 30, 0).unwrap();
        let today = on(1, 1);
        assert_eq!(
            span(Lang::Fr, at(8), at(9), None, today),
            "Mardi 29 décembre, 08:30 à 09:30"
        );
        assert_eq!(
            span(
                Lang::En,
                at(8),
                at(9),
                Some((on(12, 29), on(12, 30))),
                today
            ),
            "Tuesday 29 December to Wednesday 30 December"
        );
        assert_eq!(long(Lang::Fr, on(5, 1), today), "vendredi 1er mai");
    }
}
