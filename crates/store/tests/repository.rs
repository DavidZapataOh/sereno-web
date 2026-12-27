//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use common::{Currency, UserId};
use ledger::{
    AccountSubtype, ArlRiskClass, BusinessKind, ContractStatus, ContractTerm, DateRange,
    WithholdingProfile,
};
use store::{
    NewAccount, NewBusiness, NewContract, Store, StoreError,
    testing::{database, pool_as},
};
use time::{Date, macros::date};
use uuid::Uuid;

fn term(start: Date, end: Date, monthly_value_minor: i64) -> ContractTerm {
    ContractTerm {
        valid_during: DateRange::new(start, Some(end)).expect("start before end"),
        currency: Currency::COP,
        monthly_value_minor,
        total_value_minor: None,
        withholding_profile: WithholdingProfile::Art383,
        arl_risk_class: ArlRiskClass::I,
    }
}

#[tokio::test]
async fn what_is_saved_is_what_is_read() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_api", 2).await);
    let user = UserId::new(Uuid::now_v7());

    let mut work = store.unit_of_work(user).await.expect("begin");
    work.create_person().await.expect("person");
    let business = work
        .create_business(NewBusiness {
            kind: BusinessKind::OpsContracting,
            ciiu: Some("7490".into()),
            issues_e_invoices: true,
        })
        .await
        .expect("business");
    let card = work
        .open_account(NewAccount {
            subtype: AccountSubtype::CreditCard,
            currency: Currency::COP,
            business_id: Some(business.id),
            institution: Some("bancolombia".into()),
            opened_on: date!(2026 - 01 - 01),
        })
        .await
        .expect("account");
    let contract = work
        .create_contract(NewContract {
            business_id: business.id,
            start_on: date!(2026 - 01 - 15),
            end_on: date!(2026 - 12 - 15),
        })
        .await
        .expect("contract");
    assert_eq!(contract.status, ContractStatus::Active);
    work.commit().await.expect("commit");

    let mut work = store.unit_of_work(user).await.expect("begin");
    assert_eq!(work.businesses().await.expect("read"), [business]);
    assert_eq!(work.accounts().await.expect("read"), [card]);
    assert_eq!(work.contracts().await.expect("read"), [contract]);

    let mut stranger = store
        .unit_of_work(UserId::new(Uuid::now_v7()))
        .await
        .expect("begin");
    assert_eq!(stranger.accounts().await.expect("read"), []);
}

#[tokio::test]
async fn an_amendment_ends_the_term_in_force_and_keeps_it() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_api", 1).await);
    let mut work = store
        .unit_of_work(UserId::new(Uuid::now_v7()))
        .await
        .expect("begin");
    work.create_person().await.expect("person");
    let business = work
        .create_business(NewBusiness {
            kind: BusinessKind::OpsContracting,
            ciiu: None,
            issues_e_invoices: false,
        })
        .await
        .expect("business");
    let contract = work
        .create_contract(NewContract {
            business_id: business.id,
            start_on: date!(2026 - 01 - 15),
            end_on: date!(2026 - 12 - 15),
        })
        .await
        .expect("contract");

    let (start, amended, end) = (
        date!(2026 - 01 - 15),
        date!(2026 - 07 - 01),
        date!(2026 - 12 - 15),
    );
    for new in [
        term(start, end, 450_000_000),
        term(amended, end, 500_000_000),
    ] {
        work.set_contract_term(contract.id, new)
            .await
            .expect("set the term");
    }
    assert_eq!(
        work.contract_terms(contract.id).await.expect("read"),
        [
            term(start, amended, 450_000_000),
            term(amended, end, 500_000_000)
        ]
    );
    work.commit().await.expect("commit");
}

#[tokio::test]
async fn a_rejection_names_the_rule_and_never_the_data() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_api", 1).await);
    let user = UserId::new(Uuid::now_v7());
    let mut work = store.unit_of_work(user).await.expect("begin");

    let error = work
        .create_business(NewBusiness {
            kind: BusinessKind::Retail,
            ciiu: None,
            issues_e_invoices: false,
        })
        .await
        .expect_err("nobody created the person");
    assert!(
        matches!(&error, StoreError::Rejected { sqlstate, constraint: Some(constraint) }
            if sqlstate == "23503" && constraint == "business_user_id_fkey"),
        "{error:?}"
    );
    assert!(!format!("{error:?} {error}").contains(&user.to_string()));
}
