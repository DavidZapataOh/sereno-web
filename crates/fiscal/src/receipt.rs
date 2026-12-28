use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    ContributionFacts, Contributions, Filing, Filing2, FilingFacts, FilingFacts2, FiscalError,
    Package, packages, sha256,
};

/// What can be asked, by the name and version of the rule that answers. One
/// that has given receipts never changes its answers: a correction is another
/// version, and the old one stays to check them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    #[serde(rename = "filing@1")]
    Filing(FilingFacts),
    #[serde(rename = "filing@2")]
    Filing2(FilingFacts2),
    #[serde(rename = "contributions@1")]
    Contributions(ContributionFacts),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Answer<'a> {
    #[serde(rename = "filing@1")]
    Filing(Filing<'a>),
    #[serde(rename = "filing@2")]
    Filing2(Filing2<'a>),
    #[serde(rename = "contributions@1")]
    Contributions(Contributions<'a>),
}

/// What was answered, and enough to prove later that it follows from what was
/// asked and from the law as it was written then. It has a person's amounts in
/// it, so it is theirs alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub schema: Schema,
    pub package: String,
    pub revision: u16,
    /// SHA-256 of the package, in hexadecimal, as [`Package::hash`] gives it.
    pub package_hash: String,
    /// SHA-256 of the question in canonical JSON, in hexadecimal. As private as
    /// the question: whoever guesses the amounts can tell from it.
    pub question_hash: String,
    pub answer: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Schema {
    #[serde(rename = "sereno.receipt/v1")]
    V1,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReplayError {
    #[error("no package has the hash of the receipt")]
    UnknownPackage,
    #[error("the receipt is for another question")]
    OtherQuestion,
    #[error("the receipt does not say what the package and its rules answer")]
    OtherAnswer,
    #[error(transparent)]
    Fiscal(#[from] FiscalError),
}

impl Package {
    /// # Errors
    ///
    /// The same as the rule asked for.
    pub fn answer(&self, question: &Question) -> Result<Answer<'_>, FiscalError> {
        match question {
            Question::Filing(facts) => self.filing(facts).map(Answer::Filing),
            Question::Filing2(facts) => self.filing_2(facts).map(Answer::Filing2),
            Question::Contributions(facts) => self.contributions(facts).map(Answer::Contributions),
        }
    }

    /// # Errors
    ///
    /// The same as the rule asked for.
    ///
    /// # Panics
    ///
    /// Never: an answer is only text, whole numbers and dates.
    pub fn receipt(&self, question: &Question) -> Result<Receipt, FiscalError> {
        let answer = self.answer(question)?;
        Ok(Receipt {
            schema: Schema::V1,
            package: self.id.clone(),
            revision: self.revision,
            package_hash: hexadecimal(self.hash()),
            question_hash: hexadecimal(sha256(question)),
            answer: serde_json::to_value(answer).expect("an answer is plain JSON"),
        })
    }
}

impl Receipt {
    /// Asks again, with the package of then. It tells that the answer follows
    /// from that revision, not that a later one has not corrected it.
    ///
    /// # Errors
    ///
    /// Returns what does not match.
    pub fn replay(&self, question: &Question) -> Result<(), ReplayError> {
        self.replay_with(packages(), question)
    }

    fn replay_with(&self, packages: &[Package], question: &Question) -> Result<(), ReplayError> {
        let package = packages
            .iter()
            .find(|package| hexadecimal(package.hash()) == self.package_hash)
            .ok_or(ReplayError::UnknownPackage)?;
        if hexadecimal(sha256(question)) != self.question_hash {
            return Err(ReplayError::OtherQuestion);
        }
        if package.receipt(question)? != *self {
            return Err(ReplayError::OtherAnswer);
        }
        Ok(())
    }
}

pub(crate) fn hexadecimal<const N: usize>(bytes: [u8; N]) -> String {
    bytes.map(|byte| format!("{byte:02x}")).concat()
}

#[cfg(test)]
mod tests {
    use common::{Currency, Money};

    use super::*;
    use crate::Value as Figure;

    #[test]
    fn a_change_of_law_leaves_the_receipts_of_before_as_they_were() {
        let nothing = Money::new(0, Currency::COP);
        let question = Question::Filing(FilingFacts {
            equity: nothing,
            income: Money::new(7_400_000_000, Currency::COP),
            card_spending: nothing,
            purchases: nothing,
            deposits: nothing,
            vat_responsible: false,
            simple_regime: false,
        });
        let before = packages()[0].clone();
        let mut after = before.clone();
        after.revision += 1;
        let uvt = after.parameters.get_mut("uvt").expect("the UVT");
        uvt[0].value = Figure::Pesos(60_000);

        let old = before.receipt(&question).expect("a receipt");
        let new = after.receipt(&question).expect("a receipt");
        assert_ne!(old.answer, new.answer);
        let both = [before, after.clone()];
        for receipt in [&old, &new] {
            assert_eq!(receipt.replay_with(&both, &question), Ok(()));
        }
        let gone = old.replay_with(&[after], &question);
        assert_eq!(gone, Err(ReplayError::UnknownPackage));
    }
}
