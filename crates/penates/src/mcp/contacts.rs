//! The address books behind the contacts pages. See Lific PEN-DOC-27.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use penates_core::words::{How, Query};
use rusqlite::{OptionalExtension as _, params};
use rustical_ical::AddressObject;
use rustical_store::auth::{AuthenticationProvider, Principal};
use rustical_store::{
    Addressbook, AddressbookStore, CalendarStore, CombinedCalendarStore, Edit, ObjectEdit,
    PrefixedCalendarStore,
};
use sha2::{Digest as _, Sha256};
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use super::card::{Card, Entry, Image};
use super::meaning::{Texts, find};
use super::{MAX_TEXT, MAX_TITLE, ToolError, Tools, digits, email_arg, phone_arg};
use crate::Penates;
use crate::contacts::{
    Address, Alike, Book, Contacts, Detail, Done, Double, Group, Imported, Item, Kind, Merge,
    Other, People, Person, Photo, Prefs, Ref, Result, Save, Shared, Trashed, User, Value, Why,
};

/// Per person: favorites, settings, and pairs that are not one person.
pub const SCHEMA: &str = "
CREATE TABLE contact_star (
    user_id INTEGER NOT NULL,
    book TEXT NOT NULL,
    object TEXT NOT NULL,
    PRIMARY KEY (user_id, book, object)
) STRICT, WITHOUT ROWID;
CREATE TABLE contact_prefs (
    user_id INTEGER PRIMARY KEY,
    by_last INTEGER NOT NULL,
    book TEXT NOT NULL
) STRICT;
CREATE TABLE contact_apart (
    user_id INTEGER NOT NULL,
    one TEXT NOT NULL,
    two TEXT NOT NULL,
    PRIMARY KEY (user_id, one, two)
) STRICT, WITHOUT ROWID;
CREATE TABLE contact_key (key BLOB NOT NULL) STRICT;
INSERT INTO contact_key VALUES (randomblob(32));
";

/// Values of one kind in a contact, unless it has more already.
const MAX_VALUES: usize = 20;
const MAX_GROUPS: usize = 50;
const MAX_GROUP: usize = 100;
/// Contacts changed at once.
const MAX_CHANGED: usize = 2000;
const MAX_PAIRS: usize = 50;
/// Contacts of one file.
const MAX_IMPORT: usize = 5000;
const MAX_TRASH: usize = 200;
/// Bytes of a new photo and pixels of its sides.
const MAX_PHOTO: usize = 400 * 1024;
const MAX_PHOTO_SIDE: u32 = 2048;
/// Contacts with the same number that may still be one person: more is a switchboard.
const MAX_SAME: usize = 4;
/// Changes that can be undone, per person, and what they hold.
const MAX_UNDO: usize = 10;
const MAX_UNDO_BYTES: usize = 8 << 20;
/// Address books kept read.
const MAX_KNOWN: usize = 32;

/// A contact as the lists need it.
struct Found {
    person: Person,
    uid: Option<String>,
    /// What it is sorted by, by first and by last name.
    keys: [String; 2],
    /// What else a search looks through, one on each line.
    more: String,
}

/// A group that is an object of its own.
struct GroupCard {
    object: String,
    name: String,
    members: Vec<String>,
}

/// An address book as it was at `token`.
struct Known {
    token: i64,
    topic: String,
    people: Vec<Found>,
    groups: Vec<GroupCard>,
    uids: HashSet<String>,
}

impl Known {
    /// Whether groups are objects here: iPhones, and Android when it is set so.
    fn has_group_cards(&self) -> bool {
        !self.groups.is_empty() && self.people.iter().all(|f| f.person.groups.is_empty())
    }

    fn groups_of(&self, uid: Option<&str>) -> impl Iterator<Item = &GroupCard> {
        self.groups
            .iter()
            .filter(move |g| uid.is_some_and(|u| g.members.iter().any(|m| m == u)))
    }
}

/// How one object is put back.
enum Back {
    /// It was not there: the one with this version goes to the trash.
    Trash(String),
    /// It is in the trash.
    Restore,
    /// This text, over the one with this version.
    Replace(String, String),
}

struct Undoable {
    id: String,
    size: usize,
    steps: Vec<(Ref, Back)>,
}

/// Objects being changed, each read once.
#[derive(Default)]
struct Batch {
    list: Vec<Changing>,
}

struct Changing {
    at: Ref,
    /// Its text now, `None` for a new one.
    before: Option<String>,
    card: Card,
    trash: bool,
}

impl Batch {
    fn add(&mut self, at: Ref, card: Card) -> usize {
        self.list.push(Changing {
            at,
            before: None,
            card,
            trash: false,
        });
        self.list.len() - 1
    }
}

struct Pages<AP: AuthenticationProvider, AS> {
    tools: Tools<AP, AS>,
    undo: Mutex<HashMap<i64, VecDeque<Undoable>>>,
    known: Mutex<HashMap<String, Arc<Known>>>,
    /// What the ids of groups are made with.
    key: OnceLock<Vec<u8>>,
}

impl<AP: AuthenticationProvider> Penates<AP> {
    /// The address books for the pages, over `RustiCal`'s stores.
    pub fn contacts<AS, CS>(self: &Arc<Self>, addr_store: Arc<AS>, cal_store: Arc<CS>) -> Shared
    where
        AS: AddressbookStore + PrefixedCalendarStore,
        CS: CalendarStore,
    {
        Arc::new(Pages {
            tools: Tools {
                penates: Arc::clone(self),
                cal: CombinedCalendarStore::new(cal_store).with_store(Arc::clone(&addr_store)),
                addr: addr_store,
            },
            undo: Mutex::default(),
            known: Mutex::default(),
            key: OnceLock::new(),
        })
    }
}

fn why(e: ToolError) -> Why {
    match e {
        ToolError::NotFound | ToolError::Forbidden => Why::Gone,
        ToolError::Invalid(_) => Why::Request,
        ToolError::Internal(e) => {
            tracing::error!(error = %e, "contacts page failed");
            Why::Internal
        }
    }
}

fn store(e: rustical_store::Error) -> Why {
    match e {
        rustical_store::Error::Changed | rustical_store::Error::AlreadyExists => Why::Changed,
        e => why(super::store_err(e)),
    }
}

