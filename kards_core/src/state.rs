//! Game state: the Rust port of `kismet/sim/core.py`'s `Card` / `PlayerState` / `GameState` (state only, no rules yet).
//!
//! The Python engine keeps a `Card` per instance plus per-side zones and a registry keyed by instance id. Primitives
//! such as `IsSideActive`, `GetCardsOnBoardBySide` and `DamageCard` read and write this, so it has to exist before they
//! can be ported.

use crate::carddb::CardType;
use std::collections::HashMap;

/// The client's `FRandomStream` (UE 5.6 LCG), ported from `kards_headless/random_stream.py::ClientRandom`.
///
/// The game's card draws / shuffles / random picks consume this stream, so the draw ORDER is only reproducible when
/// the seed and the draw count match the client. `range()` is UE `FRandomStream::RandRange`:
/// `Seed = Seed * 196314165 + 907633515`, then `Fraction = as_float(0x3f800000 | Seed >> 9) - 1.0` and
/// `Low + int(f32(Fraction * f32(High - Low + 1)))`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClientRandom {
    pub initial_seed: i32,
    pub seed: u32,
    pub draws: u64,
}

impl ClientRandom {
    pub fn new(seed: i32) -> Self {
        ClientRandom { initial_seed: seed, seed: seed as u32, draws: 0 }
    }

    /// `random_stream.py:39-47` `range(low, high)`.
    pub fn range(&mut self, low: i32, high: i32) -> i32 {
        let width = high.wrapping_sub(low).wrapping_add(1);
        if width <= 0 {
            return low;
        }
        self.seed = self.seed.wrapping_mul(196_314_165).wrapping_add(907_633_515);
        self.draws = self.draws.wrapping_add(1);
        let fraction = f32::from_bits(0x3f80_0000 | (self.seed >> 9)) - 1.0;
        let width_f32 = width as f32;
        let scaled = ((fraction as f64) * (width_f32 as f64)) as f32;
        low.wrapping_add(scaled as i32)
    }

    /// `random_stream.py:49-52` `card_range`: a burn draw 1..=10 followed by that many [0,1] draws, then the range.
    pub fn card_range(&mut self, low: i32, high: i32) -> i32 {
        let burn = self.range(1, 10);
        for _ in 0..burn {
            self.range(0, 1);
        }
        self.range(low, high)
    }

    /// `random_stream.py:54-57` `card_index`.
    pub fn card_index(&mut self, count: i32) -> i32 {
        if count <= 0 {
            return -1;
        }
        self.card_range(0, count - 1)
    }
}

/// An event raised while a primitive or a rule is running. Dispatch happens later, in the main loop: a primitive
/// cannot call back into the interpreter for triggers (it may already be inside one), so it queues and returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingEvent {
    pub event: String,
    /// The card that caused the event (passed to the handlers as their second argument).
    pub source: i32,
    /// True for the card's own event (`OnDestroyed`), false for the broadcast variant (`OnOtherCardDestroyed`).
    pub self_only: bool,
}

/// A card-choice request raised by a blueprint, retaining only observable options.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingCardSelection {
    pub source: i32,
    pub names: Vec<String>,
    pub card_ids: Vec<i32>,
    pub is_effect: bool,
}

/// `Kw` bits (core.py:99, one bit per keyword; the numbers are the simulator's own).
pub mod kw {
    pub const GUARD: u32 = 1 << 0;
    pub const BLITZ: u32 = 1 << 1;
    pub const SMOKESCREEN: u32 = 1 << 2;
    pub const AMBUSH: u32 = 1 << 3;
    pub const MOBILIZE: u32 = 1 << 4;
    pub const HEAVY_ARMOR: u32 = 1 << 5;
    pub const DEPLOYMENT: u32 = 1 << 6;
    pub const VETERAN: u32 = 1 << 7;
    pub const PINNED: u32 = 1 << 8;
    pub const SUPPRESSED: u32 = 1 << 9;
    pub const FURY: u32 = 1 << 10;
    pub const COVERT: u32 = 1 << 11;
    pub const BOND: u32 = 1 << 12;
    pub const DEVELOP: u32 = 1 << 13;
    pub const FORECAST: u32 = 1 << 14;
    pub const SCRYING: u32 = 1 << 15;
    pub const SALVAGE: u32 = 1 << 16;
    pub const SHOCK: u32 = 1 << 17;
    pub const IMMUNE: u32 = 1 << 18;
    pub const PINCER: u32 = 1 << 19;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    None_ = 0,
    Left = 1,
    Right = 2,
}

