use crate::ai::{unsupported_cards, Ai, Mirror};
use crate::models::{MatchAction, MatchCard, MatchData, MatchLocation, StartingData};
use crate::ClientData;
use headless_core::{ActionKind, Kind, Zone};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

const START: &str = "XActionStartOfTurn";
const END: &str = "XActionEndOfTurn";
const TERMINAL: &str = "ActionEndMatch";

#[derive(Deserialize)]
struct DealSide {
    cards: Option<Vec<MatchLocation>>,
    hand: Option<Vec<MatchCard>>,
    deck: Option<Vec<MatchCard>>,
    replacements: Option<Vec<MatchCard>>,
    discarded: Option<Vec<MatchCard>>,
    mulligan_ops: Option<Vec<[usize; 2]>>,
    ally: Option<String>,
}

#[derive(Deserialize)]
struct Capture {
    id: i32,
    mode: String,
    sides: [DealSide; 2],
    actions: Vec<MatchAction>,
    action_ids: Vec<i32>,
    winner: Option<String>,
    reason: Option<String>,
}

fn validate_side(side: &DealSide, name: &str) -> Result<(MatchLocation, Vec<i32>), String> {
    let cards = side.cards.as_deref().ok_or("missing card snapshot")?;
    let hand = side.hand.as_deref().ok_or("missing hand snapshot")?;
    let deck = side.deck.as_deref().ok_or("missing deck snapshot")?;
    let hq = cards.first().ok_or("missing HQ card")?;
    if hq.location != format!("board_hq{name}") || hq.location_number != 0 {
        return Err("invalid HQ location".into());
    }
    if cards.len() != hand.len() + deck.len() + 1 {
        return Err("starting card count differs from hand and deck".into());
    }
    let all_ids: BTreeSet<_> = cards.iter().map(|card| card.card_id).collect();
    let mut final_cards = BTreeMap::new();
    for (zone, list, offset) in [("hand", hand, 0), ("deck", deck, hand.len())] {
        for (index, card) in list.iter().enumerate() {
            if card.location != format!("{zone}_{name}")
                || card.location_number != (index + offset) as i32
            {
                return Err(format!(
                    "invalid {zone} position for instance {}",
                    card.card_id
                ));
            }
            if card.card_id == hq.card_id || final_cards.insert(card.card_id, card).is_some() {
                return Err(format!("duplicate instance {}", card.card_id));
            }
        }
    }
    if all_ids.len() != cards.len() {
        return Err("duplicate instance in card snapshot".into());
    }
    for card in &cards[1..] {
        let final_card = final_cards
            .get(&card.card_id)
            .ok_or_else(|| format!("missing instance {}", card.card_id))?;
        if (
            &card.name,
            &card.location,
            card.location_number,
            card.is_gold,
        ) != (
            &final_card.name,
            &final_card.location,
            final_card.location_number,
            final_card.is_gold,
        ) {
            return Err(format!("snapshots disagree on instance {}", card.card_id));
        }
    }

    // The combined list preserves the pre-mulligan order, with post-mulligan locations.
    let original: Vec<_> = cards[1..].iter().map(|card| card.card_id).collect();
    let mut reconstructed: Vec<_> = hand.iter().chain(deck).map(|card| card.card_id).collect();
    for &[hand_index, deck_index] in side
        .mulligan_ops
        .as_deref()
        .unwrap_or_default()
        .iter()
        .rev()
    {
        if hand_index >= hand.len() || deck_index >= deck.len() {
            return Err("mulligan position out of bounds".into());
        }
        reconstructed.swap(hand_index, hand.len() + deck_index);
    }
    if reconstructed != original {
        return Err("reversed mulligan disagrees with pre-mulligan order".into());
    }
    for (list, expected) in [
        (side.discarded.as_deref(), &original[..hand.len()]),
        (
            side.replacements.as_deref(),
            &hand.iter().map(|card| card.card_id).collect::<Vec<_>>()[..],
        ),
    ] {
        for card in list.unwrap_or_default() {
            if expected.get(card.location_number as usize) != Some(&card.card_id) {
                return Err(format!(
                    "mulligan packet disagrees on instance {}",
                    card.card_id
                ));
            }
        }
    }
    Ok((hq.clone(), original))
}

