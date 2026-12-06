//! Serializable battle history and read-only history queries.
//!
//! Mutation helpers are deliberately explicit so callers record committed changes (after
//! validation and resource clamping), rather than attempted actions.
use crate::Side;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayedCard {
    pub side: Side,
    pub card_id: i32,
    pub definition: String,
    pub turn: i32,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DestroyedCard {
    pub side: Side,
    pub card_id: i32,
    pub definition: String,
    pub turn: i32,
    pub killer_id: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BattleHistory {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_decks: Option<[Vec<i32>; 2]>,
    #[serde(default, skip_serializing_if = "crate::model::zero")]
    operation_turn: i32,
    #[serde(default)]
    operation_kredits: [i32; 2],
    #[serde(default)]
    pub played: Vec<PlayedCard>,
    #[serde(default)]
    pub destroyed: Vec<DestroyedCard>,
    /// Net kredit-slot loss: only an actual reduction in `max_kredits` is counted.
    #[serde(default)]
    pub resource_slots_lost: [i32; 2],
    /// HQ defense damage accumulated during the current turn, indexed by damaged HQ owner.
    #[serde(default)]
    pub hq_damage_this_turn: [i32; 2],
    #[serde(default)]
    pub hq_damage_turn: i32,
}

impl BattleHistory {
    pub fn is_empty(&self)->bool {self.starting_decks.is_none() && self.operation_turn == 0 && self.played.is_empty() && self.destroyed.is_empty() && self.resource_slots_lost==[0;2] && self.hq_damage_this_turn==[0;2]}

    pub fn record_operation(&mut self, turn: i32, side: Side, paid: i32) {
        if self.operation_turn != turn {
            self.operation_turn = turn;
            self.operation_kredits = [0; 2];
        }
        self.operation_kredits[side.index()] = self.operation_kredits[side.index()].saturating_add(paid);
    }

    pub fn operation_kredits(&self, turn: i32, side: Side) -> i32 {
        if self.operation_turn == turn { self.operation_kredits[side.index()] } else { 0 }
    }
    pub fn record_play(&mut self, entry: PlayedCard) { self.played.push(entry); }

    pub fn record_destroyed(&mut self, entry: DestroyedCard) { self.destroyed.push(entry); }

    /// Record a committed slot change using before/after values, excluding clamped no-ops.
    pub fn record_slot_change(&mut self, side: Side, before: i32, after: i32) {
        self.resource_slots_lost[side.index()] = self.resource_slots_lost[side.index()]
            .saturating_add(before.saturating_sub(after).max(0));
    }

    /// Starts a new turn's HQ damage window. Calling it twice for the same turn is harmless.
    pub fn begin_turn(&mut self, turn: i32) {
        if self.hq_damage_turn != turn {
            self.hq_damage_turn = turn;
            self.hq_damage_this_turn = [0; 2];
        }
    }

    pub fn record_hq_damage(&mut self, turn: i32, damaged_side: Side, actual_damage: i32) {
        self.begin_turn(turn);
        self.hq_damage_this_turn[damaged_side.index()] = self.hq_damage_this_turn[damaged_side.index()]
            .saturating_add(actual_damage.max(0));
    }

    pub fn played_count(&self, side: Side, definition: &str) -> usize {
        self.played.iter().filter(|p| p.side == side && p.definition == definition).count()
    }

    pub fn destroyed_count(&self, side: Side, definition: &str) -> usize {
        self.destroyed.iter().filter(|d| d.side == side && d.definition == definition).count()
    }

    pub fn hq_damage(&self, side: Side, turn: i32) -> i32 {
        if self.hq_damage_turn == turn { self.hq_damage_this_turn[side.index()] } else { 0 }
    }
}
