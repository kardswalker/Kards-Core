//! The session layer: turn a wire packet into an engine action, with the same validation the Python
//! `SimSession.accept` performs (`kismet/sim/session.py:243`).
//!
//! What is ported here is the *admission* path - framing, duplicate/gap checks, actor/turn checks and the HQ checksum -
//! because that is what decides whether a packet may touch the game state at all. The per-action engine handlers
//! (`_play`, `apply`) are the remaining work; until they exist an admitted action is counted as `Skipped`.

use serde_json::Value as Json;

use crate::codec;
use crate::host_invoke::{self, ActionVerbose, HostObjects};
use crate::state::{Loc, Side};

#[derive(Debug, PartialEq, Eq)]
pub enum SessionError {
    /// The same action id arrived twice with different contents.
    ConflictingDuplicate,
    /// The action stream skipped a sequence number.
    ActionStreamGap,
    /// The acting player is not in this match.
    UnknownActor,
    /// The packet's side or turn does not match the game state.
    ActorOrTurnMismatch,
    /// The HQ checksum carried in the action does not match the simulated HQ.
    HqChecksumMismatch,
    /// A selection (counter/choice) is outstanding, so a normal action is not allowed.
    SelectionRequired,
    /// A recorded hand selection does not match a pending choice or valid card.
    InvalidHandSelection,
    /// The recorded card does not exist in the zone required by the action.
    InvalidActionSource,
    /// The blueprint rejected the action after the source was admitted.
    IllegalAction,
    /// The packet's native card code does not identify the simulated card instance.
    CardCodeMismatch,
    /// An attack references neither a known HQ nor a card in the simulated state.
    InvalidActionTarget,
    /// The card's selection continuation is unavailable or budget-limited.
    HandSelectionUnavailable,
    /// A card selection does not match the requested source, option or actor.
    InvalidCardSelection,
    /// The choice or its continuation cannot yet be validated by this engine.
    CardSelectionUnverified,
    /// The turn-start sequence is violated.
    TurnStartRequired,
    /// A malformed packet or payload.
    Malformed(String),
    /// Terminal record is malformed, unsupported, or contradicts game state.
    InvalidEndMatch(String),
    /// A new action cannot be applied after a terminal record.
    MatchAlreadyEnded,
}

/// One wire action, parsed from the packet payload.
///
/// The field names come from the real packets (`sub_actions` carries the compact numeric slots the client sends:
/// `"0"` card id, `"4"` card code, `"76"` the HQ checksum for match 3076, plus the readable `cardID` / `location` /
/// `targetCardID` duplicates).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Action {
    pub id: u32,
    pub kind: String,
    pub player_id: i64,
    pub turn: i32,
    pub card_id: i32,
    pub target_card_id: i32,
    pub location: String,
    pub location_number: i32,
    pub card_code: String,
    /// The wire's `sub_actions."1"`: a play's drop position / an attack's target (Python `_play` reads it per kind).
    pub position: i32,
    /// The wire's `sub_actions."2"`: the play target (`_play`: `target = _sim_target(data['2'], ...)`).
    pub target: i32,
    /// The wire's `sub_actions."3"`: the choose-one branch index.
    pub choice_index: i32,
}

fn slot(data: &Json, key: &str) -> Option<i64> {
    match data.get(key) {
        Some(Json::String(s)) => s.parse::<i64>().ok(),
        Some(Json::Number(n)) => n.as_i64(),
        _ => None,
    }
}

/// The canonical turn number of a wire action.
///
/// The game server increments its turn counter *before* it echoes the end-of-turn action, so that packet carries the
/// number of the turn that follows; the Python reference parser normalizes it back to the turn being ended
/// (`kards_headless/protocol.py:decode_action`). Admission, the session clock and the primitives all use the
/// normalized number, otherwise an end-of-turn would advance the turn twice.
pub fn normalize_turn(kind: &str, turn: i32, current: i32) -> i32 {
    if kind == "XActionEndOfTurn" && turn == current + 1 {
        current
    } else {
        turn
    }
}

impl Action {
    /// Same as `from_payload`, exposed so the wire-shape tests can build an `Action` from a real packet.
    pub fn from_payload_for_test(payload: &Json) -> Action {
        Action::from_payload(payload)
    }

    pub fn from_payload(payload: &Json) -> Action {
        let data = payload.get("sub_actions").cloned().unwrap_or(Json::Null);
        let text = |key: &str| data.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let kind = payload.get("action_type").and_then(|v| v.as_str()).unwrap_or("").to_string();
        // Python `session._play` reads the target from a different slot per kind: an attack carries it in `"1"`, a play
        // in `"2"` (`kismet/sim/session.py:382-388` / `:296-390`).
        let wire_target = if kind == "XActionAttackCard" { slot(&data, "1") } else { slot(&data, "2") };
        Action {
            id: payload.get("action_id").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            kind,
            player_id: payload.get("player_id").and_then(|v| v.as_i64()).unwrap_or(-1),
            turn: payload.get("turn_number").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            card_id: slot(&data, "0").or_else(|| slot(&data, "cardID")).unwrap_or(0) as i32,
            target_card_id: slot(&data, "targetCardID").unwrap_or(0) as i32,
            location: text("location"),
            location_number: slot(&data, "locationNumber").unwrap_or(0) as i32,
            card_code: text("4"),
            position: slot(&data, "1").unwrap_or(0) as i32,
            target: wire_target.unwrap_or(0) as i32,
            choice_index: slot(&data, "3")
                .or_else(|| slot(&data, "chooseOneIndex"))
                .unwrap_or(0) as i32,
        }
    }
}

