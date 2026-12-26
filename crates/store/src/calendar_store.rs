use crate::{Calendar, CollectionMetadata, error::Error};
use async_trait::async_trait;
use chrono::NaiveDate;
use rustical_ical::CalendarObject;

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct CalendarQuery {
    pub time_start: Option<NaiveDate>,
    pub time_end: Option<NaiveDate>,
}

/// What `write_all` does to one object of a calendar or an address book. `old` is the text
/// it must still hold.
#[derive(Debug, Clone)]
pub enum Edit<T = CalendarObject> {
    /// Adds it. Only a copy in the trash may have its place.
    Add(T),
    Replace {
        object: T,
        old: String,
    },
    /// Puts it in the trash.
    Trash {
        old: String,
    },
    /// Takes it out of the trash as it is there.
    Restore,
}

#[derive(Debug, Clone)]
pub struct ObjectEdit<T = CalendarObject> {
    pub principal: String,
    /// The calendar or address book.
    pub collection: String,
    pub object_id: String,
    pub edit: Edit<T>,
}

#[async_trait]
pub trait CalendarReadStore: Send + Sync + 'static {
    async fn get_calendar(
        &self,
        principal: &str,
        id: &str,
        show_deleted: bool,
    ) -> Result<Calendar, Error>;
    async fn get_calendars(&self, principal: &str) -> Result<Vec<Calendar>, Error>;
    async fn get_deleted_calendars(&self, principal: &str) -> Result<Vec<Calendar>, Error>;

    async fn sync_changes(
        &self,
        principal: &str,
        cal_id: &str,
        synctoken: i64,
    ) -> Result<(Vec<(String, CalendarObject)>, Vec<String>, i64), Error>;

    /// Since the <calendar-query> rules are rather complex this function
    /// is only meant to do some prefiltering
    async fn calendar_query(
        &self,
        principal: &str,
        cal_id: &str,
        _query: CalendarQuery,
    ) -> Result<Vec<(String, CalendarObject)>, Error> {
        self.get_objects(principal, cal_id).await
    }

    async fn calendar_metadata(
        &self,
        principal: &str,
        cal_id: &str,
    ) -> Result<CollectionMetadata, Error>;

    async fn get_objects(
        &self,
        principal: &str,
        cal_id: &str,
    ) -> Result<Vec<(String, CalendarObject)>, Error>;
    async fn get_object(
        &self,
        principal: &str,
        cal_id: &str,
        object_id: &str,
        show_deleted: bool,
    ) -> Result<CalendarObject, Error>;

    /// The objects with this UID, live or in the trash, in the calendars of `principals` that
    /// can be written to. Unreadable ones are left out.
    async fn get_objects_by_uid(
        &self,
        principals: &[&str],
        uid: &str,
    ) -> Result<Vec<CalendarObject>, Error>;

    // read_only refers to objects, metadata may still be updated
    fn is_read_only(&self, cal_id: &str) -> bool;
}

#[async_trait]
pub trait CalendarWriteStore: Send + Sync + 'static {
    async fn update_calendar(
        &self,
        principal: &str,
        id: &str,
        calendar: Calendar,
    ) -> Result<(), Error>;
    async fn insert_calendar(&self, calendar: Calendar) -> Result<(), Error>;
    async fn delete_calendar(
        &self,
        principal: &str,
        name: &str,
        use_trashbin: bool,
    ) -> Result<(), Error>;
    async fn restore_calendar(&self, principal: &str, name: &str) -> Result<(), Error>;
    async fn import_calendar(
        &self,
        calendar: Calendar,
        objects: Vec<CalendarObject>,
        merge_existing: bool,
    ) -> Result<(), Error>;

    async fn put_objects(
        &self,
        principal: &str,
        cal_id: &str,
        objects: Vec<(String, CalendarObject)>,
        overwrite: bool,
    ) -> Result<(), Error>;
    async fn put_object(
        &self,
        principal: &str,
        cal_id: &str,
        object_id: &str,
        object: CalendarObject,
        overwrite: bool,
    ) -> Result<(), Error> {
        self.put_objects(
            principal,
            cal_id,
            vec![(object_id.to_owned(), object)],
            overwrite,
        )
        .await
    }
    /// Replaces the text `old` of an object, live or in the trash (`deleted`), where it
    /// stays. [`Error::Changed`] when the object holds something else by now.
    async fn replace_object(
        &self,
        principal: &str,
        cal_id: &str,
        object_id: &str,
        object: CalendarObject,
        old: &str,
        deleted: bool,
    ) -> Result<(), Error>;
    /// Does all of `edits`, or none: [`Error::Changed`] when an object is no longer as one
    /// of them says.
    async fn write_all(&self, edits: Vec<ObjectEdit>) -> Result<(), Error>;
    async fn delete_object(
        &self,
        principal: &str,
        cal_id: &str,
        object_id: &str,
        use_trashbin: bool,
    ) -> Result<(), Error>;
    async fn restore_object(
        &self,
        principal: &str,
        cal_id: &str,
        object_id: &str,
    ) -> Result<(), Error>;
}

#[async_trait]
pub trait CalendarStorePruneDeleted: Send + Sync + 'static {
    /// Removes all calendars marked for deletion before specified date
    async fn prune_deleted_calendars(&self, before: NaiveDate) -> Result<(), Error>;

    /// Removes all objects marked for deletion before specified date
    async fn prune_deleted_objects(&self, before: NaiveDate) -> Result<(), Error>;
}

pub trait CalendarStore:
    CalendarReadStore + CalendarWriteStore + CalendarStorePruneDeleted
{
}

impl<T: CalendarReadStore + CalendarWriteStore + CalendarStorePruneDeleted> CalendarStore for T {}
