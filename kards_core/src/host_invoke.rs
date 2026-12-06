//! The engine host's object graph and its action entry points: the Rust port of `EngineHostBase`
//! (`upstream/Tools/PythonHeadless/kismet/sim/host_base.py`).
//!
//! Python's host owns the singleton blueprint objects (`BP_CardFunctions_C`, `BP_GameState_Battle_C`, `BP_Logic_C`, ...)
//! and the variables the shared blueprints read (`GameStateRef`, `DeckCardIDs_*`, `AllCardsInBattle`, `mySide`, ...).
//! The engine's action handlers (`kismet/sim/engine.py`: `begin_turn`(860), `end_turn`(871), `apply`(538),
//! `do_play_card`(612), `do_attack`(630), `do_move`(649)) call `host.invoke_*`; those entries run the *original*
//! blueprint functions, which dispatch their own triggers and mutate the game state. This module is that layer:
//! [`HostObjects`] builds the graph (`host_base.py:296-440`) and [`HostObjects::invoke_start_turn`] & co. call the
//! blueprint entries with the same arguments/out-parameter handling as the Python host.
//!
//! ## Graceful degradation (why the session can keep its engine-level path)
//!
//! The emitted program may still contain stubs (a function emitted as `I RET -`, i.e. `code.len() <= 1`) while the
//! transpiler/primitives work is in flight. [`blueprint_ready`] tells the session whether an entry is executable; when
//! it is not, `session.rs` keeps its engine-level path, so the replay baseline stays reproducible and the same wiring
//! switches onto the real blueprints as soon as a re-emit unlocks them.
//!
//! ## Value conventions (shared with `prims.rs` and the IR)
//!
//! * Unreal object/variable names are case-insensitive: a host write goes to *every* spelling the program's string
//!   table contains (`cardID` and `CardID` both exist in `full_match.kir`). The arena keys variables by `StrId`, so a
//!   write that only used one spelling would be invisible to a blueprint that spells it differently.
//! * Strings created at run time use the arena's dynamic table (`program.strings.len() + index`), the convention
//!   `prims.rs::text_of` resolves (the host has to install `arena.string_sink`, which [`HostObjects::install`] does).
//! * A map is a list of `[key, value]` pair lists (see the `prims.rs` map/set section); `AllCardsInBattle` follows it.
//!
//! ## ActionValue marshalling
//!
//! `BP_OnlineMatch.ReceiveActionEndTurn` / `OpponentActionsPlayCard` / `ReceiveActionPlayCardFromHand` take an
//! `ActionValue` struct array (Python's list of `{'name': ..., 'text'/'value': ...}` dicts). The emitter's struct
//! representation (task-5, `EX_StructMemberContext`) is a **list of `[key, value]` pair lists** — the same shape the
//! IR uses for maps (`prims.rs`) — and the host fills it from [`ActionVerbose`] with
//! [`HostObjects::action_value_int`] / [`HostObjects::action_value_text`]. The array is a by-reference out parameter
//! (`_ValueRef` in the Python host), so the call uses
//! [`Vm::call_blueprint_with_outs_init`] to seed the callee's out local before it runs.

use std::collections::{HashMap, HashSet};

use crate::ir::FuncId;
use crate::state::{CardState, Loc, Side};
use crate::value::{Obj, ObjId, StrId, Value};
use crate::vm::Vm;

/// `Rules.max_kredits` (`kismet/sim/core.py:1014`): `BP_Logic`'s `MaxKreditsConst` class default.
pub const MAX_KREDITS: i32 = 12;

/// `Rules.max_cards_per_row` (`kismet/sim/core.py:1012`): a row holds at most five cards.
pub const MAX_CARDS_PER_ROW: usize = 5;

/// The synthetic HQ mirror ids (`host_base.py:244-245`): they cannot clash with engine instance ids (positive) or the
/// static card objects (negative).
pub const HQ_LEFT_ID: i32 = 7_000_001;
pub const HQ_RIGHT_ID: i32 = 7_000_002;

// ------------------------------------------------------------------------------------------------------------------
// entry lookup / calling
// ------------------------------------------------------------------------------------------------------------------

/// Resolve a qualified blueprint entry (`<module>.<function>`) to its function id.
///
/// Unreal names are case-insensitive (the Python host's `_find` falls back to a lower-case index), so an exact match is
/// tried first and then a case-insensitive scan.
pub fn resolve_entry(vm: &Vm, qualified: &str) -> Option<FuncId> {
    if let Some(fid) = vm.program.func_by_name(qualified) {
        return Some(fid);
    }
    let fid = vm.program.names.iter().position(|name| name.eq_ignore_ascii_case(qualified))?;
    Some(fid as FuncId)
}

/// Whether the program defines `<module>.<function>` at all (executable or stub).
pub fn entry_exists(vm: &Vm, module: &str, function: &str) -> bool {
    resolve_entry(vm, &format!("{}.{}", module, function)).is_some()
}

/// Whether the blueprint function behind a qualified entry is **not a stub** and can therefore be executed.
///
/// The emitter's stub shape is `F <i> params=0 nlocals=0` + `I RET -`, i.e. a one-instruction body; a real function has
/// at least two instructions. This is the switch the session uses to choose between the blueprint path and the current
/// engine-level path (see the module docs).
pub fn blueprint_ready(vm: &Vm, qualified: &str) -> bool {
    match resolve_entry(vm, qualified).and_then(|fid| vm.program.func(fid)) {
        Some(func) => func.code.len() > 1,
        None => false,
    }
}

/// `module.function` readiness helper (the entry names the host calls are all `<asset>.<name>`).
pub fn entry_ready(vm: &Vm, module: &str, function: &str) -> bool {
    blueprint_ready(vm, &format!("{}.{}", module, function))
}

/// Call one blueprint entry with the host's receiver/argument convention and return its return value plus its out
/// parameters (blueprint out parameters are by reference; [`Vm::call_blueprint_with_outs`] collects them).
///
/// `recv` is the object the blueprint's `self` slot (slot 0) points at; `args` are the real inputs. Python's
/// `EngineHostBase._invoke(entry, recv, args, outs)` (host_base.py:1444) is the direct reference. `None` when the
/// program does not define the entry.
pub fn call_entry(
    vm: &mut Vm,
    qualified: &str,
    recv: Value,
    args: Vec<Value>,
) -> Option<(Value, Vec<Value>)> {
    call_entry_with_out_init(vm, qualified, recv, args, &[])
}

/// [`call_entry`] with the callee's out-parameter locals pre-seeded: the Python host passes a `_ValueRef` (a by-ref out
/// parameter that carries an initial value, host_base.py:255-266) for the entries whose blueprint *reads* the out slot
/// before writing it, e.g. `AttackCard(...; ref defenderCardID; ref success)` and the online-match receivers, whose
/// first out parameter is the `ActionValue` array the host supplies.
pub fn call_entry_with_out_init(
    vm: &mut Vm,
    qualified: &str,
    recv: Value,
    args: Vec<Value>,
    out_inits: &[Value],
) -> Option<(Value, Vec<Value>)> {
    let fid = resolve_entry(vm, qualified)?;
    // The VM's public API resolves by name, so hand it the canonical spelling of the id we just found.
    let canonical = vm.program.names.get(fid as usize)?.clone();
    let mut all = Vec::with_capacity(args.len() + 1);
    all.push(recv);
    all.extend(args);
    vm.call_blueprint_with_outs_init(&canonical, all, out_inits)
}

/// Call an entry and read out parameter `index` as a boolean (Python's `outs[i]` setter + `_as_bool`).
fn call_entry_out_bool(
    vm: &mut Vm,
    qualified: &str,
    recv: Value,
    args: Vec<Value>,
    index: usize,
) -> Option<bool> {
    let (_, outs) = call_entry(vm, qualified, recv, args)?;
    Some(outs.get(index).map(|value| value.as_bool()).unwrap_or(false))
}

// ------------------------------------------------------------------------------------------------------------------
// interned names (case-insensitive writes, dynamic table for names the program does not contain)
// ------------------------------------------------------------------------------------------------------------------

/// Exact program string id of `name` (the id the VM's own instructions use).
fn program_id(vm: &Vm, name: &str) -> Option<StrId> {
    vm.program.strings.iter().position(|text| text == name).map(|index| index as StrId)
}

/// Every program string id whose text equals `name` ignoring ASCII case: Unreal names ignore case, and the emitted
/// string table can contain two spellings of the same variable (`cardID` / `CardID`).
fn field_ids(vm: &Vm, name: &str) -> Vec<StrId> {
    vm.program.strings
        .iter()
        .enumerate()
        .filter(|(_, text)| text.eq_ignore_ascii_case(name))
        .map(|(index, _)| index as StrId)
        .collect()
}

/// Intern a run-time string: the program's table first, then the arena's dynamic table with the
/// `program.strings.len()` offset (the convention `prims.rs::text_of` resolves; `None` when the host installed no sink,
/// which [`HostObjects::install`] always does).
pub fn intern_dynamic(vm: &mut Vm, text: &str) -> Option<StrId> {
    if let Some(id) = program_id(vm, text) {
        return Some(id);
    }
    // `Arena::string_base` is `program.strings.len()` (set by `Vm::new`); it is the id offset of the dynamic table.
    let base = vm.arena.string_base;
    let sink = vm.arena.string_sink.get_or_insert_with(Vec::new);
    if let Some(index) = sink.iter().position(|entry| entry == text) {
        return Some((base + index) as StrId);
    }
    sink.push(text.to_string());
    Some((base + sink.len() - 1) as StrId)
}

/// A `Value::Str` for `text`: a program string id when the table has it, otherwise a dynamic id.
pub fn text_value(vm: &mut Vm, text: &str) -> Value {
    match program_id(vm, text).or_else(|| intern_dynamic(vm, text)) {
        Some(id) => Value::Str(id),
        None => Value::None,
    }
}

/// The arena field id primitives read through `Arena::*_field`: the program's own spelling when it has one, otherwise a
/// host-interned dynamic name (invisible to blueprints, but `prims.rs` resolves it through the same dynamic table).
fn arena_field(vm: &mut Vm, name: &str) -> Option<StrId> {
    program_id(vm, name).or_else(|| intern_dynamic(vm, name))
}

/// Resolve a `Value::Str` to its text: the program's string table first, then the arena's dynamic table (the
/// `prims.rs::text_of` convention). `None` for a non-string value.
pub fn text_of(vm: &Vm, value: &Value) -> Option<String> {
    let Value::Str(id) = value else { return None };
    if let Some(text) = vm.program.strings.get(*id as usize) {
        return Some(text.clone());
    }
    let offset = (*id as usize).saturating_sub(vm.arena.string_base);
    vm.arena.string_sink.as_ref().and_then(|table| table.get(offset)).cloned()
}

/// Write `value` under every spelling of `name` the program contains. Returns false (and writes nothing) when the
/// program's string table has no such name: a blueprint could not read it, and a dynamic id would only bloat the object.
fn set_var(vm: &mut Vm, obj: ObjId, name: &str, value: Value) -> bool {
    let ids = field_ids(vm, name);
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        vm.arena.set_var(obj, id, value.clone());
    }
    true
}

/// Read `name` from a blueprint object through every spelling the program contains (first non-null wins).
pub fn get_var(vm: &Vm, obj: ObjId, name: &str) -> Value {
    for id in field_ids(vm, name) {
        let value = vm.arena.get_var(obj, id);
        if !matches!(value, Value::None) {
            return value;
        }
    }
    Value::None
}

// ------------------------------------------------------------------------------------------------------------------
// the client-facing enums (`host_base.py::client_location` 590, `::client_type` 608)
// ------------------------------------------------------------------------------------------------------------------

/// `EngineHost.client_location` (`host_base.py:589-606`): the client's `ECardLocationEnum` numbers. 0 NotAvailable,
/// 1/2 deck, 3/4 hand, 5/6 support line (HQ left/right), 7 frontline, 8 discard.
pub fn client_location(card: &CardState) -> i32 {
    let left = card.owner == Side::Left;
    match card.loc {
        Loc::Deck => {
            if left {
                1
            } else {
                2
            }
        }
        Loc::Hand => {
            if left {
                3
            } else {
                4
            }
        }
        Loc::Frontline => 7,
        Loc::Board => {
            if left {
                5
            } else {
                6
            }
        }
        Loc::Discard => 8,
        Loc::Removed | Loc::None_ => 0,
    }
}

/// `kismet/sim/core.py::_loc_from_client` (841-843): client location enum -> engine zone. The blueprint writes the
/// client enum (`location`), the engine zones are `Loc`; a value the enum does not know (`0`, 9+) is `None_`.
pub(crate) fn loc_from_client(value: i32) -> Loc {
    match value {
        1 | 2 => Loc::Deck,
        3 | 4 => Loc::Hand,
        5 | 6 => Loc::Board,
        7 => Loc::Frontline,
        8 => Loc::Discard,
        _ => Loc::None_,
    }
}

