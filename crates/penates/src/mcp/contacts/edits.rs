//! What a form changes in a contact, and what it leaves.

use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};

use super::*;

const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAAElFTkSuQmCC";

fn vcf(version: &str, lines: &str) -> String {
    format!("BEGIN:VCARD\r\nVERSION:{version}\r\nUID:u-1\r\n{lines}\r\nEND:VCARD\r\n")
}

fn read(vcf: &str) -> Card {
    AddressObject::from_vcf(vcf.into()).unwrap_or_else(|e| panic!("{e} in\n{vcf}"));
    Card::read(vcf).unwrap_or_else(|| panic!("unreadable:\n{vcf}"))
}

/// The card once the fields of `form` were saved, read again.
fn saved(card: &Card, form: Json) -> Card {
    let mut card = card.clone();
    fill(&mut card, &serde_json::from_value(form).unwrap()).unwrap();
    read(&card.text())
}

fn merged(one: &str, two: &str) -> Card {
    let mut card = read(one);
    card.absorb(&read(two));
    read(&card.text())
}

fn unfolded(card: &Card) -> String {
    card.text().replace("\r\n ", "")
}

/// An address as the form sends it.
fn place(at: Option<usize>, town: &str) -> Json {
    json!({"at": at, "value": {"street": "", "code": "", "town": town, "country": ""}})
}

#[test]
fn an_address_the_form_cannot_show_stays() {
    let two = "FN:A\r\nADR:PO Box 12;;;;;;\r\nADR:;;;;Avon;;\r\nADR:;;;Leeds;;;";
    let card = read(&vcf("3.0", two));
    let at: Vec<usize> = card.addresses().iter().map(|a| a.at).collect();
    let form = json!({"addresses": [
        place(Some(at[0]), ""), place(Some(at[1]), ""), place(Some(at[2]), "York"),
    ]});
    let text = saved(&card, form).text();
    assert!(text.contains("ADR:PO Box 12;;;;;;\r\nADR:;;;;Avon;;\r\nADR:;;;York;;;\r\n"));
    // One without anything left goes, and one that was taken away too.
    let form = json!({"addresses": [place(Some(at[1]), ""), place(Some(at[2]), "")]});
    let text = saved(&card, form).text();
    assert!(!text.contains("PO Box") && !text.contains("Leeds") && text.contains("Avon"));
}

#[test]
fn a_member_is_found_with_or_without_the_start_of_its_uri() {
    for uid in ["karl-1", "urn:uuid:karl-1", "URN:UUID:karl-1"] {
        let person = read(&format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:{uid}\r\nFN:Karl\r\nEND:VCARD\r\n"
        ));
        let mut group = Card::new_group("g", "Climbing");
        group.set_member(&person.uid().unwrap(), true);
        assert_eq!(group.members(), ["karl-1"], "{uid}");
        assert_eq!(person.uid().as_deref(), Some("karl-1"));
        group.set_member(uid, true);
        assert_eq!(group.members(), ["karl-1"], "{uid}");
        group.set_member(uid, false);
        assert!(group.members().is_empty());
    }
}

#[test]
fn a_merge_keeps_all_that_the_second_one_says() {
    let other = "iVBORw0KGgoAAAANSUhEUgAAAAMAAAADCAIAAADZSiLoAAAADklEQVR4nGNgQAMY\r\n AQAAYwABpp4KuAAAAABJRU5ErkJggg==";
    let one = vcf(
        "3.0",
        &format!(
            "FN:A\r\nTEL:1-800-FLOWERS\r\nTEL;TYPE=CELL:+44 7700 900136\r\n\
item1.X-ABDATE:2019-05-04\r\nitem1.X-ABLabel:Wedding\r\nEMAIL:a@example.org\r\n\
RELATED;TYPE=friend:Bo\r\nPHOTO;ENCODING=b;TYPE=PNG:{PNG}"
        ),
    );
    let two = vcf(
        "3.0",
        &format!(
            "FN:B\r\nTEL:1-800-FLORIST\r\nitem1.TEL:07700 900136\r\nitem1.X-ABLabel:Boat\r\n\
item2.X-ABDATE:2019-05-04\r\nitem2.X-ABLabel:First met\r\n\
item3.EMAIL:A@example.org\r\nitem3.X-ABLabel:Shop\r\nRELATED;TYPE=spouse:Bo\r\n\
PHOTO;ENCODING=b;TYPE=PNG:{other}"
        ),
    );
    let card = merged(&one, &two);
    let text = unfolded(&card);
    for said in ["Wedding", "First met", "Boat", "Shop", "FLOWERS", "FLORIST"] {
        assert_eq!(text.matches(said).count(), 1, "{said} in\n{text}");
    }
    assert_eq!(text.matches("X-ABDATE").count(), 2);
    assert_eq!(text.matches("RELATED").count(), 2);
    assert_eq!(text.matches("PHOTO").count(), 2);
    assert_eq!(card.photo(), read(&one).photo());
    // The name of the second goes on the address both have, which had none.
    assert_eq!(card.emails().len(), 1);
    assert_eq!(card.emails()[0].label.as_deref(), Some("Shop"));
    // Again, there is nothing new.
    let again = merged(&card.text(), &two);
    assert_eq!(unfolded(&again), text);
    // A new photo takes the place of the one shown only.
    let new = saved(&card, json!({ "photo": PNG }));
    assert_eq!(unfolded(&new).matches("PHOTO").count(), 2);
    assert!(
        !saved(&card, json!({ "photo": null }))
            .text()
            .contains("PHOTO")
    );
}

