//! The intermediate representation the Python transpiler emits and this VM executes.
//!
//! The Python host transpiles every blueprint into a Python module whose functions are `while True: if pc == N:` state
//! machines (308,758 pc blocks in total). Emitting the same knowledge as this flat instruction array instead lets the
//! VM run a tight `match` loop: no per-node closure, no per-node list, one preallocated frame per call.

use crate::value::{StrId, Value};

pub type LocalId = u16;
pub type FuncId = u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CallTarget {
    /// A blueprint function of the same program: called directly, no name lookup.
    Func(FuncId),
    /// A host primitive (the port of `host_prims_*.py` and the Kismet library helpers).
    Builtin(u16),
}

#[derive(Clone, Debug)]
pub enum Op {
    LoadConst { dst: LocalId, value: Value },
    Move { dst: LocalId, src: LocalId },
    LoadIvar { dst: LocalId, obj: LocalId, field: StrId },
    /// Read/write the blueprint's persistent frame (`P[...]`, `EX_LetValueOnPersistentFrame`).
    LoadFrame { dst: LocalId, obj: LocalId, field: StrId },
    StoreFrame { obj: LocalId, field: StrId, src: LocalId },
    StoreIvar { obj: LocalId, field: StrId, src: LocalId },
    Call { dst: Option<LocalId>, target: CallTarget, args: Vec<LocalId>, outs: Vec<LocalId> },
    /// Dynamic call-by-name: the blueprint dispatches an object function whose target module depends on the runtime
    /// receiver (`BP_CardFunctions.CardPlayedFromHand -> OnCovertCardPlayedFromHand` in the Python host's
    /// `EngineHostBase.dispatch`). `args[0]` is the receiver; the VM resolves the module from it (card mirror ->
    /// `<def_id>.name` / `BP_BaseCard.name` / `BP_CardFunctions.name`, other objects -> their class name minus the
    /// `Default__`/`_C` decorations) and runs the matching program function, or returns None when nothing matches.
    CallName { dst: Option<LocalId>, name: StrId, args: Vec<LocalId>, outs: Vec<LocalId> },
    Jump(u32),
    /// Jump to `pc` when the local is falsy.
    JumpIfNot { cond: LocalId, pc: u32 },
    /// Push a return address on the execution-flow stack (blueprint `EX_PushExecutionFlow`, the host's `ef` list).
    PushFlow { target: u32 },
    /// Pop the flow stack and jump; when it is empty, return `ret` (the function's out parameter, if any).
    PopFlow { ret: Option<LocalId> },
    /// Blueprint `EX_ArrayConst`: build a list value from the given locals.
    MakeList { dst: LocalId, items: Vec<LocalId> },
    /// Blueprint `EX_StructConst` / the empty default of a struct-typed local: build an empty struct. A struct is
    /// represented like the Map library primitives' approximation: a list of `[key: Value::Str, value]` pairs, so a
    /// host-built ActionValue array (a Python `dict`) has the same shape the blueprint's member reads expect.
    MakeStruct { dst: LocalId },
    /// Initialise a struct-typed out parameter: like `MakeStruct`, but keep a value the caller already put there through
    /// `run_with_out_init` (Python `H.locals` defaults the out parameter to `{}`, then the caller's `H.ref` initial value
    /// overrides it when non-None).
    InitStruct { dst: LocalId },
    /// Initialise a container-typed local/out/return parameter (`ArrayProperty`/`SetProperty`/`MapProperty`): the Python
    /// host's `H.locals` gives every container a fresh empty container, so an accumulator loop (`Array_Add(out, item)`)
    /// works before the first whole-container write. Keeps a value the caller already put there through
    /// `run_with_out_init` (a seeded array out parameter), like [`Op::InitStruct`] does for structs.
    InitList { dst: LocalId },
    /// Blueprint `EX_StructMemberContext` read: look the member up by name (`H.member` in the Python host).
    LoadMember { dst: LocalId, container: LocalId, field: StrId },
    /// Blueprint store to `EX_StructMemberContext`: update or append the member (`H.set_member`).
    StoreMember { container: LocalId, field: StrId, src: LocalId },
    /// Value comparison for `EX_SwitchValue` case matching: the Python host's `key == index`.
    CompareEq { dst: LocalId, a: LocalId, b: LocalId },
    /// Blueprint `EX_ArrayGetByRef` read: `H.get_item(array, index)`, in-range or None.
    GetItem { dst: LocalId, array: LocalId, index: LocalId },
    /// Store to `EX_ArrayGetByRef`: `H.set_item(array, index, value)`; an out-of-range write is lost.
    SetItem { array: LocalId, index: LocalId, src: LocalId },
    /// Blueprint `EX_ObjectConst` / `H.obj(class)`: the module-level singleton of that class.
    ObjectRef { dst: LocalId, class: StrId },
    /// Blueprint `EX_ComputedJump`: jump to the instruction whose bytecode offset is the local's value (the ubergraph
    /// dispatches on its entry point this way). Land on the next instruction when the value is not in the table.
    JumpValue { src: LocalId },
    Return { src: Option<LocalId> },
}

