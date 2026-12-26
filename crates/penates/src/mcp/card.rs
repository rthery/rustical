//! A vCard that is changed line by line, so that what the pages don't know stays as it is:
//! a line nobody changed keeps its very bytes. Versions 3.0 and 4.0, and 2.1 from files. See Lific PEN-DOC-27.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::DecodePaddingMode;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig, STANDARD};
use chrono::NaiveDate;

use super::{escape, unescape};
use crate::contacts::{Address, Birthday, Kind, same_number};

/// Bytes of a written line before it is folded.
const FOLD: usize = 75;
/// The year iPhones write for a birthday without one.
const NO_YEAR: i32 = 1604;
/// Bytes of a photo that is shown.
const MAX_PHOTO: usize = 4 << 20;
/// Pixels of a side of a photo that is shown, and of all of it.
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 40_000_000;
/// Lines of a contact beside the members of a group, and with them.
const MAX_LINES: usize = 2000;
const MAX_ALL: usize = 20_000;
/// Groups read from one contact, and bytes of a label.
const MAX_GROUPS: usize = 500;
const MAX_LABEL: usize = 400;
/// Components read from one value, and values from the parameters of one line.
const MAX_PARTS: usize = 64;
const MAX_PARAMS: usize = 1000;

#[derive(Debug, Clone)]
struct Param {
    name: String,
    values: Vec<String>,
}

#[derive(Debug, Clone)]
struct Line {
    /// Names it while the card is changed.
    id: usize,
    /// As it was read, line breaks included; empty once changed.
    raw: String,
    /// `item1` of `item1.TEL`.
    group: Option<String>,
    /// In capitals.
    name: String,
    params: Vec<Param>,
    value: String,
    gone: bool,
    /// Whether it belongs to the contact itself.
    own: bool,
    /// Written in a way of version 2.1.
    dated: bool,
}

/// A value and what the contact says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<T> {
    /// Its line.
    pub at: usize,
    pub kind: Kind,
    /// The name another app gave it.
    pub label: Option<String>,
    pub value: T,
}

#[derive(Debug, Clone)]
pub struct Card {
    lines: Vec<Line>,
    changed: bool,
}

impl Line {
    fn new(name: &str, value: String) -> Self {
        Self {
            id: 0,
            raw: String::new(),
            group: None,
            name: name.to_owned(),
            params: Vec::new(),
            value,
            gone: false,
            own: true,
            dated: false,
        }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.set_param(name, value);
        self
    }

    /// From a line without its folds.
    fn parse(line: &str) -> Option<Self> {
        let end = line.find([';', ':'])?;
        let (name, mut rest) = line.split_at(end);
        let (group, name) = match name.rsplit_once('.') {
            Some((g, n)) => (Some(g.to_owned()), n),
            None => (None, name),
        };
        if name.is_empty() {
            return None;
        }
        let mut dated = false;
        let mut params: Vec<Param> = Vec::new();
        let mut count = 0;
        while let Some(after) = rest.strip_prefix(';') {
            count += 1;
            if count > MAX_PARAMS {
                return None;
            }
            let end = after.find(['=', ';', ':'])?;
            let (key, after) = after.split_at(end);
            let Some(after) = after.strip_prefix('=') else {
                dated = true;
                params.extend(bare_param(key));
                rest = after;
                continue;
            };
            let mut values = Vec::with_capacity(1);
            rest = after;
            loop {
                let value;
                if let Some(quoted) = rest.strip_prefix('"') {
                    (value, rest) = quoted.split_once('"')?;
                } else {
                    (value, rest) = rest.split_at(rest.find([';', ':', ','])?);
                }
                values.push(plain_param(value));
                count += 1;
                if count > MAX_PARAMS {
                    return None;
                }
                match rest.strip_prefix(',') {
                    Some(after) => rest = after,
                    None => break,
                }
            }
            params.push(Param {
                name: key.to_ascii_uppercase(),
                values,
            });
        }
        let mut line = Self {
            id: 0,
            raw: String::new(),
            group,
            name: name.to_ascii_uppercase(),
            params,
            value: rest.strip_prefix(':')?.to_owned(),
            gone: false,
            own: false,
            dated,
        };
        if line
            .param("ENCODING")
            .is_some_and(|e| e.eq_ignore_ascii_case(QUOTED))
        {
            line.value = unquoted(&line.value, line.param("CHARSET"));
            line.drop_param("ENCODING");
            line.drop_param("CHARSET");
            line.dated = true;
        }
        Some(line)
    }

    fn param(&self, name: &str) -> Option<&str> {
        let p = self.params.iter().find(|p| p.name == name)?;
        p.values.first().map(String::as_str)
    }

    fn set_param(&mut self, name: &str, value: &str) {
        self.params.retain(|p| p.name != name);
        self.params.push(Param {
            name: name.to_owned(),
            values: vec![value.to_owned()],
        });
    }

    fn drop_param(&mut self, name: &str) {
        self.params.retain(|p| p.name != name);
    }

    /// The TYPE values: `TYPE=home,work`, `TYPE=home;TYPE=work` and `TYPE="home,work"`.
    fn types(&self) -> impl Iterator<Item = &str> {
        self.params
            .iter()
            .filter(|p| p.name == "TYPE")
            .flat_map(|p| &p.values)
            .flat_map(|v| v.split(','))
            .map(str::trim)
            .take(MAX_PARTS)
    }

    fn is_type(&self, name: &str) -> bool {
        self.types().any(|t| t.eq_ignore_ascii_case(name))
    }

    fn kind(&self) -> Kind {
        let phone = self.name == "TEL";
        if phone && ["cell", "mobile", "iphone"].iter().any(|t| self.is_type(t)) {
            Kind::Mobile
        } else if self.is_type("home") {
            Kind::Home
        } else if self.is_type("work") {
            Kind::Work
        } else {
            Kind::Other
        }
    }

    fn set_kind(&mut self, kind: Kind) {
        let is_kind = |t: &str| {
            ["home", "work", "cell", "mobile", "iphone", "other"]
                .iter()
                .any(|k| t.trim().eq_ignore_ascii_case(k))
        };
        for p in self.params.iter_mut().filter(|p| p.name == "TYPE") {
            p.values = p
                .values
                .iter()
                .flat_map(|v| v.split(','))
                .filter(|t| !is_kind(t))
                .map(str::to_owned)
                .collect();
        }
        self.params
            .retain(|p| p.name != "TYPE" || !p.values.is_empty());
        let name = match kind {
            Kind::Home => "HOME",
            Kind::Work => "WORK",
            Kind::Mobile => "CELL",
            Kind::Other => return,
        };
        if let Some(p) = self.params.iter_mut().find(|p| p.name == "TYPE") {
            p.values.push(name.to_owned());
        } else {
            self.set_param("TYPE", name);
        }
    }

    fn write(&self, out: &mut String) {
        if !self.raw.is_empty() {
            out.push_str(&self.raw);
            return;
        }
        let mut line = String::with_capacity(self.name.len() + self.value.len() + 32);
        if let Some(group) = &self.group {
            line.push_str(group);
            line.push('.');
        }
        line.push_str(&self.name);
        for p in &self.params {
            let _ = write!(line, ";{}=", p.name);
            for (i, v) in p.values.iter().enumerate() {
                if i > 0 {
                    line.push(',');
                }
                push_param(&mut line, v);
            }
        }
        line.push(':');
        line.push_str(&self.value);
        let mut rest = line.as_str();
        let mut room = FOLD;
        while rest.len() > room {
            let (head, tail) = rest.split_at(rest.floor_char_boundary(room));
            out.push_str(head);
            out.push_str("\r\n ");
            rest = tail;
            room = FOLD - 1;
        }
        out.push_str(rest);
        out.push_str("\r\n");
    }
}

const QUOTED: &str = "QUOTED-PRINTABLE";

/// A parameter of version 2.1, which leaves out what it is.
fn bare_param(value: &str) -> Option<Param> {
    let upper = value.trim().to_ascii_uppercase();
    let (name, value) = match upper.as_str() {
        "" | "INLINE" => return None,
        QUOTED | "BASE64" | "B" | "7BIT" | "8BIT" => ("ENCODING", upper),
        "URL" => ("VALUE", "uri".to_owned()),
        _ => ("TYPE", upper),
    };
    Some(Param {
        name: name.to_owned(),
        values: vec![value],
    })
}

/// A quoted-printable value as version 3 writes it.
fn unquoted(value: &str, charset: Option<&str>) -> String {
    let hex = |b: Option<&u8>| char::from(*b?).to_digit(16);
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        at += 1;
        if b != b'=' {
            out.push(b);
            continue;
        }
        let pair = hex(bytes.get(at)).zip(hex(bytes.get(at + 1)));
        let Some(b) = pair.and_then(|(h, l)| u8::try_from(h << 4 | l).ok()) else {
            // The first of two is where the line was cut.
            if bytes.get(at) != Some(&b'=') {
                out.push(b);
            }
            continue;
        };
        at += 2;
        match b {
            b'\r' => {}
            b'\n' => out.extend(b"\\n"),
            b'\\' | b';' | b',' => out.extend([b'\\', b]),
            b => out.push(b),
        }
    }
    let latin = |b: Vec<u8>| b.into_iter().map(char::from).collect();
    let is_latin = charset.is_some_and(|c| {
        let c = c.to_ascii_lowercase();
        c.starts_with("iso-8859-1") || c == "windows-1252"
    });
    if is_latin {
        return latin(out);
    }
    String::from_utf8(out).unwrap_or_else(|e| latin(e.into_bytes()))
}

