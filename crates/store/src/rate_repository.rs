//! Official exchange rates, shared by everyone.

use common::Currency;
use ledger::{Rate, RateSource, RateValue};
use sqlx::{query, query_scalar, types::Uuid};
use time::{Date, OffsetDateTime};

use crate::repository::{Store, StoreError, decode};

/// What an official source answered, word for word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateResponse {
    pub source: RateSource,
    pub url: String,
    pub body: String,
    pub fetched_at: OffsetDateTime,
}

#[allow(clippy::missing_errors_doc)] // `StoreError` when the database refuses.
impl Store {
    /// The official rate in force on `day`. `None` when it is not known yet:
    /// another day's never stands in for it.
    pub async fn official_rate(
        &self,
        base: Currency,
        quote: Currency,
        day: Date,
    ) -> Result<Option<Rate>, StoreError> {
        query_scalar!(
            "SELECT value_e8 FROM exchange_rate WHERE base = $1 AND quote = $2 AND day = $3",
            base.to_string(),
            quote.to_string(),
            day,
        )
        .fetch_optional(&self.pool)
        .await?
        .map(|value| {
            Ok(Rate {
                base,
                quote,
                day,
                value: RateValue::from_e8(value).map_err(decode)?,
            })
        })
        .transpose()
    }

    /// Saves `rates` with the answer they were read from and, when another
    /// source gave the same values, its answer. Days already saved with the
    /// same value stay as they are, and it returns how many were new.
    ///
    /// # Errors
    /// [`StoreError::RateConflict`] when a day is saved with another value;
    /// then nothing is saved.
    pub async fn record_official_rates(
        &self,
        rates: &[Rate],
        response: &RateResponse,
        confirmation: Option<&RateResponse>,
    ) -> Result<u64, StoreError> {
        let mut tx = self.pool.begin().await?;
        let mut ids = [None; 2];
        for (id, response) in ids.iter_mut().zip([Some(response), confirmation]) {
            let Some(response) = response else { continue };
            *id = Some(
                query_scalar!(
                    "INSERT INTO rate_response (source, url, body, fetched_at) VALUES ($1, $2, $3, $4) RETURNING id",
                    response.source.as_str(),
                    response.url,
                    response.body,
                    response.fetched_at,
                )
                .fetch_one(&mut *tx)
                .await?,
            );
        }
        let bases: Vec<String> = rates.iter().map(|rate| rate.base.to_string()).collect();
        let quotes: Vec<String> = rates.iter().map(|rate| rate.quote.to_string()).collect();
        let days: Vec<Date> = rates.iter().map(|rate| rate.day).collect();
        let values: Vec<i64> = rates.iter().map(|rate| rate.value.as_e8()).collect();
        let inserted = query!(
            "INSERT INTO exchange_rate (base, quote, day, value_e8, response_id, confirmation_id) \
             SELECT base, quote, day, value_e8, $5, $6 \
             FROM unnest($1::text[], $2::text[], $3::date[], $4::bigint[]) AS new (base, quote, day, value_e8) \
             ON CONFLICT (base, quote, day) DO NOTHING",
            &bases,
            &quotes,
            &days,
            &values,
            ids[0],
            ids[1] as Option<Uuid>,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let conflict = query_scalar!(
            r#"SELECT min(day) AS "day" FROM exchange_rate
               JOIN unnest($1::text[], $2::text[], $3::date[], $4::bigint[]) AS new (base, quote, day, value_e8)
                 USING (base, quote, day)
               WHERE exchange_rate.value_e8 <> new.value_e8"#,
            &bases,
            &quotes,
            &days,
            &values,
        )
        .fetch_one(&mut *tx)
        .await?;
        if let Some(day) = conflict {
            return Err(StoreError::RateConflict { day });
        }
        // An answer that taught nothing new proves nothing: it is not kept.
        if inserted > 0 {
            tx.commit().await?;
        }
        Ok(inserted)
    }
}
