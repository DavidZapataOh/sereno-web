//! What a person is told about their money, in pesos.

use std::collections::BTreeMap;

use common::{Currency, Money, MoneyError};

use crate::{AccountSubtype, BusinessId};

/// What a person has and owes at the end of a day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    /// In banks, wallets and cash.
    pub money: Money,
    /// Between two of their accounts. Negative when it arrived before the day
    /// it left.
    pub in_transit: Money,
    /// Of `money`, what they keep for something. It can be more than there is.
    pub set_aside: Money,
    pub receivable: Money,
    pub debts: Money,
}

impl Position {
    /// From what each of their accounts holds, already in pesos.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when an amount is not in pesos or does not fit.
    pub fn of(
        balances: impl IntoIterator<Item = (AccountSubtype, Money)>,
    ) -> Result<Self, MoneyError> {
        let zero = Money::new(0, Currency::COP);
        let mut position = Self {
            money: zero,
            in_transit: zero,
            set_aside: zero,
            receivable: zero,
            debts: zero,
        };
        for (subtype, balance) in balances {
            let (total, amount) = match subtype {
                AccountSubtype::BankDeposit | AccountSubtype::UsdWallet | AccountSubtype::Cash => {
                    (&mut position.money, balance)
                }
                AccountSubtype::InternalTransferClearing => (&mut position.in_transit, balance),
                AccountSubtype::PurposeEnvelope => (&mut position.set_aside, balance),
                AccountSubtype::Receivable => (&mut position.receivable, balance),
                AccountSubtype::CreditCard | AccountSubtype::Payable => {
                    (&mut position.debts, balance.checked_neg()?)
                }
                AccountSubtype::OpeningBalance
                | AccountSubtype::Unclassified
                | AccountSubtype::FxTrading
                | AccountSubtype::FxGainLoss
                | AccountSubtype::IncomeCategory
                | AccountSubtype::ExpenseCategory
                | AccountSubtype::Unallocated => continue,
            };
            *total = total.checked_add(amount)?;
        }
        Ok(position)
    }

    /// What they can spend: not what is set aside, nor what is about to leave
    /// because it already arrived elsewhere. Negative when they set aside more
    /// than there is.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when it does not fit.
    pub fn available(&self) -> Result<Money, MoneyError> {
        let leaving = self.in_transit.amount_minor().min(0);
        self.money
            .checked_add(Money::new(leaving, self.in_transit.currency()))?
            .checked_add(self.set_aside.checked_neg()?)
    }

    /// What they would have after paying what they owe.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when it does not fit.
    pub fn net_worth(&self) -> Result<Money, MoneyError> {
        self.money
            .checked_add(self.in_transit)?
            .checked_add(self.receivable)?
            .checked_add(self.debts.checked_neg()?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LineKind {
    Income,
    Expense,
    /// Money that came in and nobody has said why.
    UnclassifiedIn,
    /// Money that left and nobody has said why.
    UnclassifiedOut,
}

/// Part of what a business, or the person when `None`, earned or spent.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResultLine {
    pub business: Option<BusinessId>,
    pub kind: LineKind,
    pub category: Option<String>,
    /// In centavos of peso. Negative when more was given back.
    pub amount_minor: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    pub lines: Vec<ResultLine>,
}

impl Results {
    /// What `business`, or the person when `None`, earned less what it spent,
    /// as far as it is classified.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when it does not fit.
    pub fn profit(&self, business: Option<BusinessId>) -> Result<Money, MoneyError> {
        self.lines
            .iter()
            .filter(|line| line.business == business)
            .try_fold(Money::new(0, Currency::COP), |profit, line| {
                let amount = Money::new(line.amount_minor, Currency::COP);
                match line.kind {
                    LineKind::Income => profit.checked_add(amount),
                    LineKind::Expense => profit.checked_add(amount.checked_neg()?),
                    LineKind::UnclassifiedIn | LineKind::UnclassifiedOut => Ok(profit),
                }
            })
    }
}

/// Money that went from a business to another or, when `None`, to or from the
/// person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Crossing {
    pub from: Option<BusinessId>,
    pub to: Option<BusinessId>,
    pub amount: Money,
}

/// What one movement added to a business or, when `None`, to the person, less
/// what of it they spent or earned: what they were given or gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub of: Option<BusinessId>,
    /// In pesos.
    pub amount: Money,
}

