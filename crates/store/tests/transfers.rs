//! Money a person moves between their own accounts is neither spent nor
//! earned. Postgres runs in a container (`store::testing`): needs a Docker
//! daemon.

use common::{
    Currency::{self, COP, USD},
    Money, UserId,
};
use ledger::{
    Account, AccountSubtype, Holding, LotMethod, Posting, Rate, RateSource, TransactionDraft,
    TransactionId, TransactionKind, Transfer,
};
use sqlx::PgPool;
use store::{
    NewAccount, Posted, RateResponse, Store, StoreError, UnitOfWork,
    testing::{Container, database, pool_as},
};
use time::{Date, OffsetDateTime, macros::date};
use uuid::Uuid;

const MONDAY: Date = date!(2026 - 03 - 02);
const TUESDAY: Date = date!(2026 - 03 - 03);
const FRIDAY: Date = date!(2026 - 03 - 06);
const END: Date = date!(2026 - 12 - 31);
const NEQUI_PHONE: [u8; 32] = [1; 32];

struct Books {
    user: UserId,
    work: UnitOfWork,
    bank: Account,
    nequi: Account,
    card: Account,
    unclassified: Account,
}

async fn start() -> (Container, PgPool, Store) {
    let (container, admin) = database(1).await;
    let store = Store::new(pool_as(&admin, "app_worker", 2).await);
    (container, admin, store)
}

async fn open(work: &mut UnitOfWork, subtype: AccountSubtype, currency: Currency) -> Account {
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

async fn record_rates(store: &Store, rates: &[(Date, &str)]) {
    let rates: Vec<_> = rates
        .iter()
        .map(|(day, value)| Rate {
            base: USD,
            quote: COP,
            day: *day,
            value: value.parse().expect("a rate"),
        })
        .collect();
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
}

impl Books {
    async fn open(store: &Store, currency: Currency) -> Self {
        let user = UserId::new(Uuid::now_v7());
        let mut work = store.unit_of_work(user).await.expect("begin");
        work.create_person(b"sealed").await.expect("person");
        let bank = open(&mut work, AccountSubtype::BankDeposit, currency).await;
        let nequi = open(&mut work, AccountSubtype::BankDeposit, currency).await;
        let card = open(&mut work, AccountSubtype::CreditCard, currency).await;
        let unclassified = open(&mut work, AccountSubtype::Unclassified, currency).await;
        Self {
            user,
            work,
            bank,
            nequi,
            card,
            unclassified,
        }
    }

    /// What a statement of `account` says: money that came in or left.
    async fn movement(
        &mut self,
        account: &Account,
        day: Date,
        amount: i64,
        party: Option<[u8; 32]>,
    ) -> Posted {
        let mut other = Posting::new(&self.unclassified, -amount);
        other.counterparty_hmac = party;
        let transaction = TransactionDraft {
            id: TransactionId::generate(),
            kind: TransactionKind::Standard,
            value_date: day,
            sealed: None,
            postings: vec![Posting::new(account, amount), other],
        };
        self.work
            .post(transaction.balance().expect("balances"))
            .await
            .expect("post")
    }

    /// 500 from the bank to Nequi, there a day later.
    async fn transfer(&mut self, party: Option<[u8; 32]>) -> (Posted, Posted) {
        let (bank, nequi) = (self.bank.clone(), self.nequi.clone());
        let left = self.movement(&bank, MONDAY, -500, party).await;
        let arrived = self.movement(&nequi, TUESDAY, 500, None).await;
        (left, arrived)
    }

    async fn settle(&mut self) -> Vec<Transfer> {
        self.work.settle_transfers().await.expect("settle")
    }

    async fn holding(&mut self, until: Date, known: i64) -> Holding {
        self.work
            .holding(until, known, LotMethod::FirstInFirstOut)
            .await
            .expect("rates")
    }

    async fn balance(&mut self, account: &Account) -> i64 {
        let last = self.work.last_sequence().await.expect("read");
        let balances = self.work.balances(END, last).await.expect("read");
        let found = balances.iter().find(|(id, _)| *id == account.id);
        found.map_or(0, |(_, money)| money.amount_minor())
    }

    /// What `subtype` held on `day`.
    async fn held(&mut self, subtype: AccountSubtype, day: Date) -> i64 {
        let accounts = self.work.accounts().await.expect("read");
        let last = self.work.last_sequence().await.expect("read");
        let balances = self.work.balances(day, last).await.expect("read");
        let of = |id| {
            accounts
                .iter()
                .find(|account| account.id == id)
                .expect("hers")
                .subtype
        };
        balances
            .iter()
            .filter(|(id, _)| of(*id) == subtype)
            .map(|(_, money)| money.amount_minor())
            .sum()
    }

    async fn unclassified_and_in_transit(&mut self, day: Date) -> (i64, i64) {
        let unclassified = self.held(AccountSubtype::Unclassified, day).await;
        (
            unclassified,
            self.held(AccountSubtype::InternalTransferClearing, day)
                .await,
        )
    }
}

#[tokio::test]
async fn a_transfer_to_an_account_known_as_theirs_is_recorded_without_asking() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    ana.transfer(Some(NEQUI_PHONE)).await;
    assert_eq!(ana.settle().await, []);
    assert_eq!(
        ana.unclassified_and_in_transit(MONDAY).await,
        (0, 500),
        "on its way"
    );
    assert_eq!(ana.unclassified_and_in_transit(TUESDAY).await, (0, 0));
    let last = ana.work.last_sequence().await.expect("read");
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.work.last_sequence().await.expect("read"), last, "once");
    assert_eq!(ana.work.broken_link().await.expect("read"), None);
    ana.work.commit().await.expect("the database takes it");
}

