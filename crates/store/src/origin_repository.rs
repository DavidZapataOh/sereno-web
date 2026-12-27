//! Posts what is read from a source once, however many times it arrives, and
//! tells where each transaction came from.

use std::collections::BTreeSet;

use ledger::{
    DocumentId, Extractor, Fact, KnownFact, Origin, Place, Reading, Source, SourceKey,
    TransactionId, compare,
};
use sqlx::query;
use time::Date;

use crate::{
    Posted,
    ledger_repository::hash,
    repository::{StoreError, UnitOfWork, decode},
};

/// What a reading put in force did to the ledger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recorded {
    /// Each fact posted, by its position in the reading.
    pub posted: Vec<(usize, Posted)>,
    /// The transactions reversed, each on its own day, because the reading
    /// does not have them. Transfers they were half of are undone too.
    pub reversed: Vec<i64>,
    /// Facts not posted: the person removed something from this source and any
    /// of these may be it, read right. Only they can tell. Save the question
    /// in this unit of work, since it is not kept here, and answer it with
    /// [`UnitOfWork::accept`].
    pub ask: Vec<usize>,
}

fn place(page: Option<i64>, line: i64) -> Result<Place, StoreError> {
    Ok(Place {
        page: page.map(TryInto::try_into).transpose().map_err(decode)?,
        line: line.try_into().map_err(decode)?,
    })
}

#[allow(clippy::missing_errors_doc)] // The same for all: see `UnitOfWork`.
impl UnitOfWork {
    /// Puts `reading` in force: posts what it has and the ledger does not, and
    /// reverses what an earlier reading of the source had and it does not.
    /// `None`, and nothing written, when the source already has a reading that
    /// this one does not replace ([`Extractor::replaces`]).
    ///
    /// # Errors
    /// [`StoreError::NothingRead`] when it has no facts or its source no id.
    pub async fn record(
        &mut self,
        reading: Reading<'_>,
        key: &SourceKey,
    ) -> Result<Option<Recorded>, StoreError> {
        if reading.facts.is_empty() || reading.source.is_nameless() {
            return Err(StoreError::NothingRead);
        }
        // Two readings of one source at once take turns.
        self.lock_ledger().await?;
        let source = key.source(reading.source);
        let number = match self.reading_in_force(&source).await? {
            None => 1,
            Some((number, extractor)) if reading.extractor.replaces(&extractor) => number + 1,
            Some(_) => return Ok(None),
        };
        let document = reading.source.document();
        query!(
            "INSERT INTO source_reading (user_id, source_hmac, number, source, document_id, sealed_id, \
             extractor_kind, extractor, extractor_version) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            self.user.as_uuid(),
            &source[..],
            number,
            reading.source.kind().as_str(),
            document.as_ref().map(DocumentId::as_uuid),
            reading.source.sealed_id(),
            reading.extractor.kind.as_str(),
            reading.extractor.name,
            i64::from(reading.extractor.version),
        )
        .execute(&mut *self.tx)
        .await?;

        let known = self.known_facts(&source).await?;
        let facts: Vec<_> = known.iter().map(|(fact, ..)| *fact).collect();
        let changes = compare(&facts, &reading.facts);
        for (fact, id, value_date) in known {
            if changes.reverse.contains(&fact.sequence) {
                let undone = self.reverse(id, value_date).await?;
                self.save_origin(undone.sequence, &source, number, fact.place, &fact.content)
                    .await?;
            }
        }
        let post: BTreeSet<_> = changes.post.into_iter().collect();
        let mut posted = Vec::with_capacity(post.len());
        for (index, fact) in reading.facts.into_iter().enumerate() {
            if post.contains(&index) {
                let transaction = self.post(fact.transaction).await?;
                self.save_origin(
                    transaction.sequence,
                    &source,
                    number,
                    fact.place,
                    &fact.content,
                )
                .await?;
                posted.push((index, transaction));
            }
        }
        Ok(Some(Recorded {
            posted,
            reversed: changes.reverse,
            ask: changes.ask,
        }))
    }

