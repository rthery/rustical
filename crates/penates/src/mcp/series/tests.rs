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
