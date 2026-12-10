fn is_zero_i32(value: &i32) -> bool { *value == 0 }

use crate::ir::Binding;
use serde::{Deserialize, Serialize};

pub const RULES: &str = "subset-v0.14-coreprep2";
pub const RNG: &str = "kards-sim/5067a25321456e191ae4083ce098b8a2e49a31ca/core-v1";
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}
impl Side {
    pub fn other(self) -> Self {
        if self == Self::Left {
            Self::Right
        } else {
            Self::Left
        }
    }
    pub fn index(self) -> usize {
        if self == Self::Left {
            0
        } else {
            1
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Hq,
    Infantry,
    Tank,
    Order,
    Fighter,
    Bomber,
    Artillery,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Deck,
    Hand,
    Support,
    Front,
    Discard,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub cost: i32,
    pub operation_cost: i32,
    pub attack: i32,
    pub defense: i32,
    pub blitz: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_deployment: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<Vec<Binding>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub targeting: Option<crate::ir::Query>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combat: Option<Combat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auras: Option<Vec<crate::ir::Aura>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_code: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub targeting_optional: bool,
    #[serde(default,skip_serializing_if="usize_zero")]
    pub choose_one_count:usize,
    /// Per-branch targeting for Choose One. Null means that branch takes no target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choice_targets: Vec<Option<crate::ir::Query>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_targeting: Option<SecondTargeting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_requirement: Option<crate::ir::Condition>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub suppression_exceptions:Vec<crate::ir::Trigger>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub veteran_upgrade:Option<String>,
    /// 战役升级表：玩家选了对应编号后，开局时这张卡的数值/关键字被改写（见 `Core::with_campaign_upgrades`）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub campaign_upgrades: Vec<CampaignUpgrade>,
    /// Static gameplay tags (`subtype.navy`, `ability.forecast`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecondTargeting {
    pub query: crate::ir::Query,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub same_controller: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swap_control: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<crate::ir::Condition>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignUpgrade {
    pub id: i32,
    #[serde(default)] pub attack: i32,
    #[serde(default)] pub defense: i32,
    #[serde(default)] pub operation_cost: i32,
    #[serde(default)] pub kredit_cost: i32,
    #[serde(default)] pub set_attack: Option<i32>,
    #[serde(default)] pub set_defense: Option<i32>,
    #[serde(default)] pub set_operation_cost: Option<i32>,
    #[serde(default)] pub set_kredit_cost: Option<i32>,
    #[serde(default)] pub armor: Option<i32>,
    /// guard / ambush / blitz / fury / smokescreen
    #[serde(default)] pub add: Vec<String>,
    #[serde(default)] pub remove: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageBonus {
    pub kinds: Vec<Kind>,
    #[serde(default)]
    pub amount: i32,
    /// 伤害倍数（0 = 不倍增）
    #[serde(default)]
    pub factor: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attack_or_fight_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against_higher_attack: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against_blitz_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against_frontline_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub against_guard_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<i32>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combat {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undamaged_fury: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_first_enemy_play: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub enemy_target_fee: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub hq_damage_cap_per_turn: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reflect_headquarters_damage: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub enemy_damage_reduction: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub limits_orders_per_turn: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boost_friendly_single_combat_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adjacent_damage_reduction: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_generated_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_weather: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_by_operation_kredits: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_rightmost_hand: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_after_rain: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub veteran_allows_pinned_operations: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub caps_infantry_combat_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_blast_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redirects_enemy_attack_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_all_order_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_friendly_unit_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_strong_soviet_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starter_side_surcharge: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_sissi_hq_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub veteran_discounts_leftmost: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rookie_damage_floor: bool,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub discount_with_expensive_operations: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard_blitz_with_three_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gives_light_infantry_alpine: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_friendly_board: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub salvage_when_guarded: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_salvaged_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_damage_with_empty_frontline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocks_unit_repairs: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub combat_damage_cap: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub incoming_combat_factor: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_enemy_hand: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub discount_friendly_exiles: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_exiles: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_covert: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taxes_friendly_non_british: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_shermans: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_plans: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_friendly_unit_direct_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boosts_strong_friendly_ground_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prevents_friendly_hand_discard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free_operations_after_weather: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doubles_veteran_damage_with_navy: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub frontline_limit: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prevents_lethal_hq_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free_operations_after_exile: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub sets_friendly_hand_cost: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub hq_reduction_by_friendly_attack: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount_friendly_definition: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preferred_random_target: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spawn_copy_on_deck_discard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambush_attack_damage_bonus: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discounts_friendly_spitfires: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocks_high_attack_units: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_friendly_air: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lethal: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub ground_combat_damage_reduction: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mobilize: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard_without_mobilize: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hq_defense_bonus: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escorts_headquarters: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub armor_blocks_orders: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub also_tank: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_play: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boost_next_damage_order: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_retreat: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_be_suppressed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignores_attack_armor: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protect_headquarters_on_enemy_turn: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protect_headquarters_in_front: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protect_headquarters_on_own_turn: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reduce_headquarters_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_friendly_deployment: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub headquarters_damage_counter: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escorts_definition: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub excess_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub enemy_order_untargetable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_highest_bomber_attack: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discount_friendly_faction: Option<String>,
    #[serde(default, skip_serializing_if = "zero")]
    pub discount_enemy_frontline: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discount_when_friendly_unit_lost: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discard_to_support_from_enemy: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub damage_factor:Option<crate::ir::Number>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub damage_uses_defense: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub caps_unit_damage_at_printed_attack: bool,
    #[serde(default, skip_serializing_if = "crate::model::zero")]
    pub discount_with_hq_lead: i32,
    /// 对坦克造成的伤害倍数（原版 OnCardDealDamage_ModifyDamageDealt：目标是坦克时伤害 ×N）。0 = 无。
    #[serde(default,skip_serializing_if="zero")]
    pub tank_factor:i32,
    /// 对指定类型的目标额外 +N 伤害（OnCardDealDamage_ModifyDamageDealt：对步兵 +3、对空中单位 +2 等）。
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub damage_bonus:Vec<DamageBonus>,
    /// customName1 CanMoveAndAttackInTheSameTurn：行动后保留另一项行动（与坦克相同）。
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub move_and_attack:bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub cannot_move:bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restrictions_end_when_veteran: bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub cannot_attack:bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub covert:bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub countermeasure:bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub counter_after_play:bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocks_countermeasures: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub salvage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_be_salvaged: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shock: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_lose_shock: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub cipher: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grants_friendly_intel: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alpine: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_be_pinned: bool,
    #[serde(default)]
    pub fury: bool,
    #[serde(default)]
    pub smokescreen: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambush: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub immune: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub armor: i32,
    /// customName1 cantAttack:location ("Cannot attack the enemy HQ").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cannot_attack_hq: bool,
    /// OnOtherCardDealDamageAddDamage: friendly orders deal this much extra damage while this
    /// card is on the board (M6A1 SEIRAN).
    #[serde(default, skip_serializing_if = "zero")]
    pub order_damage: i32,
    /// OnBeforeOtherCardGainDefenseAfterAdd: a headquarters gaining defense takes that much
    /// damage instead (TYPE 89).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hq_gain_damages: bool,
    /// While in the support line: Guard / Ambush (TYPE 3 Chi-Nu).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub support_guard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub support_ambush: bool,
    /// customName1 cantBeAttackedBy:ground while in the support line (C6N SAIUN, F1M2 PETE).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub support_ground_immune: bool,
    /// OnAttemptedDiscard: a random discard puts the card on the support line instead (G4M1 BETTY).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub discard_to_support: bool,
    /// Costs `discount_cost` while the owner's HQ has at most `discount_hq_max` defense.
    #[serde(default, skip_serializing_if = "zero")]
    pub discount_cost: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub discount_hq_max: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub id: i32,
    pub definition: String,
    pub side: Side,
    pub zone: Zone,
    pub attack: i32,
    pub defense: i32,
    pub moves: i32,
    pub attacks: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<CardScript>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardScript {
    #[serde(default, skip_serializing_if = "zero")]
    pub played_intel_bonus: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub played_hand_edges: i32,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub played_kredit_cost: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub played_card_seen: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub remembered_targets: std::collections::BTreeMap<String, Vec<i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bond_override: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undamaged_fury_active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_owner: Option<Side>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controlled_unit: Option<(i32, Side, Zone)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pincer_ambush: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pincer_stat: Option<(i32, crate::ir::PairStat, i32)>,
    #[serde(default, skip_serializing_if = "zero")]
    pub pincer_armor: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pincer_lethal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_protection_partner: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub destruction_removed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temp_excess_damage: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_mobile: bool,
    #[serde(default, skip_serializing_if = "zero")]
    pub aura_operation: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ambush_removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobilize: Option<bool>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub campaign_upgrades:Vec<i32>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub veteran_definition:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub armor_base:Option<i32>,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub covert_revealed:bool,
    #[serde(default,skip_serializing_if="zero")]
    pub choose_one_index:i32,
    #[serde(default,skip_serializing_if="zero")]
    pub gotcha_activated:i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub abilities: Vec<GrantedAbility>,
    /// true forbids HQ attacks, false overrides the printed HQ restriction.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub hq_attack_rules: std::collections::BTreeMap<i32,bool>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub kredit_givers: std::collections::BTreeMap<i32,i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ambush_givers: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blitz_givers: Vec<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fury_givers: Vec<i32>,
    #[serde(default, skip_serializing_if = "zero")]
    pub attacks_made: i32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub damage_dealers: Vec<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salvaged: Option<Salvaged>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shock_spent: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub granted_shock: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub granted_blitz: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_defense: Option<i32>,
    pub suppressed: bool,
    pub attack_buff: i32,
    pub defense_buff: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub aura_attack: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_blitz: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_protected_from_ground: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_guard: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_allows_hq_attack: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aura_free_operations: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attack_givers: std::collections::BTreeMap<i32, i32>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub aura_attack_givers: std::collections::BTreeMap<i32, i32>,
    #[serde(default, skip_serializing_if = "zero")]
    pub operation_buff: i32,
    #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]
    pub operation_givers:std::collections::BTreeMap<i32,i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_base: Option<i32>,
    #[serde(default, skip_serializing_if = "zero")]
    pub kredit_buff: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kredit_base: Option<i32>,
    #[serde(default, skip_serializing_if = "zero")]
    pub temp_kredit: i32,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub memory: std::collections::BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "zero")]
    pub pinned_turns: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub revealed: bool,
    /// Revealed hand identity (cipher/intel); independent of smokescreen visibility.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card_seen: bool,
    /// Until-end-of-turn grants (AddAttackUntilEndOfTurn, GiveFury/GiveBlitz/GiveImmune with
    /// the order's end-of-turn removal, temporary operation cost); undone by `clear_temporary`.
    #[serde(default, skip_serializing_if = "zero")]
    pub temp_attack: i32,
    #[serde(default, skip_serializing_if = "zero")]
    pub temp_operation: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temp_fury: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temp_blitz: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub temp_immune: bool,
    /// customName1 CanMoveAndAttackInTheSameTurn (until end of turn).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub move_and_attack: bool,
    /// HONOR: destroyed at the end of its owner's turn unless suppressed first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub doomed: bool,
    /// GiveGuard granted by an effect (JADE DIVISION).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub granted_guard: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guard_givers: Vec<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard_removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub veteran_guard: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub smoke_givers: Vec<i32>,
    /// SENDAI REGIMENT: the removed enemy card, restored when this card leaves or is suppressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<(String, Side)>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantedAbility {pub giver:i32,pub key:String,pub bindings:Vec<crate::ir::Binding>}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Salvaged {
    pub faction: String,
    pub original_id: i32,
}
fn usize_zero(v:&usize)->bool {*v==0}
pub(crate) fn zero(v: &i32) -> bool {
    *v == 0
}
impl Card {
    pub fn board(&self) -> bool {
        matches!(self.zone, Zone::Support | Zone::Front)
    }
    pub fn suppressed(&self) -> bool {
        self.script.as_ref().is_some_and(|s| s.suppressed)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Player {
    pub kredits: i32,
    pub max_kredits: i32,
    pub fatigue: i32,
    pub deck: Vec<i32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RandomState {
    pub profile: String,
    pub seed: i32,
    pub s0: u64,
    pub s1: u64,
    pub raw_draws: u64,
}
impl RandomState {
    pub fn new(seed: i32) -> Self {
        let mut raw = headless_rng::State {
            s0: 0,
            s1: 0,
            draws: 0,
        };
        unsafe {
            headless_rng::hrng_init(seed, &mut raw);
        }
        Self {
            profile: RNG.into(),
            seed,
            s0: raw.s0,
            s1: raw.s1,
            raw_draws: raw.draws,
        }
    }
    pub fn validate(&self) -> Result<()> {
        if self.profile != RNG || self.s0 | self.s1 == 0 || self.raw_draws < 8 {
            Err("Invalid/incompatible random checkpoint".into())
        } else {
            Ok(())
        }
    }
    fn native(&self) -> headless_rng::State {
        headless_rng::State {
            s0: self.s0,
            s1: self.s1,
            draws: self.raw_draws,
        }
    }
    fn store(&mut self, s: headless_rng::State) {
        self.s0 = s.s0;
        self.s1 = s.s1;
        self.raw_draws = s.draws;
    }
    pub fn next(&mut self, n: i32) -> i32 {
        let mut s = self.native();
        let mut out = 0;
        unsafe {
            headless_rng::hrng_next(&mut s, n, &mut out);
        }
        self.store(s);
        out
    }
    pub fn range(&mut self, min: i32, max: i32) -> Result<i32> {
        self.validate()?;
        let mut s = self.native();
        let mut out = 0;
        let code = unsafe { headless_rng::hrng_range(&mut s, min, max, &mut out) };
        self.store(s);
        if code == 0 {
            Ok(out)
        } else {
            Err("Reference range overflow".into())
        }
    }
    pub fn shuffle(&mut self, ids: &mut [i32]) {
        for i in (1..ids.len()).rev() {
            let j = self.next((i + 1) as i32) as usize;
            ids.swap(i, j);
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub schema_version: i32,
    pub rules_version: String,
    pub catalog_hash: String,
    pub seed: i32,
    pub logic_random: Option<RandomState>,
    pub revision: i32,
    pub turn: i32,
    pub active: Side,
    pub outcome: Option<String>,
    pub players: [Player; 2],
    pub cards: Vec<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battle: Option<Battle>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Battle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_hq_defense: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_side: Option<Side>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_factions: Option<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ally_factions: Option<[String; 2]>,
    #[serde(default,skip_serializing_if="std::collections::BTreeMap::is_empty")]
    pub campaign_levels:std::collections::BTreeMap<String,i32>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub campaign:Option<CampaignState>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub gameplay_rules:Vec<GameplayRule>,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub start_game_ran:bool,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub end_game_ran:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub forced_outcome:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub pending_selection:Option<CardSelection>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub play_callbacks:Vec<DeferredPlayCallback>,
    #[serde(default,skip_serializing_if="crate::history::BattleHistory::is_empty")]
    pub history:crate::history::BattleHistory,
    #[serde(default,skip_serializing_if="std::ops::Not::not")]
    pub stop_further_card_actions:bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub cancel_order_remove:Option<i32>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub order_restrictions: std::collections::BTreeMap<i32,Side>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force_end_turn: bool,
    pub positions: std::collections::BTreeMap<i32, i32>,
    pub spawn_turn: i32,
    pub spawn_count: i32,
    pub delayed: Vec<Delayed>,
    pub client_random: Option<ClientRandom>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attacked_this_turn: Vec<i32>,
    /// Units that entered the board this turn (deployment sickness, for temporary Blitz).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entered_this_turn: Vec<i32>,
    /// Nations represented by visible friendly units when this turn started.
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub bond_factions: std::collections::BTreeSet<String>,
    /// A played card is waiting for the owner to pick a card in hand (selectTargetFromHand).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_hand: Option<PendingHand>,
    /// Automatic orders in the order they entered hand through a draw or creation.
    /// Older serialized battles reconstruct their pending orders from hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_play_queue: Option<std::collections::VecDeque<i32>>,
    /// A hand selection ran with no legal targets in the last engine action.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty_hand_selection: Option<i32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingHand {
    pub source: i32,
    pub chosen: Option<i32>,
    pub query: crate::ir::Query,
    pub effects: Vec<crate::ir::Effect>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm_empty: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delayed {
    pub due: i32,
    pub source: i32,
    pub effects: Vec<crate::ir::Effect>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientRandom {
    pub initial_seed: i32,
    pub seed: u32,
    pub draws: u64,
}
impl ClientRandom {
    /// UE GenericArray_ShuffleFromStream: one unburned range call per item, including the last.
    pub fn shuffle<T>(&mut self, items: &mut [T]) -> Result<()> {
        for i in 0..items.len() {
            let j = self.range(i as i32, items.len() as i32 - 1)? as usize;
            items.swap(i,j);
        }
        Ok(())
    }
    pub fn range(&mut self, min: i32, max: i32) -> Result<i32> {
        let mut value = 0;
        let code = unsafe {
            headless_rng::hrng_client_range(&mut self.seed, &mut self.draws, min, max, &mut value)
        };
        if code == 0 {
            Ok(value)
        } else {
            Err("Client RNG failure".into())
        }
    }
    pub fn card_index(&mut self, count: usize) -> Result<usize> {
        if count == 0 {
            return Err("Empty random query".into());
        }
        let burn = self.range(1, 10)?;
        for _ in 0..burn {
            self.range(0, 1)?;
        }
        Ok(self.range(0, count as i32 - 1)? as usize)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Deploy,
    Move,
    Attack,
    EndTurn,
    /// Answer to a pending hand-target prompt (wire action `HT`): `card_id` is the order that
    /// asked, `target_id` the chosen hand card.
    HandTarget,
    Select,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub side: Side,
    pub kind: ActionKind,
    #[serde(default)]
    pub card_id: i32,
    #[serde(default)]
    pub target_id: i32,
    #[serde(default, skip_serializing_if = "crate::model::zero")]
    pub second_target_id: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    #[serde(default = "one")]
    pub seed: i32,
    #[serde(default)]
    pub left_deck: Option<Vec<String>>,
    #[serde(default)]
    pub right_deck: Option<Vec<String>>,
    #[serde(default)]
    pub headquarters: Option<[String; 2]>,
    #[serde(default)]
    pub rng_profile: Option<String>,
    /// 战役策略（1..=3），供总部脚本使用；战役自测用。
    #[serde(default)]
    pub campaign_strategy: Option<i32>,
}
fn one() -> i32 {
    1
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub version: u32,
    pub id: String,
    pub cards: Vec<Definition>,
}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardSelection {pub pending:crate::selection::Pending,pub effects:Vec<crate::ir::Effect>,pub chosen:Option<i32>,#[serde(default,skip_serializing_if="Option::is_none")]pub resume:Option<EffectContext>}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectContext {
    pub source: i32,
    pub instigator: Option<i32>,
    pub giver: Option<i32>,
    pub selected_definition:Option<String>,
    pub repeated:bool,
    pub method:i32,
    pub old_location:i32,
    pub new_location:i32,
    pub move_reason:i32,
    pub combat_damage:bool,
    pub counter_damage:bool,
    pub dying:Vec<i32>,
    pub subject: Option<i32>,
    pub chosen: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_chosen: Option<i32>,
    pub bound: Option<i32>,
    pub created: Option<i32>,
    pub created_all: Vec<i32>,
    pub saved: Vec<i32>,
    pub amount: i32,
    pub event_side: Option<Side>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_side_override: Option<Side>,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum GameplayRestriction {NoStartDraw,NoStartSlot,NoOrders,NoDeployment,NoGroundAttack,NoHandDiscard}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameplayRule {pub source:i32,pub side:Side,pub restriction:GameplayRestriction}
impl Battle {pub fn restricted(&self,side:Side,restriction:GameplayRestriction)->bool {self.gameplay_rules.iter().any(|r|r.side==side&&r.restriction==restriction)}}
#[derive(Clone,Debug,Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignState {pub strategy:i32,pub objective_counter:i32,pub stars:std::collections::BTreeSet<i32>,pub star_status:std::collections::BTreeMap<i32,i32>,pub messages:Vec<String>}

#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeferredPlayCallback {pub holder:i32,pub played:i32,pub on:crate::ir::Trigger}
