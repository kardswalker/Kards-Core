//! 内嵌 AI：用 headless_core 规则引擎镜像整局对局，并为 AI 一侧生成动作。
//!
//! 移植自 HeadlessKardsClient 的 `FyProtocol`：
//! * `Mirror::new` 用对局起始数据（调度后）重建引擎状态；
//! * `Mirror::accept` 接收线上动作（玩家或 AI 自己发出的）并推进引擎；
//! * `Mirror::plan` 让引擎 AI 思考，返回下一条要发送的线上动作。
//!
//! 普通人机的调用方在镜像出错时记录原因，并让人机投降。
use crate::models::{MatchAction, MatchCard, MatchData, StartingData};
use crate::util::value_to_string;
use headless_core::{
    ActionKind, Battle, Card, ClientRandom, Command, Core, Definition, Kind, Pack, Player, Side, State, Zone,
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

const BASE_PACK: &str = include_str!("../engine/data/pack-full.json");
const CAMPAIGN_PACK: &str = include_str!("../engine/data/pack-campaign.json");
const UPGRADES: &str = include_str!("../engine/data/campaign-upgrades.json");

pub struct Ai {
    pub core: Core,
    aliases: HashMap<String, String>,
}

pub(crate) fn card_selection_data(
    source: i32, target: i32, code: Option<&str>, is_effect: bool,
) -> Map<String, Value> {
    let mut data = Map::new();
    data.insert("0".into(), Value::String(source.to_string()));
    data.insert("1".into(), Value::String(target.to_string()));
    data.insert("2".into(), code.map_or(Value::from(-1), |code| Value::String(code.into())));
    if is_effect {
        data.insert("3".into(), Value::from(1));
    }
    data
}

impl Ai {
    /// 载入基础卡包 + 战区补充卡包（后者按 id 覆盖前者）。
    pub fn load() -> Result<Ai, String> {
        let mut defs: BTreeMap<String, Definition> = BTreeMap::new();
        for (name, text) in [("pack-full", BASE_PACK), ("pack-campaign", CAMPAIGN_PACK)] {
            let pack: Pack = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
            for d in pack.cards {
                defs.insert(d.id.clone(), d);
            }
        }
        // 战役升级表（卡牌 id -> 升级列表）并入定义
        let tables: BTreeMap<String, Vec<headless_core::CampaignUpgrade>> = serde_json::from_str(UPGRADES).map_err(|e| format!("campaign-upgrades: {e}"))?;
        for (id, t) in tables {
            if let Some(d) = defs.get_mut(&id) {
                d.campaign_upgrades = t;
            }
        }
        let core = Core::new(defs.into_values().collect(), None)?;
        Ok(Ai { core, aliases: HashMap::new() })
    }

    pub fn load_training(data: &crate::ClientData) -> Result<Self, String> {
        let pack: Pack = serde_json::from_str(BASE_PACK).map_err(|e| e.to_string())?;
        let mut defs: BTreeMap<_, _> = pack.cards.into_iter()
            .map(|definition| (definition.id.clone(), definition)).collect();
        for (name, json) in [
            ("training-blueprints", include_str!("../engine/data/training-blueprints.json")),
            ("training-blueprints-batch", include_str!("../engine/data/training-blueprints-batch.json")),
            ("training-base", include_str!("../engine/data/training-base.json")),
            ("training-allegiance", include_str!("../engine/data/training-allegiance.json")),
            ("training-tow", include_str!("../engine/data/training-tow.json")),
            ("training-breakthrough", include_str!("../engine/data/training-breakthrough.json")),
            ("training-legions", include_str!("../engine/data/training-legions.json")),
            ("training-worldatwar", include_str!("../engine/data/training-worldatwar.json")),
            ("training-brothersinarms", include_str!("../engine/data/training-brothersinarms.json")),
            ("training-winterwar", include_str!("../engine/data/training-winterwar.json")),
            ("training-covertop", include_str!("../engine/data/training-covertop.json")),
            ("training-bloodandiron", include_str!("../engine/data/training-bloodandiron.json")),
            ("training-navalwarfare", include_str!("../engine/data/training-navalwarfare.json")),
            ("training-homefront", include_str!("../engine/data/training-homefront.json")),
            ("training-oceaniastorm", include_str!("../engine/data/training-oceaniastorm.json")),
            ("training-remaining", include_str!("../engine/data/training-remaining.json")),
        ] {
            let imported: Pack = serde_json::from_str(json).map_err(|e| format!("{name}: {e}"))?;
            defs.extend(imported.cards.into_iter().map(|definition| (definition.id.clone(), definition)));
        }
        #[derive(serde::Deserialize)]
        struct NativeCardFlags {
            id: String,
            flags: HashMap<String, bool>,
            #[serde(rename = "cardSet")]
            card_set: String,
            #[serde(rename = "gameplayTags")]
            gameplay_tags: Vec<String>,
            raw: NativePrintedProperties,
        }
        #[derive(serde::Deserialize)]
        struct NativePrintedProperties {
            #[serde(default)]
            attack: i32,
            #[serde(default)]
            defense: i32,
            #[serde(default)]
            kredits: i32,
            #[serde(rename = "operationCost", default)]
            operation_cost: i32,
            #[serde(default)]
            cipher: i32,
            #[serde(rename = "heavyArmor", default)]
            armor: i32,
            #[serde(rename = "exileNation")]
            exile_nation: Option<String>,
        }
        let catalog: Vec<NativeCardFlags> = serde_json::from_str(&data.read("training_cards.json")?).map_err(|e| format!("training card flags: {e}"))?;
        let call_to_arms = catalog.iter().any(|card| card.card_set == "CallToArms");
        if call_to_arms {
            let expansion: Pack = serde_json::from_str(include_str!("../engine/data/training-call-to-arms.json"))
                .map_err(|error| format!("training-call-to-arms: {error}"))?;
            defs.extend(expansion.cards.into_iter().map(|definition| (definition.id.clone(), definition)));
        }
        for card in catalog {
            if let Some(definition) = defs.get_mut(&card.id) {
                if call_to_arms {
                    match card.id.as_str() {
                        "card_event_form_battle_line" | "card_event_out_of_the_sun"
                        | "card_event_rally_caledonia" | "card_event_repel_the_attack"
                        | "card_unit_queens_own" => definition.cost = card.raw.kredits,
                        "card_unit_1er_marins_commandos" => {
                            definition.attack = card.raw.attack;
                            definition.defense = card.raw.defense;
                        }
                        "card_unit_73e_regiment_infanterie" | "card_unit_a5m4_claude" => {
                            definition.attack = card.raw.attack;
                        }
                        _ => {}
                    }
                }
                if !matches!(definition.kind, Kind::Order | Kind::Hq) {
                    definition.operation_cost = card.raw.operation_cost;
                }
                if card.raw.cipher > 0 || definition.combat.is_some() {
                    definition.combat.get_or_insert_with(Default::default).cipher = card.raw.cipher;
                }
                let fury = card.flags.get("hasFury").copied().unwrap_or(false);
                let smokescreen = card.flags.get("hasSmokescreen").copied().unwrap_or(false);
                if fury || smokescreen || card.raw.armor > 0 {
                    let combat = definition.combat.get_or_insert_with(Default::default);
                    combat.fury |= fury;
                    combat.smokescreen |= smokescreen;
                    combat.armor = combat.armor.max(card.raw.armor);
                }
                for tag in card.gameplay_tags {
                    let tags = definition.tags.get_or_insert_with(Vec::new);
                    if !tags.contains(&tag) {
                        tags.push(tag);
                    }
                }
                definition.has_deployment = card.flags.get("hasDeployment").copied().unwrap_or(false);
                if card.raw.exile_nation.is_some_and(|nation| !nation.ends_with("::None") && !nation.is_empty()) {
                    definition.tags.get_or_insert_with(Vec::new).push("exile".into());
                }
            }
        }
        let aliases = data.deck_codes()?.into_iter()
            .map(|(code, entry)| (code, entry.card))
            .collect();
        Ok(Self { core: Core::new(defs.into_values().collect(), None)?, aliases })
    }

    pub(crate) fn matches_code(&self, definition: &str, code: &str) -> bool {
        code == definition
            || self.core.defs.get(definition).and_then(|d| d.native_code.as_deref()) == Some(code)
            || self.aliases.get(code).is_some_and(|name| name == definition)
    }

    /// 按玩家已选的战役升级生成本局专用的引擎（卡牌定义被改写）。
    pub fn with_upgrades(&self, picked: &BTreeMap<String, Vec<i32>>) -> Result<Ai, String> {
        Ok(Ai { core: self.core.with_campaign_upgrades(picked)?, aliases: self.aliases.clone() })
    }

    /// 该卡有可用的升级表
    pub fn has_upgrade_table(&self, card: &str) -> bool {
        self.core.defs.get(card).is_some_and(|d| !d.campaign_upgrades.is_empty())
    }

    /// 引擎有可信定义：占位（stub）或标了 unsupported 的基础卡定义不算——它们的数值/效果是假的。
    pub fn knows(&self, card: &str) -> bool {
        self.core.defs.get(card).is_some_and(|d| {
            !d.tags.as_ref().is_some_and(|t| t.iter().any(|x| x == "stub" || x == "unsupported"))
        })
    }
}

#[derive(Clone)]
pub struct Mirror {
    pub state: State,
    awaiting_start: bool,
    first_start: bool,
    players: [i32; 2],
    checksum_key: String,
}

fn side_text(s: Side) -> &'static str {
    if s == Side::Left {
        "left"
    } else {
        "right"
    }
}

fn location(c: &Card) -> String {
    match c.zone {
        Zone::Front => "board_frontline".into(),
        Zone::Discard => "discard".into(),
        Zone::Support => format!("board_hq{}", side_text(c.side)),
        Zone::Hand => format!("hand_{}", side_text(c.side)),
        Zone::Deck => format!("deck_{}", side_text(c.side)),
    }
}

impl Mirror {
    /// 用调度后的起始数据重建镜像。`first_turn_draws=false`：开局第一回合先手不抽牌。
    pub fn new(ai: &Ai, md: &MatchData, sd: &StartingData, strategy: i32) -> Result<Mirror, String> {
        Self::initialize(ai, md, sd, Some(strategy), None)
    }

    pub fn new_training(ai: &Ai, md: &MatchData, sd: &StartingData, creation_order: Option<&[i32]>) -> Result<Mirror, String> {
        Self::initialize(ai, md, sd, None, creation_order)
    }

    fn initialize(ai: &Ai, md: &MatchData, sd: &StartingData, strategy: Option<i32>, creation_order: Option<&[i32]>) -> Result<Mirror, String> {
        let match_id = md.match_id;
        if match_id < 100 {
            return Err("match id too short".into());
        }
        let active = match md.start_side.as_str() {
            "left" => Side::Left,
            "right" => Side::Right,
            _ => return Err("invalid start_side".into()),
        };
        let mut cards: Vec<Card> = Vec::new();
        let mut positions: BTreeMap<i32, i32> = BTreeMap::new();
        let mut add = |id: i32, name: &str, side: Side, zone: Zone, loc: &str, number: i32| -> Result<(), String> {
            let def = ai.core.defs.get(name).ok_or_else(|| format!("unsupported card: {name}"))?;
            if id <= 0 || cards.iter().any(|c| c.id == id) {
                return Err("duplicate/invalid card id".into());
            }
            if (zone == Zone::Support) != (def.kind == Kind::Hq) {
                return Err(format!("unexpected HQ/unit: {name}"));
            }
            let card = Card {
                id,
                definition: name.to_string(),
                side,
                zone,
                attack: def.attack,
                defense: def.defense,
                moves: 0,
                attacks: 0,
                script: None,
            };
            if location(&card) != loc {
                return Err(format!("card side/location mismatch: {name} {loc}"));
            }
            if number < 0 {
                return Err("negative location_number".into());
            }
            cards.push(card);
            positions.insert(id, number);
            Ok(())
        };
        for (side, hq, hand, deck) in [
            (Side::Left, &sd.location_card_left, &sd.starting_hand_left, &sd.deck_left),
            (Side::Right, &sd.location_card_right, &sd.starting_hand_right, &sd.deck_right),
        ] {
            let hq = hq.as_ref().ok_or("missing HQ")?;
            add(hq.card_id, &hq.name, side, Zone::Support, &hq.location, hq.location_number)?;
            let mut put = |list: &Vec<MatchCard>, zone: Zone| -> Result<(), String> {
                for c in list {
                    add(c.card_id, &c.name, side, zone, &c.location, c.location_number)?;
                }
                Ok(())
            };
            put(hand, Zone::Hand)?;
            put(deck, Zone::Deck)?;
        }
        let mut players: [Player; 2] = [Player::default(), Player::default()];
        for side in [Side::Left, Side::Right] {
            let mut deck: Vec<&Card> = cards.iter().filter(|c| c.side == side && c.zone == Zone::Deck).collect();
            deck.sort_by_key(|c| positions[&c.id]);
            players[side.index()].deck = deck.iter().map(|c| c.id).collect();
            if cards.iter().filter(|c| c.side == side && c.zone == Zone::Hand).count() > 9 {
                return Err("starting hand overflow".into());
            }
        }
        if let Some(order) = creation_order {
            let order: HashMap<i32, usize> = order.iter().copied().enumerate()
                .map(|(position, id)| (id, position)).collect();
            if cards.len() != order.len() || cards.iter().any(|card| !order.contains_key(&card.id)) {
                return Err("starting card creation order does not match the deal".into());
            }
            cards.sort_by_key(|card| order[&card.id]);
        }
        let battle = Battle {
            main_factions: sd.location_card_left.as_ref().zip(sd.location_card_right.as_ref())
                .map(|(left, right)| [left.faction.clone(), right.faction.clone()]),
            ally_factions: Some([sd.ally_faction_left.clone(), sd.ally_faction_right.clone()]),
            positions,
            spawn_turn: 1,
            spawn_count: 0,
            delayed: vec![],
            client_random: Some(ClientRandom { initial_seed: match_id, seed: match_id as u32, draws: 0 }),
            // 战役策略（EnumCampaignStrategy 数值 1..=3）：总部脚本按它决定第 7 回合发哪张牌
            campaign: strategy.map(|strategy| headless_core::CampaignState { strategy, ..Default::default() }),
            ..Default::default()
        };
        let state = State {
            schema_version: 2,
            rules_version: headless_core::RULES.into(),
            catalog_hash: ai.core.hash.clone(),
            seed: 0,
            logic_random: None,
            revision: 0,
            turn: 1,
            active,
            outcome: None,
            players,
            cards,
            battle: Some(battle),
        };
        let state = ai.core.bootstrap(state)?;
        ai.core.legal(&state)?;
        let id = match_id.to_string();
        Ok(Mirror {
            state,
            awaiting_start: true,
            first_start: true,
            players: [sd.player_id_left, sd.player_id_right],
            checksum_key: id[id.len() - 2..].to_string(),
        })
    }

    fn card(&self, id: i32) -> Result<&Card, String> {
        self.state.cards.iter().find(|c| c.id == id).ok_or_else(|| format!("unknown card id {id}"))
    }

    fn enemy_defense(&self, ai: &Ai, side: Side) -> Result<i32, String> {
        self.state
            .cards
            .iter()
            .find(|c| c.side != side && ai.core.def(c).map(|d| d.kind == Kind::Hq).unwrap_or(false))
            .map(|c| c.defense)
            .ok_or_else(|| "enemy HQ missing".to_string())
    }

    fn code<'a>(&self, ai: &'a Ai, id: i32) -> Result<&'a str, String> {
        let c = self.card(id)?;
        ai.core
            .defs
            .get(&c.definition)
            .and_then(|d| d.native_code.as_deref())
            .ok_or_else(|| format!("missing native code: {}", c.definition))
    }

    /// 供诊断日志：双方 Kredits / 回合 / 动作涉及的牌。
    pub fn describe(&self, ai: &Ai, a: &MatchAction) -> String {
        let p = &self.state.players;
        let card = a
            .action_data
            .as_ref()
            .and_then(|d| d.get("0"))
            .map(value_to_string)
            .and_then(|id| id.parse::<i32>().ok())
            .and_then(|id| self.state.cards.iter().find(|c| c.id == id))
            .map(|c| {
                let deployment = ai.core.action_cost(&self.state, c, ActionKind::Deploy, 0);
                let operation = ai.core.action_cost(&self.state, c, ActionKind::Move, 0);
                let position = self.state.battle.as_ref().and_then(|battle| battle.positions.get(&c.id));
                let pins = c.script.as_ref().map_or(0, |script| script.pinned_turns);
                format!(
                    "{}#{} cost={} op={} atk={} def={} zone={:?} pos={:?} moves={} attacks={} pinned={}",
                    c.definition, c.id, deployment, operation, c.attack, c.defense,
                    c.zone, position, c.moves, c.attacks, pins
                )
            })
            .unwrap_or_default();
        format!(
            "turn={} active={} kredits L{}/{} R{}/{} {} {} {}",
            self.state.turn,
            side_text(self.state.active),
            p[0].kredits,
            p[0].max_kredits,
            p[1].kredits,
            p[1].max_kredits,
            a.player_id.map_or(String::new(), |p| format!("p{p}")),
            a.action_type,
            card
        )
    }

    /// 失去同步时的现场：在场/手牌卡牌与随机流消耗次数。
    pub fn dump(&self, ai: &Ai) -> String {
        let mut out = String::new();
        let draws = self.state.battle.as_ref().and_then(|b| b.client_random.as_ref()).map_or(0, |r| r.draws);
        out.push_str(&format!("turn={} active={} random_draws={}
", self.state.turn, side_text(self.state.active), draws));
        for c in &self.state.cards {
            if matches!(c.zone, Zone::Deck) {
                continue;
            }
            let position = self.state.battle.as_ref().and_then(|battle| battle.positions.get(&c.id));
            let cost = ai.core.action_cost(&self.state, c, ActionKind::Deploy, 0);
            let operation = ai.core.action_cost(&self.state, c, ActionKind::Move, 0);
            out.push_str(&format!(
                "  {:>5} {:<5} {:<8?} {} atk={} def={} cost={} op={} pos={:?} moves={} attacks={}\n",
                c.id, side_text(c.side), c.zone, c.definition, c.attack, c.defense,
                cost, operation, position, c.moves, c.attacks
            ));
        }
        out
    }

    pub fn finished(&self) -> bool {
        self.state.outcome.is_some()
    }

    pub fn turn(&self) -> i32 {
        self.state.turn
    }

    pub fn active_player_id(&self) -> i32 {
        self.players[self.state.active.index()]
    }

    pub fn outcome(&self) -> Option<&str> {
        self.state.outcome.as_deref()
    }

    /// 接收一条线上动作（玩家发出，或 AI 自己刚发出的）并推进镜像。
    pub fn accept(&mut self, ai: &Ai, a: &MatchAction) -> Result<(), String> {
        let sender = self.action_sender(a)?;
        if sender != self.state.active {
            return Err("action actor does not own this turn".into());
        }
        self.apply_packet(ai, a, sender)
    }

    fn action_sender(&self, action: &MatchAction) -> Result<Side, String> {
        match self.players.iter().position(|id| Some(*id) == action.player_id) {
            Some(0) => Ok(Side::Left),
            Some(1) => Ok(Side::Right),
            _ => Err("unknown action actor".into()),
        }
    }

    pub(crate) fn accept_recorded(&mut self, ai: &Ai, action: &MatchAction, previous: Option<&MatchAction>) -> Result<(), String> {
        // PvP captures include a target-0 response even when the prompt found no choices.
        if action.action_type == "XActionHandTargetSelected"
            && self.action_sender(action)? == self.state.active
            && !self.awaiting_start
            && !self.finished()
        {
            if let (Some(data), Some(battle)) = (action.action_data.as_ref(), self.state.battle.as_mut()) {
                let field = |key| data.get(key).and_then(|value| value_to_string(value).parse::<i32>().ok());
                if let Some(source) = battle.empty_hand_selection {
                    if battle.pending_hand.is_none() && battle.pending_selection.is_none()
                        && field("0") == Some(source) && field("1") == Some(0)
                    {
                        battle.empty_hand_selection = None;
                        return Ok(());
                    }
                }
            }
        }
        // In the PvP export the outgoing player can announce the next turn, or
        // report the opponent's timeout. Their checksum still describes their opponent.
        let relayed = match action.action_type.as_str() {
            "XActionStartOfTurn" => previous.is_some_and(|prev|
                prev.action_type == "XActionEndOfTurn" && prev.player_id == action.player_id),
            "XActionEndOfTurn" => action.action_data.as_ref().and_then(|d| d.get("reason"))
                .and_then(Value::as_str) == Some("timeout"),
            _ => false,
        };
        if relayed {
            let sender = self.action_sender(action)?;
            self.apply_packet(ai, action, sender)
        } else {
            self.accept(ai, action)
        }
    }

    fn apply_packet(&mut self, ai: &Ai, a: &MatchAction, sender: Side) -> Result<(), String> {
        let side = self.state.active;
        let mut data = a.action_data.clone().unwrap_or_default();
        let kind = match a.action_type.as_str() {
            "XActionPlayCardFromHand" => "PC",
            "XActionMoveCardToLine" => "ML",
            "XActionAttackCard" => "AC",
            "XActionCardToDrawSelected" => "CS",
            "XActionHandTargetSelected" => "HT",
            other => other,
        };
        let is_server_ai = a.player_id.is_some_and(|p| p < 0);
        if is_server_ai && !data.contains_key("0") {
            match kind {
                "PC" if data.contains_key("cardID") => {
                    let cid = value_to_string(&data["cardID"]).trim().parse::<i32>().unwrap_or(0);
                    let cname = data
                        .get("card_name")
                        .map(value_to_string)
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.card(cid).ok().map(|c| c.definition.clone()))
                        .unwrap_or_default();
                    data.insert("0".into(), Value::String(cid.to_string()));
                    data.insert(
                        "1".into(),
                        Value::String(
                            data.get("locationNumber")
                                .map(value_to_string)
                                .unwrap_or_else(|| "0".into()),
                        ),
                    );
                    data.insert(
                        "2".into(),
                        Value::String(
                            data.get("targetCardID")
                                .map(value_to_string)
                                .unwrap_or_else(|| "0".into()),
                        ),
                    );
                    data.insert(
                        "3".into(),
                        Value::String(
                            data.get("chooseOneIndex")
                                .map(value_to_string)
                                .unwrap_or_else(|| "-1".into()),
                        ),
                    );
                    data.insert("4".into(), Value::String(cname));
                }
                "ML" if data.contains_key("cardID") => {
                    let cid = value_to_string(&data["cardID"]).trim().parse::<i32>().unwrap_or(0);
                    let cname = data
                        .get("card_name")
                        .map(value_to_string)
                        .filter(|s| !s.is_empty())
                        .or_else(|| self.card(cid).ok().map(|c| c.definition.clone()))
                        .unwrap_or_default();
                    data.insert("0".into(), Value::String(cid.to_string()));
                    data.insert(
                        "1".into(),
                        Value::String(
                            data.get("locationNumber")
                                .map(value_to_string)
                                .unwrap_or_else(|| "0".into()),
                        ),
                    );
                    data.insert("2".into(), Value::String(cname));
                }
                "AC" if data.contains_key("attackerCardID") && data.contains_key("defenderCardID") => {
                    let att = value_to_string(&data["attackerCardID"])
                        .trim()
                        .parse::<i32>()
                        .unwrap_or(0);
                    let def_id = value_to_string(&data["defenderCardID"])
                        .trim()
                        .parse::<i32>()
                        .unwrap_or(0);
                    let att_name = self.card(att)?.definition.clone();
                    let def_name = self.card(def_id)?.definition.clone();
                    data.insert("0".into(), Value::String(att.to_string()));
                    data.insert("1".into(), Value::String(def_id.to_string()));
                    data.insert("2".into(), Value::String(att_name));
                    data.insert("3".into(), Value::String(def_name));
                }
                _ => {}
            }
        }
        let get = |k: &str| -> Result<String, String> {
            data.get(k).map(value_to_string).ok_or_else(|| format!("missing action field {k}"))
        };
        let int = |k: &str| -> Result<i32, String> {
            get(k)?.trim().parse::<i32>().map_err(|_| format!("invalid integer {k}"))
        };
        let skip_checksum = is_server_ai && !data.contains_key(&self.checksum_key);
        if kind != "HT" && kind != "CS" && !skip_checksum && int(&self.checksum_key)? != self.enemy_defense(ai, sender)? {
            return Err("HQ checksum diverged".into());
        }
        let after;
        let mut pending = false;
        if kind == "XActionStartOfTurn" {
            if !self.awaiting_start || get("side")? != side_text(side) {
                return Err("unexpected/duplicate start turn".into());
            }
            let draw = if self.first_start { false } else { true };
            after = ai.core.begin(&self.state, self.state.revision, draw)?;
        } else {
            if self.awaiting_start {
                return Err("start turn required before actions".into());
            }
            let mut insert: Option<i32> = None;
            let mut choice: Option<i32> = None;
            let command = match kind {
                "XActionEndOfTurn" => {
                    if get("side")? != side_text(side) {
                        return Err("action side mismatch".into());
                    }
                    pending = true;
                    Command { second_target_id: 0, side, kind: ActionKind::EndTurn, card_id: 0, target_id: 0 }
                }
                "HT" => Command { second_target_id: 0, side, kind: ActionKind::HandTarget, card_id: int("0")?, target_id: int("1")? },
                "CS" => {
                    use headless_core::selection::Candidate;
                    let source = int("0")?;
                    let chosen = int("1")?;
                    let effect = data.contains_key("3") && int("3")? == 1;
                    let prompt = self.state.battle.as_ref().and_then(|b| b.pending_selection.as_ref())
                        .and_then(|s| s.pending.prompt.as_ref()).ok_or("no pending card selection")?;
                    if prompt.owner != side || prompt.source != source
                        || effect != prompt.is_effect
                    {
                        return Err("selection does not match the pending prompt".into());
                    }
                    let name = data.get("cardNameToSpawn").or_else(|| data.get("2"))
                        .map(value_to_string).filter(|v| !v.is_empty() && v != "-1");
                    let index = prompt.candidates.iter().enumerate().position(|(index, candidate)| match candidate {
                        Candidate::Instance(id) => match name.as_deref() {
                            None => chosen == *id,
                            // Native deck selections send the visible slot and card code.
                            Some(code) => chosen == index as i32
                                && self.card(*id).is_ok_and(|card| ai.matches_code(&card.definition, code)),
                        },
                        // Native static choices carry both the display index and the card code.
                        // Older packets use zero with the code as the only identifier.
                        Candidate::Definition(def) => (chosen == 0 || chosen == index as i32)
                            && name.as_deref().is_some_and(|code| ai.matches_code(def, code)),
                    }).or_else(|| {
                        // For ordinary offers, a unique definition identifies the choice
                        // even when the display order differs. Effect slots remain strict.
                        let code = name.as_deref().filter(|_| !effect && chosen >= 0
                            && (chosen as usize) < prompt.candidates.len())?;
                        let mut matches = prompt.candidates.iter().enumerate().filter_map(|(index, candidate)| {
                            match candidate {
                                Candidate::Definition(def) if ai.matches_code(def, code) => Some(index),
                                _ => None,
                            }
                        });
                        let index = matches.next()?;
                        matches.next().is_none().then_some(index)
                    }).ok_or("unavailable selection candidate")?;
                    Command { second_target_id: 0, side, kind: ActionKind::Select, card_id: source, target_id: index as i32 }
                }
                "PC" | "ML" | "AC" => {
                    let moving = int("0")?;
                    let card = self.card(moving)?.clone();
                    let code_key = if kind == "PC" { "4" } else { "2" };
                    let given = get(code_key)?;
                    if !ai.matches_code(&card.definition, &given) {
                        return Err("card code/id mismatch".into());
                    }
                    if kind == "AC" {
                        let target = int("1")?;
                        let tcode = get("3")?;
                        let tcard = self.card(target)?;
                        if !ai.matches_code(&tcard.definition, &tcode) {
                            return Err("target code/id mismatch".into());
                        }
                        Command { second_target_id: 0, side, kind: ActionKind::Attack, card_id: moving, target_id: target }
                    } else {
                        let number = int("1")?;
                        let def = ai.core.def(&card)?;
                        let order = kind == "PC" && def.kind == Kind::Order;
                        if !order {
                            if number < 0 {
                                return Err("invalid row location number".into());
                            }
                            let pos = &self.state.battle.as_ref().ok_or("no battle state")?.positions;
                            insert = Some(
                                self.state
                                    .cards
                                    .iter()
                                    .filter(|c| {
                                        c.id != moving
                                            && if kind == "PC" {
                                                c.side == side && c.zone == Zone::Support
                                            } else {
                                                c.zone == Zone::Front
                                            }
                                            && pos.get(&c.id).copied().unwrap_or(0) < number
                                    })
                                    .count() as i32,
                            );
                        }
                        if kind == "PC" {
                            let index = int("3")?;
                            if index < -1 {
                                return Err("invalid choose-one index".into());
                            }
                            if index >= 0 {
                                choice = Some(index);
                            }
                            if int("2")? < -1 {
                                return Err("invalid deployment target".into());
                            }
                        }
                        let second_target_id = if kind == "PC" && data.contains_key("5") {
                            let id = int("5")?;
                            if id <= 0 { return Err("invalid second deployment target".into()); }
                            id
                        } else { 0 };
                        Command {
                            second_target_id,
                            side,
                            kind: if kind == "PC" { ActionKind::Deploy } else { ActionKind::Move },
                            card_id: moving,
                            target_id: if kind == "PC" { int("2")?.max(0) } else { 0 },
                        }
                    }
                }
                other => return Err(format!("unsupported action {other}")),
            };
            after = ai.core.apply_at_choice(&self.state, command, self.state.revision, true, insert, choice)?;
        }
        self.state = after;
        self.awaiting_start = pending;
        if kind == "XActionStartOfTurn" {
            self.awaiting_start = false;
        }
        self.first_start = false;
        Ok(())
    }

    /// 轮到某一侧时让 AI 想下一步，返回 (action_type, action_data)。
    pub fn plan(&self, ai: &Ai) -> Result<Option<(String, Map<String, Value>, i32)>, String> {
        if self.finished() {
            return Ok(None);
        }
        let side = self.state.active;
        let pid = self.players[side.index()];
        let mut data = Map::new();
        let s = |n: i32| Value::String(n.to_string());
        if self.awaiting_start {
            data.insert("side".into(), Value::String(side_text(side).into()));
            data.insert(self.checksum_key.clone(), s(self.enemy_defense(ai, side)?));
            return Ok(Some(("XActionStartOfTurn".into(), data, pid)));
        }
        let Some((cmd, choice)) = ai.core.think_with_choice(&self.state)? else { return Ok(None) };
        data.insert(self.checksum_key.clone(), s(self.enemy_defense(ai, cmd.side)?));
        let kind = match cmd.kind {
            ActionKind::EndTurn => {
                data.insert("side".into(), Value::String(side_text(cmd.side).into()));
                data.insert("reason".into(), Value::String("endTurnButton".into()));
                "XActionEndOfTurn"
            }
            ActionKind::Deploy => {
                let card = self.card(cmd.card_id)?;
                data.insert("0".into(), s(card.id));
                data.insert(
                    "1".into(),
                    s(self.state.cards.iter().filter(|c| c.side == card.side && c.zone == Zone::Support).count() as i32),
                );
                data.insert("2".into(), s(cmd.target_id));
                data.insert("3".into(), s(choice));
                data.insert("4".into(), Value::String(self.code(ai, card.id)?.into()));
                if cmd.second_target_id > 0 {
                    data.insert("5".into(), s(cmd.second_target_id));
                }
                "PC"
            }
            ActionKind::Move => {
                let card = self.card(cmd.card_id)?;
                data.insert("0".into(), s(card.id));
                data.insert("1".into(), s(self.state.cards.iter().filter(|c| c.zone == Zone::Front).count() as i32));
                data.insert("2".into(), Value::String(self.code(ai, card.id)?.into()));
                "ML"
            }
            ActionKind::Attack => {
                let card = self.card(cmd.card_id)?;
                data.insert("0".into(), s(card.id));
                data.insert("1".into(), s(cmd.target_id));
                data.insert("2".into(), Value::String(self.code(ai, card.id)?.into()));
                data.insert("3".into(), Value::String(self.code(ai, cmd.target_id)?.into()));
                "AC"
            }
            ActionKind::HandTarget => {
                data.remove(&self.checksum_key);
                data.insert("0".into(), s(cmd.card_id));
                data.insert("1".into(), s(cmd.target_id));
                "HT"
            }
            ActionKind::Select => {
                use headless_core::selection::Candidate;
                let selection = self.state.battle.as_ref().and_then(|b| b.pending_selection.as_ref())
                    .ok_or("no pending card selection")?;
                let prompt = selection.pending.prompt.as_ref().ok_or("no pending card selection")?;
                let candidate = prompt.candidates.get(cmd.target_id as usize).ok_or("invalid AI selection index")?;
                let indexed = prompt.is_effect || selection.effects.iter().any(|effect|
                    matches!(effect, headless_core::ir::Effect::ForecastCompleted { .. }));
                let develops_copy = selection.effects.iter().any(|effect|
                    matches!(effect, headless_core::ir::Effect::FreshCopy {
                        from: headless_core::ir::Target::Bound, ..
                    }));
                let (target, code) = match candidate {
                    Candidate::Instance(id) if develops_copy => (cmd.target_id, Some(self.code(ai, *id)?)),
                    Candidate::Instance(id) => (*id, None),
                    Candidate::Definition(def) => {
                        let code = ai.core.defs.get(def).and_then(|d| d.native_code.as_ref())
                            .unwrap_or(def);
                        (if indexed { cmd.target_id } else { 0 }, Some(code.as_str()))
                    }
                };
                data = card_selection_data(cmd.card_id, target, code, prompt.is_effect);
                "CS"
            }
        };
        Ok(Some((kind.into(), data, pid)))
    }

    /// Build the `match_data` board/hand/deck snapshot required by KARDS live server AI on `XActionEndOfTurn`.
    pub fn end_turn_match_data(&self, ai: &Ai) -> Value {
        let positions = self.state.battle.as_ref().map(|b| &b.positions);
        let mut cards: Vec<Value> = Vec::with_capacity(self.state.cards.len() + 2);
        for c in &self.state.cards {
            let side_str = side_text(c.side);
            let orig_side = c
                .script
                .as_ref()
                .and_then(|s| s.original_owner)
                .map(side_text)
                .unwrap_or(side_str);
            let loc = match c.zone {
                Zone::Support => {
                    if c.side == Side::Left {
                        "Board_HQLeft"
                    } else {
                        "Board_HQRight"
                    }
                }
                Zone::Front => "Board_Frontline",
                Zone::Hand => {
                    if c.side == Side::Left {
                        "Hand_Left"
                    } else {
                        "Hand_Right"
                    }
                }
                Zone::Deck => {
                    if c.side == Side::Left {
                        "Deck_Left"
                    } else {
                        "Deck_Right"
                    }
                }
                Zone::Discard => "Discard",
            };
            let def = ai.core.defs.get(&c.definition);
            let mut obj = Map::new();
            obj.insert("name".into(), Value::String(c.definition.clone()));
            obj.insert("card_id".into(), Value::from(c.id));
            obj.insert("side".into(), Value::String(side_str.into()));
            obj.insert("location".into(), Value::String(loc.into()));
            obj.insert("originalSide".into(), Value::String(orig_side.into()));
            if let Some(pos) = positions.and_then(|p| p.get(&c.id)).copied() {
                if pos >= 0 {
                    obj.insert("location_number".into(), Value::from(pos));
                }
            }
            if c.board() || c.zone == Zone::Hand || c.zone == Zone::Discard {
                obj.insert("attack".into(), Value::from(c.attack));
                obj.insert("defense".into(), Value::from(c.defense));
                if let Some(d) = def {
                    let s = c.script.as_ref();
                    let max_def = s
                        .and_then(|sc| sc.max_defense)
                        .unwrap_or(d.defense + s.map_or(0, |sc| sc.defense_buff));
                    let kredit_base = s.and_then(|sc| sc.kredit_base).unwrap_or(d.cost);
                    let kredits = (kredit_base
                        + s.map_or(0, |sc| {
                            sc.kredit_buff
                                + sc.temp_kredit
                                + sc.kredit_givers.values().sum::<i32>()
                        }))
                    .max(0);
                    let op_base = s.and_then(|sc| sc.operation_base).unwrap_or(d.operation_cost);
                    let op_cost = (op_base
                        + s.map_or(0, |sc| {
                            sc.operation_buff
                                + sc.aura_operation
                                + sc.temp_operation
                                + sc.operation_givers.values().sum::<i32>()
                        }))
                    .max(0);
                    obj.insert("maxDefense".into(), Value::from(max_def));
                    obj.insert("kredits".into(), Value::from(kredits));
                    obj.insert("operationCost".into(), Value::from(op_cost));
                    if c.board() {
                        obj.insert("enter_play_on_turn".into(), Value::from(self.state.turn));
                    }
                    if let Some(sc) = s {
                        if sc.attacks_made > 0 {
                            obj.insert("has_ever_attacked".into(), Value::from(true));
                        }
                        if sc.pinned_turns > 0 {
                            obj.insert("pinnedTurns".into(), Value::from(sc.pinned_turns));
                        }
                        if !sc.suppressed && !sc.revealed && !sc.smoke_givers.is_empty() {
                            obj.insert("hasSmokescreen".into(), Value::from(true));
                        }
                    }
                }
            }
            cards.push(Value::Object(obj));
        }
        for (cid, cname) in [
            (30_000_000_i32, "card_sideeffect_holder_left"),
            (60_000_000_i32, "card_sideeffect_holder_right"),
        ] {
            cards.push(serde_json::json!({
                "kredits": 100,
                "kreditsBuff": 100,
                "attack": -100,
                "attackBuff": -100,
                "defense": 100,
                "maxDefense": 0,
                "name": cname,
                "card_id": cid,
                "side": "NotAvailable",
                "location": "NotAvailable",
                "originalSide": "NotAvailable",
            }));
        }
        let cards_str = serde_json::to_string(&cards).unwrap_or_else(|_| "[]".into());
        let left = &self.state.players[0];
        let right = &self.state.players[1];
        serde_json::json!({
            "cards": cards_str,
            "kredits_left": left.kredits,
            "kredits_right": right.kredits,
            "max_kredits_left": left.max_kredits,
            "max_kredits_right": right.max_kredits,
            "fatigue_damage_left": left.fatigue + 1,
            "fatigue_damage_right": right.fatigue + 1,
            "gameplay_restrictions": "{}",
            "match_type": "battle",
            "strategy": 1,
        })
    }
}