    /// Posts a fact of a source already recorded because the person says it
    /// counts: one asked about, or one they had removed. If they say it does
    /// not, accept it and reverse it, so that no later reading asks again.
    ///
    /// # Errors
    /// [`StoreError::NothingRead`] when the source was never recorded.
    pub async fn accept(
        &mut self,
        source: Source<'_>,
        fact: Fact,
        key: &SourceKey,
    ) -> Result<Posted, StoreError> {
        self.lock_ledger().await?;
        let source = key.source(source);
        let (reading, _) = self
            .reading_in_force(&source)
            .await?
            .ok_or(StoreError::NothingRead)?;
        let posted = self.post(fact.transaction).await?;
        self.save_origin(posted.sequence, &source, reading, fact.place, &fact.content)
            .await?;
        Ok(posted)
    }

    async fn reading_in_force(
        &mut self,
        source: &[u8; 32],
    ) -> Result<Option<(i64, Extractor)>, StoreError> {
        query!(
            "SELECT number, extractor_kind, extractor, extractor_version FROM source_reading \
             WHERE user_id = $1 AND source_hmac = $2 ORDER BY number DESC LIMIT 1",
            self.user.as_uuid(),
            &source[..],
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|row| {
            let extractor = extractor(&row.extractor_kind, row.extractor, row.extractor_version)?;
            Ok((row.number, extractor))
        })
        .transpose()
    }

    /// The facts of a source that stand, or that the person removed, in the
    /// order they were posted.
    async fn known_facts(
        &mut self,
        source: &[u8; 32],
    ) -> Result<Vec<(KnownFact, TransactionId, Date)>, StoreError> {
        query!(
            r#"SELECT t.sequence, t.id, t.value_date, o.page, o.line, o.content_hmac,
                      undo.sequence IS NOT NULL AS "removed!"
               FROM origin o
               JOIN ledger_transaction t USING (user_id, sequence)
               LEFT JOIN ledger_transaction undo ON undo.user_id = t.user_id AND undo.reverses = t.sequence
               LEFT JOIN origin correction ON correction.user_id = undo.user_id AND correction.sequence = undo.sequence
               WHERE o.user_id = $1 AND o.source_hmac = $2 AND t.kind <> 'reversal' AND correction.sequence IS NULL
               ORDER BY t.sequence"#,
            self.user.as_uuid(),
            &source[..],
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            let fact = KnownFact {
                sequence: row.sequence,
                place: place(row.page, row.line)?,
                content: hash(row.content_hmac)?,
                removed: row.removed,
            };
            Ok((fact, TransactionId::from_uuid(row.id), row.value_date))
        })
        .collect()
    }

    async fn save_origin(
        &mut self,
        sequence: i64,
        source: &[u8; 32],
        reading: i64,
        place: Place,
        content: &[u8; 32],
    ) -> Result<(), StoreError> {
        query!(
            "INSERT INTO origin (user_id, sequence, source_hmac, reading, page, line, content_hmac) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            self.user.as_uuid(),
            sequence,
            &source[..],
            reading,
            place.page.map(i64::from),
            i64::from(place.line),
            &content[..],
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// Where the transaction numbered `sequence` came from. `None` for one
    /// that no reading of a source made.
    pub async fn origin(&mut self, sequence: i64) -> Result<Option<Origin>, StoreError> {
        query!(
            "SELECT r.source, r.document_id, r.sealed_id, r.extractor_kind, r.extractor, r.extractor_version, o.page, o.line \
             FROM origin o JOIN source_reading r \
             ON r.user_id = o.user_id AND r.source_hmac = o.source_hmac AND r.number = o.reading \
             WHERE o.user_id = $1 AND o.sequence = $2",
            self.user.as_uuid(),
            sequence,
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|row| {
            Ok(Origin {
                source: row.source.parse().map_err(decode)?,
                document: row.document_id.map(DocumentId::from_uuid),
                sealed_id: row.sealed_id,
                extractor: extractor(&row.extractor_kind, row.extractor, row.extractor_version)?,
                place: place(row.page, row.line)?,
            })
        })
        .transpose()
    }
}

fn extractor(kind: &str, name: String, version: i64) -> Result<Extractor, StoreError> {
    Ok(Extractor {
        kind: kind.parse().map_err(decode)?,
        name,
        version: version.try_into().map_err(decode)?,
    })
}