#[test]
fn a_merged_label_shows_over_one_of_apple() {
    let merged = |one: &str, two: &str| {
        let card = |lines: &str| vcf("3.0", &format!("FN:A\r\n{lines}"));
        merged(&card(one), &card(two))
    };
    for (one, kind) in [
        (
            "item1.EMAIL:a@example.org\r\nitem1.X-ABLabel:_$!<Other>!$_",
            Kind::Other,
        ),
        (
            "item1.EMAIL:a@example.org\r\nitem1.X-ABLabel:_$!<Work>!$_",
            Kind::Work,
        ),
        (
            "item1.EMAIL;TYPE=HOME:a@example.org\r\nitem1.X-ABLabel:",
            Kind::Home,
        ),
    ] {
        let two = "x.EMAIL:a@example.org\r\nx.X-ABLabel:Shop\\, back";
        let card = merged(one, two);
        let emails = card.emails();
        assert_eq!(emails.len(), 1);
        assert_eq!(emails[0].label.as_deref(), Some("Shop, back"), "{one}");
        assert_eq!(emails[0].kind, kind, "{one}");
        assert_eq!(unfolded(&card).matches("X-ABLABEL").count(), 1, "{one}");
    }
    // The label goes to that line only.
    let card = merged(
        "a.EMAIL:a@example.org\r\na.TEL:+44 7700 900136\r\na.X-ABLabel:_$!<Other>!$_",
        "x.EMAIL:a@example.org\r\nx.X-ABLabel:Shop",
    );
    assert_eq!(card.emails()[0].label.as_deref(), Some("Shop"));
    assert_eq!(card.phones()[0].label, None);
    // One's own label stays, and both lines are kept.
    let card = merged(
        "a.EMAIL:a@example.org\r\na.X-ABLabel:Boat",
        "x.EMAIL:a@example.org\r\nx.X-ABLabel:Shop",
    );
    let labels: Vec<_> = card.emails().into_iter().filter_map(|e| e.label).collect();
    assert_eq!(labels, ["Boat", "Shop"]);
}

#[test]
fn a_person_shown_as_their_company_stays_so() {
    let acme = read(&vcf("3.0", "N:Martin;Claire;;;\r\nFN:Acme\r\nORG:Acme"));
    assert_eq!(acme.own_name().as_deref(), Some("Acme"));
    let card = saved(&acme, json!({"last": "Durand"}));
    assert_eq!(card.name(), "Acme");
    assert!(card.text().contains("N:Durand;Claire;;;"));
    assert_eq!(saved(&acme, json!({"shown": ""})).name(), "Claire Martin");
    // A company that gets a name is shown by it.
    let shop = read(&vcf("3.0", "N:;;;;\r\nFN:Acme\r\nORG:Acme"));
    assert_eq!(shop.own_name(), None);
    assert_eq!(saved(&shop, json!({"first": "Claire"})).name(), "Claire");
    assert_eq!(saved(&shop, json!({"org": "Tern"})).name(), "Tern");
}

