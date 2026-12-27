//! Finds the transfers between a person's own accounts among what came in
//! and what left, so that neither is taken for income or spending.

use std::collections::{BTreeMap, BTreeSet};

use common::Money;
use time::{Date, Duration};

use crate::{AccountId, Rate};

/// Days a transfer may take to arrive: three business days and a long weekend.
const ARRIVES_WITHIN: i64 = 7;
/// Days its arrival may be dated before it left: a wallet dates it at once,
/// a bank on its next business day.
const DATED_BEFORE: i64 = 4;

/// What the source of a movement says of its other side, by its number, phone
/// or key. A name says nothing: others share it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherSide {
    Unknown,
    /// One of these accounts of the person: several may share a phone.
    Own(Vec<AccountId>),
    /// None of the accounts they said are theirs.
    Other,
}

/// Money that came into one of the person's accounts (positive) or left it
/// (negative), not classified yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leg {
    pub sequence: i64,
    pub account: AccountId,
    pub day: Date,
    pub amount: Money,
    pub other_side: OtherSide,
}

/// Two legs of one transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transfer {
    pub left: i64,
    pub arrived: i64,
    /// There is no other way to explain the two. Otherwise they only look
    /// like a transfer: ask the person.
    pub certain: bool,
}

/// A pair that the person said is not a transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub left: Leg,
    pub arrived: Leg,
}

impl Rejected {
    /// Perhaps the same movements: a source read again numbers them anew and
    /// may correct their days.
    fn looks_like(&self, left: &Leg, arrived: &Leg) -> bool {
        let same = |one: &Leg, other: &Leg| {
            (one.account, one.amount) == (other.account, other.amount)
                && (one.day - other.day).whole_days().abs() <= ARRIVES_WITHIN
        };
        same(&self.left, left) && same(&self.arrived, arrived)
    }
}

/// How well two legs go together, from the least.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Link {
    /// Nothing but the amount and the days.
    Possible,
    /// One gives the account of the other, and the other does not deny it.
    Given,
    /// Each gives the account of the other.
    Mutual,
}

fn link(left: &Leg, arrived: &Leg, rejected: &[Rejected]) -> Option<Link> {
    let days = (arrived.day - left.day).whole_days();
    if left.account == arrived.account || !(-DATED_BEFORE..=ARRIVES_WITHIN).contains(&days) {
        return None;
    }
    let mut link = Link::Possible;
    let mut denied = false;
    for (one, other) in [(left, arrived), (arrived, left)] {
        match &one.other_side {
            OtherSide::Own(accounts) if accounts.contains(&other.account) => {
                link = if link == Link::Given {
                    Link::Mutual
                } else {
                    Link::Given
                };
            }
            OtherSide::Own(_) => return None,
            // It may be an account of theirs that they have not told of.
            OtherSide::Other => denied = true,
            OtherSide::Unknown => {}
        }
    }
    let pair = |each: &Rejected| (each.left.sequence, each.arrived.sequence);
    if rejected
        .iter()
        .any(|each| pair(each) == (left.sequence, arrived.sequence))
    {
        return None;
    }
    denied |= rejected.iter().any(|each| each.looks_like(left, arrived));
    Some(if denied { Link::Possible } else { link })
}

