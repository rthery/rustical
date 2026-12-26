//! What the calendar pages ask of Diarium's calendars. See Lific PEN-DOC-27.

use std::sync::Arc;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use chrono_tz::Tz;
use penates_ui::Lang;
use serde::{Deserialize, Serialize};

pub use penates_core::auth::User;
pub use penates_core::words::How;

/// The calendars as the pages use them, put in the extensions of their requests.
pub type Shared = Arc<dyn Agenda>;

/// Why something was not done, said on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The person has no such calendar or event, or it is gone.
    Gone,
    /// Another app or person changed it since the page was read.
    Changed,
    /// It changed since the person saw what the guests would get.
    Unseen,
    /// The calendar cannot be changed here.
    ReadOnly,
    /// Someone else organizes the event.
    Organizer,
    Unreadable,
    Large,
    Rule,
    Zone,
    SomeDates,
    OneRule,
    OneKind,
    OneCalendar,
    /// Dates changed or removed one by one would be lost.
    Dates,
    NoDate,
    /// The new day is missing from some months that had a date.
    Fewer,
    Often,
    Time,
    Order,
    Long,
    Text,
    Guests,
    Mailbox,
    Mail,
    /// The mail may have left or not.
    MailUnsure,
    /// The answer left but the event was not saved.
    NotKept,
    Undo,
    Internal,
}

impl Why {
    /// Whether opening the event again can help.
    #[must_use]
    pub const fn is_conflict(self) -> bool {
        matches!(self, Self::Changed | Self::Unseen)
    }

    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub const fn text(self, l: Lang) -> &'static str {
        let (en, fr) = match self {
            Self::Gone => (
                "This event is no longer there.",
                "Cet événement n'existe plus.",
            ),
            Self::Changed => (
                "This event changed meanwhile, so nothing was saved. Open it again to see it as it is now.",
                "Cet événement a changé entre-temps, rien n'a donc été enregistré. Rouvre-le pour le voir tel qu'il est.",
            ),
            Self::Unseen => (
                "This event changed meanwhile, so nothing was sent. Open it again to see it as it is now.",
                "Cet événement a changé entre-temps, rien n'a donc été envoyé. Rouvre-le pour le voir tel qu'il est.",
            ),
            Self::ReadOnly => (
                "Nobody can change this calendar here.",
                "Personne ne peut modifier cet agenda ici.",
            ),
            Self::Organizer => (
                "Someone else organizes this event, so only they can change it.",
                "Quelqu'un d'autre organise cet événement, et peut seul le modifier.",
            ),
            Self::Unreadable => (
                "Part of this event can't be read here. Change it in the app that made it.",
                "Une partie de cet événement est illisible ici. Modifie-le dans l'application qui l'a créé.",
            ),
            Self::Large => (
                "This event is too big to be changed here.",
                "Cet événement est trop gros pour être modifié ici.",
            ),
            Self::Rule => (
                "It repeats in a way that can't be changed like this here. Change it in the app that made it.",
                "Sa répétition ne peut pas être modifiée ainsi ici. Modifie-le dans l'application qui l'a créé.",
            ),
            Self::Zone => (
                "Its time zone isn't known here. Change it in the app that made it.",
                "Son fuseau horaire est inconnu ici. Modifie-le dans l'application qui l'a créé.",
            ),
            Self::SomeDates => (
                "You have only some dates of this series, so they can't be changed here.",
                "Tu n'as que certaines dates de cette série, elles ne peuvent donc pas être modifiées ici.",
            ),
            Self::OneRule => (
                "To change how it repeats, choose the next ones or the whole series.",
                "Pour changer la répétition, choisis les suivantes ou toute la série.",
            ),
            Self::OneKind => (
                "One date can't become all day, or stop being so. Choose the whole series.",
                "Une seule date ne peut pas passer en journée entière, ni l'inverse. Choisis toute la série.",
            ),
            Self::OneCalendar => (
                "Only the whole series can go to another calendar.",
                "Seule la série entière peut changer d'agenda.",
            ),
            Self::Dates => (
                "Some dates were changed or removed one by one, and this would lose them. Change one date, or the time only.",
                "Des dates ont été modifiées ou supprimées une par une, et seraient perdues. Modifie une seule date, ou seulement l'heure.",
            ),
            Self::NoDate => (
                "It would never take place with this repeat.",
                "Il n'aurait jamais lieu avec cette répétition.",
            ),
            Self::Fewer => (
                "Not every month has this day, so some dates would be lost. Choose a day up to the 28th, or change this date only.",
                "Ce jour n'existe pas tous les mois, donc des dates seraient perdues. Choisis un jour jusqu'au 28, ou modifie seulement cette date.",
            ),
            Self::Often => (
                "An event repeats every hour at most.",
                "Un événement se répète au plus toutes les heures.",
            ),
            Self::Time => (
                "Check the date and the time.",
                "Vérifie la date et l'heure.",
            ),
            Self::Order => (
                "The end must be after the start.",
                "La fin doit être après le début.",
            ),
            Self::Long => (
                "An event lasts a year at most.",
                "Un événement dure un an au plus.",
            ),
            Self::Text => ("A text is too long.", "Un texte est trop long."),
            Self::Guests => (
                "Check the addresses of the guests. Yours isn't one of them.",
                "Vérifie les adresses des invités. La tienne n'en fait pas partie.",
            ),
            Self::Mailbox => (
                "Connect your mail account first, in Mail.",
                "Connecte d'abord ton compte mail, dans Mail.",
            ),
            Self::Mail => (
                "The mail was not sent. Try again later.",
                "Le mail n'est pas parti. Réessaie plus tard.",
            ),
            Self::MailUnsure => (
                "The mail may have left or not. Look in your sent mail first: if you send it again, some may get it twice.",
                "Le mail est peut-être parti. Regarde d'abord dans tes mails envoyés : si tu le renvoies, certains le recevront peut-être deux fois.",
            ),
            Self::NotKept => (
                "Your answer was sent, but the event could not be saved. Don't answer again.",
                "Ta réponse est partie, mais l'événement n'a pas pu être enregistré. Ne réponds pas une seconde fois.",
            ),
            Self::Undo => (
                "This can't be undone any more.",
                "Ça ne peut plus être annulé.",
            ),
            Self::Internal => (
                "That didn't work. Try again.",
                "Ça n'a pas marché. Réessaie.",
            ),
        };
        match l {
            Lang::En => en,
            Lang::Fr => fr,
        }
    }
}