/// `EngineHost.client_type` (`host_base.py:608-611`): the client's `ETypeEnum` numbering, not the engine's `CardType`.
pub fn client_type(kind: crate::carddb::CardType) -> i32 {
    use crate::carddb::CardType;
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

/// The keyword flags a card mirror carries (`host_base.py::_write_keywords`, 570-587). `state::kw` numbers match the
/// Python `Kw` enum bit for bit.
pub(crate) const KEYWORD_FIELDS: &[(&str, u32)] = &[
    ("hasGuard", crate::state::kw::GUARD),
    ("hasBlitz", crate::state::kw::BLITZ),
    ("hasSmokescreen", crate::state::kw::SMOKESCREEN),
    ("hasAmbush", crate::state::kw::AMBUSH),
    ("hasMobilize", crate::state::kw::MOBILIZE),
    ("hasFury", crate::state::kw::FURY),
    ("hasCovert", crate::state::kw::COVERT),
    ("hasVeteran", crate::state::kw::VETERAN),
    ("hasDeployment", crate::state::kw::DEPLOYMENT),
    ("hasHeavyArmor", crate::state::kw::HEAVY_ARMOR),
    ("hasShock", crate::state::kw::SHOCK),
    ("hasImmune", crate::state::kw::IMMUNE),
    ("hasPincer", crate::state::kw::PINCER),
];

// ------------------------------------------------------------------------------------------------------------------
// HostObjects
// ------------------------------------------------------------------------------------------------------------------

/// The singleton blueprint objects and the variables `host_base.py:296-440` wires at host construction.
///
/// One `BP_PlayerMoves_C` object lives for the whole game (its move queue/tmp variables survive between calls,
/// `host_base.py:889-901`); the HP mirrors are two plain objects with the synthetic ids [`HQ_LEFT_ID`] / [`HQ_RIGHT_ID`].
#[derive(Clone)]
pub struct HostObjects {
    pub card_functions: ObjId,
    pub game_state_ref: ObjId,
    pub notifier: ObjId,
    pub logic: ObjId,
    pub board: ObjId,
    pub online_match: ObjId,
    pub hq_left: ObjId,
    pub hq_right: ObjId,
    /// The one persistent `BP_PlayerMoves_C` (created lazily, like Python's `_player_moves_obj`).
    pub player_moves: Option<ObjId>,
    /// How many engine cards `AllCardsInBattle` was built from; the session replaces the game state after
    /// `Session::new`, so [`HostObjects::ensure_installed`] rebuilds the graph when that count changes.
    pub installed_cards: usize,
    /// Host variables the program's string table has no spelling for (diagnostics; Python writes them unconditionally
    /// into its dict-backed objects, while here an unreadable variable would be dead weight).
    pub missing_vars: u32,
    static_pool_installed: bool,
    /// Card mirrors first created by VM trigger dispatch still need their CDO scalar defaults seeded.
    seeded_card_defaults: HashSet<i32>,
    /// Per card: the mirror values Python's `sync_back` compares against its `_snap` (`host_base.py:716-733`). The
    /// blueprint may write `attack`/`defense`/`maxDefense`/`kredits`/`gotchaActivated` directly into the mirror; the difference from
    /// this snapshot is pushed back into the engine card after a blueprint call.
    mirror_snapshots: HashMap<i32, MirrorSnapshot>,
}

/// The mirror fields `EngineHost.SyncBack` pushes back (`host_base.py:716-733`): only a field the blueprint wrote since
/// the last refresh (its value differs from the snapshot) is copied, so a primitive that changed the engine directly is
/// not undone by a stale mirror. `location`/`location_number` are included because Python's `Card.loc` *is* the mirror
/// write and the engine-side zone/placement number only changes through it (see `sync_back`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct MirrorSnapshot {
    attack: i32,
    defense: i32,
    max_defense: i32,
    kredits: i32,
    gotcha_activated: i32,
    location: i32,
    location_number: i32,
    has_attacked: bool,
    attack_count_this_turn: i32,
    attacks_left: i32,
}

impl HostObjects {
    /// Build the singleton graph (`host_base.py:296-388`) and install the HQ/card mirrors (`:390-429`).
    pub fn install(vm: &mut Vm) -> HostObjects {
        if vm.arena.string_sink.is_none() {
            vm.arena.string_sink = Some(Vec::new());
        }
        let card_functions = singleton_named(vm, "BP_CardFunctions_C");
        let game_state_ref = singleton_named(vm, "BP_GameState_Battle_C");
        let notifier = singleton_named(vm, "U_CardFunctionsNotifier_C");
        let logic = singleton_named(vm, "BP_Logic_C");
        let board = singleton_named(vm, "BP_Board_C");
        let online_match = singleton_named(vm, "BP_OnlineMatch_C");
        // EngineHost.cs:64-67: two synthetic HQ mirrors (plain objects, not singletons)
        let hq_left = alloc_named(vm, "UBaseCardObject_HQ");
        let hq_right = alloc_named(vm, "UBaseCardObject_HQ");
        let mut host = HostObjects {
            card_functions,
            game_state_ref,
            notifier,
            logic,
            board,
            online_match,
            hq_left,
            hq_right,
            player_moves: None,
            installed_cards: usize::MAX,
            missing_vars: 0,
            static_pool_installed: false,
            seeded_card_defaults: HashSet::new(),
            mirror_snapshots: HashMap::new(),
        };
        // The VM's dispatch step 2e (`host_base.py:1621-1637`) runs a call whose receiver slot arrived as `None` with
        // the host singleton of the target module as `self`; hand the interpreter those three singletons.
        vm.host_receivers = crate::vm::HostReceiverIds {
            card_functions: Some(card_functions),
            game_state_ref: Some(game_state_ref),
            logic: Some(logic),
        };
        host.wire_singletons(vm);
        host.install_arena_fields(vm);
        host.install_hq_and_cards(vm);
        // host.py:104-110: subscribe every opening card to the blueprint-side trigger registry, after the card mirrors
        // exist (registration stores card ids in `GameStateRef.CardFunctionTriggers`).
        host.register_blueprint_triggers(vm);
        host
    }

    /// `EngineHost.cs:133-142` + `host.py:83-99`: wire the singletons to each other and the variables BP_Logic /
    /// BP_Board / BP_OnlineMatch / the notifier read.
    fn wire_singletons(&mut self, vm: &mut Vm) {
        let card_functions = self.card_functions;
        let game_state_ref = self.game_state_ref;
        let notifier = self.notifier;
        let logic = self.logic;
        let board = self.board;
        let online_match = self.online_match;

        self.put(vm, game_state_ref, "cardFunction", Value::Obj(card_functions));
        // BP_GameState_Battle.ClearGameStateVariables initializes both fatigue counters to 1.
        // The headless host installs its starting state without running BeginPlay, so reproduce
        // those defaults before any card can invoke ApplyFatigueDamage (including Bond cards).
        self.put(vm, game_state_ref, "FatigueDamageLeft", Value::Int(1));
        self.put(vm, game_state_ref, "FatigueDamageRight", Value::Int(1));
        // the blueprint's own trigger registry (TMap<ERegisteredCardFunction, FCardFunctionTriggerData>): the card
        // triggers are registered through `BP_GameState_Battle.UpdateCardFunctionTriggerMap` (host.py reload loop).
        // `Map_Add` on a null container is a no-op, so the host has to materialise the empty map first.
        let empty_map = Value::List(vm.arena.alloc_list(Vec::new()));
        self.put(vm, game_state_ref, "CardFunctionTriggers", empty_map);
        self.put(vm, card_functions, "GameStateRef", Value::Obj(game_state_ref));
        self.put(vm, card_functions, "CardFunctionsNotifier", Value::Obj(notifier));
        self.put(vm, card_functions, "GameState_Battle", Value::Obj(game_state_ref));
        let left_key = text_value(vm, "WasLeftMostCardWhenPlayedFromHand");
        let right_key = text_value(vm, "WasRightMostWhenPlayedFromHandKey");
        self.put(vm, card_functions, "WasLeftMostWhenPlayedFromHandKey", left_key);
        self.put(vm, card_functions, "WasRightMostWhenPlayedFromHandKey", right_key);

        self.put(vm, logic, "GameStateRef", Value::Obj(game_state_ref));
        self.put(vm, logic, "MaxKreditsConst", Value::Int(MAX_KREDITS));
        self.put(vm, logic, "cardFunction", Value::Obj(card_functions));
        let current = vm.state.current as i32;
        self.put(vm, logic, "myRealSide", Value::Int(current));
        self.put(vm, logic, "OnlineMatch", Value::Obj(online_match));
        self.put(vm, game_state_ref, "LeftMainFaction", Value::Int(vm.state.factions[0]));
        self.put(vm, game_state_ref, "LeftAllyFaction", Value::Int(vm.state.factions[1]));
        self.put(vm, game_state_ref, "RightMainFaction", Value::Int(vm.state.factions[2]));
        self.put(vm, game_state_ref, "RightAllyFaction", Value::Int(vm.state.factions[3]));

        for singleton in [board, online_match] {
            self.put(vm, singleton, "logic", Value::Obj(logic));
            self.put(vm, singleton, "GameStateRef", Value::Obj(game_state_ref));
            self.put(vm, singleton, "cardFunction", Value::Obj(card_functions));
            self.put(vm, singleton, "cardFunctions", Value::Obj(card_functions));
        }
        self.put(vm, board, "OnlineMatch", Value::Obj(online_match));

        // Python keeps encryption in a separate copy of the match-seeded
        // stream.  A null cardsRandomStream still selects client_random in the
        // primitive; encryption must have its own handle to avoid advancing it.
        let encryption = vm.state.random_streams.len() as i32;
        vm.state.random_streams.push(crate::state::ClientRandom::new(vm.state.seed as i32));
        self.put(vm, card_functions, "encryptionStream", Value::Int(encryption));
        self.put(vm, notifier, "OnlineMatchReceiver", Value::Obj(online_match));
        self.put(vm, notifier, "logic", Value::Obj(logic));
        self.put(vm, notifier, "GameStateRef", Value::Obj(game_state_ref));
        self.put(vm, notifier, "cardFunction", Value::Obj(card_functions));
    }

    /// Point the arena's well-known field ids at the program's names, so `mirror_card`/`sync_card` (value.rs) and the
    /// primitives (`prims.rs::card_id_of`, `card_def`, `loc_of`) read the same variables the host seeds.
    fn install_arena_fields(&mut self, vm: &mut Vm) {
        vm.arena.side_field = arena_field(vm, "side");
        vm.arena.card_id_field = arena_field(vm, "cardID");
        // `defId` / `loc` are primitive-internal names (Python's mirror has `defId`; the engine-side location is read
        // through `card.loc`, not through the mirror's client `location` variable, see prims.rs::loc_of), so they are
        // interned dynamically when the program has no spelling for them.
        vm.arena.def_field = intern_dynamic(vm, "defId");
        vm.arena.loc_field = intern_dynamic(vm, "loc");
        vm.arena.attack_field = arena_field(vm, "attack");
        vm.arena.defense_field = arena_field(vm, "defense");
        vm.arena.max_defense_field = arena_field(vm, "maxDefense");
        vm.arena.range_field = arena_field(vm, "range");
        vm.arena.name_field = arena_field(vm, "name");
        vm.arena.class_name = intern_dynamic(vm, "BaseCardObject_C");
    }

    /// Rebuild the card mirrors after the session replaced the game state (the replay driver sets the opening position
    /// after `Session::new`), and whenever a card was added (`installed_cards` differs).
    pub fn ensure_installed(&mut self, vm: &mut Vm) {
        if self.installed_cards != vm.state.cards.len() {
            self.install_hq_and_cards(vm);
        }
    }

