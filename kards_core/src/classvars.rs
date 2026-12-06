//! Unreal variable declaration kinds (`kismet_py_all/classvars.json`).
//!
//! The Python reference host reproduces an Unreal Kismet rule the emitted IR has no type information for: reading an
//! instance variable (or a struct member) that nothing has assigned yet yields the **declared type's** zero value and
//! stores it on the object (`kismet/runtime/host.py::Host.iv` / `Host.member`, whose `_FACTORIES` are
//! `array -> []`, `set/map -> empty container`, `bool -> False`, `int -> 0`, `str -> ""`, `struct -> {}`; an unknown or
//! `none`-typed name reads as `None` and is not stored).
//!
//! Card and manager blueprints rely on that heavily: e.g. `card_event_desperate_measures` accumulates the cards it will
//! damage with `Array_Add(H.iv(self,'_cardsToDamage'), id)`; before the first add `_cardsToDamage` must read as an empty
//! array (it is declared `array` in the class defaults), otherwise the add is lost and the whole damage broadcast -- and
//! with it `OnOtherCardDealDamage`/`OnOtherCardDestroyed`/`OnDestroyed` -- silently does nothing.
//!
//! Class tables can be loaded from local client data.

use std::collections::HashMap;

/// The declaration kinds whose zero value the host can create. `none`/`object`/unknown names have no Unreal factory,
/// so a read keeps yielding `None` (matching `_FACTORIES` in the Python host).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Array,
    Set,
    Map,
    Bool,
    Int,
    Str,
    Struct,
}

#[derive(Default)]
pub struct Declarations(HashMap<String, Kind>);

impl Declarations {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let raw: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text)?;
        Ok(Self(
            raw.into_iter()
                .filter_map(|(name, value)| {
                    let kind = match value.as_str()? {
                        "array" => Kind::Array,
                        "set" => Kind::Set,
                        "map" => Kind::Map,
                        "bool" => Kind::Bool,
                        "int" => Kind::Int,
                        "str" => Kind::Str,
                        "struct" => Kind::Struct,
                        _ => return None,
                    };
                    Some((name.to_ascii_lowercase(), kind))
                })
                .collect(),
        ))
    }

    /// Variable names are case-insensitive.
    pub fn kind_of(&self, name: &str) -> Option<Kind> {
        self.0.get(&name.to_ascii_lowercase()).copied()
    }
}

#[cfg(test)]
pub(crate) fn fixture() -> Declarations {
    Declarations::from_json(
        r#"{
        "_cardsToDamage": "array", "usedTriggers": "array", "isSuppressed": "bool",
        "cardID": "int", "drawMessage": "str", "UberGraphFrame": "struct",
        "locationToCardsBlowingUp": "map", "FrontlineLimiters": "set"
    }"#,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declared_container_variables_resolve_case_insensitively() {
        assert_eq!(fixture().kind_of("_cardsToDamage"), Some(Kind::Array));
        assert_eq!(fixture().kind_of("_CARDSTODAMAGE"), Some(Kind::Array));
        assert_eq!(fixture().kind_of("usedTriggers"), Some(Kind::Array));
    }

    #[test]
    fn scalar_and_struct_kinds_resolve() {
        assert_eq!(fixture().kind_of("isSuppressed"), Some(Kind::Bool));
        assert_eq!(fixture().kind_of("cardID"), Some(Kind::Int));
        assert_eq!(fixture().kind_of("drawMessage"), Some(Kind::Str));
        assert_eq!(fixture().kind_of("UberGraphFrame"), Some(Kind::Struct));
        assert_eq!(fixture().kind_of("_cardsToDamage"), Some(Kind::Array));
        assert_eq!(
            fixture().kind_of("locationToCardsBlowingUp"),
            Some(Kind::Map)
        );
        assert_eq!(fixture().kind_of("FrontlineLimiters"), Some(Kind::Set));
    }

    #[test]
    fn later_declaration_wins_when_names_differ_only_in_case() {
        let declarations = Declarations::from_json(r#"{"Flags":"bool","flags":"array"}"#).unwrap();
        assert_eq!(declarations.kind_of("FLAGS"), Some(Kind::Array));
    }

    #[test]
    fn unknown_names_have_no_factory() {
        assert_eq!(fixture().kind_of("thisVariableDoesNotExist_42"), None);
    }
}
