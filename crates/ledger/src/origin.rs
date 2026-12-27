//! What is read from a document, an email or a message, and how the same
//! source is known again when it arrives another time.

use std::collections::BTreeSet;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use uuid::Uuid;

use crate::{BalancedTransaction, DocumentId, text_enum::text_enum};

text_enum! {
    SourceKind {
        Document = "document",
        Email = "email",
        WhatsApp = "whatsapp",
        /// Entered by the person.
        Manual = "manual",
    }
}

text_enum! {
    /// What can read a source, from the least to the most trusted.
    #[derive(PartialOrd, Ord)]
    ExtractorKind {
        /// A language or vision model: it may read otherwise each time.
        Model = "model",
        /// A program written for the format.
        Parser = "parser",
        Person = "person",
    }
}

/// Something facts are read from, by an id that is the same however many
/// times it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    Document(DocumentId),
    /// The id the mailbox gives the message. Never its `Message-ID`, which
    /// the sender chooses and may repeat or leave out.
    Email(&'a str),
    /// The `wamid` WhatsApp gives the message.
    WhatsApp(&'a str),
    /// The id the person's device made for the entry.
    Manual(Uuid),
}

impl Source<'_> {
    #[must_use]
    pub const fn kind(&self) -> SourceKind {
        match self {
            Self::Document(_) => SourceKind::Document,
            Self::Email(_) => SourceKind::Email,
            Self::WhatsApp(_) => SourceKind::WhatsApp,
            Self::Manual(_) => SourceKind::Manual,
        }
    }

    #[must_use]
    pub const fn document(&self) -> Option<DocumentId> {
        match self {
            Self::Document(id) => Some(*id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extractor {
    pub kind: ExtractorKind,
    pub name: String,
    pub version: u32,
}

impl Extractor {
    /// Whether its reading of a source takes the place of the one `other`
    /// made. Of any two at most one replaces the other, so readings never
    /// alternate, whatever the order they come in.
    #[must_use]
    pub fn replaces(&self, other: &Self) -> bool {
        self.kind > other.kind
            || (self.kind == other.kind && self.name == other.name && self.version > other.version)
    }
}

/// Where in its source a fact is, to show it to the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub page: Option<u16>,
    /// From 1.
    pub line: u32,
}

/// A fact as it was read: see [`SourceKey::fact`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub place: Place,
    /// The fingerprint of what it says.
    pub content: [u8; 32],
    pub transaction: BalancedTransaction,
}

/// All that `extractor` found in `source`. What an earlier reading found and
/// this one did not is taken for a mistake, so never give a part, nor one
/// that does not add up to the source's own totals.
#[derive(Debug, Clone)]
pub struct Reading<'a> {
    pub source: Source<'a>,
    /// The id of an email or a message, encrypted, to find it again.
    pub sealed_id: Option<Vec<u8>>,
    pub extractor: Extractor,
    pub facts: Vec<Fact>,
}

/// Where a transaction came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub source: SourceKind,
    pub document: Option<DocumentId>,
    pub sealed_id: Option<Vec<u8>>,
    pub extractor: Extractor,
    pub place: Place,
}

/// A fact in the ledger, read earlier from the same source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownFact {
    pub sequence: i64,
    pub place: Place,
    pub content: [u8; 32],
    /// The person reversed it, so it stays out.
    pub removed: bool,
}

/// What a new reading changes, by the position of the facts read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub post: Vec<usize>,
    pub reverse: Vec<i64>,
    /// Now read otherwise, where the person had removed what was read
    /// before. They may have entered it themselves: only they can tell.
    pub ask: Vec<usize>,
}

/// Compares what was read before with a reading that replaces it. Facts are
/// matched by what they say, those in the same place first, so one that only
/// moved is not touched and two equal ones stay two.
#[must_use]
pub fn compare(known: &[KnownFact], read: &[Fact]) -> Changes {
    let mut unmatched: Vec<&KnownFact> = known.iter().collect();
    let mut new: BTreeSet<usize> = (0..read.len()).collect();
    for same_place in [true, false] {
        new.retain(|&index| {
            let fact = &read[index];
            let found = unmatched.iter().position(|known| {
                known.content == fact.content && (!same_place || known.place == fact.place)
            });
            found.map(|at| unmatched.remove(at)).is_none()
        });
    }
    let (removed, gone): (Vec<&KnownFact>, Vec<&KnownFact>) =
        unmatched.into_iter().partition(|known| known.removed);
    let (ask, post) = new
        .into_iter()
        .partition(|&index| removed.iter().any(|known| known.place == read[index].place));
    Changes {
        post,
        reverse: gone.into_iter().map(|known| known.sequence).collect(),
        ask,
    }
}

