use std::io::{self, BufRead, Write};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::ai::{Ai, Mirror};
use crate::models::{MatchAction, MatchCard, MatchData, MatchLocation, StartingData};

// The account API may send presentation metadata in different formats. The
// bridge only deserializes fields that the battle actually uses.
#[derive(Deserialize)]
struct OpeningMatch {
    match_id: i32,
    match_type: String,
    start_side: String,
    player_id_left: i32,
    player_id_right: i32,
}

#[derive(Deserialize)]
struct OpeningCards {
    is_ai_match: bool,
    ally_faction_left: String,
    ally_faction_right: String,
    location_card_left: MatchLocation,
    location_card_right: MatchLocation,
    starting_hand_left: Vec<MatchCard>,
    starting_hand_right: Vec<MatchCard>,
    deck_left: Vec<MatchCard>,
    deck_right: Vec<MatchCard>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Ready,
    Init { match_data: OpeningMatch, starting_data: Box<OpeningCards>, player_id: i32, creation_order: Vec<i32> },
    Decode { packet: String },
    Apply { action: MatchAction },
    Plan { action_id: i32 },
}

pub fn run() -> Result<(), String> {
    let library = crate::ClientData::from_env();
    let ai = Ai::load_training(&library)?;
    let mut game = None;
    let mut player = None;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        let reply = serde_json::from_str(&line).map_err(|error| error.to_string())
            .and_then(|request| handle(&ai, &mut game, &mut player, request));
        let event = match reply {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(error) => json!({"ok": false, "error": error}),
        };
        writeln!(stdout, "{event}").and_then(|_| stdout.flush()).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn handle(ai: &Ai, game: &mut Option<Mirror>, player: &mut Option<i32>, request: Request) -> Result<Value, String> {
    match request {
        Request::Ready => Ok(json!(true)),
        Request::Init { match_data, starting_data, player_id, creation_order } => {
            let players = [match_data.player_id_left, match_data.player_id_right];
            if !starting_data.is_ai_match || !matches!(match_data.match_type.as_str(), "battle" | "training")
                || !players.contains(&player_id) {
                return Err("opening is not a supported single-player match for this account".into());
            }
            let match_data = MatchData {
                match_id: match_data.match_id,
                start_side: match_data.start_side,
                ..Default::default()
            };
            let starting_data = StartingData {
                player_id_left: players[0],
                player_id_right: players[1],
                is_ai_match: true,
                ally_faction_left: starting_data.ally_faction_left,
                ally_faction_right: starting_data.ally_faction_right,
                location_card_left: Some(starting_data.location_card_left),
                location_card_right: Some(starting_data.location_card_right),
                starting_hand_left: starting_data.starting_hand_left,
                starting_hand_right: starting_data.starting_hand_right,
                deck_left: starting_data.deck_left,
                deck_right: starting_data.deck_right,
                ..Default::default()
            };
            *game = Some(Mirror::new_training(ai, &match_data, &starting_data, Some(&creation_order))?);
            *player = Some(player_id);
            Ok(json!(null))
        }
        Request::Decode { packet } => {
            let (plain, send_id) = crate::codec::decode(&packet)?;
            let mut value: Value = serde_json::from_str(&plain).map_err(|error| error.to_string())?;
            if value.get("sub_actions").is_some_and(Value::is_object) {
                let data = std::mem::replace(&mut value["sub_actions"], json!([]));
                if value.get("action_data").is_none_or(Value::is_null) {
                    value["action_data"] = data;
                }
            }
            let mut action: MatchAction = serde_json::from_value(value).map_err(|error| error.to_string())?;
            action.send_action_id = send_id;
            Ok(json!(action))
        }
        Request::Apply { mut action } => {
            let game = game.as_mut().ok_or("opening was not initialized")?;
            action.action_type = match action.action_type.as_str() {
                "PC" => "XActionPlayCardFromHand".into(),
                "ML" => "XActionMoveCardToLine".into(),
                "AC" => "XActionAttackCard".into(),
                other => other.into(),
            };
            game.accept(ai, &action).map_err(|error| format!("{}: {error}", game.describe(ai, &action)))?;
            Ok(json!({"turn": game.turn(), "finished": game.finished()}))
        }
        Request::Plan { action_id } => {
            let game = game.as_ref().ok_or("opening was not initialized")?;
            if game.finished() || Some(game.active_player_id()) != *player {
                return Ok(json!({
                    "finished": game.finished(),
                    "turn": game.turn(),
                    "winner_side": game.outcome(),
                }));
            }
            let (kind, data, actor) = game.plan(ai)?.ok_or("no action from the engine")?;
            let kind_is_end_turn = kind == "XActionEndOfTurn";
            let action = MatchAction {
                action_id,
                turn_number: game.turn() + i32::from(kind_is_end_turn),
                action_type: kind,
                action_data: Some(data),
                player_id: Some(actor),
                send_action_id: action_id,
                ..Default::default()
            };
            let body = serde_json::to_string(&action).map_err(|error| error.to_string())?;
            let match_data = if kind_is_end_turn {
                Some(game.end_turn_match_data(ai))
            } else {
                None
            };
            Ok(json!({
                "finished": false,
                "turn": game.turn(),
                "action": action,
                "match_data": match_data,
                "packet": crate::codec::encode(&body, action_id),
            }))
        }
    }
}
