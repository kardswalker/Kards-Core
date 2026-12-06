//! The card definition table: the Rust port of `kismet/sim/core.py`'s `CardDef` / `CardDb`.
//!
//! Loaded once from `cards_live.json` (2210 cards at the time of writing). Field names follow the JSON, which mirrors the
//! blueprint CDO; the type/faction/card-set strings are the same ones the client uses.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value as Json;

/// `CardType` (core.py:50). The numbering is the simulator's own, not the client's ETypeEnum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardType {
    Order = 0,
    Infantry = 1,
    Tank = 2,
    Fighter = 3,
    Bomber = 4,
    Artillery = 5,
    Location = 6,
    Gotcha = 7,
    AntiAir = 8,
}

impl CardType {
    fn parse(text: &str) -> CardType {
        match text.to_ascii_lowercase().as_str() {
            "infantry" => CardType::Infantry,
            "tank" => CardType::Tank,
            "fighter" => CardType::Fighter,
            "bomber" => CardType::Bomber,
            "artillery" => CardType::Artillery,
            "location" => CardType::Location,
            "gotcha" => CardType::Gotcha,
            "antiair" => CardType::AntiAir,
            _ => CardType::Order,             // "order", "wildcard" and a missing type
        }
    }

    /// CardDef.cs:81 — a unit is a combat card (gotchas count as units).
    pub fn is_unit(self) -> bool {
        matches!(
            self,
            CardType::Infantry | CardType::Tank | CardType::Fighter | CardType::Bomber | CardType::Artillery | CardType::Gotcha
        )
    }

    pub fn is_order(self) -> bool {
        self == CardType::Order
    }

    pub fn is_location(self) -> bool {
        self == CardType::Location
    }

    pub fn is_on_board(self) -> bool {
        self.is_unit() || self.is_location()
    }
}

#[derive(Clone, Debug)]
pub struct CardDef {
    pub id: String,
    pub name: String,
    pub kind: CardType,
    pub faction: String,
    pub card_set: String,
    pub attack: i32,
    pub defense: i32,
    pub kredits: i32,
    pub operation_cost: i32,
    pub range: i32,
    pub heavy_armor: i32,
    pub cipher: i32,
    /// Keyword bitfield (`Kw` in core.py:99), parsed from the CDO `flags` dictionary the same way `CardDef.cs:206` /
    /// `core.py::_parse_keywords` do: `hasGuard` -> `guard`, matched case-insensitively. Bond and Develop can also
    /// come from gameplay tags.
    pub keywords: u32,
    /// The card's rules text (used by `GetStaticText`).
    pub text: String,
    /// The trigger events this card declares (`usedTriggers` in the capture); the host subscribes it to each.
    pub used_triggers: Vec<String>,
    /// `core.py:540` `Rarity` (Common 0, Uncommon 1, Rare 2, Elite 3); `obj_static` writes it to the mirror.
    pub rarity: i32,
    /// `core.py:738-742`: `spawnCardName` is a `;`-separated list of card ids the card can spawn.
    pub spawn_card_names: Vec<String>,
    /// `core.py:744-751`: the "choose one" options (`chooseOneCards`); `IsChooseOneCard` reads this.
    pub choose_one_cards: Vec<String>,
    /// `core.py:573-582` / `CardDef.cs:63`: resolved after the whole table is loaded - the first spawned `*_vet` card.
    pub veteran_upgrade_id: Option<String>,
    /// The whole CDO dump (`raw` in cards_live.json): several natives are decided by class defaults that only exist
    /// here, e.g. `IsWeatherCard` looks for a `BP_WeatherCard_*` soft reference (no C++ body in the game).
    pub raw: Json,
}

/// The client's `EFactionEnum` numbers (`core.py:81` `CLIENT_FACTION`; the engine's `Faction` numbering differs).
pub fn client_faction(faction: &str) -> i32 {
    match faction {
        "Germany" => 1,
        "Britain" => 2,
        "Japan" => 3,
        "Soviet" => 4,
        "USA" => 5,
        "France" => 6,
        "Italy" => 7,
        "Poland" => 8,
        "Finland" => 9,
        "Anzac" => 10,
        _ => 12, // Neutral / NotAvailable
    }
}