#[tokio::test]
async fn an_account_identified_later_settles_what_was_waiting() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (left, arrived) = ana.transfer(Some(NEQUI_PHONE)).await;
    let asked = Transfer {
        left: left.sequence,
        arrived: arrived.sequence,
        certain: false,
    };
    assert_eq!(ana.settle().await, [asked]);
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (500, 0));
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 500));
}

#[tokio::test]
async fn an_account_that_names_itself_says_nothing_of_the_other() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    let (bank, nequi) = (ana.bank.clone(), ana.nequi.clone());
    ana.movement(&bank, MONDAY, -500, None).await;
    ana.movement(&nequi, MONDAY, 500, Some(NEQUI_PHONE)).await;
    let asked = ana.settle().await;
    assert_eq!(
        asked.iter().map(|each| each.certain).collect::<Vec<_>>(),
        [false]
    );
}

#[tokio::test]
async fn paying_their_own_card_is_not_spending() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (bank, card) = (ana.bank.clone(), ana.card.clone());
    ana.work
        .identify_account(card.id, [2; 32])
        .await
        .expect("identify");
    ana.movement(&bank, MONDAY, -800, Some([2; 32])).await;
    ana.movement(&card, MONDAY, 800, None).await;
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 0));
}

#[tokio::test]
async fn the_person_confirms_and_changes_their_mind() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (left, arrived) = ana.transfer(None).await;
    let (left, arrived) = (left.sequence, arrived.sequence);
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("confirm");
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 500));

    ana.work
        .reject_transfer(left, arrived)
        .await
        .expect("reject");
    ana.work
        .reject_transfer(left, arrived)
        .await
        .expect("again");
    assert_eq!(ana.settle().await, [], "not asked again");
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (500, 0));
    assert_eq!(ana.unclassified_and_in_transit(END).await, (0, 0));
    ana.work.commit().await.expect("the database takes it");
}

#[tokio::test]
async fn reversing_a_half_frees_the_other() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    let (left, arrived) = ana.transfer(Some(NEQUI_PHONE)).await;
    ana.settle().await;
    ana.work.reverse(left.id, MONDAY).await.expect("reverse");
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 0));
    for day in [TUESDAY, END] {
        assert_eq!(ana.unclassified_and_in_transit(day).await, (-500, 0));
    }
    let bank = ana.bank.clone();
    let right = ana.movement(&bank, MONDAY, -500, Some(NEQUI_PHONE)).await;
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.unclassified_and_in_transit(END).await, (0, 0));
    assert!(right.sequence > arrived.sequence);
}