/// Pairs `legs` of the same amount, and those whose currencies differ and
/// whose amounts are worth about the same at the official rate, in `rates`, of
/// the day either moved. Each is in one transfer at most, and the order
/// given does not matter.
///
/// A pair is certain when one side gives the other and neither goes with
/// anything else. Several equal transfers are too, when all of them give their
/// other side and as many left as arrived: which is which changes nothing.
/// Amounts that are only close say much less, so between currencies each side
/// has to give the other.
#[must_use]
pub fn find_transfers(
    legs: &[Leg],
    rates: &BTreeMap<Date, Rate>,
    rejected: &[Rejected],
) -> Vec<Transfer> {
    let mut by_amount: BTreeMap<_, Vec<&Leg>> = BTreeMap::new();
    for leg in legs {
        let amount = leg.amount.amount_minor();
        let key = (leg.amount.currency().to_string(), amount.unsigned_abs());
        by_amount.entry(key).or_default().push(leg);
    }
    let mut transfers = Vec::new();
    for legs in by_amount.into_values() {
        let link = |left: &Leg, arrived: &Leg| link(left, arrived, rejected);
        transfers.extend(pair(legs, link, |group| {
            group.iter().all(|(.., link)| *link >= Link::Given)
        }));
    }
    if !rates.is_empty() {
        let used = |only_certain: bool| -> BTreeSet<i64> {
            let used = transfers
                .iter()
                .filter(|each| each.certain || !only_certain);
            used.flat_map(|each| [each.left, each.arrived]).collect()
        };
        let (certain, paired) = (used(true), used(false));
        // What is only asked about above may be half of an exchange as well.
        let others = legs.iter().filter(|leg| !certain.contains(&leg.sequence));
        let link = |left: &Leg, arrived: &Leg| {
            worth_the_same(left, arrived, rates)
                .then(|| link(left, arrived, rejected))
                .flatten()
        };
        let mut exchanges = pair(others.collect(), link, |group| {
            matches!(group, [(.., Link::Mutual)])
        });
        exchanges.retain(|each| !paired.contains(&each.left) && !paired.contains(&each.arrived));
        transfers.extend(exchanges);
    }
    transfers.sort_by_key(|transfer| (transfer.left, transfer.arrived));
    transfers
}

/// Whether one was exchanged for the other: for at most a tenth less than at
/// the official rate of the day either moved, or 3 % more, since nobody pays
/// the official rate exactly and it changes during the day.
fn worth_the_same(left: &Leg, arrived: &Leg, rates: &BTreeMap<Date, Rate>) -> bool {
    if left.amount.currency() == arrived.amount.currency() {
        return false;
    }
    let value = |leg: &Leg, rate: &Rate| {
        let amount = if leg.amount.currency() == rate.quote {
            leg.amount
        } else {
            rate.convert(leg.amount).ok()?
        };
        Some(i128::from(amount.amount_minor()).abs())
    };
    [left.day, arrived.day].iter().any(|day| {
        rates
            .get(day)
            .and_then(|rate| value(left, rate).zip(value(arrived, rate)))
            .is_some_and(|(gave, got)| (gave * 90..=gave * 103).contains(&(got * 100)))
    })
}

/// Pairs what `link` says goes together. Those of a group, legs linked to one
/// another and to nothing else, are certain when all have a pair and `certain`
/// says so.
fn pair(
    mut legs: Vec<&Leg>,
    link: impl Fn(&Leg, &Leg) -> Option<Link>,
    certain: impl Fn(&[Linked]) -> bool,
) -> Vec<Transfer> {
    legs.sort_by_key(|leg| (leg.day, leg.sequence));
    let (arrivals, departures): (Vec<&Leg>, Vec<&Leg>) = legs
        .into_iter()
        .partition(|leg| leg.amount.amount_minor() > 0);
    let mut links: Vec<Linked> = Vec::new();
    for (at, arrived) in arrivals.iter().enumerate() {
        let days = |left: &Leg| (arrived.day - left.day).whole_days();
        let first = departures.partition_point(|left| days(left) > ARRIVES_WITHIN);
        let near = departures[first..]
            .iter()
            .take_while(|left| days(left) >= -DATED_BEFORE);
        for (from, left) in near.enumerate() {
            links.extend(link(left, arrived).map(|link| (first + from, at, link)));
        }
    }
    let mut transfers = Vec::new();
    for group in groups(links, departures.len()) {
        let (mut left, mut arrived) = (BTreeSet::new(), BTreeSet::new());
        let mut pairs = Vec::new();
        for link in [Link::Mutual, Link::Given, Link::Possible] {
            pairs.extend(pair_up(&group, link, &mut left, &mut arrived));
        }
        let all_paired = group
            .iter()
            .all(|(from, at, _)| left.contains(from) && arrived.contains(at));
        let certain = all_paired && certain(&group);
        transfers.extend(pairs.into_iter().map(|(from, at)| Transfer {
            left: departures[from].sequence,
            arrived: arrivals[at].sequence,
            certain,
        }));
    }
    transfers
}