/// Convert the simulator's Common..Elite (0..3) to ERarityEnum's Common..Unique (1..4).
pub fn client_rarity(rarity: i32) -> i32 {
    match rarity { 0..=4 => rarity + 1, _ => 0 }
}

/// The client's `ECardSetEnum` numbers (`core.py:86-90` `CLIENT_CARD_SET`).
pub fn client_card_set(card_set: &str) -> i32 {
    match card_set {
        "Basic" => 1,
        "Special" => 2,
        "OnlySpawnable" => 3,
        "Candidate" => 4,
        "Placeholder" => 5,
        "Expansion1" => 6,
        "Expansion2" => 7,
        "Expansion2019" => 8,
        "Campaign2020" => 9,
        "Breakthrough" => 10,
        "Wildcards" => 11,
        "Legions" => 12,
        "WorldAtWar" => 13,
        "Core" => 14,
        "BrothersInArms" => 15,
        "WinterWar" => 16,
        "CovertOps" => 17,
        "BloodAndIron" => 18,
        "NavalWarfare" => 19,
        "Homefront" => 20,
        "OceaniaStorm" => 21,
        "Reserved" => 22,
        "CurrentExpansion" => 17,
        _ => 0,
    }
}

/// The client's `ETypeEnum` numbers (`host_base.py:192-202` `_CLIENT_TYPE`).
pub fn client_type(kind: CardType) -> i32 {
    match kind {
        CardType::Location => 1,
        CardType::Order => 2,
        CardType::Tank => 3,
        CardType::Fighter => 4,
        CardType::Bomber => 5,
        CardType::Infantry => 6,
        CardType::Artillery => 7,
        CardType::AntiAir => 8,
        CardType::Gotcha => 11,
    }
}

/// `flags` key (with the `has` prefix already dropped) -> `Kw` bit, mirroring `core.py::_KW_MAP`.
pub fn keyword_bit(name: &str) -> u32 {
    use crate::state::kw;
    match name.to_ascii_lowercase().as_str() {
        "guard" => kw::GUARD,
        "blitz" => kw::BLITZ,
        "smokescreen" => kw::SMOKESCREEN,
        "ambush" => kw::AMBUSH,
        "mobilize" => kw::MOBILIZE,
        "heavyarmor" | "armor" => kw::HEAVY_ARMOR,
        "deployment" => kw::DEPLOYMENT,
        "veteran" => kw::VETERAN,
        "pinned" => kw::PINNED,
        "suppressed" => kw::SUPPRESSED,
        "fury" => kw::FURY,
        "covert" => kw::COVERT,
        "bond" => kw::BOND,
        "develop" => kw::DEVELOP,
        "forecast" => kw::FORECAST,
        "scrying" => kw::SCRYING,
        "salvage" => kw::SALVAGE,
        "shock" => kw::SHOCK,
        "immune" => kw::IMMUNE,
        "pincer" => kw::PINCER,
        _ => 0,
    }
}

/// `CardDef.cs:206` / `core.py::_parse_keywords`: only flags whose value is the JSON literal `true` count.
fn parse_keywords(entry: &Json) -> u32 {
    let mut bits = 0u32;
    if let Some(Json::Object(flags)) = entry.get("flags") {
        for (name, value) in flags {
            if value.as_bool() != Some(true) {
                continue;
            }
            // `hasGuard` -> `Guard` (the prefix is dropped only when it is really a prefix)
            let stripped = if name.len() > 3 && name[..3].eq_ignore_ascii_case("has") { &name[3..] } else { name.as_str() };
            bits |= keyword_bit(stripped);
        }
    }
    // The live client also exposes these abilities as gameplay tags.
    let mut tags: Vec<&str> = Vec::new();
    if let Some(Json::Array(list)) = entry.get("gameplayTags") {
        tags.extend(list.iter().filter_map(|t| t.as_str()));
    }
    if let Some(Json::Array(list)) = entry.get("raw").and_then(|r| r.get("extraHelpBubbleTypes")) {
        tags.extend(list.iter().filter_map(|t| t.as_str()));
    }
    for tag in tags {
        match tag {
            "ability.bond" => bits |= crate::state::kw::BOND,
            "ability.develop" => bits |= crate::state::kw::DEVELOP,
            _ => {}
        }
    }
    bits
}

