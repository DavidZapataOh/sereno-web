//! Official exchange rates, shared by everyone.

use std::collections::BTreeMap;

use common::Currency;
use ledger::{Rate, RateSource, RateValue};
use sqlx::{query, query_scalar};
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

    /// The official rates from `day` on.
    pub async fn official_rates(
        &self,
        base: Currency,
        quote: Currency,
        day: Date,
    ) -> Result<BTreeMap<Date, RateValue>, StoreError> {
        query!(
            "SELECT day, value_e8 FROM exchange_rate WHERE base = $1 AND quote = $2 AND day >= $3",
            base.to_string(),
            quote.to_string(),
            day,
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|row| Ok((row.day, RateValue::from_e8(row.value_e8).map_err(decode)?)))
        .collect()
    }

    /// The last day up to which none is missing since `first`. `None` when
    /// `first` is.
    pub async fn official_rates_complete_until(
        &self,
        base: Currency,
        quote: Currency,
        first: Date,
    ) -> Result<Option<Date>, StoreError> {
        Ok(query_scalar!(
            "SELECT day FROM (SELECT day, lead(day) OVER (ORDER BY day) AS next FROM exchange_rate \
                              WHERE base = $1 AND quote = $2 AND day >= $3) AS rate \
             WHERE next IS DISTINCT FROM day + 1 \
             AND EXISTS (SELECT FROM exchange_rate WHERE base = $1 AND quote = $2 AND day = $3) \
             ORDER BY day LIMIT 1",
            base.to_string(),
            quote.to_string(),
            first,
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    /// The days from `from` to `until`, both included, for which `source` has
    /// given no dollar rate, in order.
    pub async fn days_without_rate(
        &self,
        source: RateSource,
        from: Date,
        until: Date,
    ) -> Result<Vec<Date>, StoreError> {
        Ok(query_scalar!(
            r#"SELECT day::date AS "day!" FROM generate_series($2::date, $3::date, '1 day') AS day
               WHERE NOT EXISTS (SELECT FROM exchange_rate_source s
                                 WHERE s.base = 'USD' AND s.quote = 'COP' AND s.day = day.day::date AND s.source = $1)
               ORDER BY day"#,
            source.as_str(),
            from,
            until,
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Notes that the sources did not say the same for `day`.
    pub async fn dispute_official_rate(
        &self,
        base: Currency,
        quote: Currency,
        day: Date,
    ) -> Result<(), StoreError> {
        query!(
            "INSERT INTO disputed_rate (base, quote, day) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            base.to_string(),
            quote.to_string(),
            day,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The disputed days that both sources have not agreed on yet, in order.
    pub async fn disputed_rate_days(
        &self,
        base: Currency,
        quote: Currency,
    ) -> Result<Vec<Date>, StoreError> {
        Ok(query_scalar!(
            "SELECT day FROM disputed_rate d WHERE base = $1 AND quote = $2 \
             AND (SELECT count(*) FROM exchange_rate_source s \
                  WHERE s.base = d.base AND s.quote = d.quote AND s.day = d.day) < 2 \
             ORDER BY day",
            base.to_string(),
            quote.to_string(),
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Saves `rates` as given by `response`, and returns for how many days its
    /// source had not said so before. A second source confirms a saved rate
    /// by giving the same value, then or later.
    ///
    /// # Errors
    /// [`StoreError::RateConflict`] when a day has another value; then nothing
    /// is saved.
    pub async fn record_official_rates(
        &self,
        rates: &[Rate],
        response: &RateResponse,
    ) -> Result<u64, StoreError> {
        let bases: Vec<String> = rates.iter().map(|rate| rate.base.to_string()).collect();
        let quotes: Vec<String> = rates.iter().map(|rate| rate.quote.to_string()).collect();
        let days: Vec<Date> = rates.iter().map(|rate| rate.day).collect();
        let values: Vec<i64> = rates.iter().map(|rate| rate.value.as_e8()).collect();
        let mut tx = self.pool.begin().await?;
        // In order, so that two loads at once wait for each other.
        query!(
            "INSERT INTO exchange_rate (base, quote, day, value_e8) \
             SELECT base, quote, day, value_e8 \
             FROM unnest($1::text[], $2::text[], $3::date[], $4::bigint[]) AS new (base, quote, day, value_e8) \
             ORDER BY base, quote, day \
             ON CONFLICT (base, quote, day) DO NOTHING",
            &bases,
            &quotes,
            &days,
            &values,
        )
        .execute(&mut *tx)
        .await?;
        let conflict = query!(
            r#"SELECT day, exchange_rate.value_e8 AS saved, new.value_e8 AS "given!" FROM exchange_rate
               JOIN unnest($1::text[], $2::text[], $3::date[], $4::bigint[]) AS new (base, quote, day, value_e8)
                 USING (base, quote, day)
               WHERE exchange_rate.value_e8 <> new.value_e8
               ORDER BY day LIMIT 1"#,
            &bases,
            &quotes,
            &days,
            &values,
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(conflict) = conflict {
            return Err(StoreError::RateConflict {
                day: conflict.day,
                saved: RateValue::from_e8(conflict.saved).map_err(decode)?,
                given: RateValue::from_e8(conflict.given).map_err(decode)?,
            });
        }
        let response_id = query_scalar!(
            "INSERT INTO rate_response (source, url, body, fetched_at) VALUES ($1, $2, $3, $4) RETURNING id",
            response.source.as_str(),
            response.url,
            response.body,
            response.fetched_at,
        )
        .fetch_one(&mut *tx)
        .await?;
        let said = query!(
            "INSERT INTO exchange_rate_source (base, quote, day, source, response_id) \
             SELECT base, quote, day, $4, $5 \
             FROM unnest($1::text[], $2::text[], $3::date[]) AS new (base, quote, day) \
             ORDER BY base, quote, day \
             ON CONFLICT (base, quote, day, source) DO NOTHING",
            &bases,
            &quotes,
            &days,
            response.source.as_str(),
            response_id,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        // An answer already on record is not kept again.
        if said > 0 {
            tx.commit().await?;
        }
        Ok(said)
    }
}