impl Op {
    /// Number of locals the instruction writes; used to size the frame in the loader.
    pub fn dst_local(&self) -> Option<LocalId> {
        match self {
            Op::LoadConst { dst, .. }
            | Op::Move { dst, .. }
            | Op::LoadIvar { dst, .. }
            | Op::MakeStruct { dst }
            | Op::InitStruct { dst }
            | Op::InitList { dst }
            | Op::LoadMember { dst, .. }
            | Op::CompareEq { dst, .. }
            | Op::GetItem { dst, .. } => Some(*dst),
            Op::Call { dst, .. } | Op::CallName { dst, .. } => *dst,
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Func {
    /// Leading locals reserved for the parameters, in call order.
    pub params: u16,
    pub nlocals: u16,
    pub code: Vec<Op>,
    /// Jump table for `Op::JumpValue`: (bytecode offset, instruction index).
    pub entries: Vec<(u32, u32)>,
    /// Local slots holding this function's out parameters, in declaration order: a caller copies them back into its own
    /// locals after the call (blueprint out parameters are by reference).
    pub outs: Vec<u16>,
}

impl Func {
    pub fn new(params: u16, nlocals: u16, code: Vec<Op>) -> Self {
        Func { params, nlocals, code, entries: Vec::new(), outs: Vec::new() }
    }
}

#[derive(Debug)]
pub struct Program {
    pub funcs: Vec<Func>,
    pub entry: FuncId,
    /// The program's string table: `Value::Str` and object variable names index into it (interned at load time, so a
    /// name comparison is an integer comparison).
    pub strings: Vec<String>,
    /// Function names, in id order: an asset is one module holding all of its blueprint functions.
    pub names: Vec<String>,
}

impl Program {
    pub fn new(funcs: Vec<Func>, entry: FuncId) -> Self {
        Program { funcs, entry, strings: Vec::new(), names: Vec::new() }
    }

    pub fn with_strings(strings: Vec<String>, funcs: Vec<Func>, entry: FuncId) -> Self {
        Program { funcs, entry, strings, names: Vec::new() }
    }

    pub fn func(&self, id: FuncId) -> Option<&Func> {
        self.funcs.get(id as usize)
    }

    pub fn string(&self, id: StrId) -> &str {
        self.strings.get(id as usize).map(|s| s.as_str()).unwrap_or("")
    }

    pub fn func_by_name(&self, name: &str) -> Option<FuncId> {
        self.names.iter().position(|n| n == name).map(|i| i as FuncId)
    }

    /// Case-insensitive variant: blueprint call-site spellings differ from the definition (`SpawnCardinHandbySide`
    /// vs `SpawnCardInHandBySide`), and the host dispatch links by name ignoring case.
    pub fn func_by_name_ci(&self, name: &str) -> Option<FuncId> {
        self.names.iter().position(|n| n.eq_ignore_ascii_case(name)).map(|i| i as FuncId)
    }

    pub fn string_id(&self, name: &str) -> Option<StrId> {
        self.strings.iter().position(|s| s == name).map(|i| i as StrId)
    }
}