impl CardDef {
    pub fn is_unit(&self) -> bool {
        self.kind.is_unit()
    }

    pub fn is_order(&self) -> bool {
        self.kind.is_order()
    }

    pub fn is_location(&self) -> bool {
        self.kind.is_location()
    }

    /// CardDef.cs:86
    pub fn is_on_board(&self) -> bool {
        self.kind.is_on_board()
    }

    /// The `IsWeatherCard` native has an empty body in the game's own C++, so the rule is reconstructed from the CDO:
    /// a weather card is the one drawn through a `BP_WeatherCard_*` visuals class (30 cards in cards_live.json).
    pub fn is_weather(&self) -> bool {
        match &self.raw {
            Json::Object(map) => map.values().any(|v| {
                v.as_str().map(|s| s.to_ascii_lowercase().contains("weathercard")).unwrap_or(false)
            }),
            _ => false,
        }
    }
}

#[derive(Default)]
pub struct CardDb {
    cards: Vec<CardDef>,
    by_id: HashMap<String, usize>,
    native_codes: HashMap<String, String>,
    native_code_aliases: HashMap<String, String>,
}

fn int_field(raw: &Json, key: &str) -> i32 {
    raw.get(key).and_then(|v| v.as_i64()).unwrap_or(0) as i32
}

