//! Persistent, deterministic player-choice primitive shared by card effects.
//!
//! This module deliberately does not enumerate a card's pool or choose randomly. The caller
//! supplies the authoritative candidates, which may be live instance ids or static definition
//! ids, and resumes the effect only after `answer` returns the player's selection.
use crate::model::Side;
use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type", content = "id")]
pub enum Candidate {
    Instance(i32),
    Definition(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prompt {
    /// Unique within the persisted match; echoed by the response to reject stale answers.
    pub id: u64,
    pub owner: Side,
    pub source: i32,
    pub candidates: Vec<Candidate>,
    pub min: usize,
    pub max: usize,
    /// Preserve pool order when the originating engine operation requires it.
    pub keep_order: bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub is_effect:bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub prompt: Option<Prompt>,
}

impl Pending {
    pub fn open(&mut self, prompt: Prompt) -> Result<()> {
        if self.prompt.is_some() { return Err("A selection is already pending".into()); }
        if prompt.candidates.is_empty() || prompt.min > prompt.max || prompt.max > prompt.candidates.len() {
            return Err("Invalid selection bounds or empty candidate pool".into());
        }
        let mut unique = std::collections::BTreeSet::new();
        for candidate in &prompt.candidates {
            // Some single-choice offers show multiple copies of the same definition.
            if !unique.insert(candidate)
                && !(prompt.max == 1 && !prompt.is_effect && matches!(candidate, Candidate::Definition(_)))
            {
                return Err("Duplicate selection candidate".into());
            }
        }
        self.prompt = Some(prompt);
        Ok(())
    }

    /// Validate then consume exactly once. No fallback/random choice is made here.
    pub fn answer(&mut self, actor: Side, prompt_id: u64, selected: &[Candidate]) -> Result<Vec<Candidate>> {
        let prompt = self.prompt.as_ref().ok_or("No selection is pending")?;
        if prompt.id != prompt_id { return Err("Stale selection response".into()); }
        if prompt.owner != actor { return Err("Selection response from wrong player".into()); }
        if selected.len() < prompt.min || selected.len() > prompt.max { return Err("Invalid number of selected candidates".into()); }
        let mut seen = std::collections::BTreeSet::new();
        if selected.iter().any(|c| !prompt.candidates.contains(c) || !seen.insert(c.clone())) {
            return Err("Selection contains an unavailable or duplicate candidate".into());
        }
        let chosen = if prompt.keep_order && selected.len() > 1 {
            prompt.candidates.iter().filter(|c| seen.contains(*c)).cloned().collect()
        } else { selected.to_vec() };
        self.prompt = None;
        Ok(chosen)
    }
}