#[tokio::test]
async fn dollars_moved_between_their_accounts_keep_their_cost() {
    let (_container, _admin, store) = start().await;
    record_rates(&store, &[(MONDAY, "4000"), (TUESDAY, "3600")]).await;
    let mut ana = Books::open(&store, USD).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    let bank = ana.bank.clone();
    ana.movement(&bank, MONDAY, 500, None).await;
    let nequi = ana.nequi.clone();
    ana.movement(&bank, TUESDAY, -500, Some(NEQUI_PHONE)).await;
    let before = ana.movement(&nequi, TUESDAY, 500, None).await.sequence;
    assert_eq!(
        ana.holding(END, before).await.disposals.len(),
        1,
        "it looks like a sale"
    );
    ana.settle().await;
    let after = ana.holding(END, i64::MAX).await;
    assert_eq!(after.disposals, []);
    assert_eq!((after.lots.len(), after.lots[0].since), (1, MONDAY));
    assert_eq!(
        ana.holding(END, before).await.disposals.len(),
        1,
        "what was known then"
    );
}

#[tokio::test]
async fn dollars_that_pay_a_card_leave_on_their_own_day() {
    let (_container, _admin, store) = start().await;
    let days = [
        (date!(2026 - 03 - 01), "4100"),
        (MONDAY, "4000"),
        (TUESDAY, "3900"),
        (FRIDAY, "3500"),
    ];
    record_rates(&store, &days).await;
    for card_day in [date!(2026 - 03 - 01), FRIDAY] {
        let mut ana = Books::open(&store, USD).await;
        let (bank, card) = (ana.bank.clone(), ana.card.clone());
        ana.work
            .identify_account(card.id, [2; 32])
            .await
            .expect("identify");
        ana.movement(&bank, MONDAY, 500, None).await;
        ana.movement(&bank, TUESDAY, -500, Some([2; 32])).await;
        ana.movement(&card, card_day, 500, None).await;
        let before = ana.holding(END, i64::MAX).await;
        assert_eq!(before.disposals.len(), 1);
        assert_eq!(ana.settle().await, []);
        assert_eq!(
            ana.unclassified_and_in_transit(END).await,
            (-500, 0),
            "only the income"
        );
        assert_eq!(ana.holding(END, i64::MAX).await, before);
        assert_eq!(ana.holding(TUESDAY, i64::MAX).await, before);
    }
}

#[tokio::test]
async fn a_payment_from_someone_else_is_never_taken_for_theirs() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    let (bank, nequi) = (ana.bank.clone(), ana.nequi.clone());
    ana.movement(&bank, MONDAY, -500, Some(NEQUI_PHONE)).await;
    ana.movement(&nequi, TUESDAY, 500, Some([9; 32])).await;
    let asked = ana.settle().await;
    assert_eq!(
        asked.iter().map(|each| each.certain).collect::<Vec<_>>(),
        [false]
    );
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (500, 0));
}

#[tokio::test]
async fn a_source_read_again_does_not_forget_the_rejection() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    let (left, arrived) = ana.transfer(Some(NEQUI_PHONE)).await;
    ana.settle().await;
    // In any order.
    ana.work
        .reject_transfer(arrived.sequence, left.sequence)
        .await
        .expect("reject");
    assert_eq!(ana.settle().await, []);
    ana.work.reverse(left.id, MONDAY).await.expect("reverse");
    let bank = ana.bank.clone();
    let anew = ana.movement(&bank, MONDAY, -500, Some(NEQUI_PHONE)).await;
    let asked = Transfer {
        left: anew.sequence,
        arrived: arrived.sequence,
        certain: false,
    };
    assert_eq!(ana.settle().await, [asked]);
}

#[tokio::test]
async fn rejecting_a_pair_leaves_the_others() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (left, arrived) = ana.transfer(None).await;
    let nequi = ana.nequi.clone();
    let other = ana.movement(&nequi, TUESDAY, 500, None).await;
    ana.work
        .confirm_transfer(left.sequence, arrived.sequence)
        .await
        .expect("confirm");
    let same_way = ana
        .work
        .reject_transfer(arrived.sequence, other.sequence)
        .await;
    assert!(matches!(same_way, Err(StoreError::NotATransfer)));
    let taken = ana
        .work
        .reject_transfer(left.sequence, other.sequence)
        .await;
    assert!(
        matches!(taken, Err(StoreError::NotATransfer)),
        "it is of another"
    );
    assert_eq!(
        ana.unclassified_and_in_transit(MONDAY).await,
        (0, 500),
        "still recorded"
    );
}

