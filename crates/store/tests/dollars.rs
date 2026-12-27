//! A person's dollars, read from their ledger with the official rates.
//! Postgres runs in a container (`store::testing`): needs a Docker daemon.

use common::{
    Currency::{self, COP, USD},
    Money, UserId,
};
use ledger::{
    Account, AccountSubtype, ConversionSide, Disposal, LotMethod, Posting, Rate, RateSource,
    TransactionDraft, TransactionId, TransactionKind,
};
use sqlx::PgPool;
use store::{
    NewAccount, Posted, RateResponse, Store, StoreError, UnitOfWork,
    testing::{Container, database, pool_as},
};
use time::{Date, Duration, OffsetDateTime, macros::date};
use uuid::Uuid;

const FIFO: LotMethod = LotMethod::FirstInFirstOut;
const JANUARY: Date = date!(2026 - 01 - 10);
const FEBRUARY: Date = date!(2026 - 02 - 10);
const MARCH: Date = date!(2026 - 03 - 10);
const YEAR_END: Date = date!(2026 - 12 - 31);

struct Books {
    work: UnitOfWork,
    wallet: Account,
    bank: Account,
    in_transit: Account,
    clients: Account,
    receivable: Account,
    pesos: Account,
    dollar_trading: Account,
    peso_trading: Account,
}

async fn start() -> (Container, PgPool, Store) {
    let (container, admin) = database(1).await;
    let rates = [(JANUARY, "4000"), (FEBRUARY, "3600"), (MARCH, "3800")];
    let rates = rates.map(|(day, value)| Rate {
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
    Store::new(pool_as(&admin, "app_worker", 1).await)
        .record_official_rates(&rates, &response)
        .await
        .expect("rates");
    let store = Store::new(pool_as(&admin, "app_api", 2).await);
    (container, admin, store)
}

impl Books {
    async fn open(store: &Store) -> Self {
        let user = UserId::new(Uuid::now_v7());
        let mut work = store.unit_of_work(user).await.expect("begin");
        work.create_person(b"sealed").await.expect("person");
        let mut accounts = Vec::new();
        for (subtype, currency) in [
            (AccountSubtype::UsdWallet, USD),
            (AccountSubtype::BankDeposit, USD),
            (AccountSubtype::InternalTransferClearing, USD),
            (AccountSubtype::IncomeCategory, USD),
            (AccountSubtype::Receivable, USD),
            (AccountSubtype::BankDeposit, COP),
            (AccountSubtype::FxTrading, USD),
            (AccountSubtype::FxTrading, COP),
        ] {
            accounts.push(open_account(&mut work, subtype, currency).await);
        }
        let [
            wallet,
            bank,
            in_transit,
            clients,
            receivable,
            pesos,
            dollar_trading,
            peso_trading,
        ] = accounts.try_into().expect("eight");
        Self {
            work,
            wallet,
            bank,
            in_transit,
            clients,
            receivable,
            pesos,
            dollar_trading,
            peso_trading,
        }
    }

    async fn post(&mut self, draft: TransactionDraft) -> Posted {
        let transaction = draft.balance().expect("balances");
        self.work.post(transaction).await.expect("post")
    }

    async fn income(&mut self, day: Date, cents: i64) -> Posted {
        let draft = transfer(&self.clients, &self.wallet, cents, day);
        self.post(draft).await
    }

    /// Sells `cents` from the wallet for `centavos`.
    async fn sell(&mut self, day: Date, cents: i64, centavos: i64) -> Posted {
        let draft = TransactionDraft::conversion(
            TransactionId::generate(),
            day,
            ConversionSide {
                account: &self.wallet,
                trading: &self.dollar_trading,
                amount_minor: cents,
            },
            ConversionSide {
                account: &self.pesos,
                trading: &self.peso_trading,
                amount_minor: centavos,
            },
        );
        self.post(draft).await
    }

    async fn differences(&mut self, until: Date, known: i64) -> Vec<(i64, i64)> {
        let holding = self.work.holding(until, known, FIFO).await;
        let disposals = holding.expect("rates").disposals;
        let difference = |disposal: &Disposal| disposal.difference().expect("fits").amount_minor();
        disposals
            .iter()
            .map(|disposal| (disposal.sequence, difference(disposal)))
            .collect()
    }
}

async fn open_account(
    work: &mut UnitOfWork,
    subtype: AccountSubtype,
    currency: Currency,
) -> Account {
    work.open_account(NewAccount {
        subtype,
        currency,
        business_id: None,
        institution: None,
        opened_on: date!(2026 - 01 - 01),
    })
    .await
    .expect("open an account")
}

fn transfer(from: &Account, to: &Account, amount: i64, value_date: Date) -> TransactionDraft {
    TransactionDraft {
        id: TransactionId::generate(),
        kind: TransactionKind::Standard,
        value_date,
        sealed: None,
        postings: vec![Posting::new(to, amount), Posting::new(from, -amount)],
    }
}

#[tokio::test]
async fn a_movement_recorded_late_changes_the_difference_but_not_what_was_known() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(FEBRUARY, 10_000).await;
    let sale = books.sell(MARCH, 10_000, 37_000_000).await;
    // 380,000 − 360,000.
    assert_eq!(
        books.differences(YEAR_END, sale.sequence).await,
        [(2, 2_000_000)]
    );

    let late = books.income(JANUARY, 10_000).await;
    // 380,000 − 400,000.
    assert_eq!(
        books.differences(YEAR_END, late.sequence).await,
        [(2, -2_000_000)]
    );
    assert_eq!(
        books.differences(YEAR_END, sale.sequence).await,
        [(2, 2_000_000)]
    );
    assert_eq!(books.differences(FEBRUARY, late.sequence).await, []);
}

#[tokio::test]
async fn moving_dollars_between_their_own_accounts_makes_no_difference() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(JANUARY, 10_000).await;
    let sent = transfer(&books.wallet, &books.in_transit, 10_000, FEBRUARY);
    books.post(sent).await;
    let arrived = transfer(&books.in_transit, &books.bank, 10_000, MARCH);
    books.post(arrived).await;
    // Money still owed to them is not money held.
    let invoice = transfer(&books.clients, &books.receivable, 5_000, MARCH);
    let last = books.post(invoice).await.sequence;

    let holding = books
        .work
        .holding(YEAR_END, last, FIFO)
        .await
        .expect("rates");
    assert_eq!(holding.disposals, []);
    assert_eq!(holding.lots.len(), 1);
    assert_eq!(holding.lots[0].since, JANUARY);
    assert_eq!(holding.lots[0].cost, Money::new(40_000_000, COP));
}

