use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use zeroize::Zeroizing;

/// What identifies a person before the State.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Cc,
    Ce,
    Ppt,
    /// Two countries may give the same number: this is the one that issued it, not
    /// the nationality, in the two letters of ISO 3166-1.
    Passport([u8; 2]),
}

impl DocumentKind {
    /// As `person.document_type` has it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cc => "cc",
            Self::Ce => "ce",
            Self::Ppt => "ppt",
            Self::Passport(_) => "passport",
        }
    }
}

/// Tells whether two people gave the same document, without keeping its number.
/// The key is one for everybody, and secret: there are so few numbers that,
/// with it, all of them can be tried.
///
/// Neither the key nor what is written here can ever change: everybody would
/// seem to be new.
#[derive(Clone)]
pub struct DocumentKey(Key);

impl DocumentKey {
    pub(crate) fn new(secret: &[u8; 32]) -> Self {
        Self(Key::new(HMAC_SHA256, secret))
    }

    /// The same for a number however it is written: `1.020.304` or `1020304`.
    ///
    /// `None` when it cannot be one, to ask for it again: a letter read for a
    /// digit or the verification digit of a NIT would make somebody else of the
    /// same person. More may be taken later; what was taken cannot change. In a
    /// passport or a `Ce`, which may have letters, only its owner can tell an O
    /// from a zero.
    #[must_use]
    pub fn fingerprint(&self, kind: DocumentKind, number: &str) -> Option<[u8; 32]> {
        let mut written = Zeroizing::new(String::with_capacity(number.len()));
        for letter in number.chars() {
            match (letter, kind) {
                ('.' | ',' | '\'' | '’', _) | ('-', DocumentKind::Passport(_)) => {}
                _ if letter.is_whitespace() => {}
                ('0'..='9', _) => written.push(letter),
                ('a'..='z' | 'A'..='Z', DocumentKind::Ce | DocumentKind::Passport(_)) => {
                    written.push(letter.to_ascii_uppercase());
                }
                _ => return None,
            }
        }
        let (country, number) = match kind {
            DocumentKind::Passport(country) => (country, written.as_str()),
            _ => (*b"CO", written.trim_start_matches('0')),
        };
        let possible = match kind {
            DocumentKind::Cc => number.len() <= 10,
            // The name of the document, not part of its number.
            DocumentKind::Ce => !number.starts_with("CE"),
            DocumentKind::Ppt => true,
            DocumentKind::Passport(country) => country.iter().all(u8::is_ascii_alphabetic),
        };
        if number.is_empty() || !possible {
            return None;
        }
        let [a, b] = country.map(|letter| char::from(letter.to_ascii_uppercase()));
        let kind = kind.as_str();
        let message = Zeroizing::new(format!("document\0{kind}\0{a}{b}\0{number}"));
        let tag = sign(&self.0, message.as_bytes());
        tag.as_ref().try_into().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CC: DocumentKind = DocumentKind::Cc;

    fn key() -> DocumentKey {
        DocumentKey::new(&[7; 32])
    }

    #[test]
    fn one_number_has_one_fingerprint_however_it_is_written() {
        let written = key().fingerprint(CC, "1020304050");
        assert!(written.is_some());
        for same in [
            "1.020.304.050",
            " 1 020 304 050\n",
            "1,020,304,050",
            "01020304050",
        ] {
            assert_eq!(key().fingerprint(CC, same), written, "{same:?}");
        }
        let passport = DocumentKind::Passport(*b"VE");
        assert_eq!(
            key().fingerprint(passport, "ab-123"),
            key().fingerprint(DocumentKind::Passport(*b"ve"), "AB123")
        );
    }

    #[test]
    fn another_number_kind_country_or_key_is_another_fingerprint() {
        let mut all = vec![DocumentKey::new(&[8; 32]).fingerprint(CC, "123")];
        for (kind, number) in [
            (CC, "123"),
            (CC, "1230"),
            (DocumentKind::Ce, "123"),
            (DocumentKind::Ppt, "123"),
            (DocumentKind::Passport(*b"VE"), "123"),
            (DocumentKind::Passport(*b"VE"), "0123"),
            (DocumentKind::Passport(*b"CO"), "123"),
        ] {
            all.push(key().fingerprint(kind, number));
        }
        for (i, one) in all.iter().enumerate() {
            assert!(one.is_some() && !all[..i].contains(one), "{i}");
        }
    }

    #[test]
    fn what_is_not_a_number_has_none() {
        let (ce, ppt) = (DocumentKind::Ce, DocumentKind::Ppt);
        let ve = DocumentKind::Passport(*b"VE");
        for (kind, number) in [
            (CC, ""),
            (CC, " . "),
            (CC, "000"),
            (CC, "12/34"),
            (CC, "１２３"),
            (CC, "123\0"),
            (CC, "1O20304050"),
            (CC, "CC 1020304050"),
            (CC, "1.020.304.050-7"),
            (CC, "12.345.678-9"),
            (CC, "10203040507"),
            (ce, "CE 123456"),
            (ce, "123456-7"),
            (ppt, "PPT 1234567"),
            (ppt, "1234567-8"),
            (ve, "AB123<"),
            (DocumentKind::Passport(*b"1 "), "AB123"),
            (DocumentKind::Passport(*b"D<"), "AB123"),
        ] {
            assert_eq!(key().fingerprint(kind, number), None, "{kind:?} {number:?}");
        }
    }

    #[test]
    fn the_fingerprints_never_change() {
        // Computed apart, in Python.
        for (kind, number, expected) in [
            (
                CC,
                "1020304050",
                "41da01cbb0e6b866109d12c4160a4cde293ce12ea1e282587f19c4c7835751b0",
            ),
            (
                DocumentKind::Ce,
                "0e12345",
                "540200f1a39c80460c54a4d26e63ca1cdf6bbb6b8415bf82317b3f7ed865e20d",
            ),
            (
                DocumentKind::Ppt,
                "01234567",
                "fce7fddfb125be561bc9791cd70cf6861f7b6c248a11cc0113fce42ed84a8654",
            ),
            (
                DocumentKind::Passport(*b"VE"),
                "0ab-123",
                "0a68204206bf2bc56915f59c80967c18a1a42c54de4ecaf388c02d0d56d17acf",
            ),
        ] {
            let found = key().fingerprint(kind, number).expect("a number");
            let found = found.map(|byte| format!("{byte:02x}")).concat();
            assert_eq!(found, expected, "{kind:?}");
        }
    }
}
