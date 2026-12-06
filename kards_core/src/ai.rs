//! Rust implementation of the Python AI's card and position valuation.
//!
//! Card effects still run through the KIR Blueprint VM. These functions only
//! rank the resulting state and use structured CDO data; localized text is not
//! consulted.

use std::collections::HashSet;
use std::sync::OnceLock;
use rayon::prelude::*;

use crate::carddb::{CardDb, CardDef};
use crate::session::{Action, Session};
use crate::state::{kw, CardState, GameState, Loc, Side};

static AI_POOL: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();

fn ai_pool() -> Option<&'static rayon::ThreadPool> {
    AI_POOL.get_or_init(|| {
        let available = std::thread::available_parallelism().map(usize::from).unwrap_or(1);
        let configured = std::env::var("KARDS_AI_THREADS").ok().and_then(|value| value.parse::<usize>().ok());
        let workers = configured.unwrap_or(available).clamp(1, 8);
        rayon::ThreadPoolBuilder::new().num_threads(workers).thread_name(|index| format!("kards-ai-{index}"))
            .build().ok()
    }).as_ref()
}

/// Rank a caller-provided legal candidate set by running each real action in an isolated
/// Rust VM branch. Candidates whose Blueprint rejects them are omitted.
pub fn rank_candidates(session: &Session, actions: &[Action]) -> Vec<(f64, Action)> {
    let pool = ai_pool();
    let workers = pool.map(|pool| pool.current_num_threads()).unwrap_or(1).min(actions.len());
    let mut ranked: Vec<(f64, Action)> = if workers < 2 || actions.len() < 8 {
        actions.iter()
            .filter_map(|action| session.simulated_action_value(action).map(|score| (score, action.clone())))
            .collect()
    } else {
        let chunk_size = actions.len().div_ceil(workers);
        let chunks = actions.chunks(chunk_size);
        let forks: Option<Vec<Session>> = chunks.clone().map(|_| session.fork_for_simulation()).collect();
        let Some(forks) = forks else {
            return Vec::new();
        };
        let groups = actions.chunks(chunk_size).zip(forks)
            .map(|(chunk, fork)| (chunk.to_vec(), fork)).collect::<Vec<_>>();
        pool.expect("parallel AI pool was selected").install(|| {
            groups.into_par_iter().flat_map_iter(|(chunk, fork)| {
                chunk.into_iter().filter_map(move |action| {
                    fork.simulated_action_value(&action).map(|score| (score, action))
                })
            }).collect()
        })
    };
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked
}

/// Read Flora's CDO threat coefficient, or calculate the same bounded fallback
/// used by `kismet.sim.session._ai_threat_coefficient`.
pub fn threat_coefficient(def: &CardDef, card: &CardState) -> f64 {
    if let Some(value) = def.raw.get("threat_level").filter(|v| !v.is_boolean()).and_then(serde_json::Value::as_f64) {
        return value.clamp(0.0, 0.6);
    }

    let attack = (card.attack + card.buff_attack).max(0) as f64;
    let defense = (card.defense + card.buff_defense).max(0) as f64;
    let cost = card.kredit_cost.max(0) as f64;
    let mut value = 0.05 + (attack * 0.012 + defense * 0.008 + cost * 0.006).min(0.18);
    let triggers = def.raw.get("usedTriggers").and_then(serde_json::Value::as_array);
    let distinct_triggers: HashSet<String> = triggers
        .map(|items| items.iter().filter_map(serde_json::Value::as_str)
            .map(|name| name.to_ascii_lowercase()).collect())
        .filter(|items: &HashSet<String>| !items.is_empty())
        .unwrap_or_else(|| def.used_triggers.iter().map(|name| name.to_ascii_lowercase()).collect());
    value += (distinct_triggers.len() as f64 * 0.012).min(0.06);
    if card.has_keyword(kw::SHOCK) {
        value += 0.06;
    }
    if card.has_keyword(kw::GUARD | kw::BLITZ | kw::AMBUSH) {
        value += 0.035;
    }
    value.clamp(0.0, 0.4)
}

/// Intrinsic unit strength, independent of its current lane.
pub fn unit_value(def: &CardDef, card: &CardState) -> f64 {
    let attack = (card.attack + card.buff_attack).max(0) as f64;
    let defense = (card.defense + card.buff_defense).max(0) as f64;
    let mut value = card.kredit_cost.max(0) as f64 * 1.15
        + attack * 1.65 + defense * 0.95 + threat_coefficient(def, card) * 34.0;
    if card.has_keyword(kw::GUARD) { value += 3.0; }
    if card.has_keyword(kw::BLITZ) { value += 2.0; }
    if card.has_keyword(kw::SHOCK) { value += 3.5; }
    if card.has_keyword(kw::SMOKESCREEN | kw::AMBUSH) { value += 2.0; }
    value
}