impl Side {
    pub fn opposite(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
            Side::None_ => Side::None_,
        }
    }
}

/// `Loc` (core.py) — where a card sits. The numbers are the engine's own; the blueprint mirror has its own scheme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loc {
    None_ = 0,
    Deck = 1,
    Hand = 2,
    Board = 3,
    Discard = 4,
    Removed = 5,
    Frontline = 7,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardState {
    pub id: i32,
    pub def_id: String,
    pub def_index: Option<usize>,
    pub name: String,
    pub owner: Side,
    pub loc: Loc,
    pub location_number: i32,
    pub attack: i32,
    pub defense: i32,
    pub max_defense: i32,
    pub range: i32,
    pub kredit_cost: i32,
    pub heavy_armor: i32,
    /// Temporary buffs (Card.cs: `buff_attack` / `buff_defense`); `total_defense` adds the latter.
    pub buff_attack: i32,
    pub buff_attack_from_no_source: i32,
    pub buff_defense: i32,
    pub kind: CardType,
    /// Keyword bitfield, same numbering as the Python `Kw` enum (Guard=1, Blitz=2, Smokescreen=4, Ambush=8,
    /// Mobilize=16, Fury=1024, ...).
    pub keywords: u32,
    pub has_attacked: bool,
    pub attack_count_this_turn: i32,
    /// Turn on which the card most recently entered play; used by AI readiness scoring.
    pub entered_play_turn: i32,
    pub veteran: bool,
    /// `core.py:903-907`: the client-side flags and counters several natives read.
    pub pinned: bool,
    pub suppressed: bool,
    /// `core.py` gotcha_activated: > 0 = the countermeasure is switched on (not just played).
    pub gotcha_activated: i32,
    /// `core.py` cipher: the intel amount (`HasIntel` / `getIntel`).
    pub cipher: i32,
    pub destroyed: bool,
    /// `core.py` attacks_left: how many attacks this unit may still make this turn.
    pub attacks_left: i32,
    /// `core.py` buff_cost, i.e. `kreditBuff`: part of the kredit cost owned by buffs.
    pub buff_cost: i32,
    /// `core.py` attack_buff_by_source: attack bonus per instigator card id (the `getCardsBuffedByThisCard` ledger).
    pub attack_buff_by_source: HashMap<i32, i32>,
}

impl CardState {
    pub fn new(id: i32, def_id: &str, name: &str, owner: Side, kind: CardType) -> Self {
        CardState {
            id,
            def_id: def_id.to_string(),
            def_index: None,
            name: name.to_string(),
            owner,
            loc: Loc::Deck,
            location_number: 0,
            attack: 0,
            defense: 0,
            max_defense: 0,
            range: 1,
            kredit_cost: 0,
            heavy_armor: 0,
            buff_attack: 0,
            buff_attack_from_no_source: 0,
            buff_defense: 0,
            kind,
            keywords: 0,
            has_attacked: false,
            attack_count_this_turn: 0,
            entered_play_turn: 0,
            veteran: false,
            pinned: false,
            suppressed: false,
            gotcha_activated: 0,
            cipher: 0,
            destroyed: false,
            attacks_left: 1,
            buff_cost: 0,
            attack_buff_by_source: HashMap::new(),
        }
    }

    pub fn is_unit(&self) -> bool {
        self.kind.is_unit()
    }

    /// Card.cs:79 — `max(0, defense + buff_defense)`.
    pub fn total_defense(&self) -> i32 {
        (self.defense + self.buff_defense).max(0)
    }

