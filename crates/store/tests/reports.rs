//! What a person is told about their money. Postgres runs in a container
//! (`store::testing`): needs a Docker daemon.

use common::{
    Currency::{self, COP, USD},
    Money, UserId,
};
use ledger::{
    Account, AccountSubtype, BusinessId, BusinessKind, Crossing, LineKind, Posting, Rate,
    RateSource, TransactionDraft, TransactionId, TransactionKind,
};
use store::{
    NewAccount, NewBusiness, Posted, RateResponse, Store, StoreError, UnitOfWork,
    testing::{Container, database, pool_as},
};
use time::{Date, OffsetDateTime, macros::date};
use uuid::Uuid;

const FEBRUARY: Date = date!(2026 - 02 - 10);
const MARCH: Date = date!(2026 - 03 - 10);
const LATER: Date = date!(2026 - 03 - 12);
const END: Date = date!(2026 - 03 - 31);
const ALL: i64 = i64::MAX;

/// Ana, who has a shop with its own account.
struct Ana {
    work: UnitOfWork,
    shop: BusinessId,
    till: Account,
    bank: Account,
    card: Account,
    wallet: Account,
    income: Account,
    expense: Account,
    dollar_income: Account,
    unclassified: Account,
}

async fn start() -> (Container, Store) {
    let (container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_worker", 2).await);
    let rates = [(FEBRUARY, "4100"), (MARCH, "4000"), (LATER, "3900")].map(|(day, value)| Rate {
        base: USD,
        quote: COP,
        day,
        value: value.parse().expect("a rate"),
    });
    let response = RateResponse {
        source: RateSource::Superfinanciera,
        url: "https://example.com".to_owned(),
        body: String::new(),
        fetched_at: OffsetDateTime::now_utc(),
    };
    store
        .record_official_rates(&rates, &response)
        .await
        .expect("rates");
    (container, store)
}

fn pesos(amount: i64) -> Money {
    Money::new(amount, COP)
}

impl Ana {
    async fn open(store: &Store) -> Self {
        let mut work = store
            .unit_of_work(UserId::new(Uuid::now_v7()))
            .await
            .expect("begin");
        work.create_person().await.expect("person");
        let business = NewBusiness {
            kind: BusinessKind::Retail,
            ciiu: None,
            issues_e_invoices: false,
        };
        let shop = work.create_business(business).await.expect("business").id;
        let mut accounts = Vec::new();
        for (subtype, currency, business_id) in [
            (AccountSubtype::BankDeposit, COP, Some(shop)),
            (AccountSubtype::BankDeposit, COP, None),
            (AccountSubtype::CreditCard, COP, None),
            (AccountSubtype::UsdWallet, USD, None),
            (AccountSubtype::IncomeCategory, COP, None),
            (AccountSubtype::ExpenseCategory, COP, None),
            (AccountSubtype::IncomeCategory, USD, None),
            (AccountSubtype::Unclassified, COP, None),
        ] {
            accounts.push(open(&mut work, subtype, currency, business_id).await);
        }
        let accounts: [Account; 8] = accounts.try_into().expect("eight");
        let [
            till,
            bank,
            card,
            wallet,
            income,
            expense,
            dollar_income,
            unclassified,
        ] = accounts;
        Self {
            work,
            shop,
            till,
            bank,
            card,
            wallet,
            income,
            expense,
            dollar_income,
            unclassified,
        }
    }

    async fn post(&mut self, day: Date, kind: TransactionKind, postings: Vec<Posting>) -> Posted {
        let draft = TransactionDraft {
            id: TransactionId::generate(),
            kind,
            value_date: day,
            sealed: None,
            postings,
        };
        self.work
            .post(draft.balance().expect("balances"))
            .await
            .expect("post")
    }

    /// `amount` into `account`, or out of it when negative, because of `other`.
    async fn moved(
        &mut self,
        day: Date,
        account: &Account,
        amount: i64,
        other: &Account,
        about: (Option<BusinessId>, &str),
    ) -> Posted {
        let mut reason = Posting::new(other, -amount);
        reason.business_id = about.0;
        reason.category = Some(about.1.to_owned());
        self.post(
            day,
            TransactionKind::Standard,
            vec![Posting::new(account, amount), reason],
        )
        .await
    }

    async fn march(&mut self, known: i64) -> Vec<(Option<BusinessId>, LineKind, String, i64)> {
        let results = self
            .work
            .results(date!(2026 - 03 - 01), END, known)
            .await
            .expect("results");
        let lines = results.lines.into_iter();
        lines
            .map(|line| {
                (
                    line.business,
                    line.kind,
                    line.category.unwrap_or_default(),
                    line.amount_minor,
                )
            })
            .collect()
    }

    async fn crossings(&mut self) -> Vec<(Option<BusinessId>, Option<BusinessId>, i64)> {
        let found = self
            .work
            .crossings(date!(2026 - 03 - 01), END, ALL)
            .await
            .expect("crossings");
        let each =
            |crossing: Crossing| (crossing.from, crossing.to, crossing.amount.amount_minor());
        found.into_iter().map(each).collect()
    }
}

async fn open(
    work: &mut UnitOfWork,
    subtype: AccountSubtype,
    currency: Currency,
    business_id: Option<BusinessId>,
) -> Account {
    let opened_on = date!(2026 - 01 - 01);
    let new = NewAccount {
        subtype,
        currency,
        business_id,
        institution: None,
        opened_on,
    };
    work.open_account(new).await.expect("open an account")
}

#[tokio::test]
async fn each_business_and_the_person_have_their_own_results() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, card) = (ana.till.clone(), ana.bank.clone(), ana.card.clone());
    let (income, expense) = (ana.income.clone(), ana.expense.clone());
    let shop = Some(ana.shop);
    ana.moved(FEBRUARY, &till, 900, &income, (shop, "sales"))
        .await;
    ana.moved(MARCH, &till, 1_000, &income, (shop, "sales"))
        .await;
    ana.moved(END, &till, 500, &income, (shop, "sales")).await;
    ana.moved(MARCH, &till, -600, &expense, (shop, "stock"))
        .await;
    ana.moved(LATER, &till, 50, &expense, (shop, "stock")).await;
    ana.moved(MARCH, &card, -70, &expense, (None, "food")).await;
    // A dollar of income at 4,000 and another at 3,900.
    let (wallet, dollars) = (ana.wallet.clone(), ana.dollar_income.clone());
    ana.moved(MARCH, &wallet, 100, &dollars, (None, "services"))
        .await;
    ana.moved(LATER, &wallet, 100, &dollars, (None, "services"))
        .await;
    let unclassified = ana.unclassified.clone();
    ana.moved(MARCH, &bank, 30, &unclassified, (None, "x"))
        .await;
    ana.moved(MARCH, &bank, -20, &unclassified, (None, "x"))
        .await;

    let known = ana.work.last_sequence().await.expect("read");
    let expected = [
        (None, LineKind::Income, "services".to_owned(), 790_000),
        (None, LineKind::Expense, "food".to_owned(), 70),
        (None, LineKind::UnclassifiedIn, "x".to_owned(), 30),
        (None, LineKind::UnclassifiedOut, "x".to_owned(), 20),
        (shop, LineKind::Income, "sales".to_owned(), 1_500),
        (shop, LineKind::Expense, "stock".to_owned(), 550),
    ];
    assert_eq!(ana.march(known).await, expected);
    let results = ana.work.results(MARCH, END, known).await.expect("results");
    assert_eq!(results.profit(shop), Ok(pesos(950)));
    assert_eq!(results.profit(None), Ok(pesos(789_930)));

    // A correction changes what is known now, not what was told then.
    let wrong = ana.moved(MARCH, &till, 7, &income, (shop, "sales")).await;
    ana.work
        .reverse(wrong.id, date!(2026 - 05 - 01))
        .await
        .expect("reverse");
    assert_eq!(ana.march(ALL).await, expected);
    assert_eq!(ana.march(wrong.sequence).await[4].3, 1_507);
    assert_eq!(ana.march(known).await, expected);
}

