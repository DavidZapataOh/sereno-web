//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use common::{Currency, UserId};
use ledger::{
    AccountSubtype, ArlRiskClass, BusinessKind, ContractStatus, ContractTerm, WithholdingProfile,
};
use store::{
    NewAccount, NewBusiness, NewContract, Store, StoreError,
    testing::{database, pool_as},
};
use time::{Date, macros::date};
use uuid::Uuid;

fn term(valid_from: Date, monthly_value_minor: i64) -> ContractTerm {
    ContractTerm {
        valid_from,
        currency: Currency::COP,
        monthly_value_minor: Some(monthly_value_minor),
        total_value_minor: None,
        withholding_profile: WithholdingProfile::Art383,
        arl_risk_class: Some(ArlRiskClass::I),
    }
}

#[tokio::test]
async fn what_is_saved_is_what_is_read() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_api", 2).await);
    let user = UserId::new(Uuid::now_v7());

    let mut work = store.unit_of_work(user).await.expect("begin");
    work.create_person(b"sealed").await.expect("person");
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
            end_on: Some(date!(2026 - 12 - 15)),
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
async fn an_amendment_is_a_new_term_and_the_same_day_corrects_one() {
    let (_container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_api", 1).await);
    let mut work = store
        .unit_of_work(UserId::new(Uuid::now_v7()))
        .await
        .expect("begin");
    work.create_person(b"sealed").await.expect("person");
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
            end_on: None,
        })
        .await
        .expect("contract");

    let (start, amended) = (date!(2026 - 01 - 15), date!(2026 - 07 - 01));
    for new in [
        term(start, 45_000_000_000),
        term(amended, 500_000_000),
        term(start, 450_000_000),
    ] {
        work.set_contract_term(contract.id, new)
            .await
            .expect("set the term");
    }
    let by_deliverable = ContractTerm {
        monthly_value_minor: None,
        withholding_profile: WithholdingProfile::None,
        arl_risk_class: None,
        ..term(date!(2026 - 10 - 01), 0)
    };
    work.set_contract_term(contract.id, by_deliverable.clone())
        .await
        .expect("set the term");
    assert_eq!(
        work.contract_terms(contract.id).await.expect("read"),
        [
            term(start, 450_000_000),
            term(amended, 500_000_000),
            by_deliverable
        ]
    );
    work.commit().await.expect("commit");
}

#[tokio::test]
async fn a_rejection_names_the_rule_it_broke() {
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
}