    pub fn has_keyword(&self, bit: u32) -> bool {
        self.keywords & bit != 0
    }

    pub fn is_on_board(&self) -> bool {
        matches!(self.loc, Loc::Board | Loc::Frontline)
    }
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub side: Side,
    pub deck: Vec<i32>,
    pub hand: Vec<i32>,
    pub board: Vec<i32>,
    pub discard: Vec<i32>,
    pub kredits: i32,
    pub max_kredits: i32,
    pub kredit_slots: i32,
    /// The HQ is a location card on the board; its defense is the player's life total.
    pub hq_defense: i32,
    pub hq_card_id: i32,
}

impl PlayerState {
    pub fn new(side: Side, hq_card_id: i32) -> Self {
        PlayerState {
            side,
            deck: Vec::new(),
            hand: Vec::new(),
            board: Vec::new(),
            discard: Vec::new(),
            kredits: 0,
            max_kredits: 0,
            kredit_slots: 0,
            hq_defense: 20,
            hq_card_id,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub seed: u32,
    pub turn: i32,
    pub current: Side,
    pub winner: Side,
    pub done: bool,
    pub frontline_owner: Side,
    pub next_gotcha_order: i32,
    pub left: PlayerState,
    pub right: PlayerState,
    /// Instance id -> card, mirroring the engine's `_registry` (the blueprint speaks in ids).
    pub cards: Vec<CardState>,
    /// The server's pre-mulligan card creation order (`initial_card_order` in the capture / Python
    /// `session.GameState.initial_card_order`). The blueprint's `AllCardsInBattle` map iterates in this order — hand/deck
    /// positions are a separate order and must not determine `TMap` iteration (`host_base.py:416-421`).
    pub initial_card_order: Vec<i32>,
    /// Trigger event name -> the cards listening to it. The Python host builds this in
    /// `register_card_triggers` from each card's `usedTriggers`, keyed by trigger name.
    pub triggers: std::collections::HashMap<String, Vec<i32>>,
    /// Events waiting for the main loop to dispatch them (see [`PendingEvent`]).
    pub pending: Vec<PendingEvent>,
    pub(crate) raid_turns: Vec<(Side, i32)>,
    /// Source card awaiting a hand-target choice raised by the blueprint notifier.
    pub pending_hand_selection: Option<i32>,
    pub pending_card_selection: Option<PendingCardSelection>,
    /// The client's card-draw stream (`host.py:87-99`: `client_random = ClientRandom.new(match id)`): every draw /
    /// shuffle / random pick the card blueprints make consumes this stream, in order.
    pub client_random: ClientRandom,
    /// Streams created by the blueprint's `MakeRandomStream` (addresses handed out as `Value::Int(index)`).
    pub random_streams: Vec<ClientRandom>,
    pub factions: [i32; 4],
    /// `GetFrameCount` (`host_prims_a.py:731`): the engine's step counter.
    pub steps: u64,
}

impl GameState {
    pub fn new(seed: u32, left_hq: i32, right_hq: i32) -> Self {
        GameState {
            seed,
            turn: 0,
            current: Side::None_,
            winner: Side::None_,
            done: false,
            frontline_owner: Side::None_,
            next_gotcha_order: 0,
            left: PlayerState::new(Side::Left, left_hq),
            right: PlayerState::new(Side::Right, right_hq),
            cards: Vec::new(),
            initial_card_order: Vec::new(),
            triggers: std::collections::HashMap::new(),
            pending: Vec::new(),
            raid_turns: Vec::new(),
            pending_hand_selection: None,
            pending_card_selection: None,
            client_random: ClientRandom::new(seed as i32),
            random_streams: Vec::new(),
            factions: [0; 4],
            steps: 0,
        }
    }

    pub fn player(&self, side: Side) -> &PlayerState {
        if side == Side::Right {
            &self.right
        } else {
            &self.left
        }
    }

    pub fn player_mut(&mut self, side: Side) -> &mut PlayerState {
        if side == Side::Right {
            &mut self.right
        } else {
            &mut self.left
        }
    }

    pub fn card(&self, id: i32) -> Option<&CardState> {
        self.cards.iter().find(|c| c.id == id)
    }

    pub fn card_mut(&mut self, id: i32) -> Option<&mut CardState> {
        self.cards.iter_mut().find(|c| c.id == id)
    }

    pub fn add_card(&mut self, card: CardState) -> i32 {
        let id = card.id;
        self.cards.push(card);
        id
    }

    // ---- zone movement: the operations every rule primitive and the session need ----------------------------------

    /// Take a card out of whichever zone list holds it.
    fn detach(&mut self, card_id: i32) {
        for side in [Side::Left, Side::Right] {
            let p = self.player_mut(side);
            p.deck.retain(|c| *c != card_id);
            p.hand.retain(|c| *c != card_id);
            p.board.retain(|c| *c != card_id);
            p.discard.retain(|c| *c != card_id);
        }
    }

    /// Move a card to `loc`, keeping the zone lists and the card's own `loc` in agreement.
    pub fn place(&mut self, card_id: i32, loc: Loc) {
        self.detach(card_id);
        let Some(card) = self.card_mut(card_id) else { return };
        card.loc = loc;
        let side = card.owner;
        let p = self.player_mut(side);
        match loc {
            Loc::Deck => p.deck.push(card_id),
            Loc::Hand => p.hand.push(card_id),
            Loc::Board | Loc::Frontline => p.board.push(card_id),
            Loc::Discard => p.discard.push(card_id),
            Loc::Removed | Loc::None_ => {}
        }
    }

    /// Draw the top card of `side`'s deck into its hand. `None` when the deck is empty (fatigue is the engine's job).
    pub fn draw(&mut self, side: Side) -> Option<i32> {
        let card = self.player_mut(side).deck.first().copied()?;
        self.place(card, Loc::Hand);
        self.queue_broadcast("OnOtherCardDrawnFromDeck", card);
        Some(card)
    }

    /// Spend kredits: returns false (and changes nothing) when the side cannot afford it.
    /// The temporary Raid surcharge applies to all cards in the affected hand,
    /// including cards drawn or created during that turn.
    pub fn play_cost(&self, card: &CardState) -> i32 {
        let raids = if card.loc == Loc::Hand {
            self.raid_turns.iter().filter(|&&(side, turn)| side == card.owner && turn == self.turn).count() as i32
        } else {
            0
        };
        card.kredit_cost.saturating_add(2 * raids).max(0)
    }

    pub fn spend_kredits(&mut self, side: Side, amount: i32) -> bool {
        let p = self.player_mut(side);
        if p.kredits < amount {
            return false;
        }
        p.kredits -= amount;
        true
    }

    /// Apply `amount` damage to a card. Returns true when it was destroyed and sent to the discard pile.
    pub fn damage(&mut self, card_id: i32, amount: i32) -> bool {
        let Some(card) = self.card_mut(card_id) else { return false };
        card.defense -= amount;
        let destroyed = card.defense <= 0;
        if destroyed {
            card.destroyed = true;
            self.place(card_id, Loc::Discard);
            self.queue_event("OnDestroyed", card_id);
        }
        destroyed
    }

    pub fn queue_event(&mut self, event: &str, source: i32) {
        self.pending.push(PendingEvent { event: event.to_string(), source, self_only: true });
        // the client's broadcast names insert "Card": OnDestroyed -> OnOtherCardDestroyed
        self.pending.push(PendingEvent {
            event: format!("OnOtherCard{}", &event[2..]),
            source,
            self_only: false,
        });
    }

    /// Queue a broadcast event whose name is not derivable from a self event (`OnOtherCardDrawnFromDeck`).
    pub fn queue_broadcast(&mut self, event: &str, source: i32) {
        self.pending.push(PendingEvent { event: event.to_string(), source, self_only: false });
    }

    /// Subscribe a card to the trigger events it declares (`usedTriggers` in its definition).
    ///
    /// The card definitions and the card blueprints spell two events differently (`OnStartofTurn` vs
    /// `OnStartOfTurn`); both sides of the table go through the same alias map (`triggers::canonical_event`) so a
    /// registered trigger is found by the name the handler function actually carries.
    pub fn register_triggers(&mut self, card_id: i32, events: &[String]) {
        for event in events {
            let event = crate::triggers::canonical_event(event).to_string();
            let list = self.triggers.entry(event).or_default();
            if !list.contains(&card_id) {
                list.push(card_id);
            }
        }
    }

    /// The cards listening to one event, in registration order.
    pub fn subscribers(&self, event: &str) -> &[i32] {
        let event = crate::triggers::canonical_event(event);
        self.triggers.get(event).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// `IsSideActive` (host_prims_b.py:385): the side whose turn it is.
    pub fn is_side_active(&self, side: Side) -> bool {
        side != Side::None_ && self.current == side
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_and_lookup() {
        let mut gs = GameState::new(12817, 7000001, 7000002);
        gs.current = Side::Left;
        assert!(gs.is_side_active(Side::Left));
        assert!(!gs.is_side_active(Side::Right));
        assert!(!gs.is_side_active(Side::None_));

        let card = CardState::new(21, "card_unit_big_red_one", "Big Red One", Side::Left, CardType::Infantry);
        gs.add_card(card);
        gs.player_mut(Side::Left).board.push(21);

        assert_eq!(gs.card(21).unwrap().def_id, "card_unit_big_red_one");
        assert!(gs.card(21).unwrap().is_unit());
        assert!(!gs.card(21).unwrap().is_on_board(), "an unplaced card sits in the deck");
        gs.card_mut(21).unwrap().loc = Loc::Board;
        assert!(gs.card(21).unwrap().is_on_board());
        assert_eq!(gs.player(Side::Left).board.len(), 1);
        assert_eq!(Side::Right.opposite(), Side::Left);

        // the HQ is a location card; its defense is the player's life total
        assert_eq!(gs.player(Side::Left).hq_defense, 20);
    }

    #[test]
    fn zones_move_together() {
        let mut gs = GameState::new(1, 7000001, 7000002);
        for (id, kind) in [(1, CardType::Infantry), (2, CardType::Order), (3, CardType::Infantry)] {
            gs.add_card(CardState::new(id, "c", "c", Side::Left, kind));
            gs.player_mut(Side::Left).deck.push(id);
        }
        // draw moves deck -> hand and keeps both views in agreement
        assert_eq!(gs.draw(Side::Left), Some(1));
        assert_eq!(gs.card(1).unwrap().loc, Loc::Hand);
        assert_eq!(gs.player(Side::Left).hand, vec![1]);
        assert_eq!(gs.player(Side::Left).deck, vec![2, 3]);

        // playing a unit puts it on the board
        gs.place(1, Loc::Board);
        assert_eq!(gs.card(1).unwrap().loc, Loc::Board);
        assert!(gs.player(Side::Left).board.contains(&1));
        assert!(!gs.player(Side::Left).hand.contains(&1));

        // damage destroys and discards
        gs.card_mut(1).unwrap().defense = 2;
        assert!(!gs.damage(1, 1), "1 damage is not lethal at 2 defense");
        assert_eq!(gs.card(1).unwrap().defense, 1);
        assert!(gs.damage(1, 5), "5 damage destroys");
        assert_eq!(gs.card(1).unwrap().loc, Loc::Discard);
        assert!(!gs.player(Side::Left).board.contains(&1));
        assert!(gs.player(Side::Left).discard.contains(&1));

        // kredits cannot go negative
        gs.player_mut(Side::Left).kredits = 3;
        assert!(gs.spend_kredits(Side::Left, 3));
        assert_eq!(gs.player(Side::Left).kredits, 0);
        assert!(!gs.spend_kredits(Side::Left, 1), "cannot overspend");
    }
}