impl Crossing {
    /// Who gave to whom in a movement whose `shares` sum zero.
    ///
    /// # Errors
    /// Returns [`MoneyError`] when an amount does not fit.
    pub fn between(shares: &[Share]) -> Result<Vec<Self>, MoneyError> {
        let (mut received, mut gave): (Vec<_>, Vec<_>) = shares
            .iter()
            .filter(|share| share.amount.amount_minor() != 0)
            .copied()
            .partition(|share| share.amount.amount_minor() > 0);
        let mut crossings = Vec::new();
        while let (Some(to), Some(from)) = (received.last_mut(), gave.last_mut()) {
            let given = from.amount.checked_neg()?;
            let amount = if given.amount_minor() < to.amount.amount_minor() {
                given
            } else {
                to.amount
            };
            crossings.push(Self {
                from: from.of,
                to: to.of,
                amount,
            });
            to.amount = to.amount.checked_add(amount.checked_neg()?)?;
            from.amount = from.amount.checked_add(amount)?;
            if to.amount.amount_minor() == 0 {
                received.pop();
            }
            if from.amount.amount_minor() == 0 {
                gave.pop();
            }
        }
        Ok(crossings)
    }
}

/// `total` shared out in proportion to `parts`, which can have either sign. The
/// last takes what rounding leaves.
///
/// # Errors
/// Returns [`MoneyError::Overflow`] when a share does not fit, or `parts` sum
/// zero.
pub fn share_out(total: i64, parts: &[i64]) -> Result<Vec<i64>, MoneyError> {
    let whole: i128 = parts.iter().copied().map(i128::from).sum();
    if whole == 0 {
        return Err(MoneyError::Overflow);
    }
    let mut left = i128::from(total);
    let mut shares = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let share = if index + 1 == parts.len() {
            left
        } else {
            i128::from(total) * i128::from(*part) / whole
        };
        left -= share;
        shares.push(i64::try_from(share).map_err(|_| MoneyError::Overflow)?);
    }
    Ok(shares)
}

/// Where the money of a deposit came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DepositSource {
    Income,
    /// Another account of the person, or their cash.
    OwnTransfer,
    /// Borrowed, a cash advance of a card included.
    Loan,
    /// What someone owed them.
    Collected,
    /// Given back from a purchase.
    Refund,
    Unclassified,
}

impl DepositSource {
    /// From the account the money came out of. `None` for what was there when
    /// the person opened the account in the ledger.
    #[must_use]
    pub const fn of(giver: AccountSubtype) -> Option<Self> {
        match giver {
            AccountSubtype::IncomeCategory | AccountSubtype::FxGainLoss => Some(Self::Income),
            AccountSubtype::BankDeposit
            | AccountSubtype::UsdWallet
            | AccountSubtype::Cash
            | AccountSubtype::InternalTransferClearing
            | AccountSubtype::FxTrading => Some(Self::OwnTransfer),
            AccountSubtype::CreditCard | AccountSubtype::Payable => Some(Self::Loan),
            AccountSubtype::Receivable => Some(Self::Collected),
            AccountSubtype::ExpenseCategory => Some(Self::Refund),
            AccountSubtype::Unclassified => Some(Self::Unclassified),
            AccountSubtype::OpeningBalance
            | AccountSubtype::PurposeEnvelope
            | AccountSubtype::Unallocated => None,
        }
    }
}

/// Part of a movement: what one account gained or lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub account: AccountSubtype,
    /// The account at the other end, when it is unclassified and was settled
    /// as a transfer.
    pub settled_with: Option<AccountSubtype>,
    pub category: Option<String>,
    pub amount: Money,
}

impl Part {
    fn other_end(&self) -> AccountSubtype {
        self.settled_with.unwrap_or(self.account)
    }
}

