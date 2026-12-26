use super::*;
use chrono_tz::Europe::Paris;

/// A weekly lesson as Google Calendar writes it, across the end of summer time, with a
/// removed date and one that was moved.
const GOOGLE: &str = "BEGIN:VCALENDAR\r
PRODID:-//Google Inc//Google Calendar 70.9054//EN\r
VERSION:2.0\r
CALSCALE:GREGORIAN\r
BEGIN:VTIMEZONE\r
TZID:Europe/Paris\r
X-LIC-LOCATION:Europe/Paris\r
BEGIN:DAYLIGHT\r
TZOFFSETFROM:+0100\r
TZOFFSETTO:+0200\r
TZNAME:CEST\r
DTSTART:19700329T020000\r
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r
END:DAYLIGHT\r
BEGIN:STANDARD\r
TZOFFSETFROM:+0200\r
TZOFFSETTO:+0100\r
TZNAME:CET\r
DTSTART:19701025T030000\r
RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r
END:STANDARD\r
END:VTIMEZONE\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Paris:20261006T170000\r
DTEND;TZID=Europe/Paris:20261006T174500\r
RRULE:FREQ=WEEKLY;WKST=MO;UNTIL=20261124T225959Z;BYDAY=TU\r
EXDATE;TZID=Europe/Paris:20261020T170000\r
DTSTAMP:20260901T080000Z\r
UID:lesson@google.com\r
SEQUENCE:3\r
STATUS:CONFIRMED\r
SUMMARY:Piano\r
X-GOOGLE-CONFERENCE:https://meet.example/abc\r
BEGIN:VALARM\r
ACTION:DISPLAY\r
DESCRIPTION:This is an event reminder\r
TRIGGER:-P0DT0H30M0S\r
END:VALARM\r
END:VEVENT\r
BEGIN:VEVENT\r
DTSTART;TZID=Europe/Paris:20261104T180000\r
DTEND;TZID=Europe/Paris:20261104T184500\r
DTSTAMP:20260901T080000Z\r
UID:lesson@google.com\r
RECURRENCE-ID;TZID=Europe/Paris:20261103T170000\r
SEQUENCE:4\r
SUMMARY:Piano\\, room 2\r
END:VEVENT\r
END:VCALENDAR\r
";

/// A daily pill as Apple Calendar writes it, with a count.
const APPLE: &str = "BEGIN:VCALENDAR\r
VERSION:2.0\r
PRODID:-//Apple Inc.//macOS 26.2//EN\r
CALSCALE:GREGORIAN\r
BEGIN:VEVENT\r
CREATED:20261201T090000Z\r
UID:6F1C2E9A-0001\r
RRULE:FREQ=DAILY;COUNT=10\r
DTEND;TZID=Europe/Paris:20261201T083000\r
TRANSP:TRANSPARENT\r
X-APPLE-TRAVEL-ADVISORY-BEHAVIOR:AUTOMATIC\r
SUMMARY:Pill\r
LAST-MODIFIED:20261201T090000Z\r
DTSTAMP:20261201T090000Z\r
DTSTART;TZID=Europe/Paris:20261201T080000\r
LOCATION:Kitchen\r
X-APPLE-STRUCTURED-LOCATION;VALUE=URI;X-APPLE-RADIUS=70;X-TITLE=Kitchen:geo:48.1,2.1\r
SEQUENCE:0\r
EXDATE;TZID=Europe/Paris:20261203T080000,20261204T080000\r
BEGIN:VALARM\r
X-WR-ALARMUID:AAAA\r
UID:AAAA\r
TRIGGER:-PT15M\r
ATTACH;VALUE=URI:Chord\r
ACTION:AUDIO\r
END:VALARM\r
BEGIN:VALARM\r
ACTION:NONE\r
TRIGGER;VALUE=DATE-TIME:19760401T005545Z\r
END:VALARM\r
END:VEVENT\r
END:VCALENDAR\r
";

/// A yearly day off as `DAVx5` stores it, all day.
const DAVX5: &str = "BEGIN:VCALENDAR\r
VERSION:2.0\r
PRODID:DAVx5/4.5.1-ose ical4j/3.2.19 (com.android.calendar)\r
BEGIN:VEVENT\r
DTSTAMP:20260101T000000Z\r
UID:c1d2\r
SUMMARY:Bin day\r
DTSTART;VALUE=DATE:20261215\r
DTEND;VALUE=DATE:20261216\r
RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU\r
EXDATE;VALUE=DATE:20270112\r
CLASS:PRIVATE\r
BEGIN:VALARM\r
TRIGGER:PT9H\r
ACTION:DISPLAY\r
DESCRIPTION:Bin day\r
END:VALARM\r
END:VEVENT\r
END:VCALENDAR\r
";

fn series(ics: &str) -> Series {
    Series::read(ics, Paris).unwrap()
}

/// Every date to `days` after the start, as a phone would show them: start, end and title.
fn dates(ics: &str, days: i64) -> Vec<String> {
    let object = import_event(ics).unwrap();
    let CalendarInnerData::Event(master, overrides) = object.get_inner().get_inner() else {
        panic!("not an event");
    };
    let start = At::typed(&master.dtstart.0).utc(Paris);
    let mut out: Vec<_> = master
        .expand_recurrence(
            None,
            Some(start + TimeDelta::days(days)),
            200,
            overrides.clone(),
        )
        .iter()
        .map(|e| {
            let s = super::super::span(e, Some(Paris));
            let local =
                |t: DateTime<Utc>| t.with_timezone(&Paris).format("%m-%d %H:%M").to_string();
            let title = e.summary.as_ref().map_or_default(|s| s.0.clone());
            format!("{} {} {title}", local(s.start), local(s.end))
        })
        .collect();
    out.sort();
    out
}

