//! The tax engine in the browser. Questions and receipts cross as JSON, with
//! amounts as text: a JavaScript number does not hold every one.

use fiscal::{Package, Question, Receipt, package};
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

/// Every revision of every package in canonical JSON. The SHA-256 of each text
/// is the `package_hash` of its receipts.
#[must_use]
#[wasm_bindgen]
pub fn packages() -> Vec<String> {
    fiscal::packages().iter().map(Package::canonical).collect()
}
