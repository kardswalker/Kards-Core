//! The interpreter loop.
//!
//! Arguments live on one shared value stack instead of a fresh `Vec` per call: a 33-action Python match performs about
//! 300k calls per action, and an allocation for each of them dominates the loop (measured: 22 ns/instruction before,
//! see `examples/bench.rs`).

use crate::ir::{CallTarget, FuncId, Op, Program};
use crate::value::{Arena, Value};

/// What a primitive may read besides the arena: the program's interned strings and the card table.
pub struct PrimsCtx<'a> {
    pub strings: &'a [String],
    pub db: Option<&'a crate::carddb::CardDb>,
    pub state: &'a mut crate::state::GameState,
    /// Name of the blueprint function currently executing (diagnostic traces only).
    pub current_fn: Option<&'a str>,
    pub ending_turn_event: bool,
}

impl<'a> PrimsCtx<'a> {
    pub fn text(&self, id: crate::value::StrId) -> &str {
        self.strings.get(id as usize).map(|s| s.as_str()).unwrap_or("")
    }
}

/// What a primitive wants next.
///
/// The Python host lets a primitive call back into blueprint code (`h._invoke("ExecuteOnDealDamageAddDamage", ...)`),
/// but in Rust a primitive cannot borrow the VM. So the protocol is two-phase: the primitive either answers, or asks the
/// VM to run one blueprint function and hands control back through `resume`.
pub enum Prim {
    Done(Value),
    /// A primitive with several out parameters (`Split` returns `(bool, left, right)` in the Python host): when the
    /// vector is longer than the call site's out list the first value is the return value and the rest fill the out
    /// slots in order; otherwise every value fills an out slot and the return value is None (Python's `_apply`).
    DoneMulti(Vec<Value>),
    Invoke { func: FuncId, recv: Value, args: Vec<Value> },
}

/// Host primitives: the Rust counterpart of `host_prims_a/b/c.py` and the Kismet library helpers.
pub trait Builtins: Send {
    fn call(&mut self, id: u16, args: &[Value], arena: &mut Arena, ctx: &mut PrimsCtx) -> Prim;
    /// Clone a stateless or explicitly cloneable primitive table for isolated AI simulations.
    /// Stateful integrations can leave the default `None` and simply disable speculative cloning.
    fn clone_for_simulation(&self) -> Option<Box<dyn Builtins>> {
        None
    }
    /// Called with the result of the blueprint function the primitive asked for through `Prim::Invoke`.
    fn resume(&mut self, _id: u16, value: Value, _arena: &mut Arena, _ctx: &mut PrimsCtx) -> Prim {
        Prim::Done(value)
    }
}

/// Guards against a blueprint's mutual recursion running away (the Python host aborts an effect past a call budget).
const MAX_DEPTH: u32 = 512;

/// Host singletons that stand in for a `None` receiver, mirroring the Python host's dispatch fallback.
///
/// Blueprint accessors like `UtilityFunctions.GetCardFunctions` degrade to `None` (the actor spawn is not simulated),
/// and Python's dispatch then runs the target function with a *host singleton* as `self` (`host_base.py:1621-1637`,
/// step 2e: `cardsCheckFunctions`/`BP_CardFunctions` -> `card_functions`, `UtilityFunctions` -> `logic`,
/// `BP_GameState_Battle` -> `game_state_ref`). The IR resolves those calls statically, so the VM restores the same
/// receiver by module name whenever the receiver slot arrives as `None`. Without it every `cardFunctions.*` call
/// inside `BP_Logic.StartTurnBySide` silently does nothing (e.g. `BP_CardFunctions.DrawTopCardFromDeck` never draws).
#[derive(Clone, Copy, Default)]
pub struct HostReceiverIds {
    pub card_functions: Option<crate::value::ObjId>,
    pub game_state_ref: Option<crate::value::ObjId>,
    pub logic: Option<crate::value::ObjId>,
}

/// How many `KARDS_FN_TRACE` lines were printed so far (see `Vm::call`); keeps a debug run bounded.
static FN_TRACE_COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// One argument rendered for `KARDS_FN_TRACE_ARGS` (strings are resolved against the program table).
fn debug_value(program: &Program, arena: &Arena, value: &Value) -> String {
    match value {
        Value::None => "None".to_string(),
        Value::Int(v) => v.to_string(),
        Value::Bool(v) => v.to_string(),
        Value::Float(v) => format!("{:.2}", v),
        Value::Str(id) => format!("\"{}\"", program.string(*id)),
        Value::Obj(id) => format!("Obj#{id}"),
        Value::List(id) => format!("List#{id}[{}]", arena.list(*id).len()),
    }
}

pub struct Vm {
    pub program: std::sync::Arc<Program>,
    pub arena: Arena,
    pub state: crate::state::GameState,
    pub builtins: Box<dyn Builtins>,
    pub calls: u64,
    /// Instructions one `run()` may execute. The Python host aborts an effect past a call budget
    /// (`EffectBudgetException`); without the same guard, a blueprint loop waiting on an unimplemented primitive
    /// spins forever.
    pub budget: u64,
    pub deadline: Option<std::time::Instant>,
    /// Instructions spent since the last `reset_budget()`. Unlike `spent` this is not cleared per `run()`, so one
    /// action cannot burn unbounded time across many nested blueprint calls.
    pub total_spent: u64,
    pub total_budget: u64,
    /// The function currently executing (u32 FuncId); only used by the diagnostic traces.
    pub current_fn: Option<u32>,
    /// Active call chain (outermost first); diagnostics only.
    pub call_stack: Vec<u32>,
    spent: u64,
    /// Where the instruction budget tripped (function id, pc), for diagnosing a runaway blueprint loop.
    pub budget_hit: Option<(FuncId, u32)>,
    /// Every trigger handler this VM invoked successfully while [`Vm::trace_enabled`] is on. The replay driver clears
    /// it before each packet and drains it afterwards (`--trace-json`); with tracing off it stays empty.
    pub trigger_trace: Vec<crate::triggers::TriggerFired>,
    /// Record successful trigger handler invocations into [`Vm::trigger_trace`]. Off by default, so the normal replay
    /// path (and the `triggers_fired` statistics) is byte-for-byte unaffected.
    pub trace_enabled: bool,
    /// The card definition table, when the driver loaded one: primitives that need static card data
    /// (`GetStaticCard`, `IsChooseOneCard`, `SpawnObject`, ...) read it through [`PrimsCtx::db`].
    pub db: Option<std::sync::Arc<crate::carddb::CardDb>>,
    pub declarations: std::sync::Arc<crate::classvars::Declarations>,
    pub static_card_order: std::sync::Arc<[String]>,
    /// The host singletons that play `self` when a blueprint call's receiver slot arrives as `None`
    /// (see [`HostReceiverIds`]); the session installs them.
    pub host_receivers: HostReceiverIds,
    stack: Vec<Value>,
}

impl Vm {
    pub fn new(program: std::sync::Arc<Program>, builtins: Box<dyn Builtins>) -> Self {
        // dynamic string ids start after the program's own table (`Arena::string_sink` holds the dynamic entries)
        let string_base = program.strings.len();
        Vm {
            program,
            arena: Arena { string_base, ..Arena::default() },
            state: crate::state::GameState::new(0, 7000001, 7000002),
            builtins,
            calls: 0,
            // `KARDS_INSTR_BUDGET` is a diagnosis override: the reference budget is in *calls* (200_000 per effect), and
            // a card-play dispatch chain spends far more than the original 20k instruction guess.
            budget: std::env::var("KARDS_INSTR_BUDGET").ok().and_then(|value| value.parse().ok()).unwrap_or(3_000_000),
            deadline: None,
            total_spent: 0,
            // `KARDS_TOTAL_BUDGET` mirrors the reference host's per-effect budget: `reset_budget()` runs once per
            // action packet, so this bounds the *whole* action (all host entries it runs), not one entry. The old
            // 20M allowed one action to burn hundreds of millions of instructions across many entries (a frozen
            // `--full` replay then hit the replay's 60 s wall-clock guard).
            total_budget: std::env::var("KARDS_TOTAL_BUDGET").ok().and_then(|value| value.parse().ok()).unwrap_or(3_000_000),
            current_fn: None,
            call_stack: Vec::new(),
            spent: 0,
            budget_hit: None,
            trigger_trace: Vec::new(),
            trace_enabled: false,
            host_receivers: HostReceiverIds::default(),
            db: None,
            #[cfg(test)]
            declarations: std::sync::Arc::new(crate::classvars::fixture()),
            #[cfg(not(test))]
            declarations: std::sync::Arc::default(),
            static_card_order: std::sync::Arc::default(),
            stack: Vec::with_capacity(64),
        }
    }

