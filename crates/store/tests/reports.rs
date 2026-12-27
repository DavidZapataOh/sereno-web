//! What a person is told about their money. Postgres runs in a container
//! (`store::testing`): needs a Docker daemon.

use common::{
    Currency::{self, COP, USD},
    Money, UserId,
};
use ledger::{
    Account, AccountSubtype, BusinessId, BusinessKind, Crossing, DepositSource, LineKind, Posting,
    Rate, RateSource, Reported, TransactionDraft, TransactionId, TransactionKind,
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

    async fn balance(&mut self, account: &Account) -> i64 {
        let balances = self.work.balances(END, ALL).await.expect("balances");
        let found = balances.iter().find(|(id, _)| *id == account.id);
        found.map_or(0, |(_, money)| money.amount_minor())
    }

    async fn reported(&mut self, known: i64) -> (Vec<(AccountSubtype, DepositSource, i64)>, i64) {
        let reported = self
            .work
            .reported(MARCH, END, known)
            .await
            .expect("reported");
        let deposits = reported.deposits.into_iter();
        let deposits = deposits.map(|((into, source), amount)| (into, source, amount));
        (deposits.collect(), reported.card_charges.values().sum())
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
        self.crossings_known(ALL).await
    }

    async fn crossings_known(
        &mut self,
        known: i64,
    ) -> Vec<(Option<BusinessId>, Option<BusinessId>, i64)> {
        let found = self
            .work
            .crossings(date!(2026 - 03 - 01), END, known)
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
    let shop = Some(ana.shop);
    let pending = [
        (None, LineKind::UnclassifiedIn, "x".to_owned(), 800),
        (shop, LineKind::UnclassifiedOut, "x".to_owned(), 800),
    ];
    assert_eq!(ana.march(ALL).await, pending, "each of whose account moved");
    assert_eq!(ana.crossings().await, []);
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    assert_eq!(ana.march(ALL).await, []);
    assert_eq!(ana.march(arrived).await.len(), 2, "what was known then");
    let settled = ana.work.last_sequence().await.expect("read");
    assert_eq!(ana.crossings().await, [(shop, None, 800)]);
    ana.work
        .reject_transfer(left, arrived)
        .await
        .expect("reject");
    assert_eq!(ana.crossings().await, []);
    assert_eq!(ana.march(ALL).await.len(), 2);
    assert_eq!(ana.crossings_known(arrived).await, []);
    assert_eq!(ana.crossings_known(settled).await, [(shop, None, 800)]);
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
    // Each paid a part: 40 of the shop's stock were its own, and 40 of her
    // food were not.
    let food = Posting::new(&ana.expense, 70);
    for reason in [stock, food] {
        let shared = vec![Posting::new(&bank, -30), Posting::new(&till, -40), reason];
        ana.post(MARCH, TransactionKind::Standard, shared).await;
    }
    assert_eq!(
        ana.crossings().await,
        [(None, shop, 100), (shop, None, 340)]
    );
}

#[tokio::test]
async fn sales_charged_in_her_wallet_are_what_the_shop_gave_her() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (bank, income, expense) = (ana.bank.clone(), ana.income.clone(), ana.expense.clone());
    let shop = Some(ana.shop);
    ana.moved(MARCH, &bank, 500, &income, (shop, "sales")).await;
    assert_eq!(ana.crossings().await, [(shop, None, 500)]);
    ana.moved(MARCH, &bank, -400, &expense, (shop, "stock"))
        .await;
    assert_eq!(
        ana.crossings().await,
        [(None, shop, 400), (shop, None, 500)]
    );
    // She pays what the shop owed, and it gets back what it had paid for her.
    let owed = open(&mut ana.work, AccountSubtype::Payable, COP, shop).await;
    let paid = vec![Posting::new(&bank, -700), Posting::new(&owed, 700)];
    ana.post(LATER, TransactionKind::Standard, paid).await;
    let till = ana.till.clone();
    ana.moved(LATER, &till, 50, &expense, (None, "food")).await;
    assert_eq!(
        ana.crossings().await,
        [(None, shop, 1_150), (shop, None, 500)]
    );
}