/// Of the transfers `recorded` as certain, from what left and what arrived,
/// those that something in `legs` could be half of instead: it was read later.
#[must_use]
pub fn doubtful_transfers(
    recorded: &[(Leg, Leg)],
    legs: &[Leg],
    rates: &BTreeMap<Date, Rate>,
    rejected: &[Rejected],
) -> Vec<Transfer> {
    let mut by_day: BTreeMap<Date, Vec<&Leg>> = BTreeMap::new();
    for leg in legs {
        by_day.entry(leg.day).or_default().push(leg);
    }
    // An amount that is only close says nothing against one that is equal.
    let fits = |left: &Leg, arrived: &Leg, close: bool| {
        let equal = left.amount.checked_neg() == Ok(arrived.amount);
        (equal || close && worth_the_same(left, arrived, rates))
            && link(left, arrived, rejected) >= Some(Link::Given)
    };
    let near = |day: Date, before: i64, after: i64| {
        let days =
            day.saturating_sub(Duration::days(before))..=day.saturating_add(Duration::days(after));
        by_day.range(days).flat_map(|(_, legs)| legs)
    };
    recorded
        .iter()
        .filter(|(left, arrived)| {
            let close = left.amount.currency() != arrived.amount.currency();
            near(arrived.day, ARRIVES_WITHIN, DATED_BEFORE)
                .any(|other| other.amount.amount_minor() < 0 && fits(other, arrived, close))
                || near(left.day, DATED_BEFORE, ARRIVES_WITHIN)
                    .any(|other| other.amount.amount_minor() > 0 && fits(left, other, close))
        })
        .map(|(left, arrived)| Transfer {
            left: left.sequence,
            arrived: arrived.sequence,
            certain: false,
        })
        .collect()
}

/// A departure, an arrival and how well they go together.
type Linked = (usize, usize, Link);

/// Splits `links` into those that share legs, directly or through others.
/// Each group keeps their order.
fn groups(links: Vec<Linked>, departures: usize) -> Vec<Vec<Linked>> {
    fn first(joined: &[usize], mut from: usize) -> usize {
        while joined[from] != from {
            from = joined[from];
        }
        from
    }
    // Each departure points to an earlier one of its group, the first to itself.
    let mut joined: Vec<usize> = (0..departures).collect();
    for pair in links.windows(2) {
        let [(one, at, _), (other, also_at, _)] = pair else {
            continue;
        };
        if at == also_at {
            let (one, other) = (first(&joined, *one), first(&joined, *other));
            joined[one.max(other)] = one.min(other);
        }
    }
    let mut groups: BTreeMap<usize, Vec<Linked>> = BTreeMap::new();
    for link in links {
        groups.entry(first(&joined, link.0)).or_default().push(link);
    }
    groups.into_values().collect()
}