impl CardDb {
    pub fn load(path: &Path) -> Result<CardDb, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        let mut db = Self::from_json(&text).map_err(|e| format!("{}: {}", path.display(), e))?;
        if let Some(root) = path.parent() {
            let codes_path = root.join("kismet_py_all").join("native_codes.json");
            if let Ok(codes_text) = std::fs::read_to_string(codes_path) {
                if let Ok(codes) = serde_json::from_str(&codes_text) {
                    db.set_native_codes(codes);
                }
            }
        }
        Ok(db)
    }

    pub fn set_native_codes(&mut self, codes: HashMap<String, String>) {
        self.native_code_aliases = codes
            .iter()
            .map(|(name, code)| (code.clone(), name.clone()))
            .collect();
        self.native_codes = codes;
    }

    pub fn add_native_code_aliases(&mut self, aliases: impl IntoIterator<Item = (String, String)>) {
        self.native_code_aliases.extend(aliases);
    }

    pub fn name_for_native_code(&self, code: &str) -> Option<&str> {
        self.native_code_aliases.get(code).map(String::as_str)
    }

    pub fn from_json(text: &str) -> Result<CardDb, String> {
        let json: Json = serde_json::from_str(text).map_err(|err| err.to_string())?;
        let entries: Vec<&Json> = match &json {
            Json::Array(items) => items.iter().collect(),
            Json::Object(map) => map.values().collect(),
            _ => return Err("cards_live.json must be an array or an object".to_string()),
        };

        let mut db = CardDb::default();
        for entry in entries {
            let id = entry.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if id.is_empty() {
                continue;
            }
            let empty = Json::Null;
            let raw = entry.get("raw").unwrap_or(&empty);
            let used_triggers: Vec<String> = entry
                .get("usedTriggers")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let def = CardDef {
                name: entry.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_string(),
                kind: CardType::parse(entry.get("type").and_then(|v| v.as_str()).unwrap_or("")),
                faction: entry.get("faction").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                card_set: entry.get("cardSet").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                attack: int_field(raw, "attack"),
                defense: int_field(raw, "defense"),
                kredits: int_field(raw, "kredits"),
                operation_cost: int_field(raw, "operationCost"),
                // core.py: `range` defaults to 1 when the CDO has no range field
                range: if raw.get("range").is_some() { int_field(raw, "range") } else { 1 },
                heavy_armor: int_field(raw, "heavyArmor"),
                cipher: int_field(raw, "cipher"),
                keywords: parse_keywords(entry),
                text: entry.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                used_triggers,
                rarity: match entry.get("rarity").and_then(|v| v.as_str()).unwrap_or("") {
                    "Uncommon" => 1,
                    "Rare" => 2,
                    "Elite" | "Unique" => 3,
                    "Legendary" => 4,
                    _ => 0,
                },
                // core.py:738-742: `spawnCardName` is `;`-separated, entries stripped, empties dropped
                spawn_card_names: entry
                    .get("spawnCardName")
                    .and_then(|v| v.as_str())
                    .map(|s| s.split(';').map(|part| part.trim().to_string()).filter(|part| !part.is_empty()).collect())
                    .unwrap_or_default(),
                // core.py:744-751: `chooseOneCards` is a list of card-name strings
                choose_one_cards: entry
                    .get("chooseOneCards")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str())
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    })
                    .unwrap_or_default(),
                veteran_upgrade_id: None,
                raw: raw.clone(),
                id,
            };
            db.by_id.insert(def.id.clone(), db.cards.len());
            db.cards.push(def);
        }
        if db.cards.is_empty() {
            return Err("no cards loaded".to_string());
        }
        // core.py:663-666: the veteran upgrade can only be resolved once the whole table exists
        for index in 0..db.cards.len() {
            let candidates = db.cards[index].spawn_card_names.clone();
            let own_id = db.cards[index].id.clone();
            let veteran = candidates
                .into_iter()
                .find(|name| name != &own_id && name.ends_with("_vet") && db.by_id.contains_key(name));
            db.cards[index].veteran_upgrade_id = veteran;
        }
        Ok(db)
    }

    pub fn get(&self, id: &str) -> Option<&CardDef> {
        self.by_id.get(id).map(|i| &self.cards[*i])
    }

    pub fn native_code(&self, id: &str) -> Option<&str> {
        self.native_codes.get(id).map(String::as_str)
    }

    /// `core.py:625-650` `CardDb.resolve`: id first, then the display name (case-insensitively). The normalised-token
    /// scan is reduced to a case-insensitive pass over id/name, which covers the same cards for the token spellings the
    /// blueprints pass.
    pub fn resolve(&self, token: &str) -> Option<&CardDef> {
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        if let Some(def) = self.get(token) {
            return Some(def);
        }
        let lower = token.to_ascii_lowercase();
        self.cards
            .iter()
            .find(|def| def.name.eq_ignore_ascii_case(&lower) || def.name.to_ascii_lowercase() == lower)
    }

    /// Position in `all()`, used to hand `obj_static` a deterministic negative `cardID` (it never collides with an
    /// engine instance id, which is > 0).
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn weather_count(&self) -> usize {
        self.cards.iter().filter(|c| c.is_weather()).count()
    }

    pub fn all(&self) -> &[CardDef] {
        &self.cards
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_printed_properties_and_flags() {
        let db = CardDb::from_json(r#"[{
            "id": "test_card", "type": "Infantry", "rarity": "Unique",
            "raw": {"attack": 2, "defense": 3, "operationCost": 1, "hasGuard": true},
            "usedTriggers": ["OnEndOfTurn"]
        }]"#).unwrap();
        let card = db.get("test_card").unwrap();
        assert_eq!(card.kind, CardType::Infantry);
        assert_eq!((card.attack, card.defense, card.operation_cost), (2, 3, 1));
        assert_eq!(client_rarity(card.rarity), 4);
        assert_eq!(card.used_triggers, ["OnEndOfTurn"]);
    }
}
