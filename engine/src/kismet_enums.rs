//! Native enums, copied from Flora's jmap (`jmap_enum`). Values are the
//! engine's numbers; add an enum here only from the jmap, never from a guess.

pub const E_CHANGE_TYPE: &[&str] = &[
    "tempBuffGive",
    "permBuff",
    "SetValue",
    "Suppress",
    "tempBuffRemove",
    "veteranSet",
    "customAdd",
    "customRemove",
    "combatModify",
    "notUsed",
];
pub const E_CARD_BUFF_TYPES: &[&str] = &[
    "attack",
    "defense",
    "kredit",
    "operationCost",
    "heavyArmor",
    "custom",
    "combat",
];
pub const E_CARD_LOCATION: &[&str] = &[
    "NotAvailable",
    "Deck_Left",
    "Deck_Right",
    "Hand_Left",
    "Hand_Right",
    "Board_HQLeft",
    "Board_HQRight",
    "Board_Frontline",
    "Discard",
    "Deck",
];
pub const E_ARE_THEY_EQUAL: &[&str] = &["Equal", "NotEqual"];

pub const EQUAL: i64 = 0;
pub const NOT_EQUAL: i64 = 1;

pub fn names(enum_name: &str) -> Option<&'static [&'static str]> {
    Some(match enum_name {
        "EChangeType" => E_CHANGE_TYPE,
        "ECardBuffTypes" => E_CARD_BUFF_TYPES,
        "ECardLocationEnum" => E_CARD_LOCATION,
        "EnumAreTheyEqual" => E_ARE_THEY_EQUAL,
        _ => return None,
    })
}

/// Enums that appear in card default objects as `"EName::value"` strings. Values
/// are Flora's jmap numbers (some names alias: CovertOps = CurrentExpansion = 17).
pub const E_TYPE: &[(&str, i64)] = &[
    ("NotAvailable", 0),
    ("location", 1),
    ("order", 2),
    ("tank", 3),
    ("fighter", 4),
    ("bomber", 5),
    ("infantry", 6),
    ("artillery", 7),
    ("antiair", 8),
    ("antitank", 9),
    ("tankdestroyer", 10),
    ("gotcha", 11),
    ("wildcard", 12),
];
pub const E_FACTION: &[(&str, i64)] = &[
    ("NotAvailable", 0),
    ("Germany", 1),
    ("Britain", 2),
    ("Japan", 3),
    ("Soviet", 4),
    ("USA", 5),
    ("France", 6),
    ("Italy", 7),
    ("Poland", 8),
    ("Finland", 9),
    ("Anzac", 10),
    ("Allies", 11),
    ("Neutral", 12),
];
pub const E_RARITY: &[(&str, i64)] = &[
    ("NotAvailable", 0),
    ("Common", 1),
    ("Uncommon", 2),
    ("Rare", 3),
    ("Unique", 4),
    ("Legendary", 5),
    ("ERarityEnum_MAX", 6),
];
pub const E_CARD_SET: &[(&str, i64)] = &[
    ("NotAvailable", 0),
    ("Basic", 1),
    ("Special", 2),
    ("OnlySpawnable", 3),
    ("Candidate", 4),
    ("Placeholder", 5),
    ("Expansion1", 6),
    ("Expansion2", 7),
    ("Expansion2019", 8),
    ("Campaign2020", 9),
    ("Breakthrough", 10),
    ("Wildcards", 11),
    ("Legions", 12),
    ("WorldAtWar", 13),
    ("Core", 14),
    ("BrothersInArms", 15),
    ("WinterWar", 16),
    ("CovertOps", 17),
    ("CurrentExpansion", 17),
    ("BloodAndIron", 18),
    ("NavalWarfare", 19),
    ("Homefront", 20),
    ("OceaniaStorm", 21),
    ("Reserved", 22),
];
pub const E_SIDE: &[(&str, i64)] = &[("NotAvailable", 0), ("left", 1), ("right", 2)];

pub mod ty {
    pub const LOCATION: i64 = 1;
    pub const ORDER: i64 = 2;
    pub const TANK: i64 = 3;
    pub const FIGHTER: i64 = 4;
    pub const BOMBER: i64 = 5;
    pub const INFANTRY: i64 = 6;
    pub const ARTILLERY: i64 = 7;
    pub const ANTIAIR: i64 = 8;
    pub const ANTITANK: i64 = 9;
    pub const TANKDESTROYER: i64 = 10;
    pub const GOTCHA: i64 = 11;
}

/// `"ETypeEnum::order"` -> 2. `None` if the enum is not in a table above.
pub fn parse(text: &str) -> Option<i64> {
    let (e, v) = text.split_once("::")?;
    let table = match e {
        "ETypeEnum" => E_TYPE,
        "EFactionEnum" => E_FACTION,
        "ERarityEnum" => E_RARITY,
        "ECardSetEnum" => E_CARD_SET,
        "ESideEnum" => E_SIDE,
        _ => return None,
    };
    table.iter().find(|(n, _)| *n == v).map(|(_, x)| *x)
}
