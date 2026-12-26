#[cfg(test)]
mod tests {
    use crate::tests::{TestStoreContext, test_store_context};
    use rstest::rstest;
    use rustical_ical::CalendarObject;
    use rustical_store::{
        Calendar, CalendarMetadata, CalendarReadStore, CalendarStorePruneDeleted,
        CalendarWriteStore, Edit, Error, ObjectEdit,
    };

    const CALENDAR_OBJECT_ICS: &str = r"
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//iCalendar Event//EN
CALSCALE:GREGORIAN
BEGIN:VEVENT
UID:20260628T153000Z-123456@domain.com
DTSTAMP:20260628T153000Z
DTSTART:20260715T100000Z
DTEND:20260715T110000Z
SUMMARY:iCal Event
DESCRIPTION:Basic calendar event.
LOCATION:Meeting Room A
END:VEVENT
END:VCALENDAR";

    #[rstest]
    #[tokio::test]
    async fn test_calendar_store(
        #[future]
        #[from(test_store_context)]
        context: TestStoreContext,
    ) {
        let TestStoreContext { cal_store, .. } = context.await;

        let cal_store = cal_store;

        let cal = Calendar {
            principal: "fake-user".to_string(),
            timezone_id: None,
            deleted_at: None,
            meta: CalendarMetadata::default(),
            id: "cal".to_string(),
            synctoken: 0,
            subscription_url: None,
            push_topic: "alskdj".to_string(),
            components: vec![],
        };

        assert!(
            cal_store.insert_calendar(cal).await.is_err(),
            "This should fail due to the user not existing "
        );

        let cal = Calendar {
            principal: "user".to_string(),
            timezone_id: None,
            deleted_at: None,
            meta: CalendarMetadata::default(),
            id: "cal".to_string(),
            synctoken: 0,
            subscription_url: None,
            push_topic: "alskdj".to_string(),
            components: vec![],
        };

        cal_store.insert_calendar(cal.clone()).await.unwrap();

        assert_eq!(
            cal_store.get_calendar("user", "cal", false).await.unwrap(),
            cal
        );

        let object_id = "test-object";
        let object =
            CalendarObject::from_ics(CALENDAR_OBJECT_ICS.to_owned()).expect("to parse ics");

        cal_store
            .put_object(&cal.principal, &cal.id, object_id, object.clone(), false)
            .await
            .expect("to insert object");
        cal_store
            .delete_calendar("user", "cal", true)
            .await
            .unwrap();

        let Err(err) = cal_store.get_calendar("user", "cal", false).await else {
            panic!()
        };
        assert!(err.is_not_found());

        let fetched_object = cal_store
            .get_object(&cal.principal, &cal.id, object_id, false)
            .await
            .expect("object remains");
        assert_eq!(fetched_object.get_uid(), object.get_uid());

        cal_store.get_calendar("user", "cal", true).await.unwrap();

        cal_store.restore_calendar("user", "cal").await.unwrap();

        cal_store
            .delete_calendar("user", "cal", false)
            .await
            .unwrap();

        let Err(err) = cal_store.get_calendar("user", "cal", true).await else {
            panic!()
        };
        assert!(err.is_not_found());

        match cal_store
            .get_object(&cal.principal, &cal.id, object_id, false)
            .await
        {
            Ok(_object) => panic!("Calendar deletion should cascade to relevant objects deletion"),
            Err(error) => assert!(error.is_not_found()),
        }
    }

    #[rstest]
    #[tokio::test]
    async fn should_deleted_trashed_calendar_andobjects_by_date_limit(
        #[future]
        #[from(test_store_context)]
        context: TestStoreContext,
    ) {
        let TestStoreContext { cal_store, .. } = context.await;

        let cal_store = cal_store;

        let cal = Calendar {
            principal: "user".to_string(),
            timezone_id: None,
            deleted_at: None,
            meta: CalendarMetadata::default(),
            id: "trashed-cal".to_string(),
            synctoken: 0,
            subscription_url: None,
            push_topic: "trashed".to_string(),
            components: vec![],
        };

        cal_store.insert_calendar(cal.clone()).await.unwrap();

        let object_id = "test-trash-object";
        let object =
            CalendarObject::from_ics(CALENDAR_OBJECT_ICS.to_owned()).expect("to parse ics");

        cal_store
            .put_object(&cal.principal, &cal.id, object_id, object.clone(), false)
            .await
            .expect("to insert object");

        let now = chrono::Utc::now().date_naive();
        //Delete object and calendar
        cal_store
            .delete_object(&cal.principal, &cal.id, object_id, true)
            .await
            .expect("to delete");
        cal_store
            .delete_calendar(&cal.principal, &cal.id, true)
            .await
            .unwrap();

        //Verify we delete only BEFORE timestamp
        cal_store.prune_deleted_objects(now).await.expect("success");
        cal_store
            .get_object(&cal.principal, &cal.id, object_id, true)
            .await
            .expect("Nothing deleted yet");
        cal_store
            .prune_deleted_calendars(now)
            .await
            .expect("success");
        cal_store
            .get_calendar(&cal.principal, &cal.id, true)
            .await
            .expect("Nothing deleted yet");

        //delete everything that was marked for deletion before tomorrow
        cal_store
            .prune_deleted_objects(now + chrono::Duration::days(1))
            .await
            .expect("success");
        let error = cal_store
            .get_object(&cal.principal, &cal.id, object_id, true)
            .await
            .expect_err("object should be deleted");
        assert!(error.is_not_found());
        cal_store
            .prune_deleted_calendars(now + chrono::Duration::days(1))
            .await
            .expect("success");
        let error = cal_store
            .get_calendar(&cal.principal, &cal.id, true)
            .await
            .expect_err("calendar should be deleted");
        assert!(error.is_not_found());
    }

