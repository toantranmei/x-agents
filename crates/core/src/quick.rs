//! Lệnh nhanh: những lệnh hay dùng, đặt tên để mở từ menu.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Quick {
    pub name: String,
    pub line: String,
}

impl Quick {
    pub fn load(path: &Path) -> Vec<Self> {
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Tên để hiện; chưa đặt tên thì dùng chính lệnh.
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() { self.line.trim() } else { self.name.trim() }
    }
}