fn on(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn at(day: NaiveDate, h: u32, m: u32) -> DateTime<Utc> {
    place(day.and_hms_opt(h, m, 0).unwrap(), Paris)
}

fn slot(day: NaiveDate, h: u32, m: u32) -> At {
    At::from_utc(at(day, h, m), Form::Zone(Paris), Paris)
}

fn titled(title: &str) -> Change {
    Change {
        title: Some(title.into()),
        ..Change::default()
    }
}

fn moved(day: NaiveDate, from: (u32, u32), to: (u32, u32)) -> Change {
    Change {
        when: Some(When::Timed(at(day, from.0, from.1), at(day, to.0, to.1))),
        ..Change::default()
    }
}

/// Everything the pages do not know of is still there.
fn keeps(before: &str, after: &str, gone: &[&str]) {
    let changing = [
        "DTSTART",
        "DTEND",
        "RRULE",
        "EXDATE",
        "RECURRENCE-ID",
        "DTSTAMP",
        "LAST-MODIFIED",
        "SEQUENCE",
        "UID",
        "SUMMARY",
    ];
    let after = after.replace("\r\n ", "");
    for l in before.replace("\r\n ", "").lines() {
        let name = l.split([':', ';']).next().unwrap();
        if !changing.contains(&name) && !gone.contains(&name) {
            assert!(after.contains(l), "lost {l} in\n{after}");
        }
    }
}

#[test]
fn the_samples_are_read_as_phones_show_them() {
    assert_eq!(
        dates(GOOGLE, 90),
        [
            "10-06 17:00 10-06 17:45 Piano",
            "10-13 17:00 10-13 17:45 Piano",
            "10-27 17:00 10-27 17:45 Piano",
            "11-04 18:00 11-04 18:45 Piano\\, room 2",
            "11-10 17:00 11-10 17:45 Piano",
            "11-17 17:00 11-17 17:45 Piano",
            "11-24 17:00 11-24 17:45 Piano",
        ]
    );
    assert_eq!(dates(APPLE, 90).len(), 8);
    assert_eq!(dates(DAVX5, 40).len(), 2);
    for ics in [GOOGLE, APPLE, DAVX5] {
        let text = series(ics).text();
        keeps(ics, &text, &[]);
        assert_eq!(dates(ics, 90), dates(&text, 90));
    }
}

#[test]
fn one_date_changes_alone() {
    let mut s = series(GOOGLE);
    let day = on(2026, 10, 27);
    s.change_one(slot(day, 17, 0), &moved(day, (9, 0), (10, 30)))
        .unwrap();
    let text = s.text();
    keeps(GOOGLE, &text, &[]);
    let (before, after) = (dates(GOOGLE, 90), dates(&text, 90));
    assert_eq!(after[2], "10-27 09:00 10-27 10:30 Piano");
    assert_eq!((&before[..2], &before[3..]), (&after[..2], &after[3..]));
    assert!(text.contains("RECURRENCE-ID;TZID=Europe/Paris:20261027T170000"));

    // The one that was moved already, changed again.
    let mut s = series(GOOGLE);
    s.change_one(slot(on(2026, 11, 3), 17, 0), &titled("Concert"))
        .unwrap();
    let after = dates(&s.text(), 90);
    assert_eq!(after[3], "11-04 18:00 11-04 18:45 Concert");
    assert_eq!(after.len(), 7);
    assert_eq!(s.text().matches("BEGIN:VEVENT").count(), 2);

    // Not a date of the series, or a removed one.
    for day in [on(2026, 10, 28), on(2026, 10, 20)] {
        let mut s = series(GOOGLE);
        assert_eq!(
            s.change_one(slot(day, 17, 0), &titled("x")),
            Err(Why::Gone),
            "{day}"
        );
    }
}

#[test]
fn one_date_goes_alone() {
    let mut s = series(GOOGLE);
    assert_eq!(s.remove_one(slot(on(2026, 11, 3), 17, 0)), Ok(true));
    let after = dates(&s.text(), 90);
    assert!(!after.iter().any(|d| d.starts_with("11-0")), "{after:?}");
    assert_eq!(after.len(), 6);
    assert_eq!(s.text().matches("EXDATE").count(), 2);

    let mut s = series(DAVX5);
    let first = At::from_key("20261215", Form::Date).unwrap();
    assert_eq!(s.remove_one(first), Ok(true));
    assert!(s.text().contains("EXDATE;VALUE=DATE:20261215"));
    assert_eq!(dates(&s.text(), 40).len(), 1);

    // The last one left.
    let one = APPLE.replace("COUNT=10", "COUNT=1");
    let mut s = series(&one);
    assert_eq!(s.remove_one(slot(on(2026, 12, 1), 8, 0)), Ok(false));
}

#[test]
fn a_date_and_the_next_ones_change() {
    let mut s = series(GOOGLE);
    let day = on(2026, 10, 27);
    let from = slot(day, 17, 0);
    assert_eq!(s.is_first(from), Ok(false));
    let mut rest = s.split(from).unwrap();
    rest.change_all(from, &moved(on(2026, 10, 28), (16, 0), (17, 0)))
        .unwrap();
    assert_eq!(
        dates(&s.text(), 90),
        [
            "10-06 17:00 10-06 17:45 Piano",
            "10-13 17:00 10-13 17:45 Piano"
        ]
    );
    assert_eq!(
        dates(&rest.text(), 90),
        [
            "10-28 16:00 10-28 17:00 Piano",
            "11-04 18:00 11-04 18:45 Piano\\, room 2",
            "11-11 16:00 11-11 17:00 Piano",
            "11-18 16:00 11-18 17:00 Piano",
            "11-25 16:00 11-25 17:00 Piano",
        ]
    );
    // The second series is another event, with all that the first one had.
    keeps(GOOGLE, &rest.text(), &[]);
    assert!(!rest.text().contains("lesson@google.com"));
    assert!(s.text().contains("UID:lesson@google.com"));
    assert!(
        rest.text()
            .contains("RECURRENCE-ID;TZID=Europe/Paris:20261104T160000")
    );
}

#[test]
fn a_count_is_shared_between_both_halves() {
    let mut s = series(APPLE);
    let from = slot(on(2026, 12, 6), 8, 0);
    let rest = s.split(from).unwrap();
    // Ten in all with the two removed ones: five before, five from there.
    assert!(rest.text().contains("COUNT=5"), "{}", rest.text());
    assert_eq!(
        (dates(&s.text(), 90).len(), dates(&rest.text(), 90).len()),
        (3, 5)
    );
    assert!(!rest.text().contains("EXDATE"));
    assert!(s.text().contains("20261203T080000,20261204T080000"));
}

#[test]
fn a_series_moves_with_its_exceptions() {
    // From Tuesday at 17:00 to Thursday at 9:30, across the end of summer time.
    let mut s = series(GOOGLE);
    let shown = on(2026, 10, 27);
    s.change_all(
        slot(shown, 17, 0),
        &moved(on(2026, 10, 29), (9, 30), (10, 15)),
    )
    .unwrap();
    assert_eq!(
        dates(&s.text(), 90),
        [
            "10-08 09:30 10-08 10:15 Piano",
            "10-15 09:30 10-15 10:15 Piano",
            "10-29 09:30 10-29 10:15 Piano",
            // It had been given its own time.
            "11-04 18:00 11-04 18:45 Piano\\, room 2",
            "11-12 09:30 11-12 10:15 Piano",
            "11-19 09:30 11-19 10:15 Piano",
            "11-26 09:30 11-26 10:15 Piano",
        ]
    );
    keeps(GOOGLE, &s.text(), &[]);

    let mut s = series(APPLE);
    s.change_all(
        slot(on(2026, 12, 1), 8, 0),
        &moved(on(2026, 12, 1), (20, 0), (21, 0)),
    )
    .unwrap();
    let after = dates(&s.text(), 90);
    assert_eq!(after.len(), 8);
    assert!(after[2].starts_with("12-05 20:00 12-05 21:00"), "{after:?}");
    keeps(APPLE, &s.text(), &[]);
}

#[test]
fn an_all_day_series_moves_by_days() {
    let mut s = series(DAVX5);
    let shown = At::from_key("20261229", Form::Date).unwrap();
    let change = Change {
        when: Some(When::AllDay(on(2026, 12, 30), on(2026, 12, 31))),
        ..Change::default()
    };
    s.change_all(shown, &change).unwrap();
    let text = s.text();
    assert!(text.contains("DTSTART;VALUE=DATE:20261216"), "{text}");
    assert!(text.contains("DTEND;VALUE=DATE:20261218"), "{text}");
    assert!(
        text.contains("BYDAY=WE") && text.contains("20270113"),
        "{text}"
    );
    keeps(DAVX5, &text, &[]);

    // It has a removed date, which a time would lose.
    let timed = moved(on(2026, 12, 29), (9, 0), (10, 0));
    assert_eq!(series(DAVX5).change_all(shown, &timed), Err(Why::Dates));
    assert_eq!(series(DAVX5).change_one(shown, &timed), Err(Why::OneKind));
    let mut s = series(&DAVX5.replace("EXDATE;VALUE=DATE:20270112\r\n", ""));
    s.change_all(shown, &timed).unwrap();
    assert_eq!(
        dates(&s.text(), 20),
        [
            "12-15 09:00 12-15 10:00 Bin day",
            "12-29 09:00 12-29 10:00 Bin day"
        ]
    );
}

#[test]
fn a_timed_series_becomes_all_day_with_its_end() {
    let ics = GOOGLE
        .replace("EXDATE;TZID=Europe/Paris:20261020T170000\r\n", "")
        .split("BEGIN:VEVENT\r\nDTSTART;TZID=Europe/Paris:20261104")
        .next()
        .unwrap()
        .to_owned()
        + "END:VCALENDAR\r\n";
    let mut s = series(&ics);
    let change = Change {
        when: Some(When::AllDay(on(2026, 10, 6), on(2026, 10, 6))),
        ..Change::default()
    };
    s.change_all(slot(on(2026, 10, 6), 17, 0), &change).unwrap();
    assert!(s.text().contains("UNTIL=20261124"), "{}", s.text());
    let after = dates(&s.text(), 90);
    assert_eq!(after.len(), 8, "{after:?}");
    assert_eq!(after[7], "11-24 00:00 11-25 00:00 Piano");
}

#[test]
fn what_dates_have_of_their_own_stays() {
    let mut s = series(GOOGLE);
    let change = Change {
        title: Some("Violin".into()),
        place: Some("Room 1".into()),
        note: Some("Bring; the, score\nand a pen".into()),
        free: Some(true),
        reminders: Some(vec![60]),
        ..Change::default()
    };
    s.change_all(slot(on(2026, 10, 6), 17, 0), &change).unwrap();
    let text = s.text();
    let after = dates(&text, 90);
    assert_eq!(after[0], "10-06 17:00 10-06 17:45 Violin");
    assert!(after[3].ends_with("Piano\\, room 2"), "{after:?}");
    // Its place was empty as the series' was.
    assert_eq!(text.matches("LOCATION:Room 1").count(), 2);
    assert!(text.contains("DESCRIPTION:Bring\\; the\\, score\\nand a pen"));
    assert_eq!(text.matches("TRIGGER:-PT60M").count(), 1);
    assert!(!text.contains("-P0DT0H30M0S"));
    keeps(GOOGLE, &text, &["ACTION", "DESCRIPTION", "TRIGGER"]);
}

#[test]
fn a_new_place_drops_the_old_map_point_and_reminders_of_other_kinds_stay() {
    let mut s = series(APPLE);
    let change = Change {
        place: Some("Bathroom".into()),
        reminders: Some(vec![]),
        ..Change::default()
    };
    s.change_all(slot(on(2026, 12, 1), 8, 0), &change).unwrap();
    let text = s.text();
    assert!(!text.contains("STRUCTURED-LOCATION") && !text.contains("X-WR-ALARMUID"));
    assert!(text.contains("ACTION:NONE") && text.contains("X-APPLE-TRAVEL-ADVISORY-BEHAVIOR"));
    assert_eq!(reminders(series(APPLE).lines(None)), (vec![15], 1));
}

#[test]
fn a_new_rule_keeps_or_refuses_the_exceptions() {
    let rule = |r: &str| Change {
        rule: Some(Some(r.into())),
        ..Change::default()
    };
    let first = slot(on(2026, 10, 6), 17, 0);
    let mut s = series(GOOGLE);
    s.change_all(first, &rule("FREQ=WEEKLY;BYDAY=TU,TH;UNTIL=20261110"))
        .unwrap();
    assert!(s.text().contains("UNTIL=20261110T225959Z"), "{}", s.text());
    let after = dates(&s.text(), 90);
    assert_eq!(after.last().unwrap(), "11-10 17:00 11-10 17:45 Piano");
    assert_eq!(after.len(), 10, "{after:?}");

    assert_eq!(
        series(GOOGLE).change_all(first, &rule("FREQ=WEEKLY;BYDAY=TH")),
        Err(Why::Dates)
    );
    let none = Change {
        rule: Some(None),
        ..Change::default()
    };
    assert_eq!(series(GOOGLE).change_all(first, &none), Err(Why::Dates));
    assert_eq!(series(GOOGLE).change_one(first, &none), Err(Why::OneRule));

    // Tuesday is not a day of the new rule: the series starts on the first one that is.
    let mut s = series(APPLE);
    let pill = slot(on(2026, 12, 1), 8, 0);
    s.change_all(pill, &rule("FREQ=WEEKLY;BYDAY=FR;COUNT=2"))
        .unwrap();
    let after = dates(&s.text(), 90);
    // The 4th was removed.
    assert_eq!(after, ["12-11 08:00 12-11 08:30 Pill"]);
    assert!(
        s.text()
            .contains("DTSTART;TZID=Europe/Paris:20261204T080000")
    );

    let mut s = series(APPLE);
    s.change_all(pill, &none).unwrap();
    assert_eq!(dates(&s.text(), 90), ["12-01 08:00 12-01 08:30 Pill"]);
}

#[test]
fn months_and_years_move_when_nothing_is_lost() {
    let ics = |rule: &str, exdate: &str| {
        format!(
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:m\r\nDTSTAMP:20260101T000000Z\r\nDTSTART;TZID=Europe/Paris:20260113T090000\r\nDURATION:PT1H\r\nRRULE:{rule}\r\n{exdate}SUMMARY:Rent\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        )
    };
    let from = slot(on(2026, 1, 13), 9, 0);
    let to = moved(on(2026, 1, 14), (10, 0), (11, 0));
    for (rule, new) in [
        ("FREQ=MONTHLY", "FREQ=MONTHLY"),
        ("FREQ=MONTHLY;BYMONTHDAY=13", "FREQ=MONTHLY;BYMONTHDAY=14"),
        ("FREQ=MONTHLY;BYDAY=2TU", "FREQ=MONTHLY;BYDAY=2WE"),
        (
            "FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=13",
            "FREQ=YEARLY;BYMONTH=1;BYMONTHDAY=14",
        ),
    ] {
        let mut s = series(&ics(rule, ""));
        s.change_all(from, &to).unwrap();
        let text = s.text();
        assert!(text.contains(&format!("RRULE:{new}\r\n")), "{text}");
        assert!(
            text.contains("20260114T100000") && text.contains("DURATION:PT1H"),
            "{text}"
        );
        assert!(!text.contains("DTEND"), "{text}");
    }
    for rule in [
        "FREQ=MONTHLY;BYMONTHDAY=13,27",
        "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2",
    ] {
        assert_eq!(
            series(&ics(rule, "")).change_all(from, &to),
            Err(Why::Rule),
            "{rule}"
        );
    }
    let removed = ics(
        "FREQ=MONTHLY",
        "EXDATE;TZID=Europe/Paris:20260213T090000\r\n",
    );
    assert_eq!(series(&removed).change_all(from, &to), Err(Why::Dates));
    // The time alone is fine.
    let mut s = series(&removed);
    s.change_all(from, &moved(on(2026, 1, 13), (12, 0), (13, 0)))
        .unwrap();
    assert!(
        s.text()
            .contains("EXDATE;TZID=Europe/Paris:20260213T120000")
    );
}

#[test]
fn what_cannot_be_changed_safely_is_refused() {
    let edit = |from: &str, to: &str| Series::read(&GOOGLE.replace(from, to), Paris).err();
    let rule = "RRULE:FREQ=WEEKLY;WKST=MO;UNTIL=20261124T225959Z;BYDAY=TU\r\n";
    for (added, why) in [
        ("EXRULE:FREQ=MONTHLY\r\n", Why::Rule),
        ("RRULE:FREQ=MONTHLY\r\n", Why::Rule),
        ("RDATE;VALUE=PERIOD:20261201T080000Z/PT1H\r\n", Why::Rule),
        ("EXDATE;TZID=Somewhere/Else:20261103T170000\r\n", Why::Zone),
        ("no property\r\n", Why::Unreadable),
    ] {
        assert_eq!(edit(rule, &format!("{rule}{added}")), Some(why), "{added}");
    }
    assert_eq!(
        edit("RECURRENCE-ID;", "RECURRENCE-ID;RANGE=THISANDFUTURE;"),
        Some(Why::Rule)
    );
    assert_eq!(
        edit(
            "DTSTART;TZID=Europe/Paris:20261006",
            "DTSTART;TZID=Moon:20261006"
        ),
        Some(Why::Zone)
    );
    // Only a changed date, as an invitation to one date gives.
    let start = GOOGLE.find("BEGIN:VEVENT").unwrap();
    let second = GOOGLE.rfind("BEGIN:VEVENT").unwrap();
    let dates = format!("{}{}", &GOOGLE[..start], &GOOGLE[second..]);
    assert_eq!(Series::read(&dates, Paris).err(), Some(Why::SomeDates));
    let huge = GOOGLE.replace(rule, &format!("{rule}{}", "X-A:1\r\n".repeat(6000)));
    assert_eq!(Series::read(&huge, Paris).err(), Some(Why::Large));
    let more = GOOGLE.replace(
        rule,
        &format!("{rule}RDATE;TZID=Europe/Paris:20261201T170000\r\n"),
    );
    let mut s = series(&more);
    let from = slot(on(2026, 10, 27), 17, 0);
    assert!(s.split(from).is_err());
    assert_eq!(
        s.change_all(from, &moved(on(2026, 10, 27), (8, 0), (9, 0))),
        Err(Why::Rule)
    );
    s.change_all(from, &titled("Violin")).unwrap();
    assert!(s.text().contains("RDATE;TZID=Europe/Paris:20261201T170000"));
}

#[test]
fn a_zone_named_by_outlook_keeps_its_name() {
    let ics = GOOGLE
        .replace("TZID=Europe/Paris", "TZID=Romance Standard Time")
        .replace("TZID:Europe/Paris", "TZID:Romance Standard Time");
    let mut s = series(&ics);
    s.change_all(
        slot(on(2026, 10, 6), 17, 0),
        &moved(on(2026, 10, 6), (18, 0), (18, 45)),
    )
    .unwrap();
    assert!(
        s.text()
            .contains("DTSTART;TZID=Romance Standard Time:20261006T180000")
    );
    assert_eq!(dates(&s.text(), 90)[2], "10-27 18:00 10-27 18:45 Piano");
}

#[test]
fn cut_text_never_panics() {
    for ics in [GOOGLE, APPLE, DAVX5] {
        for end in (0..ics.len()).filter(|i| ics.is_char_boundary(*i)) {
            if let Ok(mut s) = Series::read(&ics[..end], Paris) {
                let first = s.start();
                let _ = s.is_first(first);
                let _ = s.clone().remove_one(first);
                let _ = s.change_all(first, &titled("x"));
                let _ = s.text();
            }
        }
    }
}

#[test]
fn durations() {
    for (text, seconds) in [
        ("-PT15M", Some(-900)),
        ("-P0DT0H30M0S", Some(-1800)),
        ("P1W", Some(604_800)),
        ("+P1DT2H", Some(93_600)),
        ("PT", Some(0)),
        ("P1", None),
        ("15M", None),
        ("P99999999999999999999D", None),
        ("P9223372036854775807W", None),
    ] {
        assert_eq!(duration(text), seconds, "{text}");
    }
}

/// A series of one hour from `start`, with other lines.
fn plain_series(start: &str, end: &str, more: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VEVENT\r\nUID:p\r\nDTSTAMP:20260101T000000Z\r\nDTSTART{start}\r\n{end}\r\n{more}SUMMARY:P\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

#[test]
fn a_change_from_a_moved_date_is_measured_from_what_it_shows() {
    // The date moved to Wednesday 18:00 ends later: the others get longer where they are.
    let opened = slot(on(2026, 11, 3), 17, 0);
    let longer = moved(on(2026, 11, 4), (18, 0), (19, 0));
    let mut s = series(GOOGLE);
    s.change_all(opened, &longer).unwrap();
    let after = dates(&s.text(), 90);
    assert_eq!(after[0], "10-06 17:00 10-06 18:00 Piano");
    assert_eq!(after[3], "11-04 18:00 11-04 19:00 Piano\\, room 2");
    assert_eq!(after[6], "11-24 17:00 11-24 18:00 Piano");

    // An hour later and a new title: for all of them, the opened one included.
    let mut s = series(GOOGLE);
    let mut rest = s.split(opened).unwrap();
    let later = Change {
        title: Some("Violin".into()),
        ..moved(on(2026, 11, 4), (19, 0), (19, 45))
    };
    rest.change_all(opened, &later).unwrap();
    assert_eq!(
        dates(&rest.text(), 90),
        [
            "11-04 19:00 11-04 19:45 Violin",
            "11-10 18:00 11-10 18:45 Violin",
            "11-17 18:00 11-17 18:45 Violin",
            "11-24 18:00 11-24 18:45 Violin",
        ]
    );
}

#[test]
fn a_month_rule_follows_the_date_that_was_moved() {
    let ics = |rule: &str| {
        plain_series(
            ";TZID=Europe/Paris:20260113T090000",
            "DURATION:PT1H",
            &format!("RRULE:{rule}\r\n"),
        )
    };
    let july = slot(on(2026, 7, 14), 9, 0);
    let mut s = series(&ics("FREQ=MONTHLY;BYDAY=2TU"));
    s.change_all(july, &moved(on(2026, 7, 15), (9, 0), (10, 0)))
        .unwrap();
    let after = dates(&s.text(), 200);
    assert!(s.text().contains("BYDAY=3WE"), "{}", s.text());
    assert_eq!(after[0], "01-21 09:00 01-21 10:00 P");
    assert_eq!(after[6], "07-15 09:00 07-15 10:00 P");

    // The last date stays the last one.
    let mut s = series(&ics("FREQ=MONTHLY;BYDAY=2TU;UNTIL=20261208T080000Z"));
    s.change_all(july, &moved(on(2026, 7, 15), (9, 0), (10, 0)))
        .unwrap();
    let after = dates(&s.text(), 400);
    assert_eq!(after.len(), 12, "{after:?}");
    assert_eq!(after[11], "12-16 09:00 12-16 10:00 P");

    // Over the end of a month.
    let mut s = series(&ics("FREQ=MONTHLY").replace("20260113", "20260131"));
    s.change_all(
        slot(on(2026, 3, 31), 9, 0),
        &moved(on(2026, 4, 1), (9, 0), (10, 0)),
    )
    .unwrap();
    let after = dates(&s.text(), 70);
    assert_eq!(after[0], "02-01 09:00 02-01 10:00 P");
    assert_eq!(after[2], "04-01 09:00 04-01 10:00 P");
}

#[test]
fn a_month_rule_never_skips_months_it_had() {
    let ics = |start: &str, rule: &str| {
        plain_series(
            &format!(";TZID=Europe/Paris:{start}T090000"),
            "DURATION:PT1H",
            &format!("RRULE:{rule}\r\n"),
        )
    };
    // The fourth Tuesday of July, moved to its last Wednesday.
    let fourth = ics("20260728", "FREQ=MONTHLY;BYDAY=4TU");
    let to = moved(on(2026, 7, 29), (9, 0), (10, 0));
    let mut s = series(&fourth);
    s.change_all(slot(on(2026, 7, 28), 9, 0), &to).unwrap();
    assert!(s.text().contains("BYDAY=-1WE"), "{}", s.text());
    let after = dates(&s.text(), 150);
    assert_eq!(after[0], "07-29 09:00 07-29 10:00 P");
    assert_eq!(after[1], "08-26 09:00 08-26 10:00 P");
    assert_eq!(after[2], "09-30 09:00 09-30 10:00 P");

    // No day of the month stands for the 29th in February.
    let refused = |start: NaiveDate, rule: &str, to: NaiveDate| {
        let text = ics(&start.format("%Y%m%d").to_string(), rule);
        let to = moved(to, (9, 0), (10, 0));
        let done = series(&text).change_all(slot(start, 9, 0), &to);
        assert_eq!(done, Err(Why::Fewer), "{rule}");
    };
    refused(on(2026, 7, 28), "FREQ=MONTHLY", on(2026, 7, 29));
    refused(
        on(2026, 7, 28),
        "FREQ=MONTHLY;BYMONTHDAY=28",
        on(2026, 7, 31),
    );
    refused(on(2028, 2, 28), "FREQ=YEARLY", on(2028, 2, 29));
    // Every July has a 31st.
    let mut s = series(&ics("20260728", "FREQ=YEARLY"));
    s.change_all(
        slot(on(2026, 7, 28), 9, 0),
        &moved(on(2026, 7, 31), (9, 0), (10, 0)),
    )
    .unwrap();
}

#[test]
fn days_of_a_rule_are_those_the_reader_sees() {
    // Monday at 18:00 in Los Angeles is Tuesday at 3:00 in Paris.
    let ics = plain_series(
        ";TZID=America/Los_Angeles:20260112T180000",
        "DTEND;TZID=America/Los_Angeles:20260112T190000",
        "RRULE:FREQ=DAILY\r\n",
    );
    let rule = |r: &str| Change {
        rule: Some(Some(r.into())),
        ..Change::default()
    };
    let mut s = series(&ics);
    let first = s.start();
    s.change_all(first, &rule("FREQ=WEEKLY;BYDAY=TU;UNTIL=20260127"))
        .unwrap();
    assert!(s.text().contains("BYDAY=MO"), "{}", s.text());
    assert_eq!(
        dates(&s.text(), 60),
        [
            "01-13 03:00 01-13 04:00 P",
            "01-20 03:00 01-20 04:00 P",
            "01-27 03:00 01-27 04:00 P"
        ]
    );
    // The second Tuesday here is not always the second Monday there.
    assert_eq!(
        series(&ics).change_all(first, &rule("FREQ=MONTHLY;BYDAY=2TU")),
        Err(Why::Rule)
    );
}

#[test]
fn a_new_rule_holds_the_date_it_was_given_for() {
    let ics = plain_series(
        ";TZID=Europe/Paris:20260113T090000",
        "DURATION:PT1H",
        "RRULE:FREQ=WEEKLY;BYDAY=TU,TH\r\n",
    );
    let rule = |r: &str| Change {
        rule: Some(Some(r.into())),
        ..Change::default()
    };
    let opened = slot(on(2026, 3, 5), 9, 0);
    for (r, first) in [
        ("FREQ=MONTHLY", "02-05"),
        ("FREQ=WEEKLY", "01-15"),
        ("FREQ=WEEKLY;INTERVAL=2", "01-22"),
        ("FREQ=MONTHLY;INTERVAL=3", "03-05"),
        ("FREQ=DAILY;INTERVAL=5", "01-14"),
    ] {
        let mut s = series(&ics);
        s.change_all(opened, &rule(r)).unwrap();
        let after = dates(&s.text(), 90);
        assert!(after[0].starts_with(first), "{r} {after:?}");
        assert!(
            after.contains(&"03-05 09:00 03-05 10:00 P".to_owned()),
            "{r} {after:?}"
        );
    }
}

#[test]
fn a_clock_change_never_makes_the_other_nights_longer() {
    let ics = plain_series(
        ";TZID=Europe/Paris:20261020T220000",
        "DTEND;TZID=Europe/Paris:20261021T060000",
        "RRULE:FREQ=DAILY\r\n",
    );
    let night = |day: NaiveDate, from: (u32, u32), to: (u32, u32)| Change {
        when: Some(When::Timed(
            at(day, from.0, from.1),
            at(day + TimeDelta::days(1), to.0, to.1),
        )),
        ..Change::default()
    };
    // The night of 24 October has an hour more, and shows an end at 5:00.
    let before = dates(&ics, 10);
    assert_eq!(before[4], "10-24 22:00 10-25 05:00 P");
    let mut s = series(&ics);
    s.change_all(
        slot(on(2026, 10, 24), 22, 0),
        &night(on(2026, 10, 24), (21, 0), (5, 0)),
    )
    .unwrap();
    let after = dates(&s.text(), 10);
    assert_eq!(after[0], "10-20 21:00 10-21 06:00 P");
    assert_eq!(after[4], "10-24 21:00 10-25 05:00 P");
    assert_eq!(after[6], "10-26 21:00 10-27 06:00 P");
    // The night before, dragged onto it.
    let mut s = series(&ics);
    s.change_all(
        slot(on(2026, 10, 23), 22, 0),
        &night(on(2026, 10, 24), (22, 0), (6, 0)),
    )
    .unwrap();
    assert_eq!(dates(&s.text(), 10)[0], "10-21 22:00 10-22 06:00 P");
}

#[test]
fn a_huge_length_is_refused() {
    for end in [
        "DURATION:PT99999999999999999S",
        "DURATION:P999999999W",
        "DURATION:P106751991167D",
        "DURATION:P99999999999999999999D",
        "DURATION:PT999999\r\n 99999999999S",
    ] {
        let ics = plain_series(":20260113T090000Z", end, "");
        assert!(Series::read(&ics, Paris).is_err(), "{end}");
        assert!(import_event(&ics).is_err(), "{end}");
    }
    let alarm = "BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT99999999999999999S\r\nEND:VALARM\r\n";
    let ics = plain_series(":20260113T090000Z", "DURATION:PT1H", alarm);
    assert!(import_event(&ics).is_err());
    let far = plain_series(":+2621421231T230000Z", "DURATION:P1D", "");
    assert!(Series::read(&far, Paris).is_err());
    assert!(import_event(&far).is_err());
}

/// The same numbers at every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 >> 1).unwrap() % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::try_from(self.below(i64::try_from(from.len()).unwrap())).unwrap()]
    }

    fn one_in(&mut self, n: i64) -> bool {
        self.below(n) == 0
    }
}

