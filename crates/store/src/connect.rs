//! Where a service connects: a URL locally and in tests; on AWS, the RDS
//! instance from the host's environment contract, signed in with short-lived
//! IAM tokens over TLS verified against Amazon RDS's certificate authorities.
//!
//! The contract is `DATABASE_HOST`, `DATABASE_PORT`, `DATABASE_NAME` and
//! `DATABASE_USER`, nothing else: libpq's `PG*` variables (`PGPASSWORD`,
//! `PGOPTIONS`, `PGSSLCERT`, ...) must never be set for a service, because
//! sqlx reads them as defaults for whatever these options leave unset.

use std::{error::Error as StdError, sync::Arc, time::Duration};

use aws_sdk_rds::auth_token::{AuthTokenGenerator, Config};
use sqlx::{
    ConnectOptions as _, PgPool,
    postgres::{PgConnectOptions, PgPoolOptions, PgSslMode},
};
use tokio::time::{sleep, timeout};

/// Amazon RDS root CAs (RSA2048, RSA4096, ECC384) of the launch region
/// (us-east-1) and the recovery region (us-east-2). sqlx adds them to the
/// Mozilla roots it always trusts (webpki-roots); it cannot be limited to
/// them. RDS certificates chain only to these private CAs, which is what
/// verification matches in practice, but a public CA that wrongly issued a
/// certificate for the instance's name would be accepted too. From
/// <https://truststore.pki.rds.amazonaws.com/us-east-1/us-east-1-bundle.pem>
/// and <https://truststore.pki.rds.amazonaws.com/us-east-2/us-east-2-bundle.pem>,
/// fetched 2026-11-18.
const RDS_CA: &[u8] = include_bytes!("../rds-ca.pem");

/// IAM tokens are valid for 15 minutes; renewing at 10 leaves 5 for retries.
/// <https://docs.aws.amazon.com/AmazonRDS/latest/UserGuide/UsingWithRDS.IAMDBAuth.html>
const RENEW_INTERVAL: Duration = Duration::from_mins(10);
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_mins(1);
/// Bounds one signing, so a hung credentials provider cannot stop renewal.
const SIGN_TIMEOUT: Duration = Duration::from_secs(10);

/// The variables a service reads, in the order it reads them.
const URL_VAR: &str = "DATABASE_URL";
const HOST_VAR: &str = "DATABASE_HOST";
const PORT_VAR: &str = "DATABASE_PORT";
const NAME_VAR: &str = "DATABASE_NAME";
const USER_VAR: &str = "DATABASE_USER";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("environment variable {0} is not set")]
    Missing(&'static str),
    #[error("environment variable DATABASE_PORT is not a port number")]
    InvalidPort,
    #[error("environment variable DATABASE_URL is not a Postgres URL")]
    InvalidUrl(#[source] sqlx::Error),
}

/// An RDS instance and the IAM database user to sign in as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rds {
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
}

impl Rds {
    /// Options without a password: the IAM token is set, and renewed, by
    /// [`pool_from_env`]. `verify-full` checks the certificate chain against
    /// the Mozilla roots plus the RDS CAs (see [`RDS_CA`]) and the
    /// certificate's name against `host`.
    #[must_use]
    pub fn connect_options(&self) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .host(&self.host)
            .port(self.port)
            .database(&self.database)
            .username(&self.user)
            .ssl_mode(PgSslMode::VerifyFull)
            .ssl_root_cert_from_pem(RDS_CA.to_vec())
            .disable_statement_logging()
    }

    /// [`Self::connect_options`] signed in with an IAM token, valid for the
    /// next 15 minutes, for connections opened at once.
    ///
    /// # Errors
    ///
    /// Returns an error when no token can be signed within 10 s.
    pub async fn signed_connect_options(&self) -> Result<PgConnectOptions, ConnectError> {
        let token = timeout(SIGN_TIMEOUT, async { Signer::new(self).await.sign().await })
            .await
            .unwrap_or_else(|_| Err("signing timed out".into()))
            .map_err(ConnectError::Sign)?;
        Ok(self.connect_options().password(&token))
    }
}