    /// `host_base.py::_install_hq_and_cards` (390-429): the HQ mirrors, the deck id arrays, the card mirrors and
    /// `AllCardsInBattle` with the HQ references.
    pub fn install_hq_and_cards(&mut self, vm: &mut Vm) {
        self.put(vm, self.game_state_ref, "LeftMainFaction", Value::Int(vm.state.factions[0]));
        self.put(vm, self.game_state_ref, "LeftAllyFaction", Value::Int(vm.state.factions[1]));
        self.put(vm, self.game_state_ref, "RightMainFaction", Value::Int(vm.state.factions[2]));
        self.put(vm, self.game_state_ref, "RightAllyFaction", Value::Int(vm.state.factions[3]));
        self.refresh_deck_ids(vm);
        self.install_static_card_pool(vm);

        let left_hq_id = vm.state.left.hq_card_id;
        let right_hq_id = vm.state.right.hq_card_id;
        let left_name = vm.state.card(left_hq_id).map(|c| c.def_id.clone()).unwrap_or_default();
        let right_name = vm.state.card(right_hq_id).map(|c| c.def_id.clone()).unwrap_or_default();
        let left_defense = vm.state.left.hq_defense;
        let right_defense = vm.state.right.hq_defense;
        let left_name = text_value(vm, &left_name);
        let right_name = text_value(vm, &right_name);
        let hq_left = self.hq_left;
        let hq_right = self.hq_right;
        self.put(vm, hq_left, "isHq", Value::Bool(true));
        self.put(vm, hq_left, "side", Value::Int(Side::Left as i32));
        self.put(vm, hq_left, "location", Value::Int(5));
        self.put(vm, hq_left, "cardID", Value::Int(left_hq_id));
        self.put(vm, hq_left, "name", left_name);
        self.put(vm, hq_left, "originalSide", Value::Int(Side::Left as i32));
        self.put(vm, hq_left, "defense", Value::Int(left_defense));
        self.put(vm, hq_right, "isHq", Value::Bool(true));
        self.put(vm, hq_right, "side", Value::Int(Side::Right as i32));
        self.put(vm, hq_right, "location", Value::Int(6));
        self.put(vm, hq_right, "cardID", Value::Int(right_hq_id));
        self.put(vm, hq_right, "name", right_name);
        self.put(vm, hq_right, "originalSide", Value::Int(Side::Right as i32));
        self.put(vm, hq_right, "defense", Value::Int(right_defense));

        // Every non-HQ card gets its mirror now (`for _c in engine.s._registry.values(): self.mirror_of(_c)`): the
        // blueprint finds any card by id in `AllCardsInBattle` and reads its variables directly.
        let card_ids: Vec<i32> = vm
            .state
            .cards
            .iter()
            .filter(|card| !card.def_id.starts_with("card_location_"))
            .map(|card| card.id)
            .collect();
        // Python orders the map by the server's original card creation order (`initial_card_order`), not by the
        // hand/deck position order the state stores the cards in (`host_base.py:416-421`). The lookup arrays the
        // blueprints build from Map_Values (`FetchCardsByLocation`, RearrangeLocation) inherit that order, so the
        // placement numbers written back below only match the client when this map is in capture order too.
        let mut objects: Vec<(i32, Value)> = Vec::with_capacity(card_ids.len() + 2);
        for card_id in &card_ids {
            let Some(obj) = self.mirror_of(vm, *card_id) else { continue };
            objects.push((*card_id, Value::Obj(obj)));
        }
        // the HQ location cards are cards of the game too, addressed by their card id (attacks, order targets)
        objects.push((left_hq_id, Value::Obj(hq_left)));
        objects.push((right_hq_id, Value::Obj(hq_right)));
        let mut ordered: Vec<(i32, Value)> = Vec::with_capacity(objects.len());
        for card_id in vm.state.initial_card_order.clone() {
            if let Some(index) = objects.iter().position(|(id, _)| *id == card_id) {
                ordered.push(objects.remove(index));
            }
        }
        ordered.extend(objects);
        let pairs: Vec<Value> = ordered
            .into_iter()
            .map(|(card_id, obj)| {
                let pair = vm.arena.alloc_list(vec![Value::Int(card_id), obj]);
                Value::List(pair)
            })
            .collect();
        let all_cards = Value::List(vm.arena.alloc_list(pairs));
        self.put(vm, self.game_state_ref, "AllCardsInBattle", all_cards);
        self.installed_cards = vm.state.cards.len();

        // the game state's headquarter references (`GetLocationCardBySide`); the right side's id variable is spelled
        // "Rgith_HQ_CardID" in the blueprint itself, keep it as the blueprint names it (host_base.py:424-429)
        let gs = self.game_state_ref;
        self.put(vm, gs, "Left_HQ_Card_Ref", Value::Obj(hq_left));
        self.put(vm, gs, "Left_HQ_CardID", Value::Int(left_hq_id));
        self.put(vm, gs, "Right_HQ_Card_Ref", Value::Obj(hq_right));
        self.put(vm, gs, "Right_HQ_CardID", Value::Int(right_hq_id));
        self.put(vm, gs, "Rgith_HQ_CardID", Value::Int(right_hq_id));
    }

    /// Python `GameState.AllStaticCardsSortedByName`: one detached object per
    /// card definition, sorted by display name. Forecast filters this pool by
    /// gameplay tags and then draws one light/medium/heavy candidate.
    fn install_static_card_pool(&mut self, vm: &mut Vm) {
        if self.static_pool_installed { return; }
        let Some(db) = vm.db.as_ref() else { return };
        let defs: Vec<_> = vm.static_card_order.iter().filter_map(|id| db.get(id).cloned()).collect();
        let mut values = Vec::with_capacity(defs.len());
        let class = vm.arena.class_name.unwrap_or(0);
        for (index, def) in defs.into_iter().enumerate() {
            let def_text = text_value(vm, &def.id);
            let name_text = text_value(vm, &def.id);
            let obj = vm.arena.alloc(crate::value::Obj::new(class));
            if let Some(field) = vm.arena.def_field {
                vm.arena.set_var(obj, field, def_text);
            }
            self.put(vm, obj, "name", name_text);
            self.put(vm, obj, "cardID", Value::Int(-(index as i32) - 1));
            self.put(vm, obj, "side", Value::Int(0));
            self.put(vm, obj, "attack", Value::Int(def.attack));
            self.put(vm, obj, "defense", Value::Int(def.defense));
            self.put(vm, obj, "maxDefense", Value::Int(def.defense));
            self.put(vm, obj, "range", Value::Int(def.range));
            self.put(vm, obj, "kredits", Value::Int(def.kredits));
            // GetAllActiveStaticCards applies the card blueprint's faction/type/reserved filters to these
            // detached objects.  They are CDO values, not battle-state values, so populate the same fields as
            // `obj_static` before a develop/forecast card asks for candidates.
            self.put(vm, obj, "operationCost", Value::Int(def.operation_cost));
            self.put(vm, obj, "heavyArmor", Value::Int(def.heavy_armor));
            self.put(vm, obj, "type", Value::Int(crate::carddb::client_type(def.kind)));
            self.put(vm, obj, "rarity", Value::Int(crate::carddb::client_rarity(def.rarity)));
            self.put(vm, obj, "faction", Value::Int(crate::carddb::client_faction(&def.faction)));
            self.put(vm, obj, "cardSet", Value::Int(crate::carddb::client_card_set(&def.card_set)));
            self.put(vm, obj, "hasAlpine", Value::Bool(def.raw.get("hasAlpine").and_then(|v| v.as_bool()).unwrap_or(false)));
            if let Some(raw) = def.raw.as_object() {
                for (name, value) in raw {
                    match value {
                        serde_json::Value::Bool(flag) => self.put(vm, obj, name, Value::Bool(*flag)),
                        serde_json::Value::Number(number) => {
                            if let Some(number) = number.as_i64().and_then(|v| i32::try_from(v).ok()) {
                                self.put(vm, obj, name, Value::Int(number));
                            }
                        }
                        _ => {}
                    }
                }
            }
            values.push(Value::Obj(obj));
        }
        let list = Value::List(vm.arena.alloc_list(values));
        self.put(vm, self.game_state_ref, "AllStaticCardsSortedByName", list);
        self.static_pool_installed = true;
    }

    /// `host_base.py::_refresh_deck_ids` (983): the blueprint keeps each deck as an id array on the game state; the
    /// engine's deck is the single source of the order.
    pub fn refresh_deck_ids(&mut self, vm: &mut Vm) {
        for (side, key) in [(Side::Left, "DeckCardIDs_Left"), (Side::Right, "DeckCardIDs_Right")] {
            let ids: Vec<Value> = vm.state.player(side).deck.iter().map(|card_id| Value::Int(*card_id)).collect();
            let list = Value::List(vm.arena.alloc_list(ids));
            self.put(vm, self.game_state_ref, key, list);
        }
    }

    /// `host_base.py:464-474` + `Value::as_bool`: return `value` when the program can spell `name`, else count a
    /// diagnostic and drop the write.
    fn put(&mut self, vm: &mut Vm, obj: ObjId, name: &str, value: Value) {
        if !set_var(vm, obj, name, value) {
            self.missing_vars += 1;
        }
    }

    // ---- mirrors ------------------------------------------------------------------------------------------------

    /// The mirror of one engine card (`host_base.py::mirror_of`, 488-514), created once and refreshed afterwards.
    pub fn mirror_of(&mut self, vm: &mut Vm, card_id: i32) -> Option<ObjId> {
        let card = vm.state.card(card_id)?.clone();
        let seed_defaults = self.seeded_card_defaults.insert(card_id);
        let obj = vm.arena.mirror_card(&card);
        // Python's mirror_of seeds scalar class defaults once before refreshing engine-owned
        // fields. Event dispatch can create a bare mirror first, so backfill missing defaults
        // even when the mirror already exists; preserve any value a blueprint has written.
        let raw = vm.db.as_ref().and_then(|db| db.resolve(&card.def_id)).map(|def| def.raw.clone());
        if let Some(serde_json::Value::Object(fields)) = raw {
            for (name, raw_value) in fields {
                if field_ids(vm, &name).is_empty() { continue; }
                if !seed_defaults && !matches!(get_var(vm, obj, &name), Value::None) { continue; }
                let value = match raw_value {
                    serde_json::Value::Bool(v) => Value::Bool(v),
                    serde_json::Value::Number(v) => match v.as_i64().and_then(|n| i32::try_from(n).ok()) {
                        Some(n) => Value::Int(n), None => continue,
                    },
                    serde_json::Value::String(v) if !v.is_empty() => text_value(vm, &v),
                    _ => continue,
                };
                self.put(vm, obj, &name, value);
            }
        }
        // Blueprints compare this CDO property as EFactionEnum, not its serialized name.
        if let Some(faction) = vm.db.as_ref().and_then(|db| db.resolve(&card.def_id))
            .map(|def| crate::carddb::client_faction(&def.faction))
        {
            if seed_defaults || matches!(get_var(vm, obj, "faction"), Value::None) {
                self.put(vm, obj, "faction", Value::Int(faction));
            }
        }
        self.seed_mirror(vm, obj, &card);
        Some(obj)
    }

