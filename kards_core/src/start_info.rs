//! Opening position: the Rust port of `replay_logs.start_info` (what a replay needs before its first packet).
//!
//! The capture's `match` block lists every card a side owns, tagged with the client's location string
//! (`board_hqleft`, `hand_...`, `deck_...`). Grouping those gives the initial zones; the HQ cards are the two location
//! cards whose location is `board_hq*`.

use serde_json::Value as Json;

use crate::carddb::{CardDb, CardType};
use crate::state::{CardState, GameState, Loc, Side};

#[derive(Debug, Clone)]
pub struct StartCard {
    pub card_id: i32,
    pub name: String,
    pub side: Side,
    pub loc: Loc,
    pub location_number: i32,
}

#[derive(Debug, Clone)]
pub struct StartInfo {
    pub match_id: u32,
    pub turn: i32,
    pub players: [i64; 2],
    pub left: Vec<StartCard>,
    pub right: Vec<StartCard>,
    pub factions: [i32; 4], // left main, left ally, right main, right ally
}

/// Map the client's location string to the engine's zone.
fn zone_of(text: &str) -> Loc {
    let lower = text.to_ascii_lowercase();
    if lower.starts_with("board") {
        Loc::Board
    } else if lower.starts_with("hand") {
        Loc::Hand
    } else if lower.starts_with("deck") {
        Loc::Deck
    } else if lower.starts_with("discard") {
        Loc::Discard
    } else {
        Loc::None_
    }
}

fn parse_side(json: &Json, side: Side) -> Vec<StartCard> {
    let key = if side == Side::Left { "left_cards_data" } else { "right_cards_data" };
    let Some(cards) = json.get(key).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    cards
        .iter()
        .filter_map(|c| {
            let card_id = c.get("card_id").and_then(|v| v.as_i64())? as i32;
            let name = c.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let location = c.get("location").and_then(|v| v.as_str()).unwrap_or("");
            Some(StartCard {
                card_id,
                name,
                side,
                loc: zone_of(location),
                location_number: c.get("location_number").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            })
        })
        .collect()
}

fn faction_value(json: &Json, deck_key: &str, field: &str) -> i32 {
    let name = json.get(deck_key).and_then(|deck| deck.get(field)).and_then(|v| v.as_str()).unwrap_or("");
    crate::carddb::client_faction(name)
}