fn opening(capture: &Capture) -> Result<(MatchData, StartingData, Vec<i32>), String> {
    let first = capture.actions.first().ok_or("no recorded actions")?;
    if first.action_type != START {
        return Err(format!("first recorded action is {}", first.action_type));
    }
    let side = first
        .action_data
        .as_ref()
        .and_then(|data| data.get("side"))
        .and_then(Value::as_str);
    let side = match (side, first.player_id, first.turn_number) {
        (Some("left"), Some(1), 1) => "left",
        (Some("right"), Some(2), 1) => "right",
        _ => return Err("unverified starting side or turn".into()),
    };
    let [left, right] = &capture.sides;
    let (left_hq, initial_left) = validate_side(left, "left").map_err(|e| format!("left: {e}"))?;
    let (right_hq, initial_right) =
        validate_side(right, "right").map_err(|e| format!("right: {e}"))?;
    let (left_hand, right_hand) = (left.hand.as_ref().unwrap(), right.hand.as_ref().unwrap());
    if (left_hand.len(), right_hand.len()) != if side == "left" { (4, 5) } else { (5, 4) } {
        return Err("opening hand sizes disagree with first side".into());
    }
    let hq_ids = [left_hq.card_id, right_hq.card_id];
    let order = initial_left[..left_hand.len()]
        .iter()
        .chain(&initial_right[..right_hand.len()])
        .chain(&hq_ids)
        .chain(&initial_left[left_hand.len()..])
        .chain(&initial_right[right_hand.len()..])
        .copied()
        .collect();
    let md: MatchData = serde_json::from_value(json!({
        "match_id": capture.id, "match_type": capture.mode, "start_side": side, "action_side": side,
        "current_turn": 1, "current_action_id": 0, "action_player_id": first.player_id,
        "player_id_left": 1, "player_id_right": 2, "actions": [], "actions_url": "", "match_url": "",
        "deck_id_left": 0, "deck_id_right": 0, "left_is_online": 0, "right_is_online": 0,
        "modify_date": "", "notifications": [], "player_status_left": "", "player_status_right": "",
        "status": "", "winner_id": 0, "winner_side": "",
    })).unwrap();
    let sd: StartingData = serde_json::from_value(json!({
        "starting_hand_left": left_hand, "starting_hand_right": right_hand,
        "deck_left": left.deck, "deck_right": right.deck,
        "location_card_left": left_hq, "location_card_right": right_hq,
        "ally_faction_left": left.ally.as_deref().unwrap_or("None"),
        "ally_faction_right": right.ally.as_deref().unwrap_or("None"),
        "player_id_left": 1, "player_id_right": 2, "is_ai_match": false,
        "card_back_left": "", "card_back_right": "", "equipment_left": [], "equipment_right": [],
        "left_player_name": "", "right_player_name": "", "left_player_tag": "", "right_player_tag": "",
        "left_player_officer": false, "right_player_officer": false,
        "player_stars_left": 0, "player_stars_right": 0,
    })).unwrap();
    Ok((md, sd, order))
}

