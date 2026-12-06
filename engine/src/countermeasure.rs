//! Countermeasure activation and ordering primitives recovered from
//! `GetActiveGotchasOrdered` and `GotchaTriggered`.
//!
//! This module deliberately does not decide when a particular card condition
//! matches, charge a fee, or interpret the callback's `qqq` output. Those
//! decisions belong to the action-specific card hook and caller.

use std::collections::BTreeMap;

pub type CardId = i32;
pub type ActivationOrder = i32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CountermeasureKind {
    Generic,
    Interception,
    Ultra,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstalledCountermeasure {
    pub card_id: CardId,
    pub owner: u8,
    /// `gotchaActivated`; zero means inactive, positive values are order.
    pub activation_order: ActivationOrder,
    pub kind: CountermeasureKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    NotActivated,
    DuplicateCard,
    DuplicateActivationOrder,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CountermeasureScheduler {
    installed: Vec<InstalledCountermeasure>,
    next_order: ActivationOrder,
}

impl CountermeasureScheduler {
    /// Registers an activated countermeasure. The activation number is
    /// allocated monotonically, matching the source's increasing sequence.
    pub fn activate(&mut self, card_id: CardId, owner: u8, kind: CountermeasureKind) -> Result<ActivationOrder, InstallError> {
        if self.installed.iter().any(|c| c.card_id == card_id) {
            return Err(InstallError::DuplicateCard);
        }
        self.next_order = self.next_order.saturating_add(1).max(1);
        let order = self.next_order;
        self.installed.push(InstalledCountermeasure { card_id, owner, activation_order: order, kind });
        Ok(order)
    }

    /// Imports a serialized `gotchaActivated` value. Zero is an inactive
    /// hand card and is therefore rejected by this active scheduler.
    pub fn install(&mut self, card_id: CardId, owner: u8, activation_order: ActivationOrder, kind: CountermeasureKind) -> Result<(), InstallError> {
        if activation_order <= 0 { return Err(InstallError::NotActivated); }
        if self.installed.iter().any(|c| c.card_id == card_id) { return Err(InstallError::DuplicateCard); }
        if self.installed.iter().any(|c| c.activation_order == activation_order) { return Err(InstallError::DuplicateActivationOrder); }
        self.next_order = self.next_order.max(activation_order);
        self.installed.push(InstalledCountermeasure { card_id, owner, activation_order, kind });
        Ok(())
    }

    /// Returns the source ordering: ordinary cards use activation number;
    /// Ultra gets key `-(cardID + 1_000_000)` and Interception `-cardID`.
    /// `GetActiveGotchasOrdered` sorts these keys ascending.
    pub fn ordered(&self) -> Vec<InstalledCountermeasure> {
        let mut keyed = BTreeMap::new();
        for c in &self.installed {
            let key = match c.kind {
                CountermeasureKind::Generic => c.activation_order,
                CountermeasureKind::Interception => c.card_id.saturating_neg(),
                CountermeasureKind::Ultra => c.card_id.saturating_add(1_000_000).saturating_neg(),
            };
            // Recovered source logs and drops duplicate keys. Keep stable
            // first occurrence, matching its map insertion behavior.
            keyed.entry(key).or_insert(*c);
        }
        keyed.into_values().collect()
    }

    /// Models the state transition at `GotchaTriggered`: clear activation,
    /// then the activated event is no longer in the active ordered set.
    pub fn begin_trigger(&mut self, card_id: CardId) -> Option<TriggerContext> {
        let index = self.installed.iter().position(|c| c.card_id == card_id)?;
        let card = self.installed.remove(index);
        Some(TriggerContext { card, stop_further_card_actions: true, skip_discarding_order: false })
    }

    pub fn active(&self, card_id: CardId) -> bool {
        self.installed.iter().any(|c| c.card_id == card_id && c.activation_order > 0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TriggerContext {
    pub card: InstalledCountermeasure,
    /// Exact arguments passed by Interception and Ultra blueprint hooks.
    pub stop_further_card_actions: bool,
    pub skip_discarding_order: bool,
}

/// Preserves the recovered callback result without assigning it semantics
/// the available source does not establish.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TriggerCallbackResult {
    pub qqq: bool,
}
