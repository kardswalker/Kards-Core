//! Pure engine-library functions used by the exported blueprints (Kismet math,
//! array, set, map and string libraries). No game state, no randomness.
//!
//! Containers are values: a function that mutates its first argument returns the
//! new container as a write to argument 0, which the VM stores back through the
//! caller's variable. Sets are kept as arrays without duplicates and maps as
//! ordered key/value lists; both keep insertion order so iteration is
//! deterministic.
//!
//! Anything out of range is an error rather than a silent default.
use crate::kismet::{NativeOut, Res, Value};

fn ret(v: Value) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: Some(v),
        writes: vec![],
    }))
}
fn b(v: bool) -> Res<Option<NativeOut>> {
    ret(Value::Bool(v))
}
fn i(v: i64) -> Res<Option<NativeOut>> {
    ret(Value::Int(v))
}
fn f(v: f64) -> Res<Option<NativeOut>> {
    ret(Value::Float(v))
}
fn s(v: String) -> Res<Option<NativeOut>> {
    ret(Value::Str(v))
}
fn mutate(arr: Value, r: Option<Value>) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: r,
        writes: vec![(0, arr)],
    }))
}
fn write_only(idx: usize, v: Value, r: Option<Value>) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: r,
        writes: vec![(idx, v)],
    }))
}

fn int(a: &[Value], k: usize) -> Res<i64> {
    match a.get(k) {
        Some(Value::Int(v)) => Ok(*v),
        Some(Value::Bool(v)) => Ok(*v as i64),
        other => Err(format!("argument {k}: expected int, got {other:?}")),
    }
}
fn num(a: &[Value], k: usize) -> Res<f64> {
    match a.get(k) {
        Some(Value::Int(v)) => Ok(*v as f64),
        Some(Value::Float(v)) => Ok(*v),
        other => Err(format!("argument {k}: expected number, got {other:?}")),
    }
}
fn boolean(a: &[Value], k: usize) -> Res<bool> {
    match a.get(k) {
        Some(Value::Bool(v)) => Ok(*v),
        other => Err(format!("argument {k}: expected bool, got {other:?}")),
    }
}
fn text(a: &[Value], k: usize) -> Res<&str> {
    match a.get(k) {
        Some(Value::Str(v)) => Ok(v),
        other => Err(format!("argument {k}: expected string, got {other:?}")),
    }
}
fn arr(a: &[Value], k: usize) -> Res<Vec<Value>> {
    match a.get(k) {
        Some(Value::Array(v)) => Ok(v.clone()),
        other => Err(format!("argument {k}: expected array, got {other:?}")),
    }
}
fn map(a: &[Value], k: usize) -> Res<Vec<(Value, Value)>> {
    match a.get(k) {
        Some(Value::Map(v)) => Ok(v.clone()),
        other => Err(format!("argument {k}: expected map, got {other:?}")),
    }
}
fn want(a: &[Value], n: usize, name: &str) -> Res<()> {
    if a.len() == n {
        Ok(())
    } else {
        Err(format!("{name}: expected {n} arguments, got {}", a.len()))
    }
}
fn index(v: &[Value], k: i64, name: &str) -> Res<usize> {
    usize::try_from(k)
        .ok()
        .filter(|k| *k < v.len())
        .ok_or_else(|| format!("{name}: index {k} out of range 0..{}", v.len()))
}