#[test]
fn a_card_of_endless_addresses_does_not_hold_the_search() {
    let emails = many(1990, |i| format!("EMAIL:{i}{}\r\n", ".a".repeat(1000)));
    let card = read(&vcf(
        "3.0",
        &format!("FN:Zoe Lind\r\n{}", emails.trim_end()),
    ));
    let at = Ref {
        book: "ann/contacts".into(),
        object: "a".into(),
    };
    let start = Instant::now();
    let said = texts(&found(at, String::new(), &card), &[]);
    let search = |typed: &str| find(&Query::new(typed), std::iter::once(&said)).0;
    assert!(search("nowhere").is_none());
    assert!(search("zoe lind").is_some());
    let took = start.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn a_name_of_its_own_stays_until_it_is_changed() {
    let mum = read(&vcf("3.0", "N:Martin;Claire;;;\r\nFN:Mum"));
    let card = saved(&mum, json!({"last": "Durand"}));
    assert_eq!(card.name(), "Mum");
    assert!(card.text().contains("N:Durand;Claire;;;"));
    assert_eq!(saved(&mum, json!({"shown": "Mama"})).name(), "Mama");
    assert_eq!(saved(&mum, json!({"shown": ""})).name(), "Claire Martin");
    let card = saved(&mum, json!({"last": "Durand", "shown": ""}));
    assert_eq!(card.name(), "Claire Durand");

    // One made of the names follows them, the way it was made.
    for (was, new) in [
        ("Claire Martin", "Claire Durand"),
        ("Martin Claire", "Durand Claire"),
        ("Martin, Claire", "Durand, Claire"),
        ("Dr Claire Ann Martin", "Dr Claire Ann Durand"),
    ] {
        let fields = format!("N:Martin;Claire;Ann;Dr;\r\nFN:{}", was.replace(',', "\\,"));
        let card = read(&vcf("3.0", &fields));
        assert_eq!(saved(&card, json!({"last": "Durand"})).name(), new);
        assert_eq!(saved(&card, json!({"job": "Baker"})).name(), was);
    }
}

#[test]
fn quoted_printable_is_read_and_goes_with_a_change() {
    let q = "ENCODING=QUOTED-PRINTABLE";
    let old = vcf(
        "3.0",
        &format!(
            "N;CHARSET=UTF-8;{q}:M=C3=BCller;Jorg;;;\r\nFN;{q};CHARSET=UTF-8:Jorg M=C3=BCller\r\n\
NOTE;{q}:caf=C3=A9=3B 1=2B1=3D2=0D=0Atwo\r\nORG;{q};CHARSET=ISO-8859-1:Caf=E9 A=3BB;Bar\r\n\
TITLE;{q}:odd =ZZ ="
        ),
    );
    let card = read(&old);
    assert_eq!(card.names(), ("Jorg".into(), "Müller".into()));
    assert_eq!(card.name(), "Jorg Müller");
    assert_eq!(card.note(), "café; 1+1=2\ntwo");
    assert_eq!(
        (card.org().as_str(), card.job().as_str()),
        ("Café A;B", "odd =ZZ =")
    );
    assert_eq!(card.departments(), ["Bar"]);

    let new = saved(&card, json!({"first": "Jörg"}));
    let text = new.text();
    assert!(
        text.contains("\r\nN:Müller;Jörg;;;\r\nFN:Jörg Müller\r\nNOTE;ENCODING="),
        "{text}"
    );
    let text = saved(&card, json!({"note": "tea"})).text();
    assert!(text.contains("\r\nNOTE:tea\r\n"), "{text}");
    let both = merged(&vcf("3.0", "FN:A\r\nNOTE:one"), &old);
    assert_eq!(both.note(), "one\n\ncafé; 1+1=2\ntwo");
}

/// As older Androids write it.
const V21: &str = "BEGIN:VCARD\r\nVERSION:2.1\r\n\
N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=B6rg;;;\r\n\
TEL;CELL;PREF:+44 7700 900136\r\nTEL;WORK;VOICE:0113 496 0100\r\n\
EMAIL;HOME:jorg@example.org\r\n\
ADR;HOME;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:;;1 Stra=C3=9Fe=0D=0A2. Stock;K=C3=B6ln;=\r\n;50667;\r\n\
NOTE;QUOTED-PRINTABLE:one=0D=0A=\r\ntwo\r\nBDAY:1980-04-12\r\n\
X-ANDROID-CUSTOM:vnd.android.cursor.item/nickname;Jo;1;;;;;;;;;;;;;\r\n\
PHOTO;ENCODING=BASE64;PNG:iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC\r\n 56t6BAAAAAElFTkSuQmCC\r\n\r\n\
END:VCARD\r\n";

#[test]
fn an_older_contact_is_read_and_brought_to_version_3() {
    let mut card = Card::read(V21).expect("readable");
    card.modernize();
    card.set_uid("u-1");
    let card = read(&card.text());
    assert_eq!(card.name(), "Jörg Müller");
    assert_eq!(card.names(), ("Jörg".into(), "Müller".into()));
    let phones: Vec<_> = card
        .phones()
        .into_iter()
        .map(|p| (p.kind, p.value))
        .collect();
    assert_eq!(
        phones,
        [
            (Kind::Mobile, "+44 7700 900136".into()),
            (Kind::Work, "0113 496 0100".into())
        ]
    );
    assert_eq!(card.emails()[0].kind, Kind::Home);
    let place = card.addresses().remove(0);
    assert_eq!(place.value.street, "1 Straße\n2. Stock");
    assert_eq!(
        (place.value.town.as_str(), place.value.code.as_str()),
        ("Köln", "50667")
    );
    assert_eq!(card.note(), "one\ntwo");
    assert!(card.photo().is_some() && card.birthday().is_some());
    let text = unfolded(&card);
    assert!(text.contains("VERSION:3.0\r\n") && !text.contains("QUOTED"));
    assert!(text.contains("X-ANDROID-CUSTOM:vnd.android.cursor.item/nickname;Jo;1;"));
    for end in (0..V21.len()).filter(|i| V21.is_char_boundary(*i)) {
        if let Some(mut c) = Card::read(&format!("{}\r\nEND:VCARD\r\n", &V21[..end])) {
            c.modernize();
            c.text();
        }
    }
}

#[test]
fn a_merged_key_or_sound_keeps_its_type() {
    let old = vcf(
        "3.0",
        "FN:A\r\nKEY;ENCODING=b;TYPE=PGP:QUJD\r\nKEY;TYPE=X509;ENCODING=b:QUJE\r\n\
SOUND;ENCODING=b;TYPE=WAVE:QUJF\r\nLOGO;ENCODING=b;TYPE=GIF:QUJG\r\nKEY;ENCODING=b:QUJH",
    );
    let four = merged(&vcf("4.0", "FN:B"), &old);
    let text = unfolded(&four);
    for line in [
        "KEY:data:application/pgp-keys;base64,QUJD",
        "KEY:data:application/pkix-cert;base64,QUJE",
        "KEY:data:application/octet-stream;base64,QUJH",
        "SOUND:data:audio/wav;base64,QUJF",
        "LOGO:data:image/gif;base64,QUJG",
    ] {
        assert!(
            text.contains(&format!("\r\n{line}\r\n")),
            "{line} in\n{text}"
        );
    }
    let three = unfolded(&merged(&vcf("3.0", "FN:B"), &four.text()));
    for line in [
        "KEY;ENCODING=b;TYPE=PGP:QUJD",
        "KEY;ENCODING=b;TYPE=X509:QUJE",
        "KEY;ENCODING=b:QUJH",
        "SOUND;ENCODING=b;TYPE=WAVE:QUJF",
        "LOGO;ENCODING=b;TYPE=GIF:QUJG",
    ] {
        assert!(
            three.contains(&format!("\r\n{line}\r\n")),
            "{line} in\n{three}"
        );
    }
}

/// `n` lines, or parts of one.
fn many(n: usize, one: impl Fn(usize) -> String) -> String {
    (0..n).map(one).collect()
}

#[test]
fn one_huge_card_costs_little() {
    const SIZE: usize = 4 << 20;
    let label = "é".repeat(SIZE / 4);
    let bodies = [
        many(SIZE / 9, |_| "a.TEL:1\r\n".into()),
        many(SIZE / 14, |i| format!("X-{i:08}:1\r\n")),
        format!("CATEGORIES:{}", many(SIZE / 5, |i| format!("{i:x},"))),
        many(SIZE / 22, |i| format!("CATEGORIES:{i:08}\r\n")),
        format!(
            "{}a.X-ABLabel:{label}",
            many(900, |i| format!("a.TEL:{i}\r\n"))
        ),
        many(900, |i| format!("NICKNAME:{i}{}\r\n", "x".repeat(4000))),
        many(900, |i| {
            format!("item{i}.URL:{i}\r\nitem{i}.X-ABLabel:{i}\r\n")
        }),
        format!("ADR:{}", ";".repeat(SIZE)),
        format!("TEL;TYPE={}:1", many(SIZE / 4, |_| "abc,".into())),
        format!(
            "NOTE;ENCODING=QUOTED-PRINTABLE:{}",
            "=C3=A9".repeat(SIZE / 6)
        ),
        "BEGIN:VCARD\r\n".repeat(SIZE / 13),
    ];
    for body in bodies {
        let vcf = vcf("3.0", &format!("FN:A\r\n{}", body.trim_end()));
        let what = &body[..40];
        let start = Instant::now();
        if let Some(mut card) = Card::read(&vcf) {
            let at = Ref {
                book: "ann/contacts".into(),
                object: "a".into(),
            };
            let f = found(at, String::new(), &card);
            assert!(f.person.groups.len() <= 500, "{what}");
            let _ = (card.others(), card.addresses(), card.text());
            card.absorb(&card.clone());
            card.add_group("New");
            card.swap_group("New", None);
        }
        let took = start.elapsed();
        println!("{took:?} for {what:?}");
        assert!(took < Duration::from_secs(10), "{took:?} for {what}");
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 8).unwrap() % n
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())]
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// The fields of one phone, each in the ways it writes them. `#` is a free group.
type Phone = (&'static str, &'static [&'static [&'static str]]);

