use crate::parser::overview::NearTxOverview;

use alloc::string::{String, ToString};

#[derive(Clone, Debug, Default)]
pub struct NearTxReview {
    pub signer: String,
    pub receiver: String,
    pub action_type: String,
    pub amount: Option<String>,
    pub gas: Option<String>,
    pub deposit: Option<String>,
    pub method: Option<String>,
    pub raw_hash: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ParsedNearTx {
    pub display_type: NearTxDisplayType,
    pub overview: NearTxOverview,
    pub detail: String,
    pub network: String,
    pub review: NearTxReview,
}

// method label on ui
#[derive(Clone, Debug)]
pub enum NearTxDisplayType {
    Transfer,
    General,
    HashFallback,
}

impl ToString for NearTxDisplayType {
    fn to_string(&self) -> String {
        match &self {
            NearTxDisplayType::Transfer => "Transfer".to_string(),
            NearTxDisplayType::General => "General".to_string(),
            NearTxDisplayType::HashFallback => "Unknown".to_string(),
        }
    }
}