    /// Check whether the played card has at least one legal card-in-hand target. This is used
    /// only to validate the protocol's zero-target continuation when the player's hand is not
    /// literally empty (for example, all remaining cards fail the card's own target predicate).
    pub fn has_legal_hand_target(&mut self, vm: &mut Vm, source_id: i32) -> Option<bool> {
        let source = vm.state.card(source_id)?.clone();
        let entry = format!("{}.IsValidHandTarget", source.def_id);
        if !blueprint_ready(vm, &entry) {
            return None;
        }
        let receiver = Value::Obj(self.mirror_of(vm, source_id)?);
        let candidates: Vec<i32> = vm.state.cards.iter()
            .filter(|card| card.owner == source.owner && card.loc == crate::state::Loc::Hand)
            .map(|card| card.id)
            .collect();
        for candidate_id in candidates {
            let Some(target) = self.mirror_of(vm, candidate_id) else { continue };
            let Some((_, outs)) = call_entry(vm, &entry, receiver.clone(), vec![Value::Obj(target)]) else {
                return None;
            };
            if outs.first().is_some_and(Value::as_bool) {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Refresh every card mirror from the engine state (`EngineHost.RefreshMirror`, host_base.py:613-645). The Python
    /// host refreshes a mirror lazily when a blueprint reads one of its variables (`iv`); the Rust VM reads the object
    /// directly, so the host refreshes before every entry into blueprint code instead.
    pub fn refresh_all_mirrors(&mut self, vm: &mut Vm) {
        let cards: Vec<CardState> = vm.state.cards.clone();
        for card in cards {
            if card.def_id.starts_with("card_location_") {
                continue;
            }
            if let Some(obj) = vm.arena.card_objs.get(&card.id).copied() {
                self.seed_mirror(vm, obj, &card);
            }
        }
    }

    /// Write one mirror's variables from the engine card: the fields `mirror_of` + `refresh_mirror` maintain
    /// (host_base.py:495-514 and :621-645). Blueprint variables the engine does not know about yet (CDO defaults such
    /// as `cardSet`/`faction`, the `_seed_cdo_fields` set) need the card table, which the session does not own; the
    /// primitives answer those from `prims.rs`/`carddb.rs` instead (see HOST_INVOKE_LOG.md).
    fn seed_mirror(&mut self, vm: &mut Vm, obj: ObjId, card: &CardState) {
        let card_id = card.id;
        let owner = card.owner as i32;
        let def_id = card.def_id.clone();
        let (attack, defense, max_defense, range, cost) =
            (card.attack, card.defense, card.max_defense, card.range, card.kredit_cost);
        let (loc, location_number, has_attacked, keywords, heavy_armor, gotcha_activated) =
            (card.loc, card.location_number, card.has_attacked, card.keywords, card.heavy_armor, card.gotcha_activated);
        let kind = card.kind;

        // value.rs's mirror_card seeds the arena field ids; write the same values under every spelling too, because the
        // blueprint reads them by name (`cardID` vs `CardID`), not through the arena's field ids.
        self.put(vm, obj, "cardID", Value::Int(card_id));
        self.put(vm, obj, "side", Value::Int(owner));
        self.put(vm, obj, "originalSide", Value::Int(owner));
        let def_id_text = text_value(vm, &def_id);
        self.put(vm, obj, "defId", def_id_text.clone());
        self.put(vm, obj, "name", def_id_text);
        self.put(vm, obj, "attack", Value::Int(attack));
        self.put(vm, obj, "defense", Value::Int(defense));
        self.put(vm, obj, "maxDefense", Value::Int(max_defense));
        self.put(vm, obj, "range", Value::Int(range));
        // the client-visible counters (`EngineHost.cs:415-458`)
        self.put(vm, obj, "location", Value::Int(client_location(card)));
        self.put(vm, obj, "locationNumber", Value::Int(location_number));
        self.put(vm, obj, "type", Value::Int(client_type(kind)));
        self.put(vm, obj, "kredits", Value::Int(cost));
        self.put(vm, obj, "heavyArmor", Value::Int(heavy_armor));
        // The blueprint writes enterPlayOnTurn when a card is played.  It is persistent
        // mirror state, not a default to reinstall on every refresh (e.g. WAR BONDS
        // uses it to schedule its extra draw two half-turns later).
        self.put(vm, obj, "attackCountThisTurn", Value::Int(card.attack_count_this_turn));
        self.put(vm, obj, "hasAttackedThisTurn", Value::Bool(has_attacked));
        self.put(vm, obj, "hasEverAttacked", Value::Bool(false));
        self.put(vm, obj, "attackLeft", Value::Int(card.attacks_left));
        self.put(vm, obj, "movementLeft", Value::Int(1));
        self.put(vm, obj, "gotchaActivated", Value::Int(gotcha_activated));
        self.put(vm, obj, "isSuppressed", Value::Bool(card.suppressed));
        self.put(vm, obj, "isBeingGuarded", Value::Bool(false));
        let card_functions = self.card_functions;
        let game_state_ref = self.game_state_ref;
        let notifier = self.notifier;
        self.put(vm, obj, "cardFunction", Value::Obj(card_functions));
        self.put(vm, obj, "GameStateRef", Value::Obj(game_state_ref));
        self.put(vm, obj, "CardFunctionsNotifier", Value::Obj(notifier));
        for (name, bit) in KEYWORD_FIELDS {
            self.put(vm, obj, name, Value::Bool(keywords & bit != 0));
        }
        // the primitive-internal field ids (value.rs seeds them; refresh them after a state change)
        if let Some(field) = vm.arena.attack_field {
            vm.arena.set_var(obj, field, Value::Int(attack));
        }
        if let Some(field) = vm.arena.defense_field {
            vm.arena.set_var(obj, field, Value::Int(defense));
        }
        if let Some(field) = vm.arena.max_defense_field {
            vm.arena.set_var(obj, field, Value::Int(max_defense));
        }
        if let Some(field) = vm.arena.range_field {
            vm.arena.set_var(obj, field, Value::Int(range));
        }
        if let Some(field) = vm.arena.loc_field {
            vm.arena.set_var(obj, field, Value::Int(loc as i32));
        }
        if let Some(field) = vm.arena.def_field {
            let text = text_value(vm, &def_id);
            vm.arena.set_var(obj, field, text);
        }
        // `EngineHost.RefreshMirror` snapshots the fields `SyncBack` may push back; a blueprint write is detected by
        // comparing against this snapshot (host_base.py:642-645 `_snap`).
        self.mirror_snapshots.insert(
            card_id,
            MirrorSnapshot {
                attack,
                defense,
                max_defense,
                kredits: cost,
                gotcha_activated,
                location: client_location(card),
                location_number,
                has_attacked,
                attack_count_this_turn: card.attack_count_this_turn,
                attacks_left: card.attacks_left,
            },
        );
    }

    /// `host_base.py::sync_back` (716-733): push the mirror fields the blueprint wrote back into the engine card.
    /// Only a field that differs from the snapshot taken at the last refresh is pushed, so a primitive that changed the
    /// engine directly is not undone by a stale mirror (the Python host's documented deviation from the C# host).
    ///
    /// In Python the zone *is* the mirror: `Card.loc` is a property that reads the mirror's `location`
    /// (core.py:861-867, `_loc_from_client`). Rust keeps `CardState.loc` separately, so the client location the
    /// blueprint wrote is pushed into the engine state here too (draw/play/destroy/retreat only reach the state through
    /// this path).
    pub fn sync_back(&mut self, vm: &mut Vm, card_id: i32) -> bool {
        let Some(snapshot) = self.mirror_snapshots.get(&card_id).copied() else { return false };
        let Some(mirror) = vm.arena.card_objs.get(&card_id).copied() else { return false };
        let location = get_var(vm, mirror, "location").as_int();
        let location_number = get_var(vm, mirror, "locationNumber").as_int();
        let current = MirrorSnapshot {
            attack: get_var(vm, mirror, "attack").as_int(),
            defense: get_var(vm, mirror, "defense").as_int(),
            max_defense: get_var(vm, mirror, "maxDefense").as_int(),
            kredits: get_var(vm, mirror, "kredits").as_int(),
            gotcha_activated: get_var(vm, mirror, "gotchaActivated").as_int(),
            location,
            location_number,
            has_attacked: get_var(vm, mirror, "hasAttackedThisTurn").as_bool(),
            attack_count_this_turn: get_var(vm, mirror, "attackCountThisTurn").as_int(),
            attacks_left: get_var(vm, mirror, "attackLeft").as_int(),
        };
        let mut moved = None;
        if let Some(card) = vm.state.card(card_id) {
            let loc = loc_from_client(location);
            if location > 0 && loc != crate::state::Loc::None_ && loc != card.loc {
                moved = Some(loc);
            }
        }
        if std::env::var("KARDS_SYNC_TRACE").is_ok() && moved.is_some() {
            eprintln!(
                "[sync] card {} moved -> {:?} (client location={} locationNumber={})",
                card_id, moved, location, location_number
            );
        }
        if current == snapshot && moved.is_none() {
            if let Ok(filter) = std::env::var("KARDS_SYNC_CARD") {
                if filter.split(',').filter_map(|p| p.trim().parse::<i32>().ok()).any(|id| id == card_id) {
                    eprintln!(
                        "[sync_card] card={} mirror(snapshot) loc={}({}) loc_num={}({}) kred={}({}) gotcha={}({}) attacked={}({}) moved={:?}",
                        card_id, location, snapshot.location, location_number, snapshot.location_number,
                        current.kredits, snapshot.kredits, current.gotcha_activated, snapshot.gotcha_activated,
                        current.has_attacked, snapshot.has_attacked, moved
                    );
                }
            }
            return false;
        }
        if let Some(card) = vm.state.card_mut(card_id) {
            if current.attack != snapshot.attack {
                card.attack = current.attack;
            }
            if current.defense != snapshot.defense {
                card.defense = current.defense;
            }
            if current.max_defense != snapshot.max_defense {
                card.max_defense = current.max_defense;
            }
            if current.kredits != snapshot.kredits {
                card.kredit_cost = current.kredits;
            }
            // host_base.py:716-733 also pushes `gotchaActivated`: the countermeasure switch is engine state in Python
            // (`Card.gotcha_triggered`) and every `ShouldGotchaTrigger`-style primitive reads it. Playing a gotcha only
            // writes the mirror, so without this push the attack pipeline never sees an active countermeasure.
            if current.gotcha_activated != snapshot.gotcha_activated {
                card.gotcha_activated = current.gotcha_activated;
            }
            // host_base.py:711: writing `hasAttackedThisTurn` sets the engine's `attacked_this_turn`
            if current.has_attacked != snapshot.has_attacked {
                card.has_attacked = current.has_attacked;
            }
            if current.attack_count_this_turn != snapshot.attack_count_this_turn {
                card.attack_count_this_turn = current.attack_count_this_turn;
            }
            if current.attacks_left != snapshot.attacks_left {
                card.attacks_left = current.attacks_left;
            }
            // the placement number may legitimately become 0 (the first card of a row): push whatever the blueprint
            // wrote, detected by comparing against the snapshot, not by treating 0 as "unset"
            if location_number != snapshot.location_number {
                card.location_number = location_number;
            }
        }
        if let Some(loc) = moved {
            let previous_loc = vm.state.card(card_id).map(|card| card.loc);
            let just_entered_play = previous_loc.is_some_and(|from| {
                matches!(from, crate::state::Loc::Hand | crate::state::Loc::Deck | crate::state::Loc::Discard)
                    && matches!(loc, crate::state::Loc::Board | crate::state::Loc::Frontline)
            });
            if just_entered_play {
                let turn = vm.state.turn;
                if let Some(card) = vm.state.card_mut(card_id) {
                    if card.is_unit() {
                        card.entered_play_turn = turn;
                    }
                }
            }
            vm.state.place(card_id, loc);
                if loc == crate::state::Loc::Discard {
                    if let Some(card) = vm.state.card_mut(card_id) {
                        card.destroyed = true;
                    }
                }
        }
        if let Some(updated) = vm.state.card(card_id).cloned() {
            vm.arena.sync_card(&updated);
        }
        self.mirror_snapshots.insert(card_id, current);
        if std::env::var("KARDS_SYNC_TRACE").is_ok() {
            eprintln!(
                "[sync_back] card={} attack={}->{} defense={}->{} kredits={}->{} loc={} loc_num={} moved={:?}",
                card_id,
                snapshot.attack,
                current.attack,
                snapshot.defense,
                current.defense,
                snapshot.kredits,
                current.kredits,
                location,
                location_number,
                moved
            );
        }
        true
    }

    /// Push every mirror the host knows about back into the engine state (the Rust equivalent of the per-dispatch
    /// sync_back Python calls after each trigger handler). Returns how many cards changed.
    pub fn sync_all_back(&mut self, vm: &mut Vm) -> usize {
        let ids: Vec<i32> = self.mirror_snapshots.keys().copied().collect();
        let mut changed = 0;
        for card_id in ids {
            if self.sync_back(vm, card_id) {
                changed += 1;
            }
        }
        changed
    }

    /// `host.py:104-110` / `host_base.py::register_card_triggers`: the *blueprint-side* trigger map. The client keeps
    /// its own registry (`BP_GameState_Battle.UpdateCardFunctionTriggerMap`) and every trigger firing goes through it
    /// (`FetchAllCardsWithEventTrigger`); the engine-level `triggers.rs` registry is a Rust-only approximation. Without
    /// this call the blueprint dispatch loops find no subscribers and the whole trigger flow stays silent.
    pub fn register_blueprint_triggers(&mut self, vm: &mut Vm) {
        let entry = "BP_GameState_Battle.UpdateCardFunctionTriggerMap";
        if !entry_ready(vm, "BP_GameState_Battle", "UpdateCardFunctionTriggerMap") {
            return;
        }
        let cards: Vec<(i32, Vec<String>)> = vm
            .state
            .cards
            .iter()
            .filter_map(|card| {
                vm.db.as_ref().and_then(|db| db.get(&card.def_id)).map(|def| (card.id, def.used_triggers.clone()))
            })
            .collect();
        let trace = std::env::var("KARDS_HOST_TRACE").is_ok();
        let game_state = Value::Obj(self.game_state_ref);
        let mut registered = 0usize;
        let mut unknown: Vec<String> = Vec::new();
        for (card_id, events) in cards {
            for event in events {
                if event.is_empty() {
                    continue;
                }
                // Python's `usedTriggers` are `Trigger` enum **ints** (core.py:126-... `int(t) for t in def_.triggers`),
                // and the lookup side (`FetchAllCardsWithEventTrigger`) receives the same ints (the blueprint call
                // sites emit `LDC i 26/30/38/...`). The map key must therefore be the enum value, not the name.
                let Some(trigger) = trigger_id(&event) else {
                    if trace {
                        unknown.push(format!("{}#{}", event, card_id));
                    }
                    continue;
                };
                self.prepare(vm);
                if call_entry(vm, entry, game_state.clone(), vec![Value::Int(trigger), Value::Int(card_id)]).is_some() {
                    registered += 1;
                }
            }
        }
        if trace {
            eprintln!(
                "[host] UpdateCardFunctionTriggerMap: registered {} subscription(s), unknown trigger names={:?}",
                registered, unknown
            );
        }
    }

    /// Register one dynamically created card in the client's blueprint-side trigger map. Initial cards are handled
    /// by `register_blueprint_triggers`; generated cards must be added as soon as their instance exists.
    pub fn register_blueprint_card_triggers(&mut self, vm: &mut Vm, card_id: i32, events: &[String]) {
        let entry = "BP_GameState_Battle.UpdateCardFunctionTriggerMap";
        if !entry_ready(vm, "BP_GameState_Battle", "UpdateCardFunctionTriggerMap") {
            return;
        }
        let game_state = Value::Obj(self.game_state_ref);
        for event in events {
            let Some(trigger) = trigger_id(event) else { continue };
            self.prepare(vm);
            let _ = call_entry(vm, entry, game_state.clone(), vec![Value::Int(trigger), Value::Int(card_id)]);
        }
    }

    // ---- the persistent / temporary BP_PlayerMoves objects -------------------------------------------------------

    /// `host_base.py::_player_moves_obj` (889-901): one object for the whole game, its move queue and `tmp*` variables
    /// must survive between calls; the queue state starts at the blueprint's own defaults.
    pub fn player_moves(&mut self, vm: &mut Vm) -> ObjId {
        if let Some(obj) = self.player_moves {
            return obj;
        }
        let obj = alloc_named(vm, "BP_PlayerMoves_C");
        let logic = self.logic;
        let game_state_ref = self.game_state_ref;
        self.put(vm, obj, "logic", Value::Obj(logic));
        self.put(vm, obj, "GameStateRef", Value::Obj(game_state_ref));
        self.put(vm, obj, "queueIsRunning", Value::Bool(false));
        for key in [
            "actionTypeQueue",
            "sourceCardQueue",
            "locationNumberQueue",
            "locationQueue",
            "targetCardQueue",
            "nonVisualLocationNumberQueue",
            "sourceCardIDQueue",
        ] {
            let empty = Value::List(vm.arena.alloc_list(Vec::new()));
            self.put(vm, obj, key, empty);
        }
        self.player_moves = Some(obj);
        obj
    }

    /// The per-call `BP_PlayerMoves_C` object `invoke_attempt_to_attack` builds (host_base.py:1211-1213). Python creates
    /// a fresh one there instead of using the persistent queue object.
    fn temp_player_moves(&mut self, vm: &mut Vm) -> ObjId {
        let obj = alloc_named(vm, "BP_PlayerMoves_C");
        let logic = self.logic;
        let game_state_ref = self.game_state_ref;
        self.put(vm, obj, "logic", Value::Obj(logic));
        self.put(vm, obj, "GameStateRef", Value::Obj(game_state_ref));
        obj
    }

    // ---- state the host mirrors on every action ------------------------------------------------------------------

    /// The singleton that plays a blueprint entry's `self` slot: the module name decides the receiver, exactly like the
    /// Python host's dispatch (`host_base.py:1495-1560`; `BP_OnlineMatch.*` runs on the online-match object,
    /// `BP_Logic.*` on the logic object, ...).
    pub fn receiver_for_entry(&mut self, vm: &mut Vm, entry: &str) -> Value {
        let module = entry.split('.').next().unwrap_or("");
        let obj = if module.eq_ignore_ascii_case("BP_CardFunctions") {
            self.card_functions
        } else if module.eq_ignore_ascii_case("BP_GameState_Battle") {
            self.game_state_ref
        } else if module.eq_ignore_ascii_case("BP_Logic") {
            self.logic
        } else if module.eq_ignore_ascii_case("BP_OnlineMatch") {
            self.online_match
        } else if module.eq_ignore_ascii_case("BP_PlayerMoves") {
            self.player_moves(vm)
        } else if module.eq_ignore_ascii_case("BP_Board") {
            self.board
        } else {
            // a card asset module / an unknown module: a fresh singleton of that class (`H.obj(<class>)`)
            let class = intern_dynamic(vm, module).unwrap_or(0);
            vm.arena.singleton(class)
        };
        Value::Obj(obj)
    }

    /// Whether the whole end-of-turn chain is executable: the move-queue item and the `ReceiveActionEndTurn` receiver
    /// must both be real blueprint functions (not emitter stubs).
    pub fn end_turn_ready(&self, vm: &Vm) -> bool {
        entry_ready(vm, "BP_PlayerMoves", "AddMoveToPlayerMoveQueue")
            && entry_ready(vm, "BP_OnlineMatch", "ReceiveActionEndTurn")
    }

    /// `host_base.py::reset_budget` (1464-1471): start a new action's call budget and refresh the turn number the
    /// blueprint reads through `GameStateRef.GetTurnNumber` (`CurrentTurnNumberInBattle`).
    pub fn prepare(&mut self, vm: &mut Vm) {
        vm.reset_budget();
        let turn = vm.state.turn;
        self.put(vm, self.game_state_ref, "CurrentTurnNumberInBattle", Value::Int(turn));
        // RefreshMirror for the logic object (host_base.py:615-616): myRealSide follows the engine's current side.
        let current = vm.state.current as i32;
        self.put(vm, self.logic, "myRealSide", Value::Int(current));
    }

    /// `engine.py::_mirror_action_in_progress` (573-576): the client's `IsActionProcess` reads BP_GameState_Battle's
    /// `ActionProcess` variable, kept at the engine's "an action is being applied" flag.
    pub fn set_action_process(&mut self, vm: &mut Vm, in_progress: bool) {
        self.put(vm, self.game_state_ref, "ActionProcess", Value::Bool(in_progress));
    }

    /// `host_base.py::set_choose_one` (1298-1302): the client's pick of a choose-one card's branch.
    pub fn set_choose_one(&mut self, vm: &mut Vm, card_id: i32, branch: i32) {
        if let Some(mirror) = self.mirror_of(vm, card_id) {
            if std::env::var("KARDS_CHOOSE_TRACE").is_ok() {
                eprintln!("[choose] set card={} mirror={} branch={}", card_id, mirror, branch);
            }
            self.put(vm, mirror, "ChooseOne", Value::Int(branch));
        }
    }

    // ---- action entries (batch 1) --------------------------------------------------------------------------------

    /// `host_base.py::invoke_start_turn` (866-887): `BP_Logic.DoOnStartOfTurn()` then
    /// `BP_Logic.StartTurnBySide(side)` — the bonds, kredit slots, start-of-turn events, haste and draw are the
    /// blueprint's own. `None` when the blueprint function is not available.
    pub fn invoke_start_turn(&mut self, vm: &mut Vm, side: Side) -> Option<bool> {
        if !entry_exists(vm, "BP_Logic", "StartTurnBySide") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let side_number = side as i32;
        self.put(vm, self.logic, "mySide", Value::Int(side_number));
        self.put(vm, self.logic, "enemySide", Value::Int(3 - side_number));
        self.put(vm, self.game_state_ref, "IsLocalClientTurn", Value::Bool(true));
        self.refresh_deck_ids(vm);
        self.refresh_all_mirrors(vm);
        if entry_exists(vm, "BP_Logic", "DoOnStartOfTurn") {
            call_entry(vm, "BP_Logic.DoOnStartOfTurn", Value::Obj(self.logic), Vec::new());
        }
        call_entry(vm, "BP_Logic.StartTurnBySide", Value::Obj(self.logic), vec![Value::Int(side_number)]);
        Some(true)
    }

    /// `host_base.py::invoke_attempt_to_attack` (1205-1220): `BP_PlayerMoves.AttemptToAttack(attacker, defender)`
    /// checks the attack and queues it; the resolution is [`HostObjects::invoke_attack_card`]. The blueprint reports
    /// legality through its `ref success` out parameter.
    pub fn invoke_attempt_to_attack(&mut self, vm: &mut Vm, attacker_id: i32, defender_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_PlayerMoves", "AttemptToAttack") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        self.refresh_all_mirrors(vm);
        let recv = self.temp_player_moves(vm);
        call_entry_out_bool(
            vm,
            "BP_PlayerMoves.AttemptToAttack",
            Value::Obj(recv),
            vec![Value::Int(attacker_id), Value::Int(defender_id)],
            0,
        )
    }

    /// `host_base.py::invoke_attack_card` (1222-1237): `BP_CardFunctions.AttackCard(attacker; ref defenderCardID; ref
    /// success)` resolves the whole attack (damage, shock, destruction, triggers). Returns the blueprint's `success`.
    pub fn invoke_attack_card(&mut self, vm: &mut Vm, attacker_id: i32, defender_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "AttackCard") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        self.refresh_all_mirrors(vm);
        // Python boxes `defenderCardID` and `success` in two `Ref` out slots that carry their current value in
        // (`Ref(lambda: box["def"], ...)`; box starts at `defender_id` / False), so the callee reads them before it
        // writes them (host_base.py:1229-1234). The result is the second out slot (`success`).
        let (_, outs) = call_entry_with_out_init(
            vm,
            "BP_CardFunctions.AttackCard",
            Value::Obj(self.card_functions),
            vec![Value::Int(attacker_id)],
            &[Value::Int(defender_id), Value::Bool(false)],
        )?;
        let _defender = outs.first().cloned().unwrap_or(Value::Int(defender_id));
        let success = outs.get(1).map(|value| value.as_bool()).unwrap_or(false);
        if success {
            // AttackCard writes destruction/location through mirrors. Push those writes before consulting the
            // authoritative state so destruction bookkeeping sees the same result as the Python host.
            self.sync_all_back(vm);
        }
        if success && entry_ready(vm, "BP_GameState_Battle", "UpdateDestroyedCardsIDs") {
            for id in [attacker_id, defender_id] {
                if let Some(card) = vm.state.card(id).cloned().filter(|card| card.destroyed) {
                    call_entry(vm, "BP_GameState_Battle.UpdateDestroyedCardsIDs", Value::Obj(self.game_state_ref),
                        vec![Value::Int(card.id), Value::Int(card.owner as i32)]);
                }
            }
        }
        Some(success)
    }

    /// `host_base.py::invoke_move_card_to_frontline` (1192-1203): `BP_CardFunctions.MoveCardToFrontline(cardID, 0,
    /// oldLocation, newLocation, 0, 0)` — the movement cost, the same-turn rules and the move itself.
    ///
    /// The UFunction actually declares a seventh input (`force: bool`) that the Python host leaves out; the transpiled
    /// callee defaults a missing argument to its zero value (`emitter.py`), so the Rust call passes `false` explicitly.
    pub fn invoke_move_card_to_frontline(
        &mut self,
        vm: &mut Vm,
        card_id: i32,
        old_location: i32,
        new_location: i32,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "MoveCardToFrontline") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        self.refresh_all_mirrors(vm);
        call_entry(
            vm,
            "BP_CardFunctions.MoveCardToFrontline",
            Value::Obj(self.card_functions),
            vec![
                Value::Int(card_id),
                Value::Int(0),
                Value::Int(old_location),
                Value::Int(new_location),
                Value::Int(0),
                Value::Int(0),
                Value::Bool(false),
            ],
        )?;
        Some(true)
    }

    /// `host_base.py::check_move_card_to_frontline` (1176-1190): `BP_PlayerMoves.AttemptToMoveCardToFrontline(cardID,
    /// oldLocation, newLocation; ref success)` — the legality check only (no move happens).
    pub fn check_move_card_to_frontline(
        &mut self,
        vm: &mut Vm,
        card_id: i32,
        old_location: i32,
        new_location: i32,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_PlayerMoves", "AttemptToMoveCardToFrontline") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        self.refresh_all_mirrors(vm);
        let recv = self.player_moves(vm);
        call_entry_out_bool(
            vm,
            "BP_PlayerMoves.AttemptToMoveCardToFrontline",
            Value::Obj(recv),
            vec![Value::Int(card_id), Value::Int(old_location), Value::Int(new_location)],
            0,
        )
    }

    /// `host_base.py::location_is_full` (1163-1174): `BP_CardFunctions.IsLocationFull(location; ref isFull)` — whether
    /// a client location (5/6 support line, 7 frontline) has no room. Python's box defaults to `true`, so an unavailable
    /// out parameter answers `true`.
    pub fn location_is_full(&mut self, vm: &mut Vm, location: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "IsLocationFull") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let (_, outs) = call_entry(
            vm,
            "BP_CardFunctions.IsLocationFull",
            Value::Obj(self.card_functions),
            vec![Value::Int(location)],
        )?;
        Some(outs.first().map(|value| value.as_bool()).unwrap_or(true))
    }

