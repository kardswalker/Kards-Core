//! `BaseCardObject` as seen from bytecode: the members its C++ parent exposes
//! and the native methods the blueprints call on it.
//!
//! Member and method names come from the exported call sites. Semantics are
//! inferred from how the bytecode uses them and from the card default objects;
//! where that is not enough the method is left out and the VM refuses it.
use crate::kismet::*;

/// ECardLocationEnum, in the order of the switch in `BP_CardFunctions.CreateCard`.
pub mod loc {
    pub const NOT_AVAILABLE: i64 = 0;
    pub const DECK_LEFT: i64 = 1;
    pub const DECK_RIGHT: i64 = 2;
    pub const HAND_LEFT: i64 = 3;
    pub const HAND_RIGHT: i64 = 4;
    pub const HQ_LEFT: i64 = 5;
    pub const HQ_RIGHT: i64 = 6;
    pub const FRONTLINE: i64 = 7;
    pub const DISCARD: i64 = 8;
    pub const DECK: i64 = 9;
}

#[derive(Clone, Copy)]
enum M {
    Int,
    Bool,
    Text,
    Array,
    Map,
    Struct,
    Obj,
}
use M::*;

/// Gameplay members of the native `BaseCardObject` with their jmap types
/// (`jmap_class BaseCardObject`). Visual-only members are left out; reading one
/// from bytecode is an "uninitialised instance variable" error on purpose.
const MEMBERS: &[(&str, M)] = &[
    ("attack", Int),
    ("attackBuff", Int),
    ("defense", Int),
    ("range", Int),
    ("kredits", Int),
    ("kreditsBuff", Int),
    ("KreditsTax_AsEnemyTarget", Int),
    ("operationCost", Int),
    ("operationCostBuff", Int),
    ("effectDamage", Int),
    ("heavyArmor", Int),
    ("heavyArmorBuff", Int),
    ("cipher", Int),
    ("CardID", Int),
    ("movementLeft", Int),
    ("attackLeft", Int),
    ("enterPlayOnTurn", Int),
    ("Location", Int),
    ("side", Int),
    ("originalSide", Int),
    ("locationNumber", Int),
    ("pinnedTurns", Int),
    ("attackCountThisTurn", Int),
    ("maxAttack", Int),
    ("maxDefense", Int),
    ("gotchaActivated", Int),
    ("chooseOneIndex", Int),
    ("cardHighlightBits", Int),
    ("salvageFaction", Int),
    ("exileNation", Int),
    ("faction", Int),
    ("rarity", Int),
    ("cardSet", Int),
    ("EffectType", Int),
    ("visualCardWeight", Int),
    ("selectTargetOnPlayedFromHand", Bool),
    ("waitWithOnOtherCardPlayedUntilHandTargetSelected", Bool),
    ("hasDeployment", Bool),
    ("hasDestruction", Bool),
    ("hasBlitz", Bool),
    ("hasAmbush", Bool),
    ("hasSmokescreen", Bool),
    ("hasMobilize", Bool),
    ("hasAlpine", Bool),
    ("hasFury", Bool),
    ("hasGuard", Bool),
    ("hasShock", Bool),
    ("hasCovert", Bool),
    ("hasScrying", Bool),
    ("hasPincer", Bool),
    ("hasSalvage", Bool),
    ("cardSeen", Bool),
    ("hasEverAttacked", Bool),
    ("hasBeenAttackedThisTurn", Bool),
    ("hasAttackedThisTurn", Bool),
    ("isBeingGuarded", Bool),
    ("isImmune", Bool),
    ("underEnemyControl", Bool),
    ("isGoldCard", Bool),
    ("handCardLookDirty", Bool),
    ("isSalvaged", Bool),
    ("isSuppressed", Bool),
    ("isRevealed", Bool),
    ("skipCardMarkers", Bool),
    ("campaignUpgradable", Bool),
    ("campaignName", Text),
    ("title", Text),
    ("Text", Text),
    ("Name", Text),
    ("flavorText", Text),
    ("selectHandCardNotifyText", Text),
    ("returnSet", Int),
    ("isReserved", Bool),
    ("isInPermanentPool", Bool),
    ("showBoostIcon", Bool),
    ("isDraw", Bool),
    ("isDiscard", Bool),
    ("isRemoval", Bool),
    ("isDirectDamage", Bool),
    ("isHQDamage", Bool),
    ("isHQRepair", Bool),
    ("isRepair", Bool),
    ("isKreditsBuff", Bool),
    ("isAttackBuff", Bool),
    ("isDefenseBuff", Bool),
    ("customName1", Text),
    ("customName2", Text),
    ("spawnCardName", Text),
    ("spawnCardChosen", Text),
    ("buffsFromCards", Map),
    ("receivedAbilitiesFromCards", Map),
    ("cardsBuffedByThisCard", Array),
    ("cardsGivingImmunity", Array),
    ("activeUpgrades", Array),
    ("usedTriggers", Array),
    ("chooseOneCards", Array),
    ("suppressionExceptionTriggers", Array),
    ("extraHelpTextBubbleTypes", Array),
    ("helpTextBubbleTypes", Array),
    ("customJson", Struct),
    ("GameplayTags", Struct),
    ("CurrentTarget", Obj),
    ("targetOverride", Obj),
    ("cardFunction", Obj),
];

