//! Reads and writes one user's rows, inside a transaction that can see no
//! one else's.

use common::{Currency, MoneyError, UserId};
use ledger::{
    Account, AccountId, AccountSubtype, Business, BusinessId, BusinessKind, Contract, ContractId,
    ContractStatus, ContractTerm, LedgerError, RateValue,
};
use sqlx::{PgPool, Postgres, Transaction, query, query_scalar};
use std::error::Error as StdError;
use time::Date;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The database refused the statement. Its own message and detail quote
    /// the row, so only the rule it broke is kept.
    #[error("the database rejected the statement: {sqlstate} {}", constraint.as_deref().unwrap_or_default())]
    Rejected {
        sqlstate: String,
        constraint: Option<String>,
    },
    #[error("database error: {0}")]
    Database(sqlx::Error),
    #[error("two official rates for {day}: {saved} and {given}")]
    RateConflict {
        day: Date,
        saved: RateValue,
        given: RateValue,
    },
    /// Its official rate is not known yet, so nothing from that day on can be
    /// valued. Another day's never stands in for it.
    #[error("there is no official rate for {day}")]
    RateMissing { day: Date },
    /// A reading without facts, which would undo what others found in its
    /// source, or of a source without an id.
    #[error("nothing was read from a known source")]
    NothingRead,
    #[error("the two transactions are not a transfer")]
    NotATransfer,
    #[error("the transaction is half of a transfer and cannot be reversed alone")]
    HalfATransfer,
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Money(#[from] MoneyError),
    #[error("a stored value is not one this version knows: {0}")]
    Decode(Box<dyn StdError + Send + Sync>),
}

impl From<sqlx::Error> for StoreError {
    fn from(error: sqlx::Error) -> Self {
        match error.as_database_error() {
            Some(rejected) => Self::Rejected {
                sqlstate: rejected.code().unwrap_or_default().into_owned(),
                constraint: rejected.constraint().map(str::to_owned),
            },
            None => Self::Database(error),
        }
    }
}

pub(crate) fn decode(error: impl StdError + Send + Sync + 'static) -> StoreError {
    StoreError::Decode(Box::new(error))
}

pub struct NewBusiness {
    pub kind: BusinessKind,
    pub ciiu: Option<String>,
    pub issues_e_invoices: bool,
}

pub struct NewAccount {
    pub subtype: AccountSubtype,
    pub currency: Currency,
    pub business_id: Option<BusinessId>,
    pub institution: Option<String>,
    pub opened_on: Date,
}

pub struct NewContract {
    pub business_id: BusinessId,
    pub start_on: Date,
    pub end_on: Option<Date>,
}

/// Opens [`UnitOfWork`]s on a pool signed in as a service's database user.
#[derive(Clone)]
pub struct Store {
    pub(crate) pool: PgPool,
}

impl Store {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Starts a transaction that sees and writes only `user`'s rows.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be reached.
    pub async fn unit_of_work(&self, user: UserId) -> Result<UnitOfWork, StoreError> {
        let mut tx = self.pool.begin().await?;
        query!(
            "SELECT set_config('app.user_id', $1, true)",
            user.to_string()
        )
        .fetch_one(&mut *tx)
        .await?;
        Ok(UnitOfWork { tx, user })
    }
}

/// One user's changes, saved together by [`UnitOfWork::commit`] or, when
/// dropped, not at all.
///
/// Every method returns [`StoreError::Rejected`] when a rule of the schema is
/// broken; the transaction is then unusable, as in any Postgres session.
pub struct UnitOfWork {
    pub(crate) tx: Transaction<'static, Postgres>,
    pub(crate) user: UserId,
}

#[allow(clippy::missing_errors_doc)] // The same for all: see `UnitOfWork`.
impl UnitOfWork {
    pub async fn commit(self) -> Result<(), StoreError> {
        Ok(self.tx.commit().await?)
    }