#[tokio::test]
async fn a_reversed_movement_never_counted() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    let wrong = books.income(JANUARY, 10_000).await;
    books.income(FEBRUARY, 10_000).await;
    let sale = books.sell(MARCH, 5_000, 18_500_000).await;
    let reversed = books
        .work
        .reverse(wrong.id, MARCH)
        .await
        .expect("reverse")
        .sequence;

    // 190,000 − 180,000: January's never came in, and undoing it sold nothing.
    assert_eq!(
        books.differences(MARCH, reversed).await,
        [(sale.sequence, 1_000_000)]
    );
    let february = books
        .work
        .holding(FEBRUARY, reversed, FIFO)
        .await
        .expect("rates");
    assert_eq!(february.lots.len(), 1);
    let before = books
        .work
        .holding(FEBRUARY, sale.sequence, FIFO)
        .await
        .expect("rates");
    assert_eq!(before.lots.len(), 2);

    books.work.reverse(sale.id, MARCH).await.expect("reverse");
    let last = books.work.last_sequence().await.expect("read");
    assert_eq!(books.differences(MARCH, last).await, []);
    for (known, count) in [(last, 0), (reversed, 1)] {
        let conversions = books.work.conversions(JANUARY, YEAR_END, known).await;
        assert_eq!(conversions.expect("read").len(), count);
    }
}

