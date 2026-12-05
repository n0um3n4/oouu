use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A calendar day derived from a verified result, with a label for review.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DueDate {
    pub label: String,
    pub on: String,
}

pub(crate) struct Review {
    pub text: String,
    pub facts: BTreeMap<String, String>,
    pub dates: Vec<DueDate>,
}