/// How the pages draw a calendar: never by a color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shade {
    Solid,
    Mid,
    Line,
    Hatch,
    Dots,
    Soft,
}

impl Shade {
    pub const ALL: [Self; 6] = [
        Self::Solid,
        Self::Mid,
        Self::Line,
        Self::Hatch,
        Self::Dots,
        Self::Soft,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Mid => "mid",
            Self::Line => "line",
            Self::Hatch => "hatch",
            Self::Dots => "dots",
            Self::Soft => "soft",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// The icons a calendar can have.
pub const ICONS: [&str; 12] = [
    "user",
    "house",
    "briefcase",
    "graduation-cap",
    "dumbbell",
    "cake",
    "heart-pulse",
    "users",
    "gift",
    "book-open",
    "soup",
    "star",
];

/// A calendar of events the person can see.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct Cal {
    /// `owner/name`.
    pub id: String,
    pub name: String,
    /// The group it belongs to, `None` for the person's own.
    pub group: Option<String>,
    pub read_only: bool,
    pub subscription: bool,
    pub birthdays: bool,
    pub icon: &'static str,
    pub shade: Shade,
    /// Not ticked: its events are not shown.
    pub hidden: bool,
}

/// The person's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prefs {
    /// 0 for Monday, 5 for Saturday, 6 for Sunday.
    pub week_start: u8,
    pub week_numbers: bool,
    /// Minutes of a new event.
    pub length: u16,
    /// Minutes before a new event with a time.
    pub reminder: Option<u16>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            week_start: 0,
            week_numbers: true,
            length: 60,
            reminder: Some(15),
        }
    }
}

impl Prefs {
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        matches!(self.week_start, 0 | 5 | 6)
            && self.length >= 5
            && self.length <= 1440
            && match self.reminder {
                Some(m) => m <= 10080,
                None => true,
            }
    }
}

/// One date of an event. Times are those of [`Agenda::zone`].
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct Date {
    /// Its calendar in the list given.
    pub cal: usize,
    pub object: String,
    /// Which date of a series; empty for an event with one.
    pub key: String,
    /// The version of the event.
    pub tag: String,
    pub title: String,
    pub place: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    /// First and last day, for all day.
    pub days: Option<(NaiveDate, NaiveDate)>,
    pub repeats: bool,
    /// Whether it may be moved here; what the event itself allows is known when opened.
    pub movable: bool,
    /// Cancelled, or refused by the person.
    pub off: bool,
    /// Not answered, or answered with maybe.
    pub unsure: bool,
}