/// Threat of a unit in its current position, including readiness, operation
/// cost, frontline access, range, and adjacent friendly Guard protection.
pub fn threat_weight(state: &GameState, db: &CardDb, card: &CardState) -> f64 {
    if !card.is_unit() || card.destroyed {
        return 0.0;
    }
    let Some(def) = db.get(&card.def_id) else { return 0.0 };
    let readiness = if card.pinned || card.suppressed {
        0.35
    } else if card.entered_play_turn == state.turn && !card.has_keyword(kw::BLITZ) {
        0.55
    } else if card.attacks_left <= 0 {
        0.72
    } else {
        1.0
    };
    let mut location_factor = if card.loc == Loc::Frontline {
        if state.frontline_owner == card.owner { 1.30 } else { 1.12 }
    } else {
        0.88 + (card.range.max(0) as f64 * 0.04).min(0.12)
    };
    let guarded = card.loc != Loc::Frontline
        && state.player(card.owner).board.iter().any(|id| {
            state.card(*id).is_some_and(|other| {
                other.id != card.id && other.loc == Loc::Board
                    && (other.location_number - card.location_number).abs() == 1
                    && other.has_keyword(kw::GUARD)
            })
        });
    if guarded {
        location_factor *= 1.08;
    }
    let operation_cost = def.operation_cost.max(0) as f64;
    let attack = (card.attack + card.buff_attack).max(0) as f64;
    let action_pressure = attack * 1.1 / (1.0 + operation_cost * 0.2);
    (unit_value(def, card) + action_pressure * readiness) * location_factor
}

fn hand_card_value(player_kredits: i32, slots: i32, def: &CardDef, card: &CardState) -> f64 {
    let cost = card.kredit_cost.max(0);
    let mut value = if card.is_unit() { unit_value(def, card) * 0.28 }
                    else { 1.5 + cost.min(6) as f64 * 0.55 };
    let available = player_kredits.max(0);
    if cost > available {
        let turns = (cost - slots.max(available)).max(1);
        value *= 0.86_f64.powi(turns);
    }
    value
}

/// Evaluate a position from one side's perspective. This mirrors the Python
/// evaluator so the Rust bot can replace its current Python decision path.
pub fn state_value(state: &GameState, db: &CardDb, perspective: Side) -> f64 {
    let foe = perspective.opposite();
    let own = state.player(perspective);
    let enemy = state.player(foe);
    let mut value = (own.hq_defense - enemy.hq_defense) as f64 * 1.35
        + (own.kredits - enemy.kredits) as f64 * 0.85
        + (own.kredit_slots - enemy.kredit_slots) as f64 * 0.22;
    for (side, sign) in [(perspective, 1.0), (foe, -1.0)] {
        let player = state.player(side);
        value += sign * (player.hand.len() as f64 * 1.8 + player.deck.len() as f64 * 0.12);
        for id in &player.hand {
            if let (Some(card), Some(def)) = (state.card(*id), state.card(*id).and_then(|c| db.get(&c.def_id))) {
                value += sign * hand_card_value(player.kredits, player.kredit_slots, def, card);
            }
        }
        for id in &player.board {
            if let Some(card) = state.card(*id) {
                if card.is_unit() {
                    value += sign * threat_weight(state, db, card);
                } else if card.kind.is_location() && !card.destroyed {
                    value += sign * (2.0 + card.kredit_cost.max(0) as f64 * 0.25);
                }
            }
        }
    }
    value += match state.frontline_owner {
        side if side == perspective => 4.0,
        side if side == foe => -4.0,
        _ => 0.0,
    };
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carddb::CardType;
    use serde_json::json;

    fn def(raw: serde_json::Value, triggers: Vec<String>) -> CardDef {
        CardDef {
            id: "test_unit".into(), name: "Test Unit".into(), kind: CardType::Tank,
            faction: "USA".into(), card_set: "Basic".into(), attack: 3, defense: 4,
            kredits: 3, operation_cost: 2, range: 1, heavy_armor: 0, cipher: 0,
            keywords: 0, text: String::new(), used_triggers: triggers,
            rarity: 0, spawn_card_names: Vec::new(), choose_one_cards: Vec::new(),
            veteran_upgrade_id: None, raw,
        }
    }

    #[test]
    fn cdo_threat_is_authoritative_and_clamped() {
        let mut card = CardState::new(1, "test_unit", "Test Unit", Side::Left, CardType::Tank);
        let d = def(json!({"threat_level": 0.15}), vec!["OnEndOfTurn".into()]);
        assert!((threat_coefficient(&d, &card) - 0.15).abs() < 1e-9);
        let d = def(json!({"threat_level": 2.0}), vec![]);
        assert_eq!(threat_coefficient(&d, &card), 0.6);
        card.keywords |= kw::SHOCK;
        assert!((threat_coefficient(&def(json!({}), vec![]), &card) - 0.11).abs() < 1e-9);
    }

    #[test]
    fn frontline_readiness_and_guard_change_unit_threat() {
        let db = CardDb::from_json(r#"[{"id":"test_unit","type":"Infantry","raw":{"attack":4,"defense":4,"kredits":4}}]"#).unwrap();
        let d = db.get("test_unit").unwrap();
        let mut state = GameState::new(1, 7000001, 7000002);
        state.turn = 3;
        state.frontline_owner = Side::Left;
        let mut unit = CardState::new(1, &d.id, &d.name, Side::Left, d.kind);
        unit.loc = Loc::Frontline;
        unit.attack = d.attack;
        unit.defense = d.defense;
        unit.kredit_cost = d.kredits;
        unit.range = d.range;
        unit.entered_play_turn = 3;
        state.add_card(unit);
        state.left.board.push(1);
        let ready = threat_weight(&state, &db, state.card(1).unwrap());
        state.card_mut(1).unwrap().suppressed = true;
        let suppressed = threat_weight(&state, &db, state.card(1).unwrap());
        assert!(ready > suppressed);
        assert!(state_value(&state, &db, Side::Left).is_finite());
    }
}