const IPHONE: Phone = (
    "3.0",
    &[
        &[
            "N:Martin;Claire;;;\r\nFN:Mum",
            "N:Sato;Hana;Marie;Dr;\r\nFN:Dr Hana Marie Sato",
            "N:;;;;\r\nFN:Quay Books\r\nX-ABShowAs:COMPANY",
            "N:Weber;Karl;;;\r\nFN:Karl Weber\r\nX-PHONETIC-LAST-NAME:Vay\\, ber",
        ],
        &["ORG:Quay Books;Paper\\, ink", "ORG:Quay Books;"],
        &["TITLE:Baker\\; cook"],
        &["NICKNAME:Mimi", "X-MAIDENNAME:Hart"],
        &[
            "EMAIL;type=INTERNET;type=HOME;type=pref:a@example.org",
            "#.EMAIL;type=INTERNET:b@example.org\r\n#.X-ABLabel:Boat",
        ],
        &["#.EMAIL;type=INTERNET:c@example.org\r\n#.X-ABLabel:_$!<Other>!$_"],
        &[
            "TEL;type=CELL;type=VOICE;type=pref:+44 7700 900136",
            "TEL;type=IPHONE:07700 900137",
        ],
        &["#.TEL:1-800-FLOWERS\r\n#.X-ABLabel:Shop\\, back"],
        &[
            "#.ADR;type=HOME;type=pref:;;12 Quay Street\\nFloor 2;Bristol;Avon;BS1 4ND;Unite\r\n d Kingdom\r\n#.X-ABADR:gb",
            "ADR;type=WORK:PO Box 12;;;;;;",
        ],
        &["ADR:;;;;Avon;;", "ADR:;Flat 3;1 Mill Lane;Leeds;;;"],
        &[
            "BDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29",
            "BDAY:1980-04-12",
            "BDAY:1980",
        ],
        &["#.X-ABDATE;type=pref:2019-05-04\r\n#.X-ABLabel:_$!<Anniversary>!$_"],
        &["#.X-ABRELATEDNAMES;type=pref:Bo\r\n#.X-ABLabel:_$!<Friend>!$_"],
        &["NOTE:Likes tea\\; hates coffee\\nand C:\\\\new"],
        &["X-SOCIALPROFILE;type=mastodon;x-user=hana:https://social.example/@h\r\n ana"],
        &[
            "PHOTO;ENCODING=b;TYPE=PNG:iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC\r\n 56t6BAAAAAElFTkSuQmCC\r\nX-ABCROP-RECTANGLE:ABClipRect_1&0&0&2&3&x==",
        ],
    ],
);