/// A parameter without `^n`, `^^` and `^'`.
fn plain_param(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        let next = match (c, chars.peek()) {
            ('^', Some('n')) => '\n',
            ('^', Some('^')) => '^',
            ('^', Some('\'')) => '"',
            _ => {
                out.push(c);
                continue;
            }
        };
        chars.next();
        out.push(next);
    }
    out
}

fn push_param(out: &mut String, value: &str) {
    let quoted = value.contains([';', ':', ',']);
    if quoted {
        out.push('"');
    }
    for c in value.chars() {
        match c {
            '\n' => out.push_str("^n"),
            '^' => out.push_str("^^"),
            '"' => out.push_str("^'"),
            c => out.push(c),
        }
    }
    if quoted {
        out.push('"');
    }
}

/// `value` cut at each `by` that is not escaped, as written.
fn cut(value: &str, by: char) -> Vec<&str> {
    cut_in(value, by, usize::MAX)
}

/// The same in `max` pieces, the last one with all the rest.
fn cut_in(value: &str, by: char, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut escaped) = (0, false);
    for (i, c) in value.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == by {
            out.push(&value[start..i]);
            start = i + by.len_utf8();
            if out.len() + 1 >= max {
                break;
            }
        }
    }
    out.push(&value[start..]);
    out
}

/// One of the CATEGORIES, as text.
fn group_name(value: &str) -> Cow<'_, str> {
    if value.contains('\\') {
        Cow::Owned(unescape(value).trim().to_owned())
    } else {
        Cow::Borrowed(value.trim())
    }
}

/// The components of a structured value, as text.
fn components(value: &str) -> Vec<String> {
    let parts = cut_in(value, ';', MAX_PARTS);
    parts.into_iter().map(unescape).collect()
}

/// `value` with some of its components replaced, the others as written.
fn with_parts(value: &str, parts: &[(usize, &str)]) -> String {
    let mut out: Vec<Cow<str>> = cut(value, ';').into_iter().map(Cow::Borrowed).collect();
    for &(i, new) in parts {
        if out.len() <= i {
            out.resize(i + 1, Cow::Borrowed(""));
        }
        if unescape(&out[i]) != new {
            out[i] = Cow::Owned(escape(new));
        }
    }
    out.join(";")
}

/// The name in an Apple label: `_$!<Home>!$_`.
fn label_name(value: &str) -> String {
    let value = unescape(&value[..value.floor_char_boundary(MAX_LABEL)]);
    value
        .strip_prefix("_$!<")
        .and_then(|v| v.strip_suffix(">!$_"))
        .map_or_else(|| value.clone(), str::to_owned)
}

fn read_birthday(line: &Line) -> Option<Birthday> {
    if line
        .param("VALUE")
        .is_some_and(|v| v.eq_ignore_ascii_case("text"))
    {
        return None;
    }
    let day = line.value.trim().split(['T', 't', ' ']).next()?;
    let digits = |s: &str| -> Option<u32> {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse().ok())?
    };
    let (year, rest) = if let Some(rest) = day.strip_prefix("--") {
        (None, rest)
    } else {
        let (year, rest) = day.split_at_checked(4)?;
        (i32::try_from(digits(year)?).ok(), rest)
    };
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let (month, rest) = rest.split_at_checked(2)?;
    let day = rest.strip_prefix('-').unwrap_or(rest);
    let omitted = line.param("X-APPLE-OMIT-YEAR").and_then(|y| y.parse().ok());
    let found = Birthday {
        year: year.filter(|y| omitted != Some(*y)),
        month: digits(month)?,
        day: digits(day)?,
    };
    found.is_valid().then_some(found)
}

fn birthday_line(b: Birthday, v4: bool) -> Line {
    let Birthday { year, month, day } = b;
    match year {
        Some(y) if v4 => Line::new("BDAY", format!("{y:04}{month:02}{day:02}")),
        Some(y) => Line::new("BDAY", format!("{y:04}-{month:02}-{day:02}")),
        None if v4 => Line::new("BDAY", format!("--{month:02}{day:02}")),
        // Version 3 has no date without a year.
        None => Line::new("BDAY", format!("{NO_YEAR}-{month:02}-{day:02}"))
            .with("X-APPLE-OMIT-YEAR", &NO_YEAR.to_string()),
    }
}

/// Base64 as apps write it: with or without padding, with spaces.
fn decoded(text: &str) -> Option<Vec<u8>> {
    const LAX: GeneralPurpose = GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        GeneralPurposeConfig::new()
            .with_decode_padding_mode(DecodePaddingMode::Indifferent)
            .with_decode_allow_trailing_bits(true),
    );
    if text.len() / 4 * 3 > MAX_PHOTO {
        return None;
    }
    let text: Cow<str> = if text.contains(char::is_whitespace) {
        Cow::Owned(text.split_whitespace().collect())
    } else {
        Cow::Borrowed(text)
    };
    LAX.decode(text.as_bytes()).ok()
}

/// An image told by its bytes, never by what the contact says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Image {
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

impl Image {
    /// Reads the size only: nothing here decodes the pixels.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let found = png(bytes)
            .or_else(|| jpeg(bytes))
            .or_else(|| gif(bytes))
            .or_else(|| webp(bytes))?;
        let (w, h) = (found.width, found.height);
        let fits = w > 0
            && h > 0
            && w <= MAX_SIDE
            && h <= MAX_SIDE
            && u64::from(w) * u64::from(h) <= MAX_PIXELS;
        fits.then_some(found)
    }
}

fn be16(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at + 2)?;
    Some(u32::from(b[0]) << 8 | u32::from(b[1]))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at + 2)?;
    Some(u32::from(b[1]) << 8 | u32::from(b[0]))
}

fn png(b: &[u8]) -> Option<Image> {
    let b = b.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let long = |at: usize| Some(be16(b, at)? << 16 | be16(b, at + 2)?);
    (b.get(4..8)? == b"IHDR").then_some(())?;
    Some(Image {
        mime: "image/png",
        width: long(8)?,
        height: long(12)?,
    })
}

fn jpeg(b: &[u8]) -> Option<Image> {
    b.starts_with(&[0xff, 0xd8, 0xff]).then_some(())?;
    let mut at = 2;
    loop {
        (*b.get(at)? == 0xff).then_some(())?;
        let marker = *b.get(at + 1)?;
        match marker {
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            // The size is in the start of the frame, which comes before the pixels.
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                return Some(Image {
                    mime: "image/jpeg",
                    height: be16(b, at + 5)?,
                    width: be16(b, at + 7)?,
                });
            }
            0xd9 | 0xda => return None,
            _ => at += 2 + usize::try_from(be16(b, at + 2)?).ok()?.max(2),
        }
    }
}

