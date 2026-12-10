use crate::model::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    StartGame,
    EndGame,
    Deploy,
    EnterPlay,
    StartTurn,
    BeforeStartTurn,
    EndTurn,
    AfterAttack,
    AttackStopped,
    SurvivedCombat,
    OtherSurvivedCombat,
    BeforeOtherDeployment,
    BeforeDealDamage,
    Damage,
    Death,
    BeforeOtherDeath,
    OtherDeath,
    DestructionTriggered,
    CountermeasureTriggered,
    Revealed,
    OtherRevealed,
    OtherForecasted,
    OtherDeveloped,
    LoseMobilize,
    BecomingVeteran,
    OtherBecomingVeteran,
    PincerReceived,
    SelectionCompleted,
    BeforeRepair,
    FullyRepaired,
    OtherFullyRepaired,
    OtherUnpinned,
    OtherPinned,
    BeforeRetreat,
    OtherRetreat,
    LocationMoved,
    OtherLocationMoved,
    OtherCovertSpawned,
    OtherConverted,
    OtherDamage,
    BeforeOtherGainDefense,
    OtherGainedDefense,
    GainedAttack,
    FrontlineChanged,
    SpawnHand,
    OtherSpawnHand,
    /// Another card was played from hand (original OnOtherCardPlayedFromHand).
    OtherPlayedFromHand,
    OtherCovertPlayedFromHand,
    /// Another card entered play from hand (original OnOtherCardEnterPlay, Method 1).
    OtherEnterPlay,
    /// Another card is about to be played from hand (OnBeforeOtherCardPlayedFromHand).
    BeforeOtherPlayedFromHand,
    /// This unit moved to the frontline (OnMoveToFrontline). Event amount is the Kredits paid.
    MoveToFrontline,
    /// Another unit moved to the frontline (OnOtherCardMoveToFrontline).
    OtherMoveToFrontline,
    /// This card was drawn into the hand (OnCardDrawnFromDeck). Event amount is 1 for the start-of-turn draw.
    Drawn,
    /// Another card was drawn into the hand (OnOtherCardDrawnFromDeck).
    OtherDrawn,
    /// The card is about to leave the board (original OnLeaveBoardOrOwner): it is still in play.
    LeaveBoard,
    /// Another card is about to leave the board (OnOtherCardLeaveBoardOrOwner).
    OtherLeaveBoard,
    /// The card has left the board (OnAfterLeaveBoard).
    AfterLeaveBoard,
    /// Another card has left the board (OnAfterOtherCardLeaveBoardOrOwner).
    AfterOtherLeaveBoard,
    /// Before an attack's damage is applied: source = attacker, subject = defender.
    BeforeAttack,
    BeforeFight,
    /// The source card took damage (OnReceiveDamage): source = victim, subject = dealer.
    Damaged,
    /// Another card is about to attack: source = subject = the attacker.
    OtherBeforeAttack,
    OtherAfterAttack,
    OtherOperationSpent,
    OperationPaid,
    OperationCompleted,
    /// GainKreditSlot/LoseKreditSlot callbacks (ordinary resource assignment does not fire this).
    ExtraSlot,
    Suppressed,
    OtherSuppressed,
    Reset,
    OtherReset,
    DeckChanged,
    DeckShuffled,
    MovedHandToDeck,
    OtherMovedHandToDeck,
    Intel,
    AbilitiesChanged,
    OtherLoseSmokescreen,
    OperationChanged,
    OtherOperationChanged,
    OtherOperationBuffsReset,
    AfterDestroyed,
    OtherCreatedAltered,
    OtherSalvaged,
    /// A card was discarded: source = the discarded card, subject = the discarding card.
    Discarded,
    /// A card was discarded: source = subject = the discarded card.
    OtherDiscarded,
    /// After an attack, on the defender: source = defender, subject = attacker.
    AfterDefend,
    /// Before damage is applied, on the defender being attacked: source = defender, subject = attacker
    /// (original OnOtherCardAttacks with defenderCard == this card).
    BeforeDefend,
    AttackSwitchTarget,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub on: Trigger,
    pub effects: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_in: Option<Area>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_side: Option<RelativeSide>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aura {
    pub target: Target,
    pub attack: Number,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attack_per_target: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub triggers_attack_gain: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blitz: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mobile: bool,
    #[serde(default, skip_serializing_if = "crate::model::zero")]
    pub operation: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub source_in_front: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub veteran_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_min_attack: Option<i32>,
    #[serde(default, skip_serializing_if = "crate::model::zero")]
    pub armor: i32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_hq_attack: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<Condition>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub protects_against_ground: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelativeSide {
    Friendly,
    Enemy,
    Any,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    Board,
    Hand,
    Deck,
    Support,
    Front,
    Discard,
    /// Any zone (cards the original checks without looking at location).
    Any,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub any_of: Vec<Query>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bond: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub different_faction_from: Option<Box<Target>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub suppressible_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub capturable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_pincer: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deck_order: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub registration_order: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub entered_play_this_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_omen: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deck_top_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_top_limit: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_card_id: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub infantry_or_tank: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub friendly_frontline_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blitz: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retreatable_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub damaged_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undamaged_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_destruction: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub destroyed_on_turn:Option<Box<Number>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub destroyed_by_source: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub alpine:Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobilized: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_defense: Option<i32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub untargeted_deployment: bool,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub min_adjacent_units:Option<usize>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub shock:Option<bool>,
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub unrevealed_covert:Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub covert_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salvaged: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_seen: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinnable_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned_or_suppressed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_stats: Option<i32>,
    pub side: RelativeSide,
    pub area: Area,
    #[serde(default)]
    pub units_only: bool,
    #[serde(default)]
    pub exclude_source: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<Kind>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_attack: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub even_cost: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exile: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intel: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_armor: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjacent_to: Option<Box<Target>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub air_only: bool,
    /// Faction differs from this one (a card without a faction matches).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_faction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_attack: Option<i32>,
    /// Land units only: units that are not aircraft (inferred reading of IsGroundUnit).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ground_only: bool,
    /// Cards that have the Guard keyword.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guard_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub countermeasure: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_guard: bool,
    /// Gameplay tag, hierarchical: `subtype.navy` matches `subtype`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub without_tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_total_cost: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_combat_keywords: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_combat_keywords: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub veteran: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_advance: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub original_side_active: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active_countermeasure: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inactive_countermeasure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_granted_ability: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambush: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fury: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smokescreen: Option<bool>,
    /// The query only selects anything while the active side's hand holds a card matching this
    /// (CanPlayFromHand: "must have an air unit in hand").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand_required: Option<Box<Query>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation_cost: Option<i32>,
    /// Printed rarity, supplied from the original CDO as a rarity.* metadata tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_attack_expr: Option<Box<Number>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_defense_expr: Option<Box<Number>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_definition_as: Option<Box<Target>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ignore_end_of_turn_variant: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attacked_this_turn: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_in_deck: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extreme_cost: Option<CostExtreme>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_of: Option<BoardAnchor>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rightmost_hand: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub played_card_seen: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub printed_cost_extreme: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub same_faction_as_bound: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude_chosen: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute_side: Option<Side>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hand_order: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<StaticReplacement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticReplacement {
    pub pool: Vec<String>,
    pub cost_delta: i32,
    /// When absent, use the sacrificed unit's current faction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faction: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostExtreme { Cheapest, Costliest }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoardAnchor { Source, Subject }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    Source,
    PincerPartner,
    Instigator,
    Giver,
    First {query:Query},
    List { targets: Vec<Target> },
    Neighbors { target: Box<Target>, #[serde(default)] include_self: bool },
    Subject,
    Chosen,
    SecondChosen,
    Bound,
    Created,
    CreatedAll,
    Saved,
    Remembered { key: String },
    /// Resolve an original card ID stored in custom memory; missing IDs select nothing.
    Id { value: Box<Number> },
    All { query: Query },
    /// Friendly unit destruction events, in the order they occurred this turn.
    DestroyedThisTurn { faction: String },
    LastDestroyedUnit,
    FriendlyUnitsDestroyedSince { turn: Box<Number> },
    Sample { query: Query, count: usize,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] direct_stream: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] skip_single: bool },
    Random { query: Query },
    Strongest { query: Query },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    Constant(i32),
    Expression(Expression),
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "expr", rename_all = "snake_case", deny_unknown_fields)]
pub enum Expression {
    CampaignStrategy,
    CampaignObjective,
    /// 己/敌方在场单位里互不相同的非坦克兵种数（步兵/炮兵/战斗机/轰炸机）。
    DistinctKinds {side:RelativeSide, #[serde(default)] include_tanks: bool},
    DestroyedCount {side:RelativeSide, #[serde(default)] faction:Option<String>},
    CampaignLevel,
    HasCampaignUpgrade {id:i32},
    ActiveSide {side:RelativeSide},
    TotalSlotsLost {side:RelativeSide},
    HqDamageThisTurn {side:RelativeSide},
    PlayedCount {
        side: RelativeSide,
        #[serde(default)] definition: Option<String>,
        #[serde(default)] tag: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] kind: Option<Kind>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] units_only: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")] without_tag: Option<String>,
        #[serde(default)] this_turn: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")] faction: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")] turn_offset: Option<i32>,
    },
    CountermeasureActive {target:Box<Target>},
    Count {
        query: Query,
    },
    HighestAttack { query: Query },
    DistinctDefinitions { query: Query },
    StartingHqDefense { side: RelativeSide },
    Attack {
        target: Box<Target>,
    },
    CombatKeywordCount { target: Box<Target> },
    BaseAttack { target: Box<Target> },
    PrintedAttack { target: Box<Target> },
    AttacksMade { target: Box<Target> },
    Defense {
        target: Box<Target>,
    },
    MaxDefense { target: Box<Target> },
    Position { target: Box<Target> },
    PlayedHandEdge { target: Box<Target>, right: bool },
    PlayedKreditCost { target: Box<Target> },
    Operation {
        target: Box<Target>,
    },
    Shock { target: Box<Target> },
    CardId { target: Box<Target> },
    KreditCost { target: Box<Target> },
    TotalKreditCost { target: Box<Target> },
    Kredits { side: RelativeSide },
    Memory { target: Box<Target>, key: String },
    Slots {
        side: RelativeSide,
    },
    OperationKredits { side: RelativeSide },
    EventAmount,
    Turn,
    Revision,
    SelfAlsoDestroyed,
    TriggeredAgain,
    ChooseOne,
    EventMethod,
    EventOldLocation,
    EventNewLocation,
    EventMoveReason,
    EventCombatDamage,
    EventCounterDamage,
    IsVeteran {target:Box<Target>},
    Add {
        left: Box<Number>,
        right: Box<Number>,
    },
    Multiply {
        left: Box<Number>,
        right: Box<Number>,
    },
    Divide { left: Box<Number>, right: Box<Number> },
    Subtract {
        left: Box<Number>,
        right: Box<Number>,
    },
    Maximum {
        left: Box<Number>,
        right: Box<Number>,
    },
    IfLess {
        left: Box<Number>,
        right: Box<Number>,
        yes: Box<Number>,
        no: Box<Number>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "test", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    MainFaction { faction: String },
    AllyFaction { faction: String },
    HasAbility {target:Target,key:String,#[serde(default)] own_source:bool},
    Any {
        query: Query,
    },
    Exists {
        target: Target,
    },
    LessOrEqual {
        left: Number,
        right: Number,
    },
    Not {
        condition: Box<Condition>,
    },
    And {
        conditions: Vec<Condition>,
    },
    SubjectMatches {
        query: Query,
    },
    /// Any card the target resolves to is among the cards the query selects
    /// (e.g. "the chosen target is a tank").
    Matches {
        target: Target,
        query: Query,
    },
    FrontlineOwned,
    FrontlineHasSpace,
    Pinned {
        target: Target,
    },
    Smokescreen {
        target: Target,
    },
    EventSide { side: RelativeSide },
    MemoryExists { target: Target, key: String },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    GameplayRule {side:RelativeSide,restriction:GameplayRestriction,enabled:bool},
    EndMatch {winner:RelativeSide},
    CampaignObjective {amount:Number},
    CampaignStar {id:i32,#[serde(default)] status:Option<i32>},
    CampaignMessage {text:String,#[serde(default)] once:bool},
    SampleCards {pool:Vec<String>,count:usize,#[serde(default)] is_effect:bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] include_spawnable:bool,
        #[serde(default, skip_serializing_if = "Option::is_none")] accumulated_pool:Option<String>,
        effects:Vec<Effect>},
    GiveRandomCombatKeyword {target:Target},
    FreshCopy {from:Target,side:RelativeSide,zone:Zone,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] to_original_owner: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] give_blitz: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")] position: Option<Number>},
    Convert {target:Target,card:String,#[serde(default)] copy_from:Option<Target>,#[serde(default)] skip_trigger:bool},
    RandomBranch {branches:Vec<Vec<Effect>>, #[serde(default, skip_serializing_if = "std::ops::Not::not")] direct_stream: bool},
    CampaignLevel {amount:Number,#[serde(default)] set:bool},
    SourcedOperationCost {target:Target,amount:Number,#[serde(default)] remove:bool},
    SourcedAttack {target:Target,amount:Number,#[serde(default)] remove:bool},
    ChangePin {target:Target,amount:Number},
    GrantArmor { target: Target, amount: Number },
    GrantMobilize { target: Target },
    StripProtection { target: Target, #[serde(default)] smoke_only: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] preserve_guard: bool },
    StripPatrolKeywords { target: Target },
    RemoveDestruction { target: Target },
    ReplaceFromStaticPool { target: Target, replacement: StaticReplacement,
        #[serde(default)] give_blitz: bool },
    SpawnStaticCostCombination { pool: Vec<String>, combinations: Vec<StaticCostCombinations> },
    SpawnStaticAttackPair { pool: Vec<String>, total: i32 },
    SpawnStaticChoices { pools: Vec<Vec<String>>, count: Number,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] place_beside_headquarters: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] damage_headquarters: bool },
    RadarAlert { pool: Vec<String>, target: Target },
    PairPinProtection { partner: Target },
    PairStat { partner: Target, stat: PairStat, amount: i32 },
    GrantTemporaryExcess { target: Target },
    AdvanceUnits { target: Target, #[serde(default)] forced: bool },
    RecordDamageDealer { #[serde(default)] reset: bool, #[serde(default)] remove: bool },
    DamageRecordedDealers { amount: Number },
    CopyLastDestroyedGroundUnit,
    RecoverLastDestroyedUnit,
    DiscardTopEvenOperation { count: i32 },
    ReplaceBoardUnits { card: String },
    RecruitDeckInfantry,
    DeployFromHandFree { target: Target },
    ConvertRandomSameCost { target: Target, pool: Vec<String> },
    RollReinforcement { target: Target },
    RepeatDeployment { target: Target },
    DevelopFromDeck { count: usize },
    SampleDeck { side: RelativeSide, count: usize, effects: Vec<Effect> },
    DiscardThenDrawHigher { target: Target },
    SwapHandUnit { target: Target },
    Firebomb { target: Target },
    RedirectedDamage { target: Target, amount: Number },
    PeekDeck { count: usize, #[serde(default)] units_only: bool, #[serde(default)] free_with_blitz: bool },
    ResolveDeckPeek { count: usize, #[serde(default)] units_only: bool, #[serde(default)] free_with_blitz: bool },
    SabotageHand { count: usize, #[serde(default, skip_serializing_if = "Option::is_none")] replacement: Option<String> },
    ResolveSabotage,
    ResolveHandConversion { card: String },
    MarkHandSeen { target: Target },
    MakeVeteran {target:Target},
    SpawnVeteranBeside,
    SwapControl { first: Target, second: Target },
    MusterCopy { target: Target, side: RelativeSide },
    CancelCardEffect,
    TakeControl { target: Target, #[serde(default)] temporary: bool },
    ReleaseControl { #[serde(default)] to_hand: bool },
    DrawCards {target:Target,#[serde(default)] seen:bool},
    DrawEnemyTop,
    DiscardCards {target:Target},
    DiscardDeckCards {target:Target},
    /// Retreat to support, to hand, or to discard when both rows are full.
    Retreat {target:Target},
    ReturnToHand {target:Target},
    ResetOperations {target:Target},
    /// 失去守护（保持到卡牌离场/被重置）。
    LoseGuard {target:Target},
    MoveCard {target:Target,zone:Zone,#[serde(default)] reset:bool,#[serde(default)] top:bool},
    MoveToTopOfDeck { target: Target },
    MoveToLeftOfHand { target: Target },
    Reveal {target:Target},
    ForecastCompleted {target:Target},
    QueueSelectionCompleted,
    QueueDeployment,
    EventReply {value:Number},
    NewCombatDefender {target:Target},
    SelectCard {#[serde(default)] pool:Vec<String>,#[serde(default)] query:Option<Query>,#[serde(default)] is_effect:bool,effects:Vec<Effect>},
    SelectFromGroups { groups: Vec<Vec<String>>, effects: Vec<Effect> },
    CreateSelected {side:RelativeSide,zone:Zone},
    TriggerDestruction {target:Target},
    BorrowDestruction {target:Target},
    PassDestruction { pool: Vec<String> },
    ActivateCountermeasure {target:Target},
    TriggerCountermeasure {target:Target,#[serde(default)] stop_further_actions:bool,#[serde(default)] skip_discarding_order:bool,#[serde(default)] instigator:Option<Target>},
    GrantAbility {target:Target,key:String,bindings:Vec<Binding>},
    RemoveAbility {target:Target,key:String},
    /// Set/remove this source's rule. null removes, true forbids, false permits HQ attacks.
    HqAttackRule { target:Target, enabled:Option<bool> },
    /// Add/remove only this source's side-wide restriction on deploying orders.
    RestrictOrders { side:RelativeSide, enabled:bool },
    SourcedKreditCost { target:Target, amount:Number, #[serde(default)] remove:bool },
    Keyword { target: Target, keyword: Keyword, enabled: bool },
    DiscardTop { side: RelativeSide, count: Number },
    NativeStat {
        target: Target,
        stat: Stat,
        /// Evaluated once before the targets are changed; must come out as 0..=10000.
        amount: Number,
    },
    /// Until-end-of-turn grants on board units; everything is undone when the turn ends.
    Temporary {
        target: Target,
        #[serde(default)]
        attack: i32,
        #[serde(default)]
        operation: i32,
        #[serde(default)]
        fury: bool,
        #[serde(default)]
        blitz: bool,
        #[serde(default)]
        immune: bool,
        #[serde(default)]
        move_and_attack: bool,
        /// Skip targets that already carry an attack grant (isBuffedByCard).
        #[serde(default)]
        once: bool,
    },
    /// selectTargetFromHand: pause until the owner picks a card in hand matching `query`; then
    /// run `effects` with the pick available as the `saved` target.
    HandTarget {
        query: Query,
        effects: Vec<Effect>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirm_empty: bool,
    },
    /// Discard the target hand cards (fires the discard hooks).
    Discard {
        target: Target,
    },
    /// GetAllActiveStaticCards + GetRandomCard + spawn: a random catalog card (sorted by id like the
    /// original's sort by name) matching the filters. Reserved cards are only reachable from a
    /// source card that is itself tagged "reserved"; cards tagged "only_spawnable" are never picked.
    CreateRandom {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        muster: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        give_blitz: bool,
        side: RelativeSide,
        zone: Zone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        faction: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<Kind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_cost: Option<i32>,
        #[serde(default)]
        units_only: bool,
        /// Exact, upstream-sorted static pool exported from the installed client. Never truncate
        /// this list to implemented cards: its cardinality and order are part of the RNG contract.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pool: Option<Vec<String>>,
    },
    /// Destroy the target at the end of its owner's turn (HONOR).
    Doom {
        target: Target,
    },
    GrantGuard {
        target: Target,
    },
    GrantBlitz {
        target: Target,
    },
    GrantShock { target: Target },
    SetBond { target: Target, enabled: bool },
    GrantSmokescreen { target: Target },
    Salvage { target: Target },
    /// RemoveCardFromBoard on the first target, remembered on the source card (SENDAI REGIMENT).
    RemoveHeld {
        target: Target,
    },
    /// Put the remembered card back on its owner's support line.
    RestoreHeld,
    /// ChangeAttack/ChangeDefense with EChangeType::SetValue: the stat becomes `value`.
    SetStat {
        target: Target,
        stat: Stat,
        value: Number,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        keep_attack_buffs: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        set_maximum: bool,
    },
    Damage {
        target: Target,
        amount: Number,
    },
    /// Both units calculate damage before either unit takes its hit. A fight does not spend an attack.
    Fight { target: Target },
    FightAs { dealer: Target, target: Target, #[serde(default, skip_serializing_if = "std::ops::Not::not")] allow_friendly: bool },
    FightRandomInSequence { dealer: Target, query: Query },
    StealToDeck { target: Target },
    Heal {
        target: Target,
        amount: Number,
    },
    Destroy {
        target: Target,
    },
    /// RemoveCardFromBoard: leave-board hooks, but no destruction effects.
    Remove {
        target: Target,
    },
    Modify {
        target: Target,
        attack: Number,
        defense: Number,
    },
    Draw {
        side: RelativeSide,
        count: Number,
    },
    /// Draw one top card, resolve its draw reactions, then discard that same instance if in hand.
    CycleTop {
        side: RelativeSide,
    },
    DiscardRandom {
        side: RelativeSide,
        count: Number,
        /// Only cards of this type are candidates (e.g. a random bomber from hand).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<Kind>,
    },
    Create {
        card: String,
        side: RelativeSide,
        zone: Zone,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<Number>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        give_blitz: bool,
        /// Call to Arms muster enters play with the client's separate entry method.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        muster: bool,
    },
    /// SpawnCardInDeckBySide: `count` copies go to the top of the deck (or the bottom, or a
    /// random position), then the deck is optionally shuffled.
    CreateInDeck {
        card: String,
        side: RelativeSide,
        count: Number,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bottom: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shuffle: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        random_position: bool,
    },
    CopyToOwnerDeck { target: Target, count: Number },
    DestroyAndPurgeCopies { target: Target },
    Suppress {
        target: Target,
    },
    Kredits {
        side: RelativeSide,
        amount: Number,
    },
    Slots {
        side: RelativeSide,
        amount: Number,
    },
    ExtraSlot { side: RelativeSide, gain: bool },
    ForceEndTurn,
    Reset { target: Target },
    /// Exact hand-to-owner-deck path; board returns require distinct leave-board metadata.
    HandToDeck {
        target: Target,
        #[serde(default)] random_position: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")] allow_created_discard: bool,
    },
    BoardToOwnerDeck { target: Target, #[serde(default)] from_discard: bool },
    ShuffleDeck { side: RelativeSide },
    Cipher { side: RelativeSide, count: Number },
    /// Integer custom fields. A null value deletes the key; absence and zero remain distinct.
    Memory { target: Target, key: String, value: Option<Number> },
    RememberTargets { key: String, target: Option<Target> },
    KreditCost {
        target: Target,
        amount: Number,
        #[serde(default)]
        set: bool,
        #[serde(default)]
        temporary: bool,
    },
    If {
        condition: Condition,
        then: Vec<Effect>,
        #[serde(default)]
        otherwise: Vec<Effect>,
    },
    ForEach {
        query: Query,
        effects: Vec<Effect>,
    },
    Repeat {
        count: Number,
        effects: Vec<Effect>,
    },
    Schedule {
        turns: i32,
        effects: Vec<Effect>,
    },
    OperationCost {
        target: Target,
        amount: Number,
        #[serde(default)]
        temporary: bool,
    },
    /// Native SetValue writes the printed operation cost, not an additive buff.
    OperationBase { target: Target, value: Number },
    DrawSelected {
        query: Query,
        count: i32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        seen: bool,
    },
    PlayFree {
        target: Target,
        zone: Zone,
    },
    Pin {
        target: Target,
    },
    DamageAs { dealer: Target, target: Target, amount: Number },
    ScatterDamage { target: Target, count: usize },
    RepeatDamageOnDeath { query: Query, amount: i32 },
    DiscardThenCreate { card: String, operation_cost: i32 },
    RemoveHighestCost { side: RelativeSide },
    DeployRandomHandPinned,
    DeployHighestHandUnits,
    RearrangeEnemyBoard,
    SwapBoardPositions { target: Target, #[serde(default, skip_serializing_if = "Option::is_none")] first: Option<Target> },
    Unpin {
        target: Target,
    },
    Bind {
        target: Target,
        effects: Vec<Effect>,
    },
    /// Snapshot an explicit target list and execute each body with that card bound.
    ForTargets { target: Target, effects: Vec<Effect> },
    Capture {
        target: Target,
        effects: Vec<Effect>,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StaticCostCombinations {
    pub slots: i32,
    pub choices: Vec<[i32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keyword { Ambush, Blitz, Fury }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PairStat { Attack, Operation, Armor, Ambush, Blitz, Lethal, Link, ReturnToDeck, TargetFee, RedirectDamage }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stat {
    Attack,
    Defense,
}

pub fn validate_effects(effects: &[Effect], depth: usize, nodes: &mut usize) -> Result<()> {
    if depth > 24 {
        return Err("Effect graph nesting exceeds 24".into());
    }
    for e in effects {
        *nodes += 1;
        if *nodes > 4096 {
            return Err("Effect graph exceeds 4096 nodes".into());
        }
        match e {
            Effect::SampleCards {effects,..} | Effect::SampleDeck { effects, .. } => validate_effects(effects,depth+1,nodes)?,
            Effect::RandomBranch {branches,..}=>{if branches.is_empty() || branches.len()>200 {return Err("Random branch count must be 1..200".into());}for branch in branches {validate_effects(branch,depth+1,nodes)?;}},
            Effect::SelectCard {effects,..} | Effect::SelectFromGroups {effects,..} => validate_effects(effects,depth+1,nodes)?,
            Effect::GrantAbility {bindings,..} => {for b in bindings {validate_effects(&b.effects,depth+1,nodes)?;}},
            Effect::Create { zone: Zone::Hand, muster: true, .. } => {
                return Err("Muster requires a board destination".into());
            }
            Effect::Create {
                zone: Zone::Hand,
                give_blitz: true,
                ..
            } => return Err("GiveBlitz on creation requires a board destination".into()),
            Effect::NativeStat {
                amount: Number::Constant(amount),
                ..
            } if !(0..=10000).contains(amount) => {
                return Err("Native additive stat amount must be 0..10000".into())
            }
            Effect::If {
                then, otherwise, ..
            } => {
                validate_effects(then, depth + 1, nodes)?;
                validate_effects(otherwise, depth + 1, nodes)?;
            }
            Effect::ForEach { effects, .. }
            | Effect::Repeat { effects, .. }
            | Effect::Bind { effects, .. }
            | Effect::ForTargets { effects, .. }
            | Effect::Capture { effects, .. } => validate_effects(effects, depth + 1, nodes)?,
            Effect::Schedule { turns, effects } => {
                if !(1..=200).contains(turns) {
                    return Err("Schedule delay must be 1..200".into());
                }
                validate_effects(effects, depth + 1, nodes)?;
            }
            Effect::DrawSelected { count, .. } if !(0..=200).contains(count) => {
                return Err("Selected draw count exceeds 200".into())
            }
            Effect::PlayFree { zone, .. } if !matches!(zone, Zone::Support | Zone::Front) => {
                return Err("Free play supports support/front".into())
            }
            Effect::Create {
                side: RelativeSide::Any,
                ..
            }
            | Effect::CreateInDeck {
                side: RelativeSide::Any,
                ..
            }
            | Effect::Draw {
                side: RelativeSide::Any,
                ..
            }
            | Effect::CycleTop { side: RelativeSide::Any }
            | Effect::DiscardRandom {
                side: RelativeSide::Any,
                ..
            }
            | Effect::Kredits {
                side: RelativeSide::Any,
                ..
            }
            | Effect::Slots {
                side: RelativeSide::Any,
                ..
            } => return Err("Operation requires friendly or enemy side".into()),
            Effect::Create { zone, .. }
                if !matches!(zone, Zone::Hand | Zone::Support | Zone::Front) =>
            {
                return Err("Create supports hand/support/front".into())
            }
            _ => {}
        }
    }
    Ok(())
}
