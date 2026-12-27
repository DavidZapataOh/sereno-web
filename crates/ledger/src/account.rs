use common::Currency;
use time::Date;

use crate::{AccountId, BusinessId, text_enum::text_enum};

text_enum! {
    /// Which side of the books an account is on.
    AccountKind {
        Asset = "asset",
        Liability = "liability",
        Equity = "equity",
        Income = "income",
        Expense = "expense",
        /// Splits money the assets already count, such as what is set aside for taxes.
        Memo = "memo",
    }
}

text_enum! {
    #[derive(PartialOrd, Ord)]
    AccountSubtype {
        BankDeposit = "bank_deposit",
        UsdWallet = "usd_wallet",
        Cash = "cash",
        Receivable = "receivable",
        /// Money between two of the person's own accounts.
        InternalTransferClearing = "internal_transfer_clearing",
        CreditCard = "credit_card",
        Payable = "payable",
        OpeningBalance = "opening_balance",
        /// Movements nobody has classified yet.
        Unclassified = "unclassified",
        FxTrading = "fx_trading",
        FxGainLoss = "fx_gain_loss",
        IncomeCategory = "income_category",
        ExpenseCategory = "expense_category",
        PurposeEnvelope = "purpose_envelope",
        Unallocated = "unallocated",
    }
}

impl AccountSubtype {
    /// Those a person moves their own money between. Paying a card is moving
    /// it too: the purchases were the spending.
    pub const OWN: [Self; 4] = [
        Self::BankDeposit,
        Self::UsdWallet,
        Self::Cash,
        Self::CreditCard,
    ];

    /// The accounts that hold money. Moving it among them, or its being on
    /// the way between two, is neither spending nor receiving it.
    pub const MONEY: [Self; 4] = [
        Self::BankDeposit,
        Self::UsdWallet,
        Self::Cash,
        Self::InternalTransferClearing,
    ];

    #[must_use]
    pub const fn kind(self) -> AccountKind {
        match self {
            Self::BankDeposit
            | Self::UsdWallet
            | Self::Cash
            | Self::Receivable
            | Self::InternalTransferClearing => AccountKind::Asset,
            Self::CreditCard | Self::Payable => AccountKind::Liability,
            Self::OpeningBalance | Self::Unclassified | Self::FxTrading => AccountKind::Equity,
            Self::FxGainLoss | Self::IncomeCategory => AccountKind::Income,
            Self::ExpenseCategory => AccountKind::Expense,
            Self::PurposeEnvelope | Self::Unallocated => AccountKind::Memo,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub subtype: AccountSubtype,
    pub currency: Currency,
    /// `None` when the account is personal.
    pub business_id: Option<BusinessId>,
    /// Code of the bank or wallet that holds it.
    pub institution: Option<String>,
    pub opened_on: Date,
    pub closed_on: Option<Date>,
}