/// One date as a phone shows it, on the clock of the event.
#[derive(Clone)]
struct Seen {
    slot: At,
    start: NaiveDateTime,
    end: NaiveDateTime,
    length: TimeDelta,
    /// It takes place at another time than its series.
    own: bool,
}

impl std::fmt::Debug for Seen {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} to {} for {}", self.start, self.end, self.slot.wall)
    }
}

fn seen(ics: &str, form: Form, until: DateTime<Utc>) -> Vec<Seen> {
    let object = import_event(ics).unwrap_or_else(|e| panic!("{e:?} in\n{ics}"));
    let CalendarInnerData::Event(master, overrides) = object.get_inner().get_inner() else {
        panic!("not an event");
    };
    let mut out: Vec<Seen> = master
        .expand_recurrence(None, Some(until), 1000, overrides.clone())
        .iter()
        .map(|e| {
            let s = super::super::span(e, Some(Paris));
            let first = At::typed(&e.get_recurid().map_or(e.dtstart.0, |r| r.0)).utc(Paris);
            let slot = At::from_utc(first, form, Paris);
            let wall = |t| At::from_utc(t, form, Paris).wall;
            Seen {
                slot,
                start: wall(s.start),
                end: wall(s.end),
                length: if form == Form::Date {
                    wall(s.end) - wall(s.start)
                } else {
                    s.end - s.start
                },
                own: s.start != first,
            }
        })
        .filter(|s| s.slot.utc(Paris) < until)
        .collect();
    out.sort_by_key(|s| s.slot.utc(Paris));
    out
}

