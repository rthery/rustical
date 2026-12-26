//! What the contacts pages ask of Diarium's address books. See Lific PEN-DOC-27.

use std::sync::Arc;

use chrono::NaiveDateTime;
use penates_ui::Lang;
use serde::{Deserialize, Serialize};

pub use penates_core::auth::User;
pub use penates_core::words::How;

/// The address books as the pages use them, put in the extensions of their requests.
pub type Shared = Arc<dyn Contacts>;

/// Why something was not done, said on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The person has no such contact or address book, or it is gone.
    Gone,
    /// Another app or person changed it since the page was read.
    Changed,
    NoBook,
    Unreadable,
    Name,
    Text,
    Email,
    Phone,
    Birthday,
    Many,
    Photo,
    Group,
    GroupTaken,
    Merge,
    File,
    Undo,
    /// Something in the request that the page never sends.
    Request,
    Internal,
}

impl Why {
    /// Whether opening the contact again can help.
    #[must_use]
    pub const fn is_conflict(self) -> bool {
        matches!(self, Self::Changed)
    }

    #[must_use]
    pub const fn text(self, l: Lang) -> &'static str {
        let (en, fr) = match self {
            Self::Gone => (
                "This contact is no longer there.",
                "Ce contact n'existe plus.",
            ),
            Self::Changed => (
                "It was changed on another device since you opened it. Nothing was saved: open it again.",
                "Il a été modifié sur un autre appareil depuis que tu l'as ouvert. Rien n'est enregistré : rouvre-le.",
            ),
            Self::NoBook => (
                "You have no address book yet. Add one first.",
                "Tu n'as pas encore de carnet d'adresses. Ajoutes-en un d'abord.",
            ),
            Self::Unreadable => (
                "This contact can't be read here. Change it in the app that made it.",
                "Ce contact est illisible ici. Modifie-le dans l'application qui l'a créé.",
            ),
            Self::Name => (
                "Give a name, a company, an email or a phone number.",
                "Indique un nom, une société, un email ou un numéro.",
            ),
            Self::Text => ("A text is too long.", "Un texte est trop long."),
            Self::Email => ("Check the email addresses.", "Vérifie les adresses email."),
            Self::Phone => ("Check the phone numbers.", "Vérifie les numéros."),
            Self::Birthday => ("Check the birthday.", "Vérifie l'anniversaire."),
            Self::Many => ("That's too many at once.", "C'est trop à la fois."),
            Self::Photo => (
                "This photo can't be used. Choose a JPEG or PNG picture.",
                "Cette photo ne convient pas. Choisis une image JPEG ou PNG.",
            ),
            Self::Group => ("Give the group a name.", "Donne un nom au groupe."),
            Self::GroupTaken => (
                "There is already a group with this name.",
                "Un groupe porte déjà ce nom.",
            ),
            Self::Merge => (
                "These two can't be merged. They must be two contacts of the same person's address books.",
                "Ces deux-là ne peuvent pas être fusionnés. Il faut deux contacts des carnets d'une même personne.",
            ),
            Self::File => (
                "No contact could be read in this file. Choose a .vcf file.",
                "Aucun contact lisible dans ce fichier. Choisis un fichier .vcf.",
            ),
            Self::Undo => (
                "This can't be undone any more.",
                "Ça ne peut plus être annulé.",
            ),
            Self::Request | Self::Internal => (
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

pub type Result<T> = std::result::Result<T, Why>;

/// What an address or number is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Home,
    Work,
    Mobile,
    Other,
}

impl Kind {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Work => "work",
            Self::Mobile => "mobile",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Address {
    pub street: String,
    pub code: String,
    pub town: String,
    pub country: String,
    /// Not in the form: kept.
    #[serde(skip)]
    pub region: String,
    /// Post box and the rest of the street. Not in the form: kept.
    #[serde(skip)]
    pub more: String,
}

impl Address {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.street.is_empty()
            && self.code.is_empty()
            && self.town.is_empty()
            && self.country.is_empty()
            && self.region.is_empty()
            && self.more.is_empty()
    }

    /// On one line, as it is written on an envelope.
    #[must_use]
    pub fn line(&self) -> String {
        let town = format!("{} {}", self.code, self.town);
        [
            self.more.as_str(),
            &self.street,
            town.trim(),
            &self.region,
            &self.country,
        ]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
        .replace('\n', ", ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Birthday {
    #[serde(default)]
    pub year: Option<i32>,
    pub month: u32,
    pub day: u32,
}

/// An address book the person can see and change.
#[derive(Debug, Clone)]
pub struct Book {
    /// `owner/name`.
    pub id: String,
    pub name: String,
    /// The group it belongs to, `None` for the person's own.
    pub group: Option<String>,
}

/// The person's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prefs {
    /// Sorted by last name instead of first name.
    pub by_last: bool,
    /// Where new contacts go; empty for the first book.
    pub book: String,
}

/// Which contact.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    #[serde(rename = "c")]
    pub book: String,
    #[serde(rename = "o")]
    pub object: String,
}

/// A contact in a list.
#[derive(Debug, Clone)]
pub struct Person {
    pub at: Ref,
    pub tag: String,
    pub name: String,
    /// The letter it is under, `#` for none.
    pub letter: char,
    pub emails: Vec<String>,
    pub phones: Vec<String>,
    pub org: String,
    pub job: String,
    pub groups: Vec<String>,
    pub birthday: Option<Birthday>,
    pub photo: bool,
    pub star: bool,
}

/// A group and how many people are in it.
#[derive(Debug, Clone)]
pub struct Group {
    /// Names it in an address, and says nothing of its name.
    pub id: String,
    pub name: String,
    pub count: usize,
}

/// All the person's contacts, sorted.
#[derive(Debug, Default)]
pub struct People {
    pub list: Vec<Person>,
    pub groups: Vec<Group>,
}

/// A value of a contact opened.
#[derive(Debug, Clone)]
pub struct Item<T> {
    /// Its place in the contact, for [`Value::at`].
    pub at: usize,
    pub kind: Kind,
    /// The name another app gave it, said instead of the kind.
    pub label: Option<String>,
    pub value: T,
}

/// A field no form shows.
#[derive(Debug, Clone)]
pub struct Other {
    /// Its name in the vCard.
    pub name: String,
    pub text: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Detail {
    pub person: Person,
    pub first: String,
    pub last: String,
    /// The name it is shown with, when it is not made of the first and last name.
    pub own_name: Option<String>,
    pub departments: Vec<String>,
    pub emails: Vec<Item<String>>,
    pub phones: Vec<Item<String>>,
    pub addresses: Vec<Item<Address>>,
    /// A birthday the form can't show, as it is written.
    pub odd_birthday: Option<String>,
    pub note: String,
    pub others: Vec<Other>,
}

/// An address, number or place given to a contact.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Value<T> {
    /// The one it changes, or none for a new one.
    #[serde(default)]
    pub at: Option<usize>,
    /// Left out: stays as it is.
    #[serde(default)]
    pub kind: Option<Kind>,
    pub value: T,
}

/// A new contact, or a change of one: a field left out stays.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Save {
    /// The contact to change with its version, or none for a new one.
    pub contact: Option<Ref>,
    pub tag: String,
    /// The address book to put it in.
    pub book: Option<String>,
    pub first: Option<String>,
    pub last: Option<String>,
    /// The name it is shown with, empty for the one made of the first and last name.
    pub shown: Option<String>,
    pub org: Option<String>,
    pub job: Option<String>,
    pub note: Option<String>,
    pub emails: Option<Vec<Value<String>>>,
    pub phones: Option<Vec<Value<String>>>,
    pub addresses: Option<Vec<Value<Address>>>,
    /// `null` for none.
    #[serde(deserialize_with = "given")]
    pub birthday: Option<Option<Birthday>>,
    pub groups: Option<Vec<String>>,
    /// A JPEG or PNG picture in base64, `null` for none.
    #[serde(deserialize_with = "given")]
    pub photo: Option<Option<String>>,
}

#[allow(clippy::option_option, reason = "left out and null differ")]
fn given<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<Option<Option<T>>, D::Error> {
    Option::deserialize(d).map(Some)
}

/// What a change did.
#[derive(Debug, Clone, Default)]
pub struct Done {
    /// Names the change for [`Contacts::undo`].
    pub undo: Option<String>,
    pub contact: Option<Ref>,
    /// The id of the group it made or changed.
    pub group: Option<String>,
}

/// Why two contacts look like one person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alike {
    Phone,
    Email,
    Name,
}