/// A person's own key for recognizing what was read before. Without it, a
/// fingerprint tells neither its source nor that two people have the same one.
///
/// Neither the key nor what is fingerprinted can ever change: every source
/// would look new, and all of it would be posted again.
pub struct SourceKey(Hmac<Sha256>);

impl SourceKey {
    #[must_use]
    #[allow(clippy::missing_panics_doc)] // HMAC takes a key of any length.
    pub fn new(key: &[u8; 32]) -> Self {
        Self(Hmac::new_from_slice(key).expect("HMAC takes a key of any length"))
    }

    #[must_use]
    pub fn source(&self, source: Source<'_>) -> [u8; 32] {
        let id = match &source {
            Source::Document(id) => id.as_uuid().as_bytes().as_slice(),
            Source::Email(id) | Source::WhatsApp(id) => id.as_bytes(),
            Source::Manual(id) => id.as_bytes().as_slice(),
        };
        self.fingerprint(&[b"source", source.kind().as_str().as_bytes(), id])
    }

    /// The fact that `transaction` records. `text` is what its source says of
    /// it, before encryption and in [NFC](https://unicode.org/reports/tr15/).
    #[must_use]
    pub fn fact(&self, place: Place, transaction: BalancedTransaction, text: &str) -> Fact {
        Fact {
            place,
            content: self.content(&transaction, text),
            transaction,
        }
    }

    /// What it moves, when and the text. How it is classified and the order
    /// of its postings do not count.
    fn content(&self, transaction: &BalancedTransaction, text: &str) -> [u8; 32] {
        let day = transaction.value_date().to_julian_day().to_be_bytes();
        let mut postings: Vec<_> = transaction
            .postings()
            .iter()
            .map(|posting| {
                let mut bytes = posting.account_id.as_uuid().as_bytes().to_vec();
                bytes.extend(posting.amount_minor.to_be_bytes());
                bytes.extend(posting.counterparty_hmac.iter().flatten());
                bytes
            })
            .collect();
        postings.sort_unstable();
        let mut parts: Vec<&[u8]> = vec![b"content", &day, text.as_bytes()];
        parts.extend(postings.iter().map(Vec::as_slice));
        self.fingerprint(&parts)
    }

    /// Each part goes with its length, so no two lists of parts look alike.
    fn fingerprint(&self, parts: &[&[u8]]) -> [u8; 32] {
        let mut mac = self.0.clone();
        for part in parts {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part);
        }
        mac.finalize().into_bytes().into()
    }
}

#[cfg(test)]
mod tests {
    use common::Currency::COP;
    use time::macros::date;

    use super::*;
    use crate::{
        Account, AccountId, AccountSubtype, Posting, TransactionDraft, TransactionId,
        TransactionKind,
    };

    const KEY: [u8; 32] = [7; 32];
    const SOURCES: [&str; 4] = [
        "72f95c43ffee4c82e6adb7f2ddc4a39f36b1288135e7eece6a67af2b569c5b2f",
        "a04674cd3819ba62b0b853d9eeb097891b1e16a5afc1ec7cfc2e1922d11e8e43",
        "4cd8c4c6f1e51bd300d300334a7c1e6de2dee838f2bd1eca196a9d59d378680a",
        "ea40879b56be723dbd7493c528dea52f4f14533dea98becef3776f3e7a333545",
    ];
    const CONTENT: &str = "dd430f5ed8b133675424725d4d30ff6d6616488eaabfdb0ecf0ab8a335302736";

    fn place(line: u32) -> Place {
        Place { page: None, line }
    }

    fn payment(amount: i64) -> TransactionDraft {
        let account = |id| Account {
            id: AccountId::from_uuid(Uuid::from_u128(id)),
            subtype: AccountSubtype::BankDeposit,
            currency: COP,
            business_id: None,
            institution: None,
            opened_on: date!(2026 - 01 - 01),
            closed_on: None,
        };
        TransactionDraft {
            id: TransactionId::generate(),
            kind: TransactionKind::Standard,
            value_date: date!(2026 - 01 - 02),
            sealed: Some(Uuid::now_v7().as_bytes().to_vec()),
            postings: vec![
                Posting::new(&account(1), amount),
                Posting::new(&account(2), -amount),
            ],
        }
    }

    fn fact(line: u32, amount: i64) -> Fact {
        let transaction = payment(amount).balance().expect("balances");
        SourceKey::new(&KEY).fact(place(line), transaction, "café")
    }

