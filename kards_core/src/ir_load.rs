//! Loading the IR text format emitted by the Python transpiler.
//!
//! Format (`kir/1`), one instruction per line, whitespace separated:
//!
//! ```text
//! KIR1
//! S 0 name
//! S 1 cardToCheck
//! F 0 params=1 nlocals=3
//! I LDC 0 s 0
//! I LDIV 1 2 0
//! I CALL 3 b0 2 1 4
//! I JZ 3 7
//! I JMP 2
//! I RET 3
//! I END
//! ```
//!
//! `LDC` kinds: `i` int, `b` bool, `f` float, `s` string id, `n` none.
//! `CALL` target: `b<id>` host primitive, `f<index>` program function. `-` as destination means "discard".

use crate::ir::{CallTarget, Func, FuncId, Op, Program};
use crate::value::{StrId, Value};

pub fn parse(text: &str) -> Result<Program, String> {
    let mut strings: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut funcs: Vec<Func> = Vec::new();
    let mut current: Option<(u16, u16, Vec<Op>)> = None;
    let mut entries: Vec<(u32, u32)> = Vec::new();
    let mut func_outs: Vec<u16> = Vec::new();

    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        let tag = it.next().unwrap_or("");
        let err = |msg: &str| format!("line {}: {}: {}", line_no + 1, msg, line);

        match tag {
            "KIR1" => {}
            "S" => {
                // `S <id> <text>`: current writers JSON-encode the text so newlines, leading/trailing spaces and the
                // empty string survive (`S 3 "a\nb"`, `S 0 ""`). Programs emitted earlier carry the raw text; a rest
                // that does not start with a quote is taken verbatim, so they still load unchanged.
                let after_tag = line.strip_prefix("S ").unwrap_or("");
                let (id_text, rest) = match after_tag.split_once(' ') {
                    Some((id_text, rest)) => (id_text, rest),
                    None => (after_tag, ""),
                };
                let id: usize = id_text.parse().map_err(|_| err("bad string id"))?;
                if id != strings.len() {
                    return Err(err("string ids must be dense and in order"));
                }
                let value = if rest.starts_with('"') {
                    serde_json::from_str::<String>(rest).map_err(|_| err("bad quoted string constant"))?
                } else {
                    rest.to_string()
                };
                strings.push(value);
            }
            "N" => {
                let index: usize = it.next().ok_or_else(|| err("missing name index"))?.parse().map_err(|_| err("bad name index"))?;
                let name = it.next().ok_or_else(|| err("missing name"))?.to_string();
                if index != names.len() {
                    return Err(err("function names must be dense and in order"));
                }
                names.push(name);
            }
            "F" => {
                if current.is_some() {
                    return Err(err("nested F"));
                }
                let _index: usize = it.next().ok_or_else(|| err("missing function index"))?.parse().map_err(|_| err("bad function index"))?;
                let mut params = 0u16;
                let mut nlocals = 0u16;
                let mut outs: Vec<u16> = Vec::new();
                for kv in it {
                    if let Some(v) = kv.strip_prefix("params=") {
                        params = v.parse().map_err(|_| err("bad params"))?;
                    } else if let Some(v) = kv.strip_prefix("nlocals=") {
                        nlocals = v.parse().map_err(|_| err("bad nlocals"))?;
                    } else if let Some(v) = kv.strip_prefix("outs=") {
                        for part in v.split(',') {
                            outs.push(part.parse().map_err(|_| err("bad outs"))?);
                        }
                    }
                }
                entries.clear();
                func_outs = outs;
                current = Some((params, nlocals, Vec::new()));
            }
            "T" => {
                if current.is_none() {
                    return Err(err("jump table outside F"));
                }
                let key: u32 = it.next().ok_or_else(|| err("missing offset"))?.parse().map_err(|_| err("bad offset"))?;
                let target: u32 = it.next().ok_or_else(|| err("missing instruction"))?.parse().map_err(|_| err("bad instruction"))?;
                entries.push((key, target));
            }
            "I" => {
                let op_name = it.next().ok_or_else(|| err("missing op"))?;
                if op_name == "END" {
                    let (params, nlocals, ops) = current.take().ok_or_else(|| err("END outside F"))?;
                    let mut func = Func::new(params, nlocals, ops);
                    func.entries = entries.clone();
                    func.outs = func_outs.clone();
                    funcs.push(func);
                    continue;
                }
                let (_, _, ops) = current.as_mut().ok_or_else(|| err("instruction outside F"))?;
                let mut next = || it.next().unwrap_or("");
                let op = match op_name {
                    "LDC" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let kind = next();
                        let raw_v = next();
                        let value = match kind {
                            "i" => Value::Int(raw_v.parse().map_err(|_| err("bad int"))?),
                            "b" => Value::Bool(matches!(raw_v, "1" | "true")),
                            "f" => Value::Float(raw_v.parse().map_err(|_| err("bad float"))?),
                            "s" => Value::Str(raw_v.parse::<StrId>().map_err(|_| err("bad str id"))?),
                            "n" => Value::None,
                            _ => return Err(err("bad LDC kind")),
                        };
                        Op::LoadConst { dst, value }
                    }
                    "MOV" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let src: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::Move { dst, src }
                    }
                    "LDIV" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let obj: u16 = next().parse().map_err(|_| err("bad obj"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        Op::LoadIvar { dst, obj, field }
                    }
                    "MKARR" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let count: usize = next().parse().map_err(|_| err("bad count"))?;
                        let mut items = Vec::with_capacity(count);
                        for _ in 0..count {
                            items.push(next().parse::<u16>().map_err(|_| err("bad item"))?);
                        }
                        Op::MakeList { dst, items }
                    }
                    "OBJREF" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let class: StrId = next().parse().map_err(|_| err("bad class"))?;
                        Op::ObjectRef { dst, class }
                    }
                    "LDFR" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let obj: u16 = next().parse().map_err(|_| err("bad obj"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        Op::LoadFrame { dst, obj, field }
                    }
                    "STFR" => {
                        let obj: u16 = next().parse().map_err(|_| err("bad obj"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        let src: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::StoreFrame { obj, field, src }
                    }
                    "STIV" => {
                        let obj: u16 = next().parse().map_err(|_| err("bad obj"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        let src: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::StoreIvar { obj, field, src }
                    }
                    "CALL" => {
                        let dst_raw = next();
                        let dst = if dst_raw == "-" { None } else { Some(dst_raw.parse::<u16>().map_err(|_| err("bad dst"))?) };
                        let target_raw = next();
                        let target = if let Some(id) = target_raw.strip_prefix('b') {
                            CallTarget::Builtin(id.parse().map_err(|_| err("bad builtin id"))?)
                        } else if let Some(id) = target_raw.strip_prefix('f') {
                            CallTarget::Func(id.parse::<FuncId>().map_err(|_| err("bad func id"))?)
                        } else {
                            return Err(err("bad call target"));
                        };
                        let argc: usize = next().parse().map_err(|_| err("bad argc"))?;
                        let mut args = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            args.push(next().parse::<u16>().map_err(|_| err("bad arg"))?);
                        }
                        let out_count: usize = next().parse().map_err(|_| err("bad out count"))?;
                        let mut call_outs = Vec::with_capacity(out_count);
                        for _ in 0..out_count {
                            call_outs.push(next().parse::<u16>().map_err(|_| err("bad out slot"))?);
                        }
                        Op::Call { dst, target, args, outs: call_outs }
                    }
                    "CALLNAME" => {
                        // `CALLNAME dst nameStr argc args... nout outs...`: dynamic dispatch resolved from `args[0]`
                        let dst_raw = next();
                        let dst = if dst_raw == "-" { None } else { Some(dst_raw.parse::<u16>().map_err(|_| err("bad dst"))?) };
                        let name: StrId = next().parse().map_err(|_| err("bad name"))?;
                        let argc: usize = next().parse().map_err(|_| err("bad argc"))?;
                        let mut args = Vec::with_capacity(argc);
                        for _ in 0..argc {
                            args.push(next().parse::<u16>().map_err(|_| err("bad arg"))?);
                        }
                        let out_count: usize = next().parse().map_err(|_| err("bad out count"))?;
                        let mut call_outs = Vec::with_capacity(out_count);
                        for _ in 0..out_count {
                            call_outs.push(next().parse::<u16>().map_err(|_| err("bad out slot"))?);
                        }
                        Op::CallName { dst, name, args, outs: call_outs }
                    }
                    "JMPV" => {
                        let src_slot: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::JumpValue { src: src_slot }
                    }
                    "JMP" => {
                        let pc: u32 = next().parse().map_err(|_| err("bad pc"))?;
                        Op::Jump(pc)
                    }
                    "JZ" => {
                        let cond: u16 = next().parse().map_err(|_| err("bad cond"))?;
                        let pc: u32 = next().parse().map_err(|_| err("bad pc"))?;
                        Op::JumpIfNot { cond, pc }
                    }
                    "PSH" => {
                        let target: u32 = next().parse().map_err(|_| err("bad target"))?;
                        Op::PushFlow { target }
                    }
                    "POP" => {
                        let ret_raw = next();
                        let ret = if ret_raw == "-" { None } else { Some(ret_raw.parse::<u16>().map_err(|_| err("bad ret"))?) };
                        Op::PopFlow { ret }
                    }
                    "RET" => {
                        let src_raw = next();
                        let src = if src_raw == "-" { None } else { Some(src_raw.parse::<u16>().map_err(|_| err("bad src"))?) };
                        Op::Return { src }
                    }
                    // Struct member access (`EX_StructMemberContext`, `EX_StructConst`) and array indexing
                    // (`EX_ArrayGetByRef`) plus the `EX_SwitchValue` case compare; all six are additive ops the
                    // Python VM has no counterpart for (see ir.rs).
                    "MKS" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        Op::MakeStruct { dst }
                    }
                    "MKSI" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        Op::InitStruct { dst }
                    }
                    "MKARRI" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        Op::InitList { dst }
                    }
                    "LDM" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let container: u16 = next().parse().map_err(|_| err("bad container"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        Op::LoadMember { dst, container, field }
                    }
                    "STM" => {
                        let container: u16 = next().parse().map_err(|_| err("bad container"))?;
                        let field: StrId = next().parse().map_err(|_| err("bad field"))?;
                        let src: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::StoreMember { container, field, src }
                    }
                    "CMPEQ" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let a: u16 = next().parse().map_err(|_| err("bad a"))?;
                        let b: u16 = next().parse().map_err(|_| err("bad b"))?;
                        Op::CompareEq { dst, a, b }
                    }
                    "GETITEM" => {
                        let dst: u16 = next().parse().map_err(|_| err("bad dst"))?;
                        let array: u16 = next().parse().map_err(|_| err("bad array"))?;
                        let index: u16 = next().parse().map_err(|_| err("bad index"))?;
                        Op::GetItem { dst, array, index }
                    }
                    "SETITEM" => {
                        let array: u16 = next().parse().map_err(|_| err("bad array"))?;
                        let index: u16 = next().parse().map_err(|_| err("bad index"))?;
                        let src: u16 = next().parse().map_err(|_| err("bad src"))?;
                        Op::SetItem { array, index, src }
                    }
                    other => return Err(err(&format!("unknown op {}", other))),
                };
                ops.push(op);
            }
            other => return Err(err(&format!("unknown tag {}", other))),
        }
    }

    if current.is_some() {
        return Err("unterminated F block".to_string());
    }
    if funcs.is_empty() {
        return Err("no functions".to_string());
    }
    let mut program = Program::with_strings(strings, funcs, 0);
    program.names = names;
    Ok(program)
}
