//! The Python-facing module. Built with `maturin develop --features python` (or `cargo build --features python`).

use pyo3::prelude::*;
use pyo3::exceptions::PyValueError;

use crate::ir::{CallTarget, Func, FuncId, Op, Program};
use crate::session::{Session, SessionConfig};
use crate::start_info::StartInfo;
use crate::state::Side;
use crate::value::{Arena, Interner, Value};
use crate::vm::{Builtins, Vm};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

static PROGRAM_CACHE: OnceLock<Mutex<HashMap<String, Arc<Program>>>> = OnceLock::new();
static CARDDB_CACHE: OnceLock<Mutex<HashMap<String, Arc<crate::carddb::CardDb>>>> = OnceLock::new();

fn cached_program(path: &str) -> Result<Arc<Program>, String> {
    let key = std::fs::canonicalize(path).unwrap_or_else(|_| Path::new(path).to_path_buf()).to_string_lossy().into_owned();
    let cache = PROGRAM_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(program) = cache.lock().map_err(|e| e.to_string())?.get(&key).cloned() {
        return Ok(program);
    }
    let source = std::fs::read_to_string(&key).map_err(|e| format!("read KIR {key}: {e}"))?;
    let program = Arc::new(crate::ir_load::parse(&source).map_err(|e| format!("parse KIR {key}: {e}"))?);
    cache.lock().map_err(|e| e.to_string())?.insert(key, Arc::clone(&program));
    Ok(program)
}

fn cached_carddb(path: &str) -> Result<Arc<crate::carddb::CardDb>, String> {
    let key = std::fs::canonicalize(path).unwrap_or_else(|_| Path::new(path).to_path_buf()).to_string_lossy().into_owned();
    let cache = CARDDB_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(db) = cache.lock().map_err(|e| e.to_string())?.get(&key).cloned() {
        return Ok(db);
    }
    let db = Arc::new(crate::carddb::CardDb::load(Path::new(&key))?);
    cache.lock().map_err(|e| e.to_string())?.insert(key, Arc::clone(&db));
    Ok(db)
}

fn action_handler(program: &Program, kind: &str) -> Option<String> {
    let rest = kind.strip_prefix("XAction")?;
    let verbs = [rest.to_string(), rest.replace("Of", "")];
    let prefixes = ["OpponentActions", "ReceiveAction", "Handle", ""];
    verbs.iter().flat_map(|verb| prefixes.iter().map(move |prefix| format!("BP_OnlineMatch.{prefix}{verb}")))
        .find(|entry| program.func_by_name(entry).is_some())
}

/// One match's Rust VM session. A server process can reuse the cached KIR and CDO table
/// while maintaining independent mutable state per match.
#[pyclass(name = "NativeMatch")]
struct PyNativeMatch {
    session: Session,
}