#[tokio::test]
async fn a_half_is_not_reversed_alone() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (left, arrived) = ana.transfer(None).await;
    ana.work
        .confirm_transfer(left.sequence, arrived.sequence)
        .await
        .expect("confirm");
    let half = ana
        .work
        .transactions(arrived.sequence, 1)
        .await
        .expect("read")
        .remove(0);
    let refused = ana.work.reverse(half.transaction.id(), MONDAY).await;
    assert!(matches!(refused, Err(StoreError::HalfATransfer)));
}

#[tokio::test]
async fn what_was_told_in_parts_does_not_stop_the_rest() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let mut fee = Posting::new(&ana.unclassified, 2);
    fee.category = Some("4x1000".to_owned());
    let parts = TransactionDraft {
        id: TransactionId::generate(),
        kind: TransactionKind::Standard,
        value_date: MONDAY,
        sealed: None,
        postings: vec![
            Posting::new(&ana.bank, -502),
            Posting::new(&ana.unclassified, 500),
            fee,
        ],
    };
    ana.work
        .post(parts.balance().expect("balances"))
        .await
        .expect("post");
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    ana.transfer(Some(NEQUI_PHONE)).await;
    assert_eq!(ana.settle().await, []);
    assert_eq!(ana.unclassified_and_in_transit(END).await, (502, 0));
}

#[tokio::test]
async fn pesos_and_dollars_are_in_transit_apart() {
    let (_container, admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    let (left, arrived) = ana.transfer(None).await;
    ana.work
        .confirm_transfer(left.sequence, arrived.sequence)
        .await
        .expect("confirm");
    ana.bank = open(&mut ana.work, AccountSubtype::BankDeposit, USD).await;
    ana.nequi = open(&mut ana.work, AccountSubtype::UsdWallet, USD).await;
    ana.unclassified = open(&mut ana.work, AccountSubtype::Unclassified, USD).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    ana.transfer(Some(NEQUI_PHONE)).await;
    assert_eq!(ana.settle().await, []);
    ana.work.commit().await.expect("commit");
    let decided: Vec<String> =
        sqlx::query_scalar("SELECT decided_by FROM classification ORDER BY sequence")
            .fetch_all(&admin)
            .await
            .expect("read");
    assert_eq!(decided, ["person", "person", "rule", "rule"]);
}

#[tokio::test]
async fn two_at_once_record_a_transfer_once() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    ana.transfer(Some(NEQUI_PHONE)).await;
    let user = ana.user;
    ana.work.commit().await.expect("commit");
    let mut first = store.unit_of_work(user).await.expect("begin");
    first.settle_transfers().await.expect("settle");
    let second = async {
        let mut work = store.unit_of_work(user).await.expect("begin");
        work.settle_transfers().await.expect("settle");
        work.last_sequence().await.expect("read")
    };
    let commit = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        first.commit().await.expect("commit");
    };
    assert_eq!(tokio::join!(second, commit).0, 4);
}

#[tokio::test]
async fn an_identifier_is_theirs_alone_and_can_be_taken_back() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    ana.work.commit().await.expect("commit");
    let mut beto = Books::open(&store, COP).await;
    beto.transfer(Some(NEQUI_PHONE)).await;
    assert_eq!(beto.settle().await.len(), 1, "only looks like one");
    // His phone names two wallets.
    let wallets = [beto.nequi.id, beto.card.id];
    for wallet in wallets.into_iter().chain(wallets) {
        beto.work
            .identify_account(wallet, NEQUI_PHONE)
            .await
            .expect("identify");
    }
    beto.work
        .forget_identifier(beto.nequi.id, NEQUI_PHONE)
        .await
        .expect("forget");
    assert_eq!(beto.settle().await, [], "it names another of his");
    beto.work
        .identify_account(beto.nequi.id, NEQUI_PHONE)
        .await
        .expect("again");
    assert_eq!(beto.settle().await, []);
    assert_eq!(beto.unclassified_and_in_transit(MONDAY).await, (0, 500));
}