#[tokio::test]
async fn a_transfer_crosses_for_what_arrives() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, expense) = (ana.till.clone(), ana.bank.clone(), ana.expense.clone());
    let shop = Some(ana.shop);
    let cash = open(&mut ana.work, AccountSubtype::Cash, COP, None).await;
    let drawer = open(&mut ana.work, AccountSubtype::Cash, COP, shop).await;
    let fee = |amount, of| {
        let mut fee = Posting::new(&expense, amount);
        fee.business_id = of;
        fee
    };
    let mut told = 0;
    for (postings, crossed) in [
        (
            vec![
                Posting::new(&till, -80_320),
                Posting::new(&bank, 80_000),
                fee(320, None),
            ],
            80_320,
        ),
        (
            vec![
                Posting::new(&till, -503),
                Posting::new(&bank, 500),
                fee(3, shop),
            ],
            500,
        ),
        (
            vec![
                Posting::new(&till, -500),
                Posting::new(&bank, 300),
                Posting::new(&cash, 200),
            ],
            500,
        ),
        (
            vec![
                Posting::new(&till, -500),
                Posting::new(&bank, 200),
                Posting::new(&drawer, 300),
            ],
            200,
        ),
    ] {
        ana.post(MARCH, TransactionKind::InternalTransfer, postings)
            .await;
        told += crossed;
        assert_eq!(ana.crossings().await, [(shop, None, told)]);
    }
}

#[tokio::test]
async fn dollars_of_the_shop_that_arrive_as_her_pesos_cross_for_these() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (bank, pesos_pending) = (ana.bank.clone(), ana.unclassified.clone());
    let shop = Some(ana.shop);
    let wallet = open(&mut ana.work, AccountSubtype::UsdWallet, USD, shop).await;
    let pending = open(&mut ana.work, AccountSubtype::Unclassified, USD, None).await;
    let left = ana
        .moved(END, &wallet, -100, &pending, (None, "x"))
        .await
        .sequence;
    let april = date!(2026 - 04 - 02);
    let arrived = ana
        .moved(april, &bank, 380_000, &pesos_pending, (None, "x"))
        .await
        .sequence;
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    assert_eq!(
        ana.crossings().await,
        [(shop, None, 380_000)],
        "the day it left"
    );
    let after = ana
        .work
        .crossings(april, april, ALL)
        .await
        .expect("crossings");
    assert_eq!(after, []);
}

#[tokio::test]
async fn what_the_shop_holds_changes_by_its_profit_and_its_crossings() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let shop = Some(ana.shop);
    let own = [ana.till.clone(), ana.bank.clone(), ana.card.clone()];
    let others = [
        ana.income.clone(),
        ana.expense.clone(),
        ana.unclassified.clone(),
    ];
    let mut pending = Vec::new();
    // Always the same steps, as mixed as a random walk.
    let mut state = 7_usize;
    let mut pick = |below: usize| {
        state = (state * 1_103_515_245 + 12_345) % 2_147_483_648;
        state / 65_536 % below
    };
    for step in 1..=150_i64 {
        let account = own[pick(3)].clone();
        let amount = if pick(2) == 0 { step } else { -step };
        let of = [shop, None][pick(2)];
        match pick(5) {
            0 => {
                let arrived = own[pick(3)].clone();
                if arrived.id != account.id {
                    let mut fee = Posting::new(&ana.expense, 1);
                    fee.business_id = of;
                    let postings = vec![
                        Posting::new(&account, -step - 1),
                        Posting::new(&arrived, step),
                        fee,
                    ];
                    ana.post(MARCH, TransactionKind::InternalTransfer, postings)
                        .await;
                }
            }
            1 => {
                let unclassified = ana.unclassified.clone();
                let other = own[pick(3)].clone();
                let left = ana
                    .moved(MARCH, &account, -step, &unclassified, (None, "x"))
                    .await;
                let arrived = ana
                    .moved(LATER, &other, step, &unclassified, (None, "x"))
                    .await;
                if other.id != account.id && pick(3) > 0 {
                    ana.work
                        .confirm_transfer(left.sequence, arrived.sequence)
                        .await
                        .expect("confirm");
                    pending.push(left);
                }
            }
            2 if !pending.is_empty() => {
                let undone = pending.swap_remove(pick(pending.len()));
                ana.work.reverse(undone.id, MARCH).await.expect("reverse");
            }
            _ => {
                let other = others[pick(3)].clone();
                pending.push(ana.moved(LATER, &account, amount, &other, (of, "x")).await);
            }
        }
        if step % 10 != 0 {
            continue;
        }
        let results = ana.work.results(MARCH, END, ALL).await.expect("results");
        let unclassified = |of| {
            let lines = results.lines.iter().filter(move |line| line.business == of);
            lines
                .map(|line| match line.kind {
                    LineKind::UnclassifiedIn => line.amount_minor,
                    LineKind::UnclassifiedOut => -line.amount_minor,
                    _ => 0,
                })
                .sum::<i64>()
        };
        let crossed: i64 = ana
            .crossings()
            .await
            .iter()
            .map(|(from, _, amount)| if *from == shop { -amount } else { *amount })
            .sum();
        let (till, bank, card) = (
            ana.balance(&own[0]).await,
            ana.balance(&own[1]).await,
            ana.balance(&own[2]).await,
        );
        let profit = |of| results.profit(of).expect("fits").amount_minor();
        let told = profit(shop) + unclassified(shop) + crossed;
        assert_eq!(till, told, "the shop, step {step}");
        assert_eq!(
            bank + card,
            profit(None) + unclassified(None) - crossed,
            "Ana, step {step}"
        );
    }
}