/// 起始数据里出现、但引擎不认识的卡牌名（用于决定是否回退为被动 AI）。
pub fn unsupported_cards(ai: &Ai, sd: &StartingData) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    let mut check = |n: &str| {
        if !ai.knows(n) && !missing.iter().any(|m| m == n) {
            missing.push(n.to_string());
        }
    };
    for hq in [&sd.location_card_left, &sd.location_card_right].into_iter().flatten() {
        check(&hq.name);
    }
    for list in [&sd.starting_hand_left, &sd.starting_hand_right, &sd.deck_left, &sd.deck_right] {
        for c in list {
            check(&c.name);
        }
    }
    missing
}

#[cfg(test)]
mod pack_tests {
    use super::*;
    /// 卡包（基础 + 战役补充）必须能被引擎完整校验并载入。
    #[test]
    fn campaign_pack_loads() {
        let ai = Ai::load().expect("pack validation");
        assert!(ai.knows("card_unit_m7_priest"));
    }

    /// 升级表改写定义：M5 Stuart 升级 4 = +1/+1，升级 5 = Blitz 且费用 -1。
    #[test]
    fn campaign_upgrade_rewrites_definition() {
        let ai = Ai::load().unwrap();
        let base = ai.core.defs["card_unit_m3_stuart_cam1"].clone();
        let picked: BTreeMap<String, Vec<i32>> = [("card_unit_m3_stuart_cam1".to_string(), vec![4, 5])].into();
        let up = ai.with_upgrades(&picked).unwrap();
        let d = &up.core.defs["card_unit_m3_stuart_cam1"];
        assert_eq!((d.attack, d.defense), (base.attack + 1, base.defense + 1));
        assert!(d.blitz && d.cost == base.cost - 1);
        assert_ne!(up.core.hash, ai.core.hash);
    }

    #[test]
    fn behaviour_upgrade_folds_checks() {
        let ai = Ai::load().unwrap();
        let id = "card_unit_kumamoto_regiment_cam1";
        let has = |a: &Ai| serde_json::to_string(&a.core.defs[id].effects).unwrap();
        assert!(has(&ai).contains("has_campaign_upgrade"));
        let with = |ids: Vec<i32>| ai.with_upgrades(&[(id.to_string(), ids)].into()).unwrap();
        let (on, off) = (has(&with(vec![6])), has(&with(vec![1])));
        assert!(!on.contains("has_campaign_upgrade") && !off.contains("has_campaign_upgrade"));
        assert_ne!(on, off);
    }

    /// 自测：每个战役 × 策略 × 关卡，用真实牌组让引擎 AI 自己打（双方）。未支持的牌组跳过并计数；已支持的不得报错。
    #[test]
    #[ignore = "requires local campaign-decks.json and runs full campaign self-play"]
    fn campaign_selfplay() {
        let ai = Ai::load().unwrap();
        let decks: Value = serde_json::from_str(&crate::ClientData::from_env().read("campaign-decks.json").unwrap()).unwrap();
        let strs = |v: &Value| -> Vec<String> { v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect() };
        let (mut ran, mut skipped, mut failed) = (0, 0, Vec::new());
        let only = std::env::var("SELFPLAY_ONLY").ok();
        for (camp, d) in decks.as_object().unwrap() {
            if only.as_ref().is_some_and(|o| !camp.contains(o.as_str())) { continue; }
            for strat in 1..=3 {
                let mut mine = strs(&d["my_deck"]);
                mine.extend(strs(&d["strategies"][strat.to_string()]));
                for (n, sc) in d["scenarios"].as_array().unwrap().iter().enumerate() {
                    let (my_hq, ai_hq) = (sc["my_hq"].as_str().unwrap().to_string(), sc["ai_hq"].as_str().unwrap().to_string());
                    let theirs = strs(&sc["ai_deck"]);
                    let all: Vec<&String> = mine.iter().chain(theirs.iter()).chain([&my_hq, &ai_hq]).collect();
                    let missing: Vec<&&String> = all.iter().filter(|c| !ai.knows(c)).collect();
                    if !missing.is_empty() { skipped += 1; continue; }
                    // 第 1 条战略再跑一遍"所有升级全选"的版本
                    let variants: &[bool] = if strat == 1 { &[false, true] } else { &[false] };
                    for &upg in variants {
                    let upgraded_ai;
                    let ai_run: &Ai = if upg {
                        let picked: BTreeMap<String, Vec<i32>> = mine.iter().filter(|c| ai.has_upgrade_table(c)).map(|c| (c.clone(), (1..=6).collect())).collect();
                        upgraded_ai = ai.with_upgrades(&picked).unwrap();
                        &upgraded_ai
                    } else { &ai };
                    let setup = headless_core::Setup {
                        seed: 7 + n as i32, left_deck: Some(mine.clone()), right_deck: Some(theirs.clone()), headquarters: Some([my_hq.clone(), ai_hq.clone()]),
                        rng_profile: None, campaign_strategy: Some(strat),
                    };
                    let tag = format!("{camp} strat{strat} scen{}{}", n + 1, if upg { " upgraded" } else { "" });
                    let res: Result<i32, String> = (|| {
                        let mut st = ai_run.core.new_game(setup)?;
                        let mut steps = 0;
                        while st.outcome.is_none() && steps < 3000 {
                            let Some(cmd) = ai_run.core.think(&st)? else { break };
                            st = ai_run.core.apply(&st, cmd, st.revision, true)?;
                            steps += 1;
                        }
                        Ok(st.turn)
                    })();
                    match res { Ok(_) => ran += 1, Err(e) => failed.push(format!("{tag}: {e}")) }
                    }
                }
            }
        }
        println!("selfplay: ran {ran}, skipped {skipped} (cards not modelled), failed {}", failed.len());
        for f in &failed { println!("  FAIL {f}"); }
        assert!(failed.is_empty(), "{} self-play failures", failed.len());
    }
}
#[cfg(all(test, feature = "client-data-tests"))]
mod headless_training_tests {
    use super::*;
    use crate::ClientData;

    const AI_PLAYER_ID: i32 = -9178;
    use serde_json::json;

    fn core() -> Ai {
        let library = ClientData::from_env();
        Ai::load_training(&library).unwrap()
    }