/// What banks and card issuers see of a person, whatever it was for. In
/// centavos of peso.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reported {
    /// Everything that came into their bank accounts and dollar wallets, own
    /// transfers included, by where it came from.
    pub deposits: BTreeMap<(AccountSubtype, DepositSource), i64>,
    /// Charged to their cards by what it paid for and its category, interest
    /// and fees included, before refunds and without cash advances.
    pub card_charges: BTreeMap<(AccountSubtype, Option<String>), i64>,
}

impl Reported {
    /// Counts a movement, whose `parts` sum zero in each currency. What came
    /// in is shared out among all it came from, and a charge among all it
    /// paid for.
    ///
    /// # Errors
    /// Those of `in_pesos`, and [`MoneyError`] when an amount does not fit.
    pub fn count<E: From<MoneyError>>(
        &mut self,
        parts: &[Part],
        in_pesos: impl Fn(Money) -> Result<Money, E>,
    ) -> Result<(), E> {
        for part in parts {
            let minor = part.amount.amount_minor();
            let charge = part.account == AccountSubtype::CreditCard && minor < 0;
            let deposit = matches!(
                part.account,
                AccountSubtype::BankDeposit | AccountSubtype::UsdWallet
            ) && minor > 0;
            if !charge && !deposit {
                continue;
            }
            let mut others = other_ends(parts, part.amount.currency())?;
            others.retain(|(_, amount)| amount.signum() == -minor.signum());
            let counts = |end: AccountSubtype| {
                let source = DepositSource::of(end)?;
                let moved =
                    source == DepositSource::OwnTransfer || end == AccountSubtype::CreditCard;
                (deposit || !moved).then_some(source)
            };
            // What does not count needs no rate.
            if others
                .iter()
                .all(|(other, _)| counts(other.other_end()).is_none())
            {
                continue;
            }
            let weights: Vec<_> = others.iter().map(|(_, amount)| *amount).collect();
            let value = in_pesos(part.amount)?.amount_minor();
            for ((other, _), share) in others.iter().zip(share_out(value, &weights)?) {
                let end = other.other_end();
                let Some(source) = counts(end) else {
                    continue;
                };
                let total = if deposit {
                    self.deposits.entry((part.account, source)).or_default()
                } else {
                    let what = (end, other.category.clone());
                    self.card_charges.entry(what).or_default()
                };
                *total = total
                    .checked_add(share.checked_abs().ok_or(MoneyError::Overflow)?)
                    .ok_or(MoneyError::Overflow)?;
            }
        }
        Ok(())
    }
}