fn default_member(m: M) -> Value {
    match m {
        Int => Value::Int(0),
        Bool => Value::Bool(false),
        Text => Value::Str(String::new()),
        Array => Value::Array(vec![]),
        Map => Value::Map(vec![]),
        Struct => Value::Struct(Default::default()),
        Obj => Value::Null,
    }
}

/// Give a new card object the members of its native parent class that its
/// class default object did not set. Called for every `BaseCardObject` spawn.
pub fn init_members(o: &mut Object) {
    // Default objects export enums as "EName::value" strings and Text as a struct;
    // bytecode compares enum numbers and plain strings.
    let keys: Vec<String> = o.vars.keys().cloned().collect();
    for k in keys {
        let v = match o.vars.get(&k) {
            Some(Value::Str(s)) => crate::kismet_enums::parse(s).map(Value::Int),
            Some(Value::Struct(t)) if t.contains_key("SourceString") => Some(
                t.get("LocalizedString")
                    .or_else(|| t.get("SourceString"))
                    .cloned()
                    .unwrap_or(Value::Str(String::new())),
            ),
            _ => None,
        };
        if let Some(v) = v {
            o.vars.insert(k, v);
        }
    }
    for (name, m) in MEMBERS {
        match (o.get(name).cloned(), m) {
            (None, _) => o.set(name, default_member(*m)),
            (Some(Value::Array(rows)), Map) => {
                let pairs = rows
                    .into_iter()
                    .filter_map(|r| match r {
                        Value::Struct(s) => Some((s.get("Key")?.clone(), s.get("Value")?.clone())),
                        _ => None,
                    })
                    .filter(|(k, _)| *k != Value::Str(String::new()))
                    .collect();
                o.set(name, Value::Map(pairs));
            }
            _ => {}
        }
    }
}

/// Prepare a freshly spawned card object. `vars` already holds the class
/// defaults (`Default__<card>`), so stats come from the blueprint itself.
pub fn init_card(o: &mut Object, side: i64, card_id: i64, location: i64) {
    let get = |o: &Object, k: &str| match o.get(k) {
        Some(Value::Int(v)) => *v,
        _ => 0,
    };
    let (attack, defense) = (get(o, "attack"), get(o, "defense"));
    init_members(o);
    for (k, v) in [
        ("side", Value::Int(side)),
        ("cardID", Value::Int(card_id)),
        ("CardID", Value::Int(card_id)),
        ("Location", Value::Int(location)),
        ("isSuppressed", Value::Bool(false)),
        ("maxDefense", Value::Int(defense)),
        ("__attack", Value::Int(attack)),
        ("__defense", Value::Int(defense)),
    ] {
        o.set(k, v);
    }
}