    /// `host_base.py::invoke_bare_event` (849-864): run one card's own event function (a "bare" event that is not a
    /// registered trigger), passing the card's mirror as the receiver. Returns whether the handler was invoked.
    pub fn invoke_bare_event(&mut self, vm: &mut Vm, card_id: i32, name: &str, args: Vec<Value>) -> bool {
        let Some(card) = vm.state.card(card_id).cloned() else { return false };
        let entry = format!("{}.{}", card.def_id, name);
        if resolve_entry(vm, &entry).is_none() {
            return false;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let Some(mirror) = self.mirror_of(vm, card_id) else { return false };
        let invoked = call_entry(vm, &entry, Value::Obj(mirror), args).is_some();
        if invoked {
            if std::env::var("KARDS_KEYWORD_TRACE").is_ok() && card_id == 34 {
                let abilities = get_var(vm, mirror, "receivedAbilitiesFromCards");
                let detail = match abilities {
                    Value::List(id) => {
                        let outer = vm.arena.list(id).to_vec();
                        let render = |value: &Value, vm: &Vm| match value { Value::Str(id) => format!("Str({}={})", id, vm.program.string(*id)), other => format!("{:?}", other) };
                        let nested: Vec<String> = outer.iter().map(|value| match value {
                            Value::List(inner) => {
                                let pairs = vm.arena.list(*inner).iter().map(|pair| match pair { Value::List(id) => vm.arena.list(*id).iter().map(|v| render(v, vm)).collect::<Vec<_>>().join(","), other => render(other, vm) }).collect::<Vec<_>>();
                                format!("{:?}", pairs)
                            }
                            other => render(other, vm)
                        }).collect();
                        format!("{:?}", nested)
                    }
                    other => format!("{:?}", other)
                };
                eprintln!("[kw-event] {} hasShock={:?} abilities={}", name, get_var(vm, mirror, "hasShock"), detail);
            }
            // Python pushes what the handler wrote into the mirror back into the engine (`sync_back`, host_base.py:860)
            self.sync_back(vm, card_id);
        }
        invoked
    }

    // ---- action entries (batch 3: the engine-driven damage / destroy / discard / draw helpers) -------------------
    //
    // These are the `invoke_*` wrappers Python's `engine.py` and `host_prims_*.py` call from inside the engine's rules
    // (damage, destruction, discard, draw, spawn, retreat, bare events). They are not on the packet-dispatch path yet,
    // so `session.rs` does not call them; they follow exactly the same host convention as the batch-1 entries
    // (`host_base.py:975-1067`). `None` always means "the blueprint function is not available".

    /// `host_base.py::invoke_play_card` (934-973): a play from hand called directly (no move queue) —
    /// `BP_PlayerMoves.AttemptToPlayFinal(cardToPlay; ref canPlay; ref targetCardID)` is the legality check (the target
    /// the blueprint accepted comes back in `targetCardID`), then `BP_CardFunctions.PlayCardFromHand(cardID, 0,
    /// locationNumber, target, 0, False)` resolves it (cost, placement, `OnPlayedFromHand`). Returns whether the play
    /// was legal, `None` when the blueprint functions are not available.
    pub fn invoke_play_card(
        &mut self,
        vm: &mut Vm,
        card_id: i32,
        location_number: i32,
        target_id: i32,
        choice_index: i32,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_PlayerMoves", "AttemptToPlayFinal") {
            return None;
        }
        if !entry_exists(vm, "BP_CardFunctions", "PlayCardFromHand") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let card = vm.state.card(card_id)?.clone();
        let Some(mirror) = self.mirror_of(vm, card_id) else { return None };
        // the client's pick of a choose-one card's branch (wire field '3') is the card's ChooseOne before the play
        if choice_index >= 0 {
            self.put(vm, mirror, "ChooseOne", Value::Int(choice_index));
        }
        // the drop location of a card is the HQ of the side that plays it (ECardLocationEnum: 5 = HQLeft, 6 = HQRight)
        let temp_location = if card.owner == Side::Left { 5 } else { 6 };
        self.put(vm, mirror, "tempCardLocation", Value::Int(temp_location));
        // the target the player picked is the card's `targetOverride`; the card's CanPlayFromHand and its effect read it
        // back through GetTargetedCard
        let chosen = self.target_obj(vm, target_id);
        let override_value = match chosen {
            Some(obj) => Value::Obj(obj),
            None => Value::None,
        };
        self.put(vm, mirror, "targetOverride", override_value);
        if chosen.is_some() {
            self.can_play_from_hand(vm, card_id, chosen);
        }
        let recv = self.player_moves(vm);
        let (_, outs) = call_entry(
            vm,
            "BP_PlayerMoves.AttemptToPlayFinal",
            Value::Obj(recv),
            vec![Value::Obj(mirror)],
        )?;
        let can_play = outs.first().map(|value| value.as_bool()).unwrap_or(false);
        if !can_play {
            return Some(false);
        }
        let accepted_target = outs
            .get(1)
            .map(|value| value.as_int())
            .unwrap_or(if target_id > 0 { target_id } else { 0 });
        // the play itself reads live card values (cost, keywords, ...): refresh the mirrors first
        self.refresh_all_mirrors(vm);
        call_entry(
            vm,
            "BP_CardFunctions.PlayCardFromHand",
            Value::Obj(self.card_functions),
            vec![
                Value::Int(card_id),
                Value::Int(0),
                Value::Int(location_number),
                Value::Int(accepted_target),
                Value::Int(0),
                Value::Bool(false),
            ],
        )?;
        Some(true)
    }

