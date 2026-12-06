//! Protocol payloads used by the standalone match mirror.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MatchAction {
    pub action_id: i32,
    pub action_type: String,
    pub player_id: Option<i32>,
    pub action_data: Option<Map<String, Value>>,
    pub sub_actions: Option<Vec<Value>>,
    pub turn_number: i32,
    pub action: String,
    pub value: Option<Map<String, Value>>,
    pub send_action_id: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchCard {
    pub card_id: i32,
    pub is_gold: bool,
    pub location: String,
    pub location_number: i32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchLocation {
    pub card_id: i32,
    pub is_gold: bool,
    pub location: String,
    pub location_number: i32,
    pub name: String,
    pub faction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StartingData {
    pub ally_faction_left: String,
    pub ally_faction_right: String,
    pub card_back_left: String,
    pub card_back_right: String,
    pub starting_hand_left: Vec<MatchCard>,
    pub starting_hand_right: Vec<MatchCard>,
    pub deck_left: Vec<MatchCard>,
    pub deck_right: Vec<MatchCard>,
    pub equipment_left: Vec<String>,
    pub equipment_right: Vec<String>,
    pub is_ai_match: bool,
    pub left_player_name: String,
    pub left_player_officer: bool,
    pub left_player_tag: String,
    pub location_card_left: Option<MatchLocation>,
    pub location_card_right: Option<MatchLocation>,
    pub player_id_left: i32,
    pub player_id_right: i32,
    pub player_stars_left: i32,
    pub player_stars_right: i32,
    pub right_player_name: String,
    pub right_player_officer: bool,
    pub right_player_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MatchData {
    pub action_player_id: Option<i32>,
    pub action_side: String,
    pub actions: Vec<MatchAction>,
    pub actions_url: String,
    pub current_action_id: i32,
    pub current_turn: i32,
    pub deck_id_left: i32,
    pub deck_id_right: i32,
    pub left_is_online: i32,
    pub match_id: i32,
    pub match_type: String,
    pub match_url: String,
    pub modify_date: String,
    pub notifications: Vec<Value>,
    pub player_id_left: i32,
    pub player_id_right: i32,
    pub player_status_left: String,
    pub player_status_right: String,
    pub right_is_online: i32,
    pub start_side: String,
    pub status: String,
    pub winner_id: i32,
    pub winner_side: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchAndStartingData {
    #[serde(rename = "match")]
    pub match_data: MatchData,
    pub starting_data: StartingData,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchStartingInfo {
    pub local_subactions: bool,
    pub match_and_starting_data: MatchAndStartingData,
}