    #[rstest]
    #[tokio::test]
    async fn test_put_object_does_not_replace_other_object_with_same_uid(
        #[future]
        #[from(test_store_context)]
        context: TestStoreContext,
    ) {
        let TestStoreContext { cal_store, .. } = context.await;

        let cal = Calendar {
            principal: "user".to_string(),
            timezone_id: None,
            deleted_at: None,
            meta: CalendarMetadata::default(),
            id: "cal".to_string(),
            synctoken: 0,
            subscription_url: None,
            push_topic: "alskdj".to_string(),
            components: vec![],
        };
        cal_store.insert_calendar(cal.clone()).await.unwrap();

        let object =
            CalendarObject::from_ics(CALENDAR_OBJECT_ICS.to_owned()).expect("to parse ics");
        cal_store
            .put_object(&cal.principal, &cal.id, "a", object.clone(), false)
            .await
            .unwrap();

        // Overwriting the same resource is fine
        cal_store
            .put_object(&cal.principal, &cal.id, "a", object.clone(), true)
            .await
            .unwrap();

        // Another resource with the same UID must not replace the first one
        let error = cal_store
            .put_object(&cal.principal, &cal.id, "b", object.clone(), true)
            .await
            .expect_err("the UID is already used by another object");
        assert!(matches!(error, rustical_store::Error::AlreadyExists));
        cal_store
            .get_object(&cal.principal, &cal.id, "a", false)
            .await
            .expect("the first object is still there");
        assert!(
            cal_store
                .get_object(&cal.principal, &cal.id, "b", true)
                .await
                .expect_err("nothing was written")
                .is_not_found()
        );
    }

    #[rstest]
    #[tokio::test]
    async fn several_objects_are_written_together_or_not_at_all(
        #[future]
        #[from(test_store_context)]
        context: TestStoreContext,
    ) {
        let TestStoreContext { cal_store, .. } = context.await;
        for id in ["home", "work"] {
            let cal = Calendar {
                principal: "user".to_string(),
                timezone_id: None,
                deleted_at: None,
                meta: CalendarMetadata::default(),
                id: id.to_string(),
                synctoken: 0,
                subscription_url: None,
                push_topic: id.to_string(),
                components: vec![],
            };
            cal_store.insert_calendar(cal).await.unwrap();
        }
        let object = |title: &str| {
            let ics = CALENDAR_OBJECT_ICS
                .trim_start()
                .replace("iCal Event", title);
            CalendarObject::from_ics(ics).unwrap()
        };
        let text = |title: &str| object(title).get_ics().to_owned();
        let edit = |cal: &str, edit: Edit| ObjectEdit {
            principal: "user".into(),
            collection: cal.into(),
            object_id: "a".into(),
            edit,
        };
        let titles = async || {
            let mut out = vec![];
            for cal in ["home", "work"] {
                for (_, o) in cal_store.get_objects("user", cal).await.unwrap() {
                    let ics = o.get_ics();
                    let title = ics.lines().find_map(|l| l.strip_prefix("SUMMARY:"));
                    out.push(format!("{cal} {}", title.unwrap()));
                }
            }
            out
        };
        cal_store
            .put_object("user", "home", "a", object("One"), false)
            .await
            .unwrap();

        // A phone saved in between: the move changes neither calendar.
        cal_store
            .put_object("user", "home", "a", object("Two"), true)
            .await
            .unwrap();
        let moved = |old: &str| {
            vec![
                edit("work", Edit::Add(object(old))),
                edit("home", Edit::Trash { old: text(old) }),
            ]
        };
        let refused = cal_store.write_all(moved("One")).await;
        assert!(matches!(refused, Err(Error::Changed)), "{refused:?}");
        assert_eq!(titles().await, ["home Two"]);
        let token = cal_store.get_calendar("user", "work", false).await.unwrap();
        assert_eq!(token.synctoken, 0);

        cal_store.write_all(moved("Two")).await.unwrap();
        assert_eq!(titles().await, ["work Two"]);
        // Nothing is added over a live object, nor restored when it is not in the trash.
        for e in [Edit::Add(object("Three")), Edit::Restore] {
            let refused = cal_store.write_all(vec![edit("work", e)]).await;
            assert!(matches!(refused, Err(Error::Changed)), "{refused:?}");
        }

        // Taken back, unless one of the two changed.
        let back = || {
            vec![
                edit("home", Edit::Restore),
                edit("work", Edit::Trash { old: text("Two") }),
            ]
        };
        cal_store
            .put_object("user", "work", "a", object("Four"), true)
            .await
            .unwrap();
        assert!(cal_store.write_all(back()).await.is_err());
        assert_eq!(titles().await, ["work Four"]);
        let old = text("Four");
        let object = object("Two");
        cal_store
            .write_all(vec![edit("work", Edit::Replace { object, old })])
            .await
            .unwrap();
        cal_store.write_all(back()).await.unwrap();
        assert_eq!(titles().await, ["home Two"]);
    }
}