/// A random series, with dates removed, moved or renamed one by one.
fn random_series(dice: &mut Dice) -> (Series, Form) {
    use chrono_tz::{America, Australia, Europe};
    let form = dice.pick(&[
        Form::Zone(Paris),
        Form::Zone(Paris),
        Form::Zone(America::Los_Angeles),
        Form::Zone(Australia::Sydney),
        Form::Zone(Europe::London),
        Form::Utc,
        Form::Local,
        Form::Date,
    ]);
    // Near the changes of clock of 2026 in each zone.
    let day = on(2026, 1, 1) + TimeDelta::days(dice.below(330));
    let whole = form == Form::Date;
    let minutes = if whole { 0 } else { dice.below(96) * 15 };
    let start = At {
        wall: day.and_time(NaiveTime::MIN) + TimeDelta::minutes(minutes),
        form,
    };
    // An event cannot start at an hour that does not exist.
    let start = At::from_utc(start.utc(Paris), form, Paris);
    let length = if whole {
        TimeDelta::days(1 + dice.below(3))
    } else {
        TimeDelta::minutes(15 * (1 + dice.below(40)))
    };
    let day = start.wall.date();
    let mut rule = match dice.below(8) {
        0 | 1 => "FREQ=DAILY".to_owned(),
        2 => "FREQ=WEEKLY".to_owned(),
        3 | 4 => {
            let other = day + TimeDelta::days(1 + dice.below(6));
            format!("FREQ=WEEKLY;BYDAY={},{}", name(day), name(other))
        }
        5 => "FREQ=MONTHLY".to_owned(),
        6 => format!(
            "FREQ=MONTHLY;BYDAY={}",
            nth_weekday(day, dice.one_in(2) && day.day() > 3)
        ),
        _ => format!("FREQ=MONTHLY;BYMONTHDAY={}", day.day()),
    };
    if dice.one_in(3) {
        rule.push_str(";INTERVAL=2");
    }
    match dice.below(3) {
        0 => rule = format!("{rule};COUNT={}", 4 + dice.below(12)),
        1 => {
            let last = start.wall + TimeDelta::days(40 + dice.below(200));
            let last = match form {
                Form::Date | Form::Local => At { wall: last, form },
                _ => At::from_utc(At { wall: last, form }.utc(Paris), Form::Utc, Paris),
            };
            rule = format!("{rule};UNTIL={}", last.value());
        }
        _ => {}
    }
    let end = after(start, length, form, Paris).unwrap();
    let mut lines = vec![
        line("BEGIN", "VCALENDAR".into()),
        line("VERSION", "2.0".into()),
        line("PRODID", "x".into()),
        line("BEGIN", "VEVENT".into()),
        line("UID", "r".into()),
        line("DTSTAMP", stamp()),
        start.line("DTSTART"),
        end.line("DTEND"),
        line("RRULE", rule),
        line("SUMMARY", "R".into()),
        line("END", "VEVENT".into()),
        line("END", "VCALENDAR".into()),
    ];
    if dice.one_in(4) && !whole {
        lines[7] = line("DURATION", format!("PT{}M", length.num_minutes()));
    }
    let mut series = Series::read(&generate(&lines), Paris).unwrap();
    for _ in 0..dice.below(4) {
        let slots = series
            .slots(None, 12, false)
            .unwrap_or_else(|e| panic!("{e:?} {}", series.text()));
        if slots.len() < 3 {
            break;
        }
        let slot = dice.pick(&slots);
        if dice.one_in(2) {
            series.remove_one(slot).unwrap();
        } else if dice.one_in(3) {
            series.change_one(slot, &titled("Other")).unwrap();
        } else {
            let shown = Times::read(&series.master, Paris)
                .unwrap()
                .shown_at(slot, Paris);
            let change = random_change(dice, shown.unwrap());
            series.change_one(slot, &change).unwrap();
        }
    }
    (series, form)
}