use crate::kismet_enums::ty;
fn is_unit(t: i64) -> bool {
    matches!(
        t,
        ty::TANK
            | ty::FIGHTER
            | ty::BOMBER
            | ty::INFANTRY
            | ty::ARTILLERY
            | ty::ANTIAIR
            | ty::ANTITANK
            | ty::TANKDESTROYER
    )
}
fn type_id(o: &Object) -> i64 {
    match o.get("Type") {
        Some(Value::Int(t)) => *t,
        _ => 0,
    }
}
fn var_int(o: &Object, k: &str) -> i64 {
    match o.get(k) {
        Some(Value::Int(v)) => *v,
        _ => 0,
    }
}
fn flag(o: &Object, k: &str) -> Value {
    Value::Bool(o.get(k) == Some(&Value::Bool(true)))
}
fn int_arg(args: &[Value], i: usize) -> Res<i64> {
    match args.get(i) {
        Some(Value::Int(v)) => Ok(*v),
        other => Err(format!("argument {i}: expected int, got {other:?}")),
    }
}
fn write(i: usize, v: Value) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: None,
        writes: vec![(i, v)],
    }))
}
fn out(v: Value) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: None,
        writes: vec![(0, v)],
    }))
}
fn done() -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut::default()))
}

/// Returns `Ok(None)` for methods this model does not implement.
pub fn call(
    objects: &mut [Object],
    me: usize,
    name: &str,
    args: &[Value],
    active_side: i64,
) -> Res<Option<NativeOut>> {
    let o = &objects[me];
    let ty = type_id(o);
    let location = var_int(o, "Location");
    let lname = name.to_ascii_lowercase();
    match lname.as_str() {
        "isunit" => out(Value::Bool(is_unit(ty))),
        "islocation" => out(Value::Bool(ty == ty::LOCATION)),
        "isorder" => out(Value::Bool(ty == ty::ORDER)),
        "isinfantry" => out(Value::Bool(ty == ty::INFANTRY)),
        "istank" => out(Value::Bool(ty == ty::TANK)),
        "isartillery" => out(Value::Bool(ty == ty::ARTILLERY)),
        "isfighter" => out(Value::Bool(ty == ty::FIGHTER)),
        "isbomber" => out(Value::Bool(ty == ty::BOMBER)),
        "isantiair" => out(Value::Bool(ty == ty::ANTIAIR)),
        "isantitank" => out(Value::Bool(ty == ty::ANTITANK)),
        "istankdestroyer" => out(Value::Bool(ty == ty::TANKDESTROYER)),
        "isgotcha" => out(Value::Bool(ty == ty::GOTCHA)),
        // Native RVA 0x4afaac0 compares the name against these three cards.
        "isforecastcard" => {
            let Some(Value::Str(name)) = o.get("Name") else {
                return Err("IsForecastCard: invalid card name".into());
            };
            out(Value::Bool(
                [
                    "card_event_sunny1_blue_sky",
                    "card_event_rain1_mist",
                    "card_event_storm1_gale",
                ]
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n)),
            ))
        }
        // Native 0x4afbbb0 queries subtype attributes. The no-subtype branch
        // is proven false; subtype/weather semantics still require modelling.
        "isweathercard" => {
            if matches!(o.get("GameplayTags"), Some(Value::Array(tags)) if tags.iter().any(|t|
                matches!(t, Value::Str(s) if s.eq_ignore_ascii_case("subtype") || s.to_ascii_lowercase().starts_with("subtype."))))
            {
                return Err("IsWeatherCard: subtype attributes are not modelled yet".into());
            }
            out(Value::Bool(false))
        }
        // Native RVA 0x4af8f40: ability.bond tag AND no bond_removed ability.
        "hasbond" => {
            let tagged = matches!(o.get("GameplayTags"), Some(Value::Array(tags)) if tags.iter().any(|t|
                matches!(t, Value::Str(s) if s.eq_ignore_ascii_case("ability.bond") || s.to_ascii_lowercase().starts_with("ability.bond."))));
            let removed = matches!(o.get("receivedAbilitiesFromCards"), Some(Value::Map(m)) if m.iter().any(|(k,v)|
                k == &Value::Str("bond_removed".into()) && matches!(v, Value::Struct(f) if matches!(f.get("CardsGivingAbility"),Some(Value::Array(a)) if !a.is_empty()))));
            out(Value::Bool(tagged && !removed))
        }
        "isairunit" => out(Value::Bool(matches!(ty, ty::FIGHTER | ty::BOMBER))),
        // Inferred: every unit that is not an aircraft.
        "isgroundunit" => out(Value::Bool(
            is_unit(ty) && !matches!(ty, ty::FIGHTER | ty::BOMBER),
        )),
        "islocatedindeck" => out(Value::Bool(matches!(
            location,
            loc::DECK_LEFT | loc::DECK_RIGHT | loc::DECK
        ))),
        "islocatedinhand" => out(Value::Bool(matches!(
            location,
            loc::HAND_LEFT | loc::HAND_RIGHT
        ))),
        "islocatedonboard" => out(Value::Bool(matches!(
            location,
            loc::HQ_LEFT | loc::HQ_RIGHT | loc::FRONTLINE
        ))),
        "getoppositeside" => out(Value::Int(3 - var_int(o, "side"))),
        // Covert is a keyword; none of the data read so far sets it, and a revealed
        // covert card is an ordinary card. Refuse rather than guess for covert cards.
        "isunrevealedcovertcard" => {
            if o.get("hasCovert") == Some(&Value::Bool(true)) {
                Err("IsUnrevealedCovertCard: covert cards need the reveal state".into())
            } else {
                out(Value::Bool(false))
            }
        }
        // Totals are the stored base plus the permanent buff members; temporary
        // buffs from other cards are not modelled yet.
        "gettotalattack" => out(Value::Int(
            var_int(o, "__attack") + var_int(o, "attackBuff"),
        )),
        "gettotaldefense" => out(Value::Int(var_int(o, "__defense"))),
        "gettotalkreditcost" => out(Value::Int(
            var_int(o, "kredits") + var_int(o, "kreditsBuff"),
        )),
        "gettotaloperationcost" => out(Value::Int(
            var_int(o, "operationCost") + var_int(o, "operationCostBuff"),
        )),
        "gettotalheavyarmor" => out(Value::Int(
            var_int(o, "heavyArmor") + var_int(o, "heavyArmorBuff"),
        )),
        "getanddecryptattack" => out(Value::Int(var_int(o, "__attack"))),
        "getanddecryptdefense" => out(Value::Int(var_int(o, "__defense"))),
        "getanddecryptkredit" => out(Value::Int(var_int(o, "kredits"))),
        "getanddecryptattackbuff" => out(Value::Int(var_int(o, "attackBuff"))),
        "getanddecryptkreditbuff" => out(Value::Int(var_int(o, "kreditsBuff"))),
        "gethasguard" => out(flag(o, "hasGuard")),
        "gethasambush" => out(flag(o, "hasAmbush")),
        "gethasblitz" => out(flag(o, "hasBlitz")),
        "gethasfury" => out(flag(o, "hasFury")),
        "gethasalpine" => out(flag(o, "hasAlpine")),
        "gethasshock" => out(flag(o, "hasShock")),
        "gethassmokescreen" => out(flag(o, "hasSmokescreen")),
        "gethasimmune" => out(flag(o, "isImmune")),
        "ispinned" => out(Value::Bool(var_int(o, "pinnedTurns") > 0)),
        // Native body RVA 0x4b13f30 (host-bridge-phase4/native-pincer.json):
        // customJson.HasField("pincer_givers") || HasField("pincer_receiver").
        // Presence is enough, even for an empty array or a receiver value of 0.
        "hasactivepincereffect" => match o.get("customJson") {
            Some(Value::Struct(fields)) => out(Value::Bool(
                fields.contains_key("pincer_givers") || fields.contains_key("pincer_receiver"),
            )),
            other => Err(format!(
                "hasActivePincerEffect: invalid customJson {other:?}"
            )),
        },
        // Native RVA 0x4ae3ef0: customName1.ToString(), split on ';', cull
        // empty entries, compare complete tokens (ASCII case-insensitive).
        "customname1hasattribute" => {
            let Some(Value::Str(attribute)) = args.first() else {
                return Err("CustomName1HasAttribute: missing attribute".into());
            };
            let Some(Value::Str(attributes)) = o.get("customName1") else {
                return Err("CustomName1HasAttribute: invalid text".into());
            };
            write(
                1,
                Value::Bool(
                    !attribute.is_empty()
                        && attributes
                            .split(';')
                            .filter(|token| !token.is_empty())
                            .any(|token| token.eq_ignore_ascii_case(attribute)),
                ),
            )
        }
        "isdamaged" => out(Value::Bool(
            var_int(o, "__defense") < var_int(o, "maxDefense"),
        )),
        "hasattackleft" => out(Value::Bool(var_int(o, "attackLeft") > 0)),
        "hasmovementleft" => out(Value::Bool(var_int(o, "movementLeft") > 0)),
        // BaseCardObject vtable 0x7e15528, slot 0x2b0 -> 0x22b83b0:
        // writes canIt=true only. Strings/target outputs remain untouched.
        "canplayfromhand" => write(0, Value::Bool(true)),
        // Same true-only native default at vtable slot 0x2c8.
        "canbetargetted" => write(0, Value::Bool(true)),
        // Slot 0x2c0 -> 0x1462df0 writes blocked=false only.
        "blockcardfrombeingplayedfromhand" => write(0, Value::Bool(false)),
        "getcardsbuffedbythiscard" => out(o
            .get("cardsBuffedByThisCard")
            .cloned()
            .unwrap_or(Value::Array(vec![]))),
        // The buffs map is keyed by the instigating card's ID (ChangeBuffsFromCards: Map_Add(buffsFromCards, instigatorID, ..)).
        "isbuffedbycard" => {
            let id = int_arg(args, 0)?;
            let has = matches!(o.get("buffsFromCards"), Some(Value::Map(m)) if m.iter().any(|(k, _)| *k == Value::Int(id)));
            write(1, Value::Bool(has))
        }
        "issamesideunit" => {
            let side = int_arg(args, 0)?;
            write(1, Value::Bool(side == var_int(o, "side") && is_unit(ty)))
        }
        // GameplayTag matching is hierarchical: card tag "ability.forecast" matches
        // the query tag "ability" (MatchesTag). Runtime effect tags are not modelled.
        "gethasgameplaytag" => {
            let query = match args.first() {
                Some(Value::Struct(t)) => match t.get("TagName") {
                    Some(Value::Str(s)) => s.clone(),
                    other => return Err(format!("getHasGameplayTag: tag {other:?}")),
                },
                other => return Err(format!("getHasGameplayTag: {other:?}")),
            };
            let has = match o.get("GameplayTags") {
                Some(Value::Array(tags)) => tags.iter().any(|t| matches!(t, Value::Str(s) if s == &query || s.starts_with(&format!("{query}.")))),
                _ => false,
            };
            write(1, Value::Bool(has))
        }
        // Encryption only guards memory against tampering. Creating the card seeds the
        // stored stats from the default object, which is what InitializeEncryption does.
        "initializeencryption" => {
            let (a, d) = (var_int(o, "attack"), var_int(o, "defense"));
            objects[me].set("__attack", Value::Int(a));
            objects[me].set("__defense", Value::Int(d));
            done()
        }
        "setencryptionkey" | "initstaticgameplaytags" | "setimagedatatablerow" => done(),
        "issideactive" => write(1, Value::Bool(int_arg(args, 0)? == active_side)),
        "hascustomability" => {
            let name = match args.first() {
                Some(Value::Str(s)) => s.clone(),
                other => return Err(format!("HasCustomAbility: {other:?}")),
            };
            let has = matches!(o.get("receivedAbilitiesFromCards"), Some(Value::Map(m))
                if m.iter().any(|(k, v)| *k == Value::Str(name.clone()) && matches!(v, Value::Struct(s) if matches!(s.get("CardsGivingAbility"), Some(Value::Array(a)) if !a.is_empty()))));
            write(1, Value::Bool(has))
        }
        // Native RVA 0x4af9260: find the ability entry, then search its
        // CardsGivingAbility int array for the exact instigator ID.
        "hascustomabilityfromcard" => {
            let Some(Value::Str(ability)) = args.first() else {
                return Err("HasCustomAbilityFromCard: missing ability".into());
            };
            let giver = int_arg(args, 1)?;
            let Some(Value::Map(entries)) = o.get("receivedAbilitiesFromCards") else {
                return Err("HasCustomAbilityFromCard: invalid ability map".into());
            };
            let has = match entries
                .iter()
                .find(|(key, _)| key == &Value::Str(ability.clone()))
            {
                None => false,
                Some((_, Value::Struct(fields))) => match fields.get("CardsGivingAbility") {
                    Some(Value::Array(ids)) => ids.contains(&Value::Int(giver)),
                    _ => return Err("HasCustomAbilityFromCard: invalid giver array".into()),
                },
                _ => return Err("HasCustomAbilityFromCard: invalid ability record".into()),
            };
            write(2, Value::Bool(has))
        }
        // newValue, key1, key2, FrameCount: the keys are anti-tamper inputs.
        "setandencryptdefense" => {
            let v = match args.first() {
                Some(Value::Int(v)) => *v,
                other => return Err(format!("setAndEncryptDefense: {other:?}")),
            };
            objects[me].set("__defense", Value::Int(v));
            done()
        }
        "setandencryptattack" => {
            let v = match args.first() {
                Some(Value::Int(v)) => *v,
                other => return Err(format!("setAndEncryptAttack: {other:?}")),
            };
            objects[me].set("__attack", Value::Int(v));
            done()
        }
        "setandencryptkredit" => {
            let value = int_arg(args, 0)?;
            objects[me].set("kredits", Value::Int(value));
            done()
        }
        _ => Ok(hook_default(name)),
    }
}