    fn known(sequence: i64, line: u32, amount: i64, removed: bool) -> KnownFact {
        let Fact { place, content, .. } = fact(line, amount);
        KnownFact {
            sequence,
            place,
            content,
            removed,
        }
    }

    fn hex(bytes: [u8; 32]) -> String {
        bytes.map(|byte| format!("{byte:02x}")).concat()
    }

    /// Changing any of these would post every source again.
    #[test]
    fn the_fingerprints_never_change() {
        let key = SourceKey::new(&KEY);
        let id = Uuid::from_u128(1);
        let told = [
            Source::Document(DocumentId::from_uuid(id)),
            Source::Email("a"),
            Source::WhatsApp("a"),
            Source::Manual(id),
        ]
        .map(|source| hex(key.source(source)));
        assert_eq!(told, SOURCES);
        let mut draft = payment(500);
        draft.postings[1].counterparty_hmac = Some([9; 32]);
        let transaction = draft.balance().expect("balances");
        assert_eq!(hex(key.content(&transaction, "café")), CONTENT);
    }

    #[test]
    fn only_what_moved_when_and_the_text_make_the_content() {
        let key = SourceKey::new(&KEY);
        let content =
            |draft: TransactionDraft, text| key.content(&draft.balance().expect("balances"), text);
        let first = content(payment(500), "café");
        let mut same = payment(500);
        same.postings.reverse();
        same.postings[0].category = Some("food".to_owned());
        assert_eq!(content(same, "café"), first);

        let mut other_day = payment(500);
        other_day.value_date = date!(2026 - 01 - 03);
        let mut other_party = payment(500);
        other_party.postings[0].counterparty_hmac = Some([9; 32]);
        for (draft, text) in [
            (payment(501), "café"),
            (payment(500), "té"),
            (other_day, "café"),
            (other_party, "café"),
        ] {
            assert_ne!(content(draft, text), first);
        }
        let other_key = SourceKey::new(&[8; 32]);
        assert_ne!(
            other_key.content(&payment(500).balance().expect("balances"), "café"),
            first
        );
        assert_ne!(
            other_key.source(Source::Email("a")),
            key.source(Source::Email("a"))
        );
    }

    #[test]
    fn of_two_extractors_at_most_one_replaces_the_other() {
        let mut all = Vec::new();
        for &kind in ExtractorKind::ALL {
            for name in ["a", "b"] {
                all.extend([1, 2].map(|version| Extractor {
                    kind,
                    name: name.to_owned(),
                    version,
                }));
            }
        }
        for one in &all {
            for other in &all {
                assert!(
                    !(one.replaces(other) && other.replaces(one)),
                    "{one:?} {other:?}"
                );
            }
        }
        let [model, parser] = [ExtractorKind::Model, ExtractorKind::Parser].map(|kind| Extractor {
            kind,
            name: "a".to_owned(),
            version: 1,
        });
        let later = Extractor {
            version: 2,
            ..model.clone()
        };
        assert!(later.replaces(&model) && parser.replaces(&later));
        assert!(!later.replaces(&later));
    }

    #[test]
    fn what_moved_to_another_line_is_not_touched() {
        let before = [
            known(1, 1, 100, false),
            known(2, 2, 7, false),
            known(3, 3, 300, false),
        ];
        let changes = compare(&before, &[fact(1, 100), fact(2, 300)]);
        assert_eq!(
            changes,
            Changes {
                reverse: vec![2],
                ..Changes::default()
            }
        );
    }

    #[test]
    fn two_equal_facts_stay_two() {
        let before = [known(1, 1, 500, false), known(2, 2, 500, false)];
        assert_eq!(
            compare(&before, &[fact(1, 500), fact(2, 500)]),
            Changes::default()
        );
        let changes = compare(&before, &[fact(2, 500)]);
        assert_eq!(
            changes,
            Changes {
                reverse: vec![1],
                ..Changes::default()
            }
        );
        let changes = compare(&before, &[fact(1, 500), fact(2, 500), fact(3, 500)]);
        assert_eq!(
            changes,
            Changes {
                post: vec![2],
                ..Changes::default()
            }
        );
    }

    #[test]
    fn what_the_person_removed_stays_out_and_its_correction_is_asked() {
        let before = [known(1, 1, 500, true)];
        assert_eq!(compare(&before, &[fact(1, 500)]), Changes::default());
        assert_eq!(compare(&before, &[]), Changes::default());
        let changes = compare(&before, &[fact(1, 700), fact(2, 800)]);
        assert_eq!(
            changes,
            Changes {
                ask: vec![0],
                post: vec![1],
                reverse: vec![]
            }
        );
    }
}