/// Another start, another end or both for the date `shown`, as the form gives them.
fn random_change(dice: &mut Dice, shown: Times) -> Change {
    let whole = shown.start.form == Form::Date;
    let here = |at: At| {
        if whole {
            at.wall
        } else {
            at.utc(Paris).with_timezone(&Paris).naive_local()
        }
    };
    let (mut start, mut end) = (here(shown.start), here(shown.end));
    let days = TimeDelta::days(dice.pick(&[0, 0, 1, 2, 5, -1, -3]));
    let minutes = TimeDelta::minutes(if whole {
        0
    } else {
        15 * dice.pick(&[0, 0, 1, 4, 30, -2, -9])
    });
    start += days + minutes;
    end += days + minutes;
    if dice.one_in(3) {
        end = (end + TimeDelta::minutes(if whole { 1440 } else { 45 })).max(start);
    }
    let when = if whole {
        When::AllDay(start.date(), end.date() - TimeDelta::days(1))
    } else {
        When::Timed(place(start, Paris), place(end, Paris))
    };
    Change {
        when: Some(when),
        ..Change::default()
    }
}

#[test]
fn random_changes_show_what_was_asked() {
    // `SERIES_ROUNDS=20000` looks further.
    let rounds = std::env::var("SERIES_ROUNDS").map_or(400, |r| r.parse().unwrap());
    let seeds = [0x9e37_79b9_7f4a_7c15, 7, 0xdead_beef, 2026];
    std::thread::scope(|scope| {
        for seed in seeds {
            scope.spawn(move || random_changes(seed, rounds));
        }
    });
}