fn database(e: impl std::fmt::Display) -> Why {
    tracing::error!(error = %e, "contacts settings failed");
    Why::Internal
}

fn tag(object: &AddressObject) -> String {
    let etag = object.get_etag();
    etag.trim_matches('"').chars().take(24).collect()
}

fn book_id(book: &Addressbook) -> String {
    format!("{}/{}", book.principal, book.id)
}

/// A value to write: the line it is on, its kind when changed, and itself.
type Line<T> = (Option<usize>, Option<Kind>, T);

/// `text` in small letters without accents.
fn fold(text: &str) -> String {
    text.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

/// The words of a name, folded.
fn name_words(name: &str) -> Vec<String> {
    fold(name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn said(value: &str, max: usize, multiline: bool) -> Result<String> {
    super::text(value, "text", max, multiline).map_err(|_| Why::Text)
}

fn group_name(name: &str) -> Result<String> {
    let name = said(name, MAX_GROUP, false).map_err(|_| Why::Group)?;
    if name.is_empty() {
        return Err(Why::Group);
    }
    Ok(name)
}

/// Names a group in an address: nobody can tell its name from it.
fn group_id(key: &[u8], user: i64, name: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(key);
    hash.update(user.to_be_bytes());
    hash.update(name);
    hash.finalize()[..9]
        .iter()
        .fold(String::new(), |id, b| format!("{id}{b:02x}"))
}

/// Text of a contact on one line, with nothing that hides or reorders it.
fn plain(value: &str) -> String {
    super::agenda::plain(value)
        .replace('\n', " ")
        .trim()
        .to_owned()
}

fn found(at: Ref, tag: String, card: &Card) -> Found {
    let name = plain(&card.name());
    let (first, last) = card.names();
    let values = |list: Vec<Entry<String>>| -> Vec<String> {
        list.iter().map(|e| plain(&e.value)).collect()
    };
    let emails = values(card.emails());
    let phones = values(card.phones());
    let (org, job) = (plain(&card.org()), plain(&card.job()));
    let by_first = fold(&name);
    let by_last = if last.is_empty() {
        by_first.clone()
    } else {
        fold(&format!("{last} {first}"))
    };
    // "(books)" is sorted with the B.
    let key = |name: &str| {
        name.trim_start_matches(|c: char| !c.is_alphanumeric())
            .to_owned()
    };
    let mut more = String::new();
    let places = card.addresses();
    let places = places.iter().map(|a| a.value.line());
    let others = card.others().into_iter().filter(|(n, _)| n == "NICKNAME");
    let others = others.filter_map(|(_, t)| t);
    for part in [&org, &job]
        .into_iter()
        .cloned()
        .chain(places)
        .chain(others)
    {
        more.push_str(&part.replace('\n', " "));
        more.push('\n');
    }
    Found {
        uid: card.uid(),
        keys: [key(&by_first), key(&by_last)],
        more,
        person: Person {
            at,
            tag,
            name,
            letter: '#',
            emails,
            phones,
            org,
            job,
            groups: card.groups(),
            birthday: card.birthday(),
            photo: card.has_photo(),
            star: false,
        },
    }
}

/// The end of a number, the same with and without its country.
fn number_key(phone: &str) -> Option<String> {
    let d = digits(phone);
    (d.len() >= 8).then(|| d[d.len() - d.len().min(9)..].to_owned())
}

/// Whether the names say that two contacts with the same number or address are two people of
/// one home.
fn are_two(a: &str, b: &str) -> bool {
    let (a, b) = (name_words(a), name_words(b));
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    let shares = a.iter().any(|w| b.contains(w));
    !shares || (a.last() == b.last() && a.first() != b.first())
}

/// What a search reads of a contact.
fn texts(f: &Found, groups: &[String]) -> Texts {
    let mut out = Texts::default();
    out.name(&f.person.name);
    for name in f.more.lines().chain(groups.iter().map(String::as_str)) {
        out.name(name);
    }
    for email in &f.person.emails {
        out.address(email);
    }
    for phone in &f.person.phones {
        out.number(phone);
    }
    out
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Pages<AP, AS> {
    async fn principal(&self, user: &User) -> Result<Principal> {
        self.tools
            .penates
            .principal(user)
            .await
            .map_err(|_| Why::Internal)
    }

    async fn all_books(&self, p: &Principal) -> Result<Vec<Addressbook>> {
        self.tools.addressbooks(p).await.map_err(why)
    }

    async fn book(&self, p: &Principal, id: &str) -> Result<Addressbook> {
        self.tools.addressbook(p, id).await.map_err(why)
    }

    /// The people of a book, read again once something in it changed.
    async fn known(&self, book: &Addressbook) -> Result<Arc<Known>> {
        let id = book_id(book);
        let kept = {
            let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            known.get(&id).cloned()
        };
        if let Some(k) = kept.filter(|k| k.token == book.synctoken && k.topic == book.push_topic) {
            return Ok(k);
        }
        let objects = self
            .tools
            .addr
            .get_objects(&book.principal, &book.id)
            .await
            .map_err(store)?;
        let mut out = Known {
            token: book.synctoken,
            topic: book.push_topic.clone(),
            people: Vec::with_capacity(objects.len()),
            groups: Vec::new(),
            uids: HashSet::with_capacity(objects.len()),
        };
        for (object, o) in objects {
            let Some(card) = Card::read(o.get_vcf()) else {
                tracing::warn!(book = %id, "a contact could not be read");
                continue;
            };
            out.uids.extend(card.uid());
            if card.is_group() {
                out.groups.push(GroupCard {
                    object,
                    name: plain(&card.name()),
                    members: card.members(),
                });
            } else {
                let at = Ref {
                    book: id.clone(),
                    object,
                };
                out.people.push(found(at, tag(&o), &card));
            }
        }
        let out = Arc::new(out);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if known.len() >= MAX_KNOWN {
            known.clear();
        }
        known.insert(id, Arc::clone(&out));
        drop(known);
        Ok(out)
    }

    async fn every(&self, p: &Principal) -> Result<Vec<(Addressbook, Arc<Known>)>> {
        let books = self.all_books(p).await?;
        let mut out = Vec::with_capacity(books.len());
        for book in books {
            let known = self.known(&book).await?;
            out.push((book, known));
        }
        Ok(out)
    }

    /// The key of [`group_id`], of this database only.
    async fn key(&self) -> Result<&[u8]> {
        if self.key.get().is_none() {
            let read = self
                .tools
                .penates
                .db
                .read(|c| -> penates_core::Result<Vec<u8>> {
                    Ok(c.query_row("SELECT key FROM contact_key", [], |r| r.get(0))?)
                });
            let _ = self.key.set(read.await.map_err(database)?);
        }
        self.key.get().map(Vec::as_slice).ok_or(Why::Internal)
    }

    async fn stars(&self, user: i64) -> Result<HashSet<(String, String)>> {
        self.tools
            .penates
            .db
            .read(
                move |c| -> penates_core::Result<HashSet<(String, String)>> {
                    Ok(c.prepare_cached(
                        "SELECT book, object FROM contact_star WHERE user_id = ?1",
                    )?
                    .query_map([user], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<std::result::Result<_, _>>()?)
                },
            )
            .await
            .map_err(database)
    }

    /// Everyone, sorted, and how many each group has. `read` sees each of them first.
    async fn listed(
        &self,
        user: &User,
        mut read: impl FnMut(&Ref, &Found, &[String]) + Send,
    ) -> Result<People> {
        let p = self.principal(user).await?;
        let (every, stars, prefs, key) = tokio::try_join!(
            self.every(&p),
            self.stars(user.id),
            self.prefs(user),
            self.key()
        )?;
        let mut list: Vec<(bool, &str, Person)> = Vec::new();
        let mut groups: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (_, known) in &every {
            for g in &known.groups {
                groups.entry((fold(&g.name), g.name.clone())).or_default();
            }
            for f in &known.people {
                let mut person = f.person.clone();
                for g in known.groups_of(f.uid.as_deref()) {
                    if !person.groups.contains(&g.name) {
                        person.groups.push(g.name.clone());
                    }
                }
                for g in &person.groups {
                    *groups.entry((fold(g), g.clone())).or_default() += 1;
                }
                read(&person.at, f, &person.groups);
                let at = (person.at.book.clone(), person.at.object.clone());
                person.star = stars.contains(&at);
                let key = f.keys[usize::from(prefs.by_last)].as_str();
                let letter = key.chars().next().filter(char::is_ascii_lowercase);
                person.letter = letter.map_or('#', |c| c.to_ascii_uppercase());
                list.push((letter.is_none(), key, person));
            }
        }
        list.sort_by(|a, b| (a.0, a.1, &a.2.at.object).cmp(&(b.0, b.1, &b.2.at.object)));
        Ok(People {
            list: list.into_iter().map(|(_, _, p)| p).collect(),
            groups: groups
                .into_iter()
                .map(|((_, name), count)| Group {
                    id: group_id(key, user.id, &name),
                    name,
                    count,
                })
                .collect(),
        })
    }

    /// Reads a contact into `batch`, once.
    async fn load(&self, p: &Principal, batch: &mut Batch, at: &Ref) -> Result<usize> {
        if let Some(i) = batch.list.iter().position(|c| c.at == *at) {
            return Ok(i);
        }
        if batch.list.len() >= MAX_CHANGED {
            return Err(Why::Many);
        }
        let (_, object) = self.object(p, at).await?;
        let card = Card::read(object.get_vcf()).ok_or(Why::Unreadable)?;
        batch.list.push(Changing {
            at: at.clone(),
            before: Some(object.get_vcf().to_owned()),
            card,
            trash: false,
        });
        Ok(batch.list.len() - 1)
    }

    async fn object(&self, p: &Principal, at: &Ref) -> Result<(Addressbook, AddressObject)> {
        super::id_arg(&at.object, "object").map_err(why)?;
        let book = self.book(p, &at.book).await?;
        let object = self
            .tools
            .addr
            .get_object(&book.principal, &book.id, &at.object, false)
            .await
            .map_err(store)?;
        Ok((book, object))
    }

    /// Writes all of `batch` or nothing, and names it for [`Contacts::undo`].
    async fn write(&self, user: &User, batch: Batch) -> Result<Option<String>> {
        let mut edits = Vec::with_capacity(batch.list.len());
        let mut steps = Vec::with_capacity(batch.list.len());
        let mut size = 0;
        for mut c in batch.list {
            let (edit, back) = match c.before {
                Some(old) if c.trash => (Edit::Trash { old }, Back::Restore),
                _ if !c.card.is_changed() => continue,
                before => {
                    c.card.stamp();
                    if !c.card.fits() {
                        return Err(Why::Many);
                    }
                    let object =
                        AddressObject::from_vcf(c.card.text()).map_err(|_| Why::Unreadable)?;
                    let new = tag(&object);
                    if let Some(old) = before {
                        size += old.len();
                        let back = Back::Replace(old.clone(), new);
                        (Edit::Replace { object, old }, back)
                    } else {
                        (Edit::Add(object), Back::Trash(new))
                    }
                }
            };
            edits.push(edit_of(&c.at, edit)?);
            steps.push((c.at, back));
        }
        if edits.is_empty() {
            return Ok(None);
        }
        self.tools.addr.write_all(edits).await.map_err(store)?;
        Ok(self.remember(user.id, steps, size))
    }

    fn remember(&self, user: i64, steps: Vec<(Ref, Back)>, size: usize) -> Option<String> {
        if size > MAX_UNDO_BYTES {
            return None;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mut undo = self.undo.lock().unwrap_or_else(PoisonError::into_inner);
        let list = undo.entry(user).or_default();
        list.push_back(Undoable {
            id: id.clone(),
            size,
            steps,
        });
        while list.len() > MAX_UNDO || list.iter().map(|u| u.size).sum::<usize>() > MAX_UNDO_BYTES {
            list.pop_front();
        }
        drop(undo);
        Some(id)
    }

    /// Puts contact `i` in a group or takes it out, the way its address book has groups.
    async fn group(
        &self,
        p: &Principal,
        batch: &mut Batch,
        i: usize,
        known: &Known,
        group: &str,
        on: bool,
    ) -> Result<()> {
        let book = batch.list[i].at.book.clone();
        let uid = batch.list[i].card.uid();
        if !on {
            batch.list[i].card.swap_group(group, None);
        }
        let mut done = false;
        for g in known.groups.iter().filter(|g| g.name == group) {
            let Some(uid) = &uid else { break };
            if on && done {
                break;
            }
            let at = Ref {
                book: book.clone(),
                object: g.object.clone(),
            };
            let g = self.load(p, batch, &at).await?;
            batch.list[g].card.set_member(uid, on);
            done = true;
        }
        if !on || done {
            return Ok(());
        }
        // One made earlier in this change.
        let new = batch.list.iter().position(|c| {
            c.before.is_none() && c.at.book == book && c.card.is_group() && c.card.name() == group
        });
        match uid {
            Some(uid) if new.is_some() || known.has_group_cards() => {
                let g = new.unwrap_or_else(|| {
                    let id = uuid::Uuid::new_v4().to_string();
                    let card = Card::new_group(&id, group);
                    batch.add(Ref { book, object: id }, card)
                });
                batch.list[g].card.set_member(&uid, true);
            }
            _ => batch.list[i].card.add_group(group),
        }
        Ok(())
    }

    async fn create_or_open(
        &self,
        user: &User,
        p: &Principal,
        batch: &mut Batch,
        save: &Save,
    ) -> Result<(usize, Vec<String>)> {
        if let Some(at) = &save.contact {
            let i = self.load(p, batch, at).await?;
            let c = &batch.list[i];
            let object = AddressObject::from_vcf(c.before.clone().unwrap_or_default());
            if tag(&object.map_err(|_| Why::Unreadable)?) != save.tag {
                return Err(Why::Changed);
            }
            if c.card.is_group() {
                return Err(Why::Gone);
            }
            let known = self.known(&self.book(p, &at.book).await?).await?;
            let mut groups = c.card.groups();
            for g in known.groups_of(c.card.uid().as_deref()) {
                if !groups.contains(&g.name) {
                    groups.push(g.name.clone());
                }
            }
            return Ok((i, groups));
        }
        let book = match &save.book {
            Some(id) => self.book(p, id).await?,
            None => self.new_book(user, p).await?,
        };
        let id = uuid::Uuid::new_v4().to_string();
        let card = Card::new(&id);
        let at = Ref {
            book: book_id(&book),
            object: id,
        };
        Ok((batch.add(at, card), Vec::new()))
    }

    /// Where a new contact goes.
    async fn new_book(&self, user: &User, p: &Principal) -> Result<Addressbook> {
        let chosen = self.prefs(user).await?.book;
        let mut books = self.all_books(p).await?;
        if books.is_empty() {
            return Err(Why::NoBook);
        }
        let own = |b: &Addressbook| b.principal == p.id;
        let at = books
            .iter()
            .position(|b| book_id(b) == chosen)
            .or_else(|| books.iter().position(own));
        Ok(books.swap_remove(at.unwrap_or(0)))
    }
}

fn edit_of(at: &Ref, edit: Edit<AddressObject>) -> Result<ObjectEdit<AddressObject>> {
    let (principal, collection) = at.book.split_once('/').ok_or(Why::Request)?;
    Ok(ObjectEdit {
        principal: principal.to_owned(),
        collection: collection.to_owned(),
        object_id: at.object.clone(),
        edit,
    })
}

/// The values of a form, without the empty ones. Those that did not change are not checked.
fn values(
    list: &[Value<String>],
    old: &[Entry<String>],
    check: impl Fn(&str) -> Result<String>,
) -> Result<Vec<Line<String>>> {
    if list.len() > MAX_VALUES.max(old.len()) {
        return Err(Why::Many);
    }
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let was = old.iter().find(|e| Some(e.at) == v.at);
        let value = v.value.trim();
        if value.is_empty() {
            continue;
        }
        let value = match was {
            Some(e) if plain(&e.value) == value => e.value.trim().to_owned(),
            _ => check(value)?,
        };
        out.push((was.map(|e| e.at), v.kind, value));
    }
    Ok(out)
}

fn places(list: &[Value<Address>], old: &[Entry<Address>]) -> Result<Vec<Line<Address>>> {
    if list.len() > MAX_VALUES.max(old.len()) {
        return Err(Why::Many);
    }
    let mut out = Vec::with_capacity(list.len());
    for v in list {
        let was = old.iter().find(|e| Some(e.at) == v.at);
        let part = |s: &str| said(s, MAX_TITLE, true);
        let value = Address {
            street: part(&v.value.street)?,
            code: part(&v.value.code)?,
            town: part(&v.value.town)?,
            country: part(&v.value.country)?,
            region: was.map_or_else(String::new, |e| e.value.region.clone()),
            more: was.map_or_else(String::new, |e| e.value.more.clone()),
        };
        if !value.is_empty() {
            out.push((was.map(|e| e.at), v.kind, value));
        }
    }
    Ok(out)
}

/// A new photo, once its bytes said what it is.
fn new_photo(data: &str) -> Result<(Image, Vec<u8>)> {
    if data.len() > MAX_PHOTO * 4 / 3 + 4 {
        return Err(Why::Photo);
    }
    let bytes = STANDARD.decode(data).map_err(|_| Why::Photo)?;
    let image = Image::of(&bytes)
        .filter(|i| matches!(i.mime, "image/jpeg" | "image/png"))
        .filter(|i| i.width <= MAX_PHOTO_SIDE && i.height <= MAX_PHOTO_SIDE)
        .ok_or(Why::Photo)?;
    Ok((image, bytes))
}

fn fill(card: &mut Card, save: &Save) -> Result<()> {
    let line = |v: &Option<String>| v.as_deref().map(|v| said(v, MAX_TITLE, false)).transpose();
    let was = card.names();
    let auto = card.nameless();
    let first = line(&save.first)?.unwrap_or_else(|| was.0.clone());
    let last = line(&save.last)?.unwrap_or_else(|| was.1.clone());
    if let Some(org) = line(&save.org)? {
        card.set_org(&org);
    }
    if let Some(job) = line(&save.job)? {
        card.set_job(&job);
    }
    if let Some(note) = &save.note {
        card.set_note(&said(
            note,
            MAX_TEXT.max(card.note().chars().count()),
            true,
        )?);
    }
    if let Some(list) = &save.emails {
        let list = values(list, &card.emails(), |v| {
            email_arg(v).map_err(|_| Why::Email)
        })?;
        card.set_emails(&list);
    }
    if let Some(list) = &save.phones {
        let list = values(list, &card.phones(), |v| {
            phone_arg(v).map_err(|_| Why::Phone)
        })?;
        card.set_phones(&list);
    }
    if let Some(list) = &save.addresses {
        let list = places(list, &card.addresses())?;
        card.set_addresses(&list);
    }
    if let Some(birthday) = save.birthday {
        if birthday.is_some_and(|b| !b.is_valid()) {
            return Err(Why::Birthday);
        }
        if birthday.is_some() || card.odd_birthday().is_none() {
            card.set_birthday(birthday);
        }
    }
    match &save.photo {
        Some(Some(data)) => {
            let (image, bytes) = new_photo(data)?;
            card.set_photo(Some((image, &bytes)));
        }
        Some(None) => card.set_photo(None),
        None => {}
    }
    card.set_names(&first, &last, line(&save.shown)?.as_deref(), &was, &auto);
    if card.name().is_empty() {
        return Err(Why::Name);
    }
    Ok(())
}

#[async_trait::async_trait]
impl<AP: AuthenticationProvider, AS: AddressbookStore> Contacts for Pages<AP, AS> {
    async fn books(&self, user: &User) -> Result<Vec<Book>> {
        let p = self.principal(user).await?;
        let mut out: Vec<Book> = self
            .all_books(&p)
            .await?
            .iter()
            .map(|b| Book {
                id: book_id(b),
                name: plain(b.displayname.as_deref().unwrap_or(&b.id)),
                group: (b.principal != p.id).then(|| b.principal.clone()),
            })
            .collect();
        out.sort_by(|a, b| (&a.group, &a.name).cmp(&(&b.group, &b.name)));
        Ok(out)
    }

    async fn prefs(&self, user: &User) -> Result<Prefs> {
        let id = user.id;
        self.tools
            .penates
            .db
            .read(move |c| -> penates_core::Result<Option<Prefs>> {
                Ok(
                    c.prepare_cached("SELECT by_last, book FROM contact_prefs WHERE user_id = ?1")?
                        .query_row([id], |r| {
                            Ok(Prefs {
                                by_last: r.get(0)?,
                                book: r.get(1)?,
                            })
                        })
                        .optional()?,
                )
            })
            .await
            .map(Option::unwrap_or_default)
            .map_err(database)
    }

    async fn set_prefs(&self, user: &User, prefs: Prefs) -> Result<()> {
        let p = self.principal(user).await?;
        if !prefs.book.is_empty() {
            self.book(&p, &prefs.book).await?;
        }
        let id = user.id;
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(c.prepare_cached(
                    "INSERT OR REPLACE INTO contact_prefs (user_id, by_last, book)
                     VALUES (?1, ?2, ?3)",
                )?
                .execute(params![id, prefs.by_last, prefs.book])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }

    async fn people(&self, user: &User) -> Result<People> {
        self.listed(user, |_, _, _| {}).await
    }

    async fn search(&self, user: &User, query: &str) -> Result<(Vec<Person>, How)> {
        let query = Query::new(query);
        let mut all: HashMap<Ref, Texts> = HashMap::new();
        let people = self
            .listed(user, |at, f, groups| {
                all.insert(at.clone(), texts(f, groups));
            })
            .await?;
        tokio::task::spawn_blocking(move || {
            let (meant, how) = find(&query, all.values());
            let fit = |p: Person| Some((meant.as_ref()?.fit(all.get(&p.at)?)?, p));
            let mut found: Vec<_> = people.list.into_iter().filter_map(fit).collect();
            found.sort_by_key(|(rank, _)| *rank);
            (found.into_iter().map(|(_, p)| p).collect(), how)
        })
        .await
        .map_err(database)
    }

    async fn open(&self, user: &User, contact: &Ref) -> Result<Detail> {
        let p = self.principal(user).await?;
        let (book, object) = self.object(&p, contact).await?;
        let card = Card::read(object.get_vcf()).ok_or(Why::Unreadable)?;
        if card.is_group() {
            return Err(Why::Gone);
        }
        let Found {
            mut person, uid, ..
        } = found(contact.clone(), tag(&object), &card);
        for g in self.known(&book).await?.groups_of(uid.as_deref()) {
            if !person.groups.contains(&g.name) {
                person.groups.push(g.name.clone());
            }
        }
        let stars = self.stars(user.id).await?;
        person.star = stars.contains(&(contact.book.clone(), contact.object.clone()));
        let texts = |list: Vec<Entry<String>>| {
            let item = |e: Entry<String>| Item {
                at: e.at,
                kind: e.kind,
                label: e.label.map(|l| plain(&l)),
                value: plain(&e.value),
            };
            list.into_iter().map(item).collect()
        };
        let addresses = card.addresses().into_iter().map(|e| Item {
            at: e.at,
            kind: e.kind,
            label: e.label.map(|l| plain(&l)),
            value: e.value,
        });
        let (first, last) = card.names();
        Ok(Detail {
            person,
            first,
            last,
            own_name: card.own_name().map(|n| plain(&n)),
            departments: card.departments(),
            emails: texts(card.emails()),
            phones: texts(card.phones()),
            addresses: addresses.collect(),
            odd_birthday: card.odd_birthday().map(|b| plain(&b)),
            note: card.note(),
            others: card
                .others()
                .into_iter()
                .map(|(name, text)| Other {
                    name,
                    text: text.map(|t| plain(&t)),
                })
                .collect(),
        })
    }

    async fn photo(&self, user: &User, contact: &Ref, seen: &str) -> Result<Option<Photo>> {
        let p = self.principal(user).await?;
        let (_, object) = self.object(&p, contact).await?;
        let tag = tag(&object);
        if tag == seen {
            return Ok(None);
        }
        let card = Card::read(object.get_vcf()).ok_or(Why::Unreadable)?;
        let (image, bytes) = card.photo().ok_or(Why::Gone)?;
        Ok(Some(Photo {
            mime: image.mime,
            tag,
            bytes,
        }))
    }

    async fn save(&self, user: &User, save: Save) -> Result<Done> {
        let p = self.principal(user).await?;
        let mut batch = Batch::default();
        let (mut i, old_groups) = self.create_or_open(user, &p, &mut batch, &save).await?;
        fill(&mut batch.list[i].card, &save)?;
        let mut groups = match &save.groups {
            Some(list) if list.len() > MAX_GROUPS.max(old_groups.len()) => return Err(Why::Many),
            Some(list) => list
                .iter()
                .map(|g| {
                    let known = old_groups.contains(g);
                    if known { Ok(g.clone()) } else { group_name(g) }
                })
                .collect::<Result<Vec<_>>>()?,
            None => old_groups.clone(),
        };
        groups.dedup();
        let from = self
            .known(&self.book(&p, &batch.list[i].at.book).await?)
            .await?;
        let target = save.book.as_ref().filter(|b| **b != batch.list[i].at.book);
        let gone = old_groups
            .iter()
            .filter(|g| target.is_some() || !groups.contains(g));
        for g in gone {
            self.group(&p, &mut batch, i, &from, g, false).await?;
        }
        let mut into = from;
        let mut new = groups
            .iter()
            .filter(|g| !old_groups.contains(g))
            .collect::<Vec<_>>();
        if let Some(target) = target {
            let book = self.book(&p, target).await?;
            into = self.known(&book).await?;
            // The same contact in the other book, and this one in the trash.
            let card = batch.list[i].card.clone();
            batch.list[i].trash = true;
            let at = Ref {
                book: target.clone(),
                object: uuid::Uuid::new_v4().to_string(),
            };
            i = batch.add(at, card);
            batch.list[i].card.touch();
            new = groups.iter().collect();
        }
        for g in new {
            self.group(&p, &mut batch, i, &into, g, true).await?;
        }
        let was = save.contact.as_ref();
        let at = batch.list[i].at.clone();
        let undo = self.write(user, batch).await?;
        if let Some(was) = was.filter(|w| **w != at) {
            self.move_star(user.id, was, &at).await?;
        }
        tracing::info!(user = user.id, "contact saved");
        Ok(Done {
            undo,
            contact: Some(at),
            group: None,
        })
    }

    async fn delete(&self, user: &User, contacts: &[Ref]) -> Result<Done> {
        let p = self.principal(user).await?;
        let mut batch = Batch::default();
        for at in contacts {
            let i = self.load(&p, &mut batch, at).await?;
            batch.list[i].trash = true;
        }
        let undo = self.write(user, batch).await?;
        tracing::info!(user = user.id, count = contacts.len(), "contacts deleted");
        Ok(Done {
            undo,
            ..Done::default()
        })
    }

    async fn undo(&self, user: &User, change: &str) -> Result<()> {
        let found = {
            let mut undo = self.undo.lock().unwrap_or_else(PoisonError::into_inner);
            undo.get_mut(&user.id).and_then(|list| {
                let i = list.iter().position(|u| u.id == change)?;
                list.remove(i)
            })
        };
        let steps = found.ok_or(Why::Undo)?.steps;
        let p = self.principal(user).await?;
        let mut edits = Vec::with_capacity(steps.len());
        for (at, back) in steps {
            let (before, version) = match back {
                Back::Restore => {
                    // The person may have left the group since.
                    self.book(&p, &at.book).await?;
                    edits.push(edit_of(&at, Edit::Restore)?);
                    continue;
                }
                Back::Trash(version) => (None, version),
                Back::Replace(before, version) => (Some(before), version),
            };
            // Read once: what is checked is what the change is made on.
            let object = self.object(&p, &at).await?.1;
            if tag(&object) != version {
                return Err(Why::Changed);
            }
            let old = object.get_vcf().to_owned();
            let edit = match before {
                None => Edit::Trash { old },
                Some(text) => Edit::Replace {
                    object: AddressObject::from_vcf(text).map_err(|_| Why::Unreadable)?,
                    old,
                },
            };
            edits.push(edit_of(&at, edit)?);
        }
        self.tools.addr.write_all(edits).await.map_err(store)
    }

    async fn set_star(&self, user: &User, contact: &Ref, on: bool) -> Result<()> {
        let p = self.principal(user).await?;
        self.object(&p, contact).await?;
        let (id, at) = (user.id, contact.clone());
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                let sql = if on {
                    "INSERT OR IGNORE INTO contact_star (user_id, book, object) VALUES (?1, ?2, ?3)"
                } else {
                    "DELETE FROM contact_star WHERE (user_id, book, object) = (?1, ?2, ?3)"
                };
                Ok(c.prepare_cached(sql)?
                    .execute(params![id, at.book, at.object])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }

    async fn set_group(
        &self,
        user: &User,
        contacts: &[Ref],
        group: &str,
        on: bool,
    ) -> Result<Done> {
        let group = if on {
            group_name(group)?
        } else {
            group.to_owned()
        };
        let p = self.principal(user).await?;
        let mut batch = Batch::default();
        for at in contacts {
            let known = self.known(&self.book(&p, &at.book).await?).await?;
            let i = self.load(&p, &mut batch, at).await?;
            self.group(&p, &mut batch, i, &known, &group, on).await?;
        }
        let undo = self.write(user, batch).await?;
        Ok(Done {
            undo,
            contact: None,
            group: Some(group_id(self.key().await?, user.id, &group)),
        })
    }

    async fn change_group(&self, user: &User, group: &str, new: Option<&str>) -> Result<Done> {
        let new = new.map(group_name).transpose()?;
        if new.as_deref() == Some(group) {
            return Ok(Done {
                group: Some(group_id(self.key().await?, user.id, group)),
                ..Done::default()
            });
        }
        let p = self.principal(user).await?;
        let every = self.every(&p).await?;
        let taken = |name: &str| {
            every.iter().any(|(_, k)| {
                k.groups.iter().any(|g| g.name == name)
                    || k.people
                        .iter()
                        .any(|f| f.person.groups.iter().any(|g| g == name))
            })
        };
        if new.as_deref().is_some_and(taken) {
            return Err(Why::GroupTaken);
        }
        let mut batch = Batch::default();
        for (book, known) in &every {
            for f in &known.people {
                if f.person.groups.iter().any(|g| g == group) {
                    let i = self.load(&p, &mut batch, &f.person.at).await?;
                    batch.list[i].card.swap_group(group, new.as_deref());
                }
            }
            for g in known.groups.iter().filter(|g| g.name == group) {
                let at = Ref {
                    book: book_id(book),
                    object: g.object.clone(),
                };
                let i = self.load(&p, &mut batch, &at).await?;
                match &new {
                    Some(new) => batch.list[i].card.rename_group(new),
                    None => batch.list[i].trash = true,
                }
            }
        }
        if batch.list.is_empty() {
            return Err(Why::Gone);
        }
        let undo = self.write(user, batch).await?;
        let key = self.key().await?;
        let group = new.map(|n| group_id(key, user.id, &n));
        Ok(Done {
            undo,
            contact: None,
            group,
        })
    }

    async fn doubles(&self, user: &User) -> Result<Vec<Double>> {
        let people = self.people(user).await?.list;
        let apart = self.apart(user.id).await?;
        let owner = |p: &Person| p.at.book.split('/').next().unwrap_or_default().to_owned();
        let mut used = HashSet::new();
        let mut out = Vec::new();
        for why in [Alike::Phone, Alike::Email, Alike::Name] {
            let mut same: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
            for (i, p) in people.iter().enumerate() {
                let mut keys: Vec<String> = match why {
                    Alike::Phone => p.phones.iter().filter_map(|n| number_key(n)).collect(),
                    Alike::Email => p.emails.iter().map(|e| e.to_lowercase()).collect(),
                    Alike::Name => {
                        let mut words = name_words(&p.name);
                        words.sort_unstable();
                        (words.len() > 1)
                            .then(|| words.join(" "))
                            .into_iter()
                            .collect()
                    }
                };
                keys.sort_unstable();
                keys.dedup();
                for key in keys {
                    same.entry((owner(p), key)).or_default().push(i);
                }
            }
            for list in same.into_values().filter(|l| l.len() <= MAX_SAME) {
                for (n, &a) in list.iter().enumerate() {
                    for &b in &list[n + 1..] {
                        let (one, two) = (&people[a], &people[b]);
                        if used.contains(&a)
                            || used.contains(&b)
                            || apart.contains(&pair(&one.at, &two.at))
                            || (why != Alike::Name && are_two(&one.name, &two.name))
                        {
                            continue;
                        }
                        used.extend([a, b]);
                        out.push(Double {
                            why,
                            one: one.clone(),
                            two: two.clone(),
                        });
                    }
                }
            }
        }
        out.sort_by_key(|d| fold(&d.one.name));
        Ok(out)
    }

    async fn set_apart(&self, user: &User, one: &Ref, two: &Ref, apart: bool) -> Result<()> {
        let p = self.principal(user).await?;
        self.object(&p, one).await?;
        self.object(&p, two).await?;
        let (id, (one, two)) = (user.id, pair(one, two));
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                let sql = if apart {
                    "INSERT OR IGNORE INTO contact_apart (user_id, one, two) VALUES (?1, ?2, ?3)"
                } else {
                    "DELETE FROM contact_apart WHERE (user_id, one, two) = (?1, ?2, ?3)"
                };
                Ok(c.prepare_cached(sql)?.execute(params![id, one, two])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }

    async fn merge(&self, user: &User, pairs: &[Merge]) -> Result<Done> {
        if pairs.len() > MAX_PAIRS {
            return Err(Why::Many);
        }
        let p = self.principal(user).await?;
        let mut batch = Batch::default();
        let mut seen = HashSet::new();
        for m in pairs {
            let owner = |r: &Ref| r.book.split('/').next().unwrap_or_default().to_owned();
            if owner(&m.one) != owner(&m.two) || !seen.insert(&m.one) || !seen.insert(&m.two) {
                return Err(Why::Merge);
            }
            for (at, seen) in [(&m.one, &m.one_tag), (&m.two, &m.two_tag)] {
                if tag(&self.object(&p, at).await?.1) != *seen {
                    return Err(Why::Changed);
                }
            }
            let one = self.load(&p, &mut batch, &m.one).await?;
            let two = self.load(&p, &mut batch, &m.two).await?;
            let other = batch.list[two].card.clone();
            if other.is_group() || batch.list[one].card.is_group() {
                return Err(Why::Merge);
            }
            batch.list[one].card.absorb(&other);
            if m.second_name {
                batch.list[one].card.take_name(&other);
            }
            let from = self.known(&self.book(&p, &m.two.book).await?).await?;
            let into = self.known(&self.book(&p, &m.one.book).await?).await?;
            let names: Vec<String> = from
                .groups_of(other.uid().as_deref())
                .map(|g| g.name.clone())
                .collect();
            for g in names {
                self.group(&p, &mut batch, two, &from, &g, false).await?;
                self.group(&p, &mut batch, one, &into, &g, true).await?;
            }
            batch.list[two].trash = true;
        }
        let size: usize = batch
            .list
            .iter()
            .filter(|c| !c.trash)
            .filter_map(|c| c.before.as_ref().map(String::len))
            .sum();
        // A merge can always be undone.
        if size > MAX_UNDO_BYTES {
            return Err(Why::Many);
        }
        let undo = self.write(user, batch).await?;
        for m in pairs {
            self.move_star(user.id, &m.two, &m.one).await?;
        }
        tracing::info!(user = user.id, count = pairs.len(), "contacts merged");
        Ok(Done {
            undo,
            contact: pairs.first().map(|m| m.one.clone()),
            group: None,
        })
    }

    async fn import(&self, user: &User, book: &str, vcf: &str) -> Result<Imported> {
        let p = self.principal(user).await?;
        let known = self.known(&self.book(&p, book).await?).await?;
        let mut uids = known.uids.clone();
        let mut out = Imported::default();
        let mut edits = Vec::new();
        let mut steps = Vec::new();
        for text in cards(vcf) {
            if edits.len() >= MAX_IMPORT {
                return Err(Why::Many);
            }
            let Some(mut card) = Card::read(text) else {
                out.unreadable += 1;
                continue;
            };
            card.modernize();
            let id = uuid::Uuid::new_v4().to_string();
            if let Some(uid) = card.uid() {
                if !uids.insert(uid) {
                    out.known += 1;
                    continue;
                }
            } else {
                card.set_uid(&id);
            }
            let Ok(object) = AddressObject::from_vcf(card.text()) else {
                out.unreadable += 1;
                continue;
            };
            let at = Ref {
                book: book.to_owned(),
                object: id,
            };
            steps.push((at.clone(), Back::Trash(tag(&object))));
            edits.push(edit_of(&at, Edit::Add(object))?);
        }
        out.added = edits.len();
        if edits.is_empty() {
            return if out.known > 0 {
                Ok(out)
            } else {
                Err(Why::File)
            };
        }
        self.tools.addr.write_all(edits).await.map_err(store)?;
        out.undo = self.remember(user.id, steps, 0);
        tracing::info!(user = user.id, count = out.added, "contacts imported");
        Ok(out)
    }

    async fn export(&self, user: &User, contact: Option<&Ref>) -> Result<String> {
        let p = self.principal(user).await?;
        if let Some(at) = contact {
            return Ok(self.object(&p, at).await?.1.get_vcf().to_owned());
        }
        let mut out = String::new();
        for book in self.all_books(&p).await? {
            let objects = self
                .tools
                .addr
                .get_objects(&book.principal, &book.id)
                .await
                .map_err(store)?;
            for (_, o) in objects {
                out.push_str(o.get_vcf());
                if !out.ends_with('\n') {
                    out.push_str("\r\n");
                }
            }
        }
        Ok(out)
    }

    async fn trash(&self, user: &User) -> Result<Vec<Trashed>> {
        let p = self.principal(user).await?;
        let mut out = Vec::new();
        for book in self.all_books(&p).await? {
            let objects = self
                .tools
                .addr
                .get_deleted_objects(&book.principal, &book.id)
                .await
                .map_err(store)?;
            for (object, deleted, o) in objects {
                let Some(card) = Card::read(o.get_vcf()).filter(|c| !c.is_group()) else {
                    continue;
                };
                out.push(Trashed {
                    at: Ref {
                        book: book_id(&book),
                        object,
                    },
                    name: plain(&card.name()),
                    deleted,
                });
            }
        }
        out.sort_by(|a, b| (b.deleted, &a.name).cmp(&(a.deleted, &b.name)));
        out.truncate(MAX_TRASH);
        Ok(out)
    }

    async fn restore(&self, user: &User, contact: &Ref) -> Result<()> {
        let p = self.principal(user).await?;
        self.book(&p, &contact.book).await?;
        let edit = edit_of(contact, Edit::Restore)?;
        self.tools.addr.write_all(vec![edit]).await.map_err(store)
    }
}

impl<AP: AuthenticationProvider, AS: AddressbookStore> Pages<AP, AS> {
    async fn apart(&self, user: i64) -> Result<HashSet<(String, String)>> {
        self.tools
            .penates
            .db
            .read(
                move |c| -> penates_core::Result<HashSet<(String, String)>> {
                    Ok(
                        c.prepare_cached("SELECT one, two FROM contact_apart WHERE user_id = ?1")?
                            .query_map([user], |r| Ok((r.get(0)?, r.get(1)?)))?
                            .collect::<std::result::Result<_, _>>()?,
                    )
                },
            )
            .await
            .map_err(database)
    }

    /// Keeps a favorite when its contact becomes another object.
    async fn move_star(&self, user: i64, from: &Ref, to: &Ref) -> Result<()> {
        let (from, to) = (from.clone(), to.clone());
        self.tools
            .penates
            .db
            .write(move |c| -> penates_core::Result<usize> {
                Ok(c.prepare_cached(
                    "INSERT OR IGNORE INTO contact_star (user_id, book, object)
                     SELECT user_id, ?4, ?5 FROM contact_star
                     WHERE (user_id, book, object) = (?1, ?2, ?3)",
                )?
                .execute(params![
                    user,
                    from.book,
                    from.object,
                    to.book,
                    to.object
                ])?)
            })
            .await
            .map(|_| ())
            .map_err(database)
    }
}

/// Two contacts in the order they are kept in.
fn pair(a: &Ref, b: &Ref) -> (String, String) {
    let key = |r: &Ref| format!("{}/{}", r.book, r.object);
    let (a, b) = (key(a), key(b));
    if a < b { (a, b) } else { (b, a) }
}

/// The vCards of a file.
fn cards(vcf: &str) -> impl Iterator<Item = &str> {
    let is = |line: &str, what: &str| line.trim().eq_ignore_ascii_case(what);
    let mut rest = vcf.trim_start_matches('\u{feff}');
    std::iter::from_fn(move || {
        let (mut start, mut at) = (None, 0);
        for line in rest.split_inclusive('\n') {
            if start.is_none() && is(line, "BEGIN:VCARD") {
                start = Some(at);
            }
            at += line.len();
            if let Some(start) = start
                && is(line, "END:VCARD")
            {
                let card = &rest[start..at];
                rest = &rest[at..];
                return Some(card);
            }
        }
        None
    })
}

#[cfg(test)]
mod edits;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_is_not_one_person() {
        assert!(are_two("Karl Weber", "Anna Weber"));
        assert!(are_two("Karl Weber", "Anna Martin"));
        assert!(!are_two("Karl Weber", "Weber roof"));
        assert!(!are_two("Hana Sato", "Hana (books)"));
        assert!(!are_two("Mum", "Claire Martin"));
        assert_eq!(
            number_key("+33 6 12 34 56 78"),
            number_key("06.12.34.56.78")
        );
        assert_eq!(number_key("3631"), None);
        assert_eq!(fold("Tomáš NOVÁK"), "tomas novak");
    }

    #[test]
    fn files_are_cut_into_contacts() {
        let file =
            "\u{feff}junk\r\nBEGIN:VCARD\r\nFN:A\r\nEND:VCARD\r\n\r\nbegin:vcard\nFN:B\nend:vcard";
        let found: Vec<&str> = cards(file).collect();
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("BEGIN") && found[1].ends_with("end:vcard"));
        assert_eq!(cards("BEGIN:VCARD\nFN:A\n").count(), 0);
        assert_eq!(cards("END:VCARD\nBEGIN:VCARD").count(), 0);
    }
}