fn gif(b: &[u8]) -> Option<Image> {
    (b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a")).then_some(())?;
    Some(Image {
        mime: "image/gif",
        width: le16(b, 6)?,
        height: le16(b, 8)?,
    })
}

fn webp(b: &[u8]) -> Option<Image> {
    (b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP").then_some(())?;
    let long = |at: usize| {
        let b = b.get(at..at + 3)?;
        Some(u32::from(b[2]) << 16 | u32::from(b[1]) << 8 | u32::from(b[0]))
    };
    let (width, height) = match b.get(12..16)? {
        b"VP8X" => (long(24)? + 1, long(27)? + 1),
        b"VP8 " => (le16(b, 26)? & 0x3fff, le16(b, 28)? & 0x3fff),
        b"VP8L" => {
            let bits = le16(b, 21)? | le16(b, 23)? << 16;
            ((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1)
        }
        _ => return None,
    };
    Some(Image {
        mime: "image/webp",
        width,
        height,
    })
}

/// What a group is written with, outside of the CATEGORIES of its people.
const KINDS: [&str; 2] = ["KIND", "X-ADDRESSBOOKSERVER-KIND"];
const MEMBERS: [&str; 2] = ["MEMBER", "X-ADDRESSBOOKSERVER-MEMBER"];

/// Lines about the vCard and not the person.
fn is_technical(name: &str) -> bool {
    matches!(
        name,
        "BEGIN"
            | "END"
            | "VERSION"
            | "PRODID"
            | "UID"
            | "REV"
            | "KIND"
            | "SOURCE"
            | "NAME"
            | "PROFILE"
            | "CLASS"
            | "CLIENTPIDMAP"
            | "MAILER"
            | "SORT-STRING"
            | "XML"
            | "X-ADDRESSBOOKSERVER-KIND"
    ) || name.starts_with("X-AB") && !matches!(name, "X-ABDATE" | "X-ABRELATEDNAMES")
        || name.starts_with("X-IMAGE")
        || name.starts_with("X-SHARED-PHOTO")
}

impl Card {
    /// `None` for a text that is no vCard.
    pub fn read(vcf: &str) -> Option<Self> {
        struct Read {
            raw: String,
            text: String,
            quoted: bool,
        }
        let is = |line: &str, what: &str| line.trim().eq_ignore_ascii_case(what);
        let old = vcf.lines().take(MAX_ALL).any(|l| is(l, "VERSION:2.1"));
        let mut lines: Vec<Read> = Vec::new();
        for raw in vcf.split_inclusive('\n') {
            let text = raw.strip_suffix('\n').unwrap_or(raw);
            let text = text.strip_suffix('\r').unwrap_or(text);
            let folded = text.starts_with([' ', '\t']) || text.is_empty();
            // A line that quoted-printable cut in two, and not the next field.
            let goes_on = |l: &Read| {
                l.quoted
                    && l.text.ends_with('=')
                    && (old && !is(text, "END:VCARD") || !text.contains(':'))
            };
            let is_full = lines.len() == MAX_ALL;
            match lines.last_mut() {
                Some(l) if goes_on(l) && (old || !folded) => {
                    l.raw.push_str(raw);
                    l.text.pop();
                    l.text.push_str(text);
                }
                Some(l) if folded => {
                    l.raw.push_str(raw);
                    // Version 2.1 cuts at a space, which stays.
                    let from = usize::from(!old);
                    l.text.push_str(text.get(from..).unwrap_or_default());
                }
                _ if text.is_empty() => {}
                _ if is_full => return None,
                _ => {
                    let head = text.split(':').next().unwrap_or_default();
                    lines.push(Read {
                        raw: raw.to_owned(),
                        text: text.to_owned(),
                        quoted: head.to_ascii_uppercase().contains(QUOTED),
                    });
                }
            }
        }
        let mut depth = 0_usize;
        let mut out = Vec::with_capacity(lines.len());
        for Read { raw, text, .. } in lines {
            let mut line = Line::parse(&text)?;
            line.raw = raw;
            line.id = out.len();
            match line.name.as_str() {
                "BEGIN" => depth += 1,
                "END" => depth = depth.saturating_sub(1),
                _ => line.own = depth == 1,
            }
            out.push(line);
        }
        let is_card =
            |l: &Line, name: &str| l.name == name && l.value.eq_ignore_ascii_case("vcard");
        (is_card(out.first()?, "BEGIN") && is_card(out.last()?, "END") && depth == 0)
            .then_some(())?;
        // The last line may come without a break, and one may be added after it.
        if let Some(last) = out.last_mut()
            && !last.raw.ends_with('\n')
        {
            last.raw.push_str("\r\n");
        }
        let card = Self {
            lines: out,
            changed: false,
        };
        card.fits().then_some(card)
    }

    /// Whether it has few enough lines to be read again.
    pub fn fits(&self) -> bool {
        let all = self.lines.iter().filter(|l| !l.gone);
        let members = all
            .clone()
            .filter(|l| MEMBERS.contains(&l.name.as_str()))
            .count();
        let all = all.count();
        all <= MAX_ALL && all - members <= MAX_LINES
    }

    pub fn new(uid: &str) -> Self {
        let line = |name: &str, value: &str| Line::new(name, value.to_owned());
        let mut lines = vec![
            line("BEGIN", "VCARD"),
            line("VERSION", "3.0"),
            line("PRODID", super::PRODID),
            line("UID", uid),
            line("END", "VCARD"),
        ];
        for (id, l) in lines.iter_mut().enumerate() {
            l.id = id;
            l.own = !matches!(l.name.as_str(), "BEGIN" | "END");
        }
        Self {
            lines,
            changed: true,
        }
    }

    /// Writes what is of version 2.1 as version 3 does, and names the contact if nothing does.
    pub fn modernize(&mut self) {
        let version = self.value("VERSION").unwrap_or_default();
        let old = !matches!(version.trim(), "3.0" | "4.0");
        for l in self.lines.iter_mut().filter(|l| old || l.dated) {
            l.raw.clear();
            l.drop_param("CHARSET");
            let encoding = l.param("ENCODING").map(str::to_ascii_lowercase);
            match encoding.as_deref() {
                Some("base64" | "b") => {
                    l.set_param("ENCODING", "b");
                    l.value.retain(|c| !c.is_whitespace());
                }
                Some(_) => l.drop_param("ENCODING"),
                None => {}
            }
            self.changed = true;
        }
        if version.is_empty() {
            self.lines.insert(1, Line::new("VERSION", "3.0".into()));
            for (id, l) in self.lines.iter_mut().enumerate() {
                l.id = id;
            }
        } else if old {
            self.set("VERSION", "3.0".into());
        }
        if self.full_name().is_empty() {
            self.set("FN", escape(&self.name()));
        }
    }

    /// Has it written even when no line changed.
    pub const fn touch(&mut self) {
        self.changed = true;
    }

    pub const fn is_changed(&self) -> bool {
        self.changed
    }

    pub fn text(&self) -> String {
        let mut out =
            String::with_capacity(self.lines.iter().map(|l| l.raw.len()).sum::<usize>() + 256);
        for line in self.lines.iter().filter(|l| !l.gone) {
            line.write(&mut out);
        }
        out
    }

    fn all(&self, name: &str) -> impl Iterator<Item = (usize, &Line)> {
        self.lines
            .iter()
            .filter(move |l| l.own && !l.gone && l.name == name)
            .map(|l| (l.id, l))
    }

    fn first(&self, name: &str) -> Option<(usize, &Line)> {
        self.all(name).next()
    }

    fn value(&self, name: &str) -> Option<String> {
        self.first(name).map(|(_, l)| unescape(&l.value))
    }

    fn is_v4(&self) -> bool {
        self.first("VERSION")
            .is_some_and(|(_, l)| l.value.trim() == "4.0")
    }

    /// Without the start of its URI, as in [`Self::members`].
    pub fn uid(&self) -> Option<String> {
        self.value("UID")
            .map(|u| member_uid(&u).to_owned())
            .filter(|u| !u.is_empty())
    }

    pub fn set_uid(&mut self, uid: &str) {
        self.set("UID", uid.to_owned());
    }

    /// Changes line `at`, which is then written anew.
    fn change(&mut self, at: usize, with: impl FnOnce(&mut Line)) {
        if let Some(line) = self.lines.iter_mut().find(|l| l.id == at) {
            line.raw.clear();
            with(line);
            self.changed = true;
        }
    }

    /// Adds a line after the last one of its name, or at the end.
    fn add(&mut self, mut line: Line) -> usize {
        let id = self.lines.len();
        line.id = id;
        let same = self
            .lines
            .iter()
            .rposition(|l| l.own && l.name == line.name);
        let at = same.map_or_else(|| self.lines.len().saturating_sub(1), |at| at + 1);
        self.lines.insert(at, line);
        self.changed = true;
        id
    }

    /// Takes line `at` away, with the label nothing else of its group needs.
    fn remove(&mut self, at: usize) {
        let Some(line) = self.lines.iter_mut().find(|l| l.id == at) else {
            return;
        };
        line.gone = true;
        self.changed = true;
        let Some(group) = line.group.clone() else {
            return;
        };
        let of_group = |l: &Line| !l.gone && l.group.as_deref() == Some(&group);
        let is_label = |l: &Line| matches!(l.name.as_str(), "X-ABLABEL" | "X-ABADR");
        if !self.lines.iter().any(|l| of_group(l) && !is_label(l)) {
            for l in &mut self.lines {
                if of_group(l) {
                    l.gone = true;
                }
            }
        }
    }

    /// Replaces the first value of `name`; an empty one is taken away.
    fn set(&mut self, name: &str, value: String) {
        match self.first(name).map(|(at, l)| (at, l.value == value)) {
            Some((_, true)) => {}
            Some((at, _)) if value.is_empty() => self.remove(at),
            Some((at, _)) => self.change(at, |l| l.value = value),
            None if value.is_empty() => {}
            None => {
                self.add(Line::new(name, value));
            }
        }
    }

    pub fn stamp(&mut self) {
        self.set("REV", super::stamp());
    }

    /// The first label of each group.
    fn labels(&self) -> HashMap<&str, &Line> {
        let mut out = HashMap::new();
        for (_, l) in self.all("X-ABLABEL") {
            if let Some(group) = l.group.as_deref() {
                out.entry(group).or_insert(l);
            }
        }
        out
    }

    fn entries<T>(&self, name: &str, value: impl Fn(&Line) -> Option<T>) -> Vec<Entry<T>> {
        let labels = self.labels();
        self.all(name)
            .filter_map(|(at, l)| {
                let (kind, label) = named(l, &labels);
                Some(Entry {
                    at,
                    kind,
                    label,
                    value: value(l)?,
                })
            })
            .collect()
    }

    pub fn emails(&self) -> Vec<Entry<String>> {
        self.entries("EMAIL", |l| text_of(l, "mailto:"))
    }

    pub fn phones(&self) -> Vec<Entry<String>> {
        self.entries("TEL", |l| text_of(l, "tel:"))
    }

    pub fn addresses(&self) -> Vec<Entry<Address>> {
        self.entries("ADR", |l| {
            let parts = components(&l.value);
            let part = |i: usize| {
                parts
                    .get(i)
                    .map_or_else(String::new, |p| p.trim().to_owned())
            };
            let more = [part(0), part(1)];
            let found = Address {
                street: part(2),
                town: part(3),
                region: part(4),
                code: part(5),
                country: part(6),
                more: more
                    .into_iter()
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(", "),
            };
            (!found.is_empty()).then_some(found)
        })
    }

    /// Changes the kind of line `at`, and drops the name another app gave it.
    fn set_kind(&mut self, at: usize, kind: Kind) {
        let Some(line) = self.lines.iter().find(|l| l.id == at) else {
            return;
        };
        if named(line, &self.labels()) == (kind, None) {
            return;
        }
        let group = line.group.clone();
        self.change(at, |l| l.set_kind(kind));
        if let Some(group) = group {
            for l in &mut self.lines {
                if l.name == "X-ABLABEL" && l.group.as_ref() == Some(&group) {
                    l.gone = true;
                }
            }
        }
    }

    /// Makes the lines `name` those of `list`: `at` is `None` for a new one, and a kind of
    /// `None` stays.
    fn set_values(
        &mut self,
        name: &str,
        prefix: &str,
        list: &[(Option<usize>, Option<Kind>, String)],
    ) {
        let old: Vec<(usize, String)> = self
            .all(name)
            .filter_map(|(at, l)| Some((at, text_of(l, prefix)?)))
            .collect();
        for (at, _) in &old {
            if !list.iter().any(|(a, ..)| *a == Some(*at)) {
                self.remove(*at);
            }
        }
        for (at, kind, value) in list {
            if let Some((at, was)) = old.iter().find(|(a, _)| Some(*a) == *at) {
                if was.trim() != value {
                    self.change(*at, |l| {
                        l.value = if has_prefix(&l.value, prefix) {
                            let kept = |c: &char| !c.is_whitespace() && *c != '/';
                            format!("{prefix}{}", value.chars().filter(kept).collect::<String>())
                        } else {
                            escape(value)
                        };
                    });
                }
                if let Some(kind) = kind {
                    self.set_kind(*at, *kind);
                }
                continue;
            }
            let mut line = Line::new(name, escape(value));
            if name == "EMAIL" && !self.is_v4() {
                line.set_param("TYPE", "INTERNET");
            }
            line.set_kind(kind.unwrap_or(Kind::Other));
            self.add(line);
        }
    }

    pub fn set_emails(&mut self, list: &[(Option<usize>, Option<Kind>, String)]) {
        self.set_values("EMAIL", "mailto:", list);
    }

    pub fn set_phones(&mut self, list: &[(Option<usize>, Option<Kind>, String)]) {
        self.set_values("TEL", "tel:", list);
    }

    pub fn set_addresses(&mut self, list: &[(Option<usize>, Option<Kind>, Address)]) {
        let old = self.addresses();
        for e in &old {
            if !list.iter().any(|(a, ..)| *a == Some(e.at)) {
                self.remove(e.at);
            }
        }
        for (at, kind, new) in list {
            let parts = [
                (2, new.street.as_str()),
                (3, new.town.as_str()),
                (5, new.code.as_str()),
                (6, new.country.as_str()),
            ];
            if let Some(e) = old.iter().find(|e| Some(e.at) == *at) {
                let was = &e.value;
                if [&was.street, &was.town, &was.code, &was.country]
                    != [&new.street, &new.town, &new.code, &new.country]
                {
                    self.change(e.at, |l| {
                        l.value = with_parts(&l.value, &parts);
                        // The address as printed is no longer this one.
                        l.drop_param("LABEL");
                    });
                }
                if let Some(kind) = kind {
                    self.set_kind(e.at, *kind);
                }
                continue;
            }
            let mut line = Line::new("ADR", with_parts(";;;;;;", &parts));
            line.set_kind(kind.unwrap_or(Kind::Other));
            self.add(line);
        }
    }

    /// First and last name, as far as the contact tells them apart.
    pub fn names(&self) -> (String, String) {
        if let Some((_, n)) = self.first("N") {
            let parts = components(&n.value);
            let part = |i: usize| {
                parts
                    .get(i)
                    .map_or_else(String::new, |p| p.trim().to_owned())
            };
            if parts.iter().any(|p| !p.trim().is_empty()) {
                return (part(1), part(0));
            }
        }
        let name = self.full_name();
        if name.is_empty() || name == self.nameless() {
            return Default::default();
        }
        match name.rsplit_once(' ') {
            Some((first, last)) => (first.trim().to_owned(), last.to_owned()),
            None => (name, String::new()),
        }
    }

    fn full_name(&self) -> String {
        self.value("FN").unwrap_or_default().trim().to_owned()
    }

    /// The parts of the name in the order they are said.
    fn said(&self) -> String {
        let parts = self
            .first("N")
            .map_or_else(Vec::new, |(_, n)| components(&n.value));
        let mut out = String::new();
        for i in [3, 1, 2, 0, 4] {
            if let Some(p) = parts.get(i).map(|p| p.trim()).filter(|p| !p.is_empty()) {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(p);
            }
        }
        out
    }

    /// The name shown, or what tells the contact apart without one.
    pub fn name(&self) -> String {
        [self.full_name(), self.said()]
            .into_iter()
            .find(|n| !n.is_empty())
            .unwrap_or_else(|| self.nameless())
    }

    /// The ways apps make the name shown from the parts of a name.
    fn made(&self, first: &str, last: &str) -> [String; 4] {
        let two = |a: &str, b: &str| format!("{a} {b}").trim().to_owned();
        let comma = if first.is_empty() || last.is_empty() {
            String::new()
        } else {
            format!("{last}, {first}")
        };
        [self.said(), two(first, last), two(last, first), comma]
    }

    /// The name shown, when it is not made of the first and last name: "Mum".
    pub fn own_name(&self) -> Option<String> {
        let full = self.full_name();
        let (first, last) = self.names();
        let is_own = !full.is_empty()
            && (full != self.nameless() || !self.said().is_empty())
            && !self.made(&first, &last).contains(&full);
        is_own.then_some(full)
    }

    /// Names the contact, last: `was` is [`Self::names`] and `auto` [`Self::nameless`] before
    /// anything else changed. `shown` is the name it is shown with, empty for the one made of
    /// the others, `None` when nobody changed it.
    pub fn set_names(
        &mut self,
        first: &str,
        last: &str,
        shown: Option<&str>,
        was: &(String, String),
        auto: &str,
    ) {
        let full = self.full_name();
        // A person may be shown as their company.
        let is_named = !self.said().is_empty();
        let is_auto = full.is_empty() || !is_named && (full == auto || full == self.nameless());
        let way = self.made(&was.0, &was.1).iter().position(|n| *n == full);
        let changed = (was.0.as_str(), was.1.as_str()) != (first, last);
        if changed {
            let old = self.first("N").map_or(";;;;", |(_, l)| &l.value).to_owned();
            self.set("N", with_parts(&old, &[(0, last), (1, first)]));
        }
        let named = !first.is_empty() || !last.is_empty();
        let name = match shown {
            Some(own) if !own.is_empty() => Some(own.to_owned()),
            Some(_) => Some(self.said()),
            None if is_auto && (changed || !named || full.is_empty()) => Some(self.said()),
            None if changed && !is_auto => way.map(|w| {
                let [said, ..] = self.made(first, last);
                let new = std::mem::take(&mut self.made(first, last)[w]);
                if new.is_empty() { said } else { new }
            }),
            None => None,
        };
        if let Some(name) = name {
            let name = if name.is_empty() {
                self.nameless()
            } else {
                name
            };
            self.set("FN", escape(&name));
        }
        // Version 3 wants one, even empty.
        if self.first("N").is_none() && self.first("PRODID").is_some_and(|(_, l)| l.raw.is_empty())
        {
            self.set("N", ";;;;".into());
        }
    }

    /// What a contact without a name is called: its company, first address or number.
    pub fn nameless(&self) -> String {
        let first = |l: Vec<Entry<String>>| l.into_iter().next().map(|e| e.value);
        Some(self.org())
            .filter(|o| !o.is_empty())
            .or_else(|| first(self.emails()))
            .or_else(|| first(self.phones()))
            .unwrap_or_default()
    }

    /// The company, without its departments.
    pub fn org(&self) -> String {
        self.first("ORG")
            .and_then(|(_, l)| components(&l.value).into_iter().next())
            .unwrap_or_default()
            .trim()
            .to_owned()
    }

    pub fn departments(&self) -> Vec<String> {
        let parts = self
            .first("ORG")
            .map_or_else(Vec::new, |(_, l)| components(&l.value));
        parts
            .into_iter()
            .skip(1)
            .filter(|p| !p.trim().is_empty())
            .collect()
    }

    pub fn set_org(&mut self, org: &str) {
        let was = self.org();
        if was == org {
            return;
        }
        let old = self
            .first("ORG")
            .map_or_else(String::new, |(_, l)| l.value.clone());
        let new = with_parts(&old, &[(0, org)]);
        let empty = components(&new).iter().all(|p| p.trim().is_empty());
        self.set("ORG", if empty { String::new() } else { new });
    }

    pub fn job(&self) -> String {
        self.value("TITLE").unwrap_or_default().trim().to_owned()
    }

    pub fn set_job(&mut self, job: &str) {
        if self.job() != job {
            self.set("TITLE", escape(job));
        }
    }

    pub fn note(&self) -> String {
        self.value("NOTE").unwrap_or_default().trim().to_owned()
    }

    pub fn set_note(&mut self, note: &str) {
        if self.note() != note {
            self.set("NOTE", escape(note));
        }
    }

    pub fn birthday(&self) -> Option<Birthday> {
        read_birthday(self.first("BDAY")?.1)
    }

    /// A birthday this page can't read, as it is written.
    pub fn odd_birthday(&self) -> Option<String> {
        let (_, l) = self.first("BDAY")?;
        read_birthday(l).is_none().then(|| unescape(&l.value))
    }

    pub fn set_birthday(&mut self, new: Option<Birthday>) {
        if self.birthday() == new {
            return;
        }
        let v4 = self.is_v4();
        match (self.first("BDAY").map(|(at, _)| at), new) {
            (Some(at), Some(b)) => {
                let Line { params, value, .. } = birthday_line(b, v4);
                self.change(at, |l| {
                    l.drop_param("X-APPLE-OMIT-YEAR");
                    l.drop_param("VALUE");
                    l.params.extend(params);
                    l.value = value;
                });
            }
            (Some(at), None) => self.remove(at),
            (None, Some(b)) => {
                self.add(birthday_line(b, v4));
            }
            (None, None) => {}
        }
    }

    pub fn groups(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.all("CATEGORIES")
            .flat_map(|(_, l)| {
                cut_in(&l.value, ',', MAX_GROUPS + 1)
                    .into_iter()
                    .take(MAX_GROUPS)
            })
            .map(|g| group_name(g).into_owned())
            .filter(|g| !g.is_empty() && seen.insert(g.clone()))
            .take(MAX_GROUPS)
            .collect()
    }

    fn in_group(&self, group: &str) -> bool {
        self.all("CATEGORIES")
            .flat_map(|(_, l)| cut(&l.value, ','))
            .any(|g| group_name(g) == group)
    }

    pub fn add_group(&mut self, group: &str) {
        self.add_groups(&[group.to_owned()]);
    }

    fn add_groups(&mut self, groups: &[String]) {
        let mut new: HashSet<&str> = groups.iter().map(String::as_str).collect();
        for g in self.all("CATEGORIES").flat_map(|(_, l)| cut(&l.value, ',')) {
            if new.is_empty() {
                return;
            }
            new.remove(group_name(g).as_ref());
        }
        let new: Vec<String> = groups
            .iter()
            .filter(|g| new.remove(g.as_str()))
            .map(|g| escape(g))
            .collect();
        if new.is_empty() {
            return;
        }
        let new = new.join(",");
        if let Some((at, _)) = self.first("CATEGORIES") {
            self.change(at, |l| {
                if !l.value.trim().is_empty() {
                    l.value.push(',');
                }
                l.value.push_str(&new);
            });
        } else {
            self.add(Line::new("CATEGORIES", new));
        }
    }

    /// Takes `group` away, or names it `new`.
    pub fn swap_group(&mut self, group: &str, new: Option<&str>) {
        let new = new.filter(|n| !self.in_group(n));
        let lines: Vec<(usize, String)> = self
            .all("CATEGORIES")
            .map(|(at, l)| (at, l.value.clone()))
            .collect();
        for (at, value) in lines {
            let is_it = |g: &str| group_name(g) == group;
            if !cut(&value, ',').into_iter().any(is_it) {
                continue;
            }
            let kept: Vec<Cow<str>> = cut(&value, ',')
                .into_iter()
                .filter_map(|g| match new {
                    _ if !is_it(g) => Some(Cow::Borrowed(g)),
                    Some(new) => Some(Cow::Owned(escape(new))),
                    None => None,
                })
                .collect();
            if kept.iter().all(|g| g.trim().is_empty()) {
                self.remove(at);
            } else {
                let value = kept.join(",");
                self.change(at, |l| l.value = value);
            }
        }
    }

    /// Whether it is a group and not a person, as iPhones and some Android apps write them.
    pub fn is_group(&self) -> bool {
        KINDS
            .iter()
            .filter_map(|k| self.first(k))
            .any(|(_, l)| l.value.trim().eq_ignore_ascii_case("group"))
    }

    /// The UIDs of the people of a group.
    pub fn members(&self) -> Vec<String> {
        MEMBERS
            .iter()
            .flat_map(|m| self.all(m))
            .map(|(_, l)| member_uid(&l.value).to_owned())
            .collect()
    }

    /// Adds a person to a group, or takes them away.
    pub fn set_member(&mut self, uid: &str, on: bool) {
        let uid = member_uid(uid);
        let found: Vec<usize> = MEMBERS
            .iter()
            .flat_map(|m| self.all(m))
            .filter(|(_, l)| member_uid(&l.value) == uid)
            .map(|(at, _)| at)
            .collect();
        if on && found.is_empty() {
            let name = MEMBERS[usize::from(self.first(KINDS[0]).is_none())];
            self.add(Line::new(name, format!("urn:uuid:{uid}")));
        } else if !on {
            for at in found {
                self.remove(at);
            }
        }
    }

    pub fn new_group(uid: &str, name: &str) -> Self {
        let mut card = Self::new(uid);
        card.add(Line::new("FN", escape(name)));
        card.add(Line::new("N", format!("{};;;;", escape(name))));
        card.add(Line::new(KINDS[1], "group".into()));
        card
    }

    pub fn rename_group(&mut self, name: &str) {
        self.set("FN", escape(name));
        if self.first("N").is_some() {
            self.set("N", format!("{};;;;", escape(name)));
        }
    }

    /// Whether it says it has a photo that is in it, and not at some address.
    pub fn has_photo(&self) -> bool {
        self.first("PHOTO")
            .is_some_and(|(_, l)| photo_text(l).is_some())
    }

    pub fn photo(&self) -> Option<(Image, Vec<u8>)> {
        let bytes = decoded(photo_text(self.first("PHOTO")?.1)?)?;
        Some((Image::of(&bytes)?, bytes))
    }

    /// Replaces the photo shown with one that was checked, or takes all away.
    pub fn set_photo(&mut self, photo: Option<(Image, &[u8])>) {
        let Some((image, bytes)) = photo else {
            let old: Vec<usize> = self.all("PHOTO").map(|(at, _)| at).collect();
            for at in old {
                self.remove(at);
            }
            return;
        };
        let (data, v4) = (STANDARD.encode(bytes), self.is_v4());
        let write = |l: &mut Line| {
            l.params.clear();
            set_data(l, image.mime, data, v4);
        };
        if let Some((at, _)) = self.first("PHOTO") {
            self.change(at, write);
        } else {
            let mut line = Line::new("PHOTO", String::new());
            write(&mut line);
            self.add(line);
        }
    }

    /// The fields no form here shows, with their text when it can be read.
    pub fn others(&self) -> Vec<(String, Option<String>)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for l in self.lines.iter().filter(|l| l.own && !l.gone) {
            let name = l.name.as_str();
            let first = seen.insert(name);
            let shown = match name {
                "FN" | "N" | "ORG" | "TITLE" | "NOTE" | "BDAY" | "PHOTO" => first,
                "EMAIL" | "TEL" | "CATEGORIES" => true,
                "ADR" => components(&l.value).iter().any(|p| !p.trim().is_empty()),
                name => is_technical(name) || MEMBERS.contains(&name),
            };
            if shown || l.value.trim().is_empty() {
                continue;
            }
            let binary = matches!(name, "PHOTO" | "LOGO" | "SOUND" | "KEY") || l.value.len() > 1000;
            let parts = components(&l.value);
            let parts: Vec<&str> = parts
                .iter()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .collect();
            let text = parts.join(", ");
            out.push((
                name.to_owned(),
                (!binary && !text.is_empty()).then_some(text),
            ));
        }
        out
    }

    /// Adds to this contact all that only `other` says.
    pub fn absorb(&mut self, other: &Self) {
        let v4 = self.is_v4();
        let is_other = other.is_v4() != v4;
        let labels = other.labels();
        let mut mine: Vec<Said> = {
            let labels = self.labels();
            let own = self.lines.iter().filter(|l| l.own && !l.gone);
            own.map(|l| Said::of(l, &labels)).collect()
        };
        let mut used: HashSet<String> = self
            .lines
            .iter()
            .filter_map(|l| Some(l.group.as_ref()?.to_ascii_lowercase()))
            .collect();
        let mut next = 0_usize;
        let mut free = || loop {
            next += 1;
            let group = format!("item{next}");
            if used.insert(group.clone()) {
                return group;
            }
        };
        // The groups of the other one, and what they are called here.
        let mut groups: HashMap<&str, String> = HashMap::new();
        for l in other.lines.iter().filter(|l| l.own && !l.gone) {
            let name = l.name.as_str();
            match name {
                // Labels are kept with the line they are about.
                "FN" | "N" | "CATEGORIES" | "NOTE" | "X-ABLABEL" | "X-ABADR" => continue,
                _ if is_technical(name) || MEMBERS.contains(&name) => continue,
                // A contact has one of these only: another one goes in the note.
                "BDAY" | "ANNIVERSARY" | "GENDER" if self.first(name).is_some() => continue,
                _ => {}
            }
            let mut new = l.clone();
            if is_other {
                convert(&mut new, v4);
            }
            let mut said = Said::of(&new, &labels);
            let same: Vec<usize> = (0..mine.len()).filter(|i| mine[*i].is(&said)).collect();
            let is_known = |i: &&usize| said.label.is_none() || mine[**i].label == said.label;
            if let Some(&i) = same.iter().find(is_known) {
                let m = &mut mine[i];
                if m.kind == Kind::Other && m.label.is_none() && said.kind != Kind::Other {
                    m.kind = said.kind;
                    let at = m.at;
                    self.set_kind(at, said.kind);
                }
                continue;
            }
            if let Some(i) = same.into_iter().find(|i| mine[*i].label.is_none()) {
                if let Some(label) = l.group.as_deref().and_then(|g| labels.get(g)) {
                    self.set_label(mine[i].at, mine[i].kind, label, &mut free);
                }
                mine[i].label = said.label;
                continue;
            }
            if let Some(old) = l.group.as_deref() {
                let known = groups.get(old).cloned();
                let group = known.clone().unwrap_or_else(&mut free);
                new.raw.clear();
                new.group = Some(group.clone());
                said.at = self.add(new);
                if known.is_none() {
                    for name in ["X-ABLABEL", "X-ABADR"] {
                        for (_, l) in other.all(name) {
                            if l.group.as_deref() == Some(old) {
                                self.add_to(&group, l);
                            }
                        }
                    }
                    groups.insert(old, group);
                }
            } else {
                said.at = self.add(new);
            }
            mine.push(said);
        }
        self.add_groups(&other.groups());
        let mut note = self.note();
        let mut more = |text: String| {
            if !text.is_empty() && !note.contains(&text) {
                if !note.is_empty() {
                    note.push_str("\n\n");
                }
                note.push_str(&text);
            }
        };
        for (_, l) in other.all("NOTE") {
            more(unescape(&l.value).trim().to_owned());
        }
        for (name, sign) in [("BDAY", "🎂"), ("ANNIVERSARY", "💍"), ("GENDER", "⚧")] {
            if let (Some((_, mine)), Some((_, theirs))) = (self.first(name), other.first(name))
                && !same_date(mine, theirs)
            {
                more(format!("{sign} {}", unescape(&theirs.value)));
            }
        }
        self.set_note(&note);
    }

    /// Gives line `at`, of this `kind`, a label in place of one of Apple's own.
    fn set_label(&mut self, at: usize, kind: Kind, label: &Line, free: impl FnOnce() -> String) {
        let live = |l: &&Line| l.own && !l.gone;
        let group = self.lines.iter().find(|l| l.id == at);
        let group = group.and_then(|l| l.group.clone());
        let of_group = |l: &&Line| live(l) && group.is_some() && l.group == group;
        let old = self
            .lines
            .iter()
            .filter(of_group)
            .find(|l| l.name == "X-ABLABEL");
        let old = old.map(|l| l.id);
        let is_shared = self
            .lines
            .iter()
            .filter(of_group)
            .any(|l| l.id != at && !matches!(l.name.as_str(), "X-ABLABEL" | "X-ABADR"));
        if old.is_some() && kind != Kind::Other {
            self.change(at, |l| l.set_kind(kind));
        }
        match (old, group) {
            (Some(old), _) if !is_shared => self.change(old, |l| {
                l.params.clone_from(&label.params);
                l.value.clone_from(&label.value);
            }),
            (None, Some(group)) if !is_shared => self.add_to(&group, label),
            (_, was) => {
                let group = free();
                let more: Vec<Line> = self
                    .all("X-ABADR")
                    .filter(|(_, l)| was.is_some() && l.group == was)
                    .map(|(_, l)| l.clone())
                    .collect();
                self.change(at, |l| l.group = Some(group.clone()));
                self.add_to(&group, label);
                for line in &more {
                    self.add_to(&group, line);
                }
            }
        }
    }

    /// Adds a copy of `line`, of another contact, to a group of this one.
    fn add_to(&mut self, group: &str, line: &Line) {
        let mut line = line.clone();
        line.raw.clear();
        line.group = Some(group.to_owned());
        self.add(line);
    }

    /// Names the contact with a name said whole.
    pub fn rename(&mut self, name: &str) {
        if self.full_name() != name {
            self.set("FN", escape(name));
            self.set("N", super::structured_name(name));
        }
    }

    /// Gives this contact the name of `other`.
    pub fn take_name(&mut self, other: &Self) {
        let name = |c: &Self, name: &str| c.first(name).map(|(_, l)| l.value.clone());
        self.set("FN", escape(&other.name()));
        if let Some(n) = name(other, "N") {
            self.set("N", n);
        } else {
            let (first, last) = other.names();
            self.set("N", with_parts(";;;;", &[(0, &last), (1, &first)]));
        }
    }
}

/// The kind of a line, and the name that says more than it.
fn named(line: &Line, labels: &HashMap<&str, &Line>) -> (Kind, Option<String>) {
    let kind = line.kind();
    let label = line.group.as_deref().and_then(|g| labels.get(g));
    let label = label
        .map(|l| label_name(&l.value))
        .filter(|l| !l.is_empty());
    label.map_or((kind, None), |l| match l.to_ascii_lowercase().as_str() {
        "home" => (Kind::Home, None),
        "work" => (Kind::Work, None),
        "mobile" => (Kind::Mobile, None),
        "other" => (Kind::Other, None),
        _ => (kind, Some(l)),
    })
}

fn has_prefix(value: &str, prefix: &str) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

/// The text of an address or number, without the start of its URI. `None` when empty.
fn text_of(line: &Line, prefix: &str) -> Option<String> {
    let value = if has_prefix(&line.value, prefix) {
        line.value[prefix.len()..].to_owned()
    } else {
        unescape(&line.value)
    };
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn member_uid(value: &str) -> &str {
    let value = value.trim();
    if has_prefix(value, "urn:uuid:") {
        &value[9..]
    } else {
        value
    }
}

/// The base64 of a photo: that of version 3, or a `data:` of version 4.
fn photo_text(line: &Line) -> Option<&str> {
    let value = line.value.trim();
    if has_prefix(value, "data:") {
        let (kind, data) = value.split_once(',')?;
        return kind
            .to_ascii_lowercase()
            .ends_with(";base64")
            .then_some(data);
    }
    let coded = line
        .param("ENCODING")
        .is_some_and(|e| e.eq_ignore_ascii_case("b") || e.eq_ignore_ascii_case("base64"));
    (coded && !value.is_empty()).then_some(value)
}

/// Data in a contact: its field, its type in version 3 and in version 4.
const TYPES: [(&str, &str, &str); 4] = [
    ("KEY", "PGP", "application/pgp-keys"),
    ("KEY", "X509", "application/pkix-cert"),
    ("SOUND", "WAVE", "audio/wav"),
    ("SOUND", "WAV", "audio/wav"),
];

fn mime_of(line: &Line) -> String {
    let kind = line.types().find(|t| !t.eq_ignore_ascii_case("pref"));
    let kind = kind.unwrap_or_default().to_ascii_lowercase();
    let known = TYPES
        .iter()
        .find(|(name, v3, _)| line.name == *name && v3.eq_ignore_ascii_case(&kind));
    match (line.name.as_str(), kind.as_str()) {
        _ if kind.contains('/') => kind,
        _ if known.is_some() => known.map_or_else(String::new, |t| t.2.to_owned()),
        ("PHOTO" | "LOGO", "" | "jpg") => "image/jpeg".to_owned(),
        ("PHOTO" | "LOGO", _) => format!("image/{kind}"),
        ("SOUND", k) if !k.is_empty() => format!("audio/{kind}"),
        _ => "application/octet-stream".to_owned(),
    }
}

/// Writes data in `line`, as each version has it.
fn set_data(line: &mut Line, mime: &str, data: String, v4: bool) {
    for name in ["ENCODING", "TYPE", "VALUE"] {
        line.drop_param(name);
    }
    if v4 {
        line.value = format!("data:{mime};base64,{data}");
        return;
    }
    line.value = data;
    line.set_param("ENCODING", "b");
    let known = TYPES.iter().find(|t| line.name == t.0 && mime == t.2);
    let kind = known.map_or_else(
        || {
            let short = mime.strip_prefix("image/");
            short
                .or_else(|| mime.strip_prefix("audio/"))
                .unwrap_or(mime)
        },
        |t| t.1,
    );
    if mime != "application/octet-stream" {
        line.set_param("TYPE", &kind.to_ascii_uppercase());
    }
}

/// What a line says, to find the same in another contact.
struct Said {
    at: usize,
    name: String,
    parts: Vec<String>,
    /// What its parameters add.
    more: Vec<String>,
    kind: Kind,
    label: Option<String>,
}

impl Said {
    fn of(line: &Line, labels: &HashMap<&str, &Line>) -> Self {
        let name = line.name.as_str();
        let has_kind = matches!(name, "TEL" | "EMAIL" | "ADR");
        let is_data = matches!(name, "PHOTO" | "LOGO" | "SOUND" | "KEY");
        let parts = match name {
            "TEL" => vec![text_of(line, "tel:").unwrap_or_default()],
            "EMAIL" => vec![text_of(line, "mailto:").unwrap_or_default().to_lowercase()],
            _ if is_data => {
                let data = photo_text(line).unwrap_or(&line.value);
                vec![data.split_whitespace().collect()]
            }
            _ => {
                let mut parts: Vec<String> = components(&line.value)
                    .iter()
                    .map(|p| p.trim().to_lowercase())
                    .collect();
                while parts.last().is_some_and(String::is_empty) {
                    parts.pop();
                }
                parts
            }
        };
        let mut more = Vec::new();
        for p in line.params.iter().filter(|_| !is_data) {
            let is_plain = match p.name.as_str() {
                "PREF" | "PID" | "ALTID" | "VALUE" | "ENCODING" | "CHARSET" => true,
                "TYPE" | "LABEL" => has_kind,
                _ => false,
            };
            if !is_plain {
                let values = p.values.iter().flat_map(|v| v.split(','));
                let values = values.take(MAX_PARTS).map(|v| v.trim().to_lowercase());
                more.extend(
                    values
                        .filter(|v| v != "pref")
                        .map(|v| format!("{}={v}", p.name)),
                );
            }
        }
        more.sort_unstable();
        let (kind, label) = named(line, labels);
        Self {
            at: line.id,
            name: name.to_owned(),
            parts,
            more,
            kind: if has_kind { kind } else { Kind::Other },
            label,
        }
    }

    /// Whether `other` says nothing new, but for its label.
    fn is(&self, other: &Self) -> bool {
        self.name == other.name
            && (self.parts == other.parts
                || self.name == "TEL" && same_number(&self.parts[0], &other.parts[0]))
            && other.more.iter().all(|m| self.more.contains(m))
    }
}

fn same_date(a: &Line, b: &Line) -> bool {
    match (read_birthday(a), read_birthday(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a.value.trim().eq_ignore_ascii_case(b.value.trim()),
    }
}

/// Rewrites a line of the other version, where the two differ.
fn convert(line: &mut Line, v4: bool) {
    match line.name.as_str() {
        "PHOTO" | "LOGO" | "SOUND" | "KEY" => {
            let Some(data) = photo_text(line) else { return };
            let data = data.to_owned();
            let mime = if has_prefix(&line.value, "data:") {
                let kind = line.value[5..].split([';', ',']).next();
                kind.unwrap_or_default().to_owned()
            } else {
                mime_of(line)
            };
            line.raw.clear();
            set_data(line, &mime, data, v4);
        }
        "BDAY" => {
            if let Some(b) = read_birthday(line) {
                *line = birthday_line(b, v4);
            }
        }
        "TEL" | "EMAIL" => {
            let prefix = if line.name == "TEL" {
                "tel:"
            } else {
                "mailto:"
            };
            if !v4 && has_prefix(&line.value, prefix) {
                line.raw.clear();
                line.value = escape(&line.value[prefix.len()..]);
                line.drop_param("VALUE");
            }
            if let Some(at) = line.params.iter().position(|p| p.name == "PREF")
                && !v4
            {
                line.raw.clear();
                line.params.remove(at);
                line.params.push(Param {
                    name: "TYPE".into(),
                    values: vec!["PREF".into()],
                });
            }
        }
        _ => {}
    }
}

impl Birthday {
    #[must_use]
    pub fn is_valid(self) -> bool {
        // 29 February exists without a year too.
        let year = self.year.unwrap_or(2000);
        (1..=9999).contains(&year) && NaiveDate::from_ymd_opt(year, self.month, self.day).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustical_ical::AddressObject;

    /// As an iPhone writes it, with what no page knows.
    const V3: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Apple Inc.//iOS 26.1//EN\r\n\
N:Sato;Hana;Marie;Dr;\r\nFN:Dr Hana Marie Sato\r\nNICKNAME:Hanako\r\nORG:Quay Books;Paper\\, ink;\r\n\
EMAIL;type=INTERNET;type=HOME;type=pref:hana@example.org\r\n\
item1.EMAIL;type=INTERNET:hana@quaybooks.example.org\r\nitem1.X-ABLabel:Shop\r\n\
TEL;type=CELL;type=VOICE;type=pref:+44 7700 900136\r\n\
item2.ADR;type=HOME;type=pref:;;12 Quay Street\\nFloor 2;Bristol;Avon;BS1 4ND;United King\r\n dom\r\n\
item2.X-ABADR:gb\r\nitem3.URL;type=pref:https://quaybooks.example.org\r\n\
item3.X-ABLabel:_$!<HomePage>!$_\r\nBDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29\r\n\
NOTE:Likes tea\\; hates coffee\r\nX-SOCIALPROFILE;type=mastodon;x-user=hana:https://social.example/@h\r\n ana\r\n\
CATEGORIES:Friends,Book\\, club\r\nPHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC\r\n 56t6BAAAAAElFTkSuQmCC\r\n\
UID:hana-1\r\nREV:2026-01-02T03:04:05Z\r\nEND:VCARD\r\n";
    const V4: &str = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:urn:uuid:karl-1\r\nFN;ALTID=1:Karl Weber\r\n\
FN;ALTID=1;LANGUAGE=el:Καρλ Βέμπερ\r\nN;SORT-AS=\"Weber,Karl\":Weber;Karl;;;\r\n\
TEL;VALUE=uri;PREF=1;TYPE=\"voice,home\":tel:+44-7700-900146;ext=5\r\n\
EMAIL;PID=1.1:karl@example.org\r\nADR;LABEL=\"1 Mill Lane^nLeeds\":;;1 Mill Lane;Leeds;;LS1;\r\n\
BDAY:--0412\r\nRELATED;TYPE=friend:urn:uuid:hana-1\r\nEND:VCARD\r\n";

    fn card(vcf: &str) -> Card {
        AddressObject::from_vcf(vcf.into()).unwrap();
        Card::read(vcf).unwrap()
    }

    /// The lines of the text of `card` that are not in `vcf`, and those that are gone.
    fn diff(vcf: &str, card: &Card) -> (Vec<String>, Vec<String>) {
        let text = card.text();
        AddressObject::from_vcf(text.clone()).unwrap();
        let only = |a: &str, b: &str| -> Vec<String> {
            let b: Vec<&str> = b.lines().collect();
            a.lines()
                .filter(|l| !b.contains(l))
                .map(str::to_owned)
                .collect()
        };
        (only(&text, vcf), only(vcf, &text))
    }

    fn list(entries: &[Entry<String>]) -> Vec<(Option<usize>, Option<Kind>, String)> {
        // As the form does: a name another app gave stays unless a kind is chosen.
        let kind = |e: &Entry<String>| e.label.is_none().then_some(e.kind);
        entries
            .iter()
            .map(|e| (Some(e.at), kind(e), e.value.clone()))
            .collect()
    }

    #[test]
    fn what_did_not_change_keeps_its_bytes() {
        for vcf in [V3, V4, &V3.replace("\r\n", "\n"), V3.trim_end()] {
            let mut c = card(vcf);
            let (first, last) = c.names();
            let (was, auto) = (c.names(), c.nameless());
            c.set_org(&c.org());
            c.set_job(&c.job());
            c.set_note(&c.note());
            c.set_birthday(c.birthday());
            c.set_emails(&list(&c.emails()));
            c.set_phones(&list(&c.phones()));
            let places: Vec<_> = c
                .addresses()
                .into_iter()
                .map(|a| (Some(a.at), Some(a.kind), a.value))
                .collect();
            c.set_addresses(&places);
            c.set_names(&first, &last, None, &was, &auto);
            for g in c.groups() {
                c.add_group(&g);
            }
            assert!(!c.is_changed());
            assert_eq!(c.text().trim_end(), vcf.trim_end());
        }
    }

    #[test]
    fn a_change_rewrites_its_line_only() {
        let mut c = card(V3);
        assert_eq!(c.names(), ("Hana".into(), "Sato".into()));
        assert_eq!(
            c.birthday(),
            Some(Birthday {
                year: None,
                month: 2,
                day: 29
            })
        );
        assert_eq!(c.departments(), ["Paper, ink"]);
        let emails = c.emails();
        assert_eq!((emails[0].kind, &emails[0].label), (Kind::Home, &None));
        assert_eq!(emails[1].label.as_deref(), Some("Shop"));
        let (was, auto) = (c.names(), c.nameless());
        c.set_names("Hana", "Tern", None, &was, &auto);
        c.set_org("Tern & Co");
        c.set_phones(&[(Some(c.phones()[0].at), None, "+44 7700 900999".into())]);
        let (new, gone) = diff(V3, &c);
        assert_eq!(
            new,
            [
                "N:Tern;Hana;Marie;Dr;",
                "FN:Dr Hana Marie Tern",
                "ORG:Tern & Co;Paper\\, ink;",
                "TEL;TYPE=CELL;TYPE=VOICE;TYPE=pref:+44 7700 900999",
            ]
        );
        assert_eq!(gone.len(), 4);

        let mut c = card(V4);
        assert_eq!(c.phones()[0].value, "+44-7700-900146;ext=5");
        assert_eq!(c.phones()[0].kind, Kind::Home);
        let mut place = c.addresses().remove(0);
        place.value.town = "York".into();
        c.set_addresses(&[(Some(place.at), None, place.value)]);
        c.set_phones(&[(
            Some(c.phones()[0].at),
            Some(Kind::Mobile),
            "+44 7700 900147".into(),
        )]);
        c.set_birthday(Some(Birthday {
            year: Some(1980),
            month: 4,
            day: 12,
        }));
        let (new, gone) = diff(V4, &c);
        assert_eq!(
            new,
            [
                "TEL;VALUE=uri;PREF=1;TYPE=voice,CELL:tel:+447700900147",
                "ADR:;;1 Mill Lane;York;;LS1;",
                "BDAY:19800412",
            ]
        );
        assert_eq!(gone.len(), 3);
    }

    #[test]
    fn a_value_goes_with_its_label_only() {
        let mut c = card(V3);
        let emails = c.emails();
        // The label is another app's: it goes when the kind changes, or with its address.
        c.set_emails(&[
            (
                Some(emails[0].at),
                Some(Kind::Home),
                emails[0].value.clone(),
            ),
            (
                Some(emails[1].at),
                Some(Kind::Work),
                emails[1].value.clone(),
            ),
            (None, Some(Kind::Other), "new@example.org".into()),
        ]);
        let (new, gone) = diff(V3, &c);
        assert_eq!(
            new,
            [
                "item1.EMAIL;TYPE=INTERNET,WORK:hana@quaybooks.example.org",
                "EMAIL;TYPE=INTERNET:new@example.org",
            ]
        );
        assert_eq!(gone.len(), 2, "{gone:?}");
        let mut c = card(V3);
        c.set_emails(&[]);
        c.set_addresses(&[]);
        let (new, gone) = diff(V3, &c);
        assert_eq!(new, [""; 0]);
        assert_eq!(gone.len(), 6, "{gone:?}");
        assert!(c.text().contains("item3.X-ABLabel"));
    }

    #[test]
    fn birthdays_are_written_as_each_version_has_them() {
        let day = |year| {
            Some(Birthday {
                year,
                month: 3,
                day: 5,
            })
        };
        for (vcf, year, line) in [
            (V3, None, "BDAY;X-APPLE-OMIT-YEAR=1604:1604-03-05"),
            (V3, Some(1990), "BDAY:1990-03-05"),
            (V4, None, "BDAY:--0305"),
            (V4, Some(1990), "BDAY:19900305"),
        ] {
            let mut c = card(vcf);
            c.set_birthday(day(year));
            assert_eq!(diff(vcf, &c).0, [line]);
            assert_eq!(card(&c.text()).birthday(), day(year));
        }
        for (value, year) in [
            ("1990-03-05T00:00:00Z", Some(1990)),
            ("--03-05", None),
            ("19900305", Some(1990)),
        ] {
            assert_eq!(
                read_birthday(&Line::new("BDAY", value.into()))
                    .unwrap()
                    .year,
                year
            );
        }
        for value in [
            "",
            "-",
            "--",
            "1990",
            "1990-13-01",
            "2023-02-29",
            "ééé-01-01",
            "--1",
            "19é00305",
        ] {
            assert_eq!(
                read_birthday(&Line::new("BDAY", value.into())),
                None,
                "{value}"
            );
        }
    }

    #[test]
    fn groups_keep_what_is_beside_them() {
        let mut c = card(V3);
        assert_eq!(c.groups(), ["Friends", "Book, club"]);
        c.swap_group("Friends", None);
        c.add_group("Work, new");
        assert_eq!(diff(V3, &c).0, ["CATEGORIES:Book\\, club,Work\\, new"]);
        c.swap_group("Book, club", Some("Readers"));
        c.swap_group("Work, new", None);
        assert_eq!(c.groups(), ["Readers"]);
        c.swap_group("Readers", None);
        assert!(!c.text().contains("CATEGORIES"));

        let mut g = Card::new_group("g1", "Climbing");
        g.set_member("hana-1", true);
        g.set_member("hana-1", true);
        g.set_member("karl-1", true);
        let mut g = card(&g.text());
        assert!(g.is_group() && !card(V3).is_group());
        assert_eq!(g.members(), ["hana-1", "karl-1"]);
        g.set_member("hana-1", false);
        assert_eq!(g.members(), ["karl-1"]);
    }

    #[test]
    fn new_contacts_are_whole() {
        let mut c = Card::new("u1");
        c.set_org("Acme, Inc.");
        c.set_names("", "", None, &Default::default(), "");
        let mut c = card(&c.text());
        assert_eq!(
            (c.name().as_str(), c.names()),
            ("Acme, Inc.", Default::default())
        );
        // Its name follows the company until it has one of its own.
        let (was, auto) = (c.names(), c.nameless());
        c.set_org("Acme");
        c.set_names("", "", None, &was, &auto);
        assert_eq!(c.name(), "Acme");
        c.set_names("Ann", "", None, &was, &auto);
        assert_eq!(c.name(), "Ann");
        assert!(c.text().contains("\r\nN:;Ann;;;\r\n"));
    }

    #[test]
    fn one_contact_takes_all_the_other_has() {
        let mut c = card(V3);
        let two = card(V4);
        c.absorb(&two);
        let merged = card(&c.text());
        let phones: Vec<String> = merged.phones().into_iter().map(|p| p.value).collect();
        assert_eq!(phones, ["+44 7700 900136", "+44-7700-900146;ext=5"]);
        assert_eq!(merged.emails().len(), 3);
        assert_eq!(merged.addresses().len(), 2);
        assert_eq!(merged.note(), "Likes tea; hates coffee\n\n🎂 --0412");
        assert_eq!(merged.name(), "Dr Hana Marie Sato");
        let (new, gone) = diff(V3, &c);
        assert!(
            new.iter().any(|l| l.starts_with("RELATED;TYPE=friend:")),
            "{new:?}"
        );
        assert!(
            new.contains(&"TEL;TYPE=\"voice,home\";TYPE=PREF:+44-7700-900146\\;ext=5".to_owned()),
            "{new:?}"
        );
        assert_eq!(gone, ["NOTE:Likes tea\\; hates coffee"]);

        // The other way: labels go to a group that is free, the photo to its other form.
        let mut c = card(V4);
        c.absorb(&card(V3));
        c.absorb(&card(V3));
        let text = c.text();
        let merged = card(&text);
        assert_eq!(
            merged
                .emails()
                .iter()
                .filter(|e| e.label.as_deref() == Some("Shop"))
                .count(),
            1
        );
        assert_eq!(
            text.matches("X-ABLabel").count() + text.matches("X-ABLABEL").count(),
            2
        );
        assert!(merged.photo().is_some());
        assert!(text.contains("PHOTO:data:image/png;base64,"));
        assert_eq!(merged.groups(), ["Friends", "Book, club"]);
        c.take_name(&card(V3));
        assert_eq!(card(&c.text()).names(), ("Hana".into(), "Sato".into()));
    }

    #[test]
    fn a_number_is_one_with_or_without_its_country() {
        assert!(same_number("+44 7700 900136", "07700 900136"));
        assert!(same_number("06.12.34.56.78", "0033 6 12 34 56 78"));
        for (a, b) in [
            ("+44 7700 900136", "+33 7700 900136"),
            ("7700 900136", "+44 7700 900136"),
            ("0112", "+44 7700 900112"),
            ("", ""),
        ] {
            assert!(!same_number(a, b), "{a} {b}");
        }
    }

    #[test]
    fn photos_are_told_by_their_bytes() {
        let (image, bytes) = card(V3).photo().unwrap();
        assert_eq!((image.mime, image.width, image.height), ("image/png", 2, 3));
        for end in 0..bytes.len().min(24) {
            assert_eq!(Image::of(&bytes[..end]), None);
        }
        let jpeg = b"\xff\xd8\xff\xe0\x00\x04ab\xff\xff\xc0\x00\x11\x08\x00\x30\x00\x40\x03";
        assert_eq!(Image::of(jpeg).map(|i| (i.width, i.height)), Some((64, 48)));
        for bad in [
            &b"\xff\xd8\xff\xe0\xff\xff"[..],
            b"\xff\xd8\xff\xe0\x00\x00\xff\xd9",
            b"GIF89a\x00",
            b"RIFF\x00\x00\x00\x00WEBPVP8X",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
        ] {
            assert_eq!(Image::of(bad), None);
        }
        let mut huge = bytes;
        huge[16..20].copy_from_slice(&[0xff; 4]);
        assert_eq!(Image::of(&huge), None);
        for photo in [
            "PHOTO:https://tracker.example/me.png",
            "PHOTO;VALUE=uri:https://tracker.example/me.png",
            "PHOTO:data:image/svg+xml;base64,PHN2Zy8+",
            "PHOTO;ENCODING=b:%%%",
            "PHOTO:data:image/png,abc",
        ] {
            let vcf = format!("BEGIN:VCARD\nVERSION:4.0\nFN:A\n{photo}\nEND:VCARD\n");
            assert!(card(&vcf).photo().is_none(), "{photo}");
        }
    }

    #[test]
    fn broken_text_never_panics() {
        for vcf in [V3, V4] {
            for end in (0..vcf.len()).filter(|i| vcf.is_char_boundary(*i)) {
                assert!(Card::read(&vcf[..end]).is_none() || end >= vcf.len() - 2);
                let closed = format!("{}\r\nEND:VCARD\r\n", &vcf[..end]);
                if let Some(mut c) = Card::read(&closed) {
                    c.absorb(&card(V4));
                    let was = c.names();
                    c.set_names("É", "\\", None, &was, "");
                    let _ = (
                        c.addresses(),
                        c.birthday(),
                        c.photo(),
                        c.others(),
                        c.groups(),
                    );
                    c.text();
                }
            }
        }
        let deep = "BEGIN:VCARD\n".repeat(50_000);
        assert!(Card::read(&deep).is_none());
        let long = format!(
            "BEGIN:VCARD\nVERSION:3.0\nFN:{}\nEND:VCARD\n",
            "é;,\\".repeat(200_000)
        );
        let mut c = Card::read(&long).unwrap();
        c.set_job("x");
        assert!(c.name().len() > 200_000);
        let odd = "BEGIN:VCARD\n\n \n;:\nEND:VCARD\n";
        assert!(Card::read(odd).is_none());
    }

    #[test]
    fn long_lines_are_folded_between_characters() {
        let mut c = card(V3);
        let note = "é🎂".repeat(200);
        c.set_note(&note);
        let text = c.text();
        assert!(diff(V3, &c).0.iter().all(|l| l.len() <= FOLD));
        assert_eq!(card(&text).note(), note);
    }
}