#[allow(clippy::too_many_lines)]
fn random_changes(seed: u64, rounds: u32) {
    let mut dice = Dice(seed);
    let mut done = [0_u32; 3];
    let mut tried = [0_u32; 3];
    for round in 0..rounds {
        let (mut series, form) = random_series(&mut dice);
        let ics = series.text();
        let far = series.start.utc(Paris) + TimeDelta::days(420);
        let before = seen(&ics, form, far);
        if before.is_empty() {
            continue;
        }
        let hour = series.start.wall.time();
        let near = &before[..before.len().min(12)];
        let opened =
            near[usize::try_from(dice.below(i64::try_from(near.len()).unwrap())).unwrap()].clone();
        let slot = opened.slot;
        let index = series.dated.iter().position(|d| d.slot.same(slot, Paris));
        let shown = index.map_or_else(
            || {
                Times::read(&series.master, Paris)
                    .unwrap()
                    .shown_at(slot, Paris)
                    .unwrap()
            },
            |i| Times::read(&series.dated[i].lines, Paris).unwrap(),
        );
        let change = random_change(&mut dice, shown);
        let asked = times(change.when.as_ref().unwrap(), form, Paris);
        let monthly = ics.contains("FREQ=MONTHLY");
        let scope = usize::try_from(dice.below(3)).unwrap();
        tried[scope] += 1;
        let mut texts = vec![];
        let changed = match scope {
            0 => series.change_one(slot, &change),
            1 if series.is_first(slot) == Ok(false) => series.split(slot).and_then(|mut rest| {
                rest.change_all(slot, &change)?;
                texts.push(rest.text());
                Ok(())
            }),
            _ => series.change_all(slot, &change),
        };
        let context =
            format!("round {round} of {seed}, scope {scope}, {slot:?} to {asked:?}\n{ics}");
        match changed {
            Ok(()) => {}
            Err(Why::Rule | Why::Dates | Why::Order | Why::NoDate) => continue,
            Err(Why::Fewer) if monthly && asked.start.wall.day() > 28 => continue,
            Err(e) => panic!("{e:?} {context}"),
        }
        done[scope] += 1;
        texts.push(series.text());
        let split = texts.len() == 2;
        let mut now: Vec<Seen> = texts
            .iter()
            .flat_map(|t| seen(t, form, far + TimeDelta::days(20)))
            .collect();
        now.sort_by_key(|s| s.start);
        let context = format!("{context}\nbecame\n{}", texts.join("\n"));

        // As many dates over two years, unless the rule skipped months before.
        let ends = ics.contains("COUNT=") || ics.contains("UNTIL=");
        if scope > 0 && !ends && asked.start.wall.date() != opened.start.date() {
            let count = |text: &str, from: NaiveDate| {
                let month = |d: NaiveDate| i64::from(d.year()) * 12 + i64::from(d.month0());
                let until = from.and_time(NaiveTime::MIN).and_utc() + TimeDelta::days(800);
                let dates = seen(text, form, until);
                let slots = dates.iter().map(|s| s.slot.wall.date());
                let years = slots.filter(|d| *d >= from && month(*d) < month(from) + 24);
                years.collect::<std::collections::BTreeSet<_>>()
            };
            if monthly {
                let first = if split { slot } else { before[0].slot };
                let old = count(&ics, first.wall.date());
                let new = count(&texts[0], now_first(&texts[0], form));
                let skipped = old.len() < 24 && !ics.contains("INTERVAL=2") || old.len() < 12;
                assert!(new.len() >= old.len(), "fewer dates\n{context}");
                assert!(skipped || new.len() == old.len(), "more dates\n{context}");
                assert!(!texts[0].contains("BYDAY=5"), "{context}");
            }
        }

        // The date that was opened takes place when asked. A night with a clock change may end
        // an hour off, as the nights of a series all last as long.
        let asked_end = At::from_utc(asked.end.utc(Paris), form, Paris).wall;
        let asked_end = if form == Form::Date {
            asked.end.wall
        } else {
            asked_end
        };
        let there = now.iter().find(|s| {
            s.start == asked.start.wall && {
                let off = (s.end - asked_end).abs();
                off.is_zero() || off == TimeDelta::hours(1) && index.is_none() && scope > 0
            }
        });
        assert!(there.is_some(), "not there: {now:#?}\n{context}");

        // The others.
        let by = if asked.start.wall == opened.start {
            TimeDelta::zero()
        } else if opened.own {
            asked.start.wall - opened.start
        } else {
            asked.start.wall - slot.wall.date().and_time(hour)
        };
        let more = asked.on_clock(form, Paris) - (opened.end - opened.start);
        let mut wanted: Vec<(NaiveDateTime, TimeDelta)> = Vec::new();
        for s in &before {
            let is_opened = s.slot == slot;
            let stays = scope == 0 || s.own || split && s.slot.utc(Paris) < slot.utc(Paris);
            if is_opened {
                continue;
            }
            if stays {
                wanted.push((s.start, s.length));
            } else if !monthly || by.is_zero() || asked.start.wall.date() == slot.wall.date() {
                let start = At {
                    wall: s.slot.wall.date().and_time(hour) + by,
                    form,
                };
                // An hour that a clock change skips is the one after it.
                let start = At::from_utc(start.utc(Paris), form, Paris).wall;
                // One with only a length of its own keeps it.
                let regular = !had_own_length(&ics, s);
                wanted.push((start, if regular { s.length + more } else { s.length }));
            }
        }
        for (start, length) in &wanted {
            assert!(
                now.iter().any(|s| s.start == *start && s.length == *length),
                "lost {start} {length}: {now:#?}\n{context}"
            );
        }
        if !monthly || scope == 0 {
            // A longer one goes on after the dates that were compared.
            let ends = (ics.contains("COUNT=") || ics.contains("UNTIL="))
                && seen(&ics, form, far + TimeDelta::days(800)).len() == before.len();
            let last = if ends {
                NaiveDateTime::MAX
            } else {
                let by = if scope == 0 { TimeDelta::zero() } else { by };
                before.last().unwrap().slot.wall + by
            };
            let extra = now.iter().filter(|s| s.start <= last).count();
            assert!(extra <= wanted.len() + 1, "more dates: {now:#?}\n{context}");
        }
    }
    println!("{done:?} of {tried:?}");
    for (d, t) in done.iter().zip(tried) {
        assert!(*d > t / 2, "too many refused: {done:?} of {tried:?}");
    }
}

/// The first date of a series.
fn now_first(ics: &str, form: Form) -> NaiveDate {
    let start = series(ics).start;
    At::from_utc(start.utc(Paris), form, Paris).wall.date()
}

fn had_own_length(ics: &str, s: &Seen) -> bool {
    let series = series(ics);
    let usual = Times::read(&series.master, Paris).unwrap().length(Paris);
    s.length != usual
}
