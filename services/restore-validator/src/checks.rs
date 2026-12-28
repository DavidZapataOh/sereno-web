//! What the validator proves about a restored copy, signed in as `restore_validator`,
//! which may read only the recovery marker, the migration history and the ledgers.

use common::UserId;
use jiff::Timestamp;
use sqlx::{PgPool, types::Uuid};
use store::{Store, StoreError};

/// How many broken ledgers a failure names: its message has little room.
const NAMED: usize = 3;

/// The result of one [`RestoreCheck`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckOutcome {
    pub name: &'static str,
    pub passed: bool,
    pub detail: String,
}

/// One property a restored copy must have.
pub trait RestoreCheck {
    fn name(&self) -> &'static str;
    fn run(&self, db: &PgPool) -> impl Future<Output = CheckOutcome> + Send;
}

/// Every check the validator runs: a closed set, so the checks need no boxing.
#[derive(Clone, Copy, Debug)]
pub enum Check {
    SchemaVersion(SchemaVersionCheck),
    Ledgers(LedgersCheck),
}

impl Check {
    pub const ALL: [Self; 2] = [
        Self::SchemaVersion(SchemaVersionCheck),
        Self::Ledgers(LedgersCheck),
    ];
}

impl RestoreCheck for Check {
    fn name(&self) -> &'static str {
        match self {
            Self::SchemaVersion(check) => check.name(),
            Self::Ledgers(check) => check.name(),
        }
    }

    async fn run(&self, db: &PgPool) -> CheckOutcome {
        match self {
            Self::SchemaVersion(check) => check.run(db).await,
            Self::Ledgers(check) => check.run(db).await,
        }
    }
}

/// The restored copy has applied every migration this release knows, and no other.
#[derive(Clone, Copy, Debug)]
pub struct SchemaVersionCheck;

impl RestoreCheck for SchemaVersionCheck {
    fn name(&self) -> &'static str {
        "schema_version"
    }

    async fn run(&self, db: &PgPool) -> CheckOutcome {
        let expected = store::MIGRATOR.iter().map(|m| m.version).max();
        let applied: Result<Option<i64>, _> =
            sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
                .fetch_one(db)
                .await;
        let (passed, detail) = match applied {
            Ok(applied) if applied == expected => (true, format!("at migration {}", show(applied))),
            Ok(applied) => (
                false,
                format!(
                    "at migration {}, expected {}",
                    show(applied),
                    show(expected)
                ),
            ),
            Err(error) => (false, format!("cannot read the migration history: {error}")),
        };
        CheckOutcome {
            name: self.name(),
            passed,
            detail,
        }
    }
}

/// Everybody's ledger is whole: each transaction is what was posted, and none is
/// missing up to the last.
#[derive(Clone, Copy, Debug)]
pub struct LedgersCheck;

impl RestoreCheck for LedgersCheck {
    fn name(&self) -> &'static str {
        "ledgers"
    }

    async fn run(&self, db: &PgPool) -> CheckOutcome {
        let (passed, detail) = match broken_ledgers(db).await {
            Ok((people, broken)) if broken.is_empty() => (true, format!("{people} whole")),
            Ok((people, broken)) => (
                false,
                format!(
                    "{} of {people} broken: {}",
                    broken.len(),
                    broken[..broken.len().min(NAMED)].join(", ")
                ),
            ),
            Err(error) => (false, format!("cannot read the ledgers: {error}")),
        };
        CheckOutcome {
            name: self.name(),
            passed,
            detail,
        }
    }
}

/// How many people there are, and whose ledger is broken and where.
async fn broken_ledgers(db: &PgPool) -> Result<(usize, Vec<String>), StoreError> {
    let mut tx = db.begin().await?;
    // The policy for each person's own rows reads it, even here.
    sqlx::query("SELECT set_config('app.user_id', $1, true)")
        .bind(Uuid::nil().to_string())
        .execute(&mut *tx)
        .await?;
    let people: Vec<Uuid> = sqlx::query_scalar("SELECT user_id FROM person ORDER BY user_id")
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;

    let store = Store::new(db.clone());
    let mut broken = Vec::new();
    for &person in &people {
        let mut work = store.unit_of_work(UserId::new(person)).await?;
        if let Some(sequence) = work.broken_link().await? {
            broken.push(format!("{person} at {sequence}"));
        }
    }
    Ok((people.len(), broken))
}

fn show(version: Option<i64>) -> String {
    version.map_or_else(|| "none".to_owned(), |v| v.to_string())
}

/// The latest `written_at` of the recovery marker; `None` when it was never written.
///
/// # Errors
///
/// Returns the database error when the marker cannot be read.
pub async fn last_marker(db: &PgPool) -> Result<Option<Timestamp>, sqlx::Error> {
    // Microseconds since the epoch: timestamptz's precision, without a date-time crate in sqlx.
    let micros: Option<i64> = sqlx::query_scalar(
        "SELECT (extract(epoch FROM max(written_at)) * 1000000)::bigint FROM recovery_marker",
    )
    .fetch_one(db)
    .await?;
    micros
        .map(|micros| {
            Timestamp::from_microsecond(micros).map_err(|error| sqlx::Error::Decode(error.into()))
        })
        .transpose()
}