fn first_failure(ai: &Ai, capture: &Capture, game: &Mirror, index: usize, error: String) -> Value {
    let action = capture.actions.get(index);
    let checksum = action
        .and_then(|a| a.action_data.as_ref())
        .and_then(|data| data.get(&format!("{:02}", capture.id % 100)));
    let hq: BTreeMap<_, _> = game
        .state
        .cards
        .iter()
        .filter(|card| ai.core.defs[&card.definition].kind == Kind::Hq)
        .map(|card| (card.side.index(), card.defense))
        .collect();
    let pending = game
        .state
        .battle
        .as_ref()
        .and_then(|battle| battle.pending_selection.as_ref())
        .and_then(|selection| selection.pending.prompt.as_ref());
    let instance_candidates = pending.map(|prompt| {
        use headless_core::selection::Candidate;
        prompt.candidates.iter().enumerate().filter_map(|(slot, candidate)| {
            let Candidate::Instance(id) = candidate else { return None; };
            let card = game.state.cards.iter().find(|card| card.id == *id)?;
            Some(json!({"slot": slot, "id": id, "definition": card.definition, "zone": card.zone}))
        }).collect::<Vec<_>>()
    });
    let decks_for_selection = pending.filter(|prompt| prompt.candidates.iter().any(|candidate| {
        use headless_core::selection::Candidate;
        matches!(candidate, Candidate::Instance(id) if game.state.cards.iter()
            .any(|card| card.id == *id && card.zone == Zone::Deck))
    })).map(|_| {
        game.state.cards.iter().filter(|card| card.zone == Zone::Deck).map(|card| {
            let position = game.state.players[card.side.index()].deck.iter().position(|id| *id == card.id);
            json!({"id": card.id, "definition": card.definition, "side": card.side, "deck_index": position})
        }).collect::<Vec<_>>()
    });
    json!({
        "action_id": action.map(|a| a.action_id), "action_index": index, "logged_turn": action.map(|a| a.turn_number),
        "error": error, "action": action, "expected_enemy_hq": checksum, "actual_hq_by_side": hq,
        "previous_action": index.checked_sub(1).and_then(|i| capture.actions.get(i)),
        "description": action.map(|a| game.describe(ai, a)), "state": game.dump(ai),
        "pending_selection": pending,
        "instance_candidates": instance_candidates, "decks_for_selection": decks_for_selection,
    })
}

fn unique_recorded_instance_slot(
    ai: &Ai,
    game: &Mirror,
    action: &MatchAction,
) -> Option<(usize, i32)> {
    use headless_core::selection::Candidate;

    if action.action_type != "XActionCardToDrawSelected" {
        return None;
    }
    let data = action.action_data.as_ref()?;
    let name = data.get("cardNameToSpawn")?.as_str()?;
    let code = data.get("2")?.as_str()?;
    if !ai.matches_code(name, code) {
        return None;
    }
    let prompt = game
        .state
        .battle
        .as_ref()?
        .pending_selection
        .as_ref()?
        .pending
        .prompt
        .as_ref()?;
    if prompt.is_effect
        || prompt
            .candidates
            .iter()
            .any(|candidate| !matches!(candidate, Candidate::Instance(_)))
    {
        return None;
    }
    let mut found = prompt
        .candidates
        .iter()
        .enumerate()
        .filter_map(|(slot, candidate)| {
            let Candidate::Instance(id) = candidate else {
                return None;
            };
            game.state
                .cards
                .iter()
                .any(|card| card.id == *id && card.definition == name)
                .then_some((slot, *id))
        });
    let choice = found.next()?;
    found.next().is_none().then_some(choice)
}

