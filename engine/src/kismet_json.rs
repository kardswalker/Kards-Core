//! Primitive/flat-array BlueprintJson bridge used by the original custom-field
//! wrappers. Signatures and EJsonType values: Flora host-bridge-phase4 evidence.
//! Nested object aliasing and string parsing/serialization are not implemented.
use crate::kismet::{NativeOut, Res, Value};
use std::collections::BTreeMap;

fn ret(value: Value) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: Some(value),
        writes: vec![],
    }))
}
fn text(args: &[Value], i: usize) -> Res<&str> {
    match args.get(i) {
        Some(Value::Str(s)) => Ok(s),
        _ => Err(format!("JSON argument {i}: expected string")),
    }
}
fn object(args: &[Value]) -> Res<&BTreeMap<String, Value>> {
    match args.first() {
        Some(Value::Struct(m)) => Ok(m),
        _ => Err("JSON: expected object".into()),
    }
}
fn flat(value: &Value) -> bool {
    matches!(
        value,
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)
    ) || matches!(value, Value::Array(a) if a.iter().all(|v| !matches!(v, Value::Array(_) | Value::Struct(_) | Value::Map(_) | Value::Obj(_))))
}
pub fn call(name: &str, args: &[Value]) -> Res<Option<NativeOut>> {
    let name = name.to_ascii_lowercase();
    let arity = match name.as_str() {
        "jsonmake" => 0,
        "jsonmakeint"
        | "jsonmakebool"
        | "jsonmakearray"
        | "conv_jsonvaluetoarray"
        | "conv_jsonvaluetointeger"
        | "conv_jsonvaluetobool" => 1,
        "jsonhasfield" | "conv_jsonobjecttojsonvalue" | "jsonremovefield" => 2,
        "jsonhastypedfield" | "jsonmakefield" => 3,
        _ => return Ok(None),
    };
    if args.len() != arity {
        return Err(format!("{name}: expected {arity} arguments"));
    }
    match name.as_str() {
        "jsonmake" => ret(Value::Struct(BTreeMap::new())),
        "jsonmakebool" | "conv_jsonvaluetobool" => match args.first() {
            Some(Value::Bool(v)) => ret(Value::Bool(*v)),
            _ => Err(format!("{name}: expected bool")),
        },
        "jsonmakeint" => match args.first() {
            Some(Value::Int(v)) if i32::try_from(*v).is_ok() => ret(Value::Int(*v)),
            _ => Err("JsonMakeInt: expected int32".into()),
        },
        "jsonmakearray" => match &args[0] {
            Value::Array(a) if a.iter().all(flat) => ret(args[0].clone()),
            _ => Err("JsonMakeArray: nested object aliasing is unsupported".into()),
        },
        "jsonhasfield" => ret(Value::Bool(object(args)?.contains_key(text(args, 1)?))),
        "jsonhastypedfield" => {
            let ty = match object(args)?.get(text(args, 1)?) {
                None => 0,
                Some(Value::Null) => 1,
                Some(Value::Str(_)) => 2,
                Some(Value::Int(_) | Value::Float(_)) => 3,
                Some(Value::Bool(_)) => 4,
                Some(Value::Array(_)) => 5,
                Some(Value::Struct(_)) => 6,
                _ => return Err("JSON: invalid field value".into()),
            };
            let Some(Value::Int(want)) = args.get(2) else {
                return Err("JsonHasTypedField: expected type enum".into());
            };
            ret(Value::Bool(ty != 0 && ty == *want))
        }
        "conv_jsonobjecttojsonvalue" => {
            let v = object(args)?
                .get(text(args, 1)?)
                .cloned()
                .unwrap_or(Value::Null);
            if !flat(&v) {
                return Err("JSON nested objects are unsupported".into());
            }
            ret(v)
        }
        "conv_jsonvaluetoarray" => match &args[0] {
            Value::Array(a) if a.iter().all(flat) => ret(args[0].clone()),
            Value::Null => ret(Value::Array(vec![])),
            _ => Err("Conv_JsonValueToArray: unsupported value".into()),
        },
        "conv_jsonvaluetointeger" => match args.first() {
            Some(Value::Int(v)) if i32::try_from(*v).is_ok() => ret(Value::Int(*v)),
            _ => Err("Conv_JsonValueToInteger: expected int32".into()),
        },
        "jsonmakefield" | "jsonremovefield" => {
            let mut fields = object(args)?.clone();
            let key = text(args, 1)?.to_string();
            if name == "jsonmakefield" {
                if !flat(&args[2]) {
                    return Err("JSON nested object aliasing is unsupported".into());
                }
                fields.insert(key, args[2].clone());
            } else {
                fields.remove(&key);
            }
            let result = Value::Struct(fields);
            Ok(Some(NativeOut {
                ret: Some(result.clone()),
                writes: vec![(0, result)],
            }))
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_presence_and_type_checks_keep_zero_false_and_empty_array() {
        for (value, ty) in [
            (Value::Int(0), 3),
            (Value::Bool(false), 4),
            (Value::Array(vec![]), 5),
        ] {
            let obj = Value::Struct(BTreeMap::from([("key".into(), value)]));
            assert_eq!(
                call("JsonHasField", &[obj.clone(), Value::Str("key".into())])
                    .unwrap()
                    .unwrap()
                    .ret,
                Some(Value::Bool(true))
            );
            assert_eq!(
                call(
                    "JsonHasTypedField",
                    &[obj.clone(), Value::Str("key".into()), Value::Int(ty)]
                )
                .unwrap()
                .unwrap()
                .ret,
                Some(Value::Bool(true))
            );
            assert_eq!(
                call(
                    "JsonHasTypedField",
                    &[obj, Value::Str("absent".into()), Value::Int(ty)]
                )
                .unwrap()
                .unwrap()
                .ret,
                Some(Value::Bool(false))
            );
        }
    }
    #[test]
    fn field_mutations_write_back_the_object_and_missing_arrays_are_empty() {
        let obj = Value::Struct(BTreeMap::new());
        let out = call(
            "JsonMakeField",
            &[obj, Value::Str("x".into()), Value::Int(4)],
        )
        .unwrap()
        .unwrap();
        assert_eq!(out.writes, vec![(0, out.ret.clone().unwrap())]);
        let out = call(
            "JsonRemoveField",
            &[out.ret.unwrap(), Value::Str("x".into())],
        )
        .unwrap()
        .unwrap();
        assert_eq!(out.ret, Some(Value::Struct(BTreeMap::new())));
        assert_eq!(
            call("Conv_JsonValueToArray", &[Value::Null])
                .unwrap()
                .unwrap()
                .ret,
            Some(Value::Array(vec![]))
        );
    }
    #[test]
    fn unsupported_aliases_signatures_and_types_fail_explicitly() {
        assert!(call(
            "JsonMakeField",
            &[
                Value::Struct(BTreeMap::new()),
                Value::Str("x".into()),
                Value::Struct(BTreeMap::new())
            ]
        )
        .is_err());
        assert!(call("JsonMakeInt", &[Value::Bool(true)]).is_err());
        assert!(call("JsonMakeInt", &[]).is_err());
        assert!(call("JsonMakeObject", &[]).unwrap().is_none());
    }
}
