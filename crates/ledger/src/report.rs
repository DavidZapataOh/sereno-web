//! What a person is told about their money, in pesos.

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
}