fn replay_action(
    ai: &Ai,
    capture: &Capture,
    game: &mut Mirror,
    index: usize,
) -> Result<(), String> {
    let action = &capture.actions[index];
    if capture.action_ids.get(index) != Some(&action.action_id)
        || action.action_id != index as i32 + 1
    {
        return Err("missing, duplicated, or reordered exported action".into());
    }
    if action.action_type == TERMINAL {
        if index + 1 != capture.actions.len() {
            return Err("actions after terminal marker".into());
        }
        let recorded = action.action_data.as_ref().ok_or("missing terminal data")?;
        let reason = recorded.get("reason").and_then(Value::as_str);
        let winner = recorded.get("winner_side").and_then(Value::as_str);
        if reason != capture.reason.as_deref() || winner != capture.winner.as_deref() {
            return Err("terminal packet disagrees with exported result".into());
        }
        if reason == Some("Victory_DestroyHQ") && game.state.outcome.as_deref() != winner {
            return Err(format!(
                "terminal HQ outcome mismatch: engine {:?}, log {winner:?}",
                game.state.outcome
            ));
        }
        if reason == Some("surrender") && game.finished() {
            return Err(format!(
                "premature HQ outcome before surrender: {:?}",
                game.state.outcome
            ));
        }
        return Ok(());
    }
    let expected_turn = game.turn() + i32::from(action.action_type == END);
    if action.turn_number != expected_turn {
        return Err(format!(
            "turn number mismatch: engine expects {expected_turn}, log {}",
            action.turn_number
        ));
    }
    // An effect such as BANZAI can destroy the opposing HQ and still issue its
    // forced end-turn notification. The following terminal packet validates the outcome.
    if action.action_type == END
        && index + 2 == capture.actions.len()
        && capture.actions[index + 1].action_type == TERMINAL
        && capture.actions[index + 1].turn_number == expected_turn
        && capture.reason.as_deref() == Some("Victory_DestroyHQ")
        && game.outcome() == capture.winner.as_deref()
        && game.outcome()
            == Some(if game.state.active == headless_core::Side::Left {
                "left"
            } else {
                "right"
            })
        && action.player_id == Some(game.active_player_id())
        && game
            .state
            .battle
            .as_ref()
            .is_some_and(|battle| battle.force_end_turn)
        && action.action_data.as_ref().is_some_and(|data| {
            let key = format!("{:02}", capture.id % 100);
            data.get("reason").and_then(Value::as_str) == Some("forced")
                && data.get("side").and_then(Value::as_str) == game.outcome()
                && data
                    .get(&key)
                    .is_some_and(|value| value.as_i64() == Some(0) || value.as_str() == Some("0"))
        })
    {
        return Ok(());
    }
    game.accept_recorded(
        ai,
        action,
        index.checked_sub(1).and_then(|i| capture.actions.get(i)),
    )
}

fn takeover(ai: &Ai, mut game: Mirror, after: i32) -> Value {
    let turn = game.turn();
    let side = game.state.active;
    let actor = game.active_player_id();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut performed = BTreeMap::<String, u32>::new();
    let mut end_turn_alternatives = Vec::new();
    let mut full_hand = false;
    let mut run = || -> Result<(), String> {
        for _ in 0..64 {
            if Instant::now() >= deadline {
                return Err("headless turn budget exceeded".into());
            }
            let (kind, data, player) = game
                .plan(ai)?
                .ok_or("headless engine did not supply an action")?;
            if player != actor {
                return Err("headless action does not belong to the active side".into());
            }
            if kind == END {
                full_hand = game
                    .state
                    .cards
                    .iter()
                    .filter(|card| card.side == side && card.zone == Zone::Hand)
                    .count()
                    >= 9;
                for cmd in ai.core.legal(&game.state)? {
                    if cmd.kind == ActionKind::EndTurn {
                        continue;
                    }
                    let card = game.state.cards.iter().find(|card| card.id == cmd.card_id);
                    end_turn_alternatives.push(json!({
                        "kind": cmd.kind, "card": card.map(|c| &c.definition),
                        "card_id": cmd.card_id, "target": cmd.target_id,
                    }));
                }
            }
            let action = MatchAction {
                action_type: kind.clone(),
                player_id: Some(player),
                action_data: Some(data),
                turn_number: turn,
                ..Default::default()
            };
            game.accept(ai, &action)
                .map_err(|error| format!("{kind}: {error}; {}", game.describe(ai, &action)))?;
            *performed.entry(kind.clone()).or_default() += 1;
            if kind == END || game.finished() {
                return Ok(());
            }
        }
        Err("headless turn action limit exceeded".into())
    };
    let error = run().err();
    let state = if error.is_some() {
        Some(game.dump(ai))
    } else {
        None
    };
    json!({
        "after_action_id": after, "turn": turn, "side": side,
        "actions": performed, "error": error, "state": state,
        "alternatives_at_end": end_turn_alternatives, "hand_full_at_end": full_hand,
    })
}