#[tokio::test]
async fn a_transfer_is_in_no_result() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, unclassified) = (ana.till.clone(), ana.bank.clone(), ana.unclassified.clone());
    let left = ana
        .moved(MARCH, &till, -800, &unclassified, (None, "x"))
        .await
        .sequence;
    let arrived = ana
        .moved(LATER, &bank, 800, &unclassified, (None, "x"))
        .await
        .sequence;
    assert_eq!(ana.march(ALL).await.len(), 2);
    assert_eq!(ana.crossings().await, []);
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    assert_eq!(ana.march(ALL).await, []);
    assert_eq!(ana.march(arrived).await.len(), 2, "what was known then");
    let shop = Some(ana.shop);
    assert_eq!(ana.crossings().await, [(shop, None, 800)]);
    ana.work
        .reject_transfer(left, arrived)
        .await
        .expect("reject");
    assert_eq!(ana.crossings().await, []);
    assert_eq!(ana.march(ALL).await.len(), 2);
}

#[tokio::test]
async fn what_one_pays_for_the_other_crosses() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, card) = (ana.till.clone(), ana.bank.clone(), ana.card.clone());
    let (wallet, expense) = (ana.wallet.clone(), ana.expense.clone());
    let shop = Some(ana.shop);
    ana.moved(MARCH, &till, -300, &expense, (None, "food"))
        .await;
    ana.moved(MARCH, &till, -40, &expense, (shop, "stock"))
        .await;
    ana.moved(MARCH, &card, -90, &expense, (shop, "stock"))
        .await;
    ana.moved(MARCH, &bank, -5, &expense, (None, "food")).await;
    ana.moved(FEBRUARY, &till, -1_000, &expense, (None, "food"))
        .await;
    let undone = ana.moved(MARCH, &till, -60, &expense, (None, "food")).await;
    ana.work.reverse(undone.id, LATER).await.expect("reverse");
    let direct = vec![Posting::new(&till, -500), Posting::new(&bank, 500)];
    ana.post(LATER, TransactionKind::InternalTransfer, direct)
        .await;
    // Dollars that the shop receives count at the rate of their day.
    let shop_wallet = open(&mut ana.work, AccountSubtype::UsdWallet, USD, shop).await;
    let dollars = vec![Posting::new(&wallet, -100), Posting::new(&shop_wallet, 100)];
    ana.post(LATER, TransactionKind::InternalTransfer, dollars)
        .await;
    assert_eq!(
        ana.crossings().await,
        [(None, shop, 390_090), (shop, None, 800)]
    );
}