    /// `host_base.py::can_play_from_hand` (799-833): run the card's own `CanPlayFromHand(ref canPlay; ref reason)`
    /// with the candidate target parked in the mirror's `currentTarget` (restored afterwards). Returns `(can, reason)`;
    /// a card without the function is always playable (the Python host's same default).
    pub fn can_play_from_hand(&mut self, vm: &mut Vm, card_id: i32, target: Option<ObjId>) -> (bool, Option<String>) {
        let Some(card) = vm.state.card(card_id).cloned() else { return (false, None) };
        let entry = format!("{}.CanPlayFromHand", card.def_id);
        if resolve_entry(vm, &entry).is_none() {
            return (true, None);
        }
        let Some(mirror) = self.mirror_of(vm, card_id) else { return (false, None) };
        let previous = get_var(vm, mirror, "currentTarget");
        self.set_current_target(vm, card_id, target);
        self.prepare(vm);
        let result = call_entry(vm, &entry, Value::Obj(mirror), Vec::new());
        // the caller's previous target comes back (Python restores it in a `finally`)
        self.put(vm, mirror, "currentTarget", previous);
        match result {
            Some((_, outs)) => {
                let can = outs.first().map(|value| value.as_bool()).unwrap_or(false);
                let reason = outs.get(1).and_then(|value| text_of(vm, value));
                (can, reason)
            }
            // Python treats an exception in a card's CanPlayFromHand as "playable" (`except Exception: return (True, reason)`)
            None => (true, None),
        }
    }

    /// Set the choose-one branch on a speculative mirror before querying the card's own
    /// target predicate. The returned previous value lets a caller restore the probe mirror.
    pub fn set_choose_one_index(&mut self, vm: &mut Vm, card_id: i32, index: Option<i32>) -> Option<Value> {
        let mirror = self.mirror_of(vm, card_id)?;
        let previous = get_var(vm, mirror, "ChooseOne");
        self.put(vm, mirror, "ChooseOne", index.map(Value::Int).unwrap_or(Value::None));
        Some(previous)
    }

    /// `host_base.py::set_current_target` (775-779): the candidate target a card's `CanPlayFromHand` reads back.
    pub fn set_current_target(&mut self, vm: &mut Vm, card_id: i32, target: Option<ObjId>) {
        if let Some(mirror) = self.mirror_of(vm, card_id) {
            let value = match target {
                Some(obj) => Value::Obj(obj),
                None => Value::None,
            };
            self.put(vm, mirror, "currentTarget", value);
        }
    }

    /// `host_base.py::target_obj` (785-797): the mirror of a play target — a card, or the synthetic HQ object (whose
    /// `defense` is refreshed from the engine) when the wire target is an HQ card id.
    pub fn target_obj(&mut self, vm: &mut Vm, target_id: i32) -> Option<ObjId> {
        if target_id <= 0 {
            return None;
        }
        if vm.state.card(target_id).is_some() {
            return self.mirror_of(vm, target_id);
        }
        for side in [Side::Left, Side::Right] {
            if vm.state.player(side).hq_card_id != target_id {
                continue;
            }
            let hq = if side == Side::Left { self.hq_left } else { self.hq_right };
            let defense = vm.state.player(side).hq_defense;
            self.put(vm, hq, "defense", Value::Int(defense));
            return Some(hq);
        }
        None
    }