impl StartInfo {
    pub fn from_match_json(match_json: &Json) -> Result<StartInfo, String> {
        let match_id = match_json
            .get("match_id")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| "match_id missing".to_string())? as u32;
        let turn = match_json.get("current_turn").and_then(|v| v.as_i64()).unwrap_or(1) as i32;
        let players = [
            match_json.get("player_left").and_then(|v| v.as_i64()).ok_or_else(|| "player_left missing".to_string())?,
            match_json.get("player_right").and_then(|v| v.as_i64()).ok_or_else(|| "player_right missing".to_string())?,
        ];
        Ok(StartInfo {
            match_id,
            turn,
            players,
            left: parse_side(match_json, Side::Left),
            right: parse_side(match_json, Side::Right),
            factions: [
                faction_value(match_json, "left_deck_data", "main_country"),
                faction_value(match_json, "left_deck_data", "ally_country"),
                faction_value(match_json, "right_deck_data", "main_country"),
                faction_value(match_json, "right_deck_data", "ally_country"),
            ],
        })
    }

    /// The HQ location card of a side (its `location` is `board_hqleft` / `board_hqright`).
    pub fn hq_card(&self, side: Side) -> Option<&StartCard> {
        let cards = if side == Side::Left { &self.left } else { &self.right };
        cards.iter().find(|c| c.name.contains("card_location_") && c.loc == Loc::Board)
    }

    /// Build the engine state: one `CardState` per card, in the opening zones (deck order is the packet's own order).
    ///
    /// This is the `None`-db shorthand of [`build_state_with_db`] (kept for callers that only need zones).
    pub fn build_state(&self, seed: u32) -> GameState {
        self.build_state_with_db(seed, None)
    }

    /// Build the engine state the way Python's `SimSession.__init__` does (kismet/sim/session.py:150-181):
    ///
    /// - the HQ's card id and defence come from the capture's location card and its CDO (`p.hq = hd.defense`);
    /// - every zone card is a `Card` initialized from its definition (`GameState.new_card`, core.py:1246):
    ///   attack / defense / max_defense / range / kredit_cost / keywords / heavy armor;
    /// - the zone order follows the capture's `location_number` ascending; opening hand cards retain that position
    ///   so blueprint effects that select the leftmost or rightmost card use the recorded order.
    ///
    /// With `db == None` the statistics stay at their defaults and the capture numbers are kept (the legacy
    /// behaviour); the replay driver passes the card table, so its state matches the Python reference.
    pub fn build_state_with_db(&self, seed: u32, db: Option<&CardDb>) -> GameState {
        let mut state = GameState::new(seed, 7000001, 7000002);
        state.turn = self.turn;
        state.factions = self.factions;
        // The server's per-side arrays put the HQ first, then the original hand,
        // then the deck. The client creates both original hands before the HQs
        // and the decks. Mulligan replacements have already changed `loc`, so
        // the original hand is the prefix, not the current hand membership.
        let left_hand = self.left.iter().filter(|card| card.loc == Loc::Hand).count();
        let right_hand = self.right.iter().filter(|card| card.loc == Loc::Hand).count();
        let non_hq = |cards: &[StartCard]| cards.iter()
            .filter(|card| !card.name.starts_with("card_location_"))
            .map(|card| card.card_id).collect::<Vec<_>>();
        let left = non_hq(&self.left);
        let right = non_hq(&self.right);
        let mut order = Vec::with_capacity(self.left.len() + self.right.len());
        order.extend(left.iter().take(left_hand).copied());
        order.extend(right.iter().take(right_hand).copied());
        order.extend([self.hq_card(Side::Left), self.hq_card(Side::Right)]
            .into_iter().flatten().map(|card| card.card_id));
        order.extend(left.iter().skip(left_hand).copied());
        order.extend(right.iter().skip(right_hand).copied());
        state.initial_card_order = order;

        // HQ: the location card's id is the defence target; the CDO carries the actual defence (20)
        for (side, hq) in [(Side::Left, self.hq_card(Side::Left)), (Side::Right, self.hq_card(Side::Right))] {
            if let Some(card) = hq {
                let defense = db.and_then(|db| db.get(&card.name)).map(|d| d.defense);
                let player = state.player_mut(side);
                player.hq_card_id = card.card_id;
                if let Some(defense) = defense {
                    player.hq_defense = defense;
                }
            }
        }

        // Opening order: HQ first, then the hand, then the deck; hand and deck follow the capture's location_number
        // ascending (`kismet/sim/session.py` sorts each zone list by it, and the deck list is top-first).
        fn side_rank(side: Side) -> i32 {
            match side {
                Side::Left => 0,
                Side::Right => 1,
                Side::None_ => 2,
            }
        }
        fn zone_rank(loc: Loc) -> i32 {
            match loc {
                Loc::Board => 0,
                Loc::Hand => 1,
                Loc::Deck => 2,
                Loc::Discard => 3,
                _ => 4,
            }
        }
        let mut cards: Vec<&StartCard> = self.left.iter().chain(self.right.iter()).collect();
        cards.sort_by_key(|card| (side_rank(card.side), zone_rank(card.loc), card.location_number, card.card_id));
        for card in cards {
            let def = db.and_then(|db| db.get(&card.name));
            let kind = def.map(|d| d.kind).unwrap_or(CardType::Order);
            let mut cs = CardState::new(card.card_id, &card.name, &card.name, card.side, kind);
            cs.loc = card.loc;
            cs.location_number = if card.loc == Loc::Hand { card.location_number } else { 0 };
            if let Some(def) = def {
                cs.attack = def.attack;
                cs.defense = def.defense;
                cs.max_defense = def.defense;
                cs.range = def.range;
                cs.kredit_cost = def.kredits;
                cs.keywords = def.keywords;
                cs.heavy_armor = def.heavy_armor;
            }
            state.add_card(cs);
            state.place(card.card_id, card.loc);
        }
        state
    }
}