impl Date {
    /// The first and last day it is on. One that ends at midnight ends the day before.
    #[must_use]
    pub fn on(&self) -> (NaiveDate, NaiveDate) {
        if let Some(days) = self.days {
            return days;
        }
        let (first, mut last) = (self.start.date(), self.end.date());
        if last > first && self.end.time() == NaiveTime::MIN {
            last = last.pred_opt().unwrap_or(last);
        }
        (first, last)
    }

    /// Shown with the events of the whole day.
    #[must_use]
    pub fn is_long(&self) -> bool {
        self.days.is_some() || (self.end - self.start).num_hours() >= 24
    }
}

/// The dates of a range, and whether some were left out.
#[derive(Debug, Default)]
pub struct Dates {
    pub list: Vec<Date>,
    pub more: bool,
    /// Of a search: the words these are for.
    pub how: How,
}

/// Which event, and which date of it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    #[serde(rename = "c")]
    pub cal: String,
    #[serde(rename = "o")]
    pub object: String,
    #[serde(rename = "k", default)]
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    Maybe,
    No,
    Waiting,
}

#[derive(Debug, Clone)]
pub struct Guest {
    pub name: String,
    pub address: String,
    pub answer: Answer,
    pub organizer: bool,
    pub me: bool,
}

/// How a series repeats, for the sentences and the form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repeat {
    pub every: Every,
    pub interval: u32,
    /// 0 for Monday.
    pub weekdays: Vec<u8>,
    /// Which weekday of the month, -1 for the last one, instead of the same day.
    pub nth: Option<i8>,
    pub until: Option<NaiveDate>,
    pub count: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    #[default]
    Day,
    Week,
    Month,
    Year,
    /// More than the pages can say.
    Other,
}

/// An event opened.
#[derive(Debug, Clone)]
pub struct Detail {
    /// Its title and place are cut to what a list shows.
    pub date: Date,
    pub title: String,
    pub place: String,
    pub note: String,
    /// The zone it was written in, when it is another one than the pages'.
    pub zone: Option<Tz>,
    pub link: Option<String>,
    pub repeat: Option<Repeat>,
    pub reminders: Vec<i64>,
    /// Reminders of another kind, kept as they are.
    pub other_reminders: usize,
    pub free: bool,
    pub guests: Vec<Guest>,
    /// Who organizes it, when it is someone else.
    pub organizer: Option<String>,
    /// The address it was mailed from, when it is not the organizer's.
    pub sent_by: Option<String>,
    pub unverified: bool,
    /// Why it cannot be changed.
    pub locked: Option<Why>,
    /// Whether it can be deleted all the same.
    pub deletable: bool,
    /// Guests who were not told about it as it is.
    pub untold: usize,
    /// What a mail to them would say, for [`Mail::tag`].
    pub version: String,
}

/// Which dates a change is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    One,
    Next,
    #[default]
    All,
}

/// How the form says that an event repeats.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeats {
    pub every: Every,
    #[serde(default)]
    pub interval: Option<u32>,
    #[serde(default)]
    pub weekdays: Vec<u8>,
    #[serde(default)]
    pub same_weekday: bool,
    #[serde(default)]
    pub until: Option<NaiveDate>,
    #[serde(default)]
    pub count: Option<u32>,
}

/// The time given to an event, in the pages' zone.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Times {
    pub all_day: bool,
    pub first: NaiveDate,
    pub last: NaiveDate,
    /// Minutes of the day.
    #[serde(default)]
    pub from: u16,
    #[serde(default)]
    pub to: u16,
}

/// A new event, or a change of one: a field left out stays.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    /// The event to change with its version, or none for a new one.
    #[serde(default)]
    pub event: Option<Ref>,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub scope: Scope,
    /// The calendar to put it in.
    #[serde(default)]
    pub cal: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub place: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub times: Option<Times>,
    /// `null` for an event that does not repeat.
    #[serde(default, deserialize_with = "given")]
    pub repeat: Option<Option<Repeats>>,
    #[serde(default)]
    pub reminders: Option<Vec<i64>>,
    #[serde(default)]
    pub free: Option<bool>,
    #[serde(default)]
    pub guests: Option<Vec<String>>,
}

