//! What a search of events or contacts means, by the rules of `penates_core::words`. Names
//! are read as people mean them, notes only for words as typed, phone numbers by their digits.
//! See Lific PEN-DOC-64.

use std::convert::Infallible;

use penates_core::words::{self, How, Name, Query, Rank, Try, fold};
use serde_json::Value;

use super::digits;

/// Characters of a name that are searched: a title from outside may be endless.
const MAX_NAME: usize = 1000;
/// Names of one thing, and their characters in all: each is compared with all the others.
const MAX_NAMES: usize = 100;
const MAX_NAMED: usize = 5000;

/// What an event or a contact says, ready to be searched.
#[derive(Default)]
pub(super) struct Texts {
    names: Name,
    count: usize,
    length: usize,
    /// The names a mistake may be of, one on each line.
    said: String,
    notes: String,
    numbers: Vec<String>,
}

impl Texts {
    /// A title, a place, a person.
    pub(super) fn name(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        if let Some(name) = self.also(name) {
            self.said.push_str(name);
            self.said.push('\n');
        }
    }

    /// Adds a name as far as there is room, and gives what was kept.
    fn also<'a>(&mut self, name: &'a str) -> Option<&'a str> {
        let room = MAX_NAME.min(MAX_NAMED - self.length);
        if self.count == MAX_NAMES || room == 0 {
            return None;
        }
        let end = name.char_indices().nth(room);
        let name = &name[..end.map_or(name.len(), |(at, _)| at)];
        self.count += 1;
        self.length += name.chars().count();
        self.names.also(name);
        Some(name)
    }

    /// An address: no mistake is corrected into it.
    pub(super) fn address(&mut self, address: &str) {
        self.also(address);
    }

    pub(super) fn notes(&mut self, text: &str) {
        push_plain(text, &mut self.notes);
    }

    pub(super) fn number(&mut self, phone: &str) {
        self.numbers.push(digits(phone));
    }

    /// Whether it says the same as `other`, as the dates of a series do.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        self.said == other.said && self.notes == other.notes
    }
}

/// Adds the words of `text`, with a space around each.
fn push_plain(text: &str, out: &mut String) {
    let folded = fold(text);
    for word in folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        if out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        out.push(' ');
    }
}

/// The digits to look for in phone numbers. 06 is +33 6, so without the first zeros.
fn number(word: &str) -> Option<String> {
    let all = digits(word);
    let number = all.trim_start_matches('0');
    (number.len() >= 3 && all.len() * 2 >= word.chars().count()).then(|| number.to_owned())
}

struct Word {
    query: Query,
    /// As [`push_plain`] writes it.
    plain: String,
    /// It may go on.
    open: bool,
    number: Option<String>,
}

/// One way to read a search.
pub(super) struct Meant {
    query: Query,
    how: Try,
    words: Vec<Word>,
    number: Option<String>,
}

impl Meant {
    pub(super) fn new(query: &Query, how: Try) -> Self {
        let word = |query: Query| {
            let text = query.text();
            let mut plain = String::new();
            push_plain(&text, &mut plain);
            let n = plain.trim().chars().count();
            let is_number = plain.trim().bytes().all(|b| b.is_ascii_digit());
            let long = if is_number { n > 3 } else { n > 2 };
            Word {
                open: !text.contains('"') && (long || (how == Try::Wide && n > 1 && !is_number)),
                number: number(&text),
                query,
                plain,
            }
        };
        let text = query.text();
        let is_number = |c: char| c.is_ascii_digit() || " +-./()".contains(c);
        Self {
            number: number(&text).filter(|_| text.chars().all(is_number)),
            words: query.each().into_iter().map(word).collect(),
            query: query.clone(),
            how,
        }
    }

    /// How well `texts` fit, the least being best.
    pub(super) fn fit(&self, texts: &Texts) -> Option<Rank> {
        if let Some(rank) = self.query.rank(self.how, &texts.names) {
            return Some(rank);
        }
        let has = |number: &Option<String>| {
            let number = number.as_deref();
            number.is_some_and(|n| texts.numbers.iter().any(|p| p.contains(n)))
        };
        let holds = |word: &Word| {
            let plain = if word.open {
                word.plain.trim_end()
            } else {
                &word.plain
            };
            (!plain.is_empty() && texts.notes.contains(plain))
                || has(&word.number)
                || word.query.rank(self.how, &texts.names).is_some()
        };
        let all = !self.words.is_empty() && self.words.iter().all(holds);
        (has(&self.number) || all).then_some(Rank::LAST)
    }
}

/// The reading of `query` that something in `all` fits, and what it is of. Only for what the
/// person may see: a correction shows a word of it.
pub(super) fn find<'a>(
    query: &Query,
    all: impl Iterator<Item = &'a Texts> + Clone,
) -> (Option<Meant>, How) {
    let run = |query: &Query, how| -> Result<Option<Meant>, Infallible> {
        let meant = Meant::new(query, how);
        let found = all.clone().any(|t| meant.fit(t).is_some());
        Ok(found.then_some(meant))
    };
    let names = |fixer: &mut words::Fixer| {
        for name in all.clone().flat_map(|t| t.said.lines()) {
            fixer.see(name);
        }
        Ok(())
    };
    let Ok(found) = words::find(query, run, names);
    found
}

/// What the tools find with the words as typed. Other words would be taken for the answer, so
/// they are only named.
pub(super) struct Asked<T> {
    query: Query,
    strict: Meant,
    wide: Meant,
    found: Vec<(bool, Rank, T)>,
    others: Vec<Texts>,
}

