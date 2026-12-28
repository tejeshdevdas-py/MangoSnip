//! A rendered image has no monitor metadata or undo history.
#[derive(Debug, Clone)]
pub struct RenderedPng(Vec<u8>);
impl RenderedPng {
    pub fn from_encoded(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

use serde::{Deserialize, Serialize};

/// Public metadata only. Guest deletion keys are never returned or embedded in links.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ShareReceipt {
    pub id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Share {
    pub id: String,
    pub url: String,
    pub width: u32,
    pub height: u32,
    pub created_at: i64,
    pub caption: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Gallery {
    pub items: Vec<Share>,
    pub total: u64,
}