const ANDROID: Phone = (
    "3.0",
    &[
        &[
            "N:Hart;Milo;;;\r\nFN:Milo Hart",
            "FN:Milo",
            "N:Hart;Milo;;;\r\nFN:Hart\\, Milo",
        ],
        &[
            "CATEGORIES:Friends,Book\\, club",
            "CATEGORIES:Friends\r\nCATEGORIES:Work",
        ],
        &["TEL;TYPE=CELL:+33612345678\r\nTEL;TYPE=\"home,fax\":0113 496 0100"],
        &["TEL;TYPE=X-Boat;X-ID=\"a;b:c,d\":*123#"],
        &["EMAIL;TYPE=HOME:milo@example.org\r\nEMAIL:Milo@Work.example"],
        &["ADR;TYPE=HOME;LABEL=\"1 Mill Lane^nLeeds\":;;1 Mill Lane;Leeds;;LS1;"],
        &["BDAY:19900305", "BDAY:1990-03-05T00:00:00Z"],
        &["NOTE:", "NOTE:one\\n\\ntwo\\, three"],
        &["X-ANDROID-CUSTOM:vnd.android.cursor.item/relation;Bo;14;;;;;;;;;;;;;"],
        &["IMPP;TYPE=home:xmpp:milo@example.org\r\nURL:https://example.org/a;b,c"],
        &["X-GROUP-MEMBERSHIP:My \\\\ Contacts\r\nX-CUSTOM(CHARSET=UTF-8,X):1"],
    ],
);