impl Action {
    /// The packet fields the online-play entries marshal into `ActionValue` structs (Python's `verbose` dict built by
    /// the replay driver; `kismet/sim/host_base.py:1083-1117`). A field the packet does not carry stays `None`, because
    /// Python only forwards the `verbose` keys that are present.
    pub fn verbose(&self) -> ActionVerbose {
        ActionVerbose {
            card_id: self.card_id,
            instigator_id: None,
            location: if self.location.is_empty() { None } else { Some(self.location.clone()) },
            location_number: Some(self.location_number),
            target_card_id: Some(self.target_card_id),
            choose_one_index: Some(self.choice_index),
            enter_play_on_turn: None,
            non_visual_location_number: None,
            played_directly: None,
            action_cancelled: None,
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Outcome {
    /// Admitted and applied (or handed to a stub handler).
    Applied,
    /// Admitted but no engine handler exists yet, so nothing changed.
    Skipped(String),
}

#[derive(Clone, Default, Debug)]
pub struct Stats {
    pub packets: u64,
    pub applied: u64,
    pub skipped: u64,
    /// Actions applied by the temporary fallback instead of a blueprint handler (never mixed into `applied`).
    pub fallbacks: u64,
    /// Blueprint trigger handlers actually invoked (a subscriber without a handler is not counted).
    pub triggers_fired: u64,
    /// Actions dispatched through the real `invoke_*` host entries (the original blueprints), not the engine fallback.
    pub blueprint_entries: u64,
    /// Play sources recovered from deck/discard/board to match the Python replay driver's explicit resync rule.
    pub source_resyncs: u64,
}

#[derive(Clone)]
pub struct SessionConfig {
    /// The last two decimal digits of the match id, as a string: the key of the HQ checksum inside `sub_actions`.
    pub checksum_key: String,
    pub players: Vec<i64>,
    /// The side that acts first.
    pub first_side: Side,
    /// HQ values the session expects per side (the engine updates them; here they are enough to validate packets).
    pub hq: (i64, i64),
}

pub struct Session {
    /// The interpreter and the game state it mutates.
    pub vm: crate::vm::Vm,
    /// The Python `EngineHost` equivalent: the singleton blueprint object graph and the `invoke_*` action entries
    /// (`src/host_invoke.rs`). The session dispatches through it when the entry's blueprint is executable and keeps its
    /// engine-level path when the emitted function is still a stub.
    pub host: HostObjects,
    /// action_type -> the blueprint entry to call ("BP_OnlineMatch.ReceiveActionPlayCardFromHand"). The mapping is data
    /// because that is exactly what the Python engine's dispatch table encodes; porting it is a separate step.
    pub handlers: std::collections::HashMap<String, String>,
    /// The value the last handled action's blueprint entry returned (observability for tests and tooling).
    pub last_result: Option<crate::value::Value>,
    pub config: SessionConfig,
    pub turn: i32,
    pub active: Side,
    pub awaiting_start: bool,
    /// Replay-follower mode: when the engine handlers are not implemented, the packets themselves are the truth about
    /// whose turn it is. Admission still checks the actor and the HQ checksum, but the turn/side are taken from the
    /// packet instead of the (incomplete) simulated state. Off by default: authoritative mode for a real engine.
    pub follow_packets: bool,
    /// Whether the latest attack was refused by its blueprint legality check.
    /// The compatibility replay still reports that packet as applied; audit
    /// callers must not count it as a validated action.
    pub last_attack_refused: bool,
    /// A terminal record, as distinct from a simulated HQ reaching zero.
    pub terminal_processed: bool,
    pub stats: Stats,
    /// Whether the packet that is currently being accepted triggered a real blueprint entry (the host path). Only then
    /// are the mirror writes pushed into the engine at the action boundary; the engine-level fallback path instead
    /// refreshes the mirrors *from* the engine, so a stale mirror can never undo what the fallback/primitive layer did.
    blueprint_ran: bool,
    last_action_id: u32,
    seen: std::collections::HashMap<u32, u64>,
}

/// FNV-1a: the Python side stores a sha256 digest to detect conflicting duplicates; any collision-resistant-enough hash
/// of the canonical payload serves the same purpose here.
fn digest(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

impl Session {
    pub fn new(
        config: SessionConfig,
        mut vm: crate::vm::Vm,
        handlers: std::collections::HashMap<String, String>,
    ) -> Self {
        // The host graph is built here (the Python `EngineHost(engine)` constructor). At this point the driver may not
        // have installed the opening position yet (the replay example replaces `vm.state` after `new`), so the card
        // mirrors are rebuilt from the state on the first packet (`ensure_installed`).
        let host = HostObjects::install(&mut vm);
        Session {
            vm,
            host,
            handlers,
            last_result: None,
            active: config.first_side,
            config,
            turn: 1,
            awaiting_start: true,
            follow_packets: false,
            last_attack_refused: false,
            terminal_processed: false,
            stats: Stats::default(),
            blueprint_ran: false,
            last_action_id: 0,
            seen: std::collections::HashMap::new(),
        }
    }

    /// Fork the current position for isolated candidate-action evaluation.
    /// The Blueprint program and card table stay shared; mutable VM arena,
    /// match state, and host mirror bookkeeping are copied into the branch.
    pub fn fork_for_simulation(&self) -> Option<Self> {
        Some(Self {
            vm: self.vm.clone_for_simulation()?,
            host: self.host.clone(),
            handlers: self.handlers.clone(),
            last_result: self.last_result.clone(),
            config: self.config.clone(),
            turn: self.turn,
            active: self.active,
            awaiting_start: self.awaiting_start,
            follow_packets: self.follow_packets,
            last_attack_refused: self.last_attack_refused,
            terminal_processed: self.terminal_processed,
            stats: self.stats.clone(),
            blueprint_ran: self.blueprint_ran,
            last_action_id: self.last_action_id,
            seen: self.seen.clone(),
        })
    }

    /// Apply a candidate action to an isolated branch and score the resulting position.
    /// This is the Rust equivalent of Python's `_ai_simulated_action_value`; callers can
    /// evaluate ordinary plays, attacks, and frontline moves without crossing the Python
    /// boundary for each Blueprint call. Pending choice actions use the selection admission
    /// path and are intentionally handled by a separate planner step.
    pub fn simulated_action_value(&self, action: &Action) -> Option<f64> {
        if !matches!(action.kind.as_str(), "XActionPlayCardFromHand" | "XActionAttackCard" | "XActionMoveCardToLine")
            || self.vm.state.pending_hand_selection.is_some()
            || self.vm.state.pending_card_selection.is_some()
        {
            return None;
        }
        if self.vm.timed_out() { return None; }
        let perspective = self.active;
        let db = self.vm.db.as_deref()?;
        let before = crate::ai::state_value(&self.vm.state, db, perspective);
        let mut branch = self.fork_for_simulation()?;
        branch.vm.reset_budget();
        branch.last_attack_refused = false;
        branch.blueprint_ran = false;
        branch.sync_clock();
        branch.host.ensure_installed(&mut branch.vm);
        branch.host.prepare(&mut branch.vm);
        if action.kind == "XActionMoveCardToLine" {
            let Some(card) = branch.vm.state.card(action.card_id).cloned() else { return None };
            let old_location = host_invoke::client_location(&card);
            if branch.host.check_move_card_to_frontline(&mut branch.vm, card.id, old_location, Loc::Frontline as i32) == Some(false) {
                return None;
            }
        }
        branch.host.set_action_process(&mut branch.vm, true);
        let outcome = branch.apply_action(action, perspective);
        branch.host.set_action_process(&mut branch.vm, false);

        if outcome != Ok(Outcome::Applied) || branch.last_attack_refused || branch.vm.budget_hit.is_some() {
            return None;
        }
        if branch.blueprint_ran {
            branch.host.sync_all_back(&mut branch.vm);
            branch.register_new_card_triggers();
        } else {
            branch.host.refresh_all_mirrors(&mut branch.vm);
        }
        if action.kind == "XActionPlayCardFromHand"
            && !branch.bot_play_progressed(self, action.card_id)
        {
            return None;
        }
        let after = crate::ai::state_value(&branch.vm.state, db, perspective);
        let tempo = if matches!(action.kind.as_str(), "XActionPlayCardFromHand" | "XActionAttackCard" | "XActionMoveCardToLine") {
            2.0
        } else {
            0.0
        };
        Some(after - before + tempo)
    }

    /// Compare the state a client can use to distinguish a play from a no-op.
    pub fn bot_play_progressed(&self, before: &Self, card_id: i32) -> bool {
        let state = &self.vm.state;
        let previous = &before.vm.state;
        let Some(card) = state.card(card_id) else {
            return previous.card(card_id).is_some();
        };
        let Some(old_card) = previous.card(card_id) else { return false };
        if card.kind == crate::carddb::CardType::Gotcha {
            return card.gotcha_activated != old_card.gotcha_activated
                || card.loc != old_card.loc;
        }
        card.loc != old_card.loc
            || state.player(card.owner).kredits != previous.player(card.owner).kredits
            || state.pending_card_selection != previous.pending_card_selection
            || state.pending_hand_selection != previous.pending_hand_selection
            || state.left.hq_defense != previous.left.hq_defense
            || state.right.hq_defense != previous.right.hq_defense
            || state.cards.iter().filter(|c| c.id != card_id)
                .ne(previous.cards.iter().filter(|c| c.id != card_id))
    }

    /// Enumerate the ordinary-action candidates for the active side. Each candidate is
    /// subsequently validated by its real Blueprint in `simulated_action_value`; this list
    /// deliberately includes possible targets and choose-one branches instead of relying on
    /// card text or a hand-maintained effect table.
    pub fn bot_candidates(&self) -> Vec<Action> {
        use crate::state::Loc;

        let state = &self.vm.state;
        if state.done || state.pending_hand_selection.is_some() || state.pending_card_selection.is_some() {
            return Vec::new();
        }
        let Some(db) = self.vm.db.as_deref() else { return Vec::new() };
        let side = self.active;
        let me = state.player(side);
        let foe = state.player(side.opposite());
        let player_id = self.config.players.get(if side == Side::Right { 1 } else { 0 }).copied().unwrap_or(-1);
        let mut candidates = Vec::new();

        let mut target_ids: Vec<i32> = state.cards.iter()
            .filter(|card| card.is_unit() && !card.destroyed && matches!(card.loc, Loc::Board | Loc::Frontline))
            .map(|card| card.id)
            .collect();
        if me.hq_defense > 0 { target_ids.push(me.hq_card_id); }
        if foe.hq_defense > 0 { target_ids.push(foe.hq_card_id); }
        target_ids.sort_unstable();
        target_ids.dedup();

        for id in &me.hand {
            if self.vm.timed_out() { break; }
            let Some(card) = state.card(*id) else { continue };
            if card.kind == crate::carddb::CardType::Gotcha && card.gotcha_activated > 0 {
                continue;
            }
            if state.play_cost(card) > me.kredits && !(card.kind == crate::carddb::CardType::Gotcha && card.gotcha_activated > 0) {
                continue;
            }
            let Some(def) = db.get(&card.def_id) else { continue };
            if def.keywords & crate::state::kw::DEVELOP != 0
                && !host_invoke::entry_ready(&self.vm, &def.id, "GetChooseSpawnCards")
            {
                continue;
            }
            let raw_branches = def.raw.get("chooseOneCards").and_then(serde_json::Value::as_array);
            let branches = raw_branches.map(Vec::len).unwrap_or(0);
            let choices: Vec<i32> = if branches > 1 { (0..branches as i32).collect() } else { vec![-1] };
            for choice_index in &choices {
                let branch_data = (*choice_index >= 0).then(|| raw_branches.and_then(|items| items.get(*choice_index as usize))).flatten();
                let requires_target = branch_data
                    .and_then(|branch| branch.get("selectTargetOnPlayedFromHand"))
                    .and_then(serde_json::Value::as_bool)
                    .or_else(|| def.raw.get("selectTargetOnPlayedFromHand").and_then(serde_json::Value::as_bool))
                    .unwrap_or(false);
                let known_unit_target = matches!(def.id.as_str(), "card_event_dilemma" | "card_event_suppression_fire");
                if requires_target && !known_unit_target
                    && !host_invoke::entry_ready(&self.vm, &def.id, "CanPlayFromHand")
                {
                    continue;
                }
                let mut targets = Vec::new();
                // Ask the card's own CanPlayFromHand for the chosen branch. A false no-target
                // result means it may require a target even when the CDO flag is absent.
                if let Some(mut probe) = self.fork_for_simulation() {
                    probe.host.ensure_installed(&mut probe.vm);
                    if *choice_index >= 0 {
                        probe.host.set_choose_one_index(&mut probe.vm, *id, Some(*choice_index));
                    }
                    probe.vm.reset_budget();
                    let no_target_ok = probe.host.can_play_from_hand(&mut probe.vm, *id, None).0;
                    if !requires_target && no_target_ok {
                        targets.push(0);
                    }
                    if requires_target || !no_target_ok {
                        for target_id in &target_ids {
                            if self.vm.timed_out() { break; }
                            if known_unit_target && !probe.valid_unit_order_target(&def.id, *target_id) {
                                continue;
                            }
                            let target = probe.host.target_obj(&mut probe.vm, *target_id);
                            if target.is_none() { continue; }
                            probe.vm.reset_budget();
                            if probe.host.can_play_from_hand(&mut probe.vm, *id, target).0 {
                                targets.push(*target_id);
                            }
                        }
                    }
                } else if !requires_target {
                    targets.push(0);
                }
                for target_id in targets {
                    let mut action = Action::default();
                    action.kind = "XActionPlayCardFromHand".into();
                    action.player_id = player_id;
                    action.turn = self.turn;
                    action.card_id = *id;
                    action.card_code = db.native_code(&card.def_id).unwrap_or("").to_string();
                    action.target = target_id;
                    action.target_card_id = target_id;
                    action.choice_index = *choice_index;
                    candidates.push(action);
                }
            }
        }

        for id in &me.board {
            let Some(attacker) = state.card(*id).filter(|card| card.is_unit() && !card.destroyed) else { continue };
            let mut targets: Vec<i32> = foe.board.iter().filter_map(|target_id| {
                state.card(*target_id).filter(|card| card.is_unit() && !card.destroyed).map(|card| card.id)
            }).collect();
            if foe.hq_defense > 0 { targets.push(foe.hq_card_id); }
            for target_id in targets {
                let mut action = Action::default();
                action.kind = "XActionAttackCard".into();
                action.player_id = player_id;
                action.turn = self.turn;
                action.card_id = attacker.id;
                action.target = target_id;
                action.target_card_id = target_id;
                candidates.push(action);
            }

            if attacker.loc == Loc::Board {
                let mut action = Action::default();
                action.kind = "XActionMoveCardToLine".into();
                action.player_id = player_id;
                action.turn = self.turn;
                action.card_id = attacker.id;
                action.location_number = 7;
                candidates.push(action);
            }
        }
        candidates
    }

    /// Return scored legal actions in descending order. An empty list means the caller must
    /// handle a pending selection separately or end the turn.
    pub fn ranked_bot_actions(&self) -> Vec<(f64, Action)> {
        crate::ai::rank_candidates(self, &self.bot_candidates())
    }

    /// The action id the next packet must carry.
    pub fn next_action_id(&self) -> u32 {
        self.last_action_id + 1
    }

    /// Process the recorded server terminal event, which is not a normal wire
    /// action and has no action checksum. Never overwrite a conflicting result.
    pub fn accept_end_match(&mut self, payload: &Json) -> Result<Outcome, SessionError> {
        if payload.get("action_type").and_then(Json::as_str) != Some("ActionEndMatch") {
            return Err(SessionError::InvalidEndMatch("wrong action type".into()));
        }
        let id = payload.get("action_id").and_then(Json::as_u64)
            .and_then(|id| u32::try_from(id).ok())
            .filter(|id| *id > 0)
            .ok_or_else(|| SessionError::InvalidEndMatch("invalid action id".into()))?;
        let text = serde_json::to_string(payload).map_err(|e| SessionError::Malformed(e.to_string()))?;
        let marker = digest(&text);
        if let Some(previous) = self.seen.get(&id) {
            return if *previous == marker { Ok(Outcome::Skipped("duplicate".into())) }
                   else { Err(SessionError::ConflictingDuplicate) };
        }
        if self.terminal_processed { return Err(SessionError::MatchAlreadyEnded); }
        if id != self.last_action_id + 1 { return Err(SessionError::ActionStreamGap); }
        let player = payload.get("player_id").and_then(Json::as_i64)
            .ok_or_else(|| SessionError::InvalidEndMatch("missing player id".into()))?;
        let actor = self.side_of_player(player)?;
        let data = payload.get("action_data").and_then(Json::as_object)
            .ok_or_else(|| SessionError::InvalidEndMatch("missing action data".into()))?;
        let winner_id = data.get("winner_id").and_then(Json::as_i64)
            .ok_or_else(|| SessionError::InvalidEndMatch("missing winner id".into()))?;
        let winner = self.side_of_player(winner_id)?;
        let winner_side = match data.get("winner_side").and_then(Json::as_str) {
            Some("left") => Side::Left,
            Some("right") => Side::Right,
            _ => return Err(SessionError::InvalidEndMatch("invalid winner side".into())),
        };
        if winner != winner_side { return Err(SessionError::InvalidEndMatch("winner id and side disagree".into())); }
        let reason = data.get("reason").and_then(Json::as_str).unwrap_or("");
        match reason {
            "surrender" if actor != winner && !self.vm.state.done => {},
            "Victory_DestroyHQ" if self.vm.state.done && self.vm.state.winner == winner => {},
            "surrender" | "Victory_DestroyHQ" => return Err(SessionError::InvalidEndMatch("terminal outcome contradicts simulated state".into())),
            _ => return Err(SessionError::InvalidEndMatch(format!("unsupported reason: {reason}"))),
        }
        self.vm.state.done = true;
        self.vm.state.winner = winner;
        self.terminal_processed = true;
        self.last_action_id = id;
        self.seen.insert(id, marker);
        Ok(Outcome::Applied)
    }

    /// Start the stream at a packet that is not the first of the match (a replay fixture may begin mid-game).
    pub fn set_cursor(&mut self, last_action_id: u32) {
        self.last_action_id = last_action_id;
    }

    /// Keep the blueprint-visible game clock in step with the session's admission clock.
    ///
    /// `GetTurnNumber` / `IsSideActive` and the card rules read `vm.state.turn` / `vm.state.current`, while the session
    /// decides turn and active side from the admitted packets (`follow_packets`) or from its own engine state. Without
    /// this sync the blueprints would keep reading the state's opening values for the whole replay.
    pub fn sync_clock(&mut self) {
        self.vm.state.turn = self.turn;
        self.vm.state.current = self.active;
    }

    /// The canonical state snapshot of `TRACE_SPEC.md` §3.
    ///
    /// The card set is the authority for zones (`state.cards`), the HQ is reported as a plain number and the
    /// `card_location_*` HQ cards are excluded from `cards` (they are locations, not playable cards).
    pub fn state_snapshot(&self) -> Json {
        use serde_json::json;
        let state = &self.vm.state;
        let mut cards = serde_json::Map::new();
        for card in &state.cards {
            if card.def_id.starts_with("card_location_") {
                continue;
            }
            cards.insert(
                card.id.to_string(),
                json!({
                    "def": card.def_id,
                    "owner": card.owner as i32,
                    "loc": card.loc as i32,
                    "loc_num": card.location_number,
                    "attack": card.attack,
                    "defense": card.defense,
                    "max_defense": card.max_defense,
                    "range": card.range,
                    "cost": state.play_cost(card),
                    "base_cost": card.kredit_cost,
                    "keywords": card.keywords,
                    "veteran": card.veteran,
                    "has_attacked": card.has_attacked,
                    "attack_count_this_turn": card.attack_count_this_turn,
                    "attacks_left": card.attacks_left,
                }),
            );
        }
        json!({
            "turn": self.turn,
            "current": self.active as i32,
            "done": state.done,
            "winner": state.winner as i32,
            "hq": [state.left.hq_defense, state.right.hq_defense],
            "players": {
                "left": {"kredits": state.left.kredits, "kredit_slots": state.left.kredit_slots},
                "right": {"kredits": state.right.kredits, "kredit_slots": state.right.kredit_slots},
            },
            "cards": Json::Object(cards),
        })
    }

    pub fn hq(&self, side: Side) -> i64 {
        if side == Side::Right {
            self.config.hq.1
        } else {
            self.config.hq.0
        }
    }

    /// Subscribe every card in the state to the trigger events its definition declares (the host's
    /// `register_card_triggers`). Needs the card table, so the driver passes it in rather than the session owning it.
    pub fn register_triggers(&mut self, db: &crate::carddb::CardDb) {
        let cards: Vec<crate::state::CardState> = self.vm.state.cards.clone();
        for card in cards {
            if let Some(def) = db.get(&card.def_id) {
                self.vm.state.register_triggers(card.id, &def.used_triggers);
            }
        }
    }

    /// Register triggers for card instances created by blueprint effects after the initial battle setup.
    /// The event/card registration operation is idempotent, so this can safely run at every action boundary.
    fn register_new_card_triggers(&mut self) {
        // Blueprint dispatch can create a bare VM mirror before the host sees the new card. Seed each
        // card's CDO defaults now, so later callbacks such as hasDestruction read the real class value.
        let card_ids: Vec<i32> = self.vm.state.cards.iter().map(|card| card.id).collect();
        for card_id in card_ids {
            let _ = self.host.mirror_of(&mut self.vm, card_id);
        }
        let registrations: Vec<(i32, Vec<String>)> = {
            let Some(db) = self.vm.db.as_ref() else { return };
            self.vm.state.cards.iter().filter_map(|card| {
                let def = db.get(&card.def_id)?;
                if def.used_triggers.is_empty() {
                    return None;
                }
                let registered = def.used_triggers.iter().all(|event| {
                    self.vm.state.subscribers(event).contains(&card.id)
                });
                (!registered).then(|| (card.id, def.used_triggers.clone()))
            }).collect()
        };
        if std::env::var("KARDS_TRIGGER_REG_TRACE").is_ok() && !registrations.is_empty() {
            eprintln!("[trigger-register] new={:?}", registrations.iter().map(|(id, events)| (*id, events.len())).collect::<Vec<_>>());
        }
        for (card_id, events) in registrations {
            self.vm.state.register_triggers(card_id, &events);
            self.host.register_blueprint_card_triggers(&mut self.vm, card_id, &events);
        }
    }

    /// Fire a turn-scoped event. The client's own names are used verbatim, including their casing
    /// (`OnStartofTurn` with a lower-case "o" is what the card definitions declare).
    fn fire_turn_event(&mut self, event: &str) {
        let trace = std::env::var("KARDS_ACCEPT_TRACE").is_ok();
        if trace { eprintln!("[accept]   fire {}", event); }
        self.stats.triggers_fired += crate::triggers::fire(&mut self.vm, event) as u64;
        if trace { eprintln!("[accept]   fired {}, draining", event); }
        self.drain_events();
        if trace { eprintln!("[accept]   drained"); }
    }

    /// Dispatch the events queued while the action's rules ran.
    fn drain_events(&mut self) {
        self.stats.triggers_fired += crate::triggers::drain(&mut self.vm) as u64;
    }

    /// Fire the events a card play triggers: the played card's own `OnPlayedFromHand`, then every other listener's
    /// `OnOtherCardPlayedFromHand` (the blueprint names, exactly as the card definitions declare them).
    fn fire_card_played(&mut self, card_id: i32) {
        if crate::triggers::fire_for_card(&mut self.vm, card_id, "OnPlayedFromHand") {
            self.stats.triggers_fired += 1;
        }
        self.stats.triggers_fired +=
            crate::triggers::fire_with_source(&mut self.vm, "OnOtherCardPlayedFromHand", Some(card_id)) as u64;
    }

    /// Temporary fallback when an action has no blueprint handler mapped yet: it only moves the card between zones and
    /// spends its cost. It is *not* the blueprint's rule (triggers, targets, modifiers are all missing) and is counted
    /// separately so a replay can tell it apart from real engine handling.
    fn fallback_apply(&mut self, action: &Action, side: Side) {
        use crate::state::Loc;
        if action.kind != "XActionPlayCardFromHand" || action.card_id <= 0 {
            return;
        }
        let Some(card) = self.vm.state.card(action.card_id) else { return };
        let (kind, cost) = (card.kind, self.vm.state.play_cost(card));
        let loc = self.vm.state.card(action.card_id).map(|c| c.loc).unwrap_or(Loc::None_);
        if std::env::var("KARDS_SYNC_TRACE").is_ok() {
            let p = self.vm.state.player(side);
            eprintln!("[fallback] card={} cost={} loc={:?} side_kredits={}", action.card_id, cost, loc, p.kredits);
        }
        if loc != Loc::Hand {
            return;
        }
        if !self.vm.state.spend_kredits(side, cost) {
            return;
        }
        // units go to the board, everything else is resolved and goes to the discard pile
        let target = if kind.is_unit() { Loc::Board } else { Loc::Discard };
        self.vm.state.place(action.card_id, target);
        self.stats.fallbacks += 1;
        self.fire_card_played(action.card_id);
        // entering play: the card's own OnEnterPlay, then the other cards' OnOtherCardEnterPlay
        if self.vm.state.card(action.card_id).map(|c| c.is_on_board()).unwrap_or(false) {
            if crate::triggers::fire_for_card(&mut self.vm, action.card_id, "OnEnterPlay") {
                self.stats.triggers_fired += 1;
            }
            self.stats.triggers_fired +=
                crate::triggers::fire_with_source(&mut self.vm, "OnOtherCardEnterPlay", Some(action.card_id)) as u64;
        }
        self.drain_events();
    }

    /// Call one blueprint entry by its qualified name (`<module>.<function>`).
    ///
    /// This is the temporary engine-level dispatch (the `handlers` table maps a wire kind to a `BP_OnlineMatch.*`
    /// entry). The receiver is the singleton the entry's module belongs to, exactly like the Python host's dispatch;
    /// the real per-action argument marshalling lives in `host_invoke`.
    fn run_entry(&mut self, entry: &str, action: &Action) -> crate::value::Value {
        use crate::value::Value;
        let Some(fid) = self.vm.program.func_by_name(entry) else {
            return Value::None;
        };
        let receiver = self.host.receiver_for_entry(&mut self.vm, entry);
        self.vm.run(
            fid,
            vec![receiver, Value::Int(action.card_id), Value::Int(action.target_card_id)],
        )
    }

    // ------------------------------------------------------------------ action dispatch (the Python host path)

    /// The `XActionStartOfTurn` packet: Python `accept` calls `engine.begin_turn(draw=...)` (`sim/session.py:268-278`),
    /// which is `host.invoke_start_turn(current)` (`BP_Logic.StartTurnBySide`, `engine.py:860-869`) followed by the
    /// engine's own per-turn unit flag reset. The engine-level `OnStartofTurn` event keeps the replay baseline while
    /// the blueprint is still a stub.
    fn begin_turn(&mut self, side: Side) {
        self.awaiting_start = false;
        let trace = std::env::var("KARDS_ACCEPT_TRACE").is_ok();
        if host_invoke::entry_ready(&self.vm, "BP_Logic", "StartTurnBySide") {
            if trace { eprintln!("[accept] start-of-turn: blueprint path (BP_Logic.StartTurnBySide)"); }
            if self.host.invoke_start_turn(&mut self.vm, side).is_some() {
                self.blueprint_ran = true;
                self.stats.blueprint_entries += 1;
                self.reset_per_turn_flags(side);
                self.drain_events();
                if host_invoke::entry_ready(&self.vm, "BP_OnlineMatch", "ExecuteAutoPlayCards") {
                    self.vm.call_blueprint(
                        "BP_OnlineMatch.ExecuteAutoPlayCards",
                        vec![crate::value::Value::Obj(self.host.online_match)],
                    );
                    self.drain_events();
                }
                return;
            }
        }
        if trace { eprintln!("[accept] start-of-turn: engine path (OnStartofTurn)"); }
        self.fire_turn_event("OnStartofTurn");
    }

    /// The `XActionEndOfTurn` packet: Python `engine.end_turn` (`engine.py:871-894`) runs the end-of-turn events from
    /// the blueprint's own move-queue item (`host.invoke_end_turn`), then advances the turn counter and flips the
    /// active side (the session does that after this returns, as before). While the entry (or the ActionValue struct
    /// representation it needs) is unavailable, the engine-level `OnEndOfTurn` event keeps the replay baseline.
    fn end_turn(&mut self, side: Side) {
        if self.host.end_turn_ready(&self.vm) {
            if std::env::var("KARDS_ACCEPT_TRACE").is_ok() {
                eprintln!("[accept] end-of-turn: blueprint path (BP_PlayerMoves.AddMoveToPlayerMoveQueue)");
            }
            if self.host.invoke_end_turn(&mut self.vm, side, "endTurnButton").is_some() {
                self.blueprint_ran = true;
                self.stats.blueprint_entries += 1;
                self.drain_events();
                return;
            }
        }
        self.fire_turn_event("OnEndOfTurn");
    }

    /// `engine.py:865-869`: after the blueprint's start of turn the engine clears the active side's per-turn action
    /// flags tracked by CardState. The blueprint computes the number of attacks available.
    fn reset_per_turn_flags(&mut self, side: Side) {
        for card in &mut self.vm.state.cards {
            if card.owner == side && card.is_on_board() {
                card.has_attacked = false;
                card.attack_count_this_turn = 0;
            }
        }
    }

    /// Choose the Python host path for an admitted non-turn action, or fall back to the engine path. `None` from the
    /// `try_*` helpers means "the blueprint entry is not executable yet, or the action's Python path does not apply".
    fn apply_action(&mut self, action: &Action, side: Side) -> Result<Outcome, SessionError> {
        match action.kind.as_str() {
            "XActionPlayCardFromHand" => {
                if let Some(outcome) = self.try_blueprint_play(action) {
                    return outcome;
                }
            }
            "XActionAttackCard" => {
                if let Some(outcome) = self.try_blueprint_attack(action, side) {
                    return Ok(outcome);
                }
            }
            "XActionMoveCardToLine" => {
                if let Some(outcome) = self.try_blueprint_move(action) {
                    return Ok(outcome);
                }
            }
            _ => {}
        }
        self.apply_engine_path(action, side)
    }

    /// The engine path the session has always used: hand the action to the mapped `BP_OnlineMatch` entry and, for a
    /// play, fire the engine-level card-played events. This is the graceful-degradation path while the real
    /// blueprints are stubs.
    fn apply_engine_path(&mut self, action: &Action, side: Side) -> Result<Outcome, SessionError> {
        let other = action.kind.as_str();
        let Some(entry) = self.handlers.get(other).cloned() else {
            let before = self.stats.fallbacks;
            self.fallback_apply(action, side);
            if self.stats.fallbacks != before {
                return Ok(Outcome::Applied);
            }
            self.stats.skipped += 1;
            return Ok(Outcome::Skipped(other.to_string()));
        };
        let value = self.run_entry(&entry, action);
        self.last_result = Some(value);
        if action.kind == "XActionPlayCardFromHand" && action.card_id > 0 {
            self.fire_card_played(action.card_id);
        }
        self.stats.applied += 1;
        Ok(Outcome::Applied)
    }

    /// A play from hand: Python `do_play_card` (`engine.py:612-628`) — a Gotcha from hand is the online-match
    /// receiver's switch (`invoke_online_play_gotcha`), every other card goes through
    /// `BP_OnlineMatch.OpponentActionsPlayCard` on the replay path (the packet carries the verbose payload).
    fn try_blueprint_play(&mut self, action: &Action) -> Option<Result<Outcome, SessionError>> {
        if action.card_id <= 0 {
            return None;
        }
        let (kind, loc, owner, def_id, cost, activated) = match self.vm.state.card(action.card_id) {
            Some(card) => (card.kind, card.loc, card.owner, card.def_id.clone(), self.vm.state.play_cost(card), card.gotcha_activated > 0),
            None => return None,
        };
        if loc != crate::state::Loc::Hand {
            return None;
        }
        if !action.card_code.is_empty() {
            let expected = self.vm.state.card(action.card_id)
                .and_then(|card| self.vm.db.as_deref().and_then(|db| db.native_code(&card.def_id)));
            if expected.is_some_and(|expected| expected != action.card_code) {
                return Some(Err(SessionError::CardCodeMismatch));
            }
        }
        if !self.follow_packets && (owner != self.active
            || (cost > self.vm.state.player(owner).kredits && !(kind == crate::carddb::CardType::Gotcha && activated)))
        {
            return Some(Err(SessionError::IllegalAction));
        }
        let mut verbose = action.verbose();
        if matches!(def_id.as_str(), "card_event_dilemma" | "card_event_suppression_fire") {
            let target = if action.target_card_id > 0 { action.target_card_id } else { action.target };
            if !self.valid_unit_order_target(&def_id, target) {
                return Some(Err(SessionError::IllegalAction));
            }
            verbose.target_card_id = Some(target);
        }
        if std::env::var("KARDS_HOST_TRACE").is_ok() {
            eprintln!(
                "[host] try_blueprint_play card={} kind={:?} loc={:?} locationNumber={} target={} choice={}",
                action.card_id, kind, loc, action.location_number, action.target_card_id, action.choice_index
            );
        }
        if kind == crate::carddb::CardType::Gotcha {
            if !host_invoke::entry_ready(&self.vm, "BP_OnlineMatch", "ReceiveActionPlayCardFromHand") {
                return None;
            }
            self.host.invoke_online_play_gotcha(&mut self.vm, &verbose)?;
        } else {
            if !host_invoke::entry_ready(&self.vm, "BP_OnlineMatch", "OpponentActionsPlayCard") {
                return None;
            }
            match self.host.invoke_online_play_card(&mut self.vm, &verbose) {
                Some(true) => {}
                Some(false) => return Some(Err(SessionError::IllegalAction)),
                None => return None,
            }
        }
        self.blueprint_ran = true;
        self.stats.blueprint_entries += 1;
        self.apply_missing_card_effect(&def_id, action.card_id, owner, verbose.target_card_id.unwrap_or(0));
        self.drain_events();
        self.stats.applied += 1;
        Some(Ok(Outcome::Applied))
    }

    fn valid_unit_order_target(&mut self, order: &str, target: i32) -> bool {
        if !self.vm.state.card(target).is_some_and(|card| card.is_unit() && !card.destroyed && card.is_on_board()) {
            return false;
        }
        if order == "card_event_suppression_fire" {
            if let Some(mirror) = self.host.mirror_of(&mut self.vm, target) {
                return !crate::prims::has_custom_ability(
                    &mut self.vm, crate::value::Value::Obj(mirror), "cantBeSuppressed",
                );
            }
        }
        true
    }

    /// Fallbacks for the omitted card modules, following the shipped Blueprint bytecode.
    fn apply_missing_card_effect(&mut self, name: &str, source: i32, side: Side, target: i32) {
        use crate::carddb::CardType;
        use crate::value::Value::{Bool, Int, Obj};
        if name == "card_event_raid" {
            if !host_invoke::entry_ready(&self.vm, name, "OnStartOfTurn") {
                self.vm.state.raid_turns.push((side.opposite(), self.turn + 1));
            }
            return;
        }
        if host_invoke::entry_ready(&self.vm, name, "OnPlayedFromHand") {
            return;
        }
        let receiver = Obj(self.host.card_functions);
        match name {
            "card_event_protected_convoy" => {
                self.host.invoke_spawn_card_in_hand(&mut self.vm, side, "card_event_production", source);
                self.host.invoke_spawn_card_in_hand(&mut self.vm, side, "card_event_plan", source);
            }
            "card_unit_middlesex_regiment" => {
                self.host.invoke_spawn_card_in_hand(&mut self.vm, side, "card_unit_garrison", source);
            }
            "card_event_plan" => {
                self.host.invoke_draw_cards(&mut self.vm, side, 1, source);
            }
            "card_event_production" => {
                host_invoke::call_entry(&mut self.vm, "BP_CardFunctions.GiveKreditsBySide", receiver,
                    vec![Int(side as i32), Int(1), Int(source)]);
            }
            "card_event_dilemma" => {
                let Some(card) = self.vm.state.card(target) else { return };
                let attack = card.attack;
                let default_cost = self.vm.db.as_ref().and_then(|db| db.get(&card.def_id)).map_or(0, |def| def.operation_cost);
                let Some(mirror) = self.host.mirror_of(&mut self.vm, target) else { return };
                let base = host_invoke::get_var(&self.vm, mirror, "operationCost");
                let base = if base == crate::value::Value::None { default_cost } else { base.as_int() };
                let modifier = host_invoke::get_var(&self.vm, mirror, "operationCostBuff").as_int();
                let cost = base.saturating_add(modifier).max(0);
                host_invoke::call_entry(&mut self.vm, "BP_CardFunctions.ChangeAttack", receiver.clone(),
                    vec![Obj(mirror), Int(source), Int(cost), Int(2), Bool(false)]);
                host_invoke::call_entry(&mut self.vm, "BP_CardFunctions.ChangeOperationCost", receiver,
                    vec![Obj(mirror), Int(source), Int(attack), Int(2), Bool(false), Bool(false), Bool(false)]);
            }
            "card_event_suppression_fire" => {
                host_invoke::call_entry(&mut self.vm, "BP_CardFunctions.SuppressUnit", receiver, vec![Int(target), Int(source)]);
                let air = self.vm.state.cards.iter().any(|card| card.owner == side && card.is_on_board() && !card.destroyed
                    && matches!(card.kind, CardType::Fighter | CardType::Bomber));
                if air {
                    self.host.invoke_draw_cards(&mut self.vm, side, 1, source);
                }
            }
            _ => {}
        }
    }

    /// An attack: Python `do_attack` (`engine.py:630-647`) — `BP_PlayerMoves.AttemptToAttack` checks and queues it,
    /// `BP_CardFunctions.AttackCard` resolves damage/destruction/triggers.
    fn try_blueprint_attack(&mut self, action: &Action, side: Side) -> Option<Outcome> {
        if !host_invoke::entry_ready(&self.vm, "BP_PlayerMoves", "AttemptToAttack") {
            return None;
        }
        if !host_invoke::entry_ready(&self.vm, "BP_CardFunctions", "AttackCard") {
            return None;
        }
        let attacker_id = action.card_id;
        let attacker = self.vm.state.card(attacker_id)?.clone();
        if !attacker.is_unit() || attacker.owner != side {
            return None;
        }
        let defender = self.sim_attack_target(action, side);
        let legal = self.host.invoke_attempt_to_attack(&mut self.vm, attacker_id, defender)?;
        self.blueprint_ran = true;
        self.stats.blueprint_entries += 1;
        if !legal {
            self.last_attack_refused = true;
            // Python rejects an illegal attack; the admission layer here does not judge legality yet, so the action is
            // counted as applied with no effect (the blueprint reported it as illegal).
            self.stats.applied += 1;
            return Some(Outcome::Applied);
        }
        self.host.invoke_attack_card(&mut self.vm, attacker_id, defender)?;
        self.stats.blueprint_entries += 1;
        self.drain_events();
        self.stats.applied += 1;
        Some(Outcome::Applied)
    }

    /// A move to the frontline: Python `do_move(to_front=True)` (`engine.py:649-666`) — `BP_CardFunctions.MoveCardToFrontline`
    /// pays the movement cost, applies the same-turn rules and moves the card.
    fn try_blueprint_move(&mut self, action: &Action) -> Option<Outcome> {
        if !host_invoke::entry_ready(&self.vm, "BP_CardFunctions", "MoveCardToFrontline") {
            return None;
        }
        let card = self.vm.state.card(action.card_id)?.clone();
        // a card that is already on the frontline makes the action illegal in Python; the engine path keeps counting
        // the admitted packet (see the report), and the blueprint is not asked to move it again
        if card.loc == crate::state::Loc::Frontline {
            return None;
        }
        let old_location = host_invoke::client_location(&card);
        self.host.invoke_move_card_to_frontline(
            &mut self.vm,
            card.id,
            old_location,
            crate::state::Loc::Frontline as i32,
        )?;
        self.blueprint_ran = true;
        self.stats.blueprint_entries += 1;
        self.drain_events();
        self.stats.applied += 1;
        Some(Outcome::Applied)
    }

    /// The Python `session._sim_target(..., attack=True)` + `engine.do_attack` addressing (`session.py:233-240`,
    /// `engine.py:630-647`): the wire carries the enemy HQ as its card id, the engine addresses it as 0 and the
    /// blueprint takes it back as the HQ card id; a unit target stays its instance id.
    fn sim_attack_target(&self, action: &Action, side: Side) -> i32 {
        let target = action.target;
        if target <= 0 {
            return -1;
        }
        let own_hq = self.vm.state.player(side).hq_card_id;
        let enemy_hq = self.vm.state.player(side.opposite()).hq_card_id;
        if target == own_hq {
            return -1;
        }
        if target == enemy_hq {
            return enemy_hq;
        }
        target
    }

    pub fn attack_target_exists(&self, action: &Action, side: Side) -> bool {
        let target = self.sim_attack_target(action, side);
        target > 0 && self.vm.state.card(target).is_some()
    }

    /// The Python replay driver treats the recorded card id as authoritative when its copy is
    /// still owned by the acting player but our simulated zone differs. It moves deck/discard
    /// copies back to hand (or a board copy that should have been bounced) before validating the
    /// card code and applying the play. Keep this recovery narrow and visible in the audit stats.
    pub fn reconcile_play_source(&mut self, action: &Action, side: Side) -> bool {
        use crate::state::Loc;
        if !self.can_reconcile_play_source(action, side) {
            return false;
        }
        if let Some(card) = self.vm.state.card_mut(action.card_id) {
            card.destroyed = false;
        }
        self.vm.state.place(action.card_id, Loc::Hand);
        self.stats.source_resyncs += 1;
        true
    }

    pub fn can_reconcile_play_source(&self, action: &Action, side: Side) -> bool {
        use crate::state::Loc;
        if action.kind != "XActionPlayCardFromHand" || action.card_id <= 0 {
            return false;
        }
        let Some(card) = self.vm.state.card(action.card_id) else { return false };
        card.owner == side
            && matches!(card.loc, Loc::Deck | Loc::Discard | Loc::Board | Loc::Frontline)
    }

    /// `engine.py::new_client_location` (604-610): where the card would land after being played — an order goes to the
    /// discard pile, a unit to the frontline when its side may enter it and there is room, else its support line.
    fn new_client_location(&self, card: &crate::state::CardState) -> i32 {
        if card.kind.is_order() {
            return 8;
        }
        if card.kind.is_unit()
            && self.can_enter_frontline(card.owner)
            && self.frontline_count(card.owner) < host_invoke::MAX_CARDS_PER_ROW
        {
            return 7;
        }
        if card.owner == Side::Left {
            5
        } else {
            6
        }
    }

    /// `engine.py:247-249`: the frontline may be entered by the side that owns it (or nobody yet).
    fn can_enter_frontline(&self, side: Side) -> bool {
        self.vm.state.frontline_owner == Side::None_ || self.vm.state.frontline_owner == side
    }

    /// `engine.py:244-245`: how many of `side`'s units stand on the frontline.
    fn frontline_count(&self, side: Side) -> usize {
        self.vm
            .state
            .cards
            .iter()
            .filter(|card| card.loc == crate::state::Loc::Frontline && card.owner == side)
            .count()
    }

    fn side_of_player(&self, player_id: i64) -> Result<Side, SessionError> {
        match self.config.players.iter().position(|p| *p == player_id) {
            Some(0) => Ok(Side::Left),
            Some(1) => Ok(Side::Right),
            _ => Err(SessionError::UnknownActor),
        }
    }

    /// Admit a packet and apply it. After the action's blueprint path ran, everything the blueprints wrote into the
    /// card mirrors (value/zone changes) is pushed back into the engine state — Python does this per trigger dispatch
    /// (`host_base.py::sync_back`), the Rust driver does it at the action boundary. When the packet went through the
    /// engine-level fallback instead, the mirrors are refreshed *from* the engine: the fallback and the primitives own
    /// the state, and a stale mirror must never overwrite their changes.
    pub fn accept(&mut self, packet: &str) -> Result<Outcome, SessionError> {
        self.blueprint_ran = false;
        self.last_attack_refused = false;
        let outcome = self.accept_inner(packet);
        let trace = std::env::var("KARDS_SYNC_TRACE").is_ok();
        if self.blueprint_ran {
            let synced = self.host.sync_all_back(&mut self.vm);
            self.register_new_card_triggers();
            if trace {
                eprintln!("[sync] blueprint path: pushed {} card mirror(s) into the engine, outcome={:?}", synced, outcome);
            }
        } else {
            self.host.refresh_all_mirrors(&mut self.vm);
            if trace {
                eprintln!("[sync] engine path: refreshed mirrors from the engine, outcome={:?}", outcome);
            }
        }
        outcome
    }

    fn accept_inner(&mut self, packet: &str) -> Result<Outcome, SessionError> {
        self.stats.packets += 1;
        self.vm.reset_budget();
        let decoded = codec::decode(packet).map_err(SessionError::Malformed)?;
        let text = decoded.text;
        let payload: Json = serde_json::from_str(&text).map_err(|e| SessionError::Malformed(e.to_string()))?;

        let mut action = Action::from_payload(&payload);
        // the wire's end-of-turn packet is numbered one turn ahead (the server increments before echoing it)
        action.turn = normalize_turn(&action.kind, action.turn, self.turn);
        let action_id = action.id;
        let kind = action.kind.clone();
        let player_id = action.player_id;
        let turn = action.turn;

        // 1. duplicates (a conflicting duplicate is a protocol violation, a repeated one is a no-op)
        let marker = digest(&text);
        if let Some(previous) = self.seen.get(&action_id) {
            if *previous != marker {
                return Err(SessionError::ConflictingDuplicate);
            }
            return Ok(Outcome::Skipped("duplicate".into()));
        }
        if self.terminal_processed { return Err(SessionError::MatchAlreadyEnded); }
        // 2. the stream must be contiguous
        if action_id != self.last_action_id + 1 {
            return Err(SessionError::ActionStreamGap);
        }
        // Turn transition messages can be sent by the previous player; their explicit side identifies the turn.
        let sender_side = self.side_of_player(player_id)?;
        let side = if matches!(kind.as_str(), "XActionStartOfTurn" | "XActionEndOfTurn") {
            match payload.get("sub_actions").and_then(|data| data.get("side")).and_then(Json::as_str) {
                Some(side) if side.eq_ignore_ascii_case("left") => Side::Left,
                Some(side) if side.eq_ignore_ascii_case("right") => Side::Right,
                Some(_) => return Err(SessionError::ActorOrTurnMismatch),
                None => sender_side,
            }
        } else {
            sender_side
        };
        if self.follow_packets {
            // the packet drives the clock: the simulated state cannot (handlers are not ported yet)
            self.turn = turn;
            self.active = side;
        } else if side != self.active || turn != self.turn {
            return Err(SessionError::ActorOrTurnMismatch);
        }
        // Admitted: the blueprint-visible clock follows the session clock from here on (primitives read it).
        self.sync_clock();
        // The driver installs the opening position after `Session::new` (the replay example does), so the host's card
        // mirrors/`AllCardsInBattle` may need one (re)build before the first action runs.
        self.host.ensure_installed(&mut self.vm);
        // Python `engine.apply` mirrors its "an action is being processed" flag onto the game state and resets the
        // effect budget before any blueprint runs (`kismet/sim/engine.py:538-547`, host_base.py:1464-1471).
        self.host.prepare(&mut self.vm);

        let data = payload.get("sub_actions").cloned().unwrap_or(Json::Null);
        let is_hand_selection = kind == "HT" || kind == "XActionHandTargetSelected";
        if is_hand_selection {
            let source = slot(&data, "0").unwrap_or(0) as i32;
            let chosen = slot(&data, "1").ok_or(SessionError::InvalidHandSelection)? as i32;
            let source_card = self.vm.state.card(source).cloned();
            let target_card = self.vm.state.card(chosen).cloned();
            let has_any_hand_card = self.vm.state.cards.iter().any(|card|
                card.owner == side && card.loc == crate::state::Loc::Hand);
            let empty_hand = chosen == 0 && (!has_any_hand_card ||
                matches!(self.host.has_legal_hand_target(&mut self.vm, source), Some(false)));
            if self.vm.state.pending_hand_selection != Some(source)
                || source_card.as_ref().is_none_or(|card| card.owner != side)
                || (!empty_hand && target_card.is_none_or(|card| card.owner != side || card.loc != crate::state::Loc::Hand))
            {
                return Err(SessionError::InvalidHandSelection);
            }
            let source_card = source_card.expect("validated source");
            if !host_invoke::entry_ready(&self.vm, &source_card.def_id, "OnHandTargetSelected") {
                return Err(SessionError::HandSelectionUnavailable);
            }
            self.vm.state.pending_hand_selection = None;
            self.host.set_action_process(&mut self.vm, true);
            let invoked = self.host.invoke_bare_event(&mut self.vm, source, "OnHandTargetSelected",
                vec![crate::value::Value::Int(chosen), crate::value::Value::Int(0)]);
            if invoked {
                let played = self.host.mirror_of(&mut self.vm, source)
                    .map(crate::value::Value::Obj).unwrap_or(crate::value::Value::None);
                if host_invoke::entry_exists(&self.vm, "BP_CardFunctions", "HandleExtraPlayTriggersAfterSelectHandCard") {
                    host_invoke::call_entry(
                        &mut self.vm,
                        "BP_CardFunctions.HandleExtraPlayTriggersAfterSelectHandCard",
                        crate::value::Value::Obj(self.host.card_functions),
                        vec![played.clone()],
                    );
                }
                let execute_wait = host_invoke::call_entry(
                    &mut self.vm,
                    "BP_GameState_Battle.GetExecuteWaitPlayFromHand",
                    crate::value::Value::Obj(self.host.game_state_ref),
                    vec![],
                ).and_then(|(_, outs)| outs.first().map(crate::value::Value::as_bool)).unwrap_or(false);
                if execute_wait && host_invoke::entry_exists(&self.vm, "BP_CardFunctions", "AfterWaitCardPlayFromHand") {
                    host_invoke::call_entry(
                        &mut self.vm,
                        "BP_CardFunctions.AfterWaitCardPlayFromHand",
                        crate::value::Value::Obj(self.host.card_functions),
                        vec![played, crate::value::Value::Int(chosen)],
                    );
                }
                if host_invoke::entry_exists(&self.vm, "BP_OnlineMatch", "ExecuteAutoPlayCards") {
                    host_invoke::call_entry(
                        &mut self.vm,
                        "BP_OnlineMatch.ExecuteAutoPlayCards",
                        crate::value::Value::Obj(self.host.online_match),
                        vec![],
                    );
                }
            }
            self.host.set_action_process(&mut self.vm, false);
            if !invoked || self.vm.budget_hit.is_some() {
                return Err(SessionError::HandSelectionUnavailable);
            }
            self.blueprint_ran = true;
            self.drain_events();
            self.last_action_id = action_id;
            self.seen.insert(action_id, marker);
            self.stats.applied += 1;
            return Ok(Outcome::Applied);
        }
        if kind == "CS" || kind == "XActionCardToDrawSelected" {
            let source = slot(&data, "0").unwrap_or(0) as i32;
            let chosen = slot(&data, "1").unwrap_or(-1) as i32;
            let name = data.get("cardNameToSpawn").and_then(Json::as_str).unwrap_or("");
            let is_effect = slot(&data, "3").unwrap_or(0) != 0;
            let named_choice = !name.is_empty() && self.vm.db.as_ref().is_some_and(|db| db.resolve(name).is_some());
            if std::env::var("KARDS_SELECTION_TRACE").is_ok() {
                eprintln!("[selection] action={} source={} chosen={} name={} is_effect={} pending={:?} named_choice={}", action_id, source, chosen, name, is_effect, self.vm.state.pending_card_selection, named_choice);
            }
            let source_is_valid = self.vm.state.card(source).is_some_and(|card| card.owner == side);
            // A generated-card ID can diverge when the server and replay resolve two queued effects in a
            // different order. The pending blueprint selection is the authoritative source for the choice:
            // accept that alias only when the selected named card and effect flag match the pending offer, and
            // the pending source belongs to the acting side. This keeps the blueprint processing the choice
            // for the actual pending effect instead of rejecting it based on a stale generated ID in the packet.
            let pending_source = (!source_is_valid && named_choice)
                .then(|| self.vm.state.pending_card_selection.as_ref())
                .flatten()
                .filter(|pending| {
                    pending.source != source
                        && pending.is_effect == is_effect
                        && pending.names.iter().any(|candidate| candidate == name)
                })
                .and_then(|pending| {
                    self.vm.state.card(pending.source)
                        .filter(|card| card.owner == side)
                        .map(|_| pending.source)
                });
            let effective_source = if source_is_valid {
                source
            } else if let Some(pending_source) = pending_source {
                pending_source
            } else {
                return Err(SessionError::InvalidCardSelection);
            };
            if chosen < 0 {
                return Err(SessionError::InvalidCardSelection);
            }
            // Match the Python replay protocol: the client's CS choice is
            // authoritative even when the local randomized offer is absent or
            // differs. The selected-card blueprint still validates and applies
            // the named discovery or exact deck-card draw.
            let entry_ready = if named_choice {
                host_invoke::entry_ready(&self.vm, "BP_OnlineMatch", "OpponentActionsCardToDrawSelected")
            } else {
                host_invoke::entry_ready(&self.vm, "BP_CardFunctions", "ExecuteScryingEffectBySide")
            };
            if !entry_ready { return Err(SessionError::CardSelectionUnverified); }
            self.vm.state.pending_card_selection = None;
            self.host.set_action_process(&mut self.vm, true);
            let invoked = if named_choice {
                self.host.invoke_online_card_selected(&mut self.vm, effective_source, chosen, name, is_effect)
            } else {
                self.host.invoke_draw_specific_card(&mut self.vm, side, chosen, effective_source)
            };
            self.host.set_action_process(&mut self.vm, false);
            if invoked != Some(true) || self.vm.budget_hit.is_some() {
                return Err(SessionError::CardSelectionUnverified);
            }
            self.blueprint_ran = true;
            self.drain_events();
            self.last_action_id = action_id;
            self.seen.insert(action_id, marker);
            self.stats.applied += 1;
            return Ok(Outcome::Applied);
        }
        if self.vm.state.pending_hand_selection.is_some() || self.vm.state.pending_card_selection.is_some() {
            return Err(SessionError::SelectionRequired);
        }
        if self.awaiting_start && kind != "XActionStartOfTurn" {
            return Err(SessionError::TurnStartRequired);
        }
        // 4. the HQ checksum: every non-selection packet carries the acting side's expected HQ value
        let carried = data
            .get(&self.config.checksum_key)
            .and_then(|v| match v {
                Json::String(s) => s.parse::<i64>().ok(),
                Json::Number(n) => n.as_i64(),
                _ => None,
            })
            .unwrap_or(-1);
        if self.follow_packets {
            // follower mode: the packet's own checksum becomes the expected value for that side (the simulated HQ
            // cannot be computed without the engine handlers, so enforcing it here would only produce noise)
            if sender_side == Side::Right {
                self.config.hq.1 = carried;
            } else {
                self.config.hq.0 = carried;
            }
        } else if carried != self.hq(sender_side) {
            return Err(SessionError::HqChecksumMismatch);
        }

        // Python performs its explicit card-zone resync only after actor/turn and HQ admission.
        self.reconcile_play_source(&action, side);

        self.last_action_id = action_id;
        self.seen.insert(action_id, marker);

        self.host.set_action_process(&mut self.vm, true);
        let outcome = match kind.as_str() {
            "XActionStartOfTurn" => {
                let trace = std::env::var("KARDS_ACCEPT_TRACE").is_ok();
                if trace { eprintln!("[accept] start-of-turn: before begin_turn"); }
                self.stats.applied += 1;
                self.begin_turn(side);
                if trace { eprintln!("[accept] start-of-turn: after begin_turn"); }
                Ok(Outcome::Applied)
            }
            "XActionEndOfTurn" => {
                self.end_turn(side);
                // The online client resets its per-turn instance counter at this boundary.
                // The headless turn path can bypass that branch of the online receiver.
                host_invoke::call_entry(
                    &mut self.vm,
                    "BP_GameState_Battle.ResetCardsCreatedThisTurn",
                    crate::value::Value::Obj(self.host.game_state_ref),
                    Vec::new(),
                );
                self.turn += 1;
                self.vm.state.raid_turns.retain(|&(_, turn)| turn >= self.turn);
                self.active = self.active.opposite();
                self.awaiting_start = true;
                self.sync_clock();
                self.stats.applied += 1;
                Ok(Outcome::Applied)
            }
            _ => self.apply_action(&action, side),
        };
        self.host.set_action_process(&mut self.vm, false);
        // `StartTurnBySide` performs the turn-start draw and its card triggers.
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encode_with_key;
    use crate::ir::{Func, Op, Program};
    use crate::value::{Arena, Value};
    use crate::vm::{Builtins, Prim, PrimsCtx, Vm};
    use std::collections::HashMap;
    use std::sync::Arc;

    const KEY47: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstu";

    struct NoPrims;
    impl Builtins for NoPrims {
        fn call(&mut self, _id: u16, _a: &[Value], _arena: &mut Arena, _ctx: &mut PrimsCtx) -> Prim {
            Prim::Done(Value::None)
        }
    }

    fn empty_vm() -> Vm {
        Vm::new(Arc::new(Program::new(vec![], 0)), Box::new(NoPrims))
    }

    /// A one-function program named `name` that returns 7.
    fn returns_seven(name: &str) -> Vm {
        let body = vec![
            Op::LoadConst { dst: 0, value: Value::Int(7) },
            Op::Return { src: Some(0) },
        ];
        let mut program = Program::new(vec![Func::new(0, 1, body)], 0);
        program.names = vec![name.to_string()];
        Vm::new(Arc::new(program), Box::new(NoPrims))
    }

    fn packet(action_id: u32, kind: &str, player: i64, turn: i32, checksum: i64) -> String {
        let payload = format!(
            r#"{{"action_id":{},"action_type":"{}","player_id":{},"turn_number":{},"sub_actions":{{"76":"{}"}}}}"#,
            action_id, kind, player, turn, checksum
        );
        encode_with_key(&payload, action_id, 0, KEY47).expect("encode")
    }

    fn play_packet_with_card(action_id: u32, card: i32) -> String {
        let payload = format!(
            r#"{{"action_id":{},"action_type":"XActionPlayCardFromHand","player_id":81503,"turn_number":1,"sub_actions":{{"0":"{}","76":"20"}}}}"#,
            action_id, card
        );
        encode_with_key(&payload, action_id, 0, KEY47).expect("encode")
    }

    fn session() -> Session {
        session_with(empty_vm(), HashMap::new())
    }

    fn session_with(vm: Vm, handlers: HashMap<String, String>) -> Session {
        Session::new(
            SessionConfig {
                checksum_key: "76".to_string(),
                players: vec![81503, 81504],
                first_side: Side::Left,
                hq: (20, 20),
            },
            vm,
            handlers,
        )
    }

    #[test]
    fn simulation_fork_copies_mutable_vm_and_state() {
        use crate::carddb::CardType;
        use crate::state::{CardState, Loc};
        let mut vm = Vm::new(Arc::new(Program::new(vec![], 0)), Box::new(crate::prims::Prims));
        let mut card = CardState::new(77, "card_unit_test", "test", Side::Left, CardType::Infantry);
        card.loc = Loc::Hand;
        vm.state.add_card(card);
        vm.state.left.hand.push(77);
        let session = session_with(vm, HashMap::new());
        let mut branch = session.fork_for_simulation().expect("Prims supports isolated forks");

        branch.vm.state.card_mut(77).unwrap().attack = 9;
        branch.vm.arena.alloc(crate::value::Obj::new(0));
        assert_eq!(branch.vm.state.card(77).unwrap().attack, 9);
        assert_eq!(session.vm.state.card(77).unwrap().attack, 0, "candidate state cannot mutate the live match");
        assert_eq!(branch.vm.arena.objects.len(), session.vm.arena.objects.len() + 1);
    }

    #[test]
    fn hand_selection_requires_pending_source_and_runs_its_continuation() {
        use crate::carddb::CardType;
        use crate::ir::{Func, Op, Program};
        use crate::state::{CardState, Loc};
        let mut program = Program::with_strings(
            vec!["selected".to_string()],
            vec![
                Func::new(2, 2, vec![Op::Return { src: None }]),
                Func::new(3, 3, vec![Op::StoreIvar { obj: 0, field: 0, src: 1 }, Op::Return { src: None }]),
            ], 0);
        program.names = vec!["U_CardFunctionsNotifier.NotifySelectHandTargetPending".into(),
                             "card_event_pick.OnHandTargetSelected".into()];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(NoPrims));
        let mut source = CardState::new(77, "card_event_pick", "pick", Side::Left, CardType::Order);
        source.loc = Loc::Discard;
        vm.state.add_card(source);
        let mut chosen = CardState::new(58, "card_unit_chosen", "chosen", Side::Left, CardType::Infantry);
        chosen.loc = Loc::Hand;
        vm.state.add_card(chosen);
        let mut s = session_with(vm, HashMap::new());
        s.awaiting_start = false;
        let select = |source, target| {
            let text = format!(r#"{{"action_id":1,"action_type":"XActionHandTargetSelected","player_id":81503,"turn_number":1,"sub_actions":{{"0":"{}","1":"{}"}}}}"#, source, target);
            encode_with_key(&text, 1, 0, KEY47).unwrap()
        };
        assert_eq!(s.accept(&select(77, 58)), Err(SessionError::InvalidHandSelection));
        s.vm.run(0, vec![Value::None, Value::Int(77)]);
        assert_eq!(s.vm.state.pending_hand_selection, Some(77));
        assert_eq!(s.accept(&select(77, 999)), Err(SessionError::InvalidHandSelection));
        assert_eq!(s.vm.state.pending_hand_selection, Some(77));
        assert_eq!(s.accept(&packet(1, "XActionEndOfTurn", 81503, 1, 20)), Err(SessionError::SelectionRequired));
        assert_eq!(s.accept(&select(77, 58)), Ok(Outcome::Applied));
        let mirror = s.vm.arena.card_objs[&77];
        assert_eq!(s.vm.arena.get_var(mirror, 0), Value::Int(58));
        assert_eq!(s.vm.state.pending_hand_selection, None);
        assert_eq!(s.next_action_id(), 2);
    }

    #[test]
    fn empty_hand_selection_runs_the_zero_target_continuation() {
        use crate::carddb::CardType;
        use crate::ir::{Func, Op, Program};
        use crate::state::{CardState, Loc};
        let mut program = Program::with_strings(vec!["selected".into()], vec![
            Func::new(2, 2, vec![Op::Return { src: None }]),
            Func::new(3, 3, vec![Op::StoreIvar { obj: 0, field: 0, src: 1 }, Op::Return { src: None }]),
        ], 0);
        program.names = vec!["U_CardFunctionsNotifier.NotifySelectHandTargetPending".into(),
                             "card_unit_recon.OnHandTargetSelected".into()];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(NoPrims));
        vm.state.add_card(CardState::new(77, "card_unit_recon", "recon", Side::Left, CardType::Infantry));
        vm.state.place(77, Loc::Board);
        vm.state.add_card(CardState::new(58, "card_unit_other", "other", Side::Left, CardType::Infantry));
        vm.state.place(58, Loc::Hand);
        let mut s = session_with(vm, HashMap::new());
        s.awaiting_start = false;
        let text = r#"{"action_id":1,"action_type":"XActionHandTargetSelected","player_id":81503,"turn_number":1,"sub_actions":{"0":"77","1":"0"}}"#;
        let selection = encode_with_key(text, 1, 0, KEY47).unwrap();
        s.vm.run(0, vec![Value::None, Value::Int(77)]);
        assert_eq!(s.accept(&selection), Err(SessionError::InvalidHandSelection));
        s.vm.state.place(58, Loc::Discard);
        assert_eq!(s.accept(&selection), Ok(Outcome::Applied));
        assert_eq!(s.vm.state.pending_hand_selection, None);
        assert_eq!(s.vm.arena.get_var(s.vm.arena.card_objs[&77], 0), Value::Int(0));
    }

    #[test]
    fn card_selection_checks_notified_candidates_before_running_continuation() {
        use crate::carddb::CardType;
        use crate::ir::{Func, Op, Program};
        use crate::state::{CardState, Loc};
        let mut continuation = Func::new(2, 3, vec![
            Op::LoadConst { dst: 0, value: Value::Int(1) }, Op::Return { src: None },
        ]);
        continuation.outs = vec![2];
        let mut program = Program::with_strings(
            vec!["card_event_rain1_mist".to_string()],
            vec![Func::new(5, 5, vec![Op::Return { src: None }]), continuation], 0);
        program.names = vec!["U_CardFunctionsNotifier.NotifySelectCardToDrawPending".into(),
                             "BP_OnlineMatch.OpponentActionsCardToDrawSelected".into()];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(NoPrims));
        let cards = r#"[
            {"id":"card_event_rain1_mist","type":"Order"},
            {"id":"card_event_sunny1_blue_sky","type":"Order"}
        ]"#;
        vm.db = Some(std::sync::Arc::new(crate::carddb::CardDb::from_json(cards).unwrap()));
        let mut source = CardState::new(38, "card_event_overcast", "overcast", Side::Left, CardType::Order);
        source.loc = Loc::Discard;
        vm.state.add_card(source);
        let mut s = session_with(vm, HashMap::new());
        s.awaiting_start = false;
        let packet_for = |source: i32, name: &str| {
            let text = format!(r#"{{"action_id":1,"action_type":"XActionCardToDrawSelected","player_id":81503,"turn_number":1,"sub_actions":{{"0":"{}","1":"1","cardNameToSpawn":"{}"}}}}"#, source, name);
            encode_with_key(&text, 1, 0, KEY47).unwrap()
        };
        let options = s.vm.arena.alloc_list(vec![Value::Str(0)]);
        s.vm.run(0, vec![Value::None, Value::Int(38), Value::Bool(false), Value::List(options), Value::Bool(false)]);
        assert_eq!(s.accept(&packet_for(99, "card_event_sunny1_blue_sky")), Err(SessionError::InvalidCardSelection));
        assert_eq!(s.next_action_id(), 1);
        assert_eq!(s.accept(&packet_for(99, "card_event_rain1_mist")), Ok(Outcome::Applied));
        assert!(s.vm.state.pending_card_selection.is_none());
        assert_eq!(s.next_action_id(), 2);
    }

    #[test]
    fn dispatches_an_admitted_action_to_its_blueprint_entry() {
        let mut handlers = HashMap::new();
        handlers.insert("XActionPlayCardFromHand".to_string(), "BP_OnlineMatch.OnPlay".to_string());
        let mut s = session_with(returns_seven("BP_OnlineMatch.OnPlay"), handlers);
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.accept(&packet(2, "XActionPlayCardFromHand", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.last_result, Some(Value::Int(7)), "the blueprint entry ran");
        assert_eq!(s.stats.applied, 2);
    }

    #[test]
    fn fallback_moves_a_played_unit_to_the_board_and_spends_its_cost() {
        use crate::carddb::CardType;
        use crate::state::{CardState, Loc};
        let vm = {
            let mut v = empty_vm();
            v.state.add_card(CardState::new(77, "card_unit_x", "x", Side::Left, CardType::Infantry));
            v.state.card_mut(77).unwrap().loc = Loc::Hand;
            v.state.card_mut(77).unwrap().kredit_cost = 3;
            v.state.player_mut(Side::Left).hand.push(77);
            v.state.player_mut(Side::Left).kredits = 5;
            v
        };
        let mut s = session_with(vm, HashMap::new());
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.accept(&play_packet_with_card(2, 77)), Ok(Outcome::Applied));
        assert_eq!(s.stats.fallbacks, 1);
        assert_eq!(s.vm.state.player(Side::Left).kredits, 2, "cost was spent");
        assert_eq!(s.vm.state.card(77).unwrap().loc, Loc::Board);
        assert!(s.vm.state.player(Side::Left).board.contains(&77));
    }

    #[test]
    fn playing_a_card_fires_its_own_and_the_other_cards_triggers() {
        use crate::ir::{Func, Op, Program};
        use crate::value::Value;
        // two handlers, so we can tell the self-event from the other-card event
        let body = |v: i32| vec![Op::LoadConst { dst: 0, value: Value::Int(v) }, Op::Return { src: Some(0) }];
        let mut program = Program::new(
            vec![Func::new(2, 1, body(1)), Func::new(2, 1, body(2))],
            0,
        );
        program.names = vec![
            "card_unit_x.OnPlayedFromHand".to_string(),
            "card_unit_y.OnOtherCardPlayedFromHand".to_string(),
        ];
        let mut vm = Vm::new(Arc::new(program), Box::new(NoPrims));
        use crate::carddb::CardType;
        use crate::state::{CardState, Loc};
        for (id, name, loc) in [(21, "card_unit_x", Loc::Hand), (22, "card_unit_y", Loc::Board)] {
            let mut card = CardState::new(id, name, name, Side::Left, CardType::Infantry);
            card.loc = loc;
            card.kredit_cost = 0;
            vm.state.add_card(card);
            vm.state.place(id, loc);
        }
        vm.state.register_triggers(21, &["OnPlayedFromHand".to_string()]);
        vm.state.register_triggers(22, &["OnOtherCardPlayedFromHand".to_string()]);

        let mut s = session_with(vm, HashMap::new());
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.accept(&play_packet_with_card(2, 21)), Ok(Outcome::Applied));
        assert_eq!(s.stats.fallbacks, 1, "the fallback moved the card");
        assert_eq!(s.stats.triggers_fired, 2, "both the self and the other-card handler ran");
    }

    #[test]
    fn turn_and_enter_play_events_fire() {
        use crate::ir::{Func, Op, Program};
        use crate::value::Value;
        let body = vec![Op::LoadConst { dst: 0, value: Value::Int(1) }, Op::Return { src: Some(0) }];
        let mut program = Program::new(vec![Func::new(2, 1, body)], 0);
        // the CDO registers `OnStartofTurn`, the blueprint function (and therefore the IR name) is `OnStartOfTurn`
        program.names = vec!["card_unit_x.OnStartOfTurn".to_string()];
        let mut vm = Vm::new(Arc::new(program), Box::new(NoPrims));
        use crate::carddb::CardType;
        use crate::state::{CardState, Loc};
        let mut card = CardState::new(31, "card_unit_x", "x", Side::Left, CardType::Infantry);
        card.loc = Loc::Board;
        vm.state.add_card(card);
        vm.state.place(31, Loc::Board);
        vm.state.register_triggers(31, &["OnStartofTurn".to_string()]);

        let mut s = session_with(vm, HashMap::new());
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.stats.triggers_fired, 1, "OnStartofTurn ran once");
    }

    #[test]
    fn an_action_without_a_handler_is_admitted_but_skipped() {
        let mut s = session();
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(
            s.accept(&packet(2, "XActionPlayCardFromHand", 81503, 1, 20)),
            Ok(Outcome::Skipped("XActionPlayCardFromHand".to_string()))
        );
        assert_eq!(s.stats.skipped, 1);
    }

    #[test]
    fn admits_a_turn_start_and_advances() {
        let mut s = session();
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert!(!s.awaiting_start);
        assert_eq!(s.next_action_id(), 2);
        // the first action of the match must be a turn start
        let mut fresh = session();
        assert_eq!(
            fresh.accept(&packet(1, "XActionPlayCardFromHand", 81503, 1, 20)),
            Err(SessionError::TurnStartRequired)
        );
    }

    #[test]
    fn rejects_a_conflicting_duplicate_but_ignores_an_identical_one() {
        let mut s = session();
        let p = packet(1, "XActionStartOfTurn", 81503, 1, 20);
        assert_eq!(s.accept(&p), Ok(Outcome::Applied));
        assert_eq!(s.accept(&p), Ok(Outcome::Skipped("duplicate".into())));

        let mut s2 = session();
        assert_eq!(s2.accept(&p), Ok(Outcome::Applied));
        // same action id, different content
        let changed = packet(1, "XActionEndOfTurn", 81503, 1, 20);
        assert_eq!(s2.accept(&changed), Err(SessionError::ConflictingDuplicate));
    }

    #[test]
    fn rejects_gaps_unknown_actors_and_turn_mismatches() {
        let mut s = session();
        assert_eq!(
            s.accept(&packet(5, "XActionStartOfTurn", 81503, 1, 20)),
            Err(SessionError::ActionStreamGap)
        );

        let mut s = session();
        assert_eq!(
            s.accept(&packet(1, "XActionStartOfTurn", 999, 1, 20)),
            Err(SessionError::UnknownActor)
        );

        let mut s = session();
        assert_eq!(
            s.accept(&packet(1, "XActionStartOfTurn", 81503, 3, 20)),
            Err(SessionError::ActorOrTurnMismatch)
        );
        let mut s = session();
        assert_eq!(
            s.accept(&packet(1, "XActionStartOfTurn", 81504, 1, 20)),
            Err(SessionError::ActorOrTurnMismatch)
        );
    }

    #[test]
    fn rejects_a_wrong_hq_checksum() {
        let mut s = session();
        assert_eq!(
            s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 17)),
            Err(SessionError::HqChecksumMismatch)
        );
    }

    #[test]
    fn end_of_turn_flips_the_active_side() {
        let mut s = session();
        assert_eq!(s.accept(&packet(1, "XActionStartOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.accept(&packet(2, "XActionEndOfTurn", 81503, 1, 20)), Ok(Outcome::Applied));
        assert_eq!(s.turn, 2);
        assert_eq!(s.active, Side::Right);
        assert!(s.awaiting_start);
        assert_eq!(s.accept(&packet(3, "XActionStartOfTurn", 81504, 2, 20)), Ok(Outcome::Applied));
    }
}