/// The `parts` in `currency`. What was exchanged is told by what is at the
/// other end of the exchange, worth what was given for it.
fn other_ends(parts: &[Part], currency: Currency) -> Result<Vec<(&Part, i64)>, MoneyError> {
    let (trading, others): (Vec<_>, Vec<_>) = parts
        .iter()
        .partition(|part| part.account == AccountSubtype::FxTrading);
    let (same, foreign): (Vec<_>, Vec<_>) = others
        .into_iter()
        .partition(|part| part.amount.currency() == currency);
    let mut ends: Vec<_> = same
        .into_iter()
        .map(|part| (part, part.amount.amount_minor()))
        .collect();
    let trading = trading
        .into_iter()
        .filter(|part| part.amount.currency() == currency);
    let mut exchanged = 0_i64;
    let mut exchange = None;
    for part in trading {
        exchanged = exchanged
            .checked_add(part.amount.amount_minor())
            .ok_or(MoneyError::Overflow)?;
        exchange = Some(part);
    }
    let amounts: Vec<_> = foreign
        .iter()
        .map(|part| part.amount.amount_minor())
        .collect();
    if amounts.iter().copied().map(i128::from).sum::<i128>() != 0 {
        ends.extend(foreign.into_iter().zip(share_out(exchanged, &amounts)?));
    } else if let Some(part) = exchange {
        ends.push((part, exchanged));
    }
    Ok(ends)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_account_counts_where_it_belongs() {
        let balances = [
            (AccountSubtype::BankDeposit, 1),
            (AccountSubtype::UsdWallet, 10),
            (AccountSubtype::Cash, 100),
            (AccountSubtype::InternalTransferClearing, 1_000),
            (AccountSubtype::PurposeEnvelope, 211),
            (AccountSubtype::Unallocated, -211),
            (AccountSubtype::Receivable, 10_000),
            (AccountSubtype::CreditCard, -20_000),
            (AccountSubtype::Payable, -200_000),
            (AccountSubtype::OpeningBalance, -5),
            (AccountSubtype::Unclassified, -5),
            (AccountSubtype::FxTrading, -5),
            (AccountSubtype::FxGainLoss, -5),
            (AccountSubtype::IncomeCategory, -5),
            (AccountSubtype::ExpenseCategory, 5),
        ];
        let pesos = |amount| Money::new(amount, Currency::COP);
        let position =
            Position::of(balances.map(|(subtype, amount)| (subtype, pesos(amount)))).expect("fits");
        assert_eq!(
            position,
            Position {
                money: pesos(111),
                in_transit: pesos(1_000),
                set_aside: pesos(211),
                receivable: pesos(10_000),
                debts: pesos(220_000),
            }
        );
        assert_eq!(position.available(), Ok(pesos(-100)));
        assert_eq!(position.net_worth(), Ok(pesos(-208_889)));
        // It arrived in one account and has not left the other yet.
        let early = Position {
            in_transit: pesos(-50),
            ..position
        };
        assert_eq!(early.available(), Ok(pesos(-150)));
        let dollars = [(AccountSubtype::Cash, Money::new(1, Currency::USD))];
        assert!(Position::of(dollars).is_err());
    }

    #[test]
    fn what_some_gave_is_what_others_received() {
        let business = [1, 2].map(|id| Some(BusinessId::from_uuid(uuid::Uuid::from_u128(id))));
        let share = |of, amount| Share {
            of,
            amount: Money::new(amount, Currency::COP),
        };
        let shares = [
            share(None, 70),
            share(business[0], -50),
            share(business[1], -20),
        ];
        let told: Vec<_> = Crossing::between(&shares)
            .expect("fits")
            .iter()
            .map(|each| (each.from, each.to, each.amount.amount_minor()))
            .collect();
        assert_eq!(told, [(business[1], None, 20), (business[0], None, 50)]);
        assert_eq!(Crossing::between(&[share(None, 0)]), Ok(vec![]));
    }

    #[test]
    fn what_is_shared_out_is_all_of_it() {
        assert_eq!(
            share_out(-380_000, &[-60, -40]),
            Ok(vec![-228_000, -152_000])
        );
        assert_eq!(share_out(-380_000, &[-100, 2]), Ok(vec![-387_755, 7_755]));
        assert_eq!(share_out(10, &[1, 1, 1]), Ok(vec![3, 3, 4]));
        assert_eq!(share_out(10, &[1, -1]), Err(MoneyError::Overflow));
    }

    fn reported(parts: &[(AccountSubtype, i64, Currency)]) -> Reported {
        let parts: Vec<_> = parts
            .iter()
            .map(|(account, amount, currency)| Part {
                account: *account,
                settled_with: None,
                category: Some(account.as_str().to_owned()),
                amount: Money::new(*amount, *currency),
            })
            .collect();
        let mut reported = Reported::default();
        let at_4_000 = |amount: Money| match amount.currency() {
            Currency::COP => Ok::<_, MoneyError>(amount),
            Currency::USD => Ok(Money::new(amount.amount_minor() * 4_000, Currency::COP)),
        };
        reported.count(&parts, at_4_000).expect("fits");
        reported
    }

    #[test]
    fn a_deposit_is_shared_out_among_all_it_came_from() {
        use AccountSubtype::{
            BankDeposit, Cash, ExpenseCategory, IncomeCategory, Payable, UsdWallet,
        };
        use Currency::{COP, USD};
        let deposits = |parts: &[_]| {
            let told = reported(parts).deposits;
            told.into_iter()
                .map(|((_, source), amount)| (source, amount))
                .collect::<Vec<_>>()
        };
        let several = [
            (BankDeposit, 1_000, COP),
            (IncomeCategory, -300, COP),
            (Payable, -400, COP),
            (IncomeCategory, -300, COP),
        ];
        let told = [(DepositSource::Income, 600), (DepositSource::Loan, 400)];
        assert_eq!(deposits(&several), told);
        let also_cash = [
            (Cash, 900, COP),
            (BankDeposit, 100, COP),
            (IncomeCategory, -600, COP),
            (Payable, -400, COP),
        ];
        let told = [(DepositSource::Income, 60), (DepositSource::Loan, 40)];
        assert_eq!(deposits(&also_cash), told);
        let two_currencies = [
            (BankDeposit, 1_000, COP),
            (Payable, -1_000, COP),
            (UsdWallet, 100, USD),
            (IncomeCategory, -100, USD),
        ];
        let told = [
            (DepositSource::Loan, 1_000),
            (DepositSource::Income, 400_000),
        ];
        assert_eq!(deposits(&two_currencies), told);
        // A client pays in dollars what arrives in pesos, with a bonus.
        let exchanged = [
            (IncomeCategory, -102, USD),
            (ExpenseCategory, 2, USD),
            (AccountSubtype::FxTrading, 100, USD),
            (AccountSubtype::FxTrading, -380_000, COP),
            (Payable, -1_000, COP),
            (BankDeposit, 381_000, COP),
        ];
        let told = [(DepositSource::Income, 380_020), (DepositSource::Loan, 980)];
        assert_eq!(deposits(&exchanged), told);
    }

    #[test]
    fn an_exchange_with_nothing_at_its_other_end_is_an_own_transfer() {
        use AccountSubtype::{BankDeposit, ExpenseCategory, FxTrading, UsdWallet};
        use Currency::{COP, USD};
        let own = |amount| BTreeMap::from([((BankDeposit, DepositSource::OwnTransfer), amount)]);
        let alone = [(BankDeposit, 500, COP), (FxTrading, -500, COP)];
        assert_eq!(reported(&alone).deposits, own(500));
        let and_back = [
            (UsdWallet, -100, USD),
            (FxTrading, 100, USD),
            (FxTrading, -380_000, COP),
            (BankDeposit, 380_000, COP),
            (UsdWallet, 50, USD),
            (FxTrading, -50, USD),
            (FxTrading, 195_000, COP),
            (BankDeposit, -195_000, COP),
        ];
        let told = reported(&and_back).deposits;
        assert_eq!(told[&(BankDeposit, DepositSource::OwnTransfer)], 380_000);
        let to_spend = [
            (UsdWallet, -100, USD),
            (FxTrading, 100, USD),
            (FxTrading, -380_000, COP),
            (BankDeposit, 380_000, COP),
            (ExpenseCategory, 50, USD),
            (FxTrading, -50, USD),
            (FxTrading, 195_000, COP),
            (BankDeposit, -195_000, COP),
        ];
        assert_eq!(reported(&to_spend).deposits, own(380_000));
    }

    #[test]
    fn a_charge_is_told_by_what_it_paid_for() {
        use AccountSubtype::{Cash, CreditCard, ExpenseCategory, FxTrading, Payable};
        use Currency::{COP, USD};
        let charges = |parts: &[_]| {
            reported(parts)
                .card_charges
                .into_iter()
                .map(|((end, _), amount)| (end, amount))
                .collect::<Vec<_>>()
        };
        let with_advance = [
            (CreditCard, -520, COP),
            (ExpenseCategory, 320, COP),
            (Cash, 200, COP),
        ];
        assert_eq!(charges(&with_advance), [(ExpenseCategory, 320)]);
        let debt = [(CreditCard, -300, COP), (Payable, 300, COP)];
        assert_eq!(charges(&debt), [(Payable, 300)]);
        assert_eq!(
            charges(&[(CreditCard, -300, COP), (CreditCard, 300, COP)]),
            []
        );
        let abroad = [
            (CreditCard, -400_000, COP),
            (FxTrading, 400_000, COP),
            (FxTrading, -100, USD),
            (ExpenseCategory, 100, USD),
        ];
        assert_eq!(charges(&abroad), [(ExpenseCategory, 400_000)]);
    }
}