    /// `host_base.py::invoke_damage_card` (988-998): `BP_CardFunctions.DamageCard(card, amount, damagerCardID,
    /// isRedirected)` — the damage, the on-deal-damage events and the destruction are the blueprint's own.
    pub fn invoke_damage_card(
        &mut self,
        vm: &mut Vm,
        card_id: i32,
        amount: i32,
        damager_id: i32,
        redirected: bool,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "DamageCard") {
            return None;
        }
        self.prepare(vm);
        let card = self.mirror_or_none(vm, card_id);
        // Python passes four inputs (the UFunction's `fromFight` / `isFightDefenderDamage` default to False) and leaves
        // the `out targetDestroyed` reference at its False default.
        call_entry_with_out_init(
            vm,
            "BP_CardFunctions.DamageCard",
            Value::Obj(self.card_functions),
            vec![card, Value::Int(amount), Value::Int(damager_id), Value::Bool(redirected)],
            &[Value::Bool(false)],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_destroy_card` (1000-1011): `BP_CardFunctions.DestroyCard(card, destroyerCard)`.
    pub fn invoke_destroy_card(&mut self, vm: &mut Vm, card_id: i32, destroyer_id: Option<i32>) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "DestroyCard") {
            return None;
        }
        self.prepare(vm);
        let card = self.mirror_or_none(vm, card_id);
        let destroyer = match destroyer_id {
            Some(id) => self.mirror_or_none(vm, id),
            None => Value::None,
        };
        call_entry(
            vm,
            "BP_CardFunctions.DestroyCard",
            Value::Obj(self.card_functions),
            vec![card, destroyer],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_discard_card_from_hand` (1013-1023):
    /// `BP_CardFunctions.DiscardCardFromHand(cardID, discarderID, skipSubAction, ForceDiscard)`.
    pub fn invoke_discard_card_from_hand(&mut self, vm: &mut Vm, card_id: i32, discarder_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "DiscardCardFromHand") {
            return None;
        }
        self.prepare(vm);
        // the UFunction's `out success` reference starts at its False default (Python passes no ref for it)
        call_entry_with_out_init(
            vm,
            "BP_CardFunctions.DiscardCardFromHand",
            Value::Obj(self.card_functions),
            vec![Value::Int(card_id), Value::Int(discarder_id), Value::Bool(false), Value::Bool(false)],
            &[Value::Bool(false)],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_remove_card_from_board` (1025-1037): `BP_CardFunctions.RemoveCardFromBoard(cardID,
    /// discarderID; ref qqq)` — a card on the board/frontline leaves it for the discard pile, with the blueprint's
    /// events. Python seeds the `ref qqq` out slot with `False` (`Ref(lambda: False, ...)`).
    pub fn invoke_remove_card_from_board(&mut self, vm: &mut Vm, card_id: i32, discarder_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "RemoveCardFromBoard") {
            return None;
        }
        self.prepare(vm);
        call_entry_with_out_init(
            vm,
            "BP_CardFunctions.RemoveCardFromBoard",
            Value::Obj(self.card_functions),
            vec![Value::Int(card_id), Value::Int(discarder_id)],
            &[Value::Bool(false)],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_discard_card_from_deck` (1039-1050): `BP_CardFunctions.DiscardCardFromDeck(cardID,
    /// discarderID, skipTriggers)`; the blueprint deck array is refreshed from the engine first.
    pub fn invoke_discard_card_from_deck(&mut self, vm: &mut Vm, card_id: i32, discarder_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "DiscardCardFromDeck") {
            return None;
        }
        self.refresh_deck_ids(vm);
        self.prepare(vm);
        // `skipVisuals` is the UFunction's fourth input and defaults to False; `out success` starts at False
        call_entry_with_out_init(
            vm,
            "BP_CardFunctions.DiscardCardFromDeck",
            Value::Obj(self.card_functions),
            vec![Value::Int(card_id), Value::Int(discarder_id), Value::Bool(false)],
            &[Value::Bool(false)],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_draw_cards` (1069-1081): `BP_CardFunctions.DrawCardsFromDeckBySide(instigatorID, side,
    /// numCards, cardSeen, OpponentDraw, drawDelay)`; fatigue and the hand limit are the blueprint's.
    pub fn invoke_draw_cards(
        &mut self,
        vm: &mut Vm,
        side: Side,
        count: i32,
        instigator_id: i32,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "DrawCardsFromDeckBySide") {
            return None;
        }
        self.refresh_deck_ids(vm);
        self.prepare(vm);
        // The UFunction's `out cardsIDs` array reference starts empty; Python passes it as no ref, so the transpiled
        // callee sees its `$array` default (an empty list).
        let no_ids = Value::List(vm.arena.alloc_list(Vec::new()));
        call_entry_with_out_init(
            vm,
            "BP_CardFunctions.DrawCardsFromDeckBySide",
            Value::Obj(self.card_functions),
            vec![
                Value::Int(instigator_id),
                Value::Int(side as i32),
                Value::Int(count),
                Value::Bool(false),
                Value::Bool(false),
                Value::Float(0.0),
            ],
            &[no_ids],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_spawn_card_in_hand` (1052-1067): `BP_CardFunctions.SpawnCardinHandbySide(side, card_name,
    /// spawnerID, CardSeen, SkipDrawAnimation, fromOppositeSide, newCardText, salvageFaction; out campaignName, out
    /// spawnedCardID)`. Returns the spawned card id (0 when the blueprint created none, like Python's `int(...) or None`).
    pub fn invoke_spawn_card_in_hand(
        &mut self,
        vm: &mut Vm,
        side: Side,
        name: &str,
        spawner_id: i32,
    ) -> Option<i32> {
        if !entry_exists(vm, "BP_CardFunctions", "SpawnCardinHandbySide") {
            return None;
        }
        self.prepare(vm);
        let name = text_value(vm, name);
        let empty_text = text_value(vm, "");
        // `out campaignName` / `out spawnedCardID` start at the Python host's defaults ("" / 0)
        let (_, outs) = call_entry_with_out_init(
            vm,
            "BP_CardFunctions.SpawnCardinHandbySide",
            Value::Obj(self.card_functions),
            vec![
                Value::Int(side as i32),
                name,
                Value::Int(spawner_id),
                Value::Bool(false),
                Value::Bool(true),
                Value::Bool(false),
                empty_text.clone(),
                Value::Int(0),
            ],
            &[empty_text, Value::Int(0)],
        )?;
        Some(outs.get(1).map(|value| value.as_int()).unwrap_or(0))
    }

    /// `host_base.py::invoke_draw_specific_card` (1132-1148): the client's pick of a look-at-the-top card is
    /// `BP_CardFunctions.ExecuteScryingEffectBySide(cardToDrawID, cardPlayed, side)`.
    pub fn invoke_draw_specific_card(
        &mut self,
        vm: &mut Vm,
        side: Side,
        card_id: i32,
        instigator_id: i32,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "ExecuteScryingEffectBySide") {
            return None;
        }
        self.prepare(vm);
        let played = if instigator_id != 0 { self.mirror_or_none(vm, instigator_id) } else { Value::None };
        call_entry(
            vm,
            "BP_CardFunctions.ExecuteScryingEffectBySide",
            Value::Obj(self.card_functions),
            vec![Value::Int(card_id), played.clone(), Value::Int(side as i32)],
        )?;
        // BP_PlayerMoves resumes at pc 10582 after this selection. That continuation first
        // runs AfterWaitCardPlayFromHand when the played card deferred its other-card triggers
        // until the selection finished, then proceeds to HandleExtraPlayTriggersAfterSelectHandCard.
        let execute_wait = call_entry_out_bool(
            vm,
            "BP_GameState_Battle.GetExecuteWaitPlayFromHand",
            Value::Obj(self.game_state_ref),
            vec![],
            0,
        ).unwrap_or(false);
        if execute_wait && entry_exists(vm, "BP_CardFunctions", "AfterWaitCardPlayFromHand") {
            call_entry(
                vm,
                "BP_CardFunctions.AfterWaitCardPlayFromHand",
                Value::Obj(self.card_functions),
                vec![played.clone(), Value::Int(card_id)],
            )?;
        }
        // BP_PlayerMoves continues here after a deck selection and resumes the queued play triggers.
        if entry_exists(vm, "BP_CardFunctions", "HandleExtraPlayTriggersAfterSelectHandCard") {
            call_entry(vm, "BP_CardFunctions.HandleExtraPlayTriggersAfterSelectHandCard",
                Value::Obj(self.card_functions), vec![played])?;
        }
        Some(true)
    }

    /// `host_base.py::invoke_make_card_retreat` (1150-1161): `BP_CardFunctions.MakeCardRetreat(cards, instigatorID)` —
    /// `cards` is a const-reference input (the emitter classifies `CPF_ConstParm+ReferenceParm` as an input, so the
    /// callee takes it at slot 1 and `instigatorID` at slot 2; `params=3`).
    pub fn invoke_make_card_retreat(&mut self, vm: &mut Vm, card_id: i32) -> Option<bool> {
        if !entry_exists(vm, "BP_CardFunctions", "MakeCardRetreat") {
            return None;
        }
        self.prepare(vm);
        let Some(mirror) = self.mirror_of(vm, card_id) else { return None };
        let cards = Value::List(vm.arena.alloc_list(vec![Value::Obj(mirror)]));
        call_entry(
            vm,
            "BP_CardFunctions.MakeCardRetreat",
            Value::Obj(self.card_functions),
            vec![cards, Value::Int(0)],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_card_played_from_hand` (1243-1254): `BP_CardFunctions.CardPlayedFromHand(cardPlayed,
    /// targetCardID)` — the blueprint's own before/after-play broadcast. Returns whether the entry was invoked.
    pub fn invoke_card_played_from_hand(&mut self, vm: &mut Vm, card_id: i32) -> bool {
        if !entry_exists(vm, "BP_CardFunctions", "CardPlayedFromHand") {
            return false;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let Some(mirror) = self.mirror_of(vm, card_id) else { return false };
        call_entry(
            vm,
            "BP_CardFunctions.CardPlayedFromHand",
            Value::Obj(self.card_functions),
            vec![Value::Obj(mirror), Value::Int(-1)],
        )
        .is_some()
    }

    /// `host_base.py::invoke_on_enter_play` (1239-1241): `method` is the client's `EOnEnterPlayMethod` (1 =
    /// OnPlayedFromHand).
    pub fn invoke_on_enter_play(&mut self, vm: &mut Vm, card_id: i32, method: i32) {
        self.invoke_bare_event(vm, card_id, "OnEnterPlay", vec![Value::Int(method)]);
    }

    /// `host_base.py::invoke_on_leave_board_or_owner` (1256-1258): `method` is the client's `EOnLeavePlayMethod` (1 =
    /// OnDestroyed).
    pub fn invoke_on_leave_board_or_owner(&mut self, vm: &mut Vm, card_id: i32, going_to_location: i32, method: i32) {
        self.invoke_bare_event(
            vm,
            card_id,
            "OnLeaveBoardOrOwner",
            vec![Value::Int(going_to_location), Value::Int(method)],
        );
    }

    /// `host_base.py::invoke_on_move_to_frontline` (1260-1262).
    pub fn invoke_on_move_to_frontline(&mut self, vm: &mut Vm, card_id: i32, force_move: bool, move_cost: i32) {
        self.invoke_bare_event(
            vm,
            card_id,
            "OnMoveToFrontline",
            vec![Value::Bool(force_move), Value::Int(move_cost)],
        );
    }

    /// `host_base.py::invoke_on_move_from_frontline` (1264-1266).
    pub fn invoke_on_move_from_frontline(&mut self, vm: &mut Vm, card_id: i32) {
        self.invoke_bare_event(vm, card_id, "OnMoveFromFrontline", Vec::new());
    }

    /// The mirror of an engine card, or `None` when the card does not exist (the Python host also passes `None` when a
    /// target card is absent).
    fn mirror_or_none(&mut self, vm: &mut Vm, card_id: i32) -> Value {
        match self.mirror_of(vm, card_id) {
            Some(obj) => Value::Obj(obj),
            None => Value::None,
        }
    }

    // ---- action entries (ActionValue struct arrays) --------------------------------------------------------------

    /// One `ActionValue` struct with `name` + `value` (an int field), e.g. `{'name': 'cardID', 'value': 5}`.
    /// The struct is a list of `[key, value]` pair lists (the emitter's struct representation, see the module docs).
    pub fn action_value_int(&mut self, vm: &mut Vm, name: &str, value: i32) -> Value {
        let key_name = text_value(vm, "name");
        let key_value = text_value(vm, "value");
        let name_text = text_value(vm, name);
        let mut pairs = Vec::with_capacity(2);
        let pair = vm.arena.alloc_list(vec![key_name, name_text]);
        pairs.push(Value::List(pair));
        let pair = vm.arena.alloc_list(vec![key_value, Value::Int(value)]);
        pairs.push(Value::List(pair));
        Value::List(vm.arena.alloc_list(pairs))
    }

    /// One `ActionValue` struct with `name` + `text` (a string field), e.g. `{'name': 'location', 'text': 'hand_left'}`.
    pub fn action_value_text(&mut self, vm: &mut Vm, name: &str, text: &str) -> Value {
        let key_name = text_value(vm, "name");
        let key_text = text_value(vm, "text");
        let name_text = text_value(vm, name);
        let value_text = text_value(vm, text);
        let mut pairs = Vec::with_capacity(2);
        let pair = vm.arena.alloc_list(vec![key_name, name_text]);
        pairs.push(Value::List(pair));
        let pair = vm.arena.alloc_list(vec![key_text, value_text]);
        pairs.push(Value::List(pair));
        Value::List(vm.arena.alloc_list(pairs))
    }

    /// One `ActionValue` struct carrying `name` + `text` + `value` (`{'name': 'side', 'text': 'Left', 'value': -1}`,
    /// host_base.py:926-927).
    pub fn action_value_text_and_int(&mut self, vm: &mut Vm, name: &str, text: &str, value: i32) -> Value {
        let key_name = text_value(vm, "name");
        let key_text = text_value(vm, "text");
        let key_value = text_value(vm, "value");
        let name_text = text_value(vm, name);
        let value_text = text_value(vm, text);
        let mut pairs = Vec::with_capacity(3);
        let pair = vm.arena.alloc_list(vec![key_name, name_text]);
        pairs.push(Value::List(pair));
        let pair = vm.arena.alloc_list(vec![key_text, value_text]);
        pairs.push(Value::List(pair));
        let pair = vm.arena.alloc_list(vec![key_value, Value::Int(value)]);
        pairs.push(Value::List(pair));
        Value::List(vm.arena.alloc_list(pairs))
    }

    /// `host_base.py::invoke_online_card_selected` (1119-1130): `BP_OnlineMatch.OpponentActionsCardToDrawSelected(
    /// 'XActionCardToDrawSelected', <ActionValue array>)` — the client's pick of a `select card to draw` option.
    pub fn invoke_online_card_selected(
        &mut self,
        vm: &mut Vm,
        source_id: i32,
        selected_id: i32,
        name: &str,
        is_effect: bool,
    ) -> Option<bool> {
        if !entry_exists(vm, "BP_OnlineMatch", "OpponentActionsCardToDrawSelected") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        let mut values = Vec::with_capacity(4);
        values.push(self.action_value_int(vm, "cardTriggeringDraw", source_id));
        values.push(self.action_value_int(vm, "cardToDraw", selected_id));
        values.push(self.action_value_text(vm, "cardNameToSpawn", name));
        if is_effect {
            // Python appends `{'name': '3', 'text': '1', 'value': 1}` for an effect pick
            values.push(self.action_value_text_and_int(vm, "3", "1", 1));
        }
        let values = Value::List(vm.arena.alloc_list(values));
        let action_text = text_value(vm, "XActionCardToDrawSelected");
        call_entry_with_out_init(
            vm,
            "BP_OnlineMatch.OpponentActionsCardToDrawSelected",
            Value::Obj(self.online_match),
            vec![action_text],
            &[values],
        )?;
        Some(true)
    }

    /// `host_base.py::invoke_end_turn` (903-932). The client's end turn is a player-move queue item:
    /// `BP_PlayerMoves.AddMoveToPlayerMoveQueue(None, "endTurn:<side>:<reason>", 0, 0, 0, 0, 0)` runs the end-of-turn
    /// events, then `BP_OnlineMatch.ReceiveActionEndTurn(<ActionValue array>)` clears the expired countermeasures
    /// without refunding kredits, then `BP_GameState_Battle.ResetCardsCreatedThisTurn()`.
    ///
    /// The receiver's `ActionValue` array is a by-reference out parameter in Python (`_ValueRef`), so it is passed
    /// through [`Vm::call_blueprint_with_outs_init`] as the callee's out-slot initial value.
    pub fn invoke_end_turn(&mut self, vm: &mut Vm, side: Side, reason: &str) -> Option<bool> {
        if !entry_exists(vm, "BP_PlayerMoves", "AddMoveToPlayerMoveQueue") {
            return None;
        }
        if !entry_exists(vm, "BP_OnlineMatch", "ReceiveActionEndTurn") {
            return None;
        }
        self.ensure_installed(vm);
        self.refresh_deck_ids(vm);
        self.refresh_all_mirrors(vm);
        self.prepare(vm);
        let action = format!("endTurn:{}:{}", side_name(side), reason);
        if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
            eprintln!("[end-turn] side={} reason={}", side_name(side), reason);
        }
        let action = text_value(vm, &action);
        let recv = self.player_moves(vm);
        call_entry(
            vm,
            "BP_PlayerMoves.AddMoveToPlayerMoveQueue",
            Value::Obj(recv),
            vec![
                Value::None,
                action,
                Value::Int(0),
                Value::Int(0),
                Value::Int(0),
                Value::Int(0),
                Value::Int(0),
            ],
        )?;
        // the receiver reads the action's side from its ActionValue array (`[{'name': 'side', 'text': 'Left',
        // 'value': -1}]`; the -1 marks "not a card id")
        let value = self.action_value_text_and_int(vm, "side", side_name(side), -1);
        let values = Value::List(vm.arena.alloc_list(vec![value]));
        call_entry_with_out_init(
            vm,
            "BP_OnlineMatch.ReceiveActionEndTurn",
            Value::Obj(self.online_match),
            Vec::new(),
            &[values],
        )?;
        // the client resets the per-turn card creation counter on the end-of-turn action
        if entry_exists(vm, "BP_GameState_Battle", "ResetCardsCreatedThisTurn") {
            call_entry(
                vm,
                "BP_GameState_Battle.ResetCardsCreatedThisTurn",
                Value::Obj(self.game_state_ref),
                Vec::new(),
            );
        }
        Some(true)
    }

    /// `host_base.py::invoke_online_play_card` (1108-1117): `BP_OnlineMatch.OpponentActionsPlayCard(
    /// 'XActionPlayCardFromHand', <ActionValue array>)`; returns whether the card left the hand (the blueprint performs
    /// the play itself, including its trigger dispatch).
    pub fn invoke_online_play_card(&mut self, vm: &mut Vm, action: &ActionVerbose) -> Option<bool> {
        if !entry_exists(vm, "BP_OnlineMatch", "OpponentActionsPlayCard") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        // `OpponentActionsPlayCard` can synchronously run a Gotcha such as AIRSTRIKE, which moves the
        // just-played unit back to its owner's hand.  The card then ends in Hand even though the play
        // was processed.  `PlayCardFromHand` stamps this field before dispatching played-card triggers;
        // use that blueprint-side evidence as well as the final zone when reporting success.
        let played_turn_before = self.mirror_of(vm, action.card_id)
            .map(|mirror| get_var(vm, mirror, "enterPlayOnTurn").as_int())
            .unwrap_or(0);
        if entry_exists(vm, "BP_CardFunctions", "SetRightLeftMostWhenPlayed") {
            if let Some(card) = vm.state.card(action.card_id) {
                let location = if card.owner == Side::Left { 5 } else { 6 };
                if let Some(mirror) = self.mirror_of(vm, action.card_id) {
                    call_entry_with_out_init(vm, "BP_CardFunctions.SetRightLeftMostWhenPlayed",
                        Value::Obj(self.card_functions), vec![Value::Obj(mirror), Value::Int(location)], &[])?;
                }
            }
        }
        // the client's pick of a choose-one card's branch is the card's ChooseOne before the play
        self.set_choose_one(vm, action.card_id, action.choose_one_index.unwrap_or(0));
        let mut values = Vec::with_capacity(4);
        for (name, value) in [
            ("cardID", action.card_id),
            ("locationNumber", action.location_number.unwrap_or(0)),
            ("targetCardID", action.target_card_id.unwrap_or(0)),
            ("chooseOneIndex", action.choose_one_index.unwrap_or(0)),
        ] {
            values.push(self.action_value_int(vm, name, value));
        }
        let values = Value::List(vm.arena.alloc_list(values));
        if std::env::var("KARDS_HOST_TRACE").is_ok() {
            if let Value::List(list) = &values {
                for item in vm.arena.list(*list) {
                    let Value::List(pair_list) = item else { continue };
                    let mut desc = String::new();
                    for pair in vm.arena.list(*pair_list) {
                        let Value::List(pair_id) = pair else { continue };
                        let kv = vm.arena.list(*pair_id);
                        let render = |v: &Value| match v {
                            Value::Str(id) => text_of(vm, &Value::Str(*id)).unwrap_or_default(),
                            other => format!("{:?}", other),
                        };
                        desc.push_str(&format!("{}={} ", render(&kv[0]), render(&kv[1])));
                    }
                    eprintln!("[host] action value: {}", desc);
                }
            }
        }
        let action_text = text_value(vm, "XActionPlayCardFromHand");
        if std::env::var("KARDS_HOST_TRACE").is_ok() {
            eprintln!(
                "[host] OpponentActionsPlayCard(cardID={}, locationNumber={}, targetCardID={}, chooseOneIndex={})",
                action.card_id,
                action.location_number.unwrap_or(0),
                action.target_card_id.unwrap_or(0),
                action.choose_one_index.unwrap_or(0)
            );
        }
        call_entry_with_out_init(
            vm,
            "BP_OnlineMatch.OpponentActionsPlayCard",
            Value::Obj(self.online_match),
            vec![action_text],
            &[values],
        )?;
        let played_turn_after = self.mirror_of(vm, action.card_id)
            .map(|mirror| get_var(vm, mirror, "enterPlayOnTurn").as_int())
            .unwrap_or(0);
        let processed_by_blueprint = played_turn_after == vm.state.turn
            && played_turn_after != played_turn_before;
        Some(vm.state.card(action.card_id).map(|card| card.loc != Loc::Hand).unwrap_or(false)
            || processed_by_blueprint)
    }

    /// `host_base.py::invoke_online_play_gotcha` (1083-1106): `BP_OnlineMatch.ReceiveActionPlayCardFromHand(<ActionValue
    /// array>)` — a countermeasure played from hand is a switch, not a play. The receiver turns it on or off, pays or
    /// refunds its kredits, and the end of turn turns off the ones that did not trigger.
    pub fn invoke_online_play_gotcha(&mut self, vm: &mut Vm, action: &ActionVerbose) -> Option<bool> {
        if !entry_exists(vm, "BP_OnlineMatch", "ReceiveActionPlayCardFromHand") {
            return None;
        }
        self.ensure_installed(vm);
        self.prepare(vm);
        // Python passes only the fields its `verbose` dict carries, in this exact order (host_base.py:1091-1096): a
        // string field goes in as `text`, an int field as `value`.
        let mut values = Vec::new();
        values.push(self.action_value_int(vm, "cardID", action.card_id));
        if let Some(value) = action.instigator_id {
            values.push(self.action_value_int(vm, "instigatorID", value));
        }
        if let Some(location) = &action.location {
            values.push(self.action_value_text(vm, "location", location));
        }
        for (name, value) in [
            ("locationNumber", action.location_number),
            ("targetCardID", action.target_card_id),
            ("chooseOneIndex", action.choose_one_index),
            ("enterPlayOnTurn", action.enter_play_on_turn),
            ("nonVisualLocationNumber", action.non_visual_location_number),
            ("playedDirectly", action.played_directly),
            ("actionCancelled", action.action_cancelled),
        ] {
            if let Some(value) = value {
                values.push(self.action_value_int(vm, name, value));
            }
        }
        let values = Value::List(vm.arena.alloc_list(values));
        call_entry_with_out_init(
            vm,
            "BP_OnlineMatch.ReceiveActionPlayCardFromHand",
            Value::Obj(self.online_match),
            Vec::new(),
            &[values],
        )?;
        // the switch the receiver wrote on the card's mirror is the engine's state: copy it back before the next refresh
        // overwrites it (host_base.py:1102-1105)
        self.sync_back(vm, action.card_id);
        Some(true)
    }
}

/// The side name as the end-turn move action spells it (`"endTurn:Left:endTurnButton"`; Python `Side(int(side)).name`).
fn side_name(side: Side) -> &'static str {
    match side {
        Side::Left => "Left",
        Side::Right => "Right",
        Side::None_ => "None",
    }
}

/// `Trigger` (ERegisteredCardFunction, `kismet/sim/core.py:126-...`): the enum values are the keys of the blueprint's
/// `CardFunctionTriggers` map. The card definitions name the triggers as strings (`usedTriggers` in the capture), while
/// both `UpdateCardFunctionTriggerMap` and `FetchAllCardsWithEventTrigger` take the enum value, so registration has to
/// translate the name. Unreal enum names ignore case, so the lookup does too.
const TRIGGER_IDS: &[(&str, i32)] = &[
    ("NotAvailable", 0),
    ("CampaignOnEndOfGame", 1),
    ("CanOtherCardBeTargetted", 2),
    ("OnAfterDeckChanged", 3),
    ("OnAfterOtherCardAttacks", 4),
    ("OnAfterOtherCardChangeAttack", 5),
    ("OnAfterOtherCardDefenseIsSet", 6),
    ("OnAfterOtherCardGainDefense", 7),
    ("OnAfterOtherCardLeaveBoardOrOwner", 8),
    ("OnAfterOtherCardOperactionCostBuffsReset", 9),
    ("OnAfterOtherCardOperactionCostChanged", 10),
    ("OnAfterOtherCardSuppressed", 11),
    ("OnBeforeFullyRepaired", 12),
    ("OnBeforeOtherCardAttacks", 13),
    ("OnBeforeOtherCardDeploymentTrigger", 14),
    ("OnBeforeOtherCardDestroyed", 15),
    ("OnBeforeOtherCardGainDefense", 16),
    ("OnBeforeOtherCardGainDefenseAfterAdd", 17),
    ("OnBeforeOtherCardLoseMobilize", 18),
    ("OnBeforeOtherCardPlayedFromHand", 19),
    ("OnBeforeStartOfTurn", 20),
    ("OnCounterMeasureTriggered", 21),
    ("OnDeckShuffled", 22),
    ("OnDeploymentEffectTriggered", 23),
    ("OnDestructionEffectTriggered", 24),
    ("OnEndOfTurn", 25),
    ("OnFatigueDamage", 26),
    ("OnFrontlineOwnershipChange", 27),
    ("OnIntelTriggered", 28),
    ("OnOtherCardAblitiesChanged", 29),
    ("OnOtherCardAttackSwitchTarget", 30),
    ("OnOtherCardAttacks", 31),
    ("OnOtherCardBecomingVeteran", 32),
    ("OnOtherCardBlitzChange", 33),
    ("OnOtherCardConverted", 34),
    ("OnOtherCardCreatedAlterCard", 35),
    ("OnOtherCardDealDamage", 36),
    ("OnOtherCardDealDamageAddDamage", 37),
    ("OnOtherCardDealDamageAddDamageAfterCalc", 38),
    ("OnOtherCardDestroyed", 39),
    ("OnOtherCardDeveloped", 40),
    ("OnOtherCardDiscarded", 41),
    ("OnOtherCardDrawnFromDeck", 42),
    ("OnOtherCardEnterPlay", 43),
    ("OnOtherCardFullyRepaired", 44),
    ("OnOtherCardKreditCostChanged", 45),
    ("OnOtherCardLeaveBoardOrOwner", 46),
    ("OnOtherCardLocationMoved", 47),
    ("OnOtherCardLoseSmokescreen", 48),
    ("OnOtherCardMoveFromFrontline", 49),
    ("OnOtherCardMoveToFrontline", 50),
    ("OnOtherCardPlayedFromHand", 51),
    ("OnOtherCardReceiveDamage", 52),
    ("OnOtherCardReset", 53),
    ("OnOtherCardRetreat", 54),
    ("OnOtherCardRevealed", 55),
    ("OnOtherCardSalvaged", 56),
    ("OnOtherCardSpawnedInHand", 57),
    ("OnOtherCardSuppressed", 58),
    ("OnOtherCardSurvivedCombat", 59),
    ("OnOtherCovertCardPlayedFromHand", 60),
    ("OnOtherUnitPinned", 61),
    ("OnOtherUnitUnPinned", 62),
    ("OnStartOfGame", 63),
    ("OnStartofTurn", 64),
    ("OnOtherCovertCardSpawned", 65),
    ("OnOtherCardMovedToLocationInHand", 66),
    ("OnOtherCardForecasted", 67),
    ("OnOtherCardOperationKreditSpent", 68),
];

/// `Trigger` enum value for one `usedTriggers` name (case-insensitive; the capture spells `OnStartofTurn` while the
/// blueprint function is `OnStartOfTurn`).
pub fn trigger_id(name: &str) -> Option<i32> {
    TRIGGER_IDS
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
}

/// The packet fields `invoke_online_play_card` / `invoke_online_play_gotcha` marshal into the `ActionValue` array
/// (Python's `verbose` dict, `SimSession._play` in `kismet/sim/session.py:296-390`). A `None` field is one the packet
/// did not carry: Python only adds the `invoke_online_play_gotcha` fields that are present in `verbose`.
#[derive(Clone, Debug, Default)]
pub struct ActionVerbose {
    pub card_id: i32,
    pub instigator_id: Option<i32>,
    pub location: Option<String>,
    pub location_number: Option<i32>,
    pub target_card_id: Option<i32>,
    pub choose_one_index: Option<i32>,
    pub enter_play_on_turn: Option<i32>,
    pub non_visual_location_number: Option<i32>,
    pub played_directly: Option<i32>,
    pub action_cancelled: Option<i32>,
}

// ------------------------------------------------------------------------------------------------------------------
// object helpers
// ------------------------------------------------------------------------------------------------------------------

/// `H.obj("BP_Logic_C")`: the one object of a class (`arena.singleton`).
fn singleton_named(vm: &mut Vm, class: &str) -> ObjId {
    let class = intern_dynamic(vm, class).unwrap_or(0);
    vm.arena.singleton(class)
}

/// A plain blueprint object of a class (`KObj("UBaseCardObject_HQ")` in the Python host).
fn alloc_named(vm: &mut Vm, class: &str) -> ObjId {
    let class = intern_dynamic(vm, class).unwrap_or(0);
    vm.arena.alloc(Obj::new(class))
}