/// Gives each arrival, from the first, the first departure still free: taking
/// a later one could leave the first without a pair.
fn pair_up(
    links: &[Linked],
    only: Link,
    left: &mut BTreeSet<usize>,
    arrived: &mut BTreeSet<usize>,
) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for &(from, at, link) in links {
        if link == only && !left.contains(&from) && !arrived.contains(&at) {
            left.insert(from);
            arrived.insert(at);
            pairs.push((from, at));
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use common::Currency::{COP, USD};
    use proptest::prelude::*;
    use time::macros::date;
    use uuid::Uuid;

    use super::*;

    const MONDAY: Date = date!(2026 - 03 - 02);
    const BANK: u128 = 1;
    const NEQUI: u128 = 2;
    const NU: u128 = 3;
    const STRANGER: u128 = 9;

    fn rate(day: i64, value: &str) -> (Date, Rate) {
        let day = MONDAY + Duration::days(day);
        let value = value.parse().expect("a rate");
        (
            day,
            Rate {
                base: USD,
                quote: COP,
                day,
                value,
            },
        )
    }

    fn id(account: u128) -> AccountId {
        AccountId::from_uuid(Uuid::from_u128(account))
    }

    fn leg(sequence: i64, account: u128, day: i64, amount: i64, other: Option<u128>) -> Leg {
        Leg {
            sequence,
            account: id(account),
            day: MONDAY + Duration::days(day),
            amount: Money::new(amount, COP),
            other_side: other.map_or(OtherSide::Unknown, |other| match other {
                STRANGER => OtherSide::Other,
                own => OtherSide::Own(vec![id(own)]),
            }),
        }
    }

    fn found(legs: &[Leg]) -> Vec<(i64, i64, bool)> {
        let told = |found: Transfer| (found.left, found.arrived, found.certain);
        find_transfers(legs, &BTreeMap::new(), &[])
            .into_iter()
            .map(told)
            .collect()
    }

    #[test]
    fn a_transfer_is_certain_when_a_side_gives_the_account_of_the_other() {
        for (left, arrived) in [
            (Some(NEQUI), None),
            (None, Some(BANK)),
            (Some(NEQUI), Some(BANK)),
        ] {
            let legs = [leg(1, BANK, 0, -500, left), leg(2, NEQUI, 0, 500, arrived)];
            assert_eq!(found(&legs), [(1, 2, true)]);
        }
        let silent = [leg(1, BANK, 0, -500, None), leg(2, NEQUI, 0, 500, None)];
        assert_eq!(found(&silent), [(1, 2, false)]);
    }

    #[test]
    fn what_a_side_denies_is_not_a_transfer() {
        let cases = [
            [leg(1, BANK, 0, -500, Some(NU)), leg(2, NEQUI, 0, 500, None)],
            [
                leg(1, BANK, 0, -500, Some(NEQUI)),
                leg(2, NEQUI, 0, 500, Some(NU)),
            ],
            [leg(1, BANK, 0, -500, None), leg(2, BANK, 0, 500, None)],
            [
                leg(1, BANK, 0, -500, Some(NEQUI)),
                leg(2, NEQUI, 0, 499, Some(BANK)),
            ],
            [leg(1, BANK, 0, -500, None), leg(2, NEQUI, 0, -500, None)],
        ];
        for legs in cases {
            assert_eq!(found(&legs), [], "{legs:?}");
        }
        let mut dollars = [leg(1, BANK, 0, -500, None), leg(2, NEQUI, 0, 500, None)];
        dollars[1].amount = Money::new(500, USD);
        assert_eq!(found(&dollars), []);
    }

    #[test]
    fn it_may_arrive_later_or_be_dated_a_little_before() {
        for (days, transfer) in [(-5, false), (-4, true), (0, true), (7, true), (8, false)] {
            let legs = [
                leg(1, BANK, 10, -500, Some(NEQUI)),
                leg(2, NEQUI, 10 + days, 500, None),
            ];
            assert_eq!(found(&legs).len(), usize::from(transfer), "{days} days");
        }
    }

    #[test]
    fn a_side_that_gives_someone_else_is_never_certain() {
        for (left, arrived) in [(NEQUI, STRANGER), (STRANGER, BANK)] {
            let legs = [
                leg(1, BANK, 0, -500, Some(left)),
                leg(2, NEQUI, 0, 500, Some(arrived)),
            ];
            assert_eq!(found(&legs), [(1, 2, false)]);
        }
    }

    #[test]
    fn what_may_be_explained_otherwise_is_asked() {
        // A purchase and the transfer, or the transfer and a payment received.
        let purchase = [
            leg(1, BANK, 0, -500, None),
            leg(2, BANK, 4, -500, None),
            leg(3, NEQUI, 4, 500, Some(BANK)),
        ];
        assert_eq!(found(&purchase), [(1, 3, false)]);
        let income = [
            leg(1, BANK, 0, -500, Some(NEQUI)),
            leg(2, NEQUI, 1, 500, None),
            leg(3, NEQUI, 2, 500, None),
        ];
        assert_eq!(found(&income), [(1, 2, false)]);
        let both = [
            leg(1, BANK, 0, -500, None),
            leg(2, BANK, 1, -500, Some(NEQUI)),
            leg(3, NEQUI, 1, 500, Some(BANK)),
            leg(4, NEQUI, 2, 500, None),
        ];
        assert_eq!(found(&both), [(1, 4, false), (2, 3, false)]);
        let given_first = [
            leg(1, NU, 0, -500, None),
            leg(2, BANK, 1, -500, Some(NEQUI)),
            leg(3, NEQUI, 1, 500, None),
        ];
        assert_eq!(found(&given_first), [(2, 3, false)]);
    }

    #[test]
    fn a_phone_of_two_wallets_gives_the_one_where_it_arrived() {
        let mut left = leg(1, BANK, 0, -500, None);
        left.other_side = OtherSide::Own(vec![id(NEQUI), id(NU)]);
        assert_eq!(found(&[left, leg(2, NU, 0, 500, None)]), [(1, 2, true)]);
    }

    #[test]
    fn a_rejected_pair_is_not_told_again_nor_certain_if_read_anew() {
        let legs = [
            leg(1, BANK, 0, -500, Some(NEQUI)),
            leg(2, NEQUI, 0, 500, None),
        ];
        let [left, arrived] = legs.clone();
        let rejected = [Rejected { left, arrived }];
        assert_eq!(find_transfers(&legs, &BTreeMap::new(), &rejected), []);
        let mut anew = legs;
        anew[0].sequence = 3;
        let asked = Transfer {
            left: 3,
            arrived: 2,
            certain: false,
        };
        assert_eq!(find_transfers(&anew, &BTreeMap::new(), &rejected), [asked]);
        anew[0].day += Duration::days(3);
        anew[1].day += Duration::days(3);
        assert_eq!(
            find_transfers(&anew, &BTreeMap::new(), &rejected),
            [asked],
            "its day corrected"
        );
        anew[0].day += Duration::days(30);
        anew[1].day += Duration::days(30);
        assert!(
            find_transfers(&anew, &BTreeMap::new(), &rejected)[0].certain,
            "another month's"
        );
    }

    #[test]
    fn a_recorded_transfer_is_doubted_when_another_half_fits_as_well() {
        let purchase = leg(1, BANK, 0, -500, None);
        let arrived = leg(2, NEQUI, 4, 500, Some(BANK));
        let recorded = [(purchase, arrived)];
        let doubts = |leg| doubtful_transfers(&recorded, &[leg], &BTreeMap::new(), &[]);
        let asked = Transfer {
            left: 1,
            arrived: 2,
            certain: false,
        };
        assert_eq!(doubts(leg(3, BANK, 4, -500, None)), [asked]);
        for unrelated in [
            leg(3, BANK, 4, -501, None),
            leg(3, NU, 4, -500, None),
            leg(3, BANK, 9, -500, None),
            leg(3, NEQUI, 4, 500, None),
        ] {
            assert_eq!(doubts(unrelated), []);
        }
        let recorded = [(
            leg(1, BANK, 0, -500, Some(NEQUI)),
            leg(2, NEQUI, 1, 500, None),
        )];
        let income_first = doubtful_transfers(
            &recorded,
            &[leg(3, NEQUI, 2, 500, None)],
            &BTreeMap::new(),
            &[],
        );
        assert_eq!(income_first, [asked]);
    }

    #[test]
    fn dollars_that_arrive_as_pesos_are_told_by_the_official_rate() {
        // 100 dollars at 4,000 are 400,000 pesos: 40,000,000 centavos.
        let rates = BTreeMap::from([rate(0, "4000")]);
        let dollars = |sequence, account, day, cents, other| Leg {
            amount: Money::new(cents, USD),
            ..leg(sequence, account, day, 1, other)
        };
        let wise = |sequence, day, other| dollars(sequence, NU, day, -10_000, other);
        let sold = |centavos, day| [wise(1, 0, None), leg(2, BANK, day, centavos, None)];
        let bought = |centavos: i64| {
            [
                leg(1, BANK, 1, -centavos, None),
                dollars(2, NU, 0, 10_000, None),
            ]
        };
        let asked = [Transfer {
            left: 1,
            arrived: 2,
            certain: false,
        }];
        for (legs, fits) in [
            (sold(36_000_000, 1), true),
            (sold(41_200_000, 1), true),
            (sold(35_999_999, 1), false),
            (sold(41_200_001, 1), false),
            (sold(39_000_000, 8), false),
            (bought(41_000_000), true),
            (bought(44_444_445), false),
            (bought(38_000_000), false),
        ] {
            let found = find_transfers(&legs, &rates, &[]);
            assert_eq!(found, if fits { &asked[..] } else { &[] }, "{legs:?}");
        }
        // The rate of either day will do, and none other.
        for (day, found) in [(1, &asked[..]), (2, &[])] {
            let rates = BTreeMap::from([rate(day, "4000")]);
            assert_eq!(find_transfers(&sold(39_000_000, 1), &rates, &[]), found);
        }
    }

    #[test]
    fn an_exchange_is_certain_only_when_each_side_gives_the_other() {
        let rates = BTreeMap::from([rate(0, "4000"), rate(1, "4000")]);
        let wise = |sequence, day, other| Leg {
            amount: Money::new(-10_000, USD),
            ..leg(sequence, NU, day, -1, other)
        };
        let bank = |sequence, centavos, other| leg(sequence, BANK, 1, centavos, other);
        let certain = |legs: &[Leg]| {
            let found = find_transfers(legs, &rates, &[]);
            assert_eq!((found[0].left, found[0].arrived), (1, 2));
            found[0].certain
        };
        let mutual = [wise(1, 0, Some(BANK)), bank(2, 39_000_000, Some(NU))];
        assert!(certain(&mutual));
        assert!(!certain(&[
            wise(1, 0, Some(BANK)),
            bank(2, 39_000_000, None)
        ]));
        assert!(!certain(&[wise(1, 0, None), bank(2, 39_000_000, Some(NU))]));
        // Two exchanges: which is which changes their rates.
        let two = [wise(3, 1, Some(BANK)), bank(4, 38_000_000, Some(NU))];
        assert!(!certain(&[mutual.clone(), two].concat()));

        // The true arrival is also what a purchase may have been.
        let purchase = [
            wise(1, 0, Some(BANK)),
            leg(2, NEQUI, 0, -39_000_000, None),
            bank(3, 39_000_000, None),
            bank(4, 38_500_000, Some(NU)),
        ];
        let asked = [(1, 4), (2, 3)].map(|(left, arrived)| Transfer {
            left,
            arrived,
            certain: false,
        });
        assert_eq!(find_transfers(&purchase, &rates, &[]), asked);

        let [left, arrived] = mutual;
        let recorded = [(left, arrived)];
        let doubts = |leg| doubtful_transfers(&recorded, &[leg], &rates, &[]).len();
        assert_eq!(doubts(bank(3, 38_000_000, None)), 1);
        assert_eq!(doubts(bank(3, 30_000_000, None)), 0);
        assert_eq!(doubts(wise(3, 1, None)), 1);
        assert_eq!(
            doubts(leg(3, NEQUI, 0, -39_000_000, Some(BANK))),
            0,
            "the bank gives Wise"
        );
        let equal = [(
            leg(1, NEQUI, 0, -39_000_000, Some(BANK)),
            bank(2, 39_000_000, None),
        )];
        let close = wise(3, 0, Some(BANK));
        assert_eq!(doubtful_transfers(&equal, &[close], &rates, &[]), []);
        let one_sided = [(wise(1, 0, Some(BANK)), bank(2, 39_000_000, None))];
        let exact = leg(3, NEQUI, 0, -39_000_000, Some(BANK));
        assert_eq!(
            doubtful_transfers(&one_sided, &[exact], &rates, &[]).len(),
            1
        );
    }

    #[test]
    fn equal_transfers_are_certain_when_none_is_left_out() {
        let legs = [
            leg(1, BANK, 0, -500, Some(NEQUI)),
            leg(2, BANK, 7, -500, Some(NEQUI)),
            leg(3, NEQUI, 7, 500, None),
            leg(4, NEQUI, 8, 500, None),
        ];
        assert_eq!(found(&legs), [(1, 3, true), (2, 4, true)]);
        assert_eq!(found(&legs[..3]), [(1, 3, false)]);
    }

    fn any_legs() -> impl Strategy<Value = Vec<Leg>> {
        let other = prop::option::of(prop::sample::select(vec![BANK, NEQUI, NU, STRANGER]));
        let one = (
            1..4_u128,
            0..20_i64,
            prop::bool::ANY,
            1..3_i64,
            other,
            prop::bool::ANY,
        );
        prop::collection::vec(one, 0..12).prop_map(|legs| {
            let each = legs.into_iter().zip(1..);
            each.map(
                |((account, day, arrives, amount, other, dollars), sequence)| {
                    let currency = if dollars { USD } else { COP };
                    let amount = if arrives { amount } else { -amount };
                    Leg {
                        amount: Money::new(amount, currency),
                        ..leg(sequence, account, day, 1, other)
                    }
                },
            )
            .collect()
        })
    }

    proptest! {
        #[test]
        fn each_leg_is_used_once_and_the_order_does_not_matter(legs in any_legs(), turn in 0..12_usize) {
            // One for one, so that dollars and pesos go together too.
            let rates: BTreeMap<_, _> = (-30..60).map(|day| rate(day, "1")).collect();
            let transfers = find_transfers(&legs, &rates, &[]);
            let mut used: Vec<_> = transfers.iter().flat_map(|each| [each.left, each.arrived]).collect();
            used.sort_unstable();
            let count = used.len();
            used.dedup();
            prop_assert_eq!(used.len(), count);
            for each in &transfers {
                let of = |sequence| legs.iter().find(|leg| leg.sequence == sequence).expect("given");
                let (left, arrived) = (of(each.left), of(each.arrived));
                prop_assert_eq!(left.amount.amount_minor(), -arrived.amount.amount_minor());
                prop_assert!(left.account != arrived.account);
            }
            let mut turned = legs.clone();
            turned.rotate_left(turn.min(legs.len()));
            prop_assert_eq!(find_transfers(&turned, &rates, &[]), transfers);
        }

        /// Between two accounts, no pairing finds more transfers.
        #[test]
        fn as_many_are_found_as_there_can_be(
            left in prop::collection::vec(0..25_i64, 0..6),
            arrived in prop::collection::vec(0..25_i64, 0..6),
        ) {
            fn most(left: &[i64], arrived: &[i64]) -> usize {
                let Some((first, rest)) = left.split_first() else { return 0 };
                let mut best = most(rest, arrived);
                for (index, day) in arrived.iter().enumerate() {
                    if (-4..=7).contains(&(day - first)) {
                        let mut others = arrived.to_vec();
                        others.remove(index);
                        best = best.max(1 + most(rest, &others));
                    }
                }
                best
            }
            let departures = left.iter().zip(1..).map(|(&day, n)| leg(n, BANK, day, -500, Some(NEQUI)));
            let arrivals = arrived.iter().zip(101..).map(|(&day, n)| leg(n, NEQUI, day, 500, None));
            let legs: Vec<_> = departures.chain(arrivals).collect();
            prop_assert_eq!(find_transfers(&legs, &BTreeMap::new(), &[]).len(), most(&left, &arrived));
        }
    }
}