fn evaluate(ai: &Ai, capture: &Capture, trace_weather: bool) -> Value {
    let mut result =
        json!({"id": capture.id, "mode": capture.mode, "exported_actions": capture.actions.len()});
    let (md, sd, order) = match opening(capture) {
        Ok(opening) => opening,
        Err(error) => {
            result["status"] = json!("opening_unverified");
            result["first_failure"] =
                json!({"action_id": capture.actions.first().map(|a| a.action_id), "error": error});
            return result;
        }
    };
    result["opening_snapshot_valid"] = json!(true);
    let missing = unsupported_cards(ai, &sd);
    if !missing.is_empty() {
        result["status"] = json!("unsupported_opening_cards");
        result["missing_cards"] = json!(missing);
        result["first_failure"] =
            json!({"action_id": 1, "error": "opening contains unsupported card definitions"});
        return result;
    }
    let mut game = match Mirror::new_training(ai, &md, &sd, Some(&order)) {
        Ok(game) => game,
        Err(error) => {
            result["status"] = json!("opening_engine_error");
            result["first_failure"] = json!({"action_id": 1, "error": error});
            return result;
        }
    };

    let mut accepted = 0;
    let mut snapshots = BTreeMap::new();
    let compare_instance_slots = std::env::var_os("FYSERVER_PVP_COMPARE_INSTANCE_SLOTS").is_some();
    let mut instance_slot_differences = Vec::new();
    let mut weather = Vec::new();
    let trace_actions = std::env::var_os("FYSERVER_PVP_TRACE_RANDOM_ACTIONS").is_some();
    let trace_decks = std::env::var_os("FYSERVER_PVP_TRACE_DECKS").is_some();
    let mut random_actions = Vec::new();
    let mut previous_rng = None;
    for (index, action) in capture.actions.iter().enumerate() {
        if trace_weather {
            let rng = game
                .state
                .battle
                .as_ref()
                .and_then(|battle| battle.client_random.clone());
            let prompt = game
                .state
                .battle
                .as_ref()
                .and_then(|battle| battle.pending_selection.as_ref())
                .and_then(|selection| selection.pending.prompt.as_ref());
            if let Some(prompt) = prompt.filter(|prompt| {
                prompt.is_effect
                    && game.state.cards.iter().any(|card| {
                        card.id == prompt.source
                            && matches!(
                                card.definition.as_str(),
                                "card_event_sunny1_blue_sky"
                                    | "card_event_rain1_mist"
                                    | "card_event_storm1_gale"
                            )
                    })
            }) {
                weather.push(json!({
                    "action": action, "prompt": prompt, "rng_before_previous_action": previous_rng,
                    "rng_after_previous_action": rng,
                }));
            }
            if trace_actions {
                let unseen = game
                    .state
                    .cards
                    .iter()
                    .filter(|c| {
                        c.zone == Zone::Hand && !c.script.as_ref().is_some_and(|s| s.card_seen)
                    })
                    .map(|c| (c.side, c.id))
                    .collect::<Vec<_>>();
                let mut entry =
                    json!({"before_action": action.action_id, "rng": rng, "unseen_hand": unseen});
                if trace_decks {
                    let decks = game.state.players.each_ref().map(|player| {
                        player
                            .deck
                            .iter()
                            .filter_map(|id| {
                                game.state
                                    .cards
                                    .iter()
                                    .find(|card| card.id == *id)
                                    .map(|card| (card.id, card.definition.as_str()))
                            })
                            .collect::<Vec<_>>()
                    });
                    entry["decks"] = json!(decks);
                }
                random_actions.push(entry);
            }
            previous_rng = rng;
        }
        if let Err(error) = replay_action(ai, capture, &mut game, index) {
            let retried = if compare_instance_slots && error == "unavailable selection candidate" {
                unique_recorded_instance_slot(ai, &game, action).is_some_and(|(slot, id)| {
                    let mut corrected = action.clone();
                    let data = corrected.action_data.as_mut().unwrap();
                    let recorded_slot = data["1"].clone();
                    let definition = data["cardNameToSpawn"].clone();
                    data.insert("1".into(), json!(slot));
                    let previous = index.checked_sub(1).and_then(|i| capture.actions.get(i));
                    if game.accept_recorded(ai, &corrected, previous).is_err() {
                        return false;
                    }
                    instance_slot_differences.push(json!({
                        "action_id": action.action_id, "recorded_slot": recorded_slot,
                        "engine_slot": slot, "instance": id, "definition": definition,
                    }));
                    true
                })
            } else {
                false
            };
            if !retried {
                result["first_failure"] = first_failure(ai, capture, &game, index, error);
                break;
            }
        }
        accepted += 1;
        // Capture four checkpoints spanning early and middle turns on both sides.
        if action.action_type == START && !game.finished() && matches!(game.turn(), 1 | 2 | 7 | 8) {
            snapshots.insert(game.turn(), (action.action_id, game.clone()));
        }
    }
    result["opening_engine_valid"] = json!(accepted > 0);
    result["accepted_actions"] = json!(accepted);
    let status = if accepted < capture.actions.len() {
        "replay_mismatch"
    } else if capture.action_ids.len() != accepted {
        result["first_failure"] = first_failure(
            ai,
            capture,
            &game,
            accepted,
            "export is missing trailing actions".into(),
        );
        "replay_mismatch"
    } else if capture
        .actions
        .last()
        .is_some_and(|a| a.action_type == TERMINAL)
    {
        "complete_pass"
    } else {
        "incomplete_capture"
    };
    result["status"] = json!(status);
    if compare_instance_slots {
        result["instance_slot_differences"] = json!(instance_slot_differences);
    }
    if trace_weather {
        result["weather"] = json!(weather);
        if trace_actions {
            result["random_actions"] = json!(random_actions);
        }
        return result;
    }
    // Fork independent turns from accepted checkpoints. Never feed recorded actions into the bot branch.
    let trials: Vec<_> = snapshots
        .into_values()
        .map(|(after, snapshot)| takeover(ai, snapshot, after))
        .collect();
    result["takeovers"] = json!(trials);
    result
}