/// Returns `Ok(None)` when `name` is not a library function.
pub fn call(name: &str, a: &[Value]) -> Res<Option<NativeOut>> {
    let n = a.len();
    let lname = name.to_ascii_lowercase();
    match lname.as_str() {
        "makeliteraltext" => {
            want(a, 1, name)?;
            s(text(a, 0)?.to_string())
        }
        "equalequal_texttext" => {
            want(a, 2, name)?;
            b(text(a, 0)? == text(a, 1)?)
        }
        // KismetSystemLibrary signature verified through Flora jmap.
        "makeliteralbyte" => {
            want(a, 1, name)?;
            let v = int(a, 0)?;
            if !(0..=255).contains(&v) {
                return Err("MakeLiteralByte: value outside byte range".into());
            }
            i(v)
        }
        // ---- integer math -------------------------------------------------
        "add_intint" => i(int(a, 0)?
            .checked_add(int(a, 1)?)
            .ok_or("integer overflow")?),
        "subtract_intint" => i(int(a, 0)?
            .checked_sub(int(a, 1)?)
            .ok_or("integer overflow")?),
        "multiply_intint" => i(int(a, 0)?
            .checked_mul(int(a, 1)?)
            .ok_or("integer overflow")?),
        // UE: integer division by zero logs and yields 0.
        "divide_intint" => {
            let d = int(a, 1)?;
            i(if d == 0 { 0 } else { int(a, 0)? / d })
        }
        "percent_intint" => {
            let d = int(a, 1)?;
            i(if d == 0 { 0 } else { int(a, 0)? % d })
        }
        "abs_int" => i(int(a, 0)?.abs()),
        "and_intint" => i(int(a, 0)? & int(a, 1)?),
        "max" => i(int(a, 0)?.max(int(a, 1)?)),
        "min" => i(int(a, 0)?.min(int(a, 1)?)),
        "clamp" => {
            let (lo, hi) = (int(a, 1)?, int(a, 2)?);
            i(int(a, 0)?.clamp(lo.min(hi), hi.max(lo)))
        }
        "selectint" | "selectfloat" | "selectstring" | "selectobject" | "selectvector"
        | "selectrotator" => {
            want(a, 3, name)?;
            ret(if boolean(a, 2)? {
                a[0].clone()
            } else {
                a[1].clone()
            })
        }
        "conv_inttoint64" | "conv_int64toint" | "conv_bytetoint" | "conv_inttobyte" => {
            i(int(a, 0)?)
        }
        "conv_inttodouble" => f(int(a, 0)? as f64),
        "conv_inttobool" => b(int(a, 0)? != 0),
        "conv_booltoint" => i(boolean(a, 0)? as i64),
        "greater_intint" | "greater_doubledouble" => b(num(a, 0)? > num(a, 1)?),
        "greaterequal_intint" | "greaterequal_doubledouble" => b(num(a, 0)? >= num(a, 1)?),
        "less_intint" | "less_doubledouble" => b(num(a, 0)? < num(a, 1)?),
        "lessequal_intint" | "lessequal_doubledouble" => b(num(a, 0)? <= num(a, 1)?),
        "equalequal_doubledouble" => b(num(a, 0)? == num(a, 1)?),
        "equalequal_namename" => {
            want(a, 2, name)?;
            b(text(a, 0)?.eq_ignore_ascii_case(text(a, 1)?))
        }
        "notequal_namename" => {
            want(a, 2, name)?;
            b(!text(a, 0)?.eq_ignore_ascii_case(text(a, 1)?))
        }
        "equalequal_intint"
        | "equalequal_bytebyte"
        | "equalequal_boolbool"
        | "equalequal_strstr"
        | "equalequal_objectobject" => {
            want(a, 2, name)?;
            b(a[0] == a[1])
        }
        "notequal_intint"
        | "notequal_bytebyte"
        | "notequal_boolbool"
        | "notequal_strstr"
        | "notequal_objectobject" => {
            want(a, 2, name)?;
            b(a[0] != a[1])
        }
        // ---- float math (Double) ------------------------------------------
        "add_doubledouble" => f(num(a, 0)? + num(a, 1)?),
        "subtract_doubledouble" => f(num(a, 0)? - num(a, 1)?),
        "multiply_doubledouble" | "multiply_intfloat" => f(num(a, 0)? * num(a, 1)?),
        "divide_doubledouble" => {
            let d = num(a, 1)?;
            f(if d == 0.0 { 0.0 } else { num(a, 0)? / d })
        }
        "abs" => f(num(a, 0)?.abs()),
        "fmax" => f(num(a, 0)?.max(num(a, 1)?)),
        "fmin" => f(num(a, 0)?.min(num(a, 1)?)),
        "fclamp" => f(num(a, 0)?.clamp(num(a, 1)?, num(a, 2)?)),
        "ftrunc" => i(num(a, 0)?.trunc() as i64),
        "lerp" => f(num(a, 0)? + (num(a, 1)? - num(a, 0)?) * num(a, 2)?),
        // ---- objects ------------------------------------------------------
        "isvalid" | "isvalidclass" => {
            want(a, 1, name)?;
            b(a[0] != Value::Null)
        }
        // ---- booleans -----------------------------------------------------
        "not_prebool" => b(!boolean(a, 0)?),
        "booleanand" => b(boolean(a, 0)? && boolean(a, 1)?),
        "booleanor" => b(boolean(a, 0)? || boolean(a, 1)?),
        "booleanxor" => b(boolean(a, 0)? ^ boolean(a, 1)?),
        // ---- arrays -------------------------------------------------------
        "array_length" => i(arr(a, 0)?.len() as i64),
        "array_lastindex" => i(arr(a, 0)?.len() as i64 - 1),
        "array_isempty" => b(arr(a, 0)?.is_empty()),
        "array_isnotempty" => b(!arr(a, 0)?.is_empty()),
        "array_isvalidindex" => b(int(a, 1)? >= 0 && (int(a, 1)? as usize) < arr(a, 0)?.len()),
        "array_contains" => b(arr(a, 0)?.contains(&a[1])),
        "array_find" => i(arr(a, 0)?
            .iter()
            .position(|x| *x == a[1])
            .map_or(-1, |p| p as i64)),
        // TargetArray, Index, out Item.
        "array_get" => {
            let v = arr(a, 0)?;
            let k = index(&v, int(a, 1)?, name)?;
            write_only(2, v[k].clone(), None)
        }
        "array_add" => {
            let mut v = arr(a, 0)?;
            v.push(a[1].clone());
            let k = v.len() as i64 - 1;
            mutate(Value::Array(v), Some(Value::Int(k)))
        }
        "array_addunique" => {
            let mut v = arr(a, 0)?;
            let k = match v.iter().position(|x| *x == a[1]) {
                Some(p) => p,
                None => {
                    v.push(a[1].clone());
                    v.len() - 1
                }
            };
            mutate(Value::Array(v), Some(Value::Int(k as i64)))
        }
        "array_clear" => mutate(Value::Array(vec![]), None),
        // UE RemoveItem removes every matching element and reports whether any existed.
        "array_removeitem" => {
            let v = arr(a, 0)?;
            let kept: Vec<Value> = v.iter().filter(|x| **x != a[1]).cloned().collect();
            let found = kept.len() != v.len();
            mutate(Value::Array(kept), Some(Value::Bool(found)))
        }
        "array_remove" => {
            let mut v = arr(a, 0)?;
            let k = index(&v, int(a, 1)?, name)?;
            v.remove(k);
            mutate(Value::Array(v), None)
        }
        "array_insert" => {
            let mut v = arr(a, 0)?;
            let k = int(a, 2)?;
            if k < 0 || k as usize > v.len() {
                return Err(format!("Array_Insert: index {k} out of range"));
            }
            v.insert(k as usize, a[1].clone());
            mutate(Value::Array(v), None)
        }
        "array_set" => {
            let mut v = arr(a, 0)?;
            let k = int(a, 1)?;
            if k < 0 {
                return Err("Array_Set: negative index".into());
            }
            let k = k as usize;
            if k >= v.len() {
                if !boolean(a, 3)? {
                    return Err("Array_Set: index out of range".into());
                }
                v.resize(k + 1, Value::Null);
            }
            v[k] = a[2].clone();
            mutate(Value::Array(v), None)
        }
        "array_append" => {
            let mut v = arr(a, 0)?;
            v.extend(arr(a, 1)?);
            mutate(Value::Array(v), None)
        }
        "array_reverse" => {
            let mut v = arr(a, 0)?;
            v.reverse();
            mutate(Value::Array(v), None)
        }
        "array_identical" => b(arr(a, 0)? == arr(a, 1)?),
        // ---- sets (arrays without duplicates) ------------------------------
        "set_length" => i(arr(a, 0)?.len() as i64),
        "set_isnotempty" => b(!arr(a, 0)?.is_empty()),
        "set_contains" => b(arr(a, 0)?.contains(&a[1])),
        "set_clear" => mutate(Value::Array(vec![]), None),
        "set_toarray" => write_only(1, Value::Array(arr(a, 0)?), None),
        "set_add" => {
            let mut v = arr(a, 0)?;
            if !v.contains(&a[1]) {
                v.push(a[1].clone());
            }
            mutate(Value::Array(v), None)
        }
        "set_remove" => {
            let mut v = arr(a, 0)?;
            let before = v.len();
            v.retain(|x| *x != a[1]);
            let found = v.len() != before;
            mutate(Value::Array(v), Some(Value::Bool(found)))
        }
        // ---- maps (ordered key/value lists) -------------------------------
        "map_length" => i(map(a, 0)?.len() as i64),
        "map_isnotempty" => b(!map(a, 0)?.is_empty()),
        "map_contains" => b(map(a, 0)?.iter().any(|(k, _)| *k == a[1])),
        "map_clear" => mutate(Value::Map(vec![]), None),
        "map_add" => {
            want(a, 3, name)?;
            let mut m = map(a, 0)?;
            match m.iter_mut().find(|(k, _)| *k == a[1]) {
                Some(slot) => slot.1 = a[2].clone(),
                None => m.push((a[1].clone(), a[2].clone())),
            }
            mutate(Value::Map(m), None)
        }
        // Map, Key, out Value -> found.
        "map_find" => {
            let m = map(a, 0)?;
            match m.iter().find(|(k, _)| *k == a[1]) {
                Some((_, v)) => write_only(2, v.clone(), Some(Value::Bool(true))),
                None => ret(Value::Bool(false)),
            }
        }
        "map_remove" => {
            let mut m = map(a, 0)?;
            let before = m.len();
            m.retain(|(k, _)| *k != a[1]);
            let found = m.len() != before;
            mutate(Value::Map(m), Some(Value::Bool(found)))
        }
        "map_keys" => write_only(
            1,
            Value::Array(map(a, 0)?.into_iter().map(|(k, _)| k).collect()),
            None,
        ),
        "map_values" => write_only(
            1,
            Value::Array(map(a, 0)?.into_iter().map(|(_, v)| v).collect()),
            None,
        ),
        // ---- strings ------------------------------------------------------
        "concat_strstr" => s(format!("{}{}", text(a, 0)?, text(a, 1)?)),
        "conv_inttostring" => s(int(a, 0)?.to_string()),
        "conv_booltostring" => s(if boolean(a, 0)? { "true" } else { "false" }.into()),
        "conv_stringtoname" | "conv_nametostring" | "conv_stringtotext" | "conv_texttostring"
        | "conv_nametotext" => s(text(a, 0)?.to_string()),
        // UE parses leading digits and yields 0 for anything else.
        "conv_stringtoint" => {
            let t = text(a, 0)?.trim();
            let end = t
                .char_indices()
                .find(|(k, c)| !(c.is_ascii_digit() || (*k == 0 && (*c == '-' || *c == '+'))))
                .map_or(t.len(), |(k, _)| k);
            i(t[..end].parse().unwrap_or(0))
        }
        "len" => i(text(a, 0)?.chars().count() as i64),
        "isempty" | "textisempty" => b(text(a, 0)?.is_empty()),
        "tolower" => s(text(a, 0)?.to_lowercase()),
        "startswith" => b(text(a, 0)?
            .to_lowercase()
            .starts_with(&text(a, 1)?.to_lowercase())),
        "endswith" => b(text(a, 0)?
            .to_lowercase()
            .ends_with(&text(a, 1)?.to_lowercase())),
        "equalequal_stristri" => b(text(a, 0)?.eq_ignore_ascii_case(text(a, 1)?)),
        "notequal_stristri" => b(!text(a, 0)?.eq_ignore_ascii_case(text(a, 1)?)),
        "parseintoarray" => {
            if n != 3 {
                return Err("ParseIntoArray: unexpected signature".into());
            }
            let cull = boolean(a, 2)?;
            let parts = text(a, 0)?
                .split(text(a, 1)?)
                .filter(|p| !(cull && p.is_empty()))
                .map(|p| Value::Str(p.into()))
                .collect();
            ret(Value::Array(parts))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kismet::Value::*;

    fn run(name: &str, a: &[Value]) -> NativeOut {
        call(name, a)
            .unwrap()
            .unwrap_or_else(|| panic!("{name} unmapped"))
    }

    #[test]
    fn arrays_return_the_updated_container() {
        let o = run("Array_Add", &[Array(vec![Int(1)]), Int(2)]);
        assert_eq!(o.writes, vec![(0, Array(vec![Int(1), Int(2)]))]);
        assert_eq!(o.ret, Some(Int(1)));
        let o = run(
            "Array_RemoveItem",
            &[Array(vec![Int(3), Int(4), Int(3)]), Int(3)],
        );
        assert_eq!(o.writes, vec![(0, Array(vec![Int(4)]))]);
        assert_eq!(o.ret, Some(Bool(true)));
        assert!(call("Array_Get", &[Array(vec![]), Int(0), Int(0)]).is_err());
    }
    #[test]
    fn maps_replace_and_find() {
        let m = Map(vec![(Str("a".into()), Int(1))]);
        let o = run("Map_Add", &[m, Str("a".into()), Int(5)]);
        assert_eq!(o.writes, vec![(0, Map(vec![(Str("a".into()), Int(5))]))]);
        let found = run("Map_Find", &[Map(vec![(Int(1), Int(9))]), Int(1), Int(0)]);
        assert_eq!(
            (found.ret, found.writes),
            (Some(Bool(true)), vec![(2, Int(9))])
        );
        assert_eq!(
            run("Map_Find", &[Map(vec![]), Int(1), Int(0)]).ret,
            Some(Bool(false))
        );
    }
    #[test]
    fn engine_division_is_total() {
        assert_eq!(run("Divide_IntInt", &[Int(7), Int(0)]).ret, Some(Int(0)));
        assert_eq!(run("Divide_IntInt", &[Int(-7), Int(2)]).ret, Some(Int(-3)));
        assert_eq!(run("Percent_IntInt", &[Int(7), Int(0)]).ret, Some(Int(0)));
    }
    #[test]
    fn strings_match_unreal_conversions() {
        assert_eq!(
            run("Conv_StringToInt", &[Str("12ab".into())]).ret,
            Some(Int(12))
        );
        assert_eq!(
            run("Conv_StringToInt", &[Str("x".into())]).ret,
            Some(Int(0))
        );
        assert_eq!(
            run("NotEqual_StriStri", &[Str("Ab".into()), Str("aB".into())]).ret,
            Some(Bool(false))
        );
    }
    #[test]
    fn unknown_names_are_not_swallowed() {
        assert!(call("GetPlayerController", &[]).unwrap().is_none());
    }

    #[test]
    fn names_ignore_case_while_strings_preserve_it() {
        let args = [Str("Card_X".into()), Str("card_x".into())];
        assert_eq!(run("EqualEqual_NameName", &args).ret, Some(Bool(true)));
        assert_eq!(run("NotEqual_NameName", &args).ret, Some(Bool(false)));
        assert_eq!(run("EqualEqual_StrStr", &args).ret, Some(Bool(false)));
    }
}