#[tokio::test]
async fn dollars_already_gone_need_no_rate() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (wallet, earned) = (ana.wallet.clone(), ana.dollar_income.clone());
    let spent = open(&mut ana.work, AccountSubtype::ExpenseCategory, USD, None).await;
    ana.moved(MARCH, &wallet, 100, &earned, (None, "work"))
        .await;
    ana.moved(MARCH, &wallet, -100, &spent, (None, "food"))
        .await;
    let position = ana.work.position(END, ALL).await.expect("no dollars left");
    assert_eq!(position.net_worth(), Ok(Money::new(0, COP)));
}

#[tokio::test]
async fn dollars_of_two_owners_are_worth_the_pesos_given_for_them() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let shop = Some(ana.shop);
    let (bank, hers) = (ana.bank.clone(), ana.wallet.clone());
    let wallet = open(&mut ana.work, AccountSubtype::UsdWallet, USD, shop).await;
    let spent = open(&mut ana.work, AccountSubtype::ExpenseCategory, USD, None).await;
    let dollars = open(&mut ana.work, AccountSubtype::FxTrading, USD, None).await;
    let trading = open(&mut ana.work, AccountSubtype::FxTrading, COP, None).await;
    let pesos = [
        Posting::new(&bank, 380_000),
        Posting::new(&trading, -380_000),
    ];
    // The shop's 100, 2 of them for a fee of hers; then 60 of it and 40 of hers.
    let with_fee = [
        Posting::new(&wallet, -100),
        Posting::new(&spent, 2),
        Posting::new(&dollars, 98),
    ];
    let shared = [
        Posting::new(&wallet, -60),
        Posting::new(&hers, -40),
        Posting::new(&dollars, 100),
    ];
    ana.post(
        MARCH,
        TransactionKind::FxConversion,
        [&with_fee[..], &pesos].concat(),
    )
    .await;
    assert_eq!(ana.crossings().await, [(shop, None, 387_755)]);
    ana.post(
        MARCH,
        TransactionKind::FxConversion,
        [&shared[..], &pesos].concat(),
    )
    .await;
    assert_eq!(ana.crossings().await, [(shop, None, 387_755 + 228_000)]);
}

#[tokio::test]
async fn an_unclassified_dollar_fee_is_of_whoever_had_the_dollars() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let shop = Some(ana.shop);
    let (till, wallet) = (ana.till.clone(), ana.wallet.clone());
    let pending = open(&mut ana.work, AccountSubtype::Unclassified, USD, None).await;
    let dollars = open(&mut ana.work, AccountSubtype::FxTrading, USD, None).await;
    let trading = open(&mut ana.work, AccountSubtype::FxTrading, COP, None).await;
    let postings = vec![
        Posting::new(&wallet, -100),
        Posting::new(&pending, 2),
        Posting::new(&dollars, 98),
        Posting::new(&till, 380_000),
        Posting::new(&trading, -380_000),
    ];
    ana.post(MARCH, TransactionKind::FxConversion, postings)
        .await;
    assert_eq!(ana.crossings().await, [(None, shop, 380_000)]);
    let told: Vec<_> = ana
        .march(ALL)
        .await
        .into_iter()
        .map(|line| (line.0, line.1))
        .collect();
    assert_eq!(told, [(None, LineKind::UnclassifiedOut)]);
}