/// Why [`connect_options_from_env`] could not produce options.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("cannot sign an RDS IAM token: {0}")]
    Sign(BoxError),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Url(String),
    Rds(Rds),
}

impl Target {
    /// `DATABASE_URL` when set (local stack, tests); otherwise the host's
    /// contract, `DATABASE_HOST`, `DATABASE_PORT`, `DATABASE_NAME` and
    /// `DATABASE_USER`.
    ///
    /// # Errors
    ///
    /// Names the first missing variable, or rejects a port that is not a number.
    pub fn from_lookup(var: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        if let Some(url) = var(URL_VAR) {
            return Ok(Self::Url(url));
        }
        let required = |name: &'static str| var(name).ok_or(ConfigError::Missing(name));
        Ok(Self::Rds(Rds {
            host: required(HOST_VAR)?,
            port: required(PORT_VAR)?
                .parse()
                .map_err(|_| ConfigError::InvalidPort)?,
            database: required(NAME_VAR)?,
            user: required(USER_VAR)?,
        }))
    }
}

/// A pool for the database the environment names, which connects on first
/// use, so a service starts (and answers `/healthz`) while the database is
/// unreachable. On RDS it signs an IAM token now and every 10 minutes in a
/// background task, retrying from 5 s up to every minute on failure; until
/// a token is signed, connections fail. Call it inside a Tokio runtime.
///
/// # Errors
///
/// Returns an error when the environment names no database or names it badly.
pub fn pool_from_env(options: PgPoolOptions) -> Result<PgPool, ConfigError> {
    match Target::from_lookup(|name| std::env::var(name).ok())? {
        Target::Url(url) => Ok(options
            .connect_lazy_with(crate::connect_options(&url).map_err(ConfigError::InvalidUrl)?)),
        Target::Rds(rds) => {
            let base = rds.connect_options();
            let pool = options.connect_lazy_with(base.clone());
            tokio::spawn(keep_token_fresh(pool.clone(), base, rds));
            Ok(pool)
        }
    }
}

/// Connect options for the database the environment names, signed in for
/// the next 15 minutes: on RDS, it waits for one IAM token. For one-shot
/// commands such as `api migrate`, which open their connections at once;
/// a service keeps a pool from [`pool_from_env`] instead.
///
/// # Errors
///
/// Returns an error when the environment names no database or names it
/// badly, or when no token can be signed within 10 s.
pub async fn connect_options_from_env() -> Result<PgConnectOptions, ConnectError> {
    match Target::from_lookup(|name| std::env::var(name).ok())? {
        Target::Url(url) => Ok(crate::connect_options(&url).map_err(ConfigError::InvalidUrl)?),
        Target::Rds(rds) => rds.signed_connect_options().await,
    }
}

type BoxError = Box<dyn StdError + Send + Sync>;

/// Signs IAM tokens for one database user.
struct Signer {
    sdk: aws_config::SdkConfig,
    generator: AuthTokenGenerator,
}

impl Signer {
    async fn new(rds: &Rds) -> Self {
        // The instance role's credentials and the region come from instance metadata.
        let sdk = aws_config::load_from_env().await;
        let generator = AuthTokenGenerator::new(
            Config::builder()
                .hostname(&rds.host)
                .port(u64::from(rds.port))
                .username(&rds.user)
                .build()
                .expect("hostname, port and username are set"),
        );
        Self { sdk, generator }
    }

    async fn sign(&self) -> Result<String, BoxError> {
        // Without a region the generator would sign for us-east-1.
        if self.sdk.region().is_none() {
            return Err("no AWS region is configured".into());
        }
        Ok(self
            .generator
            .auth_token(&self.sdk)
            .await?
            .as_str()
            .to_owned())
    }
}