/// Output parameters of the `BaseCardObject` event hooks that have any, as
/// declared by the native class (`jmap_class BaseCardObject`): (name, [(arg
/// index, zero value)]). A hook no card overrides is an empty event, and an
/// unimplemented Unreal event leaves its outputs zero-initialised.
const HOOK_OUTS: &[(&str, &[(usize, M)])] = &[
    ("OnAttemptedDiscard", &[(0, Bool)]),
    ("OnBeforeFullyRepaired", &[(1, Bool)]),
    ("OnBeforeGainDefense", &[(0, Bool)]),
    ("OnBeforeOtherCardDeploymentTrigger", &[(1, Bool)]),
    ("OnBeforeOtherCardGainDefense", &[(2, Int), (3, Bool)]),
    ("OnBeforeOtherCardGainDefenseAfterAdd", &[(2, Bool)]),
    ("OnBeforeOtherCardLoseMobilize", &[(1, Bool)]),
    ("OnBeforeRetreat", &[(0, Bool)]),
    ("OnCardDealDamage", &[(5, Bool)]),
    ("OnCardDealDamage_ModifyDamageDealt", &[(4, Int)]),
    ("OnCounterMeasureTriggered", &[(1, Bool)]),
    ("OnDealDamageAddDamageAfterCalc", &[(5, Int)]),
    ("OnDeploymentEffectTriggered", &[(2, Int)]),
    ("OnDestructionEffectTriggered", &[(3, Int)]),
    ("OnOtherCardAttacks", &[(2, Bool), (3, Bool)]),
    ("OnOtherCardAttackSwitchTarget", &[(2, Obj)]),
    ("OnOtherCardDealDamageAddDamage", &[(5, Int), (6, Bool)]),
    (
        "OnOtherCardDealDamageAddDamageAfterCalc",
        &[(5, Int), (6, Bool)],
    ),
    ("OnOtherCardRetreat", &[(1, Bool)]),
];

fn hook_default(name: &str) -> Option<NativeOut> {
    let (_, outs) = HOOK_OUTS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    Some(NativeOut {
        ret: None,
        writes: outs.iter().map(|(i, m)| (*i, default_member(*m))).collect(),
    })
}
