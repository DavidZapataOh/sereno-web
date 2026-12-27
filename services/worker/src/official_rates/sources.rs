//! The two places where the official dollar rate (TRM) is published.

use std::time::Duration;

use common::Currency;
use ledger::{Rate, RateSource, RateValue};
use reqwest::{Client, RequestBuilder, StatusCode, header::CONTENT_TYPE};
use serde::Deserialize;
use store::RateResponse;
use time::{
    Date, OffsetDateTime, format_description::well_known::Iso8601, macros::format_description,
};

/// <https://www.datos.gov.co/resource/32sa-8pi3>, the authority's own dataset.
pub const DATOS_ABIERTOS: &str = "https://www.datos.gov.co/resource/32sa-8pi3.json";
/// Its description is at the same address with `?WSDL`.
pub const SUPERFINANCIERA: &str = "https://www.superfinanciera.gov.co/SuperfinancieraWebServiceTRM/TCRMServicesWebService/TCRMServicesWebService";

/// The whole history since 1991 is about 8,500 periods.
const LIMIT: usize = 50_000;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{} cannot be reached: {error}", publisher.as_str())]
    Unreachable {
        publisher: RateSource,
        error: reqwest::Error,
    },
    #[error("{} answered {status}", publisher.as_str())]
    Refused {
        publisher: RateSource,
        status: StatusCode,
    },
    /// Not what its documentation says, so none of it is believed.
    #[error("{} answered something else: {reason}", publisher.as_str())]
    Unexpected {
        publisher: RateSource,
        reason: &'static str,
    },
}

/// A rate and the days it is in force, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub from: Date,
    pub until: Date,
    pub value: RateValue,
}

impl Period {
    #[must_use]
    pub fn contains(&self, day: Date) -> bool {
        (self.from..=self.until).contains(&day)
    }

    pub fn rates(self) -> impl Iterator<Item = Rate> {
        std::iter::successors(Some(self.from), |day| day.next_day())
            .take_while(move |day| *day <= self.until)
            .map(move |day| Rate {
                base: Currency::USD,
                quote: Currency::COP,
                day,
                value: self.value,
            })
    }
}

/// What a source published, in order, and its answer word for word.
#[derive(Debug, Clone)]
pub struct Published {
    pub periods: Vec<Period>,
    pub response: RateResponse,
}

#[derive(Debug, Clone)]
pub struct Sources {
    http: Client,
    datos_abiertos: String,
    superfinanciera: String,
}

impl Sources {
    /// # Errors
    /// Returns an error when TLS cannot be set up.
    pub fn new(datos_abiertos: &str, superfinanciera: &str) -> Result<Self, reqwest::Error> {
        Ok(Self {
            http: Client::builder().timeout(Duration::from_secs(60)).build()?,
            datos_abiertos: datos_abiertos.to_owned(),
            superfinanciera: superfinanciera.to_owned(),
        })
    }

    /// Every period in force on `day` or after. Empty when none is published.
    ///
    /// # Errors
    /// Returns [`SourceError`] when the answer does not come or is not to be
    /// believed.
    pub async fn datos_abiertos(&self, day: Date) -> Result<Published, SourceError> {
        // https://dev.socrata.com/docs/queries/
        let request = self.http.get(&self.datos_abiertos).query(&[
            ("$where", format!("vigenciahasta >= '{day}'")),
            ("$order", "vigenciadesde".to_owned()),
            ("$limit", LIMIT.to_string()),
        ]);
        let response = answer(RateSource::DatosAbiertos, request).await?;
        let periods =
            read_datos_abiertos(&response.body).map_err(|reason| SourceError::Unexpected {
                publisher: RateSource::DatosAbiertos,
                reason,
            })?;
        Ok(Published { periods, response })
    }

    /// The period in force on `day`, or `None` when it is not published.
    ///
    /// # Errors
    /// As [`Sources::datos_abiertos`].
    pub async fn superfinanciera(&self, day: Date) -> Result<Option<Published>, SourceError> {
        let envelope = format!(
            r#"<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/" xmlns:act="http://action.trm.services.generic.action.superfinanciera.nexura.sc.com.co/"><soapenv:Body><act:queryTCRM><tcrmQueryAssociatedDate>{day}</tcrmQueryAssociatedDate></act:queryTCRM></soapenv:Body></soapenv:Envelope>"#
        );
        let request = self
            .http
            .post(&self.superfinanciera)
            .header(CONTENT_TYPE, "text/xml; charset=utf-8")
            .body(envelope);
        let response = answer(RateSource::Superfinanciera, request).await?;
        let period = read_superfinanciera(&response.body, day).map_err(|reason| {
            SourceError::Unexpected {
                publisher: RateSource::Superfinanciera,
                reason,
            }
        })?;
        Ok(period.map(|period| Published {
            periods: vec![period],
            response,
        }))
    }
}