const OLDER: Phone = (
    "3.0",
    &[
        &[
            "N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:M=C3=BCller;J=C3=B6rg;;;\r\nFN;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:J=C3=B6rg M=C3=BCller",
            "N:Müller;Jörg;;;\r\nFN;ENCODING=QUOTED-PRINTABLE:Papi =E2=98=80",
        ],
        &["ORG;ENCODING=QUOTED-PRINTABLE:Caf=C3=A9;B=3Bar"],
        &["NOTE;ENCODING=QUOTED-PRINTABLE:one=0D=0Atwo=3B three"],
        &["TEL;TYPE=WORK:0113 496 0101"],
        &["ADR;TYPE=HOME;ENCODING=QUOTED-PRINTABLE:;;1 Stra=C3=9Fe;K=C3=B6ln;;50667;"],
        &["EMAIL;TYPE=PREF:jorg@example.org"],
    ],
);

const FOUR: Phone = (
    "4.0",
    &[
        &[
            "FN;ALTID=1:Karl Weber\r\nFN;ALTID=1;LANGUAGE=el:Καρλ Βέμπερ\r\nN;SORT-AS=\"Weber,Karl\":Weber;Karl;;;",
            "FN:Granny\r\nN:Weber;Ida;;;",
        ],
        &["TEL;VALUE=uri;PREF=1;TYPE=\"voice,home\":tel:+44-7700-900146;ext=5"],
        &["EMAIL;PID=1.1:karl@example.org\r\nCLIENTPIDMAP:1;urn:uuid:53e374d9"],
        &["ADR;GEO=\"geo:12.3,45.6\";TYPE=home:;;1 Mill Lane;Leeds;;LS1;"],
        &["BDAY:--0412", "BDAY:19800412"],
        &["ANNIVERSARY:20090808\r\nGENDER:M;cook"],
        &["RELATED;TYPE=friend:urn:uuid:hana-1"],
        &[
            "PHOTO:data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAADCAYAAAC56t6BAAAAAElFTkSuQmCC",
        ],
        &["KIND:individual\r\nLANG;PREF=1:fr\r\nX-KEEP;X-A=\"1;2\":a\\;b;c"],
    ],
);

fn random_card(dice: &mut Dice) -> String {
    let (version, fields) = dice.pick(&[IPHONE, ANDROID, OLDER, FOUR]);
    let mut lines: Vec<String> = Vec::new();
    for (i, ways) in fields.iter().enumerate() {
        if i == 0 || !dice.one_in(3) {
            let group = format!("item{}", i + 1);
            lines.push(dice.pick(ways).replace(
                '#',
                if ways[0].contains("*123#") {
                    "#"
                } else {
                    &group
                },
            ));
        }
    }
    // Not in the order of the form.
    for i in (2..lines.len()).rev() {
        let j = 1 + dice.below(i);
        lines.swap(i, j);
    }
    let text = vcf(version, &lines.join("\r\n"));
    if dice.one_in(3) {
        text.replace("\r\n", "\n")
    } else {
        text
    }
}

/// The lines of a card as written, folds included, each with its name.
fn lines(vcf: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for raw in vcf.split_inclusive('\n') {
        match out.last_mut() {
            Some((_, whole)) if raw.starts_with(' ') => whole.push_str(raw),
            _ => {
                let name = raw.split([':', ';']).next().unwrap();
                let name = name.rsplit('.').next().unwrap().to_ascii_uppercase();
                out.push((name, raw.to_owned()));
            }
        }
    }
    out
}

/// All that the pages read of a contact, one field after the other.
fn seen(card: &Card) -> Vec<(&'static str, String)> {
    let (first, last) = card.names();
    let mut out = vec![
        ("first", first),
        ("last", last),
        ("shown", card.name()),
        ("org", card.org()),
        ("departments", format!("{:?}", card.departments())),
        ("job", card.job()),
        ("note", card.note()),
        (
            "birthday",
            format!("{:?} {:?}", card.birthday(), card.odd_birthday()),
        ),
        ("groups", format!("{:?}", card.groups())),
        ("photo", format!("{:?}", card.photo())),
        ("others", format!("{:?}", card.others())),
        ("uid", format!("{:?}", card.uid())),
    ];
    let said = |e: Entry<String>| format!("{:?} {:?} {}", e.kind, e.label, e.value);
    out.push((
        "emails",
        format!(
            "{:?}",
            card.emails().into_iter().map(said).collect::<Vec<_>>()
        ),
    ));
    out.push((
        "phones",
        format!(
            "{:?}",
            card.phones().into_iter().map(said).collect::<Vec<_>>()
        ),
    ));
    let places = card.addresses().into_iter();
    let places = places.map(|e| format!("{:?} {:?} {:?}", e.kind, e.label, e.value));
    out.push(("addresses", format!("{:?}", places.collect::<Vec<_>>())));
    out
}