#[tokio::test]
async fn banks_see_every_deposit_whatever_it_was_for() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (till, bank, card, wallet) = (
        ana.till.clone(),
        ana.bank.clone(),
        ana.card.clone(),
        ana.wallet.clone(),
    );
    let (income, expense, pending) = (
        ana.income.clone(),
        ana.expense.clone(),
        ana.unclassified.clone(),
    );
    let dollar_income = ana.dollar_income.clone();
    let loan = open(&mut ana.work, AccountSubtype::Payable, COP, None).await;
    let owed = open(&mut ana.work, AccountSubtype::Receivable, COP, None).await;
    let cash = open(&mut ana.work, AccountSubtype::Cash, COP, None).await;
    let opening = open(&mut ana.work, AccountSubtype::OpeningBalance, COP, None).await;
    ana.moved(MARCH, &bank, 9_999, &opening, (None, "x")).await;
    // 97 of the 100 she earned arrive.
    let sale = vec![
        Posting::new(&bank, 97),
        Posting::new(&expense, 3),
        Posting::new(&income, -100),
    ];
    ana.post(MARCH, TransactionKind::Standard, sale).await;
    ana.moved(MARCH, &wallet, 100, &dollar_income, (None, "services"))
        .await;
    ana.moved(MARCH, &bank, 1_000, &loan, (None, "x")).await;
    ana.moved(MARCH, &bank, 200, &owed, (None, "x")).await;
    ana.moved(MARCH, &bank, 30, &expense, (None, "food")).await;
    ana.moved(MARCH, &bank, 40, &cash, (None, "x")).await;
    ana.moved(MARCH, &cash, 5_000, &income, (None, "sales"))
        .await;
    ana.moved(MARCH, &card, -70, &expense, (None, "food")).await;
    ana.moved(MARCH, &card, 20, &expense, (None, "food")).await;
    ana.moved(MARCH, &card, -8, &pending, (None, "x")).await;
    ana.moved(MARCH, &bank, 500, &card, (None, "x")).await;
    let left = ana
        .moved(MARCH, &till, -800, &pending, (None, "x"))
        .await
        .sequence;
    let arrived = ana
        .moved(MARCH, &bank, 800, &pending, (None, "x"))
        .await
        .sequence;
    let paid = ana
        .moved(MARCH, &bank, -78, &pending, (None, "x"))
        .await
        .sequence;
    let received = ana
        .moved(MARCH, &card, 78, &pending, (None, "x"))
        .await
        .sequence;
    let undone = ana.moved(MARCH, &bank, 6, &income, (None, "x")).await;
    ana.work.reverse(undone.id, END).await.expect("reverse");
    ana.moved(date!(2026 - 04 - 01), &bank, 7, &income, (None, "x"))
        .await;

    let banked = |source, amount| (AccountSubtype::BankDeposit, source, amount);
    let unsettled = ana.reported(received).await;
    assert!(
        unsettled
            .0
            .contains(&banked(DepositSource::Unclassified, 800))
    );
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    ana.work
        .confirm_transfer(paid, received)
        .await
        .expect("confirm");
    let deposits = vec![
        banked(DepositSource::Income, 97),
        banked(DepositSource::OwnTransfer, 840),
        banked(DepositSource::Loan, 1_500),
        banked(DepositSource::Collected, 200),
        banked(DepositSource::Refund, 30),
        (AccountSubtype::UsdWallet, DepositSource::Income, 400_000),
    ];
    assert_eq!(ana.reported(ALL).await, (deposits, 78));
    assert_eq!(ana.reported(received).await, unsettled);
}