#[derive(Debug, Clone)]
pub struct Double {
    pub why: Alike,
    pub one: Person,
    pub two: Person,
}

/// Two contacts to make one of, as the person saw them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merge {
    /// The one that stays.
    pub one: Ref,
    pub one_tag: String,
    pub two: Ref,
    pub two_tag: String,
    /// It takes the name of the other.
    #[serde(default)]
    pub second_name: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Imported {
    pub added: usize,
    /// There already.
    pub known: usize,
    pub unreadable: usize,
    pub undo: Option<String>,
}

/// A contact in the trash.
#[derive(Debug, Clone)]
pub struct Trashed {
    pub at: Ref,
    pub name: String,
    pub deleted: NaiveDateTime,
}

/// A photo as it is in the contact, with the type its bytes tell.
#[derive(Debug, Clone)]
pub struct Photo {
    pub mime: &'static str,
    /// The version of its contact.
    pub tag: String,
    pub bytes: Vec<u8>,
}

/// Every call checks what `user` may see and change.
#[async_trait::async_trait]
pub trait Contacts: Send + Sync {
    async fn books(&self, user: &User) -> Result<Vec<Book>>;
    async fn prefs(&self, user: &User) -> Result<Prefs>;
    async fn set_prefs(&self, user: &User, prefs: Prefs) -> Result<()>;
    async fn people(&self, user: &User) -> Result<People>;
    /// The people of [`Contacts::people`] who match.
    /// The best first, and the words they are for.
    async fn search(&self, user: &User, query: &str) -> Result<(Vec<Person>, How)>;
    async fn open(&self, user: &User, contact: &Ref) -> Result<Detail>;
    /// `None` when the contact is still at version `seen`.
    async fn photo(&self, user: &User, contact: &Ref, seen: &str) -> Result<Option<Photo>>;
    async fn save(&self, user: &User, save: Save) -> Result<Done>;
    /// Puts contacts in the trash.
    async fn delete(&self, user: &User, contacts: &[Ref]) -> Result<Done>;
    async fn undo(&self, user: &User, change: &str) -> Result<()>;
    /// A favorite of `user` alone.
    async fn set_star(&self, user: &User, contact: &Ref, on: bool) -> Result<()>;
    /// Puts people in a group, which is made when there is none, or takes them out of it.
    async fn set_group(&self, user: &User, contacts: &[Ref], group: &str, on: bool)
    -> Result<Done>;
    /// Renames a group, or deletes it and keeps its people (`None`).
    async fn change_group(&self, user: &User, group: &str, new: Option<&str>) -> Result<Done>;
    async fn doubles(&self, user: &User) -> Result<Vec<Double>>;
    /// Says that two contacts are not one person, or takes it back.
    async fn set_apart(&self, user: &User, one: &Ref, two: &Ref, apart: bool) -> Result<()>;
    async fn merge(&self, user: &User, pairs: &[Merge]) -> Result<Done>;
    /// Adds the contacts of a `.vcf` file to `book`. Those it has already stay as they are.
    async fn import(&self, user: &User, book: &str, vcf: &str) -> Result<Imported>;
    /// One contact, or all of them, as a `.vcf` file.
    async fn export(&self, user: &User, contact: Option<&Ref>) -> Result<String>;
    async fn trash(&self, user: &User) -> Result<Vec<Trashed>>;
    async fn restore(&self, user: &User, contact: &Ref) -> Result<()>;
}

/// Whether two numbers are one, written with its country or without.
#[must_use]
pub fn same_number(a: &str, b: &str) -> bool {
    let digits = |n: &str| -> String { n.chars().filter(char::is_ascii_digit).collect() };
    let (x, y) = (digits(a), digits(b));
    let at_home = |far: &str, far_digits: &str, near: &str| {
        let far = far.trim_start().starts_with('+') || far_digits.starts_with("00");
        let near = near.strip_prefix('0').filter(|n| !n.starts_with('0'));
        far && near.is_some_and(|n| n.len() >= 8 && far_digits.ends_with(n))
    };
    // 1-800-FLOWERS, *123# and an extension are more than their digits.
    let more = |n: &str| -> String {
        let is_more = |c: &char| c.is_alphabetic() || matches!(c, '*' | '#');
        n.chars()
            .filter(is_more)
            .flat_map(char::to_lowercase)
            .collect()
    };
    !x.is_empty() && (x == y || at_home(a, &x, &y) || at_home(b, &y, &x)) && more(a) == more(b)
}
