//! The tax engine in the browser. Questions and receipts cross as JSON, the
//! same text that is hashed: a JavaScript number would lose cents.

use fiscal::{Question, Receipt, package};
use wasm_bindgen::prelude::*;

/// The receipt of a question, with the newest revision of a package.
///
/// # Errors
///
/// Returns an error when the question is not one or has no answer.
#[wasm_bindgen]
pub fn answer(id: &str, question: &str) -> Result<String, JsError> {
    let question: Question = serde_json::from_str(question)?;
    let receipt = package(id)?.receipt(&question)?;
    Ok(serde_json::to_string(&receipt)?)
}

/// Whether a receipt follows from its question and the rules of then.
///
/// # Errors
///
/// Returns what does not match, or that one of them cannot be read.
#[wasm_bindgen]
pub fn replay(receipt: &str, question: &str) -> Result<(), JsError> {
    let receipt: Receipt = serde_json::from_str(receipt)?;
    Ok(receipt.replay(&serde_json::from_str(question)?)?)
}