#[allow(clippy::option_option, reason = "left out and null differ")]
fn given<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<Repeats>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// An event whose guests may be told about a change.
#[derive(Debug, Clone, Serialize)]
pub struct Tell {
    pub c: String,
    pub o: String,
    /// For [`Mail::tag`].
    pub tag: String,
    /// It is off: they get a cancellation.
    pub cancelled: bool,
    pub guests: Vec<String>,
}

/// A mail to guests that the person asked for.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mail {
    pub event: Ref,
    /// What the event said when the person was asked.
    pub tag: String,
    /// Names this request: asked again, it does not leave again.
    pub send: String,
    #[serde(default)]
    pub cancelled: bool,
    pub guests: Vec<String>,
}

/// What a change did.
#[derive(Debug, Clone, Default)]
pub struct Done {
    /// Names the change for [`Agenda::undo`].
    pub undo: Option<String>,
    pub tell: Vec<Tell>,
    pub event: Option<Ref>,
}

/// An invitation from the mail that waits for an answer.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct Invitation {
    pub id: String,
    pub title: String,
    pub place: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub days: Option<(NaiveDate, NaiveDate)>,
    pub repeats: bool,
    pub from: String,
    pub address: String,
    /// Who mailed it, when it is not the organizer.
    pub sent_by: Option<String>,
    /// The mail came from there for sure.
    pub verified: bool,
    pub answerable: bool,
    /// The person has it already and it changes.
    pub changes: bool,
    /// What is on at the same time.
    pub meets: Option<String>,
}

#[derive(Debug, Default)]
pub struct Invitations {
    pub open: Vec<Invitation>,
    /// Some mail could not be read.
    pub partial: bool,
}

/// What a search looks through.
#[derive(Debug, Clone, Default)]
pub struct Search {
    pub words: String,
    pub cal: Option<String>,
    /// Before today instead of from today.
    pub past: bool,
}

pub type Result<T> = std::result::Result<T, Why>;

/// Every call checks what `user` may see and change.
#[async_trait::async_trait]
pub trait Agenda: Send + Sync {
    /// Whether invitations go through the mail service.
    fn has_mail(&self) -> bool;
    /// Where the days and times of the pages are.
    async fn zone(&self, user: &User) -> Result<Tz>;
    async fn calendars(&self, user: &User) -> Result<Vec<Cal>>;
    async fn prefs(&self, user: &User) -> Result<Prefs>;
    async fn set_prefs(&self, user: &User, prefs: Prefs) -> Result<()>;
    /// The icon and shade `user` sees `cal` with.
    async fn set_look(&self, user: &User, cal: &str, icon: &str, shade: Shade) -> Result<()>;
    /// Hides the calendars `hidden` and shows the others.
    async fn set_hidden(&self, user: &User, hidden: &[String]) -> Result<()>;
    /// The dates from `first` to `last` in the calendars of `cals` that are shown.
    async fn dates(
        &self,
        user: &User,
        cals: &[Cal],
        first: NaiveDate,
        last: NaiveDate,
    ) -> Result<Dates>;
    async fn search(&self, user: &User, cals: &[Cal], search: Search) -> Result<Dates>;
    async fn open(&self, user: &User, cals: &[Cal], event: &Ref) -> Result<Detail>;
    async fn save(&self, user: &User, save: Save) -> Result<Done>;
    async fn delete(&self, user: &User, event: &Ref, tag: &str, scope: Scope) -> Result<Done>;
    async fn undo(&self, user: &User, change: &str) -> Result<()>;
    /// Mails the guests of `event`, as the person asked.
    async fn tell(&self, user: &User, mail: &Mail) -> Result<()>;
    async fn invitations(&self, user: &User) -> Result<Invitations>;
    /// How many invitations wait, without what is on at the same time.
    async fn waiting(&self, user: &User) -> Result<usize>;
    /// Mails the answer and puts the event in `cal`. `send` is as in [`Mail::send`]. `again`
    /// also takes an invitation that was answered already.
    async fn answer(
        &self,
        user: &User,
        invitation: &str,
        cal: &str,
        answer: Answer,
        send: &str,
        again: bool,
    ) -> Result<()>;
    /// Names and addresses of contacts that match.
    async fn people(&self, user: &User, query: &str) -> Result<Vec<(String, String)>>;
}