#[pymethods]
impl PyNativeMatch {
    #[new]
    fn new(match_json: &str, first_side: &str, kir_path: &str, cards_path: &str) -> PyResult<Self> {
        let json: serde_json::Value = serde_json::from_str(match_json)
            .map_err(|e| PyValueError::new_err(format!("invalid match JSON: {e}")))?;
        let info = StartInfo::from_match_json(&json).map_err(PyValueError::new_err)?;
        let side = match first_side {
            "left" => Side::Left,
            "right" => Side::Right,
            _ => return Err(PyValueError::new_err("first_side must be 'left' or 'right'")),
        };
        let program = cached_program(kir_path).map_err(PyValueError::new_err)?;
        let db = cached_carddb(cards_path).map_err(PyValueError::new_err)?;
        let mut vm = Vm::new(Arc::clone(&program), Box::new(crate::prims::Prims));
        vm.arena.string_sink = Some(Vec::new());
        vm.db = Some(Arc::clone(&db));
        let data = std::env::var_os("KARDS_CORE_ASSET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(cards_path).parent().unwrap_or_else(|| Path::new(".")).into());
        let read = |name| {
            let path = data.join(name);
            std::fs::read_to_string(&path)
                .map_err(|error| PyValueError::new_err(format!("{}: {error}", path.display())))
        };
        vm.declarations = Arc::new(crate::classvars::Declarations::from_json(&read("classvars.json")?)
            .map_err(|error| PyValueError::new_err(format!("classvars.json: {error}")))?);
        vm.static_card_order = serde_json::from_str::<Vec<String>>(&read("client_static_order.json")?)
            .map_err(|error| PyValueError::new_err(format!("client_static_order.json: {error}")))?
            .into();
        vm.state = info.build_state_with_db(info.match_id, Some(db.as_ref()));

        let mut handlers = HashMap::new();
        for kind in ["XActionPlayCardFromHand", "XActionAttackCard", "XActionMoveCardToLine", "XActionStartOfTurn", "XActionEndOfTurn"] {
            if let Some(entry) = action_handler(&program, kind) {
                handlers.insert(kind.to_string(), entry);
            }
        }
        let mut session = Session::new(
            SessionConfig {
                checksum_key: format!("{:02}", info.match_id % 100),
                players: vec![info.players[0], info.players[1]],
                first_side: side,
                // The wire checksum for a side is the opposing HQ's current defense.
                hq: (session_hq(&info, Side::Right, Some(db.as_ref())), session_hq(&info, Side::Left, Some(db.as_ref()))),
            },
            vm,
            handlers,
        );
        session.turn = 1;
        session.active = side;
        session.follow_packets = true;
        session.awaiting_start = true;
        session.sync_clock();
        let trigger_cards = info.left.iter().chain(info.right.iter())
            .filter_map(|card| db.get(&card.name).map(|def| (card.card_id, def.used_triggers.clone())))
            .collect::<Vec<_>>();
        for (card_id, events) in trigger_cards {
            session.vm.state.register_triggers(card_id, &events);
        }
        Ok(Self { session })
    }

    /// Feed the exact encoded action packet used by the Python session and return its result plus state snapshot.
    fn accept(&mut self, packet: &str) -> PyResult<String> {
        let outcome = self.session.accept(packet).map_err(|e| PyValueError::new_err(format!("{e:?}")))?;
        serde_json::to_string(&serde_json::json!({
            "outcome": format!("{outcome:?}"),
            "state": self.session.state_snapshot(),
        })).map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// Return the Rust-ranked legal ordinary actions. Pending selections remain explicit and are not treated as EndTurn.
    fn ranked_actions(&self, py: Python<'_>) -> PyResult<String> {
        let session = self.session.fork_for_simulation()
            .ok_or_else(|| PyValueError::new_err("Rust session cannot create an isolated decision branch"))?;
        let ranked = py.allow_threads(move || session.ranked_bot_actions());
        let values = ranked.into_iter().map(|(score, action)| serde_json::json!({
            "score": score,
            "kind": action.kind,
            "player_id": action.player_id,
            "turn": action.turn,
            "card_id": action.card_id,
            "target_id": action.target,
            "choice_index": action.choice_index,
            "location_number": action.location_number,
            "card_code": action.card_code,
        })).collect::<Vec<_>>();
        serde_json::to_string(&values).map_err(|e| PyValueError::new_err(e.to_string()))
    }

    fn snapshot(&self) -> PyResult<String> {
        serde_json::to_string(&self.session.state_snapshot()).map_err(|e| PyValueError::new_err(e.to_string()))
    }
}

fn session_hq(info: &StartInfo, side: Side, db: Option<&crate::carddb::CardDb>) -> i64 {
    info.hq_card(side).and_then(|card| db.and_then(|db| db.get(&card.name)).map(|def| def.defense as i64)).unwrap_or(20)
}

/// Just enough host primitives for the smoke program: builtin 0 is `add`, i.e. what `MATHS['Add_IntInt']` does in the
/// Python host. The real primitive table (`host_prims_a/b/c.py`, ~300 functions) is ported in a later slice.
struct SmokeBuiltins;

impl Builtins for SmokeBuiltins {
    fn call(&mut self, id: u16, args: &[Value], _arena: &mut Arena, _ctx: &mut crate::vm::PrimsCtx) -> crate::vm::Prim {
        crate::vm::Prim::Done(match id {
            0 => Value::Int(args[0].as_int() + args[1].as_int()),
            _ => Value::None,
        })
    }
}

/// Execute a tiny hand-built program to prove the IR loop and the Python boundary.
fn sum_program() -> Program {
    // entry: locals 0,1 = 2, 3 ; call builtin 0 (add) ; return the result
    let body = vec![
        Op::LoadConst { dst: 0, value: Value::Int(2) },
        Op::LoadConst { dst: 1, value: Value::Int(3) },
        Op::Call { dst: Some(2), target: CallTarget::Builtin(0), args: vec![0, 1], outs: Vec::new() },
        Op::Return { src: Some(2) },
    ];
    Program::new(vec![Func::new(0, 3, body)], 0 as FuncId)
}

#[pyfunction]
fn version() -> &'static str {
    crate::VERSION
}

/// Smoke test of the interpreter, callable from Python: returns 2 + 3 evaluated through the IR loop.
#[pyfunction]
fn eval_smoke() -> PyResult<i32> {
    let program = sum_program();
    let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(SmokeBuiltins));
    Ok(vm.run(0, Vec::new()).as_int())
}

#[pymodule]
fn kards_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("VERSION", crate::VERSION)?;
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(eval_smoke, m)?)?;
    m.add_class::<PyNativeMatch>()?;
    Ok(())
}

/// Keeps `Interner` reachable for the next slice (the emitted program will name its variables through it).
#[allow(dead_code)]
fn _keep(interner: &mut Interner) -> u32 {
    interner.intern("attack")
}

#[allow(dead_code)]
fn _unused(_: Arena) {}