    #[test]
    #[ignore = "requires locally exported Call to Arms client tables"]
    fn call_to_arms_muster_spending_and_balance() {
        let ai = Ai::load_training(&ClientData::new("local-data/call-to-arms")).unwrap();
        let old = core();
        assert!(!old.knows("card_event_napalm_inv"));
        assert_eq!(old.core.defs["card_event_form_battle_line"].cost, 4);
        assert_eq!(ai.core.defs["card_event_form_battle_line"].cost, 3);
        assert_eq!(ai.core.defs["card_unit_a5m4_claude"].attack, 1);
        assert!(ai.core.defs["card_unit_m24_chaffee"].blitz);
        assert!(ai.knows("card_event_code_talkers"));

        let play = |mirror: &mut Mirror, definition: &str| {
            let code = ai.core.defs[definition].native_code.as_deref().unwrap();
            let action = wire(&ai, mirror, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":code}));
            mirror.accept(&ai, &action).unwrap();
        };

        let mut muster = game(&ai, vec![
            native_card(&ai, 10, "card_event_defense_council", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_211th_basargino_inv", Side::Left, Zone::Support),
        ]);
        play(&mut muster, "card_event_defense_council");
        let forces: Vec<_> = muster.state.cards.iter()
            .filter(|card| card.definition == "card_unit_neutral_force" && card.zone == Zone::Support)
            .collect();
        assert_eq!(forces.len(), 2);
        for force in forces {
            assert_eq!(force.attack, 3);
            let script = force.script.as_ref().unwrap();
            assert!(script.granted_shock);
            assert_eq!(script.mobilize, Some(true));
        }

        for (available, remaining, hq) in [(15, 7, 20), (16, 0, 8)] {
            let mut napalm = game(&ai, vec![
                native_card(&ai, 10, "card_event_napalm_inv", Side::Left, Zone::Hand),
                native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            ]);
            napalm.state.players[0].max_kredits = available;
            napalm.state.players[0].kredits = available;
            play(&mut napalm, "card_event_napalm_inv");
            assert_eq!(napalm.state.players[0].kredits, remaining);
            assert_eq!(napalm.card(41).unwrap().defense, hq);
            assert_eq!(napalm.card(51).unwrap().zone, Zone::Discard);
        }
    }

    #[test]
    #[ignore = "requires locally exported Call to Arms client tables"]
    fn call_to_arms_target_pairs_and_branch_resolution() {
        let ai = Ai::load_training(&ClientData::new("local-data/call-to-arms")).unwrap();
        let spec: Pack = serde_json::from_str(include_str!("../engine/data/training-call-to-arms.json")).unwrap();
        assert_eq!(spec.cards.len(), 102);
        assert!(spec.cards.iter().all(|card| ai.knows(&card.id)));

        let friendly = |id| native_card(&ai, id, "card_unit_light_infantry", Side::Left, Zone::Support);
        let enemy = |id| native_card(&ai, id, "card_unit_light_infantry", Side::Right, Zone::Support);
        let make_game = |name: &str| game(&ai, vec![
            native_card(&ai, 10, name, Side::Left, Zone::Hand),
            friendly(11), friendly(12), friendly(13), enemy(51), enemy(52),
        ]);
        let act = |mirror: &Mirror, name: &str, first: i32, second: i32, branch: i32| {
            let code = ai.core.defs[name].native_code.as_deref().unwrap();
            let mut data = json!({"0":10,"1":1,"2":first,"3":branch,"4":code});
            if second > 0 { data["5"] = json!(second.to_string()); }
            wire(&ai, mirror, "PC", data)
        };

        let name = "card_event_planned_offensive_sov";
        let mut m = make_game(name);
        for (first, second) in [(11, 0), (11, 11), (11, 51), (41, 12)] {
            assert!(m.accept(&ai, &act(&m, name, first, second, 0)).is_err());
        }
        assert!(ai.core.legal(&m.state).unwrap().iter().any(|c|
            c.card_id == 10 && c.target_id == 11 && c.second_target_id == 12));
        let (kind, data, _) = m.plan(&ai).unwrap().unwrap();
        assert_eq!(kind, "PC");
        assert_ne!(data["2"], data["5"]);
        assert!(data.contains_key("5"));
        m.accept(&ai, &act(&m, name, 11, 12, 0)).unwrap();
        assert_eq!([11, 12, 13, 51].map(|id| m.card(id).unwrap().attack), [3, 3, 2, 1]);

        let name = "card_event_strike_at_the_rear";
        let mut m = make_game(name);
        assert!(m.accept(&ai, &act(&m, name, 51, 52, 0)).is_err());
        assert!(m.accept(&ai, &act(&m, name, 51, 0, 1)).is_err());
        m.accept(&ai, &act(&m, name, 51, 52, 1)).unwrap();
        assert!([51, 52].iter().all(|id| m.card(*id).unwrap().zone == Zone::Discard));

        let name = "card_event_code_talkers";
        let mut m = make_game(name);
        m.state.players[0].kredits = 8;
        m.accept(&ai, &act(&m, name, 11, 51, 0)).unwrap();
        assert_eq!((m.card(11).unwrap().side, m.card(51).unwrap().side), (Side::Right, Side::Left));
    }

    #[test]
    #[ignore = "requires locally exported Call to Arms client tables"]
    fn call_to_arms_fight_and_order_reactions() {
        let ai = Ai::load_training(&ClientData::new("local-data/call-to-arms")).unwrap();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_brandenburgers", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_580_infantry_regiment", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Support),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let action = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":12,"3":0,
            "4":ai.core.defs["card_event_brandenburgers"].native_code,"5":"51"}));
        m.accept(&ai, &action).unwrap();
        assert_eq!(m.card(12).unwrap().attack, 3);
        assert_eq!(m.card(12).unwrap().defense, 2);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);

        let order = "card_event_abcd_encirclement";
        let mut m = game(&ai, vec![
            native_card(&ai, 11, "card_unit_the_steelbacks", Side::Left, Zone::Support),
            native_card(&ai, 50, order, Side::Right, Zone::Hand),
            native_card(&ai, 51, order, Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_light_infantry", Side::Right, Zone::Deck),
        ]);
        m.state.active = Side::Right;
        for (id, hq, deck_zone) in [(50, 20, Zone::Deck), (51, 17, Zone::Hand)] {
            let action = wire(&ai, &m, "PC", json!({"0":id,"1":1,"2":0,"3":0,
                "4":ai.core.defs[order].native_code}));
            m.accept(&ai, &action).unwrap();
            assert_eq!(m.card(41).unwrap().defense, hq);
            assert_eq!(m.card(52).unwrap().zone, deck_zone);
        }
    }

    fn native_card(ai: &Ai, id: i32, definition: &str, side: Side, zone: Zone) -> Card {
        let def = &ai.core.defs[definition];
        Card {
            id, definition: definition.into(), side, zone, attack: def.attack, defense: def.defense,
            moves: 0, attacks: 0, script: None,
        }
    }

    fn game(ai: &Ai, extra: Vec<Card>) -> Mirror {
        let mut cards = vec![
            native_card(ai, 1, "card_location_london", Side::Left, Zone::Support),
            native_card(ai, 41, "card_location_london", Side::Right, Zone::Support),
        ];
        cards.extend(extra);
        let mut players = [Player::default(), Player::default()];
        for p in &mut players {
            p.kredits = 6;
            p.max_kredits = 6;
        }
        for c in &cards {
            if c.zone == Zone::Deck {
                players[c.side.index()].deck.push(c.id);
            }
        }
        let positions = cards.iter().map(|c| (c.id, 0)).collect();
        let state = ai.core.bootstrap(State {
            schema_version: 2, rules_version: headless_core::RULES.into(),
            catalog_hash: ai.core.hash.clone(), seed: 0, logic_random: None,
            revision: 0, turn: 5, active: Side::Left, outcome: None, players, cards,
            battle: Some(Battle {
                positions, spawn_turn: 5, client_random: Some(ClientRandom {
                    initial_seed: 123456, seed: 123456, draws: 0,
                }), ..Default::default()
            }),
        }).unwrap();
        Mirror { state, awaiting_start: false, first_start: false, players: [100, AI_PLAYER_ID], checksum_key: "56".into() }
    }

    fn wire(ai: &Ai, game: &Mirror, kind: &str, fields: Value) -> MatchAction {
        let side = game.state.active;
        let mut data = fields.as_object().unwrap().clone();
        data.insert("56".into(), json!(game.enemy_defense(ai, side).unwrap().to_string()));
        data.insert("side".into(), json!(side_text(side)));
        MatchAction { action_type: kind.into(), player_id: Some(game.active_player_id()),
            action_data: Some(data), turn_number: game.turn(), ..Default::default() }
    }

    fn override_effects(ai: &mut Ai, id: &str, effects: Value, combat: Option<Value>) {
        let mut defs = ai.core.defs.values().cloned().collect::<Vec<_>>();
        let card = defs.iter_mut().find(|card| card.id == id).unwrap();
        card.effects = serde_json::from_value(effects).unwrap();
        if let Some(combat) = combat {
            card.combat = serde_json::from_value(combat).unwrap();
        }
        ai.core = Core::new(defs, None).unwrap();
    }

    #[test]
    fn start_turn_refills_before_callbacks_and_expires_only_friendly_counters() {
        let mut ai = core();
        override_effects(&mut ai, "card_unit_arado_ar_196", json!([{
            "on":"before_start_turn",
            "effects":[{"op":"kredits","side":"friendly","amount":2}]
        }]), None);
        override_effects(&mut ai, "card_event_plan", json!([]), Some(json!({"countermeasure":true})));
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_unit_arado_ar_196", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Hand),
        ]);
        for id in [11, 51] {
            let card = game.state.cards.iter_mut().find(|card| card.id == id).unwrap();
            card.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        }
        game.awaiting_start = true;
        game.first_start = true;
        let start = wire(&ai, &game, "XActionStartOfTurn", json!({}));
        game.accept(&ai, &start).unwrap();
        assert_eq!(game.state.players[0].max_kredits, 7);
        assert_eq!(game.state.players[0].kredits, 9);
        assert_eq!(game.card(11).unwrap().script.as_ref().unwrap().gotcha_activated, 0);
        assert_eq!(game.card(51).unwrap().script.as_ref().unwrap().gotcha_activated, 1);
    }

    #[test]
    fn countermeasure_stage_and_conversion_preserve_card_zones() {
        for (after_play, convert) in [(false, false), (true, false), (false, true)] {
            let mut ai = core();
            let mut reactions = vec![json!({
                "op":"trigger_countermeasure","target":{"kind":"source"},
                "stop_further_actions":true,"skip_discarding_order":convert
            })];
            if convert {
                reactions.push(json!({"op":"convert","target":{"kind":"subject"},"card":"card_event_plan"}));
            }
            override_effects(&mut ai, "card_event_production", json!([{
                "on":"other_played_from_hand","active_in":"hand","effects":reactions
            }]), Some(json!({"countermeasure":true, "counter_after_play":after_play})));
            override_effects(&mut ai, "card_event_mi_5", json!([{
                "on":"deploy","effects":[{"op":"native_stat","stat":"defense","amount":1,
                    "target":{"kind":"first","query":{"side":"friendly","area":"board","kind":"hq"}}}]
            }]), None);
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_event_production", Side::Right, Zone::Hand),
            ]);
            let counter = game.state.cards.iter_mut().find(|card| card.id == 50).unwrap();
            counter.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
            let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
            game.accept(&ai, &play).unwrap();
            assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
            assert_eq!(game.card(50).unwrap().script.as_ref().unwrap().gotcha_activated, 0);
            assert_eq!(game.card(1).unwrap().defense, if after_play { 21 } else { 20 });
            assert_eq!(game.card(10).unwrap().zone, Zone::Discard);
            if convert {
                let plan = game.card(5001).unwrap();
                assert_eq!((plan.definition.as_str(), plan.zone), ("card_event_plan", Zone::Hand));
                assert_eq!(game.state.cards.iter().filter(|card| card.side == Side::Left && card.zone == Zone::Hand).count(), 1);
            }
        }
    }

    #[test]
    fn imported_british_counters_use_wire_play_cost_target_and_card_zones() {
        let ai = core();
        for (name, order, target, triggered, converts, buffs) in [
            ("card_event_ultra", "card_event_mi_5", 0, true, false, false),
            ("card_event_hms_spectre", "card_event_mi_5", 0, true, true, false),
            ("card_event_dowding_system", "card_event_plan", 0, false, false, false),
            ("card_event_dowding_system", "card_event_grounded", 11, true, false, false),
            ("card_event_interception", "card_event_dilemma", 11, true, false, false),
            ("card_event_interception", "card_event_dilemma", 51, false, false, false),
            ("card_event_secret_operatives", "card_event_dilemma", 11, true, false, true),
            ("card_event_close_call", "card_event_dilemma", 11, true, false, false),
            ("card_event_close_call", "card_event_dilemma", 51, false, false, false),
        ] {
            let mut game = game(&ai, vec![
                native_card(&ai, 10, name, Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_m3a3_honey_desert", Side::Left, Zone::Support),
                native_card(&ai, 12, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
                native_card(&ai, 50, order, Side::Right, Zone::Hand),
                native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Support),
                native_card(&ai, 52, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
                native_card(&ai, 53, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
            ]);
            let counter = wire(&ai, &game, "PC", json!({
                "0":"10","1":"0","2":"0","3":"0","4":ai.core.defs[name].native_code
            }));
            game.accept(&ai, &counter).unwrap();
            assert_eq!(game.state.players[0].kredits, 6 - ai.core.defs[name].cost);
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &game, kind, json!({}));
                game.accept(&ai, &action).unwrap();
            }
            let spell = wire(&ai, &game, "PC", json!({
                "0":"50","1":"0","2":target,"3":"0","4":ai.core.defs[order].native_code
            }));
            game.accept(&ai, &spell).unwrap();
            assert_eq!(game.card(10).unwrap().zone, if triggered { Zone::Discard } else { Zone::Hand }, "{name}");
            assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
            let new_plan = game.state.cards.iter().any(|card| {
                card.definition == "card_event_plan" && card.side == Side::Right && card.zone == Zone::Hand
            });
            assert_eq!(new_plan, converts, "{name}");
            assert_eq!(game.card(11).unwrap().defense, if buffs { 5 } else { 3 }, "{name}");
            if name == "card_event_ultra" {
                assert_eq!(game.card(12).unwrap().zone, Zone::Hand);
                assert_eq!(game.state.players[1].deck, [53]);
            }
        }
    }

    #[test]
    fn imported_british_deployments_use_current_guard_and_target_state() {
        let ai = core();
        for with_guard in [false, true] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_stiff_upper_lip", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_no_9_commando", Side::Left, Zone::Hand),
                native_card(&ai, 12, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
                native_card(&ai, 13, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
                native_card(&ai, 50, "card_unit_m3a3_honey_desert", Side::Right, Zone::Support),
            ];
            if with_guard {
                cards.push(native_card(&ai, 14, "card_unit_garrison", Side::Left, Zone::Support));
            }
            let mut game = game(&ai, cards);
            let order = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"lq"}));
            game.accept(&ai, &order).unwrap();
            assert_eq!(game.state.players[0].deck.len(), usize::from(!with_guard));
            let deploy = wire(&ai, &game, "PC", json!({"0":"11","1":"2","2":"50","3":"0","4":"ox"}));
            game.accept(&ai, &deploy).unwrap();
            assert_eq!(game.card(50).unwrap().defense, 1);
        }
    }

    #[test]
    fn royal_research_reaches_bletchley_and_filters_each_zone_by_the_right_cost() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_royal_research", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_m3a3_honey_desert", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_arado_ar_196", Side::Right, Zone::Hand),
            native_card(&ai, 53, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
        ]);
        game.state.cards.iter_mut().find(|card| card.id == 51).unwrap().script =
            Some(headless_core::CardScript { kredit_givers: BTreeMap::from([(50, 6)]), ..Default::default() });
        for (source, code, index, new_card, expected) in [
            (10, "gv", 1, 5001, "card_event_expanded_royal_research"),
            (5001, "gt", 1, 5002, "card_event_advanced_royal_research"),
            (5002, "go", 1, 5003, "card_event_bletchley_park"),
        ] {
            game.state.players[0].kredits = 12;
            let play = wire(&ai, &game, "PC", json!({"0":source,"1":"0","2":"0","3":index,"4":code}));
            game.accept(&ai, &play).unwrap();
            assert_eq!(game.card(new_card).unwrap().definition, expected);
        }
        game.state.players[0].kredits = 12;
        let play = wire(&ai, &game, "PC", json!({"0":"5003","1":"0","2":"0","3":"0","4":"gq"}));
        game.accept(&ai, &play).unwrap();
        assert_eq!(game.card(51).unwrap().zone, Zone::Hand);
        assert_eq!(game.state.players[1].deck, [50, 52, 53]);
    }

    #[test]
    fn raf_mustang_taxes_only_non_british_cards_and_draws_when_targeted() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_unit_raf_mustang", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_m3a3_honey_desert", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_arado_ar_196", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_event_mi_5", Side::Left, Zone::Hand),
            native_card(&ai, 14, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_event_dilemma", Side::Right, Zone::Hand),
        ]);
        game.awaiting_start = true;
        game.first_start = true;
        let start = wire(&ai, &game, "XActionStartOfTurn", json!({}));
        game.accept(&ai, &start).unwrap();
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"2","2":"0","3":"0","4":"w7"}));
        game.accept(&ai, &play).unwrap();
        assert_eq!(game.state.players[0].fatigue, 0);
        assert_eq!(game.card(12).unwrap().script.as_ref().unwrap().kredit_givers[&10], 2);
        assert!(game.card(13).unwrap().script.as_ref().is_none_or(|s| s.kredit_givers.is_empty()));
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let action = wire(&ai, &game, kind, json!({}));
            game.accept(&ai, &action).unwrap();
        }
        let order = wire(&ai, &game, "PC", json!({"0":"50","1":"0","2":"10","3":"0","4":"sC"}));
        game.accept(&ai, &order).unwrap();
        assert_eq!(game.card(14).unwrap().zone, Zone::Hand);
        assert_eq!(game.card(14).unwrap().script.as_ref().unwrap().kredit_givers[&10], 2);
    }

    #[test]
    fn land_girls_bond_checks_the_turn_start_board_and_shares_draw_fatigue() {
        let ai = core();
        for has_bond in [false, true] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_the_land_girls", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
            ];
            if has_bond {
                cards.push(native_card(&ai, 12, "card_unit_garrison", Side::Left, Zone::Support));
            }
            let mut game = game(&ai, cards);
            game.awaiting_start = true;
            game.first_start = true;
            let start = wire(&ai, &game, "XActionStartOfTurn", json!({}));
            game.accept(&ai, &start).unwrap();
            let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"wb"}));
            game.accept(&ai, &play).unwrap();
            assert_eq!(game.card(11).unwrap().zone, Zone::Hand);
            assert_eq!(game.state.players[0].fatigue, if has_bond { 1 } else { 2 });
            assert_eq!(game.card(1).unwrap().defense, if has_bond { 19 } else { 17 });
        }
    }

    #[test]
    fn breakthrough_reduces_operation_cost_only_on_a_kill_and_only_this_turn() {
        let ai = core();
        for victim_defense in [2, 4] {
            let mut victim = native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support);
            victim.defense = victim_defense;
            let mut friendly = native_card(&ai, 11, "card_unit_panzergrenadier", Side::Left, Zone::Support);
            friendly.moves = 1;
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_event_breakthrough", Side::Left, Zone::Hand),
                friendly,
                victim,
            ]);
            let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"2T"}));
            game.accept(&ai, &play).unwrap();
            assert_eq!(game.card(50).unwrap().zone, if victim_defense == 2 { Zone::Discard } else { Zone::Support });
            let move_card = wire(&ai, &game, "ML", json!({"0":"11","1":"0","2":"4n"}));
            game.accept(&ai, &move_card).unwrap();
            assert_eq!(game.state.players[0].kredits, if victim_defense == 2 { 3 } else { 2 });
            let pass = wire(&ai, &game, "XActionEndOfTurn", json!({}));
            game.accept(&ai, &pass).unwrap();
            assert_eq!(game.card(11).unwrap().script.as_ref().map_or(0, |script| script.temp_operation), 0);
        }
    }

    #[test]
    fn dive_bombing_restores_only_its_own_attack_modifier() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_dive_bombing", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_panzergrenadier", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_event_for_freedom", Side::Right, Zone::Hand),
        ]);
        let dive = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"2W"}));
        game.accept(&ai, &dive).unwrap();
        assert_eq!((game.card(50).unwrap().attack, game.card(50).unwrap().defense), (0, 2));
        for name in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let advance = wire(&ai, &game, name, json!({}));
            game.accept(&ai, &advance).unwrap();
        }
        assert_eq!(game.card(50).unwrap().attack, 0);
        let buff = wire(&ai, &game, "PC", json!({"0":"51","1":"0","2":"50","3":"0","4":"bq"}));
        game.accept(&ai, &buff).unwrap();
        assert_eq!(game.card(50).unwrap().attack, 1);
        for name in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let advance = wire(&ai, &game, name, json!({}));
            game.accept(&ai, &advance).unwrap();
        }
        assert_eq!(game.card(50).unwrap().attack, 4);
        assert!(game.card(50).unwrap().script.as_ref().unwrap().attack_givers.is_empty());
    }

    #[test]
    fn encirclement_creates_a_fresh_frontline_copy_with_blitz() {
        let ai = core();
        let mut veteran = native_card(&ai, 11, "card_unit_panzergrenadier", Side::Left, Zone::Front);
        veteran.attack += 2;
        veteran.defense -= 1;
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_encirclement", Side::Left, Zone::Hand), veteran,
        ]);
        let copy = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"2Y"}));
        game.accept(&ai, &copy).unwrap();
        let fresh = game.state.cards.iter().find(|card| card.id != 11
            && card.definition == "card_unit_panzergrenadier").unwrap();
        assert_eq!((fresh.zone, fresh.attack, fresh.defense), (Zone::Front, 3, 3));
        assert_eq!((fresh.moves, fresh.attacks), (1, 1));
    }

    #[test]
    fn german_destroyed_callbacks_draw_before_removal_and_credit_only_once() {
        let mut ai = core();
        override_effects(&mut ai, "card_unit_panzergrenadier", json!([{
            "on":"drawn",
            "effects":[{"op":"if", "condition":{"test":"any","query":{
                "side":"enemy","area":"board","card":"card_unit_arado_ar_196"
            }},"then":[{"op":"memory","target":{"kind":"source"},"key":"victim_still_on_board","value":1}]}]
        }]), None);
        let mut bomber = native_card(&ai, 10, "card_unit_dornier_do_217", Side::Left, Zone::Support);
        bomber.attacks = 1;
        let mut game = game(&ai, vec![
            bomber,
            native_card(&ai, 11, "card_unit_marder_iii_h", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_158_nachschub", Side::Left, Zone::Support),
            native_card(&ai, 13, "card_event_sudden_strike", Side::Left, Zone::Hand),
            native_card(&ai, 14, "card_unit_panzergrenadier", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_panzergrenadier", Side::Right, Zone::Support),
            native_card(&ai, 52, "card_event_plan", Side::Right, Zone::Hand),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Hand),
        ]);
        let attack = wire(&ai, &game, "AC", json!({"0":"10","1":"50","2":"3Z","3":"3X"}));
        game.accept(&ai, &attack).unwrap();
        assert_eq!(game.state.players[0].kredits, 6);
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(game.card(14).unwrap().zone, Zone::Hand);
        assert_eq!(game.card(14).unwrap().script.as_ref().unwrap().memory["victim_still_on_board"], 1);
        assert_eq!((52..=53).filter(|id| game.card(*id).unwrap().zone == Zone::Hand).count(), 1);
        let strike = wire(&ai, &game, "PC", json!({"0":"13","1":"0","2":"51","3":"0","4":"3e"}));
        game.accept(&ai, &strike).unwrap();
        assert_eq!(game.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(game.state.players[0].kredits, 4);
        assert_eq!((52..=53).filter(|id| game.card(*id).unwrap().zone == Zone::Hand).count(), 1);
    }

    #[test]
    fn nate_death_uses_every_slot_of_the_client_static_pool() {
        let ai = core();
        let expected = [
            "card_unit_sakura_regiment", "card_unit_3rd_yokosuka", "card_unit_type_97_te_ke",
            "card_unit_20th_infantry_regiment", "card_unit_118_mixed_regiment", "card_unit_murase_battalion",
            "card_unit_78th_yongsan", "card_unit_1st_recon", "card_unit_5th_sasebo_snlf",
            "card_unit_34th_infantry_regiment", "card_unit_shibata_regiment", "card_unit_ki_51_sonia",
            "card_unit_type94_tk", "card_unit_15th_cavalry_regiment", "card_unit_1st_signal_regiment",
            "card_unit_33rd_recon", "card_unit_41st_bicycle_regiment", "card_unit_kawasaki_ki_10",
            "card_unit_himeji_regiment", "card_unit_model_25", "card_unit_type_93",
            "card_unit_56th_recon", "card_unit_58th_infantry_regiment", "card_unit_type_92_jyu_shokasa",
            "card_unit_wakamatsu_regiment",
        ];
        let initial = game(&ai, vec![
            native_card(&ai, 10, "card_event_sudden_strike", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_ki_27_nate", Side::Right, Zone::Support),
        ]);
        let mut exercised = std::collections::BTreeSet::new();
        for seed in 1..=512 {
            let rng = ClientRandom { initial_seed: seed as i32, seed, draws: 0 };
            let mut reference = rng.clone();
            let burn = reference.range(1, 10).unwrap();
            for _ in 0..burn {
                reference.range(0, 1).unwrap();
            }
            let slot = reference.range(0, expected.len() as i32 - 1).unwrap() as usize;
            if !exercised.insert(slot) {
                continue;
            }
            let mut game = initial.clone();
            game.state.battle.as_mut().unwrap().client_random = Some(rng);
            let strike = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"3e"}));
            game.accept(&ai, &strike).unwrap();
            assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
            let hand: Vec<_> = game.state.cards.iter().filter(|c| c.side == Side::Right && c.zone == Zone::Hand).collect();
            assert_eq!(hand.len(), 1);
            assert_eq!(hand[0].definition, expected[slot], "seed {seed}");
            assert!(!hand[0].script.as_ref().is_some_and(|script| script.card_seen));
            let actual = game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
            assert_eq!((actual.seed, actual.draws), (reference.seed, reference.draws));
            if exercised.len() == expected.len() {
                break;
            }
        }
        assert_eq!(exercised.len(), expected.len());
    }

    #[test]
    fn sasebo_grows_on_friendly_navy_play_and_shuffles_before_drawing_on_death() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_unit_5th_sasebo_snlf", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_event_ijn_shirakumo", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_sudden_strike", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 14, "card_event_dilemma", Side::Left, Zone::Deck),
            native_card(&ai, 15, "card_event_raid", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
        ]);
        let navy = wire(&ai, &game, "PC", json!({"0":"11","1":"0","2":"50","3":"0","4":"wW"}));
        game.accept(&ai, &navy).unwrap();
        assert_eq!((game.card(10).unwrap().attack, game.card(10).unwrap().defense), (2, 2));

        let mut deck = game.state.players[0].deck.clone();
        let mut rng = game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().clone();
        rng.shuffle(&mut deck).unwrap();
        let drawn = deck.remove(0);
        let death = wire(&ai, &game, "PC", json!({"0":"12","1":"0","2":"10","3":"0","4":"3e"}));
        game.accept(&ai, &death).unwrap();
        assert_eq!(game.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(game.card(drawn).unwrap().zone, Zone::Hand);
        assert_eq!(game.state.players[0].deck, deck);
        let actual = game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
        assert_eq!((actual.seed, actual.draws), (rng.seed, rng.draws));
    }

    #[test]
    fn base_tactical_withdrawal_repairs_and_restores_actions_without_resetting_stats() {
        let ai = core();
        let mut unit = native_card(&ai, 11, "card_unit_panzergrenadier", Side::Left, Zone::Front);
        unit.attack += 2;
        unit.defense -= 1;
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_tactical_withdrawal", Side::Left, Zone::Hand),
            unit,
        ]);
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"0y"}));
        game.accept(&ai, &play).unwrap();
        let unit = game.card(11).unwrap();
        assert_eq!((unit.zone, unit.attack, unit.defense), (Zone::Support, 5, 3));
        assert_eq!((unit.moves, unit.attacks), (1, 1));
    }

    #[test]
    fn base_precision_bombing_uses_current_bomber_attack_and_panther_protection() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_for_precision_bombing", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_mosquito_bomber", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_unit_panther", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Support),
        ]);
        let printed = ai.core.defs["card_event_for_precision_bombing"].cost;
        let bomber = game.card(11).unwrap().attack;
        let panther = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"0e"}));
        assert!(game.accept(&ai, &panther).is_err());
        assert_eq!(game.state.players[0].kredits, 6);
        let arado = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"0e"}));
        game.accept(&ai, &arado).unwrap();
        assert_eq!(game.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(game.state.players[0].kredits, 6 - (printed - bomber).max(0));
    }

    #[test]
    fn base_excess_damage_moves_only_the_overkill_to_enemy_hq() {
        let ai = core();
        let mut attacker = native_card(&ai, 10, "card_unit_756th_regiment", Side::Left, Zone::Front);
        attacker.attacks = 1;
        let defender = native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support);
        let excess = attacker.attack - defender.defense;
        let mut game = game(&ai, vec![attacker, defender]);
        let order = wire(&ai, &game, "AC", json!({"0":"10","1":"50","2":"8R","3":"3X"}));
        game.accept(&ai, &order).unwrap();
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(game.card(41).unwrap().defense, 20 - excess);
    }

    #[test]
    fn base_war_bonds_adds_two_slots_and_draws_only_once_on_the_next_friendly_turn() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_war_bonds", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_event_plan", Side::Right, Zone::Deck),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"bP"}));
        game.accept(&ai, &play).unwrap();
        assert_eq!(game.state.players[0].max_kredits, 8);
        assert_eq!(game.state.players[0].kredits, 1);
        for remaining in [3, 1, 1, 0] {
            for name in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &game, name, json!({}));
                game.accept(&ai, &action).unwrap();
            }
            assert_eq!(game.state.players[0].deck.len(), remaining);
        }
    }

    #[test]
    fn deployment_counters_keep_the_unit_and_skip_only_deployment_effects() {
        let mut ai = core();
        override_effects(&mut ai, "card_unit_ox_and_bucks", json!([
            {"on":"enter_play","effects":[{"op":"native_stat","target":{"kind":"source"},"stat":"attack","amount":1}]},
            {"on":"deploy","effects":[{"op":"damage","target":{"kind":"chosen"},"amount":2}]}
        ]), None);
        for (counter, unit, target, blocked) in [
            ("card_event_evasive_action", "card_unit_ox_and_bucks", 11, true),
            ("card_event_close_call", "card_unit_ox_and_bucks", 11, true),
            ("card_event_close_call", "card_unit_arado_ar_196", 0, false),
            ("card_event_evasive_action", "card_unit_arado_ar_196", 0, true),
            ("card_event_evasive_action", "card_unit_m3a3_honey_desert", 0, false),
            ("card_event_close_call", "card_unit_panzer_iv_f2", 52, false),
        ] {
            let mut game = game(&ai, vec![
                native_card(&ai, 10, counter, Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_m3a3_honey_desert", Side::Left, Zone::Support),
                native_card(&ai, 50, unit, Side::Right, Zone::Hand),
                native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
                native_card(&ai, 52, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            ]);
            let counter_action = wire(&ai, &game, "PC", json!({
                "0":"10","1":"0","2":"0","3":"0","4":ai.core.defs[counter].native_code
            }));
            game.accept(&ai, &counter_action).unwrap();
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &game, kind, json!({}));
                game.accept(&ai, &action).unwrap();
            }
            let money = game.state.players[1].kredits;
            let play = wire(&ai, &game, "PC", json!({
                "0":"50","1":"1","2":target,"3":"0","4":ai.core.defs[unit].native_code
            }));
            game.accept(&ai, &play).unwrap();
            assert_eq!(game.card(50).unwrap().zone, Zone::Support);
            assert_eq!(game.state.players[1].kredits, money - ai.core.defs[unit].cost);
            assert_eq!(game.card(10).unwrap().zone, if blocked { Zone::Discard } else { Zone::Hand },
                       "{counter} against {unit} targeting {target}");
            assert_eq!(game.card(11).unwrap().defense, 3);
            if unit == "card_unit_ox_and_bucks" {
                assert_eq!(game.card(50).unwrap().attack, ai.core.defs[unit].attack + 1);
            }
            if target == 52 {
                assert_eq!(game.card(52).unwrap().zone, Zone::Hand);
            }
        }
    }

    #[test]
    fn surviving_units_and_their_observers_run_after_unit_combat() {
        let ai = core();
        for (opponent, suppressed, survival) in [(50, false, true), (50, true, true), (41, false, false)] {
            let mut buffalo = native_card(&ai, 10, "card_unit_british_buffalo", Side::Left, Zone::Front);
            buffalo.attacks = 1;
            buffalo.defense = 5;
            if suppressed {
                buffalo.script.get_or_insert_with(Default::default).suppressed = true;
            }
            let mut cards = vec![buffalo,
                native_card(&ai, 11, "card_unit_slashers", Side::Left, Zone::Support),
            ];
            if opponent == 50 {
                cards.push(native_card(&ai, 50, "card_unit_866th_rifles", Side::Right, Zone::Support));
            }
            let mut game = game(&ai, cards);
            let code = if opponent == 50 { "z4" } else { "0N" };
            let attack = wire(&ai, &game, "AC", json!({"0":"10","1":opponent,"2":"hU","3":code}));
            game.accept(&ai, &attack).unwrap();
            let own_callback = survival && !suppressed;
            assert_eq!(game.card(10).unwrap().attack, 2 + i32::from(own_callback));
            assert_eq!(game.state.cards.iter().filter(|c| c.definition == "card_unit_garrison"
                && c.side == Side::Left && c.zone == Zone::Support).count(), usize::from(survival));
            if survival {
                assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
                assert_eq!(game.state.cards.iter().filter(|c| c.definition == "card_event_blast"
                    && c.side == Side::Right && c.zone == Zone::Hand).count(), 2);
            }
        }
    }

    #[test]
    fn damaged_targeting_uses_current_maximum_defense() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_critical_hit", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_raf_mustang", Side::Right, Zone::Support),
        ]);
        let action = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"7N"}));
        assert!(game.accept(&ai, &action).is_err());
        let target = game.state.cards.iter_mut().find(|card| card.id == 50).unwrap();
        target.script.get_or_insert_with(Default::default).max_defense = Some(target.defense + 2);
        game.accept(&ai, &action).unwrap();
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn retreat_batches_follow_frontline_positions_and_trigger_typhoon() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_delaying_tactics", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_866th_rifles", Side::Right, Zone::Front),
            native_card(&ai, 51, "card_unit_m3a3_honey_desert", Side::Right, Zone::Front),
            native_card(&ai, 52, "card_unit_typhoon_mk_ib", Side::Right, Zone::Support),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Deck),
            native_card(&ai, 54, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let positions = &mut game.state.battle.as_mut().unwrap().positions;
        positions.insert(50, 1);
        positions.insert(52, 1);
        let unit = game.state.cards.iter_mut().find(|card| card.id == 50).unwrap();
        unit.moves = 1;
        unit.attack += 1;
        let attack = unit.attack;

        let action = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0E"}));
        game.accept(&ai, &action).unwrap();
        assert!(!game.state.cards.iter().any(|card| card.zone == Zone::Front));
        assert_eq!(game.state.battle.as_ref().unwrap().positions[&51], 1);
        assert_eq!(game.state.battle.as_ref().unwrap().positions[&50], 3);
        assert_eq!(game.card(50).unwrap().moves, 0);
        assert_eq!(game.card(50).unwrap().attack, attack);
        assert_eq!(game.card(53).unwrap().zone, Zone::Hand);
        assert_eq!(game.card(54).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn hull_down_can_resolve_an_empty_hand_choice() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_hull_down", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"qK"}));
        m.accept(&ai, &play).unwrap();
        let empty = wire(&ai, &m, "HT", json!({"0":10,"1":0}));
        m.accept(&ai, &empty).unwrap();
        assert!(m.state.battle.as_ref().unwrap().pending_hand.is_none());
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn missouri_retreats_each_neighbor_in_a_separate_step() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_uss_missouri", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_middlesex_regiment", Side::Right, Zone::Front),
            native_card(&ai, 51, "card_unit_swordfish", Side::Right, Zone::Front),
            native_card(&ai, 52, "card_unit_swordfish", Side::Right, Zone::Front),
            native_card(&ai, 53, "card_unit_raaf_walrus", Side::Right, Zone::Support),
        ]);
        m.state.battle.as_mut().unwrap().positions.extend([(50, 0), (51, 1), (52, 2), (53, 1)]);

        let action = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":51,"3":0,"4":"tY"}));
        m.accept(&ai, &action).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(50).unwrap().zone, Zone::Support);
        assert_eq!(m.card(52).unwrap().zone, Zone::Support);
        let positions = &m.state.battle.as_ref().unwrap().positions;
        assert_eq!((positions[&50], positions[&52], positions[&53]), (1, 2, 3));
    }

    #[test]
    fn ura_grants_excess_damage_to_an_already_suppressed_unit() {
        let ai = core();
        let mut attacker = native_card(&ai, 11, "card_unit_36th_cavalry", Side::Left, Zone::Front);
        attacker.script = Some(headless_core::CardScript { suppressed: true, ..Default::default() });
        attacker.attacks = 1;
        let mut defender = native_card(&ai, 50, "card_unit_hampshire_regiment", Side::Right, Zone::Support);
        defender.defense = 2;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_ura", Side::Left, Zone::Hand),
            attacker, defender,
        ]);
        let hq_before = m.card(41).unwrap().defense;

        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"8j"}));
        m.accept(&ai, &play).unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":11,"1":50,"2":"pq","3":"w2"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(41).unwrap().defense, hq_before - 4);
    }

    #[test]
    fn honorifics_converts_to_a_ready_blitz_unit() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_honorifics", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 12, "card_unit_44th_silesia", Side::Left, Zone::Discard),
        ]);
        m.state.battle.as_mut().unwrap().history.record_destroyed(headless_core::history::DestroyedCard {
            side: Side::Left, card_id: 12, definition: "card_unit_44th_silesia".into(), turn: 4, killer_id: 0,
        });

        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":11,"3":0,"4":"tj"}));
        m.accept(&ai, &play).unwrap();
        let replacement = m.card(5001).unwrap();
        assert_eq!(replacement.definition, "card_unit_44th_silesia");
        assert_eq!((replacement.moves, replacement.attacks), (1, 1));
        let attack = wire(&ai, &m, "AC", json!({"0":5001,"1":41,"2":"ww","3":"0N"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(5001).unwrap().attacks, 0);
    }

    #[test]
    fn ilyushin_uses_destruction_history_from_before_banzai() {
        let ai = core();
        for earlier_loss in [false, true] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_banzai_charge", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_97th_rifles", Side::Right, Zone::Support),
                native_card(&ai, 51, "card_unit_ilyushin_10", Side::Right, Zone::Support),
                native_card(&ai, 52, "card_unit_light_infantry", Side::Right, Zone::Discard),
            ]);
            if earlier_loss {
                m.state.battle.as_mut().unwrap().history.record_destroyed(headless_core::history::DestroyedCard {
                    side: Side::Right, card_id: 52, definition: "card_unit_light_infantry".into(), turn: 4, killer_id: 0,
                });
            }

            let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"jj"}));
            m.accept(&ai, &play).unwrap();
            let survivors = m.state.cards.iter()
                .filter(|card| card.side == Side::Right && card.zone == Zone::Support && card.id != 41)
                .map(|card| card.definition.as_str()).collect::<Vec<_>>();
            assert_eq!(survivors, if earlier_loss { vec!["card_unit_light_infantry"] } else { vec![] });
        }
    }

    #[test]
    fn queens_own_returns_a_captured_unit_to_its_original_deck() {
        let ai = core();
        let mut captive = native_card(&ai, 50, "card_unit_hampshire_regiment", Side::Right, Zone::Support);
        captive.script = Some(headless_core::CardScript { original_owner: Some(Side::Left), ..Default::default() });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_queens_own", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
            captive,
        ]);
        m.state.players[Side::Left.index()].kredits = 7;
        m.state.players[Side::Left.index()].max_kredits = 7;
        let action = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":50,"3":0,"4":"sQ"}));
        m.accept(&ai, &action).unwrap();

        assert_eq!(m.card(50).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(50).unwrap().side, Side::Left);
        assert_eq!(m.state.players[Side::Left.index()].deck, vec![50, 11]);
        assert_eq!(m.state.players[Side::Right.index()].deck, vec![51]);
    }

    #[test]
    fn infantry_regiment_25_heals_its_hq_on_its_own_attack() {
        let ai = core();
        let mut unit = native_card(&ai, 10, "card_unit_infantry_regiment_25", Side::Left, Zone::Front);
        unit.attacks = 1;
        let mut m = game(&ai, vec![unit]);
        let hq_before = m.card(1).unwrap().defense;
        let attack = wire(&ai, &m, "AC", json!({"0":10,"1":41,"2":"we","3":"0N"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(1).unwrap().defense, hq_before + 2);
    }

    #[test]
    fn autokanone_triggers_when_the_deployed_unit_dies_in_its_own_fight() {
        let ai = core();
        let mut target = native_card(&ai, 50, "card_unit_tigercat", Side::Right, Zone::Support);
        target.defense = 2;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_henschel_he_129", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_15_cm_autokanone", Side::Left, Zone::Support),
            target,
        ]);
        let hq_before = m.card(41).unwrap().defense;
        let action = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":50,"3":0,"4":"vh"}));
        m.accept(&ai, &action).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(41).unwrap().defense, hq_before - 1);
    }

    #[test]
    fn mutual_combat_destruction_resolves_the_defender_first() {
        let ai = core();
        let mut attacker = native_card(&ai, 10, "card_unit_ilyushin_10", Side::Left, Zone::Support);
        attacker.attacks = 1;
        let mut defender = native_card(&ai, 50, "card_unit_414th_rifles", Side::Right, Zone::Front);
        defender.defense = 4;
        let mut m = game(&ai, vec![attacker, defender,
            native_card(&ai, 11, "card_unit_stz_5_katyusha", Side::Left, Zone::Discard),
        ]);
        m.state.battle.as_mut().unwrap().history.record_destroyed(headless_core::history::DestroyedCard {
            side: Side::Left, card_id: 11, definition: "card_unit_stz_5_katyusha".into(), turn: 4, killer_id: 0,
        });

        let action = wire(&ai, &m, "AC", json!({"0":10,"1":50,"2":"ve","3":"Bn"}));
        m.accept(&ai, &action).unwrap();

        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(5001).unwrap().definition, "card_unit_97th_rifles");
        assert_eq!(m.card(5002).unwrap().definition, "card_unit_stz_5_katyusha");
        assert_eq!(m.card(5002).unwrap().zone, Zone::Support);
    }

    #[test]
    fn banzai_destroys_revealed_units_and_spares_unrevealed_covert_units() {
        let ai = core();
        let mut revealed = native_card(&ai, 50, "card_unit_92nd_naval_brigade", Side::Right, Zone::Support);
        revealed.attack = 4;
        revealed.script = Some(headless_core::CardScript { covert_revealed: true, ..Default::default() });
        let mut hidden = native_card(&ai, 51, "card_unit_92nd_naval_brigade", Side::Right, Zone::Support);
        hidden.attack = 4;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_banzai_charge", Side::Left, Zone::Hand),
            revealed, hidden,
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"jj"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(51).unwrap().zone, Zone::Support);
    }

    #[test]
    fn korsun_discount_counts_unrevealed_friendly_units() {
        let ai = core();
        let m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_122nd_korsun", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_92nd_naval_brigade", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 50, "card_unit_92nd_naval_brigade", Side::Right, Zone::Support),
        ]);
        let card = m.card(10).unwrap();
        assert_eq!(ai.core.action_cost(&m.state, card, ActionKind::Deploy, 0),
            ai.core.defs[&card.definition].cost - 2);
    }

    #[test]
    fn bolster_sets_operation_cost_after_permanent_modifiers() {
        let ai = core();
        let mut target = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front);
        target.script = Some(headless_core::CardScript { operation_buff: 3, ..Default::default() });
        let before = target.attack;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_bolster_the_ranks", Side::Left, Zone::Hand), target,
        ]);
        let cost = ai.core.action_cost(&m.state, m.card(11).unwrap(), ActionKind::Move, 0);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":11,"3":0,"4":"gL"}));
        m.accept(&ai, &play).unwrap();
        let target = m.card(11).unwrap();
        assert_eq!(target.attack, before + cost);
        assert_eq!(ai.core.action_cost(&m.state, target, ActionKind::Move, 0), 0);
    }

    #[test]
    fn pathfinders_that_kill_their_deployment_target_can_move_as_veterans() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_327th_pathfinders", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let deploy = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":50,"3":0,"4":"mP"}));
        m.accept(&ai, &deploy).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(10).unwrap().script.as_ref().unwrap().veteran_definition.as_deref(),
            Some("card_unit_327th_pathfinders_vet"));
        let advance = wire(&ai, &m, "ML", json!({"0":10,"1":0,"2":"mP"}));
        m.accept(&ai, &advance).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Front);
    }

    #[test]
    fn homefront_followups_use_british_infantry_from_the_previous_friendly_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_valentine_mk_ii", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_the_polar_bears", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_no_9_commando", Side::Left, Zone::Support),
        ]);
        let turn = m.turn();
        m.state.battle.as_mut().unwrap().history.record_play(headless_core::history::PlayedCard {
            side: Side::Left, card_id: 12, definition: "card_unit_no_9_commando".into(), turn: turn - 2,
            tags: Vec::new(),
        });
        let valentine = wire(&ai, &m, "PC", json!({"0":10,"1":2,"2":0,"3":0,"4":"w0"}));
        m.accept(&ai, &valentine).unwrap();
        assert_eq!(m.card(10).unwrap().moves, 1);
        let polar_bears = wire(&ai, &m, "PC", json!({"0":11,"1":3,"2":0,"3":0,"4":"w3"}));
        m.accept(&ai, &polar_bears).unwrap();
        assert_eq!((m.card(11).unwrap().attack, m.card(11).unwrap().defense), (3, 4));
    }

    #[test]
    fn scouting_party_uses_its_printed_intel_before_spawning_units() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_scouting_party", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_event_plan", Side::Right, Zone::Hand),
        ]);
        let before = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":m.code(&ai, 10).unwrap()}));
        m.accept(&ai, &play).unwrap();
        assert!(m.card(50).unwrap().script.as_ref().unwrap().card_seen);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, before + 1);
    }

    #[test]
    fn support_column_notifies_adjacent_units_of_each_attack_gain() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_support_column", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 12, "card_unit_sd_kfz_10_38", Side::Left, Zone::Front),
        ]);
        m.state.battle.as_mut().unwrap().positions.insert(12, 1);
        let base_attack = m.card(12).unwrap().attack;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":11,"3":0,"4":"lO"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(12).unwrap().attack, base_attack + 2);
        assert_eq!(m.card(12).unwrap().script.as_ref().unwrap().aura_attack_givers.get(&10), Some(&1));
    }

    #[test]
    fn sd_kfz_222_adjacency_triggers_the_10_38_attack_bonus_once() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_sd_kfz222x", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_sd_kfz_10_38", Side::Left, Zone::Front),
        ]);
        let base_attack = m.card(11).unwrap().attack;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"4A"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().attack, base_attack);
        let advance = wire(&ai, &m, "ML", json!({"0":10,"1":1,"2":"4A"}));
        m.accept(&ai, &advance).unwrap();
        assert_eq!(m.card(11).unwrap().attack, base_attack + 2);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(11).unwrap().attack, base_attack + 1);
    }

    #[test]
    fn mixed_row_retreat_frees_support_slots_before_retreating_front_units() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_storm4_cyclone3", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Front),
        ];
        cards.extend((51..55).map(|id| native_card(&ai, id, "card_unit_light_infantry", Side::Right, Zone::Support)));
        let mut m = game(&ai, cards);
        m.state.players[0].max_kredits = 10;
        m.state.players[0].kredits = 10;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"Df"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Support);
        assert!((51..55).all(|id| m.card(id).unwrap().zone == Zone::Hand));
    }

    #[test]
    fn retreat_bounces_to_hand_or_discards_on_overflow_without_destruction() {
        let ai = core();
        for (starting_zone, support_fill, hand_fill, destination) in [
            (Zone::Support, 0, 0, Zone::Hand),
            (Zone::Front, 4, 0, Zone::Hand),
            (Zone::Front, 4, 9, Zone::Discard),
        ] {
            let mut cards = vec![
                native_card(&ai, 10, "card_unit_p38_lightning_raf", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_866th_rifles", Side::Right, starting_zone),
            ];
            let printed_attack = cards[1].attack;
            cards[1].attack += 2;
            for id in 60..60 + support_fill {
                cards.push(native_card(&ai, id, "card_unit_m3a3_honey_desert", Side::Right, Zone::Support));
            }
            for id in 70..70 + hand_fill {
                cards.push(native_card(&ai, id, "card_event_plan", Side::Right, Zone::Hand));
            }
            let mut game = game(&ai, cards);
            let action = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":"50","3":"0","4":"1C"}));
            game.accept(&ai, &action).unwrap();
            let target = game.card(50).unwrap();
            assert_eq!(target.zone, destination);
            if destination == Zone::Hand {
                assert_eq!(target.attack, printed_attack);
                assert!(target.script.as_ref().unwrap().card_seen);
            }
            assert!(!game.state.cards.iter().any(|card| card.definition == "card_event_blast"));
        }
    }

    #[test]
    fn batch_targeting_rejects_wrong_side_or_kind_before_charging() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_unit_52_k", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_raf_mustang", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_unit_middlesex_regiment", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_raf_mustang", Side::Right, Zone::Support),
        ]);
        for target in [11, 41, 50] {
            let action = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":target,"3":"0","4":"jY"}));
            assert!(game.accept(&ai, &action).is_err(), "target {target}");
            assert_eq!(game.state.players[0].kredits, 6);
        }
        let action = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":"51","3":"0","4":"jY"}));
        game.accept(&ai, &action).unwrap();
        assert_eq!(game.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(game.state.players[0].kredits, 3);
    }

    #[test]
    fn batch_destroy_dispatches_death_and_creates_two_native_cards() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_sudden_strike", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_866th_rifles", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_raf_mustang", Side::Right, Zone::Support),
        ]);
        let illegal = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":"51","3":"0","4":"3e"}));
        assert!(game.accept(&ai, &illegal).is_err());
        let strike = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":"50","3":"0","4":"3e"}));
        game.accept(&ai, &strike).unwrap();
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
        let cards: Vec<_> = game.state.cards.iter().filter(|c|
            c.side == Side::Right && c.zone == Zone::Hand && c.definition == "card_event_blast"
        ).collect();
        assert_eq!(cards.len(), 2);
        assert_ne!(cards[0].id, cards[1].id);
        assert_eq!(game.state.players[0].kredits, 4);
    }

    #[test]
    fn batch_frontline_draw_uses_the_count_from_each_blueprint() {
        let ai = core();
        for (name, code, expected) in [
            ("card_unit_7th_regiment", "cD", 1),
            ("card_unit_sykes_regulars", "sx", 3),
        ] {
            let mut unit = native_card(&ai, 10, name, Side::Left, Zone::Support);
            unit.moves = 1;
            let mut game = game(&ai, vec![
                unit,
                native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            ]);
            let action = wire(&ai, &game, "ML", json!({"0":"10","1":"0","2":code}));
            game.accept(&ai, &action).unwrap();
            assert_eq!(game.card(10).unwrap().zone, Zone::Front);
            assert_eq!(game.state.players[0].deck.len(), 3 - expected);
        }
    }

    #[test]
    fn henschel_fight_calculates_both_hits_and_only_boosts_ground_damage() {
        let ai = core();
        for (target, attack, defense, damage) in [
            ("card_unit_queens_own", 2, 8, 6),
            ("card_unit_raf_mustang", 2, 8, 4),
        ] {
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_unit_henschel_he_129", Side::Left, Zone::Hand),
                native_card(&ai, 50, target, Side::Right, Zone::Support),
            ]);
            let defender = game.state.cards.iter_mut().find(|card| card.id == 50).unwrap();
            defender.attack = attack;
            defender.defense = defense;
            let deployment = wire(&ai, &game, "PC", json!({"0":"10","1":"1","2":"50","3":"0","4":"vh"}));
            game.accept(&ai, &deployment).unwrap();
            assert_eq!(game.card(50).unwrap().defense, defense - damage);
            assert_eq!(game.card(10).unwrap().defense, 5 - attack);
            assert_eq!(game.card(10).unwrap().attacks, 0);
            assert_eq!(game.state.players[0].kredits, 1);
        }
    }

    #[test]
    fn meteor_spends_the_attack_and_returns_one_doubled_copy_to_the_deck() {
        for stopped in [false, true] {
            let mut ai = core();
            if stopped {
                override_effects(&mut ai, "card_unit_arado_ar_196", json!([{
                    "on":"before_defend",
                    "effects":[{"op":"move_card","target":{"kind":"source"},"zone":"deck","top":true}]
                }]), None);
            }
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_unit_meteor", Side::Left, Zone::Support),
                native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            ]);
            let meteor = game.state.cards.iter_mut().find(|card| card.id == 10).unwrap();
            meteor.attacks = 1;
            meteor.attack = 2;
            meteor.defense = 3;
            let (target, code) = if stopped { (50, "3X") } else { (41, "0N") };
            let attack = wire(&ai, &game, "AC", json!({"0":"10","1":target,"2":"yJ","3":code}));
            game.accept(&ai, &attack).unwrap();
            assert_eq!(game.state.players[0].kredits, 5);
            assert_eq!(game.card(41).unwrap().defense, if stopped { 20 } else { 18 });
            assert_eq!(game.card(10).unwrap().zone, Zone::Discard);
            let copy = game.card(5001).unwrap();
            assert_eq!((copy.definition.as_str(), copy.zone, copy.attack, copy.defense),
                       ("card_unit_meteor", Zone::Deck, 4, 6));
            assert_eq!(game.state.players[0].deck.len(), 2);
            assert_eq!(game.state.players[0].deck.iter().filter(|id| **id == 5001).count(), 1);
            assert!(game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws >= 3);
        }
    }

    #[test]
    fn single_candidate_develop_consumes_one_draw_and_waits_for_selection() {
        let mut ai = core();
        override_effects(&mut ai, "card_event_mi_5", json!([{
            "on":"deploy","effects":[{
                "op":"sample_cards","pool":["card_unit_arado_ar_196"],"count":3,
                "effects":[{"op":"create_selected","side":"friendly","zone":"hand"}]
            }]
        }]), None);
        let mut game = game(&ai, vec![native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand)]);
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
        game.accept(&ai, &play).unwrap();
        let battle = game.state.battle.as_ref().unwrap();
        assert_eq!(battle.client_random.as_ref().unwrap().draws, 1);
        assert_eq!(battle.pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap().candidates.len(), 1);
        assert!(game.card(5001).is_err());
        let choice = wire(&ai, &game, "CS", json!({"0":"10","1":"0","2":"3X"}));
        game.accept(&ai, &choice).unwrap();
        assert_eq!(game.card(5001).unwrap().zone, Zone::Hand);
        assert_eq!(game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, 1);
    }

    #[test]
    fn full_hand_develop_does_not_advance_the_random_stream() {
        let mut ai = core();
        override_effects(&mut ai, "card_event_mi_5", json!([{
            "on":"deploy","effects":[
                {"op":"create","card":"card_event_plan","side":"friendly","zone":"hand"},
                {"op":"sample_cards","pool":["card_unit_arado_ar_196"],"count":3,
                 "effects":[{"op":"create_selected","side":"friendly","zone":"hand"}]}
            ]
        }]), None);
        let mut cards = vec![native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand)];
        cards.extend((11..19).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut game = game(&ai, cards);
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
        game.accept(&ai, &play).unwrap();
        let battle = game.state.battle.as_ref().unwrap();
        assert!(battle.pending_selection.is_none());
        assert_eq!(battle.client_random.as_ref().unwrap().draws, 0);
        assert_eq!(game.card(5001).unwrap().definition, "card_event_plan");
    }

    #[test]
    fn deployment_checks_the_effective_cost_before_mutating_state() {
        let ai = core();
        let mut game = game(&ai, vec![native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand)]);
        game.state.cards.iter_mut().find(|card| card.id == 10).unwrap().script =
            Some(headless_core::CardScript { kredit_givers: BTreeMap::from([(1, 2)]), ..Default::default() });
        game.state.players[0].kredits = 4;
        let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
        let revision = game.state.revision;
        assert!(game.accept(&ai, &play).is_err());
        assert_eq!(game.state.revision, revision);
        assert_eq!(game.state.players[0].kredits, 4);
        assert_eq!(game.card(10).unwrap().zone, Zone::Hand);
        game.state.players[0].kredits = 5;
        game.accept(&ai, &play).unwrap();
        assert_eq!(game.state.players[0].kredits, 0);
        assert_eq!(game.card(10).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn headless_mi5_moves_a_card_to_the_top_and_the_enemy_draws_it() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Hand),
            native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
        ]);
        let a = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
        m.accept(&ai, &a).unwrap();
        assert_eq!(m.state.players[1].deck, [50, 51]);
        assert_eq!(m.card(50).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].kredits, 3);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let a = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &a).unwrap();
        }
        assert_eq!(m.card(50).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[1].deck, [51]);
    }

    #[test]
    fn reorganize_waits_for_confirmation_when_the_hand_is_empty() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_reorganize", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"gY"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Deck);
        let empty = wire(&ai, &m, "HT", json!({"0":10,"1":0}));
        m.accept(&ai, &empty).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert!(m.state.battle.as_ref().unwrap().pending_hand.is_none());
    }

    #[test]
    fn recorded_empty_hand_selection_requires_the_matching_prompt_once() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_observer_corps", Side::Left, Zone::Hand)]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"jA"}));
        m.accept(&ai, &play).unwrap();
        let wrong = wire(&ai, &m, "XActionHandTargetSelected", json!({"0":"1","1":"0"}));
        assert!(m.accept_recorded(&ai, &wrong, Some(&play)).is_err());
        let empty = wire(&ai, &m, "XActionHandTargetSelected", json!({"0":"10","1":"0"}));
        assert!(m.accept(&ai, &empty).is_err());
        m.accept_recorded(&ai, &empty, Some(&play)).unwrap();
        assert!(m.accept_recorded(&ai, &empty, Some(&empty)).is_err());
    }

    #[test]
    fn recorded_timeout_checks_the_sender_hq_and_keeps_live_actor_validation() {
        let ai = core();
        let mut m = game(&ai, vec![]);
        m.state.cards.iter_mut().find(|card| card.id == 1).unwrap().defense = 13;
        let mut end = wire(&ai, &m, "XActionEndOfTurn", json!({"reason":"timeout"}));
        end.player_id = Some(m.players[1]);
        assert_eq!(m.accept(&ai, &end).unwrap_err(), "action actor does not own this turn");
        assert_eq!(m.accept_recorded(&ai, &end, None).unwrap_err(), "HQ checksum diverged");
        let data = end.action_data.as_mut().unwrap();
        data.insert("56".into(), json!("13"));
        data.insert("reason".into(), json!("endTurnButton"));
        assert!(m.accept_recorded(&ai, &end, None).is_err());
        end.action_data.as_mut().unwrap().insert("reason".into(), json!("timeout"));
        m.accept_recorded(&ai, &end, None).unwrap();
        assert_eq!(m.state.active, Side::Right);
    }

    #[test]
    fn bpir_honey_follows_draw_owner_and_mosquito_converts_on_both_turn_ends() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_unit_m3a3_honey_desert", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_mosquito_bomber", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
        ]);
        let plan = &ai.core.defs["card_event_plan"].native_code;
        let play = wire(&ai, &game, "PC", json!({"0":"11","1":"0","2":"0","3":"0","4":plan}));
        game.accept(&ai, &play).unwrap();
        assert_eq!(game.card(1).unwrap().defense, 21);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let action = wire(&ai, &game, kind, json!({}));
            game.accept(&ai, &action).unwrap();
        }
        assert_eq!(game.card(1).unwrap().defense, 21);
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
        let fighter = game.card(5001).expect("opponent turn end creates fighter");
        assert_eq!((fighter.definition.as_str(), fighter.zone, fighter.side),
                   ("card_unit_mosquito_fighter", Zone::Support, Side::Right));
        let action = wire(&ai, &game, "XActionEndOfTurn", json!({}));
        game.accept(&ai, &action).unwrap();
        assert_eq!(game.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(game.card(5001).unwrap().zone, Zone::Discard);
        let bomber = game.card(6001).expect("owner turn end creates bomber");
        assert_eq!((bomber.definition.as_str(), bomber.zone, bomber.side),
                   ("card_unit_mosquito_bomber", Zone::Support, Side::Right));
    }

    #[test]
    fn bpir_dilemma_requires_a_unit_and_swaps_its_stats() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_dilemma", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_mosquito_bomber", Side::Right, Zone::Support),
        ]);
        for target in [0, 41, 50] {
            let play = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":target,"3":"0","4":"sC"}));
            assert_eq!(game.accept(&ai, &play).is_ok(), target == 50);
        }
        let target = game.card(50).unwrap();
        assert_eq!(target.attack, 2);
        assert_eq!(target.script.as_ref().unwrap().operation_base, Some(4));
    }

    #[test]
    fn bpir_raid_and_pioneer_use_the_current_turn_cost() {
        let ai = core();
        let mut game = game(&ai, vec![
            native_card(&ai, 10, "card_event_raid", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_85_pioneer_company", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_event_dilemma", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_event_dilemma", Side::Right, Zone::Deck),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Hand),
            native_card(&ai, 12, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
        ]);
        let raid = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0s"}));
        game.accept(&ai, &raid).unwrap();
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let action = wire(&ai, &game, kind, json!({}));
            game.accept(&ai, &action).unwrap();
        }
        let modifiers = |game: &Mirror, id| {
            game.card(id).unwrap().script.as_ref().unwrap().kredit_givers.clone()
        };
        for id in [51, 52] {
            assert_eq!(modifiers(&game, id).values().sum::<i32>(), 1);
        }
        let plan = &ai.core.defs["card_event_plan"].native_code;
        let play = wire(&ai, &game, "PC", json!({"0":"53","1":"0","2":"0","3":"0","4":plan}));
        game.accept(&ai, &play).unwrap();
        assert_eq!(modifiers(&game, 51).values().sum::<i32>(), 2);
        let end = wire(&ai, &game, "XActionEndOfTurn", json!({}));
        game.accept(&ai, &end).unwrap();
        assert!(modifiers(&game, 51).is_empty());
    }

    #[test]
    fn bpir_wave_counts_orders_and_belfast_checks_the_top_before_moving() {
        let ai = core();
        for prior_order in [false, true] {
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_event_wave_after_wave", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_event_production", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_m3a3_honey_desert", Side::Right, Zone::Support),
            ]);
            if prior_order {
                let order = wire(&ai, &game, "PC", json!({"0":"11","1":"0","2":"0","3":"0","4":"CK"}));
                game.accept(&ai, &order).unwrap();
            }
            let order = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"oo"}));
            game.accept(&ai, &order).unwrap();
            assert_eq!(game.card(50).unwrap().zone, if prior_order { Zone::Discard } else { Zone::Support });
        }
        for navy in [false, true] {
            let left_top = if navy { "card_event_ijn_akagi" } else { "card_unit_arado_ar_196" };
            let mut game = game(&ai, vec![
                native_card(&ai, 10, "card_event_hms_belfast", Side::Left, Zone::Hand),
                native_card(&ai, 11, left_top, Side::Left, Zone::Deck),
                native_card(&ai, 50, "card_unit_m3a3_honey_desert", Side::Right, Zone::Support),
                native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
                native_card(&ai, 52, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
            ]);
            let order = wire(&ai, &game, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"tW"}));
            game.accept(&ai, &order).unwrap();
            assert_eq!(game.state.players[0].deck, [11]);
            assert_eq!(game.card(50).unwrap().zone, Zone::Deck);
            let random = game.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
            assert_eq!(random.draws > 0, navy);
            if !navy {
                assert_eq!(game.state.players[1].deck, [50, 51, 52]);
            }
        }
    }

    #[test]
    fn headless_attack_limit_respects_fury_and_resets_next_turn() {
        let ai = core();
        for (name, code, allowed) in [
            ("card_unit_arado_ar_196", "3X", 1),
            ("card_unit_henschel_hs_123", "46", 2),
        ] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, name, Side::Left, Zone::Support),
                native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Deck),
                native_card(&ai, 11, "card_unit_arado_ar_196", Side::Left, Zone::Deck),
            ]);
            m.awaiting_start = true;
            m.first_start = true;
            let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
            m.accept(&ai, &start).unwrap();
            let attack = |m: &Mirror| wire(&ai, m, "AC", json!({"0":"10","1":"41","2":code,"3":"0N"}));
            for _ in 0..allowed {
                let a = attack(&m);
                m.accept(&ai, &a).unwrap();
            }
            let before = m.card(41).unwrap().defense;
            let a = attack(&m);
            assert!(m.accept(&ai, &a).is_err());
            assert_eq!(m.card(41).unwrap().defense, before);
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
                let a = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &a).unwrap();
            }
            let a = attack(&m);
            m.accept(&ai, &a).unwrap();
        }
    }

    #[test]
    fn breakthrough_confusion_returns_same_instance_to_its_previous_line() {
        let ai = core();
        for zone in [Zone::Support, Zone::Front] {
            let mut candidate = native_card(&ai, 50, "card_unit_25th_infantry_regiment", Side::Right, zone);
            candidate.script = Some(headless_core::CardScript { kredit_base: Some(3), ..Default::default() });
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_confusion", Side::Left, Zone::Hand),
                candidate,
            ]);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"8r"}));
            m.accept(&ai, &play).unwrap();
            let captured = m.card(50).unwrap();
            assert_eq!((captured.side, captured.zone, captured.moves), (Side::Left, zone, 1));
            assert_eq!(captured.script.as_ref().unwrap().original_owner, Some(Side::Right));
            let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
            m.accept(&ai, &end).unwrap();
            let returned = m.card(50).unwrap();
            assert_eq!((returned.side, returned.zone), (Side::Right, Zone::Support));
            assert_eq!(returned.script.as_ref().unwrap().original_owner, None);
            assert!(m.state.cards.iter().any(|card| card.definition == "card_unit_light_infantry"
                && card.zone == zone && card.side == Side::Left));
        }
    }

    #[test]
    fn breakthrough_minority_recruits_can_take_a_lone_frontline_with_full_support() {
        let ai = core();
        for another_frontliner in [false, true] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_minority_recruits", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Front),
            ];
            cards.extend((11..16).map(|id| native_card(&ai, id, "card_unit_light_infantry", Side::Left, Zone::Support)));
            if another_frontliner {
                cards.push(native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Front));
            }
            let mut m = game(&ai, cards);
            m.state.players[0].kredits = 12;
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"g6"}));
            if another_frontliner {
                assert!(m.accept(&ai, &play).is_err());
                assert_eq!(m.card(50).unwrap().side, Side::Right);
            } else {
                m.accept(&ai, &play).unwrap();
                let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
                m.accept(&ai, &end).unwrap();
                assert_eq!((m.card(50).unwrap().side, m.card(50).unwrap().zone), (Side::Left, Zone::Front));
            }
        }
    }

    #[test]
    fn breakthrough_t28_returns_either_linked_unit_to_deck_with_same_id() {
        let ai = core();
        for id in [10, 11] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_unit_t_28_pincer", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Support),
                native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 50, "card_event_costly_victory", Side::Right, Zone::Hand),
            ]);
            let pair = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"11","3":"0","4":"ge"}));
            m.accept(&ai, &pair).unwrap();
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let packet = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &packet).unwrap();
            }
            m.state.players[1].kredits = 12;
            let target = m.state.cards.iter_mut().find(|card| card.id == id).unwrap();
            target.attack += 2;
            let kill = wire(&ai, &m, "PC", json!({"0":"50","1":"0","2":id.to_string(),"3":"0","4":"gM"}));
            m.accept(&ai, &kill).unwrap();
            let returned = m.card(id).unwrap();
            assert_eq!(returned.zone, Zone::Deck);
            assert_eq!(returned.attack, ai.core.defs[&returned.definition].attack);
            assert_eq!(m.state.players[0].deck, [id, 12]);
        }
    }

    #[test]
    fn breakthrough_47th_veteran_copies_on_frontline_move_not_on_promotion() {
        let ai = core();
        for slots in [12, 13] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_unit_47th_infantry_regiment", Side::Left, Zone::Support),
            ]);
            m.state.players[0].max_kredits = slots;
            m.awaiting_start = true;
            m.first_start = true;
            let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
            m.accept(&ai, &start).unwrap();
            assert_eq!(m.state.players[0].kredits, slots);
            let originals = |m: &Mirror| m.state.cards.iter().filter(
                |card| card.definition == "card_unit_47th_infantry_regiment").count();
            assert_eq!(originals(&m), 1);
            let code = ai.core.defs["card_unit_47th_infantry_regiment"].native_code.as_ref().unwrap();
            let movement = wire(&ai, &m, "ML", json!({"0":"10","1":"0","2":code}));
            m.accept(&ai, &movement).unwrap();
            assert_eq!(originals(&m), if slots == 13 { 2 } else { 1 });
            if slots == 13 {
                let copy = m.state.cards.iter().find(|card| card.id != 10
                    && card.definition == "card_unit_47th_infantry_regiment").unwrap();
                assert_eq!((copy.zone, copy.attack, copy.defense), (Zone::Front, 8, 8));
                assert_eq!(copy.script.as_ref().unwrap().veteran_definition.as_deref(),
                    Some("card_unit_47th_infantry_regiment_vet"));
                assert_eq!(m.state.battle.as_ref().unwrap().positions[&copy.id], 1);
            }
        }
    }

    #[test]
    fn breakthrough_overcast_uses_two_client_choices_and_delivers_weather_next_own_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_overcast", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let mut rng = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"gg"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(1).unwrap().defense, 22);
        assert_eq!(m.card(41).unwrap().defense, 22);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(50).unwrap().zone, Zone::Hand);
        for player in &m.state.players { assert_eq!(player.max_kredits, 7); }
        let pick = wire(&ai, &m, "CS", json!({"0":"10","1":"0","2":"CF"}));
        m.accept(&ai, &pick).unwrap();
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap()
            .pending.prompt.as_ref().unwrap();
        assert!(prompt.is_effect);
        assert_eq!(prompt.candidates.len(), 3);
        for severity in ["lightWeather", "mediumWeather", "heavyWeather"] {
            rng.card_index(3).unwrap();
            assert!(prompt.candidates.iter().any(|candidate| match candidate {
                headless_core::selection::Candidate::Definition(id) => ai.core.defs[id].tags.as_ref().unwrap()
                    .contains(&format!("subtype.{severity}")),
                _ => false,
            }));
        }
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, rng.draws);
        let headless_core::selection::Candidate::Definition(chosen) = &prompt.candidates[1] else {
            panic!("expected weather card");
        };
        let chosen = chosen.clone();
        let code = ai.core.defs[&chosen].native_code.as_ref().unwrap();
        let pick = wire(&ai, &m, "CS", json!({"0":prompt.source.to_string(),"1":"0","2":code,"3":1}));
        m.accept(&ai, &pick).unwrap();
        let has_weather = |m: &Mirror| m.state.cards.iter().any(|card|
            card.definition == chosen && card.side == Side::Left && card.zone == Zone::Hand);
        assert!(!has_weather(&m));
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
            if m.state.active == Side::Right { assert!(!has_weather(&m)); }
        }
        assert!(has_weather(&m));
    }

    #[test]
    fn forecast_omen_does_not_take_a_slot_in_the_turn_draw() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_storm1_gale", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ];
        cards.extend((20..28).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        m.awaiting_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_some());
    }

    #[test]
    fn black_watch_taxes_orders_without_taxing_countermeasures() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_black_watch", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_event_airstrike_new", Side::Right, Zone::Hand),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"1d"}));
        m.accept(&ai, &play).unwrap();
        for (id, expected) in [(50, 3), (51, 4)] {
            assert_eq!(ai.core.action_cost(&m.state, m.card(id).unwrap(), ActionKind::Deploy, 0), expected);
        }
    }

    #[test]
    fn forecast_opens_its_second_choice_with_nine_cards_in_hand() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_overcast", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ];
        cards.extend((20..28).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"gg"}));
        m.accept(&ai, &play).unwrap();
        let hand_size = |m: &Mirror| m.state.cards.iter().filter(|c| c.side == Side::Left && c.zone == Zone::Hand).count();
        assert_eq!(hand_size(&m), 9);
        let pick = wire(&ai, &m, "CS", json!({"0":"10","1":"0","2":"CF"}));
        m.accept(&ai, &pick).unwrap();
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
        assert!(prompt.is_effect);
        assert_eq!(prompt.candidates.len(), 3);
        assert_eq!(m.card(prompt.source).unwrap().zone, Zone::Discard);
        assert_eq!(hand_size(&m), 9);
    }

    #[test]
    fn breakthrough_overcast_accepts_both_nonzero_forecast_indices_from_client_captures() {
        let ai = core();
        for (turn, seed, draws, index, weather_code, weather) in [
            (3, 453416, 0, 2, "Dg", "card_event_storm4_cyclone2"),
            (9, 2123225855, 19, 1, "Dd", "card_event_storm3_tropical_storm2"),
        ] {
            let mut m = game(&ai, vec![
                native_card(&ai, 37, "card_event_overcast", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
            ]);
            m.state.turn = turn;
            let rng = m.state.battle.as_mut().unwrap().client_random.as_mut().unwrap();
            rng.seed = seed;
            rng.draws = draws;
            let order = wire(&ai, &m, "PC", json!({"0":"37","1":"0","2":"0","3":"0","4":"gg"}));
            m.accept(&ai, &order).unwrap();
            let storm = wire(&ai, &m, "CS", json!({"0":"37","1":"2","2":"CB"}));
            m.accept(&ai, &storm).unwrap();

            let omen = (turn * 1000 + 1).to_string();
            let wrong_index = if index == 1 { 2 } else { 1 };
            let wrong = wire(&ai, &m, "CS", json!({"0":omen,"1":wrong_index,"2":weather_code,"3":1}));
            assert_eq!(m.accept(&ai, &wrong).unwrap_err(), "unavailable selection candidate");
            let pick = wire(&ai, &m, "CS", json!({"0":omen,"1":index,"2":weather_code,"3":1}));
            m.accept(&ai, &pick).unwrap();
            assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
            assert!(m.state.cards.iter().any(|card| card.definition == weather && card.zone == Zone::Discard));

            for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
                let packet = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &packet).unwrap();
            }
            assert!(m.state.cards.iter().any(|card| card.definition == weather && card.zone == Zone::Hand));
        }
    }

    #[test]
    fn automatic_forecast_selector_does_not_trigger_no_43_commando() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_overcast", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_no43_commando", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let hq_before = m.card(41).unwrap().defense;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"gg"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(41).unwrap().defense, hq_before);
        let storm = wire(&ai, &m, "CS", json!({"0":10,"1":2,"2":"CB"}));
        m.accept(&ai, &storm).unwrap();
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
        let headless_core::selection::Candidate::Definition(id) = &prompt.candidates[0] else {
            panic!("expected a forecast outcome");
        };
        let pick = wire(&ai, &m, "CS", json!({"0":prompt.source,"1":0,"2":ai.core.defs[id].native_code,"3":1}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(41).unwrap().defense, hq_before);
    }

    #[test]
    fn breakthrough_ambush_bonus_applies_to_return_fire_against_units() {
        let ai = core();
        let m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 50, "card_unit_117th_zhytomyr", Side::Right, Zone::Support),
        ]);
        let ambusher = m.card(50).unwrap();
        let combat = ai.core.combat_preview(&m.state, 10, 50).unwrap();
        assert_eq!(combat.damage_to_attacker, ambusher.attack * 2);
        let attack_hq = ai.core.combat_preview(&m.state, 50, 1).unwrap();
        assert_eq!(attack_hq.damage_to_defender, ambusher.attack);
    }

    #[test]
    fn breakthrough_pincer_repairs_both_units_and_triggers_full_repair_once() {
        let ai = core();
        let mut wounded = native_card(&ai, 11, "card_unit_60th_infantry_regiment", Side::Left, Zone::Support);
        let maximum = wounded.defense;
        wounded.defense -= 1;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_222th_guard_rifles", Side::Left, Zone::Hand),
            wounded,
        ]);
        m.state.players[0].kredits = 12;
        let deploy = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"11","3":"0","4":"fu"}));
        m.accept(&ai, &deploy).unwrap();
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(11).unwrap().defense, maximum);
        assert_eq!(m.state.cards.iter().filter(|card| card.definition == "card_unit_60th_infantry_regiment"
            && card.zone == Zone::Support).count(), 2);
    }

    #[test]
    fn breakthrough_initiative_passes_the_next_level_to_the_opponent() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_seize_the_initiative", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"fc"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].deck, [12]);
        let copy = m.state.cards.iter().find(|card| card.definition == "card_event_seize_the_initiative"
            && card.side == Side::Right && card.zone == Zone::Hand).unwrap();
        let script = copy.script.as_ref().unwrap();
        assert_eq!(script.memory["level"], 1);
        assert_eq!(script.kredit_base, Some(ai.core.defs[&copy.definition].cost + 1));
    }

    #[test]
    fn breakthrough_deck_discard_spawns_a_new_mountain_rifles() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_costly_victory", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_35th_mountain_rifles", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"gM"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        assert!(m.state.cards.iter().any(|card| card.id != 11 && card.side == Side::Left
            && card.definition == "card_unit_35th_mountain_rifles" && card.zone == Zone::Support));
    }

    #[test]
    fn breakthrough_pincer_grants_attack_to_both_units_and_expires_on_leave() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_cruiser_mk_iii", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_t_34", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_event_sneak_attack", Side::Right, Zone::Hand),
        ]);
        let base = m.card(10).unwrap().attack;
        let partner = m.card(11).unwrap().attack;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"11","3":"0","4":"gA"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(10).unwrap().attack, base + 2);
        assert_eq!(m.card(11).unwrap().attack, partner + 2);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        m.state.players[1].kredits = 12;
        let remove = wire(&ai, &m, "PC", json!({"0":"50","1":"0","2":"11","3":"0","4":"gZ"}));
        m.accept(&ai, &remove).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(10).unwrap().attack, base);
    }

    #[test]
    fn breakthrough_fog_of_war_creates_two_fresh_cards_and_advances_rng() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_fog_of_war", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        m.state.cards.iter_mut().find(|card| card.id == 50).unwrap().attack += 3;
        let mut rng = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        rng.card_index(2).unwrap();
        rng.card_index(3).unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"eF"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        let deck = &m.state.players[1].deck;
        assert_eq!(deck.len(), 3);
        assert_eq!(deck[2], 51);
        for id in &deck[..2] {
            let copy = m.card(*id).unwrap();
            assert_eq!(copy.definition, "card_unit_t_34");
            assert_eq!(copy.attack, ai.core.defs["card_unit_t_34"].attack);
        }
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, rng.draws);
    }

    #[test]
    fn breakthrough_sneak_attack_purges_only_the_matching_owner_zones() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_sneak_attack", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_t_34", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_t_34", Side::Right, Zone::Deck),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Deck),
            native_card(&ai, 54, "card_unit_t_34", Side::Right, Zone::Support),
        ]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"gZ"}));
        m.accept(&ai, &play).unwrap();
        for id in [50, 51, 52] {
            assert_eq!(m.card(id).unwrap().zone, Zone::Discard);
        }
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(54).unwrap().zone, Zone::Support);
        assert_eq!(m.state.players[1].deck, [53]);
    }

    #[test]
    fn breakthrough_airdrop_needs_the_frontline_to_be_empty_after_retreat() {
        let ai = core();
        for occupied in [false, true] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_airdrop", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Front),
            ];
            if occupied {
                cards.push(native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Front));
            }
            let mut m = game(&ai, cards);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"gp"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(50).unwrap().zone, Zone::Support);
            let spawned = m.state.cards.iter().filter(|c| c.definition == "card_unit_2nd_parachute");
            assert_eq!(spawned.filter(|c| c.side == Side::Left && c.zone == Zone::Front).count(),
                if occupied { 0 } else { 2 });
        }
    }

    #[test]
    fn training_bot_considers_resource_orders_research_and_forecast_before_passing() {
        let ai = core();
        for definition in ["card_event_in_hour_of_need", "card_event_spy_ring", "card_event_overcast"] {
            let mut m = game(&ai, vec![
                native_card(&ai, 50, definition, Side::Right, Zone::Hand),
                native_card(&ai, 51, "card_event_plan", Side::Right, Zone::Deck),
                native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            ]);
            m.state.active = Side::Right;
            let (kind, data, player) = m.plan(&ai).unwrap().unwrap();
            assert_eq!(kind, "PC", "{definition}");
            assert_eq!(data["0"], "50", "{definition}");
            assert_eq!(player, AI_PLAYER_ID);
        }
    }

    #[test]
    fn pvp_r51_hidden_hand_choices_use_creation_order_and_keep_duplicate_slots() {
        let ai = core();
        use headless_core::selection::Candidate::Definition;
        for (definition, code) in [("card_event_happy_time", "td"), ("card_event_sabotage", "2n")] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, definition, Side::Left, Zone::Hand),
                native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Hand),
                native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Hand),
                native_card(&ai, 53, "card_unit_big_red_one", Side::Right, Zone::Hand),
                native_card(&ai, 52, "card_unit_t_34", Side::Right, Zone::Hand),
                native_card(&ai, 54, "card_event_sunny1_blue_sky", Side::Right, Zone::Hand),
            ]);
            m.state.players[0].kredits = 7;
            m.state.battle.as_mut().unwrap().positions.extend([(52, 0), (53, 1), (50, 2), (51, 3), (54, 4)]);
            let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":code}));
            m.accept(&ai, &play).unwrap();
            let battle = m.state.battle.as_ref().unwrap();
            let prompt = battle.pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
            assert_eq!(prompt.candidates, [
                Definition("card_unit_t_34".into()),
                Definition("card_unit_arado_ar_196".into()),
                Definition("card_unit_t_34".into()),
            ]);
            assert_eq!(battle.client_random.as_ref().unwrap().draws, 4);
            let select = wire(&ai, &m, "CS", json!({"0":10,"1":2,"2":"card_unit_t_34"}));
            m.accept(&ai, &select).unwrap();
            assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
            assert_eq!(m.card(52).unwrap().zone, Zone::Hand);
            if definition == "card_event_happy_time" {
                let plans = m.state.cards.iter().filter(|card| card.zone == Zone::Hand && card.definition == "card_event_plan")
                    .collect::<Vec<_>>();
                assert_eq!(plans.len(), 2);
                assert!(plans.iter().all(|card| card.script.as_ref().is_some_and(|script| script.card_seen)));
            }
        }
    }

    #[test]
    fn forecast_weather_takes_last_hand_slot_before_start_turn_unit_draw() {
        let ai = core();
        let mut omen = native_card(&ai, 4001, "card_event_sunny1_blue_sky", Side::Left, Zone::Discard);
        omen.script.get_or_insert_with(Default::default).memory.insert("forecast_effect_id".into(), 4002);
        let mut cards = vec![omen,
            native_card(&ai, 4002, "card_event_sunny2_heatwave", Side::Left, Zone::Discard),
            native_card(&ai, 11, "card_unit_216th_guards", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
        ];
        cards.extend((20..27).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let m = game(&ai, cards);
        let after = ai.core.begin(&m.state, m.state.revision, true).unwrap();
        assert!(after.cards.iter().any(|card| card.zone == Zone::Hand && card.definition == "card_event_sunny2_heatwave"));
        assert_eq!(after.cards.iter().find(|card| card.id == 13).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn pvp_r50_cipher_advances_the_stream_before_forecast_weather() {
        let ai = core();
        for (definition, code, target, revealed) in [
            ("card_unit_yokosuka_e14y", "tK", 0, 2),
            ("card_event_cruiser_scouts", "zm", 60, 3),
        ] {
            let mut cards = vec![
                native_card(&ai, 10, definition, Side::Left, Zone::Hand),
                native_card(&ai, 60, "card_unit_light_infantry", Side::Right, Zone::Support),
            ];
            cards.extend((51..58).map(|id| native_card(&ai, id, "card_event_plan", Side::Right, Zone::Hand)));
            let mut m = game(&ai, cards);
            m.state.battle.as_mut().unwrap().client_random = Some(ClientRandom {
                initial_seed: 772561, seed: 772561, draws: 0,
            });
            let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":target,"3":0,"4":code}));
            m.accept(&ai, &play).unwrap();
            let rng = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
            assert_eq!(rng.draws, 7, "{definition}");
            assert_eq!(m.state.cards.iter().filter(|card| card.side == Side::Right && card.zone == Zone::Hand
                && card.script.as_ref().is_some_and(|script| script.card_seen)).count(), revealed);
            let omen_code = ai.core.defs["card_event_sunny1_blue_sky"].native_code.as_deref().unwrap();
            let pick = wire(&ai, &m, "CS", json!({"0":10,"1":0,"2":omen_code}));
            m.accept(&ai, &pick).unwrap();
            let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap()
                .pending.prompt.as_ref().unwrap();
            assert_eq!(
                prompt.candidates[0],
                headless_core::selection::Candidate::Definition("card_event_sunny2_heatwave2".into()),
                "{definition}",
            );
        }
    }

    #[test]
    fn pvp_r49_ki_10_gains_attack_after_another_friendly_japanese_attack() {
        let ai = core();
        let mut nate = native_card(&ai, 24, "card_unit_ki_27_nate", Side::Left, Zone::Support);
        let mut allied = native_card(&ai, 25, "card_unit_brewster_f2a", Side::Left, Zone::Support);
        let mut ki10 = native_card(&ai, 38, "card_unit_kawasaki_ki_10", Side::Left, Zone::Support);
        nate.attacks = 1;
        allied.attacks = 1;
        ki10.attacks = 1;
        let mut m = game(&ai, vec![nate, allied, ki10]);
        for (id, code, attack) in [(25, "Ak", 1), (24, "6V", 2), (38, "xx", 2)] {
            let hit = wire(&ai, &m, "AC", json!({"0":id,"1":41,"2":code,"3":"0N"}));
            m.accept(&ai, &hit).unwrap();
            assert_eq!(m.card(38).unwrap().attack, attack);
        }
        assert_eq!(m.card(41).unwrap().defense, 20 - m.card(25).unwrap().attack - 2 - 2);
    }

    #[test]
    fn night_raid_does_not_copy_countermeasures() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_night_raid", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_event_close_call", Side::Right, Zone::Deck),
        ]);
        let rng = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().clone();
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"0q"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(5001).unwrap().definition, "card_unit_commandos");
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, rng.draws);
    }

    #[test]
    fn pvp_r49_night_raid_only_notifies_commandos_already_registered() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_night_raid", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_commandos", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_protected_convoy", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"0q"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(5001).unwrap().definition, "card_unit_commandos");
        assert_eq!(m.card(41).unwrap().defense, 19);
        let convoy = wire(&ai, &m, "PC", json!({"0":12,"1":0,"2":0,"3":0,"4":"tT"}));
        m.accept(&ai, &convoy).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 17);
    }

    #[test]
    fn number_ten_commando_cannot_hit_unrevealed_covert_units() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_commandos", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_event_protected_convoy", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_101st_bezhitsa", Side::Right, Zone::Support),
        ]);
        let covert = m.card(51).unwrap().defense;
        let play = wire(&ai, &m, "PC", json!({"0":11,"1":0,"2":0,"3":0,"4":"tT"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().defense, covert);
        assert_eq!(m.card(41).unwrap().defense, 19);
    }

    #[test]
    fn pvp_r49_kyoto_removal_notifies_dornier_without_destroying_the_target() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_kyoto_regiment", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_dornier_do_17", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 51, "card_unit_121st_infantry_regiment", Side::Right, Zone::Front),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":2,"2":51,"3":0,"4":"tG"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].kredits, 5);
        assert!(m.state.battle.as_ref().unwrap().history.destroyed.is_empty());
        assert!(!m.state.cards.iter().any(|card| card.definition == "card_event_retribution"));
    }

    #[test]
    fn deploying_discounted_rifles_preserves_the_paid_cost_and_restores_board_cost() {
        let ai = core();
        let mut rifles = native_card(&ai, 10, "card_unit_4th_guards_rifles", Side::Left, Zone::Hand);
        rifles.script = Some(headless_core::CardScript { kredit_base: Some(2), ..Default::default() });
        let mut m = game(&ai, vec![rifles]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"qT"}));
        m.accept(&ai, &play).unwrap();
        let rifles = m.card(10).unwrap();
        assert_eq!(rifles.script.as_ref().unwrap().kredit_base, None);
        assert_eq!(rifles.script.as_ref().unwrap().played_kredit_cost, 2);
        assert_eq!(m.state.players[Side::Left.index()].kredits, 4);
    }

    #[test]
    fn retribution_doubles_texas_infantrys_current_base_attack_for_each_extra_slot() {
        let ai = core();
        let mut texas = native_card(&ai, 11, "card_unit_1st_texas_infantry", Side::Left, Zone::Support);
        texas.attack = 2;
        texas.defense = 3;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_retribution6", Side::Left, Zone::Hand), texas,
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 14, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        m.state.players[Side::Left.index()].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":41,"3":0,"4":"zZ"}));
        m.accept(&ai, &play).unwrap();
        let texas = m.card(11).unwrap();
        assert_eq!((texas.attack, texas.defense), (19, 27));
        assert_eq!(m.card(41).unwrap().defense, 17);
    }

    #[test]
    fn capitulation_does_not_trigger_dornier_draws() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_capitulation", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_121st_infantry_regiment", Side::Right, Zone::Front),
            native_card(&ai, 52, "card_unit_dornier_do_17", Side::Right, Zone::Support),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        m.state.players[Side::Left.index()].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"tg"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(53).unwrap().zone, Zone::Deck);
        assert_eq!(m.state.players[Side::Right.index()].kredits, 6);
    }

    #[test]
    fn deck_offer_does_not_open_or_shuffle_after_the_first_pick_fills_hand() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_the_rock_of_gibraltar", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_event_bloody_sickle", Side::Right, Zone::Deck),
            native_card(&ai, 52, "card_event_road_to_berlin", Side::Right, Zone::Deck),
            native_card(&ai, 53, "card_event_the_war_machine", Side::Right, Zone::Deck),
        ];
        cards.extend((11..14).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Deck)));
        cards.extend((21..29).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"DS"}));
        m.accept(&ai, &play).unwrap();
        let before = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws;
        let pick = wire(&ai, &m, "CS", json!({"0":10,"1":51}));
        m.accept(&ai, &pick).unwrap();
        let battle = m.state.battle.as_ref().unwrap();
        assert!(battle.pending_selection.is_none());
        assert_eq!(battle.client_random.as_ref().unwrap().draws, before);
    }

    #[test]
    fn pvp_r48_native_deck_choice_uses_slot_and_validates_card_code() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_the_rock_of_gibraltar", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 51, "card_event_bloody_sickle", Side::Right, Zone::Deck),
            native_card(&ai, 52, "card_event_road_to_berlin", Side::Right, Zone::Deck),
            native_card(&ai, 53, "card_event_the_war_machine", Side::Right, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"DS"}));
        m.accept(&ai, &play).unwrap();
        let candidates = &m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap()
            .pending.prompt.as_ref().unwrap().candidates;
        let slot = candidates.iter().position(|candidate|
            *candidate == headless_core::selection::Candidate::Instance(51)).unwrap();
        let wrong = wire(&ai, &m, "CS", json!({"0":10,"1":(slot + 1) % 3,"2":"7H"}));
        assert!(m.accept(&ai, &wrong).is_err());
        let native = wire(&ai, &m, "CS", json!({
            "0":10,"1":slot,"2":"7H","cardNameToSpawn":"card_event_bloody_sickle"
        }));
        m.accept(&ai, &native).unwrap();
        assert!(m.state.cards.iter().any(|card| card.definition == "card_event_bloody_sickle"
            && card.side == Side::Left && card.zone == Zone::Hand));
        let own_deck_choice = wire(&ai, &m, "CS", json!({"0":10,"1":0,"2":"card_event_plan"}));
        m.accept(&ai, &own_deck_choice).unwrap();
        assert_eq!(m.state.players[0].deck, vec![11, 12, 13]);
        assert!(m.card(5002).is_ok_and(|card| card.definition == "card_event_plan" && card.zone == Zone::Hand));
    }

    #[test]
    fn pvp_r48_air_land_sea_creates_a_fresh_card_and_loses_one_slot() {
        let ai = core();
        let mut cards = vec![native_card(&ai, 10, "card_event_air_land_sea", Side::Left, Zone::Hand)];
        cards.extend((11..14).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Deck)));
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"p6"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].max_kredits, 6);
        let (kind, data, player) = m.plan(&ai).unwrap().unwrap();
        assert_eq!(kind, "CS");
        assert_eq!(data["1"], "0");
        assert_eq!(data["2"], ai.core.defs["card_event_plan"].native_code.as_deref().unwrap());
        let mut bot = m.clone();
        bot.accept(&ai, &MatchAction {
            action_type: kind, action_data: Some(data), player_id: Some(player), ..Default::default()
        }).unwrap();
        assert_eq!(bot.card(5001).unwrap().zone, Zone::Hand);
        let pick = wire(&ai, &m, "CS", json!({"0":10,"1":1,"2":"card_event_plan"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.state.players[0].deck, vec![11, 12, 13]);
        assert_eq!(m.state.players[0].max_kredits, 5);
        assert_eq!(m.card(5001).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn pvp_r48_line_of_engagement_allocates_the_support_unit_first() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_line_of_engagement", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"o1"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(5001).unwrap().zone, Zone::Support);
        assert_eq!(m.card(5002).unwrap().zone, Zone::Front);
    }

    #[test]
    fn road_to_berlin_does_not_carry_headquarters_damage_into_the_enemy_turn() {
        let ai = core();
        let mut road = native_card(&ai, 10, "card_event_road_to_berlin", Side::Left, Zone::Discard);
        road.script = Some(headless_core::CardScript {
            memory: [("legions_hq_active".into(), 1), ("legions_hq_damage".into(), 1)].into(),
            ..Default::default()
        });
        let mut m = game(&ai, vec![
            road,
            native_card(&ai, 51, "card_event_resistance_new", Side::Right, Zone::Deck),
            native_card(&ai, 52, "card_event_resistance_new", Side::Right, Zone::Deck),
            native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        assert_eq!(m.card(1).unwrap().defense, 20);
        assert_eq!(m.card(41).unwrap().defense, 18);
    }

    #[test]
    fn pvp_r48_bot_values_persistent_hq_and_deck_effects() {
        let ai = core();
        for (definition, deck_count, expected) in [
            ("card_event_road_to_berlin", 0, "PC"),
            ("card_event_colossus", 3, "PC"),
            ("card_event_colossus", 0, "XActionEndOfTurn"),
        ] {
            let mut cards = vec![native_card(&ai, 10, definition, Side::Left, Zone::Hand)];
            cards.extend((0..deck_count).map(|i|
                native_card(&ai, 51 + i, "card_event_plan", Side::Right, Zone::Deck)));
            let m = game(&ai, cards);
            assert_eq!(m.plan(&ai).unwrap().unwrap().0, expected, "{definition}");
        }
    }

    #[test]
    fn pvp_dingo_attacks_hq_at_zero_attack_and_spends_the_attack() {
        let ai = core();
        let mut dingo = native_card(&ai, 37, "card_unit_dingo_armored_car", Side::Left, Zone::Front);
        dingo.attacks = 1;
        let mut m = game(&ai, vec![
            dingo,
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        let hit = wire(&ai, &m, "AC", json!({"0":"37","1":"41","2":"xX","3":"0N"}));
        m.accept(&ai, &hit).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 20);
        assert_eq!(m.card(1).unwrap().defense, 21);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(37).unwrap().attacks, 0);
        assert!(m.accept(&ai, &hit).is_err());
    }

    #[test]
    fn pvp_missing_targets_leave_deployments_and_other_played_triggers_valid() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_738_jager_regiment", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_rm_bersaglieri", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_buffs", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_event_protected_convoy", Side::Left, Zone::Hand),
        ]);
        for (id, code) in [(10, "oU"), (11, "wU"), (12, "sU"), (13, "tT")] {
            let play = wire(&ai, &m, "PC", json!({"0":id,"1":9,"2":0,"3":0,"4":code}));
            m.accept(&ai, &play).unwrap();
        }
        assert_eq!(m.card(10).unwrap().zone, Zone::Support);
        assert_eq!(m.card(12).unwrap().attack, 1);
        assert_eq!(m.card(12).unwrap().defense, 2);
    }

    #[test]
    fn pvp_random_air_draws_resolve_on_play_and_when_drawn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_usaaf", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_brewster_f2a", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_unit_a20_havoc", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"DN"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);

        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_strike_group", Side::Left, Zone::Deck),
            native_card(&ai, 11, "card_unit_brewster_f2a", Side::Left, Zone::Deck),
        ]);
        m.awaiting_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn pvp_aerosani_hits_enemy_ground_units_or_hq_and_their_neighbors() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_aerosani", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            native_card(&ai, 52, "card_unit_brewster_f2a", Side::Right, Zone::Support),
        ]);
        let positions = &mut m.state.battle.as_mut().unwrap().positions;
        positions.insert(51, 1);
        positions.insert(52, 2);
        for target in [1, 52] {
            let bad = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":target,"3":0,"4":"Bq"}));
            assert!(m.accept(&ai, &bad).is_err());
        }
        let mut hq_target = m.clone();
        let positions = &mut hq_target.state.battle.as_mut().unwrap().positions;
        positions.extend([(51, 0), (41, 1), (52, 2)]);
        assert!(ai.core.legal(&hq_target.state).unwrap().iter().any(|cmd|
            cmd.kind == ActionKind::Deploy && cmd.card_id == 10 && cmd.target_id == 41));
        let hit = wire(&ai, &hq_target, "PC", json!({"0":10,"1":0,"2":41,"3":0,"4":"Bq"}));
        hq_target.accept(&ai, &hit).unwrap();
        assert_eq!(hq_target.card(41).unwrap().defense, 18);
        assert_eq!(hq_target.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(hq_target.card(52).unwrap().zone, Zone::Discard);

        let hit = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":51,"3":0,"4":"Bq"}));
        m.accept(&ai, &hit).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 18);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn pvp_bot_evaluates_grand_plans_through_the_hand_choice() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 50, "card_event_grand_plans", Side::Right, Zone::Hand),
            native_card(&ai, 51, "card_unit_sb2c_helldiver", Side::Right, Zone::Hand),
            native_card(&ai, 53, "card_unit_sbd3_dauntless", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_a20_havoc", Side::Right, Zone::Deck),
        ]);
        m.state.active = Side::Right;
        m.state.players[1].kredits = 1;
        for expected in ["PC", "HT"] {
            let (kind, data, player) = m.plan(&ai).unwrap().unwrap();
            assert_eq!(kind, expected);
            assert_eq!(data["0"], "50");
            let action = MatchAction { action_type: kind, action_data: Some(data), player_id: Some(player), ..Default::default() };
            m.accept(&ai, &action).unwrap();
        }
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn blood_and_iron_crossfire_repeats_until_a_wave_kills_no_unit() {
        let ai = core();
        let mut cards = vec![native_card(&ai, 10, "card_event_crossfire", Side::Left, Zone::Hand)];
        for (id, defense) in [(51, 1), (52, 2), (53, 4)] {
            let mut card = native_card(&ai, id, "card_unit_infantry_regiment_61", Side::Right, Zone::Support);
            card.defense = defense;
            cards.push(card);
        }
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"q9"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(53).unwrap().zone, Zone::Support);
        assert_eq!(m.card(53).unwrap().defense, 1);
    }

    #[test]
    fn yak_7_draws_and_damages_its_own_hq_at_the_start_of_its_owners_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 50, "card_unit_yak_7", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Deck),
            native_card(&ai, 52, "card_unit_light_infantry", Side::Right, Zone::Deck),
        ]);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let action = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &action).unwrap();
        }
        assert_eq!(m.card(41).unwrap().defense, 19);
        assert_eq!(m.card(51).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(52).unwrap().zone, Zone::Hand);

        let action = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &action).unwrap();
        let action = wire(&ai, &m, "XActionStartOfTurn", json!({"56":"19"}));
        assert_eq!(action.action_data.as_ref().unwrap()["56"], "19");
        m.accept(&ai, &action).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 19);
    }

    #[test]
    fn dagger_strikes_pins_and_only_destroys_the_unique_strongest_unit() {
        let ai = core();
        let order = "card_event_dagger_has_struck";
        let code = ai.core.defs[order].native_code.as_deref().unwrap();
        for (other_attack, destroyed) in [(2, true), (3, false), (4, false)] {
            let mut rival = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Support);
            rival.attack = other_attack;
            let mut chosen = native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support);
            chosen.attack = 3;
            let mut m = game(&ai, vec![native_card(&ai, 10, order, Side::Left, Zone::Hand), rival, chosen]);
            let action = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":code}));
            m.accept(&ai, &action).unwrap();
            let unit = m.card(51).unwrap();
            if destroyed {
                assert_eq!(unit.zone, Zone::Discard);
            } else {
                assert_eq!(unit.zone, Zone::Support);
                assert!(unit.script.as_ref().unwrap().pinned_turns > 0);
            }
        }
    }

    #[test]
    fn blood_and_iron_dark_deeds_expires_the_drawn_card_at_next_friendly_turn_end() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_dark_deeds", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_190th_guard_rifles", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"rM"}));
        m.accept(&ai, &play).unwrap();
        assert!(m.state.cards.iter().any(|card| card.definition == "card_unit_sissi" && card.zone == Zone::Support));
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
            let turn = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &turn).unwrap();
            assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        }
        let turn = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &turn).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn blood_and_iron_iron_victory_only_replaces_cards_successfully_discarded() {
        let ai = core();
        for protected in [true, false] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_iron_victory", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_blenheim_mk_i", Side::Left, Zone::Hand),
                native_card(&ai, 12, "card_unit_humber_mk_iv", Side::Left, Zone::Hand),
            ];
            if protected {
                cards.push(native_card(&ai, 13, "card_unit_finnish_boys", Side::Left, Zone::Support));
            }
            let mut m = game(&ai, cards);
            m.state.players[0].kredits = 12;
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"qJ"}));
            m.accept(&ai, &play).unwrap();
            let expected_zone = if protected { Zone::Hand } else { Zone::Discard };
            assert_eq!(m.card(11).unwrap().zone, expected_zone);
            assert_eq!(m.card(12).unwrap().zone, expected_zone);
            let tanks = m.state.cards.iter().filter(|card| card.definition == "card_unit_t_34" && card.zone == Zone::Hand).collect::<Vec<_>>();
            assert_eq!(tanks.len(), if protected { 0 } else { 2 });
            assert!(tanks.iter().all(|card| card.script.as_ref().unwrap().operation_base == Some(1)));
        }
    }

    #[test]
    fn blood_and_iron_190th_rifles_can_operate_after_four_enemy_kills() {
        let ai = core();
        let mut rifles = native_card(&ai, 11, "card_unit_190th_guard_rifles", Side::Left, Zone::Support);
        rifles.moves = 1;
        let mut cards = vec![rifles, native_card(&ai, 10, "card_event_crossfire", Side::Left, Zone::Hand)];
        for id in 51..=54 {
            let mut defender = native_card(&ai, id, "card_unit_t_26_fl", Side::Right, Zone::Support);
            defender.defense = 1;
            cards.push(defender);
        }
        let mut m = game(&ai, cards);
        assert!(!ai.core.legal(&m.state).unwrap().iter().any(|action| action.card_id == 11));
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"q9"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().script.as_ref().unwrap().veteran_definition.as_deref(),
            Some("card_unit_190th_guard_rifles_vet"));
        assert!(ai.core.legal(&m.state).unwrap().iter().any(|action| action.card_id == 11));
    }

    #[test]
    fn blood_and_iron_finnish_messerschmitt_draws_the_enemy_instance_then_discards_it() {
        let ai = core();
        let mut fighter = native_card(&ai, 11, "card_unit_me_bf_109_fin", Side::Left, Zone::Support);
        fighter.attacks = 1;
        let mut m = game(&ai, vec![fighter, native_card(&ai, 52, "card_unit_t_26_fl", Side::Right, Zone::Deck)]);
        let hq_code = ai.core.defs["card_location_london"].native_code.as_deref().unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":"11","1":"41","2":"sj","3":hq_code}));
        m.accept(&ai, &attack).unwrap();
        assert!(m.state.players[1].deck.is_empty());
        assert_eq!(m.card(52).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(52).unwrap().side, Side::Left);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn blood_and_iron_michigan_returns_two_kredits_for_a_costly_operation() {
        let ai = core();
        let mut unit = native_card(&ai, 11, "card_unit_humber_mk_iv", Side::Left, Zone::Support);
        unit.moves = 1;
        unit.script = Some(headless_core::CardScript { operation_base: Some(3), ..Default::default() });
        let mut m = game(&ai, vec![unit, native_card(&ai, 10, "card_unit_2nd_michigan", Side::Left, Zone::Support)]);
        let movement = wire(&ai, &m, "ML", json!({"0":"11","1":"0","2":"pZ"}));
        m.accept(&ai, &movement).unwrap();
        assert_eq!(m.state.players[0].kredits, 5);
    }

    #[test]
    fn winter_war_finland_pin_and_suppression_make_units_valid_breaking_point_targets() {
        let ai = core();
        let mut suppressed = native_card(&ai, 51, "card_unit_infantry_regiment_61", Side::Right, Zone::Support);
        suppressed.script = Some(headless_core::CardScript { suppressed: true, ..Default::default() });
        let mut m = game(&ai, vec![
            suppressed, native_card(&ai, 52, "card_unit_i_stridsgruppan", Side::Right, Zone::Support),
            native_card(&ai, 10, "card_event_breaking_point", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_strike_from_the_forest", Side::Left, Zone::Hand),
        ]);
        let targets = |m: &Mirror| ai.core.legal(&m.state).unwrap().into_iter()
            .filter(|action| action.card_id == 10).map(|action| action.target_id).collect::<Vec<_>>();
        assert_eq!(targets(&m), [51]);
        let pin = wire(&ai, &m, "PC", json!({"0":"11","1":"0","2":"52","3":"0","4":"nh"}));
        m.accept(&ai, &pin).unwrap();
        assert_eq!(targets(&m), [51, 52]);
        let destroy = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"52","3":"0","4":"np"}));
        m.accept(&ai, &destroy).unwrap();
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
        assert!(m.state.cards.iter().any(|c| c.definition == "card_unit_sissi" && c.zone == Zone::Support));
    }

    #[test]
    fn winter_war_finland_frozen_assets_places_a_ready_salvaging_sissi_next_to_the_target() {
        let ai = core();
        for (row, target_position) in [(Zone::Support, 1), (Zone::Front, 0)] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_frozen_assets", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_unit_jager_battalion_2", Side::Left, row),
                native_card(&ai, 12, "card_unit_jager_battalion_2", Side::Left, row),
            ]);
            let positions = &mut m.state.battle.as_mut().unwrap().positions;
            positions.insert(11, target_position);
            positions.insert(12, target_position + 1);
            let action = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"nn"}));
            m.accept(&ai, &action).unwrap();
            let sissi = m.state.cards.iter().find(|c| c.definition == "card_unit_sissi").unwrap();
            let positions = &m.state.battle.as_ref().unwrap().positions;
            assert_eq!(sissi.zone, row);
            assert_eq!(positions[&sissi.id], positions[&11] + 1);
            assert_eq!(positions[&12], positions[&sissi.id] + 1);
            assert_eq!(sissi.moves, 1);
            assert_eq!(sissi.attacks, 1);
            assert!(sissi.script.as_ref().unwrap().abilities.iter().any(|a| a.key == "salvage"));
        }
    }

    #[test]
    fn winter_war_finland_scrap_metal_draws_and_refunds_only_for_salvaged_units() {
        let ai = core();
        for salvaged in [false, true] {
            let mut unit = native_card(&ai, 11, "card_unit_sissi", Side::Left, Zone::Hand);
            if salvaged {
                unit.script = Some(headless_core::CardScript {
                    salvaged: Some(headless_core::Salvaged { faction: "Finland".into(), original_id: 0 }),
                    ..Default::default()
                });
            }
            let mut m = game(&ai, vec![
                unit, native_card(&ai, 10, "card_event_scrap_metal", Side::Left, Zone::Hand),
                native_card(&ai, 12, "card_event_sisu", Side::Left, Zone::Hand),
                native_card(&ai, 13, "card_unit_t_26_fl", Side::Left, Zone::Deck),
            ]);
            let action = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"ni"}));
            m.accept(&ai, &action).unwrap();
            let wrong = wire(&ai, &m, "HT", json!({"0":"10","1":"12"}));
            assert!(m.accept(&ai, &wrong).is_err());
            let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
            m.accept(&ai, &pick).unwrap();
            assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
            assert_eq!(m.card(13).unwrap().zone, Zone::Hand);
            assert_eq!(m.state.players[0].kredits, if salvaged { 9 } else { 5 });
        }
    }

    #[test]
    fn winter_war_finland_through_the_ice_hits_both_sides_and_temporary_namesakes() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_through_the_ice", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_t_34eot", Side::Left, Zone::Support),
            native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Support),
            native_card(&ai, 52, "card_unit_t_26_fl", Side::Right, Zone::Support),
        ]);
        let before = [11, 51, 52].map(|id| m.card(id).unwrap().defense);
        let action = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"nk"}));
        m.accept(&ai, &action).unwrap();
        assert_eq!([11, 51, 52].map(|id| m.card(id).unwrap().defense),
            [before[0] - 2, before[1] - 2, before[2]]);
    }

    #[test]
    fn winter_war_finland_deployment_counts_covert_and_creates_sissi() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_infantry_regiment_13", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_jager_battalion_2", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_394th_infantry_regiment", Side::Right, Zone::Support),
            native_card(&ai, 52, "card_unit_t_26_fl", Side::Right, Zone::Support),
        ]);
        m.state.players[0].kredits = 10;
        let before = (m.card(10).unwrap().attack, m.card(10).unwrap().defense);
        for (id, code) in [(10, "nc"), (11, "n8")] {
            let play = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":"2","2":"0","3":"0","4":code}));
            m.accept(&ai, &play).unwrap();
        }
        assert_eq!((m.card(10).unwrap().attack, m.card(10).unwrap().defense), (before.0 + 2, before.1 + 2));
        assert!(m.state.cards.iter().any(|c| c.definition == "card_unit_sissi" && c.zone == Zone::Support));
    }

    #[test]
    fn winter_war_finland_combat_bonus_applies_against_stronger_units_in_both_directions() {
        let ai = core();
        for (name, bonus) in [("card_unit_fiat_g_50_fi", 3), ("card_unit_t_26_fl", 2)] {
            let native = native_card(&ai, 10, name, Side::Left, Zone::Front);
            let attack = native.attack;
            let mut enemy = native_card(&ai, 51, "card_unit_fiat_g_50_fi", Side::Right, Zone::Support);
            enemy.script = Some(headless_core::CardScript { suppressed: true, ..Default::default() });
            enemy.attack = attack + 1;
            let mut m = game(&ai, vec![native, enemy]);
            assert_eq!(ai.core.combat_preview(&m.state, 10, 51).unwrap().damage_to_defender, attack + bonus);
            assert_eq!(ai.core.combat_preview(&m.state, 51, 10).unwrap().damage_to_attacker, attack + bonus);
            m.state.cards.iter_mut().find(|c| c.id == 51).unwrap().attack = attack;
            assert_eq!(ai.core.combat_preview(&m.state, 10, 51).unwrap().damage_to_defender, attack);
            assert_eq!(ai.core.combat_preview(&m.state, 10, 41).unwrap().damage_to_defender, attack);
        }
    }

    #[test]
    fn winter_war_te_ke_can_move_and_attack_for_zero_kredits() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 33, "card_unit_type_97_te_ke", Side::Left, Zone::Hand)]);
        m.state.players[0].kredits = 1;
        let play = wire(&ai, &m, "PC", json!({"0":"33","1":"1","2":"0","3":"0","4":"nI"}));
        m.accept(&ai, &play).unwrap();
        let movement = wire(&ai, &m, "ML", json!({"0":"33","1":"0","2":"nI"}));
        m.accept(&ai, &movement).unwrap();
        assert_eq!(m.state.players[0].kredits, 0);
        let target = ai.core.defs["card_location_london"].native_code.as_deref().unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":"33","1":"41","2":"nI","3":target}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(33).unwrap().attack, 2);
        assert_eq!(m.card(41).unwrap().defense, 19);
    }

    #[test]
    fn winter_war_out_of_the_mist_destroys_and_salvages_a_one_health_target() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 37, "card_event_out_of_the_mist", Side::Left, Zone::Hand),
            native_card(&ai, 74, "card_unit_type_97_te_ke", Side::Right, Zone::Support),
        ]);
        let action = wire(&ai, &m, "PC", json!({"0":"37","1":"1","2":"74","3":"0","4":"nO"}));
        m.accept(&ai, &action).unwrap();
        assert_eq!(m.card(74).unwrap().zone, Zone::Discard);
        assert!(m.state.cards.iter().any(|c| c.definition == "card_unit_type_97_te_ke"
            && c.side == Side::Left && c.zone == Zone::Hand
            && c.script.as_ref().is_some_and(|script| script.salvaged.is_some())));
    }

    #[test]
    fn winter_war_scouting_party_spawns_a_movable_recon_into_the_last_slot() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 18, "card_event_scouting_party", Side::Left, Zone::Hand),
            native_card(&ai, 20, "card_unit_33rd_recon", Side::Left, Zone::Support),
            native_card(&ai, 26, "card_unit_sissiosasto_5d", Side::Left, Zone::Support),
            native_card(&ai, 27, "card_unit_i_stridsgruppan", Side::Left, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"18","1":"1","2":"0","3":"0","4":"66"}));
        m.accept(&ai, &play).unwrap();
        let recruits = m.state.cards.iter().filter(|c| c.id > 80 && c.definition == "card_unit_33rd_recon").collect::<Vec<_>>();
        assert_eq!(recruits.len(), 1);
        let recruit = recruits[0].id;
        assert_eq!(recruits[0].zone, Zone::Support);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
            let action = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &action).unwrap();
        }
        let move_up = wire(&ai, &m, "ML", json!({"0":recruit.to_string(),"1":"0","2":"6C"}));
        m.accept(&ai, &move_up).unwrap();
        assert_eq!(m.card(recruit).unwrap().zone, Zone::Front);
    }

    #[test]
    fn winter_war_cold_trap_intercepts_an_attack_on_a_unit() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_cold_trap", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut attacker = native_card(&ai, 10, "card_unit_winter_regiment", Side::Left, Zone::Front);
        attacker.attacks = 1;
        let mut m = game(&ai, vec![
            trap, attacker, native_card(&ai, 55, "card_unit_sissiosasto_5d", Side::Right, Zone::Support),
        ]);
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"55","2":"nH","3":"n6"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(55).unwrap().defense, 3);
        assert!(m.state.cards.iter().any(|c| c.definition == "card_unit_sissi"));
    }

    #[test]
    fn winter_war_sisu_reflects_order_damage_without_damaging_the_original_hq() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_sisu", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            trap, native_card(&ai, 10, "card_event_carrier_battle", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"41","3":"0","4":"p5"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(41).unwrap().defense, 20);
        assert_eq!(m.card(1).unwrap().defense, 17);
    }

    fn pick_covert_candidate(ai: &Ai, m: &mut Mirror, source: i32) -> String {
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
        assert_eq!(prompt.source, source);
        assert_eq!(prompt.candidates.len(), 3);
        let headless_core::selection::Candidate::Definition(id) = &prompt.candidates[0] else { panic!("expected a static card"); };
        let id = id.clone();
        let code = ai.core.defs[&id].native_code.as_deref().unwrap();
        let pick = wire(ai, m, "CS", json!({"0":source.to_string(),"1":"0","2":code}));
        m.accept(ai, &pick).unwrap();
        id
    }

    #[test]
    fn naval_warfare_semper_fi_converts_four_of_the_top_eight_as_one_event() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_semper_fi", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_51st_rifle_brigade", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_312th_novgorod", Side::Left, Zone::Support),
        ];
        cards.extend((20..30).map(|id| native_card(&ai, id, "card_unit_light_infantry", Side::Left, Zone::Deck)));
        let mut m = game(&ai, cards);
        let observer = m.card(11).unwrap().clone();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"sJ"}));
        m.accept(&ai, &play).unwrap();
        let deck = &m.state.players[0].deck;
        assert_eq!(&deck[8..], &[28, 29]);
        let marines: Vec<_> = deck.iter().map(|id| m.card(*id).unwrap())
            .filter(|card| card.definition == "card_unit_22nd_marines").collect();
        assert_eq!(marines.len(), 4);
        assert!(marines.iter().all(|card| card.script.as_ref().unwrap().abilities.iter()
            .any(|ability| ability.key == "tag.subtype.navy")));
        let observer_after = m.card(11).unwrap();
        assert_eq!((observer_after.attack, observer_after.defense), (observer.attack + 1, observer.defense + 2));
        assert_eq!(m.state.cards.iter().filter(|card|
            card.zone == Zone::Support && card.definition == "card_unit_6th_motor_rifles_sov").count(), 1);
    }

    #[test]
    fn naval_warfare_betasom_opens_a_complete_navy_selection_and_tags_the_top_card() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_betasom", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_uss_fitch", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_light_infantry", Side::Left, Zone::Support),
        ]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"tx"}));
        m.accept(&ai, &play).unwrap();
        let chosen = pick_covert_candidate(&ai, &mut m, 10);
        assert!(ai.core.defs[&chosen].tags.as_ref().unwrap().iter().any(|tag| tag == "subtype.navy"));
        assert!(m.card(12).unwrap().script.as_ref().unwrap().abilities.iter()
            .any(|ability| ability.key == "tag.subtype.navy"));
        let attack = m.card(13).unwrap().attack;
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"0","2":"0","3":"0","4":"u7"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(13).unwrap().attack, attack + 2);
    }

    #[test]
    fn naval_warfare_happy_time_converts_both_copies_after_the_wire_choice() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_happy_time", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_grumman_goose", Side::Right, Zone::Hand),
            native_card(&ai, 53, "card_event_sally", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"td"}));
        m.accept(&ai, &play).unwrap();
        pick_covert_candidate(&ai, &mut m, 10);
        for side in [Side::Left, Side::Right] {
            assert_eq!(m.state.cards.iter().filter(|card| card.side == side && card.zone == Zone::Hand
                && card.definition == "card_event_plan").count(), 1);
        }
    }

    #[test]
    fn remaining_convoy_attack_consumes_one_raw_stream_draw() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_convoy_attack", Side::Left, Zone::Hand)]);
        let mut expected = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        let damage = expected.range(0, 2).unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"41","3":"0","4":"oZ"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 20 - damage);
        let actual = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
        assert_eq!((actual.seed, actual.draws), (expected.seed, expected.draws));
    }

    #[test]
    fn remaining_soviet_promo_samples_all_three_candidates_even_when_spawning_one() {
        let ai = core();
        let mut cursors = Vec::new();
        for (choice, count) in [(0, 1), (1, 3)] {
            let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_soviet_promo3", Side::Left, Zone::Hand)]);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":choice.to_string(),"4":"kJ"}));
            m.accept(&ai, &play).unwrap();
            let spawned = m.state.cards.iter().filter(|card| card.side == Side::Left && card.id >= 1000 && card.zone == Zone::Support)
                .collect::<Vec<_>>();
            assert_eq!(spawned.len(), count);
            assert_eq!(m.card(1).unwrap().defense, 20 - spawned.iter().map(|card| ai.core.defs[&card.definition].defense).sum::<i32>());
            let stream = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap();
            cursors.push((stream.seed, stream.draws));
        }
        assert_eq!(cursors[0], cursors[1]);
        assert!(cursors[0].1 >= 9);
    }

    #[test]
    fn remaining_mass_deployment_uses_three_native_cost_buckets() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_mass_deployment", Side::Left, Zone::Hand)]);
        m.state.players[0].kredits = 18;
        m.state.players[0].max_kredits = 18;
        let rng = m.state.battle.as_mut().unwrap().client_random.as_mut().unwrap();
        rng.seed = 3756501583;
        rng.draws = 146;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"jv"}));
        m.accept(&ai, &play).unwrap();
        let spawned = m.state.cards.iter().filter(|card| card.side == Side::Left && card.id != 1 && card.zone == Zone::Support)
            .map(|card| &ai.core.defs[&card.definition]).collect::<Vec<_>>();
        assert_eq!(spawned.iter().map(|card| card.id.as_str()).collect::<Vec<_>>(), [
            "card_unit_m26_pershing", "card_unit_blue_and_gray", "card_unit_f4f_3_wildcat",
        ]);
        assert_eq!(spawned.iter().map(|card| card.cost).sum::<i32>(), 18);
        assert!(spawned.iter().all(|card| card.faction.as_deref() == Some("USA")));
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().seed, 4080379653);
    }

    #[test]
    fn second_chance_draws_orders_without_countermeasures() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_second_chance", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_against_the_odds", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_resourcefulness", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_second_chance", Side::Left, Zone::Deck),
        ]);
        m.state.players[0].deck = vec![11, 12, 13];
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"eH"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(13).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].deck, [11]);
    }

    #[test]
    fn remaining_ural_factories_preserves_the_sacrificed_units_row_and_faction() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_ural_factories", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front)]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"89"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        let replacement = m.state.cards.iter().find(|card| card.side == Side::Left && card.zone == Zone::Front).unwrap();
        let definition = &ai.core.defs[&replacement.definition];
        assert_eq!(definition.faction.as_deref(), Some("Soviet"));
        assert_eq!(definition.cost, 2);
    }

    #[test]
    fn remaining_promo_french_order_buffs_and_pins_the_chosen_unit() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_french_promo2", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support)]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"ku"}));
        m.accept(&ai, &play).unwrap();
        let target = m.card(51).unwrap();
        assert_eq!((target.attack, target.defense), (3, 3));
        assert!(target.script.as_ref().unwrap().pinned_turns > 0);
    }

    #[test]
    fn remaining_friendly_fire_redirects_the_attack_to_the_attackers_headquarters() {
        let ai = core();
        let mut attacker = native_card(&ai, 10, "card_unit_panzer_i_a", Side::Left, Zone::Front);
        attacker.attacks = 1;
        let mut counter = native_card(&ai, 51, "card_event_friendly_fire_fin", Side::Right, Zone::Hand);
        counter.script = Some(headless_core::CardScript { gotcha_activated: 2, ..Default::default() });
        let mut earlier_activation = native_card(&ai, 52, "card_event_friendly_fire_fin", Side::Right, Zone::Hand);
        earlier_activation.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![attacker, counter, earlier_activation]);
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41","2":"xo","3":ai.core.defs["card_location_london"].native_code}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(1).unwrap().defense, 19);
        assert_eq!(m.card(41).unwrap().defense, 20);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn oceania_storm_paid_move_updates_the_legion_and_detailed_recon() {
        let ai = core();
        let mut tank = native_card(&ai, 10, "card_unit_panzer_i_a", Side::Left, Zone::Support);
        tank.moves = 1;
        let mut m = game(&ai, vec![tank, native_card(&ai, 11, "card_unit_blue_legion", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_detailed_recon", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_event_night_attack", Side::Left, Zone::Deck)]);
        let tank_code = ai.core.defs[&m.card(10).unwrap().definition].native_code.as_deref().unwrap();
        let recon_code = ai.core.defs[&m.card(12).unwrap().definition].native_code.as_deref().unwrap();
        let tank_attack = m.card(10).unwrap().attack;
        let tank_defense = m.card(10).unwrap().defense;
        let movement = wire(&ai, &m, "ML", json!({"0":"10","1":"0","2":tank_code}));
        m.accept(&ai, &movement).unwrap();
        let paid = 6 - m.state.players[0].kredits;
        assert!(paid > 0);
        assert_eq!(m.state.battle.as_ref().unwrap().history.operation_kredits(5, Side::Left), paid);
        assert_eq!((m.card(10).unwrap().attack, m.card(10).unwrap().defense), (tank_attack + paid, tank_defense + paid));
        let play = wire(&ai, &m, "PC", json!({"0":"12","1":"0","2":"0","3":"0","4":recon_code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].kredits, 2);
        let drawn = m.card(13).unwrap();
        assert_eq!(drawn.zone, Zone::Hand);
        assert_eq!(drawn.script.as_ref().unwrap().kredit_base, Some((ai.core.defs[&drawn.definition].cost - paid).max(0)));
    }

    #[test]
    fn oceania_storm_indian_brigade_draws_only_an_instance_added_after_the_deal() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_unit_46th_indian_brigade", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 5001, "card_unit_light_infantry", Side::Left, Zone::Deck)]);
        m.state.battle.as_mut().unwrap().history.starting_decks = Some([vec![10, 11], vec![]]);
        m.state.players[0].kredits = 12;
        let attack = m.card(10).unwrap().attack;
        let code = ai.core.defs[&m.card(10).unwrap().definition].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(5001).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(10).unwrap().attack, attack + 1);
        assert!(m.card(10).unwrap().moves > 0);
    }

    #[test]
    fn oceania_storm_mountain_howitzer_uses_the_pre_attack_row() {
        let ai = core();
        let mut howitzer = native_card(&ai, 10, "card_unit_3_7_inch_mountain_howitzer", Side::Left, Zone::Support);
        howitzer.attacks = 1;
        let mut m = game(&ai, vec![howitzer,
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            native_card(&ai, 52, "card_unit_light_infantry", Side::Right, Zone::Support),
            native_card(&ai, 53, "card_unit_light_infantry", Side::Right, Zone::Support)]);
        m.state.players[0].kredits = 12;
        let positions = &mut m.state.battle.as_mut().unwrap().positions;
        positions.extend([(41, 0), (51, 1), (52, 2), (53, 3)]);
        let code = ai.core.defs[&m.card(10).unwrap().definition].native_code.as_deref().unwrap();
        let target = ai.core.defs[&m.card(52).unwrap().definition].native_code.as_deref().unwrap();
        let attack = m.card(10).unwrap().attack;
        let hq = m.card(41).unwrap().defense;
        let strike = wire(&ai, &m, "AC", json!({"0":"10","1":"52","2":code,"3":target}));
        m.accept(&ai, &strike).unwrap();
        assert_eq!(m.card(52).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(53).unwrap().zone, Zone::Support);
        assert_eq!(m.card(41).unwrap().defense, hq - attack);
    }

    #[test]
    fn oceania_storm_z_special_unit_uses_hand_position_before_play() {
        let ai = core();
        for leftmost in [false, true] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_z_special_unit", Side::Left, Zone::Hand),
                native_card(&ai, 11, "card_event_production", Side::Left, Zone::Hand),
                native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            ]);
            m.state.players[0].kredits = 12;
            let positions = &mut m.state.battle.as_mut().unwrap().positions;
            positions.insert(10, i32::from(!leftmost));
            positions.insert(11, i32::from(leftmost));
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"y7"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(1).unwrap().defense, if leftmost { 25 } else { 20 });
            assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        }
    }

    #[test]
    fn oceania_storm_form_battle_line_applies_the_selected_buff_to_each_spawn() {
        let ai = core();
        for choice in [0, 1] {
            let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_form_battle_line", Side::Left, Zone::Hand)]);
            m.state.players[0].kredits = 12;
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":choice.to_string(),"4":"yV"}));
            m.accept(&ai, &play).unwrap();
            let base = &ai.core.defs["card_unit_light_infantry"];
            let spawned: Vec<_> = m.state.cards.iter().filter(|card| card.definition == base.id && card.zone == Zone::Support).collect();
            assert_eq!(spawned.len(), 3);
            for card in spawned {
                assert_eq!((card.attack, card.defense), (base.attack + choice, base.defense + choice));
                assert_eq!(card.moves > 0, choice == 0);
            }
        }
    }

    #[test]
    fn homefront_night_attack_recreates_the_owners_unit_and_returns_it_to_hand() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_night_attack", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Front),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"wN"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        let new_unit = m.state.cards.iter().find(|card| card.side == Side::Right && card.zone == Zone::Front).unwrap();
        assert_ne!(new_unit.id, 51);
        let id = new_unit.id;
        assert!(new_unit.moves > 0);
        assert!(new_unit.script.as_ref().unwrap().granted_shock);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(id).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(id).unwrap().side, Side::Right);
    }

    #[test]
    fn homefront_african_rifles_grants_bond_and_triggers_london_irish() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_kings_african_rifles", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_london_irish_rifles", Side::Left, Zone::Support),
        ]);
        m.state.players[0].kredits = 12;
        let before = m.card(11).unwrap().clone();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":"wa"}));
        m.accept(&ai, &play).unwrap();
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
        m.accept(&ai, &pick).unwrap();
        let enhanced = m.card(11).unwrap();
        assert_eq!(enhanced.script.as_ref().unwrap().bond_override, Some(true));
        assert_eq!((enhanced.attack, enhanced.defense), (before.attack + 1, before.defense + 1));
        let code = ai.core.defs[&enhanced.definition].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"2","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 19);
    }

    #[test]
    fn homefront_kv1s_counts_each_friendly_units_own_combat_keywords() {
        let ai = core();
        let plain = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Support);
        let upgraded = native_card(&ai, 12, "card_unit_61st_kirkenes", Side::Left, Zone::Support);
        let m = game(&ai, vec![native_card(&ai, 10, "card_unit_kv_1s", Side::Left, Zone::Support), plain.clone(), upgraded.clone()]);
        assert_eq!(m.card(11).unwrap().attack, plain.attack);
        assert_eq!(m.card(12).unwrap().attack, upgraded.attack + 3);
    }

    #[test]
    fn naval_warfare_pilot_escape_uses_the_main_nations_aircraft_and_reduces_both_costs() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_pilot_escape", Side::Left, Zone::Hand)]);
        m.state.battle.as_mut().unwrap().main_factions = Some(["USA".into(), "Britain".into()]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"vk"}));
        m.accept(&ai, &play).unwrap();
        let chosen = pick_covert_candidate(&ai, &mut m, 10);
        let definition = &ai.core.defs[&chosen];
        assert_eq!(definition.faction.as_deref(), Some("USA"));
        assert!(matches!(definition.kind, Kind::Fighter | Kind::Bomber));
        let aircraft = m.state.cards.iter().find(|card| card.side == Side::Left && card.zone == Zone::Hand
            && card.definition == chosen).unwrap();
        let script = aircraft.script.as_ref().unwrap();
        assert_eq!(script.kredit_base, Some((definition.cost - 1).max(0)));
        assert_eq!(script.operation_buff, -1);
    }

    #[test]
    fn covert_bezhitsa_protects_headquarters_only_after_lublin_reveals_it() {
        let ai = core();
        let lublin = "card_unit_lublin_r_xiii";
        let mut attacker = native_card(&ai, 10, "card_unit_fiat_g50", Side::Left, Zone::Support);
        attacker.attacks = 1;
        let mut m = game(&ai, vec![
            attacker,
            native_card(&ai, 11, lublin, Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_101st_bezhitsa", Side::Right, Zone::Support),
        ]);
        m.state.battle.as_mut().unwrap().positions.insert(51, 1);
        m.state.players[0].kredits = 12;
        let legal_attack = |game: &Mirror, target| ai.core.legal(&game.state).unwrap().iter().any(|command|
            command.kind == ActionKind::Attack && command.card_id == 10 && command.target_id == target);
        assert!(legal_attack(&m, 41));
        assert!(legal_attack(&m, 51));

        let code = ai.core.defs[lublin].native_code.as_deref().unwrap();
        let reveal = wire(&ai, &m, "PC", json!({"0":"11","1":"2","2":"51","3":"0","4":code}));
        m.accept(&ai, &reveal).unwrap();
        assert!(m.card(51).unwrap().script.as_ref().unwrap().covert_revealed);
        assert!(!legal_attack(&m, 41));
        assert!(legal_attack(&m, 51));
    }

    #[test]
    fn covert_bezhitsa_start_turn_bonus_and_charge_require_reveal() {
        let ai = core();
        for revealed in [false, true] {
            let mut bezhitsa = native_card(&ai, 51, "card_unit_101st_bezhitsa", Side::Right, Zone::Support);
            if revealed {
                bezhitsa.script.get_or_insert_with(Default::default).covert_revealed = true;
            }
            let plane = native_card(&ai, 52, "card_unit_fiat_g50", Side::Right, Zone::Support);
            let mut m = game(&ai, vec![bezhitsa, plane]);
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &action).unwrap();
            }
            assert_eq!(m.card(52).unwrap().attack, if revealed { 4 } else { 2 });
            assert_eq!(m.state.players[1].kredits, if revealed { 5 } else { 7 });
        }
    }

    #[test]
    fn guards_naval_reveals_the_original_card_before_copying_it() {
        let ai = core();
        let guards = "card_unit_336th_guards_naval";
        let plane = "card_unit_ilyushin_10";
        let mut m = game(&ai, vec![
            native_card(&ai, 10, guards, Side::Left, Zone::Hand),
            native_card(&ai, 11, plane, Side::Left, Zone::Hand),
        ]);
        let code = ai.core.defs[guards].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
        m.accept(&ai, &pick).unwrap();

        let original = m.card(11).unwrap();
        assert_eq!(original.zone, Zone::Hand);
        assert!(original.script.as_ref().is_some_and(|script| script.card_seen));
        assert!(m.state.cards.iter().any(|card| card.id != 11
            && card.definition == plane && card.zone == Zone::Support));
    }

    #[test]
    fn lublin_intel_reveals_the_card_punish_discards() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_lublin_r_xiii", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_punish", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Hand),
        ]);
        let infantry = ai.core.defs["card_unit_light_infantry"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"2","2":"0","3":"0","4":infantry}));
        m.accept(&ai, &play).unwrap();
        assert!(m.card(51).unwrap().script.as_ref().unwrap().card_seen);
        let punish = ai.core.defs["card_event_punish"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"13","1":"0","2":"0","3":"0","4":punish}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn covert_aircraft_can_move_to_the_frontline_before_and_after_reveal() {
        let ai = core();
        let mut goose = native_card(&ai, 10, "card_unit_grumman_goose", Side::Left, Zone::Support);
        goose.moves = 1;
        goose.attacks = 1;
        let mut game = game(&ai, vec![goose]);
        let move_to_front = wire(&ai, &game, "ML", json!({"0":"10","1":"0","2":"pa"}));
        let mut revealed = game.clone();
        revealed.state.cards.iter_mut().find(|card| card.id == 10).unwrap()
            .script.get_or_insert_with(Default::default).covert_revealed = true;
        revealed.accept(&ai, &move_to_front).unwrap();
        let revealed_goose = revealed.card(10).unwrap();
        assert_eq!(revealed_goose.zone, Zone::Front);
        assert!(revealed_goose.script.as_ref().unwrap().covert_revealed);

        game.accept(&ai, &move_to_front).unwrap();
        let goose = game.card(10).unwrap();
        assert_eq!(goose.zone, Zone::Front);
        assert!(!goose.script.as_ref().is_some_and(|script| script.covert_revealed));
        assert_eq!(game.state.players[0].kredits, 5);
    }

    #[test]
    fn ordinary_fighters_and_bombers_can_move_to_the_frontline() {
        let ai = core();
        for (definition, code) in [
            ("card_unit_f4f_3_wildcat", "cS"),
            ("card_unit_heinkel_he_111_waw", "jJ"),
        ] {
            let mut aircraft = native_card(&ai, 10, definition, Side::Left, Zone::Support);
            aircraft.moves = 1;
            aircraft.attacks = 1;
            let mut game = game(&ai, vec![aircraft]);
            let move_to_front = wire(&ai, &game, "ML", json!({"0":"10","1":"0","2":code}));
            game.state.players[0].kredits = 1;
            assert!(game.accept(&ai, &move_to_front).is_err());
            game.state.players[0].kredits = 6;
            game.accept(&ai, &move_to_front).unwrap();
            assert_eq!(game.card(10).unwrap().zone, Zone::Front);
            assert_eq!(game.state.players[0].kredits, 4);
        }
    }

    #[test]
    fn covert_operation_uses_registration_order_for_deck_units() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_covert_operation", Side::Left, Zone::Hand),
            native_card(&ai, 20, "card_unit_92nd_naval_brigade", Side::Left, Zone::Deck),
            native_card(&ai, 11, "card_unit_38th_guards_rifles", Side::Left, Zone::Deck),
        ]);
        m.state.players[0].deck = vec![11, 20];
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"pn"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].deck, vec![11]);
        for id in [5001, 5002] {
            assert_eq!(m.card(id).unwrap().definition, "card_unit_92nd_naval_brigade");
            assert_eq!(m.card(id).unwrap().zone, Zone::Support);
        }
    }

    #[test]
    fn covert_op_baker_street_develops_an_order_only_with_a_commando() {
        let ai = core();
        for commando in [false, true] {
            let mut cards = vec![native_card(&ai, 10, "card_event_baker_street_irregulars", Side::Left, Zone::Hand)];
            if commando { cards.push(native_card(&ai, 11, "card_unit_no_9_commando", Side::Left, Zone::Support)); }
            let mut m = game(&ai, cards);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"ou"}));
            m.accept(&ai, &play).unwrap();
            let unit = pick_covert_candidate(&ai, &mut m, 10);
            assert_eq!(ai.core.defs[&unit].faction.as_deref(), Some("Britain"));
            assert_ne!(ai.core.defs[&unit].kind, Kind::Order);
            assert_eq!(m.state.battle.as_ref().unwrap().pending_selection.is_some(), commando);
            if commando {
                let order = pick_covert_candidate(&ai, &mut m, 10);
                assert_eq!(ai.core.defs[&order].kind, Kind::Order);
                assert_eq!(ai.core.defs[&order].faction.as_deref(), Some("Britain"));
                assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
            }
        }
    }

    #[test]
    fn baker_street_checks_hand_space_after_colossus_draws() {
        let ai = core();
        let mut baker = native_card(&ai, 10, "card_event_baker_street_irregulars", Side::Left, Zone::Hand);
        baker.script = Some(headless_core::CardScript {
            abilities: serde_json::from_value(json!([{"giver":12,"key":"colossus_draw","bindings":[]}])).unwrap(),
            ..Default::default()
        });
        let mut cards = vec![
            baker,
            native_card(&ai, 11, "card_unit_no_9_commando", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_colossus", Side::Left, Zone::Discard),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
        ];
        cards.extend((14..21).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"ou"}));
        m.accept(&ai, &play).unwrap();

        pick_covert_candidate(&ai, &mut m, 10);
        assert_eq!(m.card(13).unwrap().zone, Zone::Hand);
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
    }

    #[test]
    fn covert_op_doctrines_develop_the_correct_tank_classes_and_install_the_hq_buff() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_blitz_doctrine", Side::Left, Zone::Hand)]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"oP"}));
        m.accept(&ai, &play).unwrap();
        let light = pick_covert_candidate(&ai, &mut m, 10);
        assert!(ai.core.defs[&light].cost <= 3);
        let contest = m.state.cards.iter().find(|c| c.definition == "card_event_contest_doctrine").unwrap().id;
        let code = ai.core.defs["card_event_contest_doctrine"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":contest.to_string(),"1":"0","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        let heavy = pick_covert_candidate(&ai, &mut m, contest);
        assert!(ai.core.defs[&heavy].cost >= 4);
        assert!(m.card(1).unwrap().script.as_ref().unwrap().abilities.iter().any(|a| a.key == "contest_doctrine"));
    }

    #[test]
    fn covert_op_sea_embargo_develops_a_small_aircraft_and_recon_develops_a_countermeasure() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_sea_embargo", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_defiant_mk_i", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_15_aufklarungs", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"op"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().attack, 3);
        let aircraft = pick_covert_candidate(&ai, &mut m, 10);
        assert!(matches!(ai.core.defs[&aircraft].kind, Kind::Fighter | Kind::Bomber));
        assert!(ai.core.defs[&aircraft].attack <= 2);
        let play = wire(&ai, &m, "PC", json!({"0":"12","1":"2","2":"0","3":"0","4":"oX"}));
        m.accept(&ai, &play).unwrap();
        let trap = pick_covert_candidate(&ai, &mut m, 12);
        assert_eq!(ai.core.defs[&trap].faction.as_deref(), Some("Germany"));
        assert!(ai.core.defs[&trap].combat.as_ref().unwrap().countermeasure);
    }

    #[test]
    fn covert_op_prinz_eugen_converts_the_deployed_unit_on_top_of_its_owners_deck() {
        let ai = core();
        let trap = "card_event_prinz_eugen";
        let mut armed = native_card(&ai, 50, trap, Side::Right, Zone::Hand);
        armed.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            armed, native_card(&ai, 10, "card_unit_t_26_fl", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":"nb"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        let top = m.state.players[0].deck[0];
        assert_eq!(m.card(top).unwrap().definition, "card_event_production");
        assert_eq!(m.state.players[0].deck[1], 11);
    }

    #[test]
    fn prinz_eugen_converts_forecast_unit_before_the_omen_is_created() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_prinz_eugen", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            trap, native_card(&ai, 10, "card_unit_yokosuka_e14y", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"tK"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(5001).unwrap().definition, "card_event_production");
        assert_eq!(m.card(5001).unwrap().zone, Zone::Deck);
        let pick = wire(&ai, &m, "CS", json!({"0":10,"1":2,"2":"CB"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(5002).unwrap().definition, "card_event_storm1_gale");
        let selection = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap();
        assert_eq!(selection.pending.prompt.as_ref().unwrap().source, 5002);
    }

    #[test]
    fn garrison_clears_the_attack_marker_while_in_hand() {
        let ai = core();
        let mut garrison = native_card(&ai, 10, "card_unit_garrison", Side::Left, Zone::Hand);
        garrison.script.get_or_insert_with(Default::default).memory.insert("wasAttacked".into(), 1);
        let m = game(&ai, vec![garrison]);
        let after = ai.core.begin(&m.state, m.state.revision, false).unwrap();
        let card = after.cards.iter().find(|card| card.id == 10).unwrap();
        assert_eq!(card.zone, Zone::Hand);
        assert!(!card.script.as_ref().unwrap().memory.contains_key("wasAttacked"));
        assert_eq!(after.cards.iter().find(|card| card.id == 41).unwrap().defense, 20);
    }

    #[test]
    fn panzergrenadier_gains_shock_when_promoted() {
        let ai = core();
        let mut infantry = native_card(&ai, 10, "card_unit_14_panzergrenadier", Side::Left, Zone::Front);
        infantry.attacks = 1;
        let mut m = game(&ai, vec![
            infantry,
            native_card(&ai, 11, "card_unit_panzer_i_a", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
        ]);
        let tank_code = m.code(&ai, 11).unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":11, "1":1, "2":0, "3":0, "4":tank_code}));
        m.accept(&ai, &play).unwrap();
        let defense = m.card(10).unwrap().defense;
        let attack = wire(&ai, &m, "AC", json!({
            "0":10, "1":50, "2":m.code(&ai, 10).unwrap(), "3":m.code(&ai, 50).unwrap(),
        }));
        m.accept(&ai, &attack).unwrap();
        let promoted = m.card(10).unwrap();
        assert_eq!(promoted.defense, defense);
        assert!(promoted.script.as_ref().unwrap().shock_spent);
    }

    #[test]
    fn the_216th_guards_gain_printed_guard_when_they_become_veteran() {
        let ai = core();
        let mut rifle = native_card(&ai, 10, "card_unit_216th_guards", Side::Left, Zone::Support);
        rifle.script.get_or_insert_with(Default::default).memory.insert("216th_guards_turns".into(), 1);
        let m = game(&ai, vec![
            rifle,
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        let after = ai.core.begin(&m.state, m.state.revision, false).unwrap();
        let script = after.cards.iter().find(|card| card.id == 10).unwrap().script.as_ref().unwrap();
        assert_eq!(script.veteran_guard, Some(true));
    }

    #[test]
    fn lovat_scouts_updates_its_navy_tag_after_a_normal_draw() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_lovat_scouts", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_light_infantry", Side::Left, Zone::Deck),
        ]);
        let has_navy = |card: &Card| card.script.as_ref().is_some_and(|script|
            script.abilities.iter().any(|ability| ability.key == "tag.subtype.navy"));
        let scouts = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"sS"}));
        m.accept(&ai, &scouts).unwrap();
        assert!(has_navy(m.card(12).unwrap()));
        let draw = wire(&ai, &m, "PC",
            json!({"0":11,"1":0,"2":0,"3":0,"4":ai.core.defs["card_event_plan"].native_code}));
        m.accept(&ai, &draw).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert!(!has_navy(m.card(12).unwrap()));
        assert!(has_navy(m.card(13).unwrap()));
        let after = ai.core.begin(&m.state, m.state.revision, true).unwrap();
        let last = after.cards.iter().find(|card| card.id == 13).unwrap();
        assert_eq!(last.zone, Zone::Hand);
        assert!(!has_navy(last));
    }

    #[test]
    fn panther_d_does_not_apply_the_attack_bonus_twice() {
        let ai = core();
        let mut tank = native_card(&ai, 10, "card_unit_panther_d_winter", Side::Left, Zone::Support);
        tank.attacks = 1;
        let mut m = game(&ai, vec![
            tank,
            native_card(&ai, 11, "card_unit_110_panzergrenadier", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Front),
        ]);
        let attack = wire(&ai, &m, "AC", json!({
            "0":10,"1":50,"2":m.card(10).unwrap().definition,"3":m.card(50).unwrap().definition
        }));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 10);
    }

    #[test]
    fn ferocious_assault_keeps_slots_when_the_target_attack_equals_them() {
        let ai = core();
        for (attack, slots) in [(6, 6), (7, 5)] {
            let mut infantry = native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Support);
            infantry.attack = attack;
            let mut m = game(&ai, vec![
                infantry,
                native_card(&ai, 10, "card_event_ferocious_assault", Side::Left, Zone::Hand),
            ]);
            let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":50,"3":0,"4":"E7"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
            assert_eq!(m.state.players[0].max_kredits, slots);
        }
    }

    #[test]
    fn hms_formidable_stops_sampling_when_its_unit_dies() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_light_infantry", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_event_hms_formidable", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let mut expected = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        let opponent = [50, 51][expected.card_index(2).unwrap()];
        let play = wire(&ai, &m, "PC", json!({"0":11,"1":0,"2":10,"3":0,"4":"tV"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(opponent).unwrap().zone, Zone::Discard);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, expected.draws);
    }

    #[test]
    fn ace_of_spades_resolves_before_later_registered_salamander() {
        let ai = core();
        let mut ace = native_card(&ai, 14, "card_unit_ace_of_spades", Side::Left, Zone::Front);
        ace.script = Some(headless_core::CardScript {
            veteran_definition: Some("card_unit_ace_of_spades_vet".into()),
            ..Default::default()
        });
        let mut salamander = native_card(&ai, 13, "card_unit_salamander", Side::Left, Zone::Discard);
        salamander.script = Some(headless_core::CardScript {
            memory: [("world_at_war_salamander_removed".into(), 1)].into(),
            ..Default::default()
        });
        let mut m = game(&ai, vec![
            ace, salamander,
            native_card(&ai, 30, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        m.awaiting_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(14).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(5001).unwrap().definition, "card_unit_salamander");
        assert_eq!(m.card(5001).unwrap().zone, Zone::Support);
    }

    #[test]
    fn airstrike_resolves_before_a_developed_card_enters_hand() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_airstrike_new", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            trap,
            native_card(&ai, 10, "card_unit_hampshire_regiment", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"w2"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        let pick = wire(&ai, &m, "CS", json!({"0":10,"1":1,"2":"0d"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(5001).unwrap().definition, "card_event_fortification");
        assert_eq!(m.card(5001).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn scorching_sun_samples_units_in_registration_order() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_unit_panzer_i_a", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_panzer_i_a", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_sunny4_scorching_sun", Side::Left, Zone::Hand),
        ];
        cards.extend((20..23).map(|id| native_card(&ai, id, "card_unit_panzer_i_a", Side::Left, Zone::Support)));
        let mut m = game(&ai, cards);
        let battle = m.state.battle.as_mut().unwrap();
        battle.positions.insert(10, 2);
        battle.positions.insert(11, 1);
        let slot = battle.client_random.clone().unwrap().card_index(2).unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":12,"1":0,"2":0,"3":0,"4":"CI"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card([10, 11][slot]).unwrap().zone, Zone::Support);
        assert_eq!(m.card([11, 10][slot]).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn matsumoto_reacts_to_printed_and_granted_destruction_separately() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_matsumoto_regiment", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_unit_takasagi_regiment", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_event_jungle_warfare", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":12,"1":0,"2":11,"3":0,"4":"m8"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert_eq!(m.card(41).unwrap().defense, 16);
    }

    #[test]
    fn lure_does_not_count_an_order_cancelled_by_ultra() {
        let ai = core();
        let mut ultra = native_card(&ai, 50, "card_event_ultra", Side::Right, Zone::Hand);
        ultra.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut lure = native_card(&ai, 51, "card_event_lure", Side::Right, Zone::Hand);
        lure.script = Some(headless_core::CardScript { gotcha_activated: 2, ..Default::default() });
        let mut cards = vec![
            ultra, lure,
            native_card(&ai, 20, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 21, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 52, "card_event_plan", Side::Right, Zone::Deck),
        ];
        cards.extend((10..13).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        for (id, expected_zone) in [(10, Zone::Hand), (11, Zone::Hand), (12, Zone::Discard)] {
            let play = wire(&ai, &m, "PC", json!({"0":id,"1":0,"2":0,"3":0,"4":ai.core.defs["card_event_plan"].native_code}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(51).unwrap().zone, expected_zone);
        }
        assert_eq!(m.card(20).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(21).unwrap().zone, Zone::Deck);
    }

    #[test]
    fn unrevealed_covert_fighters_do_not_screen_bombers() {
        let ai = core();
        let mut bomber = native_card(&ai, 10, "card_unit_b_29_super_fortress", Side::Left, Zone::Support);
        bomber.attacks = 1;
        let hidden = native_card(&ai, 51, "card_unit_e7k", Side::Right, Zone::Support);
        let mut m = game(&ai, vec![bomber.clone(), hidden.clone()]);
        let can_attack = |m: &Mirror, id: i32| ai.core.legal(&m.state).unwrap()
            .iter().any(|command| command.kind == ActionKind::Attack && command.card_id == 10
                && command.target_id == id);
        assert!(can_attack(&m, 41));
        assert!(can_attack(&m, 51));
        m = game(&ai, vec![bomber, hidden,
            native_card(&ai, 52, "card_unit_defiant_mk_i", Side::Right, Zone::Support)]);
        assert!(!can_attack(&m, 41));
        assert!(!can_attack(&m, 51));
        assert!(can_attack(&m, 52));
    }

    #[test]
    fn saiun_blocks_an_armed_countermeasure_until_suppressed() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_careless_talk", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            trap,
            native_card(&ai, 10, "card_unit_c6n_saiun", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_unit_t_26_fl", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_suppression_fire", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_unit_t_26_fl", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 12;
        let deploy = wire(&ai, &m, "PC", json!({"0":11,"1":2,"2":0,"3":0,"4":"nb"}));
        m.accept(&ai, &deploy).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert_eq!(m.card(50).unwrap().script.as_ref().unwrap().gotcha_activated, 1);

        let suppress = wire(&ai, &m, "PC", json!({"0":12,"1":0,"2":10,"3":0,"4":"3f"}));
        m.accept(&ai, &suppress).unwrap();
        assert!(m.card(10).unwrap().suppressed());
        let deploy = wire(&ai, &m, "PC", json!({"0":13,"1":3,"2":0,"3":0,"4":"nb"}));
        m.accept(&ai, &deploy).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn covert_op_talbot_triggers_on_lethal_order_before_damage() {
        let ai = core();
        let mut trap = native_card(&ai, 50, "card_event_hms_talbot", Side::Right, Zone::Hand);
        trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_carrier_battle", Side::Left, Zone::Hand), trap,
        ]);
        m.state.cards.iter_mut().find(|card| card.id == 41).unwrap().defense = 3;
        let code = ai.core.defs["card_event_carrier_battle"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"41","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 6);
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert!(m.state.outcome.is_none());
    }

    #[test]
    fn covert_op_develops_a_copy_of_a_deck_instance_and_loses_a_slot_afterward() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_air_land_sea", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_shoge_detachment", Side::Left, Zone::Deck),
            native_card(&ai, 14, "card_unit_light_infantry", Side::Left, Zone::Deck),
        ]);
        let code = ai.core.defs["card_event_air_land_sea"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].max_kredits, 6);
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
        assert_eq!(prompt.candidates.len(), 3);
        let headless_core::selection::Candidate::Instance(id) = prompt.candidates[0] else { panic!("expected a deck instance"); };
        let pick = wire(&ai, &m, "CS", json!({"0":"10","1":id.to_string()}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(id).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(5001).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(5001).unwrap().definition, m.card(id).unwrap().definition);
        assert_eq!(m.state.players[0].max_kredits, 5);
        assert_eq!(m.state.players[0].deck, vec![11, 12, 13, 14]);
    }

    #[test]
    fn covert_op_developing_two_retributions_opens_two_consecutive_prompts() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_retribution4", Side::Left, Zone::Hand)]);
        let code = ai.core.defs["card_event_retribution4"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        for _ in 0..2 {
            let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
            assert_eq!(prompt.candidates.len(), 3);
            let headless_core::selection::Candidate::Definition(id) = &prompt.candidates[0] else { panic!("expected a Retribution"); };
            let code = ai.core.defs[id].native_code.as_deref().unwrap();
            let pick = wire(&ai, &m, "CS", json!({"0":"10","1":"0","2":code}));
            m.accept(&ai, &pick).unwrap();
        }
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
        assert_eq!(m.state.cards.iter().filter(|card| card.side == Side::Left && card.zone == Zone::Hand).count(), 2);
    }

    #[test]
    fn covert_op_yank_adds_one_bonus_develop_per_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_yank_the_army_weekly", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_retribution", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_retribution", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 12;
        let play = |m: &mut Mirror, id: i32| {
            let code = ai.core.defs[&m.card(id).unwrap().definition].native_code.as_deref().unwrap();
            let action = wire(&ai, m, "PC", json!({"0":id.to_string(),"1":"0","2":"0","3":"0","4":code}));
            m.accept(&ai, &action).unwrap();
        };
        let pick = |m: &mut Mirror, source: i32| {
            let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
            assert_eq!(prompt.source, source);
            let headless_core::selection::Candidate::Definition(id) = &prompt.candidates[0] else { panic!("expected a Retribution"); };
            let code = ai.core.defs[id].native_code.as_deref().unwrap();
            let action = wire(&ai, m, "CS", json!({"0":source.to_string(),"1":"0","2":code}));
            m.accept(&ai, &action).unwrap();
        };
        play(&mut m, 10);
        play(&mut m, 11);
        pick(&mut m, 11);
        pick(&mut m, 10);
        play(&mut m, 12);
        pick(&mut m, 12);
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
        assert_eq!(m.state.cards.iter().filter(|card| card.side == Side::Left && card.zone == Zone::Hand).count(), 3);
        let before = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws;
        assert_eq!(before, 36);
        for _ in 0..2 {
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &action).unwrap();
            }
        }
        let next = native_card(&ai, 13, "card_event_retribution", Side::Left, Zone::Hand);
        m.state.cards.push(next);
        play(&mut m, 13);
        pick(&mut m, 13);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws - before, 36);
        pick(&mut m, 10);

        for _ in 0..2 {
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &action).unwrap();
            }
        }
        m.state.cards.push(native_card(&ai, 14, "card_unit_b_26_marauder", Side::Left, Zone::Support));
        m.state.cards.push(native_card(&ai, 15, "card_event_retribution", Side::Left, Zone::Hand));
        play(&mut m, 15);
        pick(&mut m, 15);
        pick(&mut m, 10);
        pick(&mut m, 10);
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
    }

    #[test]
    fn covert_op_rifles_buff_damaged_units_after_becoming_veteran() {
        let ai = core();
        let mut rifles = native_card(&ai, 10, "card_unit_392nd_rifles", Side::Left, Zone::Front);
        rifles.attacks = 1;
        rifles.script = Some(headless_core::CardScript {
            memory: [("rifles_damage_dealt".into(), 2)].into(), ..Default::default()
        });
        let mut damaged = native_card(&ai, 11, "card_unit_394th_infantry_regiment", Side::Left, Zone::Support);
        damaged.defense -= 1;
        damaged.script = Some(headless_core::CardScript { covert_revealed: true, ..Default::default() });
        let base_attack = damaged.attack;
        let mut m = game(&ai, vec![rifles, damaged]);
        let attacker = ai.core.defs["card_unit_392nd_rifles"].native_code.as_deref().unwrap();
        let target = ai.core.defs["card_location_london"].native_code.as_deref().unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41","2":attacker,"3":target}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(10).unwrap().script.as_ref().unwrap().veteran_definition.as_deref(),
            Some("card_unit_392nd_rifles_vet"));
        assert_eq!(m.card(11).unwrap().attack, base_attack + 2);
    }

    #[test]
    fn veteran_tropic_lightning_only_offers_cards_if_the_turn_draw_leaves_room() {
        let ai = core();
        for hand_before_draw in [7, 8] {
            let mut veteran = native_card(&ai, 10, "card_unit_tropic_lightning", Side::Left, Zone::Support);
            veteran.script = Some(headless_core::CardScript {
                veteran_definition: Some("card_unit_tropic_lightning_vet".into()),
                ..Default::default()
            });
            let mut cards = vec![veteran, native_card(
                &ai, 11, "card_unit_light_infantry", Side::Left, Zone::Deck,
            )];
            cards.extend((20..20 + hand_before_draw).map(|id| native_card(
                &ai, id, "card_unit_light_infantry", Side::Left, Zone::Hand,
            )));
            let mut m = game(&ai, cards);
            m.state.active = Side::Right;
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let action = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &action).unwrap();
            }
            assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
            let pending = m.state.battle.as_ref().unwrap().pending_selection.as_ref();
            assert_eq!(pending.is_some(), hand_before_draw == 7);
        }
    }

    #[test]
    fn imperial_strength_discards_only_activated_countermeasures() {
        let ai = core();
        let mut friendly = native_card(&ai, 11, "card_event_air_defense", Side::Left, Zone::Hand);
        let mut enemy = native_card(&ai, 51, "card_event_air_defense", Side::Right, Zone::Hand);
        for card in [&mut friendly, &mut enemy] {
            card.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        }
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_imperial_strength", Side::Left, Zone::Hand),
            friendly,
            enemy,
            native_card(&ai, 52, "card_event_counter_strike", Side::Right, Zone::Hand),
        ]);
        let hq = m.card(41).unwrap().defense;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"5R"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(52).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(41).unwrap().defense, hq - 2);
    }

    #[test]
    fn storm_division_buffs_other_friendly_japanese_units() {
        let ai = core();
        let japanese = native_card(&ai, 11, "card_unit_ki_30_ann", Side::Left, Zone::Support);
        let other = native_card(&ai, 12, "card_unit_b_17_f", Side::Left, Zone::Support);
        let enemy = native_card(&ai, 51, "card_unit_ki_30_ann", Side::Right, Zone::Support);
        let (japanese_attack, other_attack, enemy_attack) = (japanese.attack, other.attack, enemy.attack);
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_storm_division", Side::Left, Zone::Hand),
            japanese,
            other,
            enemy,
        ]);
        m.state.players[0].kredits = 8;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":2,"2":0,"3":0,"4":"x9"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(10).unwrap().attack, 8);
        assert_eq!(m.card(11).unwrap().attack, japanese_attack + 2);
        assert_eq!(m.card(12).unwrap().attack, other_attack);
        assert_eq!(m.card(51).unwrap().attack, enemy_attack);
    }

    #[test]
    fn fourth_alpini_inserts_a_copy_without_triggering_a_deck_shuffle() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_unit_4th_alpini_regiment", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_sabae_regiment", Side::Left, Zone::Support),
        ];
        cards.extend((20..30).map(|id| native_card(
            &ai, id, "card_unit_light_infantry", Side::Left, Zone::Deck,
        )));
        let mut m = game(&ai, cards);
        let original = m.state.players[0].deck.clone();
        let enemy_defense = m.card(41).unwrap().defense;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"E6"}));
        m.accept(&ai, &play).unwrap();
        let deck = &m.state.players[0].deck;
        assert_eq!(deck.len(), 11);
        let copy = deck.iter().find(|id| !original.contains(id)).copied().unwrap();
        assert_eq!(m.card(copy).unwrap().definition, "card_unit_4th_alpini_regiment");
        let remaining = deck.iter().copied().filter(|id| *id != copy).collect::<Vec<_>>();
        assert_eq!(remaining, original);
        assert_eq!(m.card(41).unwrap().defense, enemy_defense);
    }

    #[test]
    fn sabae_counts_both_sides_and_spares_unrevealed_covert_targets() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_dug_in", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_sabae_regiment", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 50, "card_unit_92nd_naval_brigade", Side::Right, Zone::Support),
        ]);
        let hq = m.card(41).unwrap().defense;
        let hidden = m.card(50).unwrap().defense;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":11,"3":0,"4":"tQ"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(41).unwrap().defense, hq - 3);
        assert_eq!(m.card(50).unwrap().defense, hidden);
    }

    #[test]
    fn first_infantry_regiment_can_operate_for_free_after_its_own_deployment() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_1st_infantry_regiment_us", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 3;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"DO"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].kredits, 0);
        let advance = wire(&ai, &m, "ML", json!({"0":10,"1":0,"2":"DO"}));
        m.accept(&ai, &advance).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Front);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(ai.core.action_cost(&m.state, m.card(10).unwrap(), ActionKind::Move, 0), 3);
    }

    #[test]
    fn kyoto_regiment_can_deploy_without_an_enemy_unit() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_kyoto_regiment", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"tG"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Support);
        assert_eq!(m.card(41).unwrap().zone, Zone::Support);
    }

    #[test]
    fn retribution_countermeasure_needs_a_surviving_enemy_target() {
        let ai = core();
        for enemy_survives in [false, true] {
            let mut trap = native_card(&ai, 50, "card_event_retribution9", Side::Right, Zone::Hand);
            trap.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
            let mut cards = vec![
                trap,
                native_card(&ai, 10, "card_event_banzai_charge", Side::Left, Zone::Hand),
                native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            ];
            if enemy_survives {
                let mut enemy = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Support);
                enemy.attack = 5;
                cards.push(enemy);
            }
            let mut m = game(&ai, cards);

            let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"jj"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(50).unwrap().zone, if enemy_survives { Zone::Discard } else { Zone::Hand });
            if enemy_survives {
                assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
            }
        }
    }

    #[test]
    fn retribution_can_target_the_enemy_hq_in_the_support_line() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_retribution3", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Front),
        ]);
        let friendly_hq = m.card(1).unwrap().defense;
        let enemy_hq = m.card(41).unwrap().defense;

        let frontline = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":50,"3":0,"4":"zW"}));
        assert_eq!(m.accept(&ai, &frontline).unwrap_err(), "Illegal action");
        let headquarters = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":41,"3":0,"4":"zW"}));
        m.accept(&ai, &headquarters).unwrap();
        assert_eq!(m.card(41).unwrap().defense, enemy_hq - 4);
        assert_eq!(m.card(1).unwrap().defense, friendly_hq + 2);
    }

    #[test]
    fn covert_op_retribution_returns_a_captured_unit_to_its_original_owner() {
        let ai = core();
        let mut captured = native_card(&ai, 15, "card_unit_light_infantry", Side::Left, Zone::Support);
        captured.script = Some(headless_core::CardScript { original_owner: Some(Side::Right), ..Default::default() });
        let mut m = game(&ai, vec![
            captured,
            native_card(&ai, 10, "card_event_retribution7", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_tip_of_the_spear", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 12;
        for id in [10, 11] {
            let code = ai.core.defs[&m.card(id).unwrap().definition].native_code.as_deref().unwrap();
            let action = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":"0","2":"15","3":"0","4":code}));
            m.accept(&ai, &action).unwrap();
        }
        assert_eq!(m.card(15).unwrap().zone, Zone::Discard);
        assert!(m.state.cards.iter().any(|card| card.definition == "card_unit_light_infantry"
            && card.side == Side::Right && card.zone == Zone::Hand));
    }

    #[test]
    fn winter_war_snowstorm_sets_each_row_and_clears_the_source_at_next_start() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_snowstorm", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Support),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 52, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"o2"}));
        m.accept(&ai, &play).unwrap();
        for id in [11, 50] {
            let unit = m.card(id).unwrap();
            assert_eq!(unit.script.as_ref().unwrap().operation_givers[&10],
                4 - ai.core.defs[&unit.definition].operation_cost);
        }
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
            let tick = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &tick).unwrap();
            if m.state.active == Side::Right {
                assert!(m.card(50).unwrap().script.as_ref().unwrap().operation_givers.contains_key(&10));
            }
        }
        for id in [11, 50] {
            assert!(!m.card(id).unwrap().script.as_ref().unwrap().operation_givers.contains_key(&10));
        }
    }

    #[test]
    fn winter_war_depths_replaces_units_in_all_rows_without_destruction() {
        let ai = core();
        let victim = "card_unit_61st_infantry_regiment";
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_depths_of_winter", Side::Left, Zone::Hand),
            native_card(&ai, 11, victim, Side::Left, Zone::Support),
            native_card(&ai, 50, victim, Side::Right, Zone::Front),
            native_card(&ai, 51, victim, Side::Right, Zone::Support),
            native_card(&ai, 52, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"o5"}));
        m.accept(&ai, &play).unwrap();
        for id in [11, 50, 51] { assert_eq!(m.card(id).unwrap().zone, Zone::Discard); }
        let replacements = m.state.cards.iter().filter(|card| card.definition == "card_unit_light_infantry")
            .map(|card| (card.side, card.zone)).collect::<Vec<_>>();
        assert_eq!(replacements, [(Side::Left, Zone::Support), (Side::Right, Zone::Front), (Side::Right, Zone::Support)]);
        assert_eq!(m.card(52).unwrap().zone, Zone::Deck);
        assert!(m.state.battle.as_ref().unwrap().history.destroyed.is_empty());
    }

    #[test]
    fn winter_war_mountain_offense_creates_three_live_alpine_units() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_mountain_offense", Side::Left, Zone::Hand)]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"nA"}));
        m.accept(&ai, &play).unwrap();
        let costs = m.state.cards.iter().filter(|card| card.id >= 5001 && card.zone == Zone::Support)
            .map(|card| {
                let def = &ai.core.defs[&card.definition];
                assert!(def.combat.as_ref().unwrap().alpine);
                def.cost
            }).collect::<Vec<_>>();
        assert_eq!(costs, [1, 2, 3]);
    }

    #[test]
    fn winter_war_ingenuity_opens_a_develop_selection_from_the_complete_pool() {
        let ai = core();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_ingenuity", Side::Left, Zone::Hand)]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"n1"}));
        m.accept(&ai, &play).unwrap();
        let prompt = m.state.battle.as_ref().unwrap().pending_selection.as_ref().unwrap().pending.prompt.as_ref().unwrap();
        assert_eq!(prompt.candidates.len(), 3);
        assert!(!prompt.is_effect);
        let headless_core::selection::Candidate::Definition(id) = &prompt.candidates[0] else { panic!("expected a static bomber"); };
        let id = id.clone();
        let code = ai.core.defs[&id].native_code.as_deref().unwrap();
        let select = wire(&ai, &m, "CS", json!({"0":"10","1":"0","2":code}));
        m.accept(&ai, &select).unwrap();
        assert!(m.state.cards.iter().any(|card| card.definition == id && card.zone == Zone::Hand));
    }

    #[test]
    fn winter_war_engineers_gain_a_slot_from_a_live_operation_cost() {
        let ai = core();
        let mut expensive = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Hand);
        expensive.script = Some(headless_core::CardScript { operation_base: Some(3), ..Default::default() });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_13th_engineers_battalion", Side::Left, Zone::Support), expensive,
        ]);
        let code = ai.core.defs["card_unit_light_infantry"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"2","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].max_kredits, 7);
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
    }

    #[test]
    fn winter_war_t_34_counts_itself_and_can_operate_as_soon_as_it_deploys() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_t_34_85_1944", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Support),
        ]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"2","2":"0","3":"0","4":"nV"}));
        m.accept(&ai, &play).unwrap();
        let tank = m.card(10).unwrap();
        assert_eq!((tank.moves, tank.attacks), (1, 1));
        assert!(tank.script.as_ref().unwrap().aura_guard);
    }

    #[test]
    fn kokura_destruction_passes_to_successive_units_from_the_original_giver() {
        let mut ai = core();
        let sword = "card_unit_matsumoto_regiment";
        let candidate = "card_unit_66th_independent";
        let order = "card_event_cross_of_lorraine";
        override_effects(&mut ai, sword, json!([{"on":"death", "effects":[
            {"op":"pass_destruction", "pool":[candidate]}
        ]}]), None);
        override_effects(&mut ai, order, json!([{"on":"deploy", "effects":[
            {"op":"damage", "target":{"kind":"chosen"}, "amount":100}
        ]}]), None);
        let mut m = game(&ai, vec![
            native_card(&ai, 10, order, Side::Left, Zone::Hand),
            native_card(&ai, 11, order, Side::Left, Zone::Hand),
            native_card(&ai, 50, sword, Side::Right, Zone::Support),
        ]);
        m.state.players[0].kredits = 30;
        for (order_id, victim) in [(10, 50), (11, 5001)] {
            let play = wire(&ai, &m, "PC", json!({"0":order_id.to_string(),"1":"0","2":victim.to_string(),"3":"0","4":"hX"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(victim).unwrap().zone, Zone::Discard);
            let recipient = m.state.cards.iter().find(|card| card.definition == candidate && card.zone == Zone::Support).unwrap();
            let abilities = &recipient.script.as_ref().unwrap().abilities;
            assert_eq!((recipient.side, abilities[0].giver, abilities[0].key.as_str()), (Side::Right, 50, "destruction"));
            assert_eq!(abilities.len(), 1);
        }
    }

    #[test]
    fn kokura_destruction_skips_rng_on_own_turn_or_when_support_is_full() {
        let mut ai = core();
        let sword = "card_unit_matsumoto_regiment";
        let candidate = "card_unit_66th_independent";
        let order = "card_event_cross_of_lorraine";
        override_effects(&mut ai, sword, json!([{"on":"death", "effects":[
            {"op":"pass_destruction", "pool":[candidate]}
        ]}]), None);
        override_effects(&mut ai, order, json!([{"on":"deploy", "effects":[
            {"op":"destroy", "target":{"kind":"id", "value":50}}
        ]}]), None);
        for sword_side in [Side::Left, Side::Right] {
            let mut cards = vec![
                native_card(&ai, 10, order, Side::Left, Zone::Hand),
                native_card(&ai, 50, sword, sword_side, Zone::Front),
            ];
            if sword_side == Side::Right {
                cards.extend((51..55).map(|id| native_card(&ai, id, "card_unit_light_infantry", sword_side, Zone::Support)));
            }
            let mut m = game(&ai, cards);
            m.state.players[0].kredits = 12;
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"41","3":"0","4":"hX"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
            assert!(m.state.cards.iter().all(|card| card.definition != candidate));
            assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, 0);
        }
    }

    #[test]
    fn kokura_destruction_is_lost_when_the_recipient_is_reset_or_suppressed() {
        let sword = "card_unit_matsumoto_regiment";
        let candidate = "card_unit_66th_independent";
        let strike = "card_event_cross_of_lorraine";
        let removal = "card_event_raid";
        let mut ai = core();
        override_effects(&mut ai, sword, json!([{"on":"death", "effects":[
            {"op":"pass_destruction", "pool":[candidate]}
        ]}]), None);
        override_effects(&mut ai, strike, json!([{"on":"deploy", "effects":[
            {"op":"damage", "target":{"kind":"chosen"}, "amount":100}
        ]}]), None);
        for operation in ["reset", "suppress"] {
            override_effects(&mut ai, removal, json!([{"on":"deploy", "effects":[
                {"op":operation, "target":{"kind":"id", "value":5001}}
            ]}]), None);
            let mut m = game(&ai, vec![
                native_card(&ai, 10, strike, Side::Left, Zone::Hand),
                native_card(&ai, 11, removal, Side::Left, Zone::Hand),
                native_card(&ai, 12, strike, Side::Left, Zone::Hand),
                native_card(&ai, 50, sword, Side::Right, Zone::Support),
            ]);
            m.state.players[0].kredits = 30;
            for (id, victim, code) in [(10, 50, "hX"), (11, 0, "0s"), (12, 5001, "hX")] {
                let play = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":"0","2":victim.to_string(),"3":"0","4":code}));
                m.accept(&ai, &play).unwrap();
                if id == 11 { assert!(m.card(5001).unwrap().script.as_ref().unwrap().abilities.is_empty()); }
            }
            assert!(m.state.cards.iter().all(|card| card.definition != candidate || card.zone == Zone::Discard));
        }
    }

    #[test]
    fn brothers_in_arms_fortunes_borrows_enemy_destruction_and_removes_it() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_fortunes_of_war", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_61st_infantry_regiment", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Front),
            native_card(&ai, 52, "card_event_plan", Side::Right, Zone::Deck),
        ]);
        let illegal = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"mE"}));
        assert!(m.accept(&ai, &illegal).is_err());
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"mE"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(52).unwrap().zone, Zone::Deck);
        let unit = m.card(50).unwrap();
        assert_eq!((unit.side, unit.zone), (Side::Right, Zone::Support));
        assert!(unit.script.as_ref().unwrap().destruction_removed);
    }

    #[test]
    fn brothers_in_arms_astrakhan_gets_the_pincer_bonus_and_the_tupolev_tax() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_tupolev_sb_2", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_91st_astrakhan", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_event_cross_of_lorraine", Side::Right, Zone::Hand),
        ]);
        let before = (m.card(11).unwrap().attack, m.card(11).unwrap().defense);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"2","2":"11","3":"0","4":"mu"}));
        m.accept(&ai, &play).unwrap();
        let partner = m.card(11).unwrap();
        assert_eq!((partner.attack, partner.defense), (before.0 + 1, before.1 + 2));
        m.state.active = Side::Right;
        let action = Command { second_target_id: 0, side: Side::Right, kind: ActionKind::Deploy, card_id: 50, target_id: 11 };
        let printed = ai.core.defs["card_event_cross_of_lorraine"].cost;
        m.state.players[1].kredits = printed + 1;
        assert!(!ai.core.legal(&m.state).unwrap().contains(&action));
        m.state.players[1].kredits += 1;
        assert!(ai.core.legal(&m.state).unwrap().contains(&action));
        let tupolev = m.state.cards.iter_mut().find(|card| card.id == 10).unwrap();
        tupolev.script.get_or_insert_with(Default::default).suppressed = true;
        m.state.players[1].kredits = printed;
        assert!(ai.core.legal(&m.state).unwrap().contains(&action));
    }

    #[test]
    fn brothers_in_arms_scottish_passes_damage_to_partner_once() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_kings_own_scottish", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_61st_infantry_regiment", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_event_cross_of_lorraine", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"2","2":"11","3":"0","4":"lz"}));
        m.accept(&ai, &play).unwrap();
        let (scottish, partner) = (m.card(10).unwrap().defense, m.card(11).unwrap().defense);
        m.state.active = Side::Right;
        m.state.players[1].kredits = 12;
        let attack = wire(&ai, &m, "PC", json!({"0":"50","1":"0","2":"10","3":"0","4":"hX"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(10).unwrap().defense, scottish);
        assert_eq!(m.card(11).unwrap().defense, partner - 3);
    }

    #[test]
    fn brothers_in_arms_gambit_uses_live_cost_and_does_not_charge_either_unit() {
        let ai = core();
        let mut preferred = native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Hand);
        preferred.script = Some(headless_core::CardScript { kredit_base: Some(12), ..Default::default() });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_gambit", Side::Left, Zone::Hand), preferred,
            native_card(&ai, 12, "card_unit_61st_infantry_regiment", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_61st_infantry_regiment", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"mq"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(50).unwrap().zone, Zone::Support);
        assert_eq!((m.state.players[0].kredits, m.state.players[1].kredits), (1, 6));
    }

    #[test]
    fn brothers_in_arms_swaps_units_between_rows_without_losing_their_slots() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_39_panzergrenadier", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
        ]);
        let printed = m.card(10).unwrap().attack;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"11","3":"0","4":"lW"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!((m.card(10).unwrap().zone, m.card(11).unwrap().zone), (Zone::Front, Zone::Support));
        assert_eq!(m.card(10).unwrap().attack, printed + 2);
        let positions = &m.state.battle.as_ref().unwrap().positions;
        assert_eq!((positions[&10], positions[&11]), (0, 1));
    }

    #[test]
    fn brothers_in_arms_night_bombing_checks_health_and_respects_frontline_ownership() {
        let ai = core();
        let observer = "card_unit_61st_infantry_regiment";
        let mut damaged = native_card(&ai, 51, observer, Side::Right, Zone::Support);
        damaged.defense -= 1;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_night_bombing", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Front),
            native_card(&ai, 50, "card_unit_light_infantry", Side::Right, Zone::Support),
            damaged,
            native_card(&ai, 52, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let positions = &mut m.state.battle.as_mut().unwrap().positions;
        for (position, id) in [41, 50, 51, 52].into_iter().enumerate() {
            positions.insert(id, position as i32);
        }
        let play = |target| wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":target,"3":"0","4":"mC"}));
        let invalid = play("51");
        let valid = play("50");
        assert!(m.accept(&ai, &invalid).is_err());
        m.accept(&ai, &valid).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(11).unwrap().zone, Zone::Front);
        assert_eq!(m.card(51).unwrap().zone, Zone::Support);
        assert_eq!(m.card(52).unwrap().zone, Zone::Support);
        assert!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws > 0);
    }

    #[test]
    fn brothers_in_arms_armored_infantry_reduces_preview_and_combat_damage_once() {
        let ai = core();
        let id = "card_unit_48th_armored_infantry";
        let mut attacker = native_card(&ai, 10, "card_unit_light_infantry", Side::Left, Zone::Front);
        attacker.attack = 5;
        attacker.attacks = 1;
        let mut defender = native_card(&ai, 50, id, Side::Right, Zone::Support);
        defender.script = Some(headless_core::CardScript { revealed: true, ..Default::default() });
        let mut m = game(&ai, vec![attacker,
            defender,
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let positions = &mut m.state.battle.as_mut().unwrap().positions;
        positions.insert(50, 1);
        positions.insert(51, 2);
        let before = m.card(50).unwrap().defense;
        assert_eq!(ai.core.combat_preview(&m.state, 10, 50).unwrap().damage_to_defender, 3);
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"50",
            "2":ai.core.defs["card_unit_light_infantry"].native_code,"3":ai.core.defs[id].native_code}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(50).unwrap().defense, before - 3);
    }

    #[test]
    fn brothers_in_arms_ironman_keeps_frontline_time_until_revealed() {
        let ai = core();
        let mut unit = native_card(&ai, 10, "card_unit_133rd_ironman", Side::Left, Zone::Support);
        unit.moves = 1;
        let mut m = game(&ai, vec![unit]);
        let advance = wire(&ai, &m, "ML", json!({"0":"10","1":"0","2":"pI"}));
        m.accept(&ai, &advance).unwrap();
        let unit = m.card(10).unwrap();
        assert_eq!(unit.zone, Zone::Front);
        assert!(!unit.script.as_ref().unwrap().covert_revealed);
        let attack_value = unit.attack;
        m.state.turn += 2;
        m.state.cards.iter_mut().find(|card| card.id == 10).unwrap().attacks = 1;
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41","2":"pI","3":"0N"}));
        m.accept(&ai, &attack).unwrap();
        assert!(m.card(10).unwrap().script.as_ref().unwrap().covert_revealed);
        assert_eq!(m.card(41).unwrap().defense, 20 - 3 - attack_value);
    }

    #[test]
    fn redeployment_runs_cipher_before_shuffling_and_can_play_the_new_raid() {
        let ai = core();
        // The deck order and RNG seed from the r28 failure immediately before REDEPLOYMENT.
        let deck = [31, 5, 35, 8, 4, 16, 27, 32, 13, 17, 3, 12, 24, 6, 33, 23, 39, 9, 15, 11, 28, 2, 21, 14, 19, 10];
        let mut cards = vec![native_card(&ai, 26, "card_event_redeployment", Side::Left, Zone::Hand)];
        cards.extend(deck.into_iter().map(|id| native_card(&ai, id,
            if id == 21 { "card_event_raid" } else { "card_event_plan" }, Side::Left, Zone::Deck)));
        cards.extend([30, 38, 40].map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        cards.extend((50..59).map(|id| native_card(&ai, id, "card_event_plan", Side::Right, Zone::Hand)));
        let mut m = game(&ai, cards);
        m.state.battle.as_mut().unwrap().client_random = Some(ClientRandom {
            initial_seed: 297193, seed: 297193, draws: 0,
        });
        let redeploy = wire(&ai, &m, "PC", json!({"0":"26","1":"3","2":"0","3":"0","4":"ih"}));
        m.accept(&ai, &redeploy).unwrap();
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, 38);
        assert_eq!(m.state.cards.iter().filter(|card| card.side == Side::Right && card.zone == Zone::Hand
            && card.script.as_ref().is_some_and(|script| script.card_seen)).count(), 2);
        assert_eq!(m.card(21).unwrap().zone, Zone::Hand);
        assert_eq!(&m.state.players[0].deck[..2], &[12, 23]);
        let raid = wire(&ai, &m, "PC", json!({"0":"21","1":"0","2":"0","3":"0","4":"0s"}));
        m.accept(&ai, &raid).unwrap();
        assert_eq!(m.card(21).unwrap().zone, Zone::Discard);
    }

    #[test]
    fn brothers_in_arms_desert_raid_limits_damage_to_units_but_not_hq() {
        let ai = core();
        let attacker = "card_unit_light_infantry";
        let defender = "card_unit_272nd_guards";
        let attacker_code = ai.core.defs[attacker].native_code.as_deref().unwrap();
        let defender_code = ai.core.defs[defender].native_code.as_deref().unwrap();
        for (target, code, damage) in [(41, "0N", 4), (50, defender_code, 1)] {
            let mut unit = native_card(&ai, 11, attacker, Side::Left, Zone::Front);
            unit.attack = 4;
            unit.attacks = 1;
            let mut cards = vec![native_card(&ai, 10, "card_event_desert_raid", Side::Left, Zone::Hand), unit];
            if target == 50 {
                cards.push(native_card(&ai, target, defender, Side::Right, Zone::Support));
            }
            let mut m = game(&ai, cards);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"lv"}));
            m.accept(&ai, &play).unwrap();
            let before = m.card(target).unwrap().defense;
            let attack = wire(&ai, &m, "AC", json!({"0":"11","1":target.to_string(),"2":attacker_code,"3":code}));
            m.accept(&ai, &attack).unwrap();
            assert_eq!(m.card(target).unwrap().defense, before - damage);
        }
    }

    #[test]
    fn brothers_in_arms_hms_hermes_fills_only_open_support_slots() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_hms_hermes", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_light_infantry", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_light_infantry", Side::Left, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"lt"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.cards.iter().filter(|card| card.definition == "card_unit_swordfish"
            && card.side == Side::Left && card.zone == Zone::Support).count(), 2);
        assert_eq!(m.state.players[0].kredits, 0);
    }

    #[test]
    fn brothers_in_arms_field_hospital_draws_and_notifies_seabees_only_after_actual_repair() {
        let ai = core();
        let hospital = "card_event_field_hospital";
        let code = ai.core.defs[hospital].native_code.as_deref().unwrap();
        for blocked in [false, true] {
            let mut unit = native_card(&ai, 11, "card_unit_272nd_guards", Side::Left, Zone::Support);
            let (attack, max_defense) = (unit.attack, unit.defense);
            unit.defense = 1;
            let mut cards = vec![
                native_card(&ai, 10, hospital, Side::Left, Zone::Hand), unit,
                native_card(&ai, 12, "card_unit_seabees", Side::Left, Zone::Support),
                native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
            ];
            if blocked {
                cards.push(native_card(&ai, 50, "card_unit_okayama_regiment", Side::Right, Zone::Support));
            }
            let mut m = game(&ai, cards);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":code}));
            m.accept(&ai, &play).unwrap();
            let repaired = m.card(11).unwrap();
            assert_eq!(repaired.defense, if blocked { 1 } else { max_defense });
            assert_eq!(repaired.attack, if blocked { attack } else { attack + 1 });
            assert_eq!(m.card(13).unwrap().zone, if blocked { Zone::Deck } else { Zone::Hand });
        }
    }

    #[test]
    fn world_at_war_eagle_day_uses_the_same_aircraft_and_returns_it() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_eagle_day", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_me_bf_110_waw", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"jH"}));
        m.accept(&ai, &play).unwrap();
        let after_order = m.state.players[0].kredits;
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.state.players[0].kredits, after_order);
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert!(m.card(11).unwrap().attacks > 0);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn world_at_war_seagull_caps_total_headquarters_damage_for_the_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 50, "card_unit_seagull", Side::Right, Zone::Support),
            native_card(&ai, 10, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 30;
        for (id, defense) in [(10, 17), (11, 16), (12, 16)] {
            let play = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":"0","2":"41","3":"0","4":"hX"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(41).unwrap().defense, defense);
        }
    }

    #[test]
    fn world_at_war_destruction_bonus_runs_once_even_for_a_simultaneously_destroyed_observer() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_monastyr", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_114th_infantry_regiment", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_272nd_guards", Side::Left, Zone::Support),
        ]);
        m.state.cards.iter_mut().find(|card| card.id == 11).unwrap().script =
            Some(headless_core::CardScript { revealed: true, ..Default::default() });
        m.state.players[0].kredits = 8;
        let code = ai.core.defs["card_event_monastyr"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(12).unwrap().zone, Zone::Discard);
        assert_eq!(m.state.cards.iter().filter(|card| card.definition == "card_unit_is_i" && card.zone == Zone::Support).count(), 2);
    }

    #[test]
    fn world_at_war_mobilize_loss_heals_the_other_friendly_unit() {
        let ai = core();
        let mut motorised = native_card(&ai, 50, "card_unit_43e_regiment_motorise", Side::Right, Zone::Support);
        motorised.defense = 5;
        let mut ally = native_card(&ai, 51, "card_unit_272nd_guards", Side::Right, Zone::Support);
        let repaired_defense = ally.defense;
        ally.defense = 1;
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
            motorised, ally,
        ]);
        m.state.players[0].kredits = 9;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"hX"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().script.as_ref().unwrap().mobilize, Some(false));
        assert_eq!(m.card(51).unwrap().defense, repaired_defense);
    }

    #[test]
    fn world_at_war_observer_corps_selects_by_live_total_cost() {
        let ai = core();
        let mut promoted = native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand);
        promoted.script = Some(headless_core::CardScript {
            kredit_base: Some(4), kredit_givers: BTreeMap::from([(1, 2)]), ..Default::default()
        });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_observer_corps", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Hand),
            promoted,
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"jA"}));
        m.accept(&ai, &play).unwrap();
        let wrong = wire(&ai, &m, "HT", json!({"0":"10","1":"12"}));
        assert!(m.accept(&ai, &wrong).is_err());
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(11).unwrap().script.as_ref().unwrap().kredit_givers.get(&10), Some(&-2));
        assert!(m.state.battle.as_ref().unwrap().pending_hand.is_none());
    }

    #[test]
    fn world_at_war_rangers_applies_only_the_selected_branch() {
        let ai = core();
        let id = "card_unit_5th_rangers";
        let def = &ai.core.defs[id];
        for choice in [0, 1] {
            let mut m = game(&ai, vec![native_card(&ai, 10, id, Side::Left, Zone::Hand)]);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":choice.to_string(),"4":"lg"}));
            m.accept(&ai, &play).unwrap();
            let card = m.card(10).unwrap();
            assert_eq!(card.zone, Zone::Support);
            let bonus = 4 * choice;
            assert_eq!((card.attack, card.defense), (def.attack + bonus, def.defense + bonus));
            assert_eq!(card.script.as_ref().unwrap().operation_base, (choice == 0).then_some(0));
        }
    }

    #[test]
    fn world_at_war_flight_to_oblivion_is_safe_without_an_aircraft_in_deck() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_flight_to_oblivion", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"vl"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(41).unwrap().defense, 20);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, 0);
    }

    #[test]
    fn legions_partisans_returns_the_captured_instance_to_its_original_owner() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_partisans", Side::Left, Zone::Hand),
            native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"51","3":"0","4":"iT"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!((m.card(51).unwrap().side, m.card(51).unwrap().zone), (Side::Left, Zone::Support));
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!((m.card(51).unwrap().side, m.card(51).unwrap().zone), (Side::Right, Zone::Hand));
    }

    #[test]
    fn legions_decisive_defense_redirects_the_attack_to_the_new_alpini() {
        let ai = core();
        let mut attacker = native_card(&ai, 10, "card_unit_light_infantry", Side::Left, Zone::Front);
        attacker.attack = 4;
        attacker.attacks = 1;
        let mut counter = native_card(&ai, 51, "card_event_decisive_defense", Side::Right, Zone::Hand);
        counter.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![attacker, counter]);
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41",
            "2":m.card(10).unwrap().definition,"3":m.card(41).unwrap().definition}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 20);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        let alpini = m.state.cards.iter().find(|card| card.definition == "card_unit_6th_alpini_regiment")
            .unwrap();
        assert_eq!(alpini.side, Side::Right);
        assert!(alpini.defense < ai.core.defs[&alpini.definition].defense);
        let positions = &m.state.battle.as_ref().unwrap().positions;
        assert_eq!(positions[&alpini.id], positions[&41] + 1);
    }

    #[test]
    fn legions_california_caps_combat_damage_and_marines_double_it() {
        let ai = core();
        for (definition, expected) in [("card_unit_2nd_california", 1), ("card_unit_2nd_marines_battalion", 6)] {
            let mut attacker = native_card(&ai, 10, "card_unit_light_infantry", Side::Left, Zone::Front);
            attacker.attack = 3;
            let m = game(&ai, vec![attacker, native_card(&ai, 51, definition, Side::Right, Zone::Support)]);
            assert_eq!(ai.core.combat_preview(&m.state, 10, 51).unwrap().damage_to_defender, expected);
        }
    }

    #[test]
    fn legions_ats_triggers_once_when_hq_damage_crosses_three() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_ats", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
            native_card(&ai, 14, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
            native_card(&ai, 15, "card_event_cross_of_lorraine", Side::Left, Zone::Hand),
        ]);
        m.state.players[Side::Left.index()].kredits = 30;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"hL"}));
        m.accept(&ai, &play).unwrap();
        for id in [13, 14, 15] {
            let hit = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":"0","2":"41","3":"0","4":"hX"}));
            m.accept(&ai, &hit).unwrap();
        }
        assert_eq!(m.card(41).unwrap().defense, 11);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(12).unwrap().zone, Zone::Deck);
    }

    #[test]
    fn legions_red_dawn_uses_each_branches_native_target_contract() {
        let ai = core();
        for (choice, target) in [(0, 51), (1, 0)] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_red_dawn", Side::Left, Zone::Hand),
                native_card(&ai, 51, "card_unit_light_infantry", Side::Right, Zone::Support),
            ]);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":target.to_string(),
                "3":choice.to_string(),"4":"iQ"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(1).unwrap().defense, if choice == 0 { 17 } else { 20 });
            assert_eq!(m.card(51).unwrap().zone, if choice == 0 { Zone::Discard } else { Zone::Support });
            assert_eq!(m.state.cards.iter().any(|card| card.definition == "card_event_from_the_people"
                && card.zone == Zone::Hand), choice == 1);
        }
    }

    #[test]
    fn breakthrough_skytrain_uses_the_static_order_and_one_rng_draw() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_c47_skytrain", Side::Left, Zone::Support),
        ]);
        let mut rng = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        let pool = ["card_unit_4th_alabama", "card_unit_red_devils", "card_unit_1st_defense_battalion",
            "card_unit_32nd_infantry_regiment", "card_unit_511th_airborne", "card_unit_us_signal_corps",
            "card_unit_506th_airborne", "card_unit_109th_combat_engineers"];
        let expected = pool[rng.card_index(pool.len()).unwrap()];
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert!(m.state.cards.iter().any(|card| card.id != 10 && card.side == Side::Left
            && card.zone == Zone::Support && card.definition == expected));
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, rng.draws);
    }

    #[test]
    fn breakthrough_spy_ring_follows_native_branch_order() {
        let ai = core();
        let pool = ["card_event_royal_research", "card_event_us_military_research",
            "card_event_reich_research", "card_event_imperial_research", "card_event_soviet_military_research"];
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..20 {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_spy_ring", Side::Left, Zone::Hand),
            ]);
            let rng = m.state.battle.as_mut().unwrap().client_random.as_mut().unwrap();
            rng.seed = seed;
            let mut expected_rng = rng.clone();
            let expected = pool[expected_rng.card_index(pool.len()).unwrap()];
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"g8"}));
            m.accept(&ai, &play).unwrap();
            assert!(m.state.cards.iter().any(|card| card.side == Side::Left
                && card.zone == Zone::Hand && card.definition == expected));
            assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, expected_rng.draws);
            seen.insert(expected);
        }
        assert_eq!(seen.len(), pool.len());
    }

    #[test]
    fn betty_redirected_from_discard_does_not_trigger_deployment() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_special_delivery_us", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_g4m1_betty", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_unit_yokosuka_e14y", Side::Left, Zone::Hand),
        ]);
        let before = m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"bV"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, before);
    }

    #[test]
    fn breakthrough_experimental_flight_discards_before_rolling_the_aircraft() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_experimental_flight", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Hand),
        ]);
        let mut rng = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        let pool = ["card_unit_kyushu_j7w3", "card_unit_zero_a6m2_21", "card_unit_kawanishi_h8k",
            "card_unit_kikka_jet", "card_unit_shiden", "card_unit_japan_ki_67_peggy", "card_unit_dinah_iii",
            "card_unit_ki_83", "card_unit_e13a_jake", "card_unit_ki_49_donryu", "card_unit_c6n_saiun",
            "card_unit_ki_30_ann", "card_unit_pete", "card_unit_kawanishi_h6k"];
        let expected = pool[rng.card_index(pool.len()).unwrap()];
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"gK"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"11"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Discard);
        assert!(m.state.cards.iter().any(|card| card.side == Side::Left
            && card.zone == Zone::Hand && card.definition == expected));
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, rng.draws);
    }

    #[test]
    fn breakthrough_research_uses_the_clients_second_choice() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_us_military_research", Side::Left, Zone::Hand),
        ]);
        let research = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"1","4":"fG"}));
        m.accept(&ai, &research).unwrap();
        assert!(m.state.cards.iter().any(|c| c.side == Side::Left && c.zone == Zone::Hand
            && c.definition == "card_event_expanded_us_research"));
        assert!(m.state.cards.iter().all(|c| c.definition != "card_event_depth_charges"));
    }

    #[test]
    fn breakthrough_advanced_research_skips_the_second_project_when_hand_is_full() {
        let ai = core();
        for fillers in [7, 8] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_advanced_us_research", Side::Left, Zone::Hand),
            ];
            cards.extend((0..fillers).map(|id|
                native_card(&ai, 20 + id, "card_event_plan", Side::Left, Zone::Hand)));
            let mut m = game(&ai, cards);
            m.state.players[0].kredits = 12;
            let research = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"1","4":"fz"}));
            m.accept(&ai, &research).unwrap();
            let projects = m.state.cards.iter().filter(|c| c.definition == "card_event_manhattan_project")
                .collect::<Vec<_>>();
            assert_eq!(projects.len(), 9 - fillers as usize);
            assert!(projects.iter().all(|c| c.zone == Zone::Hand));
        }
    }

    #[test]
    fn tow_conscripts_consumes_a_slot_roll_before_shuffling() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_conscripts", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_t_34", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_unit_t_34", Side::Left, Zone::Deck),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
        ]);
        let mut expected_rng = m.state.battle.as_ref().unwrap().client_random.clone().unwrap();
        expected_rng.card_index(3).unwrap();
        let order = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"8f"}));
        m.accept(&ai, &order).unwrap();
        let spawned = m.state.cards.iter().find(|c| c.definition == "card_event_reserves").unwrap().id;
        let mut deck = vec![spawned, 11, 12];
        expected_rng.shuffle(&mut deck).unwrap();
        assert_eq!(m.card(deck[0]).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].deck, deck[1..]);
        assert_eq!(m.state.battle.as_ref().unwrap().client_random.as_ref().unwrap().draws, expected_rng.draws);
    }

    #[test]
    fn tow_exploit_the_gap_offers_units_and_preserves_the_rest_of_the_deck() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_exploit_the_gap", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_361_light_regiment", Side::Left, Zone::Front),
            native_card(&ai, 12, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_t_34", Side::Left, Zone::Deck),
            native_card(&ai, 14, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 15, "card_unit_p39_airacobra", Side::Left, Zone::Deck),
            native_card(&ai, 16, "card_unit_t_34", Side::Left, Zone::Deck),
            native_card(&ai, 17, "card_unit_t_34", Side::Left, Zone::Deck),
        ]);
        let order = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"3k"}));
        m.accept(&ai, &order).unwrap();
        let invalid = wire(&ai, &m, "CS", json!({"0":"10","1":"12","2":""}));
        assert!(m.accept(&ai, &invalid).is_err());
        let pick = wire(&ai, &m, "CS", json!({"0":"10","1":"15","2":-1}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.state.players[0].deck, vec![12, 14, 17, 13, 16]);
        assert_eq!(m.card(15).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].kredits, 0);
        let place = wire(&ai, &m, "PC", json!({"0":"15","1":"1","2":"0","3":"0","4":"dn"}));
        m.accept(&ai, &place).unwrap();
        assert_eq!(m.card(15).unwrap().zone, Zone::Support);
        assert!(m.card(15).unwrap().attacks > 0);
    }

    #[test]
    fn tow_lethal_uses_actual_damage_and_applies_only_to_units() {
        let ai = core();
        for (id, target, code, discard) in [(50, "card_unit_t_34", "9p", true),
            (41, "card_location_london", "0N", false)] {
            let mut cards = vec![native_card(&ai, 10, "card_unit_no1_commando", Side::Left, Zone::Front)];
            if id != 41 { cards.push(native_card(&ai, id, target, Side::Right, Zone::Support)); }
            let mut m = game(&ai, cards);
            m.awaiting_start = true;
            m.first_start = true;
            let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
            m.accept(&ai, &start).unwrap();
            let hit = wire(&ai, &m, "AC", json!({"0":"10","1":id.to_string(),"2":"1W","3":code}));
            m.accept(&ai, &hit).unwrap();
            assert_eq!(m.card(id).unwrap().zone == Zone::Discard, discard);
            if !discard { assert_eq!(m.card(id).unwrap().defense, 19); }
        }
    }

    #[test]
    fn tow_panzer_pincer_ends_when_its_partner_leaves() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_panzer_iii_g_desert", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_t_34", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_event_fortified_position", Side::Right, Zone::Hand),
            native_card(&ai, 51, "card_event_naval_bombardment", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_event_fortified_position", Side::Right, Zone::Hand),
            native_card(&ai, 53, "card_event_fortified_position", Side::Right, Zone::Hand),
        ]);
        let pair = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"11","3":"0","4":"4I"}));
        m.accept(&ai, &pair).unwrap();
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        m.state.players[1].kredits = 12;
        let pin = |m: &Mirror, id: i32, target: i32| wire(&ai, m, "PC", json!({
            "0":id.to_string(),"1":"0","2":target.to_string(),"3":"0","4":"2j"}));
        let is_pinned = |m: &Mirror, id| m.card(id).unwrap().script.as_ref().is_some_and(|s| s.pinned_turns > 0);
        for (order, id) in [(50, 10), (52, 11)] {
            let packet = pin(&m, order, id);
            m.accept(&ai, &packet).unwrap();
            assert!(!is_pinned(&m, id));
        }
        let retreat = wire(&ai, &m, "PC", json!({"0":"51","1":"0","2":"11","3":"0","4":"bx"}));
        m.accept(&ai, &retreat).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        let packet = pin(&m, 53, 10);
        m.accept(&ai, &packet).unwrap();
        assert!(is_pinned(&m, 10));
    }

    #[test]
    fn tow_patrol_removes_destruction_before_its_damage_kills() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_patrol", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_i_15_chaika", Side::Right, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"bU"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert!(!m.state.cards.iter().any(|c| c.definition == "card_unit_i_16_ishak"));
    }

    #[test]
    fn allegiance_barrage_validates_targets_for_the_selected_branch() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_barrage", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_t_34", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_p38_lightning", Side::Right, Zone::Support),
        ]);
        for (target, choice) in [(50, 0), (0, 1), (51, 1)] {
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":target.to_string(),"3":choice.to_string(),"4":"7G"}));
            assert!(m.accept(&ai, &play).is_err());
            assert_eq!(m.card(10).unwrap().zone, Zone::Hand);
        }
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"1","4":"7G"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().defense, 3);
    }

    #[test]
    fn anzac_spirit_notifies_quartermasters_for_each_slot() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_anzac_spirit", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_106th_quartermasters", Side::Left, Zone::Support),
        ];
        cards.extend((20..25).map(|id| native_card(
            &ai, id, "card_unit_light_infantry", Side::Left, Zone::Deck,
        )));
        let mut m = game(&ai, cards);
        m.state.players[0].kredits = 8;
        m.state.players[0].max_kredits = 8;
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":"yc"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].max_kredits, 10);
        assert_eq!(m.state.players[0].deck, vec![24]);
        assert!((20..24).all(|id| m.card(id).unwrap().zone == Zone::Hand));
    }

    #[test]
    fn allegiance_spoils_exposes_instance_ids_and_keeps_bottom_order() {
        let ai = core();
        let mut cards = vec![native_card(&ai, 10, "card_event_spoils_of_war", Side::Left, Zone::Hand)];
        for id in 11..16 { cards.push(native_card(&ai, id, "card_unit_t_34", Side::Left, Zone::Deck)); }
        let mut tank = native_card(&ai, 16, "card_unit_t_34", Side::Left, Zone::Support);
        tank.moves = 1;
        cards.push(tank);
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"3c"}));
        m.accept(&ai, &play).unwrap();
        let invalid = wire(&ai, &m, "CS", json!({"0":"10","1":"15","2":""}));
        assert!(m.accept(&ai, &invalid).is_err());
        let code = m.code(&ai, 16).unwrap();
        let advance = wire(&ai, &m, "ML", json!({"0":16,"1":0,"2":code}));
        m.accept(&ai, &advance).unwrap();
        assert_eq!(m.card(16).unwrap().zone, Zone::Front);
        let select = wire(&ai, &m, "CS", json!({"0":"10","1":"12","2":""}));
        m.accept(&ai, &select).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        assert_eq!(m.state.players[0].deck, vec![14, 15, 11, 13]);
    }

    #[test]
    fn resistance_orders_resolve_in_draw_order() {
        let mut ai = core();
        override_effects(&mut ai, "card_event_the_war_machine", json!([{
            "on": "deploy", "effects": [{"op": "draw", "side": "friendly", "count": 2}]
        }]), None);
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_the_war_machine", Side::Left, Zone::Hand),
            native_card(&ai, 20, "card_event_resistance_new", Side::Left, Zone::Deck),
            native_card(&ai, 21, "card_event_resistance_new", Side::Left, Zone::Deck),
            native_card(&ai, 22, "card_unit_t_34", Side::Left, Zone::Deck),
        ]);
        m.state.players[0].deck.swap(0, 1);
        m.state.cards.iter_mut().find(|card| card.id == 1).unwrap().defense = 1;
        let code = m.code(&ai, 10).unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":10, "1":0, "2":0, "3":0, "4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(21).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(20).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn allegiance_resistance_autoplays_and_draws_a_replacement() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_resistance_new", Side::Left, Zone::Deck),
            native_card(&ai, 11, "card_unit_t_34", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_unit_t_34", Side::Left, Zone::Support),
        ]);
        m.awaiting_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(11).unwrap().zone, Zone::Hand);
        assert_eq!(m.card(1).unwrap().defense, 19);
        assert_eq!(m.state.players[0].kredits, 6);
        assert!(m.card(12).unwrap().script.as_ref().unwrap().pinned_turns > 0);
    }

    #[test]
    fn allegiance_mobilize_grows_on_own_turn_and_is_lost_on_damage() {
        let ai = core();
        let id = "card_unit_48e_regiment";
        let mut m = game(&ai, vec![
            native_card(&ai, 10, id, Side::Left, Zone::Support),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
        ]);
        m.awaiting_start = true;
        m.first_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(10).unwrap().attack, ai.core.defs[id].attack + 1);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        let attack = wire(&ai, &m, "AC", json!({"0":"50","1":"10","2":"3X","3":ai.core.defs[id].native_code}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(10).unwrap().script.as_ref().unwrap().mobilize, Some(false));
    }

    #[test]
    fn automatic_resistance_order_triggers_enemy_shibata_before_resolving() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_resistance_new", Side::Right, Zone::Deck),
            native_card(&ai, 11, "card_event_plan", Side::Right, Zone::Deck),
            native_card(&ai, 12, "card_unit_shibata_regiment", Side::Left, Zone::Support),
            native_card(&ai, 13, "card_unit_shibata_regiment", Side::Left, Zone::Support),
        ]);
        let hq = m.card(41).unwrap().defense;
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({"reason":"endTurnButton"}));
        m.accept(&ai, &end).unwrap();
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(41).unwrap().defense, hq - 3);
    }

    #[test]
    fn hms_sceptre_counters_resistance_played_from_a_start_of_turn_draw() {
        let ai = core();
        let mut sceptre = native_card(&ai, 51, "card_event_hms_spectre", Side::Right, Zone::Hand);
        sceptre.script = Some(headless_core::CardScript { gotcha_activated: 1, ..Default::default() });
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_resistance_new", Side::Left, Zone::Deck),
            native_card(&ai, 11, "card_event_production", Side::Left, Zone::Deck),
            sceptre,
        ]);
        m.awaiting_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        assert_eq!(m.card(1).unwrap().defense, 20);
        assert_eq!(m.card(11).unwrap().zone, Zone::Deck);
        assert_eq!(m.card(51).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(5001).unwrap().definition, "card_event_plan");
        assert_eq!(m.card(5001).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn allegiance_arming_resistance_inserts_one_order_per_excess_damage() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_arming_resistance", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Deck),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"0","4":"2h"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert!(m.state.players[1].deck.contains(&51));
        assert_eq!(m.state.players[1].deck.iter().filter(|id| m.card(**id).unwrap().definition == "card_event_resistance_new").count(), 3);
    }

    #[test]
    fn pams_puts_its_selection_in_the_deck_when_colossus_fills_the_hand() {
        let ai = core();
        let mut order = native_card(&ai, 10, "card_event_pams", Side::Left, Zone::Hand);
        order.script = Some(headless_core::CardScript {
            abilities: serde_json::from_value(json!([{"giver":12,"key":"colossus_draw","bindings":[]}])).unwrap(),
            ..Default::default()
        });
        let mut cards = vec![
            order,
            native_card(&ai, 12, "card_event_colossus", Side::Left, Zone::Discard),
            native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
        ];
        cards.extend((14..22).map(|id| native_card(&ai, id, "card_event_plan", Side::Left, Zone::Hand)));
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":"DT"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(13).unwrap().zone, Zone::Hand);

        let selected = pick_covert_candidate(&ai, &mut m, 10);
        let deck_id = m.state.players[0].deck[0];
        let card = m.card(deck_id).unwrap();
        assert_eq!(card.definition, selected);
        assert_eq!(card.zone, Zone::Deck);
        assert_eq!(ai.core.action_cost(&m.state, card, ActionKind::Deploy, 0), 0);
    }

    #[test]
    fn thunderbolt_resolves_resistance_draw_before_the_hand_target() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_thunderbolt", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_event_plan", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_resistance_new", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_light_infantry", Side::Left, Zone::Deck),
        ]);
        let code = ai.core.defs["card_unit_thunderbolt"].native_code.as_deref().unwrap();
        let play = wire(&ai, &m, "PC", json!({"0":10,"1":1,"2":0,"3":0,"4":code}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(13).unwrap().zone, Zone::Hand);
        assert!(m.state.battle.as_ref().unwrap().pending_hand.is_some());

        let select = wire(&ai, &m, "HT", json!({"0":10,"1":11}));
        m.accept(&ai, &select).unwrap();
        assert_eq!(m.state.players[0].deck, vec![11]);
    }

    #[test]
    fn orders_without_the_wait_flag_resolve_colossus_draws_before_the_first_answer() {
        let ai = core();
        for definition in ["card_event_bpf", "card_event_sabotage", "card_event_the_rock_of_gibraltar"] {
            let mut order = native_card(&ai, 10, definition, Side::Left, Zone::Hand);
            order.script = Some(headless_core::CardScript {
                abilities: serde_json::from_value(json!([{"giver":12,"key":"colossus_draw","bindings":[]}])).unwrap(),
                ..Default::default()
            });
            let mut m = game(&ai, vec![
                order,
                native_card(&ai, 12, "card_event_colossus", Side::Left, Zone::Discard),
                native_card(&ai, 13, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 14, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 15, "card_event_plan", Side::Left, Zone::Deck),
                native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Hand),
                native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Hand),
                native_card(&ai, 52, "card_unit_t_34", Side::Right, Zone::Hand),
                native_card(&ai, 53, "card_event_plan", Side::Right, Zone::Deck),
                native_card(&ai, 54, "card_event_plan", Side::Right, Zone::Deck),
                native_card(&ai, 55, "card_event_plan", Side::Right, Zone::Deck),
            ]);
            m.state.players[0].kredits = 7;
            let code = ai.core.defs[definition].native_code.as_deref().unwrap();
            let play = wire(&ai, &m, "PC", json!({"0":10,"1":0,"2":0,"3":0,"4":code}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(13).unwrap().zone, Zone::Hand, "{definition}");
            assert!(m.state.battle.as_ref().unwrap().pending_selection.is_some());
        }
    }

    #[test]
    fn allegiance_sabotage_accepts_the_selected_definition_on_the_wire() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_sabotage", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Hand),
            native_card(&ai, 51, "card_unit_t_34", Side::Right, Zone::Hand),
            native_card(&ai, 52, "card_unit_t_34", Side::Right, Zone::Hand),
        ]);
        m.state.players[0].kredits = 7;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"2n"}));
        m.accept(&ai, &play).unwrap();
        let select = wire(&ai, &m, "CS", json!({"0":"10","1":"0","2":"3X"}));
        m.accept(&ai, &select).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(51).unwrap().zone, Zone::Hand);
        assert!(m.state.cards.iter().any(|c| c.side == Side::Left && c.zone == Zone::Hand
            && c.definition == "card_unit_arado_ar_196" && c.script.as_ref().is_some_and(|s| s.card_seen)));
    }

    #[test]
    fn allegiance_kv2_applies_friendly_armor_to_order_damage() {
        let ai = core();
        for protected in [true, false] {
            let mut cards = vec![
                native_card(&ai, 10, "card_event_barrage", Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_isu_152", Side::Right, Zone::Support),
            ];
            if protected { cards.push(native_card(&ai, 51, "card_unit_kv_ii", Side::Right, Zone::Support)); }
            let mut m = game(&ai, cards);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"50","3":"1","4":"7G"}));
            m.accept(&ai, &play).unwrap();
            assert_eq!(m.card(50).unwrap().defense, if protected { 4 } else { 2 });
        }
    }

    #[test]
    fn allegiance_naval_task_force_resolves_both_wire_choices() {
        let ai = core();
        for (choice, expected) in [(0, "card_event_naval_bombardment"), (1, "card_event_supply_shipment")] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_event_naval_task_force", Side::Left, Zone::Hand),
            ]);
            let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":choice.to_string(),"4":"by"}));
            m.accept(&ai, &play).unwrap();
            let created = m.state.cards.iter().find(|c| c.zone == Zone::Hand).unwrap();
            assert_eq!(created.definition, expected);
            assert!(created.script.as_ref().unwrap().card_seen);
        }
    }

    #[test]
    fn allegiance_mobile_defense_tanks_expire_at_the_next_friendly_end_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_mobile_defense", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"7S"}));
        m.accept(&ai, &play).unwrap();
        let tanks = |m: &Mirror, zone| m.state.cards.iter()
            .filter(|c| c.definition == "card_unit_t_70eot" && c.zone == zone).count();
        assert_eq!(tanks(&m, Zone::Support), 2);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
            assert_eq!(tanks(&m, Zone::Support), 2);
        }
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(tanks(&m, Zone::Discard), 2);
    }

    #[test]
    fn allegiance_france_and_italy_apply_headquarters_effects_in_sequence() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_call_to_the_colonies", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_fiat_g55", Side::Left, Zone::Hand),
        ]);
        m.state.players[0].kredits = 12;
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"2i"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(1).unwrap().defense, 28);
        let id = "card_unit_fiat_g55";
        let def = &ai.core.defs[id];
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"1","2":"0","3":"0","4":def.native_code.as_deref().unwrap()}));
        m.accept(&ai, &play).unwrap();
        let aircraft = m.card(11).unwrap();
        assert_eq!((aircraft.attack, aircraft.defense), (def.attack + 2, def.defense + 2));
    }

    #[test]
    fn allegiance_u99_blocks_one_enemy_turn_of_deployments() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_u_99", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_463rd_battalion", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"3i"}));
        m.accept(&ai, &play).unwrap();
        let advance = |m: &mut Mirror| {
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let packet = wire(&ai, m, kind, json!({}));
                m.accept(&ai, &packet).unwrap();
            }
        };
        let deploy = |m: &Mirror| wire(&ai, m, "PC", json!({"0":"50","1":"1","2":"0","3":"0","4":"cA"}));
        advance(&mut m);
        assert!(m.accept(&ai, &deploy(&m)).is_err());
        advance(&mut m);
        advance(&mut m);
        m.accept(&ai, &deploy(&m)).unwrap();
        assert_eq!(m.card(50).unwrap().zone, Zone::Support);
    }

    #[test]
    fn soviet_base_no_surrender_fills_only_open_support_slots() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_no_surrender", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_2nd_motor", Side::Left, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"7X"}));
        m.accept(&ai, &play).unwrap();
        let spawned: Vec<_> = m.state.cards.iter().filter(|c| c.definition == "card_unit_light_infantry").collect();
        assert_eq!(spawned.len(), 3);
        assert!(spawned.iter().all(|c| c.zone == Zone::Support && c.moves == 1 && c.attacks > 0));
    }

    #[test]
    fn usa_mobilization_discards_only_the_random_units_it_drew() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_mobilization", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_463rd_battalion", Side::Left, Zone::Deck),
            native_card(&ai, 12, "card_event_patton", Side::Left, Zone::Deck),
            native_card(&ai, 13, "card_unit_463rd_battalion", Side::Left, Zone::Deck),
            native_card(&ai, 14, "card_unit_463rd_battalion", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"bw"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.state.players[0].deck, vec![12]);
        for id in [11, 13, 14] { assert_eq!(m.card(id).unwrap().zone, Zone::Hand); }
        let deploy = wire(&ai, &m, "PC", json!({"0":"11","1":"1","2":"0","3":"0","4":"cA"}));
        m.accept(&ai, &deploy).unwrap();
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert_eq!(m.card(11).unwrap().zone, Zone::Support);
        assert_eq!(m.card(13).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(14).unwrap().zone, Zone::Hand);
    }

    #[test]
    fn usa_patton_and_industrial_might_use_this_turns_deployments() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_patton", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_463rd_battalion", Side::Left, Zone::Hand),
            native_card(&ai, 12, "card_event_industrial_might", Side::Left, Zone::Hand),
            native_card(&ai, 13, "card_unit_463rd_battalion", Side::Left, Zone::Deck),
        ]);
        for (id, row, code) in [(10, 0, "bB"), (11, 1, "cA"), (12, 0, "bs")] {
            let packet = wire(&ai, &m, "PC", json!({"0":id.to_string(),"1":row.to_string(),"2":"0","3":"0","4":code}));
            m.accept(&ai, &packet).unwrap();
        }
        assert_eq!(m.state.players[0].kredits, 3);
        assert_eq!(m.card(13).unwrap().zone, Zone::Hand);
        assert!(m.card(11).unwrap().moves > 0);
        for id in [11, 13] {
            assert_eq!(m.card(id).unwrap().script.as_ref().unwrap().kredit_givers.get(&10), Some(&-1));
        }
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert!(!m.card(11).unwrap().script.as_ref().unwrap().blitz_givers.contains(&10));
        for id in [11, 13] {
            assert!(!m.card(id).unwrap().script.as_ref().unwrap().kredit_givers.contains_key(&10));
        }
    }

    #[test]
    fn usa_enemy_spotted_draws_when_the_enemy_captures_the_frontline() {
        let ai = core();
        let mut cards = vec![
            native_card(&ai, 10, "card_event_enemy_spotted", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_463rd_battalion", Side::Right, Zone::Support),
        ];
        for id in 11..14 { cards.push(native_card(&ai, id, "card_unit_463rd_battalion", Side::Left, Zone::Deck)); }
        let mut m = game(&ai, cards);
        let arm = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"bp"}));
        m.accept(&ai, &arm).unwrap();
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        let capture = wire(&ai, &m, "ML", json!({"0":"50","1":"0","2":"cA"}));
        m.accept(&ai, &capture).unwrap();
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        for id in 11..14 { assert_eq!(m.card(id).unwrap().zone, Zone::Hand); }
    }

    #[test]
    fn generated_unit_gets_its_first_turn_operations_from_a_blitz_aura() {
        let ai = core();
        let unit = "card_unit_3rd_morskoi_pekhoty";
        let code = ai.core.defs[unit].native_code.as_deref().unwrap();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_909th_roslavl", Side::Left, Zone::Support),
            native_card(&ai, 11, unit, Side::Left, Zone::Hand),
        ]);
        let packet = wire(&ai, &m, "PC", json!({"0":11,"1":2,"2":0,"3":0,"4":code}));
        m.accept(&ai, &packet).unwrap();
        let generated = m.state.cards.iter().find(|c| c.definition == "card_unit_light_infantry").unwrap();
        assert_eq!(generated.zone, Zone::Support);
        assert_eq!(generated.moves, 1);
        assert_eq!(generated.attacks, 1);
    }

    #[test]
    fn repeated_deployment_opens_each_choice_after_the_previous_choice() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_b_26_marauder", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_unit_hampshire_regiment", Side::Left, Zone::Hand),
        ]);
        let packet = wire(&ai, &m, "PC", json!({"0":11,"1":2,"2":0,"3":0,"4":"w2"}));
        m.accept(&ai, &packet).unwrap();
        for (slot, definition) in [(1, "card_event_fortification"), (2, "card_event_desert_rats")] {
            let code = ai.core.defs[definition].native_code.as_deref().unwrap();
            let packet = wire(&ai, &m, "CS", json!({"0":11,"1":slot,"2":code}));
            m.accept(&ai, &packet).unwrap();
            assert!(m.state.cards.iter().any(|c| c.zone == Zone::Hand && c.definition == definition));
        }
        let battle = m.state.battle.as_ref().unwrap();
        assert!(battle.pending_selection.is_none());
        assert!(battle.play_callbacks.is_empty());
    }

    #[test]
    fn usa_marauder_repeats_only_untargeted_deployments() {
        let ai = core();
        for (deployment, code, target, remaining) in [
            ("card_unit_b_25_mitchell", "cN", 0, 2),
            ("card_unit_a_24_banshee", "cI", 50, 6),
        ] {
            let mut m = game(&ai, vec![
                native_card(&ai, 10, "card_unit_b_26_marauder", Side::Left, Zone::Support),
                native_card(&ai, 11, deployment, Side::Left, Zone::Hand),
                native_card(&ai, 50, "card_unit_m26_pershing", Side::Right, Zone::Support),
            ]);
            m.state.players[0].kredits = if target == 0 { 6 } else { ai.core.defs[deployment].cost + 2 };
            let packet = wire(&ai, &m, "PC", json!({"0":"11","1":"1","2":target.to_string(),"3":"0","4":code}));
            m.accept(&ai, &packet).unwrap();
            assert_eq!(m.card(50).unwrap().defense, remaining);
        }
    }

    #[test]
    fn usa_headquarters_protection_respects_frontline_and_stacking() {
        let ai = core();
        for (protector, zone, initial_defense, expected) in [
            ("card_unit_m26_pershing", Zone::Front, 1, 1),
            ("card_unit_m26_pershing", Zone::Support, 8, 5),
            ("card_unit_us_signal_corps", Zone::Support, 8, 7),
        ] {
            let mut cards = vec![
                native_card(&ai, 10, "card_unit_p38_lightning", Side::Left, Zone::Support),
                native_card(&ai, 50, protector, Side::Right, zone),
            ];
            if protector == "card_unit_us_signal_corps" {
                cards.push(native_card(&ai, 51, protector, Side::Right, zone));
            }
            let mut m = game(&ai, cards);
            m.state.cards.iter_mut().find(|c| c.id == 41).unwrap().defense = initial_defense;
            m.awaiting_start = true;
            m.first_start = true;
            let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
            m.accept(&ai, &start).unwrap();
            let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41","2":"db","3":"0N"}));
            m.accept(&ai, &attack).unwrap();
            assert_eq!(m.card(41).unwrap().defense, expected);
        }
    }

    #[test]
    fn usa_howitzer_removes_guard_until_end_of_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_t19_howitzer", Side::Left, Zone::Support),
            native_card(&ai, 50, "card_unit_middlesex_regiment", Side::Right, Zone::Support),
        ]);
        m.awaiting_start = true;
        m.first_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"50","2":"di","3":"w8"}));
        m.accept(&ai, &attack).unwrap();
        assert!(m.card(50).unwrap().script.as_ref().unwrap().guard_removed);
        assert!(!m.card(50).unwrap().script.as_ref().unwrap().granted_guard);
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        m.accept(&ai, &end).unwrap();
        assert!(m.card(50).unwrap().script.as_ref().unwrap().granted_guard);
    }

    #[test]
    fn usa_long_tom_resolves_all_three_follow_up_hits() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_m1_155mm_long_tom", Side::Left, Zone::Support),
        ]);
        m.awaiting_start = true;
        m.first_start = true;
        let start = wire(&ai, &m, "XActionStartOfTurn", json!({}));
        m.accept(&ai, &start).unwrap();
        let attack = wire(&ai, &m, "AC", json!({"0":"10","1":"41","2":"cX","3":"0N"}));
        m.accept(&ai, &attack).unwrap();
        assert_eq!(m.card(41).unwrap().defense, 15);
    }

    #[test]
    fn usa_overwhelming_force_uses_the_selected_cards_stats() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_overwhelming_force", Side::Left, Zone::Hand),
            native_card(&ai, 11, "card_unit_463rd_battalion", Side::Left, Zone::Support),
            native_card(&ai, 12, "card_unit_m4_sherman", Side::Left, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"11","3":"0","4":"bz"}));
        m.accept(&ai, &play).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Hand);
        let pick = wire(&ai, &m, "HT", json!({"0":"10","1":"12"}));
        m.accept(&ai, &pick).unwrap();
        assert_eq!(m.card(12).unwrap().zone, Zone::Discard);
        assert_eq!((m.card(11).unwrap().attack, m.card(11).unwrap().defense), (5, 7));
    }

    #[test]
    fn national_fire_service_caps_multiple_hits_for_one_turn() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_event_national_fire_service", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Support),
        ]);
        let arm = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0n"}));
        m.accept(&ai, &arm).unwrap();
        let attack = |m: &mut Mirror, id: i32| {
            let packet = wire(&ai, m, "AC", json!({"0":id.to_string(),"1":"1","2":"3X","3":"0N"}));
            m.accept(&ai, &packet).unwrap();
        };
        let advance = |m: &mut Mirror| {
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
                let packet = wire(&ai, m, kind, json!({}));
                m.accept(&ai, &packet).unwrap();
            }
        };
        advance(&mut m);
        let before = m.card(1).unwrap().defense;
        attack(&mut m, 50);
        assert_eq!(m.card(10).unwrap().zone, Zone::Discard);
        assert_eq!(m.card(1).unwrap().defense, before - 1);
        attack(&mut m, 51);
        assert_eq!(m.card(1).unwrap().defense, before - 2);
        advance(&mut m);
        advance(&mut m);
        let before = m.card(1).unwrap().defense;
        attack(&mut m, 50);
        assert_eq!(m.card(1).unwrap().defense, before - ai.core.defs["card_unit_arado_ar_196"].attack);
    }

    #[test]
    fn stirling_deploys_an_adjacent_escort_that_absorbs_one_hit() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_stirling", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_unit_arado_ar_196", Side::Right, Zone::Support),
            native_card(&ai, 51, "card_unit_arado_ar_196", Side::Right, Zone::Support),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":"1N"}));
        m.accept(&ai, &play).unwrap();
        let escort = m.state.cards.iter().find(|c| c.definition == "card_unit_gladiator_escort").unwrap();
        assert_eq!((escort.side, escort.zone), (Side::Left, Zone::Support));
        let escort_id = escort.id;
        let positions = &m.state.battle.as_ref().unwrap().positions;
        assert_eq!(positions[&escort_id], positions[&10] + 1);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        for (id, protected) in [(50, true), (51, false)] {
            let packet = wire(&ai, &m, "AC", json!({"0":id.to_string(),"1":"10","2":"3X","3":"1N"}));
            m.accept(&ai, &packet).unwrap();
            assert_eq!(m.card(escort_id).unwrap().zone, Zone::Discard);
            assert_eq!(m.card(10).unwrap().defense == 4, protected);
        }
    }

    #[test]
    fn royal_west_kents_buffs_a_friendly_guard_until_suppressed() {
        let ai = core();
        let mut m = game(&ai, vec![
            native_card(&ai, 10, "card_unit_royal_west_kents", Side::Left, Zone::Support),
            native_card(&ai, 11, "card_unit_middlesex_regiment", Side::Left, Zone::Hand),
            native_card(&ai, 50, "card_event_suppression_fire", Side::Right, Zone::Hand),
        ]);
        let play = wire(&ai, &m, "PC", json!({"0":"11","1":"1","2":"0","3":"0","4":"w8"}));
        m.accept(&ai, &play).unwrap();
        let normal_attack = ai.core.defs["card_unit_middlesex_regiment"].attack;
        assert_eq!(m.card(11).unwrap().attack, normal_attack + 2);
        assert!(m.card(11).unwrap().script.as_ref().unwrap().aura_blitz);
        assert!(m.card(11).unwrap().moves > 0);
        for kind in ["XActionEndOfTurn", "XActionStartOfTurn"] {
            let packet = wire(&ai, &m, kind, json!({}));
            m.accept(&ai, &packet).unwrap();
        }
        let suppress = wire(&ai, &m, "PC", json!({"0":"50","1":"0","2":"10","3":"0","4":"3f"}));
        m.accept(&ai, &suppress).unwrap();
        assert_eq!(m.card(11).unwrap().attack, normal_attack);
        assert!(!m.card(11).unwrap().script.as_ref().unwrap().aura_blitz);
    }

    #[test]
    fn guards_brigade_upgrades_on_its_third_friendly_turn_start() {
        let ai = core();
        let base = "card_unit_22nd_guards_brigade";
        let mut cards = vec![native_card(&ai, 10, base, Side::Left, Zone::Hand)];
        for offset in 0..3 {
            for (id, side) in [(20 + offset, Side::Left), (60 + offset, Side::Right)] {
                cards.push(native_card(&ai, id, "card_unit_arado_ar_196", side, Zone::Deck));
            }
        }
        let mut m = game(&ai, cards);
        let play = wire(&ai, &m, "PC", json!({"0":"10","1":"1","2":"0","3":"0","4":"12"}));
        m.accept(&ai, &play).unwrap();
        for starts in 1..=3 {
            for kind in ["XActionEndOfTurn", "XActionStartOfTurn", "XActionEndOfTurn", "XActionStartOfTurn"] {
                let packet = wire(&ai, &m, kind, json!({}));
                m.accept(&ai, &packet).unwrap();
            }
            let upgraded = starts == 3;
            assert_eq!(m.card(10).unwrap().script.as_ref().unwrap().veteran_definition.as_deref(),
                upgraded.then_some("card_unit_22nd_guards_brigade_vet"));
            assert_eq!(m.card(41).unwrap().defense, if upgraded { 17 } else { 20 });
        }
    }

    #[test]
    fn headless_selection_round_trips_the_compact_cs_packet() {
        let mut ai = core();
        let mut definition = ai.core.defs["card_event_mi_5"].clone();
        definition.effects = serde_json::from_value(json!([{
            "on":"deploy",
            "effects":[{
                "op":"select_card",
                "pool":["card_unit_arado_ar_196","card_unit_t_34"],
                "effects":[{"op":"create_selected","side":"friendly","zone":"hand"}]
            }]
        }])).unwrap();
        let mut defs = ai.core.defs.values().cloned().collect::<Vec<_>>();
        defs.retain(|d| d.id != definition.id);
        defs.push(definition);
        ai.core = Core::new(defs, None).unwrap();
        let mut m = game(&ai, vec![native_card(&ai, 10, "card_event_mi_5", Side::Left, Zone::Hand)]);
        let a = wire(&ai, &m, "PC", json!({"0":"10","1":"0","2":"0","3":"0","4":"0l"}));
        m.accept(&ai, &a).unwrap();
        let (kind, data, actor) = m.plan(&ai).unwrap().unwrap();
        assert_eq!(kind, "CS");
        assert_eq!(data["1"], "0");
        let end = wire(&ai, &m, "XActionEndOfTurn", json!({}));
        assert!(m.accept(&ai, &end).is_err());
        m.accept(&ai, &MatchAction { action_type: kind, action_data: Some(data), player_id: Some(actor),
            turn_number: 5, ..Default::default() }).unwrap();
        assert!(m.state.battle.as_ref().unwrap().pending_selection.is_none());
        assert!(m.state.cards.iter().any(|c| c.zone == Zone::Hand && c.definition == "card_unit_arado_ar_196"));
        m.accept(&ai, &end).unwrap();
    }
}