/// The lines of the form for `list`, one of them changed, taken away or new.
fn random_values(
    dice: &mut Dice,
    list: &[(usize, Option<Kind>, Json)],
    new: &Json,
) -> (Json, Option<usize>) {
    let mut out: Vec<Json> = list
        .iter()
        .map(|(at, kind, value)| match kind {
            Some(kind) => json!({"at": at, "kind": kind.name(), "value": value}),
            None => json!({"at": at, "value": value}),
        })
        .collect();
    let which = (!list.is_empty()).then(|| dice.below(list.len()));
    match (which, dice.below(4)) {
        (None, _) | (_, 0) => {
            out.push(json!({"kind": "work", "value": new}));
            return (out.into(), None);
        }
        (Some(i), 1) => {
            out.remove(i);
        }
        (Some(i), 2) => out[i]["kind"] = "work".into(),
        (Some(i), _) => out[i]["value"] = new.clone(),
    }
    (out.into(), which)
}

const EDITS: [&str; 13] = [
    "first",
    "last",
    "shown",
    "org",
    "job",
    "note",
    "birthday",
    "photo",
    "emails",
    "phones",
    "addresses",
    "group",
    "nothing",
];

#[test]
fn a_random_change_leaves_everything_else() {
    let rounds: u64 = std::env::var("ROUNDS").map_or(4000, |r| r.parse().unwrap());
    for round in 1..=rounds {
        let mut dice = Dice(round.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for _ in 0..8 {
            dice.below(2);
        }
        let vcf = random_card(&mut dice);
        let card = read(&vcf);
        let edit = dice.pick(&EDITS);
        let text = dice.pick(&["Zoé", "a;b, c\\d", "x"]);
        let of = |list: Vec<Entry<String>>| -> Vec<(usize, Option<Kind>, Json)> {
            let kind = |e: &Entry<String>| e.label.is_none().then_some(e.kind);
            list.iter()
                .map(|e| (e.at, kind(e), plain(&e.value).into()))
                .collect()
        };
        let mut one = None;
        let (form, names): (Json, &[&str]) = match edit {
            "first" | "last" => (json!({ edit: text }), &["N", "FN"]),
            "shown" => (json!({ "shown": text }), &["FN"]),
            "org" => (json!({ "org": text }), &["ORG", "FN"]),
            "job" => (json!({ "job": text }), &["TITLE"]),
            "note" => (json!({ "note": format!("{text}\n{text}") }), &["NOTE"]),
            "birthday" => (
                json!({"birthday": {"day": 9, "month": 8, "year": null}}),
                &["BDAY"],
            ),
            "photo" => (json!({ "photo": PNG }), &["PHOTO"]),
            "emails" => {
                let (list, which) =
                    random_values(&mut dice, &of(card.emails()), &"z@example.org".into());
                one = which;
                (json!({ "emails": list }), &["EMAIL", "X-ABLABEL", "FN"])
            }
            "phones" => {
                let (list, which) =
                    random_values(&mut dice, &of(card.phones()), &"0113 496 0999".into());
                one = which;
                (json!({ "phones": list }), &["TEL", "X-ABLABEL", "FN"])
            }
            "addresses" => {
                let list = card.addresses();
                let list: Vec<_> = list
                    .iter()
                    .map(|e| {
                        let a = &e.value;
                        let value = json!({"street": a.street, "code": a.code, "town": a.town, "country": a.country});
                        (e.at, e.label.is_none().then_some(e.kind), value)
                    })
                    .collect();
                let new = json!({"street": "1 New Road", "code": "", "town": text, "country": ""});
                let (list, which) = random_values(&mut dice, &list, &new);
                one = which;
                (
                    json!({ "addresses": list }),
                    &["ADR", "X-ABLABEL", "X-ABADR"],
                )
            }
            "group" => (json!({}), &["CATEGORIES"]),
            _ => (json!({}), &[]),
        };
        let what = || format!("round {round}, {edit}: {form}\n{vcf}");
        let mut new = card.clone();
        fill(&mut new, &serde_json::from_value(form.clone()).unwrap())
            .unwrap_or_else(|e| panic!("{e:?} in {}", what()));
        if edit == "group" {
            new.add_group("Climbing");
        }
        let after = new.text();
        assert_eq!(new.is_changed(), after != card.text(), "{}", what());
        let new = read(&after);

        // The bytes of every other line, in their order.
        let kept = |vcf: &str| -> Vec<String> {
            let lines = lines(vcf).into_iter();
            let kept = lines.filter(|(name, _)| !names.contains(&name.as_str()));
            kept.map(|(_, raw)| raw).collect()
        };
        assert_eq!(kept(&after), kept(&vcf), "{}\n{after}", what());
        // Of the lines of the field, only the one that was changed.
        let gone = lines(&vcf)
            .into_iter()
            .filter(|(_, l)| !after.contains(l.as_str()));
        let gone: Vec<_> = gone.filter(|(name, _)| name == names[0]).collect();
        let most = usize::from(one.is_some() || names.len() < 3 || edit == "org");
        assert!(gone.len() <= most, "{gone:?}\n{}\n{after}", what());

        // What is read: this field only.
        let is_auto = card.own_name().is_none();
        // The form takes them from the name shown then.
        let is_nameless = !lines(&vcf)
            .iter()
            .any(|(n, l)| n == "N" && !l.starts_with("N:;;;;"));
        for ((name, was), (_, now)) in seen(&card).into_iter().zip(seen(&new)) {
            let may = match name {
                "first" | "last" => {
                    name == edit || matches!(edit, "first" | "last" | "shown") && is_nameless
                }
                "shown" => {
                    edit == "shown"
                        || is_auto && matches!(edit, "first" | "last" | "org" | "emails" | "phones")
                }
                "groups" => edit == "group",
                _ => name == edit,
            };
            assert!(
                may || was == now,
                "{name}: {was} is now {now}\n{}\n{after}",
                what()
            );
        }
        let now = |field: &str| seen(&new).into_iter().find(|s| s.0 == field).unwrap().1;
        match edit {
            "first" | "last" | "shown" | "org" | "job" => assert_eq!(now(edit), text, "{}", what()),
            "note" => assert_eq!(new.note(), format!("{text}\n{text}"), "{}", what()),
            "birthday" => assert_eq!(
                new.birthday().map(|b| (b.day, b.month, b.year)),
                Some((9, 8, None))
            ),
            "photo" => assert!(new.has_photo()),
            "group" => assert!(new.groups().contains(&"Climbing".into())),
            _ => {}
        }
        if let Some(list) = form.get(edit).and_then(Json::as_array) {
            let count = match edit {
                "emails" => new.emails().len(),
                "phones" => new.phones().len(),
                _ => new.addresses().len(),
            };
            assert_eq!(count, list.len(), "{}\n{after}", what());
        }
    }
}

#[test]
fn a_random_merge_loses_nothing() {
    for round in 1..=4000_u64 {
        let mut dice = Dice(round.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (one, two) = (random_card(&mut dice), random_card(&mut dice));
        let (a, b) = (read(&one), read(&two));
        let mut card = a.clone();
        card.absorb(&b);
        let new = read(&card.text());
        let what = || format!("round {round}\n{one}\n{two}\n{}", card.text());
        assert_eq!(new.name(), a.name());
        for c in [&a, &b] {
            for (all, some) in [(new.emails(), c.emails()), (new.phones(), c.phones())] {
                for e in some {
                    let is = |n: &Entry<String>| {
                        (n.value.eq_ignore_ascii_case(&e.value)
                            || crate::contacts::same_number(&n.value, &e.value))
                            && (e.label.is_none() || e.label == n.label)
                    };
                    assert!(all.iter().any(is), "{e:?}\n{}", what());
                }
            }
            for e in c.addresses() {
                assert!(
                    new.addresses().iter().any(|n| n.value == e.value),
                    "{e:?}\n{}",
                    what()
                );
            }
            for g in c.groups() {
                assert!(new.groups().contains(&g), "{g}\n{}", what());
            }
            for line in c.note().lines() {
                assert!(new.note().contains(line), "{line}\n{}", what());
            }
            // The name is the one that was chosen.
            for (name, text) in c.others().into_iter().filter(|o| o.0 != "FN") {
                let is = |(n, t): &(String, Option<String>)| *n == name && *t == text;
                let in_note = text
                    .as_ref()
                    .is_some_and(|t| new.note().contains(&t.replace(", ", ";")));
                assert!(
                    new.others().iter().any(is) || in_note,
                    "{name} {text:?}\n{}",
                    what()
                );
            }
        }
        // The same again adds nothing.
        let mut again = new.clone();
        again.absorb(&b);
        assert_eq!(again.text(), new.text(), "{}", what());
    }
}
