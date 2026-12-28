use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};

/// What identifies a person before the State.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentKind {
    Cc,
    Ce,
    Ppt,
    /// Two countries may give the same number: this is the one that issued it,
    /// in two letters.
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
    /// `None` when it is not one.
    #[must_use]
    pub fn fingerprint(&self, kind: DocumentKind, number: &str) -> Option<[u8; 32]> {
        let mut written = String::new();
        for letter in number.chars() {
            match letter {
                '.' | ',' | '-' => {}
                _ if letter.is_whitespace() => {}
                _ if letter.is_ascii_alphanumeric() => written.push(letter.to_ascii_uppercase()),
                _ => return None,
            }
        }
        let (country, number) = match kind {
            DocumentKind::Passport(country) => (country, written.as_str()),
            _ => (*b"CO", written.trim_start_matches('0')),
        };
        if number.is_empty() {
            return None;
        }
        let [a, b] = country.map(|letter| char::from(letter.to_ascii_uppercase()));
        let message = format!("document\0{}\0{a}{b}\0{number}", kind.as_str());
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
        for number in ["", " . ", "000", "12/34", "１２３", "123\0"] {
            assert_eq!(key().fingerprint(CC, number), None, "{number:?}");
        }
    }

    #[test]
    fn the_fingerprints_never_change() {
        let found = key().fingerprint(CC, "1020304050").expect("a number");
        let found = found.map(|byte| format!("{byte:02x}")).concat();
        assert_eq!(
            found,
            "41da01cbb0e6b866109d12c4160a4cde293ce12ea1e282587f19c4c7835751b0"
        );
    }
}