impl<T> Asked<T> {
    pub(super) fn new(query: Query) -> Self {
        Self {
            strict: Meant::new(&query, Try::Strict),
            wide: Meant::new(&query, Try::Wide),
            query,
            found: Vec::new(),
            others: Vec::new(),
        }
    }

    pub(super) fn see(&mut self, texts: Texts, item: impl FnOnce() -> T) {
        if let Some(rank) = self.strict.fit(&texts) {
            self.found.push((false, rank, item()));
        } else if let Some(rank) = self.wide.fit(&texts) {
            self.found.push((true, rank, item()));
        } else if self.found.is_empty() && !self.others.last().is_some_and(|t| t.is_like(&texts)) {
            self.others.push(texts);
        }
    }

    /// The best first, or what to say when there is none.
    pub(super) async fn end(mut self) -> (Vec<T>, Option<String>) {
        if self.found.is_empty() {
            let look = move || find(&self.query, self.others.iter()).1;
            let how = tokio::task::spawn_blocking(look).await;
            return (Vec::new(), how.ok().and_then(|how| note(&how)));
        }
        if self.found.iter().any(|f| !f.0) {
            self.found.retain(|f| !f.0);
        }
        self.found.sort_by_key(|f| f.1);
        (self.found.into_iter().map(|f| f.2).collect(), None)
    }
}

fn note(how: &How) -> Option<String> {
    match how {
        How::Typed => None,
        How::Cut => Some(words::CUT.to_owned()),
        How::Fixed(words) | How::Part(words) => Some(format!(
            "Nothing has all these words: say that none was found. There is something for: {words}."
        )),
    }
}

/// Adds the note to a tool's answer.
pub(super) fn say(note: Option<String>, out: &mut Value) {
    if let Some(note) = note {
        out["search_note"] = Value::String(note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(title: &str, place: &str, notes: &str) -> Texts {
        let mut out = Texts::default();
        out.name(title);
        out.name(place);
        out.notes(notes);
        out
    }

    fn contact(name: &str, address: &str, phone: &str) -> Texts {
        let mut out = Texts::default();
        out.name(name);
        out.address(address);
        out.number(phone);
        out
    }

    fn all() -> Vec<Texts> {
        vec![
            event("Dentist", "Rue de la Paix", "Bring the X-ray, ring twice"),
            event("Déjeuner d'été", "Chez Hana", ""),
            event("Week-end à Lyon", "", "Train at 8, seat 42"),
            event("School meeting", "Room 2", "With the teacher"),
            contact("Zoé Martin", "zoe@example.net", "+33 6 12 34 56 78"),
            contact("Al Durand", "al.durand@example.org", "01 23 45 67 89"),
            contact("Christophe Lefèvre", "", ""),
        ]
    }

    #[test]
    fn events_and_contacts_are_found_as_people_mean_them() {
        let all = all();
        for (typed, wanted, how) in [
            ("dentist", 0, How::Typed),
            ("the dentist", 0, How::Typed),
            ("dentist paix", 0, How::Typed),
            ("dentist ring", 0, How::Typed),
            ("ring twi", 0, How::Typed),
            ("dejeuner ete", 1, How::Typed),
            ("weekend lyon", 2, How::Typed),
            ("week end", 2, How::Typed),
            ("dentsit", 0, How::Fixed("dentist".into())),
            ("dentist tomorrow", 0, How::Part("dentist".into())),
            ("zoe", 4, How::Typed),
            ("martin zoe", 4, How::Typed),
            ("zoe@example", 4, How::Typed),
            ("06 12 34 56 78", 4, How::Typed),
            ("0612345678", 4, How::Typed),
            ("zoe 3456", 4, How::Typed),
            ("al", 5, How::Typed),
            ("cristophe", 6, How::Fixed("christophe".into())),
            ("lefevre", 6, How::Typed),
        ] {
            let (meant, found) = find(&Query::new(typed), all.iter());
            assert_eq!(found, how, "{typed}");
            let meant = meant.expect(typed);
            let fits: Vec<usize> = (0..all.len())
                .filter(|&i| meant.fit(&all[i]).is_some())
                .collect();
            assert_eq!(fits, [wanted], "{typed}");
        }
        for typed in ["", "🙂", "tist", "wice", "99", "zzzzzz", "%"] {
            let (meant, how) = find(&Query::new(typed), all.iter());
            assert!(meant.is_none() && how == How::Typed, "{typed}");
        }
    }

    #[test]
    fn an_endless_title_is_cut() {
        let long = event(&format!("Start {} end", "é ".repeat(200_000)), "", "");
        assert!(long.said.len() < 3 * MAX_NAME);
        assert!(find(&Query::new("start"), [&long].into_iter()).0.is_some());
    }

    #[tokio::test]
    async fn the_tools_only_name_other_words() {
        let ask = async |typed: &str| {
            let mut asked = Asked::new(Query::new(typed));
            for (i, texts) in all().into_iter().enumerate() {
                asked.see(texts, || i);
            }
            asked.end().await
        };
        assert_eq!(ask("dentist").await, (vec![0], None));
        assert_eq!(ask("nowhere").await, (Vec::new(), None));
        for (typed, word) in [("dentsit", "for: dentist."), ("zoe dentiste", "for: ")] {
            let (found, note) = ask(typed).await;
            assert!(found.is_empty() && note.unwrap().contains(word), "{typed}");
        }
    }
}