#[tokio::test]
async fn an_exchange_and_an_advance_are_told_apart_once_settled() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (bank, card, wallet, pending) = (
        ana.bank.clone(),
        ana.card.clone(),
        ana.wallet.clone(),
        ana.unclassified.clone(),
    );
    let dollars = open(&mut ana.work, AccountSubtype::Unclassified, USD, None).await;
    let left = ana
        .moved(MARCH, &wallet, -100, &dollars, (None, "x"))
        .await
        .sequence;
    let arrived = ana
        .moved(MARCH, &bank, 380_000, &pending, (None, "x"))
        .await
        .sequence;
    let advanced = ana
        .moved(MARCH, &card, -500, &pending, (None, "x"))
        .await
        .sequence;
    let received = ana
        .moved(MARCH, &bank, 500, &pending, (None, "x"))
        .await
        .sequence;
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    ana.work
        .confirm_transfer(advanced, received)
        .await
        .expect("confirm");
    let deposits = vec![
        (
            AccountSubtype::BankDeposit,
            DepositSource::OwnTransfer,
            380_000,
        ),
        (AccountSubtype::BankDeposit, DepositSource::Loan, 500),
    ];
    assert_eq!(ana.reported(ALL).await, (deposits, 0));
}

#[tokio::test]
async fn what_is_settled_or_undone_changes_only_its_part_of_a_deposit() {
    let (_container, store) = start().await;
    let mut ana = Ana::open(&store).await;
    let (bank, till, pending) = (ana.bank.clone(), ana.till.clone(), ana.unclassified.clone());
    let envelope = open(&mut ana.work, AccountSubtype::PurposeEnvelope, COP, None).await;
    let unallocated = open(&mut ana.work, AccountSubtype::Unallocated, COP, None).await;
    let deposit = vec![
        Posting::new(&bank, 1_200),
        Posting::new(&ana.income, -1_000),
        Posting::new(&pending, -200),
        Posting::new(&envelope, 5_000),
        Posting::new(&unallocated, -5_000),
    ];
    let arrived = ana
        .post(MARCH, TransactionKind::Standard, deposit)
        .await
        .sequence;
    let left = ana
        .moved(MARCH, &till, -200, &pending, (None, "x"))
        .await
        .sequence;
    let told = |source, amount| (AccountSubtype::BankDeposit, source, amount);
    let earned = told(DepositSource::Income, 1_000);
    let unsettled = (vec![earned, told(DepositSource::Unclassified, 200)], 0);
    let settled = (vec![earned, told(DepositSource::OwnTransfer, 200)], 0);
    assert_eq!(ana.reported(ALL).await, unsettled);
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    let confirmed = ana.work.last_sequence().await.expect("read");
    assert_eq!(ana.reported(ALL).await, settled);
    ana.work
        .reject_transfer(left, arrived)
        .await
        .expect("reject");
    assert_eq!(ana.reported(ALL).await, unsettled);

    // Neither what is undone nor its undoing is a deposit.
    let (income, expense) = (ana.income.clone(), ana.expense.clone());
    let spent = ana.moved(MARCH, &bank, -50, &expense, (None, "food")).await;
    let earned_twice = ana.moved(MARCH, &bank, 6, &income, (None, "x")).await;
    let with_both = (vec![told(DepositSource::Income, 1_006), unsettled.0[1]], 0);
    assert_eq!(ana.reported(ALL).await, with_both);
    for undone in [spent.id, earned_twice.id] {
        ana.work.reverse(undone, MARCH).await.expect("reverse");
    }
    assert_eq!(ana.reported(ALL).await, unsettled);
    assert_eq!(
        ana.reported(earned_twice.sequence).await,
        with_both,
        "what was known then"
    );
    assert_eq!(
        ana.reported(confirmed).await,
        settled,
        "what was known then"
    );
    assert_eq!(ana.reported(arrived - 1).await, (vec![], 0));

    let (wallet, dollars) = (ana.wallet.clone(), ana.dollar_income.clone());
    ana.moved(END, &wallet, 100, &dollars, (None, "services"))
        .await;
    let pending = ana.work.reported(MARCH, END, ALL).await;
    assert!(matches!(pending, Err(StoreError::RateMissing { day: END })));
    ana.work.commit().await.expect("commit");
    let other = UserId::new(Uuid::now_v7());
    let mut other = store.unit_of_work(other).await.expect("begin");
    let nothing = other.reported(MARCH, END, ALL).await.expect("reported");
    assert_eq!(nothing, Reported::default());
}