async fn keep_token_fresh(pool: PgPool, base: PgConnectOptions, rds: Rds) {
    let signer = Arc::new(Signer::new(&rds).await);
    renew(&pool, &base, || {
        let signer = Arc::clone(&signer);
        async move { signer.sign().await }
    })
    .await;
}

/// The schedule of [`keep_token_fresh`], apart from AWS: every signed token
/// becomes the password of the pool's next connections, until the pool is
/// closed. Open connections stay open; a token is checked only when a
/// connection is made.
async fn renew<F, T>(pool: &PgPool, base: &PgConnectOptions, mut token: T)
where
    T: FnMut() -> F,
    F: Future<Output = Result<String, BoxError>>,
{
    let mut retry = FIRST_RETRY;
    while !pool.is_closed() {
        let signed = timeout(SIGN_TIMEOUT, token())
            .await
            .unwrap_or_else(|_| Err("signing timed out".into()));
        let wait = match signed {
            Ok(token) => {
                pool.set_connect_options(base.clone().password(&token));
                retry = FIRST_RETRY;
                RENEW_INTERVAL
            }
            Err(error) => {
                tracing::warn!(%error, "cannot sign an RDS IAM token; new connections use the previous one");
                let wait = retry;
                retry = (retry * 2).min(MAX_RETRY);
                wait
            }
        };
        sleep(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn renews_every_ten_minutes_and_backs_off_after_a_failure() {
        let pool = PgPoolOptions::new().connect_lazy_with(
            crate::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
        );
        let base = (*pool.connect_options()).clone();
        let start = tokio::time::Instant::now();
        let calls = Mutex::new(Vec::new());
        let schedule = renew(&pool, &base, || {
            let attempt = {
                let mut calls = calls.lock().expect("unpoisoned");
                calls.push(start.elapsed().as_secs());
                calls.len()
            };
            async move {
                match attempt {
                    // A hung signing is cut off by the timeout.
                    1 => std::future::pending().await,
                    2 | 3 | 5 => Err("throttled".into()),
                    _ => Ok("token".to_owned()),
                }
            }
        });
        let _ = timeout(Duration::from_mins(25), schedule).await;

        assert_eq!(
            *calls.lock().expect("unpoisoned"),
            // 10 s timeout, then 5, 10 and 20 s until a token, 10 min, a
            // failure retried after 5 s (the backoff starts over), 10 min.
            [0, 15, 25, 45, 645, 650, 1250]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn stops_once_the_pool_is_closed() {
        let pool = PgPoolOptions::new().connect_lazy_with(
            crate::connect_options("postgres://sereno@127.0.0.1:1/sereno").expect("valid url"),
        );
        let base = (*pool.connect_options()).clone();
        let mut signed = 0;
        let schedule = renew(&pool, &base, || {
            signed += 1;
            async { Ok("token".to_owned()) }
        });
        let stop = async {
            sleep(Duration::from_mins(15)).await;
            pool.close().await;
        };
        let ((), ()) = tokio::join!(
            async {
                timeout(Duration::from_hours(1), schedule)
                    .await
                    .expect("renewal ends with the pool");
            },
            stop
        );
        // At 0 and 10 minutes; the pool closes at 15.
        assert_eq!(signed, 2);
    }

    #[tokio::test]
    async fn a_renewed_token_signs_in_the_next_connections() {
        let (_container, migrated) = crate::testing::database(1).await;
        let base = (*migrated.connect_options()).clone().password("expired");
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(5))
            .connect_lazy_with(base.clone());
        let select = || sqlx::query("SELECT 1").execute(&pool);
        assert!(select().await.is_err(), "the stale password signs in");

        let renewal = renew(&pool, &base, || async { Ok("sereno".to_owned()) });
        tokio::select! {
            () = renewal => unreachable!("renewal runs while the pool is open"),
            result = async {
                // The first token is set before the first sleep.
                tokio::task::yield_now().await;
                select().await
            } => {
                result.expect("the renewed token signs in");
            }
        }
    }
}