async fn answer(source: RateSource, request: RequestBuilder) -> Result<RateResponse, SourceError> {
    let unreachable = |error| SourceError::Unreachable {
        publisher: source,
        error,
    };
    let response = request.send().await.map_err(unreachable)?;
    let status = response.status();
    if status != StatusCode::OK {
        return Err(SourceError::Refused {
            publisher: source,
            status,
        });
    }
    Ok(RateResponse {
        source,
        url: response.url().to_string(),
        body: response.text().await.map_err(unreachable)?,
        fetched_at: OffsetDateTime::now_utc(),
    })
}

#[derive(Deserialize)]
struct Row {
    valor: String,
    unidad: String,
    vigenciadesde: String,
    vigenciahasta: String,
}

fn read_datos_abiertos(body: &str) -> Result<Vec<Period>, &'static str> {
    let midnight = format_description!("[year]-[month]-[day]T00:00:00.000");
    let rows: Vec<Row> = serde_json::from_str(body).map_err(|_| "not the dataset's rows")?;
    let periods = rows
        .into_iter()
        .map(|row| {
            let day = |text: &str| Date::parse(text, midnight).map_err(|_| "not a day");
            period(
                &row.unidad,
                day(&row.vigenciadesde)?,
                day(&row.vigenciahasta)?,
                &row.valor,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    if periods
        .windows(2)
        .any(|pair| pair[0].until.next_day() != Some(pair[1].from))
    {
        return Err("periods with a gap or an overlap");
    }
    Ok(periods)
}

fn read_superfinanciera(body: &str, day: Date) -> Result<Option<Period>, &'static str> {
    let document = roxmltree::Document::parse(body).map_err(|_| "not XML")?;
    let field = |name| {
        document
            .descendants()
            .find(|node| node.tag_name().name() == name)
            .and_then(|node| node.text())
            .ok_or("a field is missing")
    };
    if field("success")? != "true" {
        return Err("no success");
    }
    let date = |text| Date::parse(text, &Iso8601::DEFAULT).map_err(|_| "not a day");
    let period = period(
        field("unit")?,
        date(field("validityFrom")?)?,
        date(field("validityTo")?)?,
        field("value")?,
    )?;
    // For a day without a rate it answers, with success, the nearest one's.
    Ok(period.contains(day).then_some(period))
}

fn period(unit: &str, from: Date, until: Date, value: &str) -> Result<Period, &'static str> {
    if unit != "COP" {
        return Err("not in pesos");
    }
    if until < from {
        return Err("a period that ends before it starts");
    }
    let value = value.parse().map_err(|_| "not a rate")?;
    Ok(Period { from, until, value })
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    // Both sources' own answers, kept as they came on 2026-12-27.
    const ROWS: &str = include_str!("../../tests/answers/datos_abiertos.json");
    const IN_FORCE: &str = include_str!("../../tests/answers/superfinanciera.xml");
    const NEAREST: &str = include_str!("../../tests/answers/superfinanciera_nearest.xml");
    const INVALID: &str = include_str!("../../tests/answers/superfinanciera_invalid.xml");

    fn christmas() -> Period {
        Period {
            from: date!(2026 - 12 - 25),
            until: date!(2026 - 12 - 28),
            value: "3386.6".parse().expect("a rate"),
        }
    }

    #[test]
    fn reads_what_both_sources_answer() {
        let periods = read_datos_abiertos(ROWS).expect("rows");
        assert_eq!(periods.len(), 3);
        assert_eq!(periods.last(), Some(&christmas()));
        assert_eq!(
            read_superfinanciera(IN_FORCE, date!(2026 - 12 - 27)),
            Ok(Some(christmas()))
        );
        assert_eq!(read_datos_abiertos("[]"), Ok(vec![]));
        let days: Vec<_> = christmas().rates().map(|rate| rate.day.day()).collect();
        assert_eq!(days, [25, 26, 27, 28]);
    }

    #[test]
    fn another_days_rate_is_not_an_answer() {
        assert_eq!(
            read_superfinanciera(NEAREST, date!(2027 - 01 - 15)),
            Ok(None)
        );
    }

    #[test]
    fn believes_nothing_unexpected() {
        assert_eq!(
            read_superfinanciera(INVALID, date!(2026 - 12 - 27)),
            Err("no success")
        );
        for (from, to) in [
            ("COP", "USD"),
            ("3386.6", "3,386.60"),
            ("3386.6", "0"),
            ("\"valor\"", "\"value\""),
            ("2026-12-28T", "2026-12-24T"),
            // The day before Christmas's rate, gone.
            ("2026-12-24T", "2026-12-23T"),
            ("T00:00:00.000", ""),
            ("[", "<html>"),
        ] {
            assert!(ROWS.contains(from), "{from}");
            assert!(
                read_datos_abiertos(&ROWS.replace(from, to)).is_err(),
                "{from}"
            );
        }
        for (from, to) in [
            ("COP", "USD"),
            ("<value>3386.6", "<value>3.3866E3"),
            ("<value>3386.6</value>", ""),
            ("2026-12-28T", "2026-12-24T"),
            ("</soap:Envelope>", ""),
        ] {
            assert!(IN_FORCE.contains(from), "{from}");
            let answer = read_superfinanciera(&IN_FORCE.replace(from, to), date!(2026 - 12 - 27));
            assert!(answer.is_err(), "{from}");
        }
    }
}