/// Verify prepared JSONL captures and write one result per supported match.
pub fn run(
    data: &ClientData,
    directory: &Path,
    limit: usize,
    trace_weather: bool,
) -> Result<(), String> {
    let ai = Ai::load_training(data)?;
    let input_path = directory.join("input.jsonl");
    let output_path = directory.join("results.jsonl");
    let input = BufReader::new(
        File::open(&input_path).map_err(|e| format!("{}: {e}", input_path.display()))?,
    );
    let mut output = BufWriter::new(
        File::create(&output_path).map_err(|e| format!("{}: {e}", output_path.display()))?,
    );
    let output_error = |e: std::io::Error| format!("{}: {e}", output_path.display());
    let mut processed = 0;
    for (index, line) in input.lines().enumerate() {
        if processed == limit {
            break;
        }
        let line = line.map_err(|e| format!("{} line {}: {e}", input_path.display(), index + 1))?;
        let fields: Value = serde_json::from_str(&line)
            .map_err(|e| format!("{} line {}: {e}", input_path.display(), index + 1))?;
        if !matches!(
            fields["mode"].as_str(),
            Some("classic" | "unranked" | "draft" | "unlocking")
        ) {
            continue;
        }

        let result = match serde_json::from_str::<Capture>(&line) {
            Ok(capture) => evaluate(&ai, &capture, trace_weather),
            Err(error) => json!({
                "id": fields["id"], "mode": fields["mode"],
                "exported_actions": fields["actions"].as_array().map_or(0, Vec::len),
                "status": "opening_unverified",
                "first_failure": {"error": format!("capture schema: {error}")}
            }),
        };
        serde_json::to_writer(&mut output, &result)
            .map_err(|e| format!("{}: {e}", output_path.display()))?;
        writeln!(output).map_err(output_error)?;
        processed += 1;
        if processed % 100 == 0 {
            output.flush().map_err(output_error)?;
            eprintln!("Processed {processed} matches");
        }
    }
    output.flush().map_err(output_error)?;
    eprintln!("Processed {processed} matches");
    Ok(())
}