    /// Saves a new person, with the key of their fingerprints already sealed.
    pub async fn create_person(&mut self, sealed_key: &[u8]) -> Result<(), StoreError> {
        query!(
            "INSERT INTO person (user_id) VALUES ($1)",
            self.user.as_uuid()
        )
        .execute(&mut *self.tx)
        .await?;
        query!(
            "INSERT INTO person_key (user_id, sealed) VALUES ($1, $2)",
            self.user.as_uuid(),
            sealed_key,
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The key of the person's fingerprints, as it was sealed. `None` is
    /// somebody who does not exist.
    pub async fn sealed_key(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        let row = query!(
            "SELECT sealed FROM person_key WHERE user_id = $1",
            self.user.as_uuid()
        );
        let row = row.fetch_optional(&mut *self.tx).await?;
        Ok(row.map(|row| row.sealed))
    }

    pub async fn create_business(&mut self, new: NewBusiness) -> Result<Business, StoreError> {
        let id = BusinessId::generate();
        query!(
            "INSERT INTO business (user_id, id, kind, ciiu, issues_e_invoices) VALUES ($1, $2, $3, $4, $5)",
            self.user.as_uuid(),
            id.as_uuid(),
            new.kind.as_str(),
            new.ciiu,
            new.issues_e_invoices,
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(Business {
            id,
            kind: new.kind,
            ciiu: new.ciiu,
            issues_e_invoices: new.issues_e_invoices,
            archived_on: None,
        })
    }

    /// The user's businesses, oldest first.
    pub async fn businesses(&mut self) -> Result<Vec<Business>, StoreError> {
        query!(
            "SELECT id, kind, ciiu, issues_e_invoices, archived_on \
             FROM business WHERE user_id = $1 ORDER BY id",
            self.user.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            Ok(Business {
                id: BusinessId::from_uuid(row.id),
                kind: row.kind.parse().map_err(decode)?,
                ciiu: row.ciiu,
                issues_e_invoices: row.issues_e_invoices,
                archived_on: row.archived_on,
            })
        })
        .collect()
    }

    pub async fn open_account(&mut self, new: NewAccount) -> Result<Account, StoreError> {
        let id = AccountId::generate();
        query!(
            "INSERT INTO account (user_id, id, subtype, currency, business_id, institution_code, opened_on) \
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            self.user.as_uuid(),
            id.as_uuid(),
            new.subtype.as_str(),
            new.currency.to_string(),
            new.business_id.as_ref().map(BusinessId::as_uuid),
            new.institution,
            new.opened_on,
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(Account {
            id,
            subtype: new.subtype,
            currency: new.currency,
            business_id: new.business_id,
            institution: new.institution,
            opened_on: new.opened_on,
            closed_on: None,
        })
    }

    /// The user's accounts, oldest first, closed ones included.
    pub async fn accounts(&mut self) -> Result<Vec<Account>, StoreError> {
        query!(
            "SELECT id, subtype, currency, business_id, institution_code, opened_on, closed_on \
             FROM account WHERE user_id = $1 ORDER BY id",
            self.user.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            Ok(Account {
                id: AccountId::from_uuid(row.id),
                subtype: row.subtype.parse().map_err(decode)?,
                currency: row.currency.parse().map_err(decode)?,
                business_id: row.business_id.map(BusinessId::from_uuid),
                institution: row.institution_code,
                opened_on: row.opened_on,
                closed_on: row.closed_on,
            })
        })
        .collect()
    }

    pub async fn create_contract(&mut self, new: NewContract) -> Result<Contract, StoreError> {
        let id = ContractId::generate();
        let status = query_scalar!(
            "INSERT INTO contract (user_id, id, business_id, start_on, end_on) \
             VALUES ($1, $2, $3, $4, $5) RETURNING status",
            self.user.as_uuid(),
            id.as_uuid(),
            new.business_id.as_uuid(),
            new.start_on,
            new.end_on,
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(Contract {
            id,
            business_id: new.business_id,
            start_on: new.start_on,
            end_on: new.end_on,
            status: status.parse::<ContractStatus>().map_err(decode)?,
        })
    }

    /// The user's contracts, oldest first.
    pub async fn contracts(&mut self) -> Result<Vec<Contract>, StoreError> {
        query!(
            "SELECT id, business_id, start_on, end_on, status \
             FROM contract WHERE user_id = $1 ORDER BY id",
            self.user.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            Ok(Contract {
                id: ContractId::from_uuid(row.id),
                business_id: BusinessId::from_uuid(row.business_id),
                start_on: row.start_on,
                end_on: row.end_on,
                status: row.status.parse().map_err(decode)?,
            })
        })
        .collect()
    }

    /// Puts `term` in force from its first day until the contract's next term.
    /// A term that starts the day another did corrects it.
    pub async fn set_contract_term(
        &mut self,
        contract: ContractId,
        term: ContractTerm,
    ) -> Result<(), StoreError> {
        query!(
            "INSERT INTO contract_term (user_id, contract_id, valid_from, currency, \
             monthly_value_minor, total_value_minor, withholding_profile, arl_risk_class) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT (user_id, contract_id, valid_from) DO UPDATE SET \
             currency = EXCLUDED.currency, \
             monthly_value_minor = EXCLUDED.monthly_value_minor, \
             total_value_minor = EXCLUDED.total_value_minor, \
             withholding_profile = EXCLUDED.withholding_profile, \
             arl_risk_class = EXCLUDED.arl_risk_class",
            self.user.as_uuid(),
            contract.as_uuid(),
            term.valid_from,
            term.currency.to_string(),
            term.monthly_value_minor,
            term.total_value_minor,
            term.withholding_profile.as_str(),
            term.arl_risk_class.map(|class| class as i16),
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The contract's terms, in the order they apply.
    pub async fn contract_terms(
        &mut self,
        contract: ContractId,
    ) -> Result<Vec<ContractTerm>, StoreError> {
        query!(
            "SELECT valid_from, currency, monthly_value_minor, total_value_minor, \
             withholding_profile, arl_risk_class \
             FROM contract_term WHERE user_id = $1 AND contract_id = $2 ORDER BY valid_from",
            self.user.as_uuid(),
            contract.as_uuid(),
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|row| {
            Ok(ContractTerm {
                valid_from: row.valid_from,
                currency: row.currency.parse().map_err(decode)?,
                monthly_value_minor: row.monthly_value_minor,
                total_value_minor: row.total_value_minor,
                withholding_profile: row.withholding_profile.parse().map_err(decode)?,
                arl_risk_class: row
                    .arl_risk_class
                    .map(TryInto::try_into)
                    .transpose()
                    .map_err(decode)?,
            })
        })
        .collect()
    }
}