#[tokio::test]
async fn a_sale_corrected_later_counts_once_on_its_own_day() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(JANUARY, 20_000).await;
    let wrong = books.sell(FEBRUARY, 10_000, 35_000_000).await;
    books.work.reverse(wrong.id, MARCH).await.expect("reverse");
    let right = books.sell(FEBRUARY, 10_000, 35_500_000).await.sequence;
    for until in [FEBRUARY, YEAR_END] {
        // 360,000 − 400,000.
        assert_eq!(books.differences(until, right).await, [(right, -4_000_000)]);
        let holding = books.work.holding(until, right, FIFO).await.expect("rates");
        assert_eq!(holding.lots[0].amount, Money::new(10_000, USD));
        let conversions = books
            .work
            .conversions(JANUARY, until, right)
            .await
            .expect("read");
        assert_eq!(
            conversions
                .iter()
                .map(|each| each.sequence)
                .collect::<Vec<_>>(),
            [right]
        );
    }
    assert_eq!(
        books.differences(YEAR_END, wrong.sequence).await,
        [(wrong.sequence, -4_000_000)]
    );
}

#[tokio::test]
async fn money_held_from_the_start_is_an_estimate() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    let equity = open_account(&mut books.work, AccountSubtype::OpeningBalance, USD).await;
    let mut opening = transfer(&equity, &books.wallet, 10_000, JANUARY);
    opening.kind = TransactionKind::OpeningBalance;
    books.post(opening).await;
    let last = books.income(FEBRUARY, 10_000).await.sequence;
    let holding = books
        .work
        .holding(YEAR_END, last, FIFO)
        .await
        .expect("rates");
    assert_eq!(
        holding
            .lots
            .iter()
            .map(|lot| lot.estimated)
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[tokio::test]
async fn a_day_without_a_rate_is_told_and_not_made_up() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(JANUARY, 10_000).await;
    let today = MARCH + Duration::DAY;
    let last = books.sell(today, 10_000, 37_000_000).await.sequence;

    let error = books
        .work
        .holding(YEAR_END, last, FIFO)
        .await
        .expect_err("no rate");
    assert!(
        matches!(error, StoreError::RateMissing { day } if day == today),
        "{error}"
    );
    assert_eq!(books.differences(MARCH, last).await, []);
    let conversions = books
        .work
        .conversions(JANUARY, YEAR_END, last)
        .await
        .expect("read");
    assert_eq!(conversions[0].spread(), Ok(None));
}

#[tokio::test]
async fn a_conversion_keeps_its_rate_the_official_one_and_its_spread() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(JANUARY, 20_000).await;
    books.sell(MARCH, 10_000, 37_000_000).await;
    let buy = TransactionDraft::conversion(
        TransactionId::generate(),
        MARCH,
        ConversionSide {
            account: &books.pesos,
            trading: &books.peso_trading,
            amount_minor: 19_500_000,
        },
        ConversionSide {
            account: &books.wallet,
            trading: &books.dollar_trading,
            amount_minor: 5_000,
        },
    );
    let last = books.post(buy).await.sequence;
    let conversions = books
        .work
        .conversions(MARCH, MARCH, last)
        .await
        .expect("read");
    let told: Vec<_> = conversions
        .iter()
        .map(|conversion| {
            let rate = conversion.rate(USD).expect("dollars").to_string();
            let cost = conversion.spread().expect("fits").expect("a rate");
            (
                rate,
                conversion.official.expect("a rate").value.to_string(),
                cost,
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            // 380,000 − 370,000 and 195,000 − 190,000.
            ("3700".into(), "3800".into(), Money::new(1_000_000, COP)),
            ("3900".into(), "3800".into(), Money::new(500_000, COP)),
        ]
    );
    assert_eq!(
        books
            .work
            .conversions(JANUARY, FEBRUARY, last)
            .await
            .expect("read"),
        []
    );
}

#[tokio::test]
async fn a_person_sees_only_their_own() {
    let (_container, _admin, store) = start().await;
    let mut books = Books::open(&store).await;
    books.income(JANUARY, 10_000).await;
    books.sell(MARCH, 10_000, 37_000_000).await;
    books.work.commit().await.expect("commit");

    let mut other = Books::open(&store).await;
    let holding = other
        .work
        .holding(YEAR_END, i64::MAX, FIFO)
        .await
        .expect("read");
    assert_eq!((holding.lots, holding.disposals), (vec![], vec![]));
    let conversions = other.work.conversions(JANUARY, YEAR_END, i64::MAX).await;
    assert_eq!(conversions.expect("read"), []);
}