    pub fn timed_out(&self) -> bool {
        self.deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline)
    }

    /// Make an isolated VM branch while sharing immutable program/CDO tables through their `Arc` handles.
    pub fn clone_for_simulation(&self) -> Option<Self> {
        Some(Self {
            program: std::sync::Arc::clone(&self.program),
            arena: self.arena.clone(),
            state: self.state.clone(),
            builtins: self.builtins.clone_for_simulation()?,
            calls: self.calls,
            budget: self.budget,
            deadline: self.deadline,
            total_spent: self.total_spent,
            total_budget: self.total_budget,
            current_fn: self.current_fn,
            call_stack: self.call_stack.clone(),
            spent: self.spent,
            budget_hit: self.budget_hit,
            trigger_trace: self.trigger_trace.clone(),
            trace_enabled: self.trace_enabled,
            db: self.db.clone(),
            declarations: self.declarations.clone(),
            static_card_order: self.static_card_order.clone(),
            host_receivers: self.host_receivers,
            stack: self.stack.clone(),
        })
    }

    /// The host singleton that should play `self` for a call whose receiver slot arrived as `None`
    /// (Python host dispatch step 2e, `host_base.py:1621-1637`). Modules outside that fallback keep `None`.
    fn host_receiver_for(&self, module: &str) -> Option<crate::value::ObjId> {
        let receivers = &self.host_receivers;
        if module.eq_ignore_ascii_case("BP_CardFunctions") || module.eq_ignore_ascii_case("cardsCheckFunctions") {
            return receivers.card_functions;
        }
        if module.eq_ignore_ascii_case("BP_GameState_Battle") {
            return receivers.game_state_ref;
        }
        if module.eq_ignore_ascii_case("UtilityFunctions") {
            return receivers.logic;
        }
        None
    }

    /// Trace record when the callee is a card event handler (`On*`) invoked on a card mirror; `None` otherwise.
    /// The Python trace tool records exactly the same thing (blueprint dispatch to a card's `On...` function).
    fn event_entry_record(&self, fid: FuncId, args_start: usize) -> Option<crate::triggers::TriggerFired> {
        let handler = self.program.names.get(fid as usize)?;
        let (module, event) = handler.split_once('.')?;
        if !event.starts_with("On") || event.starts_with("ExecuteUbergraph_") {
            return None;
        }
        let receiver = self.stack.get(args_start)?;
        let card_id = self.card_id_of(receiver)?;
        let def_id = self.state.card(card_id).map(|card| card.def_id.as_str()).unwrap_or("");
        let card_module = !def_id.is_empty() && module.eq_ignore_ascii_case(def_id);
        let base_module = module.eq_ignore_ascii_case("BP_BaseCard") || module.eq_ignore_ascii_case("BP_CardFunctions");
        if !(card_module || base_module) {
            return None;
        }
        // The event source: another card mirror, or a bare card id (the engine-level ire_with_source passes the
        // source as an int). A non-card int argument is not a source.
        let rest = &self.stack[args_start + 1..];
        let source = rest
            .iter()
            .find_map(|value| self.card_id_of(value))
            .or_else(|| {
                if rest.len() == 1 {
                    if let Value::Int(id) = rest[0] {
                        if self.state.card(id).is_some() {
                            return Some(id);
                        }
                    }
                }
                None
            })
            .unwrap_or(card_id);
        Some(crate::triggers::TriggerFired {
            event: event.to_string(),
            card: card_id,
            source,
            handler: handler.clone(),
            hq: false,
            via: "dispatch",
        })
    }

    /// The card id behind a blueprint object, when the object is an engine-card mirror (rena.card_objs reverse).
    fn card_id_of(&self, value: &Value) -> Option<i32> {
        let Value::Obj(obj) = value else { return None };
        self.arena.card_objs.iter().find(|(_, mirror)| **mirror == *obj).map(|(id, _)| *id)
    }

    /// Trace record for a statically linked call whose receiver is a card mirror and whose target is a card event
    /// (On*). Used by Op::Call { Func }; the CALLNAME path has its own recorder because there the target is found
    /// through the dispatch chain.
    fn static_dispatch_record(
        &self,
        receiver: &Value,
        fid: crate::ir::FuncId,
    ) -> Option<crate::triggers::TriggerFired> {
        let handler = self.program.names.get(fid as usize)?;
        if std::env::var("KARDS_DISPATCH_TRACE").is_ok() {
            let short = handler.split('.').nth(1).unwrap_or(handler);
            if short.starts_with("On") {
                eprintln!("[static-dispatch] {} recv={:?} card={:?}", handler, receiver, self.card_id_of(receiver));
            }
        }
        let card_id = self.card_id_of(receiver)?;
        let event = handler.split('.').nth(1).unwrap_or(handler);
        if !event.starts_with("On") || event.starts_with("ExecuteUbergraph_") {
            return None;
        }
        Some(crate::triggers::TriggerFired {
            event: event.to_string(),
            card: card_id,
            source: card_id,
            handler: handler.clone(),
            hq: false,
            via: "dispatch",
        })
    }

    /// Build the TriggerFired record for a blueprint dispatch on a card mirror (TRACE_SPEC §2, via = dispatch).
    /// Mirrors the Python trace tool: only On* events on a card receiver whose handler resolved are recorded; the
    /// source is the first card argument (the Python CardDispatch._build_args payload subject).
    fn card_dispatch_record(
        &self,
        receiver: &Value,
        name: crate::value::StrId,
        locals: &[Value],
        args: &[crate::ir::LocalId],
        target: Option<crate::ir::FuncId>,
    ) -> Option<crate::triggers::TriggerFired> {
        let event = self.program.string(name);
        if std::env::var("KARDS_DISPATCH_TRACE").is_ok() && event.starts_with("On") {
            let card_id = self.card_id_of(receiver);
            eprintln!("[dispatch] {} recv={:?} card={:?} handler={:?}", event, receiver, card_id, target.and_then(|f| self.program.names.get(f as usize)));
        }
        let card_id = self.card_id_of(receiver)?;
        if !event.starts_with("On") || event.starts_with("ExecuteUbergraph_") {
            return None;
        }
        let handler = target.and_then(|fid| self.program.names.get(fid as usize).cloned())?;
        let source = args
            .iter()
            .skip(1)
            .find_map(|slot| self.card_id_of(&locals[*slot as usize]))
            .unwrap_or(card_id);
        Some(crate::triggers::TriggerFired {
            event: event.to_string(),
            card: card_id,
            source,
            handler,
            hq: false,
            via: "dispatch",
        })
    }

    /// Python EngineHostBase.dispatch step 2e (host_base.py:1621-1637): with no receiver the call is resolved by
    /// name in cardsCheckFunctions -> UtilityFunctions -> BP_GameState_Battle -> BP_CardFunctions and invoked with the
    /// host singleton of that module as self. Returns (callee, receiver).
    fn resolve_missed_dispatch(&self, name: crate::value::StrId) -> Option<(FuncId, Option<crate::value::ObjId>)> {
        let text = self.program.string(name);
        if text.is_empty() {
            return None;
        }
        let receivers = &self.host_receivers;
        let candidates = [
            ("cardsCheckFunctions", receivers.card_functions),
            ("UtilityFunctions", receivers.logic),
            ("BP_GameState_Battle", receivers.game_state_ref),
            ("BP_CardFunctions", receivers.card_functions),
        ];
        for (module, receiver) in candidates {
            if let Some(fid) = self.program.func_by_name(&format!("{module}.{text}")) {
                return Some((fid, receiver));
            }
        }
        None
    }

    /// Call a blueprint function by its qualified name (`<module>.<function>`), e.g. for trigger dispatch.
    pub fn call_blueprint(&mut self, qualified: &str, args: Vec<Value>) -> Option<Value> {
        let trace = std::env::var("KARDS_CALL_TRACE").is_ok();
        if trace { eprintln!("[call] resolve {}", qualified); }
        let fid = self.program.func_by_name(qualified)?;
        if trace { eprintln!("[call] resolved fid={} -> run", fid); }
        let out = self.run(fid, args);
        if trace { eprintln!("[call] run returned"); }
        Some(out)
    }

    /// Call a blueprint function and return both its return value and its out parameters.
    ///
    /// Blueprint out parameters are by reference (`ref canPlay`, `out spawnedCardID`); the host needs their values after
    /// the call (e.g. `AttemptToAttack -> ref success`), and the IR returns them through `Func::outs`, which
    /// [`Vm::run`] discards. The host bridge (`host_invoke`) uses this variant.
    pub fn call_blueprint_with_outs(&mut self, qualified: &str, args: Vec<Value>) -> Option<(Value, Vec<Value>)> {
        self.call_blueprint_with_outs_init(qualified, args, &[])
    }

    /// Like [`Vm::call_blueprint_with_outs`], but seeds the callee's out-parameter locals with `out_inits` before the
    /// body runs: a blueprint out parameter is by reference and the Python host passes its current value through
    /// `H.ref` (`host_base.py`'s `_invoke(fn, recv, args, outs)` with a `_ValueRef`), so an entry that reads an out
    /// parameter before writing it must see the caller's value (e.g. the ActionValue list of an online-match receiver).
    pub fn call_blueprint_with_outs_init(
        &mut self,
        qualified: &str,
        args: Vec<Value>,
        out_inits: &[Value],
    ) -> Option<(Value, Vec<Value>)> {
        let fid = self.program.func_by_name(qualified)?;
        self.spent = 0;
        self.budget_hit = None;
        let base = self.stack.len();
        self.stack.extend(args);
        let mut outs: Vec<Value> = Vec::new();
        let value = self.call(fid, base, 0, &mut outs, out_inits);
        self.stack.truncate(base);
        Some((value, outs))
    }

    /// Start a new action's budget window.
    pub fn reset_budget(&mut self) {
        self.total_spent = 0;
    }

    pub fn run(&mut self, entry: FuncId, args: Vec<Value>) -> Value {
        self.current_fn = Some(entry);
        self.run_with_out_init(entry, args, &[])
    }

    /// [`Vm::run`] with the callee's out-parameter locals pre-seeded (the engine side of
    /// [`Vm::call_blueprint_with_outs_init`]).
    pub fn run_with_out_init(&mut self, entry: FuncId, args: Vec<Value>, out_inits: &[Value]) -> Value {
        self.spent = 0;
        self.budget_hit = None;
        let base = self.stack.len();
        self.stack.extend(args);
        let mut outs = Vec::new();
        let value = self.call(entry, base, 0, &mut outs, out_inits);
        self.stack.truncate(base);
        value
    }

    /// Calls `fid` with the arguments already on the stack starting at `args_start`; `out_inits` seeds the callee's
    /// out-parameter locals (only the outermost call a host starts gets a non-empty slice).
    fn call(&mut self, fid: FuncId, args_start: usize, depth: u32, out_buf: &mut Vec<Value>, out_inits: &[Value]) -> Value {
        // keep `current_fn` pointing at the innermost running function (diagnostic traces only)
        let saved = self.current_fn;
        let deck_side = if self.program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("BP_GameState_Battle.SetDeckBySide")) {
            self.stack.get(args_start + 1).map(Value::as_int)
        } else { None };
        let deck_insertion = if self.program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("BP_GameState_Battle.AddCardToDeckBySide")) {
            match (self.stack.get(args_start), self.stack.get(args_start + 1)) {
                (Some(Value::Obj(receiver)), Some(side)) => Some((*receiver, side.as_int())),
                _ => None,
            }
        } else { None };
        self.current_fn = Some(fid);
        self.call_stack.push(fid);
        let value = self.call_inner(fid, args_start, depth, out_buf, out_inits);
        if std::env::var_os("KARDS_RANDOM_TRACE").is_some()
            && self.program.names.get(fid as usize).is_some_and(|name|
                name.eq_ignore_ascii_case("BP_CardFunctions.GetRandomCard"))
        {
            let card_id = |value: &Value| match value {
                Value::Obj(obj) => crate::host_invoke::get_var(self, *obj, "cardID").as_int(),
                Value::Int(id) => *id,
                _ => 0,
            };
            let candidates: Vec<i32> = match out_inits.first() {
                Some(Value::List(id)) => self.arena.list(*id).iter().map(card_id).collect(),
                _ => Vec::new(),
            };
            let selected = out_buf.get(1).map(card_id);
            eprintln!("[random-card] candidates={candidates:?} selected={selected:?}");
        }
        if std::env::var_os("KARDS_DECK_TRACE").is_some()
            && self.program.names.get(fid as usize).is_some_and(|name|
                name.eq_ignore_ascii_case("BP_CardFunctions.GetDeckByside"))
        {
            let ids = match out_buf.first() {
                Some(Value::List(id)) => self.arena.list(*id).to_vec(),
                _ => Vec::new(),
            };
            eprintln!("[deck-query] blueprint={ids:?} left={:?} right={:?}", self.state.left.deck, self.state.right.deck);
        }
        if let (Some(side @ (1 | 2)), Some(Value::List(list))) = (deck_side, out_buf.first()) {
            let order: std::collections::HashMap<i32, usize> = self.arena.list(*list).iter().enumerate()
                .filter_map(|(index, value)| match value { Value::Int(id) => Some((*id, index)), _ => None })
                .collect();
            let player = if side == 1 { &mut self.state.left } else { &mut self.state.right };
            player.deck.sort_by_key(|id| order.get(id).copied().map(|rank| (0, rank, *id))
                .unwrap_or((1, 0, *id)));
        }
        if let Some((receiver, side @ (1 | 2))) = deck_insertion {
            let field = if side == 1 { "DeckCardIDs_Left" } else { "DeckCardIDs_Right" };
            if let Value::List(list) = crate::host_invoke::get_var(self, receiver, field) {
                let order: std::collections::HashMap<i32, usize> = self.arena.list(list).iter().enumerate()
                    .filter_map(|(index, value)| match value { Value::Int(id) => Some((*id, index)), _ => None })
                    .collect();
                let player = if side == 1 { &mut self.state.left } else { &mut self.state.right };
                player.deck.sort_by_key(|id| order.get(id).copied().map(|rank| (0, rank, *id))
                    .unwrap_or((1, 0, *id)));
            }
        }
        self.call_stack.pop();
        self.current_fn = saved;
        value
    }

    fn call_inner(&mut self, fid: FuncId, args_start: usize, depth: u32, out_buf: &mut Vec<Value>, out_inits: &[Value]) -> Value {
        if depth > MAX_DEPTH {
            return Value::None;
        }
        if std::env::var("KARDS_CALL_TRACE").is_ok() { eprintln!("[call]   enter call fid={}", fid); }
        let program = std::sync::Arc::clone(&self.program);
        let Some(func) = program.func(fid) else {
            return Value::None;
        };
        // The headless host has no live ConfigSubsystem. Match the Python host's
        // isCardSetConfigActive default while still letting the caller's blueprint
        // perform the other card-set and availability checks.
        if program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("DeckAndCollectionUtilityFunctions.isCardSetConfigActive"))
        {
            self.stack.truncate(args_start);
            out_buf.clear();
            out_buf.push(Value::Bool(true));
            return Value::None;
        }
        if program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("U_CardFunctionsNotifier.NotifyCheckCardReserved"))
        {
            let reserved = match self.stack.get(args_start + 1) {
                Some(Value::Str(id)) => self.db.as_ref()
                    .and_then(|db| db.resolve(&self.text(*id)))
                    .and_then(|card| card.raw.get("isReserved"))
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false),
                _ => false,
            };
            self.stack.truncate(args_start);
            out_buf.clear();
            out_buf.push(Value::Bool(reserved));
            return Value::None;
        }
        if program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("U_CardFunctionsNotifier.NotifySelectHandTargetPending"))
        {
            if let Some(Value::Int(source)) = self.stack.get(args_start + 1) {
                if *source > 0 {
                    self.state.pending_hand_selection = Some(*source);
                }
            }
        }
        if program.names.get(fid as usize).is_some_and(|name|
            name.eq_ignore_ascii_case("U_CardFunctionsNotifier.NotifySelectCardToDrawPending"))
        {
            if let Some(Value::Int(source)) = self.stack.get(args_start + 1).cloned() {
                if source > 0 {
                    let mut names = Vec::new();
                    let mut card_ids = Vec::new();
                    if let Some(Value::List(id)) = self.stack.get(args_start + 3) {
                        if std::env::var("KARDS_SELECTION_TRACE").is_ok() {
                            eprintln!("[selection] notifier raw options={:?}", self.arena.list(*id));
                        }
                        for option in self.arena.list(*id) {
                            match option {
                                Value::Str(id) => {
                                    let text = self.text(*id);
                                    if let Ok(id) = text.parse::<i32>() { card_ids.push(id); }
                                    else if !text.is_empty() { names.push(text); }
                                }
                                Value::Int(id) if *id > 0 => card_ids.push(*id),
                                Value::Obj(id) => {
                                    if let Some(card_id) = self.card_id_of(&Value::Obj(*id)) { card_ids.push(card_id); }
                                    let def = self.program.string_id("defId")
                                        .map(|field| self.arena.get_var(*id, field));
                                    if let Some(Value::Str(def_id)) = def {
                                        let text = self.text(def_id).to_string();
                                        if !text.is_empty() { names.push(text); }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    let is_effect = self.stack.get(args_start + 4).is_some_and(Value::as_bool);
                    self.state.pending_card_selection = Some(crate::state::PendingCardSelection {
                        source, names, card_ids, is_effect,
                    });
                    if std::env::var_os("KARDS_SELECTION_TRACE").is_some() {
                        eprintln!("[selection] source={} names={:?} card_ids={:?} effect={}", source,
                                  self.state.pending_card_selection.as_ref().map(|p| &p.names),
                                  self.state.pending_card_selection.as_ref().map(|p| &p.card_ids), is_effect);
                    }
                }
            }
        }
        self.calls += 1;
        // Trigger-trace parity with the Python reference: its log entry is "a card's blueprint event handler ran",
        // however the call was made (static link, CALLNAME dispatch, or a host entry). Recording at the one place
        // every function invocation goes through catches all of them.
        if self.trace_enabled {
            if let Some(record) = self.event_entry_record(fid, args_start) {
                self.trigger_trace.push(record);
            }
        }
        // `KARDS_FN_TRACE=<substring>[,<substring>...]` (or `*` for every function) prints function entries; the
        // optional `KARDS_FN_TRACE_DEPTH` limits the call depth and `KARDS_FN_TRACE_LIMIT` the number of lines.
        // This is the quickest way to answer "was this blueprint function even called, and by whom" while wiring
        // the action path; the normal replay path pays a single env lookup per call.
        if let Ok(patterns) = std::env::var("KARDS_FN_TRACE") {
            let depth_max: u32 = std::env::var("KARDS_FN_TRACE_DEPTH").ok().and_then(|v| v.parse().ok()).unwrap_or(u32::MAX);
            let limit: usize = std::env::var("KARDS_FN_TRACE_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
            let printed = FN_TRACE_COUNT.load(std::sync::atomic::Ordering::Relaxed);
            if depth <= depth_max && printed < limit {
                if let Some(name) = program.names.get(fid as usize) {
                    if patterns == "*" || patterns.split(',').any(|pattern| !pattern.is_empty() && name.contains(pattern)) {
                        if std::env::var("KARDS_FN_TRACE_CHAIN").is_ok() {
                            let chain: Vec<String> = self
                                .call_stack
                                .iter()
                                .map(|id| program.names.get(*id as usize).cloned().unwrap_or_default())
                                .collect();
                            eprintln!("[chain] {} <- {:?}", name, chain);
                        }
                        FN_TRACE_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let args_repr = if std::env::var("KARDS_FN_TRACE_ARGS").is_ok() {
                            let end = self.stack.len();
                            let values: Vec<String> = self.stack[args_start.min(end)..end]
                                .iter()
                                .map(|value| debug_value(&program, &self.arena, value))
                                .collect();
                            format!(" [{}]", values.join(", "))
                        } else {
                            String::new()
                        };
                        eprintln!(
                            "[fn] {}{} depth={} args={}{}",
                            "  ".repeat(depth as usize),
                            name,
                            depth,
                            self.stack.len().saturating_sub(args_start),
                            args_repr
                        );
                    }
                }
            }
        }
        if std::env::var("KARDS_CALL_TRACE").is_ok() {
            eprintln!("[call]   frame fid={} params={} nlocals={} code={}", fid, func.params, func.nlocals, func.code.len());
        }

        let args_end = self.stack.len();
        let args_len = args_end.saturating_sub(args_start);
        if std::env::var("KARDS_FRAME_TRACE").is_ok() {
            eprintln!(
                "[frame] fid={} args_start/end={}/{} len={} nlocals={} stack={}",
                fid, args_start, args_end, args_len, func.nlocals, self.stack.len()
            );
        }

        // One frame, preallocated: the interpreter never grows it during execution.
        let n = (func.nlocals as usize).max(args_len);
        let mut locals: Vec<Value> = Vec::with_capacity(n);
        // Parameters are copied out of the stack first: the callee may push its own call arguments on top of it.
        for i in 0..func.params as usize {
            let v = if i < args_len { self.stack[args_start + i].clone() } else { Value::None };
            locals.push(v);
        }
        locals.resize(n, Value::None);
        // A by-reference out parameter may carry a value in from the caller (`H.ref` in the Python host): seed the
        // callee's out locals before the body runs. Only the outermost host-started call passes a non-empty slice.
        for (i, value) in out_inits.iter().enumerate() {
            if let Some(slot) = func.outs.get(i) {
                locals[*slot as usize] = value.clone();
            }
        }
        // The argument slots are dead once copied: pop them so nested calls reuse the same stack region.
        self.stack.truncate(args_start);

        let mut pc: usize = 0;
        let mut flow: Vec<usize> = Vec::new();
        let code = &func.code;
        let current_fn_name: Option<String> = program.names.get(fid as usize).cloned();
        let flow_trace = std::env::var("KARDS_FLOW_TRACE")
            .ok()
            .and_then(|pattern| program.names.get(fid as usize).map(|name| name.contains(&pattern)))
            .unwrap_or(false);
        if flow_trace {
            let args: Vec<String> = self.stack[args_start..]
                .iter()
                .map(|value| debug_value(&program, &self.arena, value))
                .collect();
            let inits: Vec<String> = out_inits
                .iter()
                .map(|value| debug_value(&program, &self.arena, value))
                .collect();
            let chain: Vec<String> = self
                .call_stack
                .iter()
                .map(|id| program.names.get(*id as usize).cloned().unwrap_or_default())
                .collect();
            if program
                .names
                .get(fid as usize)
                .map(|name| name.ends_with("ReceiveActionEndTurn"))
                .unwrap_or(false)
            {
                for init in out_inits {
                    if let Value::List(list) = init {
                        for element in self.arena.list(*list).to_vec() {
                            if let Value::List(pair_list) = element {
                                let mut members = Vec::new();
                                for pair in self.arena.list(pair_list).to_vec() {
                                    if let Value::List(kv) = pair {
                                        let kv = self.arena.list(kv).to_vec();
                                        let key = kv.first().map(|key| match key {
                                            Value::Str(id) => self.text(*id),
                                            other => format!("{:?}", other),
                                        });
                                        let rendered = match kv.get(1) { Some(Value::Str(id)) => self.text(*id), other => format!("{:?}", other) }; members.push(format!("{}={}", key.unwrap_or_default(), rendered));
                                    }
                                }
                                eprintln!("[endturn-arg] element={:?}", members);
                            } else {
                                eprintln!("[endturn-arg] element(non-struct)={:?}", element);
                            }
                        }
                    } else {
                        eprintln!("[endturn-arg] out_init(non-list)={:?}", init);
                    }
                }
            }
            eprintln!(
                "[flow-entry] {} chain={:?} args={:?} out_inits={:?} outs={:?}",
                program.names.get(fid as usize).cloned().unwrap_or_default(),
                chain,
                args,
                inits,
                func.outs
            );
        }
        while pc < code.len() {
            if flow_trace {
                eprintln!("[flow] pc={} op={:?} flow={:?}", pc, code[pc], flow);
            }
            // Budget enforcement lives here, in the one place every instruction goes through. Without it a blueprint
            // loop waiting on an unimplemented primitive spins forever (this was the actual cause of the full-match
            // program hanging: the fields existed but nothing incremented them).
            self.spent += 1;
            self.total_spent += 1;
            if std::env::var("KARDS_PC_TRACE_FID").is_ok_and(|w| w.parse::<u32>().map(|w| w == fid).unwrap_or(false)) {
                eprintln!("[pc] fid={} pc={}", fid, pc);
            }
            if self.spent > self.budget || self.total_spent > self.total_budget
                || (self.spent & 1023 == 1 && self.timed_out())
            {
                self.budget_hit = Some((fid, pc as u32));
                return Value::None;
            }
            match &code[pc] {
                Op::LoadConst { dst, value } => {
                    locals[*dst as usize] = value.clone();
                    pc += 1;
                }
                Op::Move { dst, src } => {
                    if std::env::var("KARDS_GOTCHA_TRACE").is_ok() && (*dst == 2 || *dst == 11) {
                        let caller = self
                            .current_fn
                            .and_then(|fid| self.program.names.get(fid as usize))
                            .cloned()
                            .unwrap_or_default();
                        if caller.ends_with("ReceiveActionEndTurn") {
                            eprintln!("[mv] {} {} <- {} value={:?}", caller, dst, src, locals[*src as usize]);
                        }
                    }
                    locals[*dst as usize] = locals[*src as usize].clone();
                    pc += 1;
                }
                Op::LoadIvar { dst, obj, field } => {
                    if std::env::var("KARDS_CHOOSE_TRACE").is_ok()
                        && self.text(*field).eq_ignore_ascii_case("ChooseOne")
                    {
                        eprintln!("[choose] LoadIvar ChooseOne obj={:?} value={:?}", locals[*obj as usize], match locals[*obj as usize] { Value::Obj(id) => self.arena.get_var(id, *field), _ => Value::None });
                    }
                    if std::env::var("KARDS_GOTCHA_TRACE").is_ok()
                        && self.text(*field).eq_ignore_ascii_case("isTutorialGame")
                    {
                        let who = self
                            .current_fn
                            .and_then(|fid| self.program.names.get(fid as usize))
                            .cloned()
                            .unwrap_or_default();
                        eprintln!(
                            "[tutorial-flag] {} val={:?}",
                            who,
                            match locals[*obj as usize] {
                                Value::Obj(id) => self.arena.get_var(id, *field),
                                _ => Value::None,
                            }
                        );
                    }
                    if std::env::var("KARDS_GOTCHA_TRACE").is_ok() && self.text(*field).eq_ignore_ascii_case("side") {
                        if let Value::Obj(id) = locals[*obj as usize] {
                            let card = self.card_id_of(&Value::Obj(id)).map(|c| c.to_string()).unwrap_or_else(|| "?".into());
                            eprintln!("[side-read] card={} obj={} value={:?}", card, id, self.arena.get_var(id, *field));
                        }
                    }
                    // `H.iv`: an *already assigned* variable is returned as stored (host-seeded singletons/mirrors keep
                    // their real value). A variable nobody assigned yet reads as the declared type's zero value and the
                    // factory stores it back on the object (Python `Host.iv` + `_FACTORIES`); a `none`/unknown
                    // declaration keeps reading as None. Card blueprints depend on this for their accumulator
                    // containers (`Array_Add(H.iv(self,'_cardsToDamage'), id)`).
                    let existing = match locals[*obj as usize] {
                        Value::Obj(id) => self.arena.obj(id).and_then(|object| object.vars.get(field).cloned()),
                        _ => None,
                    };
                    locals[*dst as usize] = match existing {
                        Some(value) => value,
                        None => match locals[*obj as usize] {
                            Value::Obj(id) => {
                                let name = self.text(*field);
                                match self.declared_zero(&name) {
                                    Some(value) => {
                                        self.arena.set_var(id, *field, value.clone());
                                        value
                                    }
                                    None => Value::None,
                                }
                            }
                            _ => Value::None,
                        },
                    };
                    pc += 1;
                }
                Op::MakeList { dst, items } => {
                    let values: Vec<Value> = items.iter().map(|i| locals[*i as usize].clone()).collect();
                    let id = self.arena.alloc_list(values);
                    locals[*dst as usize] = Value::List(id);
                    pc += 1;
                }
                Op::ObjectRef { dst, class } => {
                    let id = self.arena.singleton(*class);
                    locals[*dst as usize] = Value::Obj(id);
                    pc += 1;
                }
                Op::LoadFrame { dst, obj, field } => {
                    locals[*dst as usize] = match locals[*obj as usize] {
                        Value::Obj(id) => self.arena.get_frame(id, *field),
                        _ => Value::None,
                    };
                    pc += 1;
                }
                Op::StoreFrame { obj, field, src } => {
                    if let Value::Obj(id) = locals[*obj as usize] {
                        let value = locals[*src as usize].clone();
                        self.arena.set_frame(id, *field, value);
                    }
                    pc += 1;
                }
                Op::StoreIvar { obj, field, src } => {
                    if let Value::Obj(id) = locals[*obj as usize] {
                        let value = locals[*src as usize].clone();
                        if std::env::var("KARDS_GOTCHA_TRACE").is_ok()
                            && self.text(*field).eq_ignore_ascii_case("endOfTurnCleanupActions")
                        {
                            let who = self
                                .current_fn
                                .and_then(|fid| self.program.names.get(fid as usize))
                                .cloned()
                                .unwrap_or_default();
                            let shape = match &value {
                                Value::List(list) => format!("list[{}]", self.arena.list(*list).len()),
                                other => format!("{:?}", other),
                            };
                            eprintln!("[cleanup-write] {} obj={} value={}", who, id, shape);
                        }
                        if std::env::var("KARDS_GOTCHA_TRACE").is_ok()
                            && self.text(*field).eq_ignore_ascii_case("gotchaActivated")
                        {
                            let who = self
                                .current_fn
                                .and_then(|fid| self.program.names.get(fid as usize))
                                .cloned()
                                .unwrap_or_default();
                            let card = self.card_id_of(&Value::Obj(id)).map(|cid| cid.to_string()).unwrap_or_else(|| "?".into());
                            eprintln!("[gotcha-write] {} card={} obj={} value={:?}", who, card, id, value);
                        }
                        // EngineHostBase.set_iv writes these fields straight to
                        // the authoritative card, even for other card mirrors.
                        // Waiting for the current event receiver's sync_back
                        // loses changes made to a different card.
                        let name = self.text(*field);
                        let keyword = crate::host_invoke::KEYWORD_FIELDS.iter()
                            .find(|(key, _)| *key == name).map(|(_, bit)| *bit);
                        let is_location_number = name.eq_ignore_ascii_case("locationNumber");
                        let is_location = name.eq_ignore_ascii_case("location");
                        let is_side = name.eq_ignore_ascii_case("side");
                        let is_suppressed = name.eq_ignore_ascii_case("isSuppressed");
                        let is_pinned_turns = name.eq_ignore_ascii_case("pinnedTurns");
                        let is_max_defense = name.eq_ignore_ascii_case("maxDefense");
                        if is_pinned_turns && std::env::var_os("KARDS_PIN_TRACE").is_some() {
                            eprintln!("[pin] card={:?} turn={} value={:?} function={:?}",
                                self.card_id_of(&Value::Obj(id)), self.state.turn, value,
                                self.current_fn.and_then(|index| self.program.names.get(index as usize)));
                        }
                        if keyword.is_some() || is_location_number || is_location || is_side || is_suppressed || is_pinned_turns || is_max_defense {
                            if let Some(card_id) = self.card_id_of(&Value::Obj(id)) {
                                if is_location {
                                    let loc = crate::host_invoke::loc_from_client(value.as_int());
                                    if self.state.card(card_id).is_some_and(|card| card.loc != loc) {
                                        self.state.place(card_id, loc);
                                    }
                                    if let Some(field) = self.arena.loc_field {
                                        self.arena.set_var(id, field, Value::Int(loc as i32));
                                    }
                                }
                                if let Some(card) = self.state.card_mut(card_id) {
                                    if let Some(bit) = keyword {
                                        if value.as_bool() { card.keywords |= bit; } else { card.keywords &= !bit; }
                                    }
                                    if is_location_number {
                                        card.location_number = value.as_int();
                                    }
                                    if is_side {
                                        card.owner = match value.as_int() {
                                            1 => crate::state::Side::Left,
                                            2 => crate::state::Side::Right,
                                            _ => card.owner,
                                        };
                                    }
                                    if is_suppressed {
                                        card.suppressed = value.as_bool();
                                    }
                                    if is_pinned_turns {
                                        card.pinned = value.as_int() > 0;
                                    }
                                    if is_max_defense {
                                        card.max_defense = value.as_int();
                                    }
                                }
                            }
                        }
                        self.arena.set_var(id, *field, value);
                        if (name.eq_ignore_ascii_case("cardID") || name.eq_ignore_ascii_case("side"))
                            && self.card_id_of(&Value::Obj(id)).is_none()
                        {
                            let card_id = crate::host_invoke::get_var(self, id, "cardID").as_int();
                            let side = match crate::host_invoke::get_var(self, id, "side").as_int() {
                                1 => crate::state::Side::Left,
                                2 => crate::state::Side::Right,
                                _ => crate::state::Side::None_,
                            };
                            let def_id = self.arena.def_field.and_then(|field| match self.arena.get_var(id, field) {
                                Value::Str(text) => Some(self.text(text)),
                                _ => None,
                            });
                            if card_id > 0 && side != crate::state::Side::None_ && self.state.card(card_id).is_none() {
                                if let Some(def) = def_id.as_deref().and_then(|key| self.db.as_ref()?.resolve(key)).cloned() {
                                    let mut card = crate::state::CardState::new(card_id, &def.id, &def.name, side, def.kind);
                                    // A newly spawned UObject can carry temporary blueprint staging values
                                    // (CreateCardObject's ApplySalvageChanges writes 1/1 before identity is
                                    // assigned). The engine entity is created from the card definition; those
                                    // pre-identity mirror values are not the spawned card's live stats.
                                    card.attack = def.attack;
                                    card.defense = def.defense;
                                    card.max_defense = def.defense;
                                    card.range = def.range;
                                    card.kredit_cost = def.kredits;
                                    card.keywords = def.keywords;
                                    card.heavy_armor = def.heavy_armor;
                                    card.cipher = def.cipher;
                                    card.loc = crate::state::Loc::None_;
                                    self.state.add_card(card);
                                    // Keep the mirror authoritative from this point forward, matching the
                                    // engine's newly-created card object. Later blueprint writes still update
                                    // the registered CardState through the normal Store path.
                                    if let Some(field) = self.arena.attack_field {
                                        self.arena.set_var(id, field, Value::Int(def.attack));
                                    }
                                    if let Some(field) = self.arena.defense_field {
                                        self.arena.set_var(id, field, Value::Int(def.defense));
                                    }
                                    self.arena.card_objs.insert(card_id, id);
                                    let location = crate::host_invoke::loc_from_client(
                                        crate::host_invoke::get_var(self, id, "location").as_int());
                                    if location != crate::state::Loc::None_ {
                                        self.state.place(card_id, location);
                                    }
                                }
                            }
                        }
                    }
                    pc += 1;
                }
                // --- struct / member / array-element / compare ops (EX_StructConst, EX_StructMemberContext,
                // EX_ArrayGetByRef, EX_SwitchValue). A struct is a list of [Value::Str(field), value] pairs, the same
                // shape prims.rs uses for the Map library approximation; a Python host dict round-trips unchanged.
                Op::MakeStruct { dst } => {
                    let id = self.arena.alloc_list(Vec::new());
                    locals[*dst as usize] = Value::List(id);
                    pc += 1;
                }
                Op::InitStruct { dst } => {
                    // a struct-typed out parameter: keep a value the host seeded through `run_with_out_init`
                    // (Python: `H.locals` defaults it to {} and a non-None `H.ref` initial value overrides that)
                    if locals[*dst as usize].is_none() {
                        let id = self.arena.alloc_list(Vec::new());
                        locals[*dst as usize] = Value::List(id);
                    }
                    pc += 1;
                }
                Op::InitList { dst } => {
                    // a container-typed local/out parameter: Python `H.locals` hands out a fresh empty container, so an
                    // accumulator (`Array_Add(out, item)`) must not no-op on a null slot. A seeded array (host
                    // `_ValueRef` / caller out-ref) is kept; an empty list that another container approximation wrote
                    // (a Map/Set is a List in the IR) is kept too.
                    if !matches!(locals[*dst as usize], Value::List(_)) {
                        let id = self.arena.alloc_list(Vec::new());
                        locals[*dst as usize] = Value::List(id);
                    }
                    pc += 1;
                }
                Op::LoadMember { dst, container, field } => {
                    let container = locals[*container as usize].clone();
                    // `H.member`: a missing member of a struct reads as the declared type's zero value and is appended
                    // to the struct's pair list (the Python host's dict factory persists it the same way). A null
                    // container still reads as None (`Host.member` returns None for a non-struct).
                    let value = match self.member_get_created(&container, *field) {
                        Some(value) => value,
                        None => self.member_get(&container, *field),
                    };
                    locals[*dst as usize] = value;
                    pc += 1;
                }
                Op::StoreMember { container, field, src } => {
                    let container = locals[*container as usize].clone();
                    let value = locals[*src as usize].clone();
                    self.member_set(&container, *field, value);
                    pc += 1;
                }
                Op::CompareEq { dst, a, b } => {
                    let left = locals[*a as usize].clone();
                    let right = locals[*b as usize].clone();
                    locals[*dst as usize] = Value::Bool(self.values_equal(&left, &right));
                    pc += 1;
                }
                Op::GetItem { dst, array, index } => {
                    let array = locals[*array as usize].clone();
                    let index = locals[*index as usize].as_int();
                    locals[*dst as usize] = match array {
                        Value::List(id) if index >= 0 => {
                            self.arena.list(id).get(index as usize).cloned().unwrap_or(Value::None)
                        }
                        _ => Value::None,
                    };
                    pc += 1;
                }
                Op::SetItem { array, index, src } => {
                    let array = locals[*array as usize].clone();
                    let index = locals[*index as usize].as_int();
                    let value = locals[*src as usize].clone();
                    if let Value::List(id) = array {
                        if index >= 0 {
                            if let Some(slot) = self.arena.list_mut(id).and_then(|items| items.get_mut(index as usize)) {
                                *slot = value;
                            }
                        }
                    }
                    pc += 1;
                }
                Op::Call { dst, target, args, outs } => {
                    let base = self.stack.len();
                    for a in args {
                        let v = locals[*a as usize].clone();
                        self.stack.push(v);
                    }
                    // Blueprint out parameters are by reference: the Python emitter's function prologue reads
                    // `refs[i].get()` for every out parameter and keeps the value when it is not None
                    // (`emitter.py: function()`), so a callee that *reads* an out parameter before writing it
                    // (`CreateLocationNumberGapForCard(..., ref cardsInLocation)` walks the caller's list) must see the
                    // caller's current value. Seed the callee's out locals from the caller's out slots.
                    let out_inits: Vec<Value> = outs.iter().map(|slot| locals[*slot as usize].clone()).collect();
                    let mut call_outs: Vec<Value> = Vec::new();
                    let result = match *target {
                        CallTarget::Func(f) => {
                            // A blueprint accessor that degraded to None (e.g. `UtilityFunctions.GetCardFunctions`):
                            // Python's dispatch runs the target with a host singleton as `self` (step 2e). The IR
                            // resolved the call statically, so restore the same receiver here.
                            if base < self.stack.len() && matches!(self.stack[base], Value::None) {
                                let module = self
                                    .program
                                    .names
                                    .get(f as usize)
                                    .and_then(|name| name.split('.').next())
                                    .unwrap_or("")
                                    .to_string();
                                if let Some(obj) = self.host_receiver_for(&module) {
                                    self.stack[base] = Value::Obj(obj);
                                }
                            }
                            {
                                let value = self.call(f, base, depth + 1, &mut call_outs, &out_inits);
                                if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                                    if let Some(name) = self.program.names.get(f as usize) {
                                        if name.ends_with("SideStringToEnum") {
                                            eprintln!("[ss2e] out={:?} ret={:?}", call_outs, value);
                                        }
                                    }
                                }
                                value
                            }
                        }
                        CallTarget::Builtin(id) => {
                            if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
                                let caller = self
                                    .current_fn
                                    .and_then(|fid| self.program.names.get(fid as usize))
                                    .cloned()
                                    .unwrap_or_default();
                                if caller.ends_with("ReceiveActionEndTurn") {
                                    let args: Vec<Value> = self.stack[base..].to_vec();
                                    eprintln!("[et-call] caller={} prim={} args={:?}", caller, id, args);
                                }
                            }
                            let values: Vec<Value> = self.stack[base..].to_vec();
                            self.stack.truncate(base);
                            let ending_turn_event = self.call_stack.iter().rev().filter_map(|fid| {
                                self.program.names.get(*fid as usize).and_then(|name| name.rsplit('.').next())
                                    .filter(|name| name.starts_with("On"))
                            }).next().is_some_and(|name| name.eq_ignore_ascii_case("OnEndOfTurn"));
                            // Run the primitive, honouring any blueprint call it asks for (two-phase protocol).
                            let mut pending = {
                                let Self { program, builtins, arena, state, db, .. } = self;
                                let mut ctx = PrimsCtx { strings: &program.strings, db: db.as_deref(), state, current_fn: current_fn_name.as_deref(), ending_turn_event };
                                builtins.call(id, &values, arena, &mut ctx)
                            };
                            loop {
                                match pending {
                                    Prim::Done(value) => {
                                        if let Some(first) = outs.first() {
                                            call_outs.push(value.clone());
                                            locals[*first as usize] = value.clone();
                                        }
                                        break value;
                                    }
                                    Prim::DoneMulti(values) => {
                                        // Python `_apply`: a longer vector means `(return, out1, ...)`; otherwise the
                                        // values are the out slots themselves.
                                        let out_count = outs.len();
                                        if values.len() > out_count {
                                            call_outs.extend(values.iter().skip(1).take(out_count).cloned());
                                            break values[0].clone();
                                        }
                                        call_outs.extend(values.iter().take(out_count).cloned());
                                        break Value::None;
                                    }
                                    Prim::Invoke { func, recv, args } => {
                                        let inner_base = self.stack.len();
                                        self.stack.push(recv);
                                        self.stack.extend(args);
                                        let mut inner_outs = Vec::new();
                                        let answer = self.call(func, inner_base, depth + 1, &mut inner_outs, &[]);
                                        let Self { program, builtins, arena, state, db, .. } = self;
                                        let mut ctx = PrimsCtx { strings: &program.strings, db: db.as_deref(), state, current_fn: current_fn_name.as_deref(), ending_turn_event };
                                        pending = builtins.resume(id, answer, arena, &mut ctx);
                                    }
                                }
                            }
                        }
                    };
                    for (i, slot) in outs.iter().enumerate() {
                        locals[*slot as usize] = call_outs.get(i).cloned().unwrap_or(Value::None);
                    }
                    if let Some(d) = dst {
                        locals[*d as usize] = result;
                    }
                    pc += 1;
                }
                Op::CallName { dst, name, args, outs } => {
                    // `EX_VirtualFunction` the emitter could not link statically: the target module depends on the
                    // runtime receiver (a card's own asset module, then BP_BaseCard/BP_CardFunctions; a singleton's
                    // class module). `args[0]` is the receiver.
                    let base = self.stack.len();
                    for a in args {
                        let v = locals[*a as usize].clone();
                        self.stack.push(v);
                    }
                    let mut call_outs: Vec<Value> = Vec::new();
                    let out_inits: Vec<Value> = outs.iter().map(|slot| locals[*slot as usize].clone()).collect();
                    let mut recv = self.stack[base].clone();
                    let mut target = self.resolve_dynamic_name(*name, &recv);
                    if target.is_none() && matches!(recv, Value::None) {
                        // Python's dispatch step 2e (`host_base.py:1621-1637`): a call with no receiver is looked up
                        // by name in cardsCheckFunctions -> UtilityFunctions -> BP_GameState_Battle -> BP_CardFunctions
                        // and runs with the host singleton of that module as `self`. Blueprints reach this path
                        // constantly because the actor accessors (`UtilityFunctions.GetCardFunctions`) degrade to
                        // None (the actor spawn is not simulated).
                        if let Some((f, receiver)) = self.resolve_missed_dispatch(*name) {
                            if let Some(obj) = receiver {
                                self.stack[base] = Value::Obj(obj);
                                recv = Value::Obj(obj);
                            }
                            target = Some(f);
                        }
                    }
                    // Python's `EngineHostBase` ships *default bodies* for three card-level virtual functions that a
                    // concrete card may or may not override (`host_base.py:220-239`, registered in the host's `natives`
                    // table by bare name): when the receiver's module chain has no function of that name the default
                    // body runs instead of a lenient miss. Every value is delivered through the last out slot, exactly
                    // like `outs[-1](...)` in the reference. The damage pipeline depends on the identity default
                    // (`OnCardDealDamage_ModifyDamageDealt` keeps the incoming damage).
                    if target.is_none() {
                        let default_out = match self.text(*name).to_ascii_lowercase().as_str() {
                            // `void OnCardDealDamage_ModifyDamageDealt(toCard, damage, fromAttack, fromFight, out newDamage)`
                            // -- default newDamage = damage; args[0] is the receiver, so damage is args[2].
                            "oncarddealdamage_modifydamagedealt" => {
                                Some(args.get(2).map(|slot| locals[*slot as usize].clone()).unwrap_or(Value::None))
                            }
                            // `void OnBeforeRetreat(bool& stopAction)`: the default does not block the retreat.
                            "onbeforeretreat" => Some(Value::Bool(false)),
                            // `FilterCardsToScry(card, out isValid)`: a deck-top card is a candidate by default.
                            "filtercardstoscry" => Some(Value::Bool(true)),
                            _ => None,
                        };
                        if let Some(value) = default_out {
                            if let Some(slot) = outs.last() {
                                locals[*slot as usize] = value;
                            }
                            if let Some(d) = dst {
                                locals[*d as usize] = Value::None;
                            }
                            self.stack.truncate(base);
                            pc += 1;
                            continue;
                        }
                    }
                    let result = match target {
                        Some(f) => self.call(f, base, depth + 1, &mut call_outs, &out_inits),
                        None => {
                            // the Python host's lenient _miss: no implementation in the dispatch chain -> None
                            self.stack.truncate(base);
                            Value::None
                        }
                    };
                    for (i, slot) in outs.iter().enumerate() {
                        locals[*slot as usize] = call_outs.get(i).cloned().unwrap_or(Value::None);
                    }
                    if let Some(d) = dst {
                        locals[*d as usize] = result;
                    }
                    pc += 1;
                }
                Op::JumpValue { src } => {
                    let want = locals[*src as usize].as_int() as u32;
                    match func.entries.iter().find(|(offset, _)| *offset == want) {
                        Some((_, target)) => pc = *target as usize,
                        None => pc += 1,
                    }
                }
                Op::Jump(target) => {
                    pc = *target as usize;
                }
                Op::JumpIfNot { cond, pc: target } => {
                    if !locals[*cond as usize].as_bool() {
                        pc = *target as usize;
                    } else {
                        pc += 1;
                    }
                }
                Op::PushFlow { target } => {
                    flow.push(*target as usize);
                    pc += 1;
                }
                Op::PopFlow { ret } => match flow.pop() {
                    Some(target) => pc = target,
                    None => {
                        // the Python emitter's epilogue returns the tuple `(ret, out1, ...)`: out parameters travel
                        // through `Func::outs`, which the return path below copies into `out_buf`
                        out_buf.clear();
                        for slot in &func.outs {
                            out_buf.push(locals[*slot as usize].clone());
                        }
                        return match ret {
                            Some(s) => locals[*s as usize].clone(),
                            None => Value::None,
                        };
                    }
                },
                Op::Return { src } => {
                    out_buf.clear();
                    for slot in &func.outs {
                        out_buf.push(locals[*slot as usize].clone());
                    }
                    return match src {
                        Some(s) => locals[*s as usize].clone(),
                        None => Value::None,
                    };
                }
            }
        }
        out_buf.clear();
        for slot in &func.outs {
            out_buf.push(locals[*slot as usize].clone());
        }
        Value::None
    }

    // --- dynamic call-by-name helpers ----------------------------------------------------------------------------
    //
    // The Python host's `EngineHostBase.dispatch` resolves an object function by the receiver's class: a card mirror
    // dispatches to `<its asset module>.<name>`, then `BP_BaseCard.<name>`, then `BP_CardFunctions.<name>`; any other
    // KObj/singleton dispatches to its class module (`Default__` / `_C` decorations stripped). The emitter cannot link
    // such a call statically (`BP_CardFunctions.CardPlayedFromHand -> OnCovertCardPlayedFromHand` is an event of the
    // specific card that was played), so it emits `CALLNAME` and the VM does that lookup at run time.

    /// Text of an interned string id: the program's own table, or the arena's dynamic suffix table (`string_base + i`).
    fn text(&self, id: crate::value::StrId) -> String {
        let index = id as usize;
        if let Some(text) = self.program.strings.get(index) {
            return text.clone();
        }
        if let Some(sink) = &self.arena.string_sink {
            if let Some(text) = sink.get(index.saturating_sub(self.arena.string_base)) {
                return text.clone();
            }
        }
        String::new()
    }

    /// Resolve a dynamic call name against the runtime receiver (see the module comment above); the Python host links
    /// names case-insensitively.
    fn resolve_dynamic_name(&self, name: crate::value::StrId, recv: &Value) -> Option<FuncId> {
        let name = self.text(name);
        if name.is_empty() {
            return None;
        }
        let mut modules: Vec<String> = Vec::new();
        if let Value::Obj(id) = recv {
            let card_id = self.arena.card_objs.iter().find(|(_, obj)| **obj == *id).map(|(card, _)| *card);
            if let Some(card_id) = card_id {
                if let Some(card) = self.state.card(card_id) {
                    modules.push(card.def_id.clone());
                }
                modules.push("BP_BaseCard".to_string());
                modules.push("BP_CardFunctions".to_string());
            } else if let Some(obj) = self.arena.obj(*id) {
                let class = self.text(obj.class);
                let class = class.strip_prefix("Default__").unwrap_or(&class);
                let class = class.strip_suffix("_C").unwrap_or(class);
                if !class.is_empty() {
                    modules.push(class.to_string());
                }
            }
        }
        for module in &modules {
            let qualified = format!("{}.{}", module, name);
            if let Some(fid) = self.program.func_by_name(&qualified).or_else(|| self.program.func_by_name_ci(&qualified)) {
                if std::env::var("KARDS_DYNDISP_TRACE").is_ok() {
                    eprintln!("[dyndisp] {} recv={:?} -> {} fid={}", name, recv, qualified, fid);
                }
                return Some(fid);
            }
        }
        if std::env::var("KARDS_DYNDISP_TRACE").is_ok() {
            eprintln!("[dyndisp] {} recv={:?} modules={:?} -> MISS", name, recv, modules);
        }
        None
    }

    // --- struct member helpers -----------------------------------------------------------------------------------
    //
    // A struct is `Value::List` of `Value::List([Value::Str(field), value])` pairs: the same representation the Map
    // library primitives use for the Python host's dicts, so an ActionValue array built on the host side is readable by
    // a blueprint's `EX_StructMemberContext` without a value conversion. Member names come from the blueprint's
    // FFieldPath, interned into the program string table by the emitter.

    /// Index of the pair whose key string is `field` (exact first, then the case-insensitive retry the Python host's
    /// `case_key` performs, because Unreal names ignore case).
    fn member_pair_index(&self, list: u32, field: crate::value::StrId) -> Option<usize> {
        let items = self.arena.list(list);
        let exact = items.iter().position(|item| match item {
            Value::List(pair) => matches!(&self.arena.list(*pair)[..], [Value::Str(k), _] if *k == field),
            _ => false,
        });
        if exact.is_some() {
            return exact;
        }
        let wanted = self.text(field).to_lowercase();
        items.iter().position(|item| match item {
            Value::List(pair) => match &self.arena.list(*pair)[..] {
                [Value::Str(k), _] => self.text(*k).to_lowercase() == wanted,
                _ => false,
            },
            _ => false,
        })
    }

    /// `H.member(struct, name)`: the pair's value, or None when the struct is null/not a struct or the member is absent.
    /// The caller ([`Op::LoadMember`]) first tries [`Vm::member_get_created`], which reproduces the Python host's
    /// declared-type zero-value auto-creation for a missing member.
    fn member_get(&self, container: &Value, field: crate::value::StrId) -> Value {
        if std::env::var("KARDS_GOTCHA_TRACE").is_ok() {
            let name = self.text(field);
            if name.eq_ignore_ascii_case("text") || name.eq_ignore_ascii_case("name") {
                let keys: Vec<String> = match container {
                    Value::List(list) => self
                        .arena
                        .list(*list)
                        .iter()
                        .filter_map(|item| match item {
                            Value::List(pair) => self.arena.list(*pair).first().map(|key| {
                                let name = match key {
                                    Value::Str(id) => self.text(*id),
                                    other => format!("{:?}", other),
                                };
                                format!("{}={:?}", name, self.arena.list(*pair).get(1))
                            }),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                eprintln!("[member] field={:?} container={:?} keys={:?}", name, container, keys);
            }
        }
        match container {
            Value::List(list) => {
                let Some(index) = self.member_pair_index(*list, field) else { return Value::None };
                match &self.arena.list(*list)[index] {
                    Value::List(pair) => self.arena.list(*pair).get(1).cloned().unwrap_or(Value::None),
                    _ => Value::None,
                }
            }
            // compatibility fallback: an object used as a member bag (the old `LDIV` idiom)
            Value::Obj(id) => self.arena.get_var(*id, field),
            _ => Value::None,
        }
    }

    /// `H.set_member(struct, name, value)`: update the pair in place (keeping its key spelling), else append; a null
    /// container loses the write exactly like `Host.set_member`.
    fn member_set(&mut self, container: &Value, field: crate::value::StrId, value: Value) {
        match container {
            Value::List(list) => {
                let list = *list;
                if let Some(index) = self.member_pair_index(list, field) {
                    if let Value::List(pair) = self.arena.list(list)[index] {
                        if let Some(slot) = self.arena.list_mut(pair).and_then(|pair| pair.get_mut(1)) {
                            *slot = value;
                            return;
                        }
                    }
                }
                let pair = Value::List(self.arena.alloc_list(vec![Value::Str(field), value]));
                if let Some(items) = self.arena.list_mut(list) {
                    items.push(pair);
                }
            }
            Value::Obj(id) => self.arena.set_var(*id, field, value),
            _ => {}
        }
    }

    /// The zero value of one declared variable kind (`Host._FACTORIES` in the Python runtime): containers become an
    /// empty `Value::List` (our unified list/pair representation), `struct` an empty pair list, scalars their zero, and
    /// `str` the empty interned string. `None` when the declaration has no factory (`none`/unknown).
    fn declared_zero(&mut self, name: &str) -> Option<Value> {
        use crate::classvars::Kind;
        if std::env::var("KARDS_NO_ZERO_DEFAULTS").is_ok() {
            return None;
        }
        match self.declarations.kind_of(name)? {
            Kind::Array | Kind::Set | Kind::Map | Kind::Struct => {
                Some(Value::List(self.arena.alloc_list(Vec::new())))
            }
            Kind::Bool => Some(Value::Bool(false)),
            Kind::Int => Some(Value::Int(0)),
            Kind::Str => Some(Value::Str(self.empty_string_id())),
        }
    }

    /// The interned id of the empty string: the program's own table when it has one, otherwise the arena's dynamic
    /// suffix table (`prims::text_of` resolves that same convention).
    fn empty_string_id(&mut self) -> crate::value::StrId {
        if let Some(index) = self.program.strings.iter().position(|text| text.is_empty()) {
            return index as crate::value::StrId;
        }
        let base = self.arena.string_base;
        let sink = self.arena.string_sink.get_or_insert_with(Vec::new);
        if let Some(index) = sink.iter().position(|entry| entry.is_empty()) {
            return (base + index) as crate::value::StrId;
        }
        sink.push(String::new());
        (base + sink.len() - 1) as crate::value::StrId
    }

    /// `H.member` with the Python host's auto-creation: a missing member of a struct container is appended with the
    /// declared type's zero value and that value is returned. `None` when the member exists already (the caller falls
    /// back to [`Vm::member_get`]) or when the declaration has no factory.
    fn member_get_created(&mut self, container: &Value, field: crate::value::StrId) -> Option<Value> {
        let Value::List(list) = container else { return None };
        let list = *list;
        if self.member_pair_index(list, field).is_some() {
            return None;
        }
        let name = self.text(field);
        let value = self.declared_zero(&name)?;
        let pair = Value::List(self.arena.alloc_list(vec![Value::Str(field), value.clone()]));
        if let Some(items) = self.arena.list_mut(list) {
            items.push(pair);
        }
        Some(value)
    }

    /// Python host's `==` for `EX_SwitchValue` case matching: numbers compare across int/bool/float kinds, strings
    /// by interned text, objects by identity, lists recursively.
    fn values_equal(&self, a: &Value, b: &Value) -> bool {
        if let (Some(x), Some(y)) = (num_f64(a), num_f64(b)) {
            return x == y;
        }
        match (a, b) {
            (Value::None, Value::None) => true,
            (Value::Str(x), Value::Str(y)) => {
                x == y || self.program.string(*x) == self.program.string(*y)
            }
            (Value::Obj(x), Value::Obj(y)) => x == y,
            (Value::List(x), Value::List(y)) => {
                let left = self.arena.list(*x);
                let right = self.arena.list(*y);
                left.len() == right.len() && left.iter().zip(right.iter()).all(|(l, r)| self.values_equal(l, r))
            }
            _ => false,
        }
    }
}

/// The numeric view of a value: the Python `==` treats `False == 0` and `1 == 1.0` as true.
fn num_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Int(v) => Some(*v as f64),
        Value::Bool(v) => Some(*v as i32 as f64),
        Value::Float(v) => Some(*v as f64),
        _ => None,
    }
}