#[tokio::test]
async fn the_position_is_what_they_have_and_owe_that_day() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (bank, card, wallet) = (ana.bank.clone(), ana.card.clone(), ana.wallet.clone());
    let (income, expense, dollars) = (
        ana.income.clone(),
        ana.expense.clone(),
        ana.dollar_income.clone(),
    );
    ana.moved(FEBRUARY, &bank, 1_000_000, &income, (None, "salary"))
        .await;
    ana.moved(MARCH, &wallet, 100, &dollars, (None, "services"))
        .await;
    ana.moved(LATER, &card, -200_000, &expense, (None, "food"))
        .await;
    let envelope = open(&mut ana.work, AccountSubtype::PurposeEnvelope, COP, None).await;
    let unallocated = open(&mut ana.work, AccountSubtype::Unallocated, COP, None).await;
    let aside = vec![
        Posting::new(&envelope, 300_000),
        Posting::new(&unallocated, -300_000),
    ];
    ana.post(MARCH, TransactionKind::Allocation, aside).await;

    let known = ana.work.last_sequence().await.expect("read");
    let position = ana.work.position(LATER, known).await.expect("position");
    assert_eq!(position.money, pesos(1_390_000));
    assert_eq!(position.available(), Ok(pesos(1_090_000)));
    assert_eq!(position.debts, pesos(200_000));
    assert_eq!(position.net_worth(), Ok(pesos(1_190_000)));
    let before = ana.work.position(FEBRUARY, known).await.expect("position");
    assert_eq!(before.net_worth(), Ok(pesos(1_000_000)));
    let first = ana.work.position(LATER, 1).await.expect("position");
    assert_eq!(first.net_worth(), Ok(pesos(1_000_000)));
    let pending = ana.work.position(END, known).await;
    assert!(matches!(pending, Err(StoreError::RateMissing { day: END })));
}

#[tokio::test]
async fn a_day_without_a_rate_is_told_and_others_see_nothing() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (wallet, dollars) = (ana.wallet.clone(), ana.dollar_income.clone());
    ana.moved(END, &wallet, 100, &dollars, (None, "services"))
        .await;
    let pending = ana.work.results(MARCH, END, ALL).await;
    assert!(matches!(pending, Err(StoreError::RateMissing { day: END })));
    assert_eq!(
        ana.work
            .results(MARCH, LATER, ALL)
            .await
            .expect("results")
            .lines,
        []
    );
    ana.work.commit().await.expect("commit");
    let mut beto = Ana::open(&store).await;
    assert_eq!(beto.march(ALL).await, []);
    assert_eq!(beto.crossings().await, []);
    let position = beto.work.position(END, ALL).await.expect("position");
    assert_eq!(position.net_worth(), Ok(pesos(0)));
}

#[tokio::test]
async fn what_several_accounts_pay_crosses_once() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, card) = (ana.till.clone(), ana.bank.clone(), ana.card.clone());
    let shop = Some(ana.shop);
    let cash = open(&mut ana.work, AccountSubtype::Cash, COP, None).await;
    let into_cash = vec![
        Posting::new(&till, -300),
        Posting::new(&bank, -200),
        Posting::new(&cash, 500),
    ];
    ana.post(MARCH, TransactionKind::InternalTransfer, into_cash)
        .await;
    assert_eq!(ana.crossings().await, [(shop, None, 300)]);
    let mut stock = Posting::new(&ana.expense, 70);
    stock.business_id = shop;
    let both_hers = vec![
        Posting::new(&bank, -30),
        Posting::new(&card, -40),
        stock.clone(),
    ];
    ana.post(MARCH, TransactionKind::Standard, both_hers).await;
    assert_eq!(ana.crossings().await, [(None, shop, 70), (shop, None, 300)]);
    // Whoever is looked at first.
    let food = Posting::new(&ana.expense, 70);
    for reason in [stock, food] {
        let shared = vec![Posting::new(&bank, -30), Posting::new(&till, -40), reason];
        ana.post(MARCH, TransactionKind::Standard, shared).await;
    }
    assert_eq!(ana.crossings().await, [(None, shop, 70), (shop, None, 300)]);
}