#[tokio::test]
async fn a_half_read_late_puts_the_recorded_transfer_in_doubt() {
    let (_container, _admin, store) = start().await;
    for right in [false, true] {
        let mut ana = Books::open(&store, COP).await;
        ana.work
            .identify_account(ana.bank.id, [3; 32])
            .await
            .expect("identify");
        let (bank, nequi) = (ana.bank.clone(), ana.nequi.clone());
        let purchase = ana.movement(&bank, MONDAY, -500, None).await.sequence;
        let arrived = ana
            .movement(&nequi, FRIDAY, 500, Some([3; 32]))
            .await
            .sequence;
        assert_eq!(ana.settle().await, [], "nothing else explains it yet");
        let left = ana.movement(&bank, FRIDAY, -500, None).await.sequence;
        let doubt = Transfer {
            left: purchase,
            arrived,
            certain: false,
        };
        assert_eq!(ana.settle().await, [doubt]);
        assert_eq!(ana.settle().await, [doubt], "until they answer");
        if right {
            // In any order.
            ana.work
                .confirm_transfer(arrived, purchase)
                .await
                .expect("confirm");
            assert_eq!(ana.settle().await, []);
            assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 500));
        } else {
            ana.work
                .reject_transfer(purchase, arrived)
                .await
                .expect("reject");
            assert_eq!(ana.settle().await, [Transfer { left, ..doubt }]);
            ana.work
                .confirm_transfer(left, arrived)
                .await
                .expect("confirm");
            assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (500, 0));
        }
        assert_eq!(ana.unclassified_and_in_transit(END).await, (500, 0));
    }
}

#[tokio::test]
async fn dollars_that_arrive_as_pesos_are_sold_the_day_they_leave() {
    let (_container, _admin, store) = start().await;
    record_rates(
        &store,
        &[(MONDAY, "4000"), (TUESDAY, "3900"), (FRIDAY, "3500")],
    )
    .await;
    let mut ana = Books::open(&store, USD).await;
    let (wise, dollars) = (ana.bank.clone(), ana.unclassified.clone());
    let bank = open(&mut ana.work, AccountSubtype::BankDeposit, COP).await;
    let pesos = open(&mut ana.work, AccountSubtype::Unclassified, COP).await;
    ana.work
        .identify_account(bank.id, [2; 32])
        .await
        .expect("identify");
    ana.work
        .identify_account(wise.id, [4; 32])
        .await
        .expect("identify");
    ana.movement(&wise, MONDAY, 10_000, None).await;
    let left = ana.movement(&wise, TUESDAY, -10_000, Some([2; 32])).await;
    ana.unclassified = pesos.clone();
    let arrived = ana.movement(&bank, FRIDAY, 38_000_000, Some([4; 32])).await;
    // The bank names Wise too, or it would be asked.
    let before = ana.holding(END, i64::MAX).await;
    let sold = before.disposals.clone();
    assert_eq!(sold.len(), 1);

    for round in 0..2 {
        assert_eq!(ana.settle().await, []);
        let last = ana.work.last_sequence().await.expect("read");
        assert_eq!(ana.balance(&dollars).await, -10_000, "only the income");
        assert_eq!(ana.balance(&pesos).await, 0);
        assert_eq!(
            ana.held(AccountSubtype::InternalTransferClearing, TUESDAY)
                .await,
            38_000_000
        );
        assert_eq!(
            ana.held(AccountSubtype::InternalTransferClearing, FRIDAY)
                .await,
            0
        );
        let conversions = ana.work.conversions(MONDAY, END, last).await.expect("read");
        let [conversion] = &conversions[..] else {
            panic!("one conversion");
        };
        assert_eq!(
            (conversion.day, conversion.sold, conversion.bought),
            (
                TUESDAY,
                Money::new(10_000, USD),
                Money::new(38_000_000, COP),
            )
        );
        let cost = conversion.spread().expect("fits").expect("a rate");
        assert_eq!(cost, Money::new(1_000_000, COP));
        assert_eq!(ana.holding(END, i64::MAX).await.disposals, sold);

        // Undone whole, and recorded again when it is the person who says so.
        if round == 0 {
            ana.work
                .reject_transfer(left.sequence, arrived.sequence)
                .await
                .expect("reject");
            assert_eq!(ana.settle().await, []);
            let last = ana.work.last_sequence().await.expect("read");
            assert_eq!(
                ana.work.conversions(MONDAY, END, last).await.expect("read"),
                []
            );
            assert_eq!(ana.balance(&pesos).await, -38_000_000);
            assert_eq!(ana.holding(END, i64::MAX).await.disposals, sold);
            ana.work
                .confirm_transfer(left.sequence, arrived.sequence)
                .await
                .expect("confirm");
        }
    }
    ana.work.commit().await.expect("the database takes it");
}

