use serde::Deserialize;
use std::{collections::HashMap, path::PathBuf};

/// Path to locally supplied data for a particular client version.
pub struct ClientData(PathBuf);

#[derive(Deserialize)]
pub(crate) struct DeckCode {
    #[serde(default)]
    pub card: String,
    #[serde(default)]
    pub deck_code_id: String,
    #[serde(default, rename = "ID")]
    pub id: i32,
}

impl ClientData {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self(directory.into())
    }

    pub fn from_env() -> Self {
        Self::new(std::env::var_os("KARDS_CORE_ASSET_DIR").unwrap_or_else(|| "local-data".into()))
    }

    pub(crate) fn read(&self, file: &str) -> Result<String, String> {
        let path = self.0.join(file);
        std::fs::read_to_string(&path).map_err(|error| {
            format!(
                "{}: {error} (see README for local client data setup)",
                path.display()
            )
        })
    }

    pub(crate) fn deck_codes(&self) -> Result<HashMap<String, DeckCode>, String> {
        let entries: Vec<DeckCode> = serde_json::from_str(&self.read("deckCodeIDsTable2.json")?)
            .map_err(|error| format!("deckCodeIDsTable2.json: {error}"))?;
        let mut table = HashMap::new();
        for entry in entries {
            table.entry(entry.deck_code_id.clone()).or_insert(entry);
        }
        Ok(table)
    }
}