#[tokio::test]
async fn pesos_that_arrive_as_dollars_leave_these_on_their_own_day() {
    let (_container, _admin, store) = start().await;
    record_rates(
        &store,
        &[(MONDAY, "4000"), (TUESDAY, "3800"), (FRIDAY, "3500")],
    )
    .await;
    let mut ana = Books::open(&store, COP).await;
    let wallet = open(&mut ana.work, AccountSubtype::UsdWallet, USD).await;
    let (bank, pesos) = (ana.bank.clone(), ana.unclassified.clone());
    let dollars = open(&mut ana.work, AccountSubtype::Unclassified, USD).await;
    // Spent before the bank dates what they cost.
    ana.unclassified = dollars.clone();
    let arrived = ana.movement(&wallet, MONDAY, 10_000, None).await.sequence;
    ana.movement(&wallet, TUESDAY, -10_000, Some([9; 32])).await;
    ana.unclassified = pesos.clone();
    let left = ana
        .movement(&bank, FRIDAY, -40_500_000, None)
        .await
        .sequence;
    let before = ana.holding(END, i64::MAX).await;
    assert_eq!(before.disposals.len(), 1);
    assert_eq!(
        ana.settle().await,
        [Transfer {
            left,
            arrived,
            certain: false
        }]
    );
    ana.work
        .confirm_transfer(arrived, left)
        .await
        .expect("confirm");
    let last = ana.work.last_sequence().await.expect("read");
    ana.work
        .confirm_transfer(left, arrived)
        .await
        .expect("again");
    assert_eq!(
        ana.work.last_sequence().await.expect("read"),
        last,
        "already theirs"
    );
    assert_eq!(ana.settle().await, []);
    for known in last - 2..=last {
        assert_eq!(ana.holding(END, known).await, before);
    }
    assert_eq!(ana.balance(&pesos).await, 0);
    assert_eq!(ana.balance(&dollars).await, 10_000, "only what was spent");
    assert_eq!(
        ana.held(AccountSubtype::InternalTransferClearing, MONDAY)
            .await,
        -40_500_000
    );
    assert_eq!(
        ana.held(AccountSubtype::InternalTransferClearing, FRIDAY)
            .await,
        0
    );
    ana.work.commit().await.expect("the database takes it");
}

#[tokio::test]
async fn an_exchange_is_put_in_doubt_by_what_is_read_later() {
    let (_container, _admin, store) = start().await;
    record_rates(&store, &[(TUESDAY, "4000")]).await;
    let mut ana = Books::open(&store, USD).await;
    let (wise, dollars) = (ana.bank.clone(), ana.unclassified.clone());
    let bank = open(&mut ana.work, AccountSubtype::BankDeposit, COP).await;
    let pesos = open(&mut ana.work, AccountSubtype::Unclassified, COP).await;
    ana.work
        .identify_account(bank.id, [2; 32])
        .await
        .expect("identify");
    ana.work
        .identify_account(wise.id, [4; 32])
        .await
        .expect("identify");
    ana.unclassified = dollars;
    let left = ana
        .movement(&wise, TUESDAY, -10_000, Some([2; 32]))
        .await
        .sequence;
    ana.unclassified = pesos;
    let arrived = ana
        .movement(&bank, FRIDAY, 38_000_000, Some([4; 32]))
        .await
        .sequence;
    assert_eq!(ana.settle().await, []);
    ana.movement(&bank, FRIDAY, 39_000_000, None).await;
    assert_eq!(
        ana.settle().await,
        [Transfer {
            left,
            arrived,
            certain: false
        }]
    );
}

#[tokio::test]
async fn an_equal_transfer_soon_after_puts_none_in_doubt() {
    let (_container, _admin, store) = start().await;
    let mut ana = Books::open(&store, COP).await;
    ana.work
        .identify_account(ana.nequi.id, NEQUI_PHONE)
        .await
        .expect("identify");
    for _ in 0..2 {
        ana.transfer(Some(NEQUI_PHONE)).await;
        assert_eq!(ana.settle().await, []);
    }
    assert_eq!(ana.unclassified_and_in_transit(MONDAY).await, (0, 1_000));
}
