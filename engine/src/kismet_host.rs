//! Game host for the Kismet VM: the C++ side of the original game.
//!
//! Every native here is implemented from observed bytecode call sites, not
//! guessed. Anything not listed is refused by the VM (`unmapped native call`).
//! Presentation-only notifiers are listed in `UI_ONLY`; they carry no rule
//! effect and are recorded in `ui_log` so tests can see what was suppressed.
use crate::kismet::*;

/// ESideEnum: left = 1, right = 2.
pub const LEFT: i64 = 1;
pub const RIGHT: i64 = 2;
/// kardsGameState::getMaxPossibleKredits. The rules core clamps kredits and
/// slots to 12 (RECOVERED-RULES); no bytecode sets it.
pub const MAX_KREDITS: i64 = 12;

/// U_CardFunctionsNotifier calls. Visual/audio/log only, no rule effect.
// NotifyApplyCampaignUpgrades only matters in campaign matches (it drives OnCreateCardApplyCampaignUpgrades).
const UI_ONLY: &[&str] = &[
    "NotifyChangeKredits",
    "NotifyGainDefense",
    "DirectClientLogger",
    "NotifyApplyCampaignUpgrades",
];

#[derive(Default, Clone, Debug)]
pub struct Player {
    pub kredits: i64,
    pub slots: i64,
}

#[derive(Clone, Default)]
pub struct GameHost {
    pub players: [Player; 2],
    pub ui_log: Vec<String>,
    /// Engine frame counter. Only feeds anti-tamper key derivation, never rules.
    pub frame: i64,
    /// Side whose turn it is (ESideEnum value).
    pub active_side: i64,
    /// Fixed local-client perspective, distinct from the side taking its turn.
    pub client_side: i64,
    /// Server configuration switches read through `UtilityFunctions::Get Is Server Config`.
    /// Absent keys read as false (e.g. `use_bal_edits`: balance-edit renames off).
    pub config_flags: std::collections::HashMap<String, bool>,
    /// Explicit local configuration. Missing keys report not found, as GetInt
    /// does; no production configuration or auto-ban service is contacted.
    pub config_ints: std::collections::HashMap<String, i64>,
    /// Explicit live actor roots, excluding static cards and library CDOs.
    pub scene_actors: std::collections::HashMap<String, Vec<usize>>,
}

fn idx(v: &Value) -> Res<usize> {
    match v {
        Value::Int(LEFT) => Ok(0),
        Value::Int(RIGHT) => Ok(1),
        other => Err(format!("invalid side {other:?}")),
    }
}
fn int(args: &[Value], i: usize) -> Res<i64> {
    match args.get(i) {
        Some(Value::Int(v)) => Ok(*v),
        other => Err(format!("argument {i}: expected int, got {other:?}")),
    }
}
fn write(i: usize, v: i64) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: None,
        writes: vec![(i, Value::Int(v))],
    }))
}
fn write_v(i: usize, v: Value) -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut {
        ret: None,
        writes: vec![(i, v)],
    }))
}
fn done() -> Res<Option<NativeOut>> {
    Ok(Some(NativeOut::default()))
}

impl Host for GameHost {
    fn on_spawn(&mut self, chain: &[String], object: &mut Object) {
        if chain.iter().any(|c| c == "BaseCardObject") {
            crate::kismet_card::init_members(object);
        }
    }
    fn native(
        &mut self,
        objects: &mut Vec<Object>,
        recv: &Value,
        name: &str,
        args: &[Value],
    ) -> Res<Option<NativeOut>> {
        if let Value::Obj(o) = recv {
            if objects[*o].get("cardID").is_some() {
                // Native 0x4afb640: requires cardFunction, compares its client
                // side to this card's nonzero side.
                if name.eq_ignore_ascii_case("IsOwnedByClientSide") {
                    let wired = matches!(objects[*o].get("cardFunction"), Some(Value::Obj(_)));
                    return write_v(
                        0,
                        Value::Bool(
                            wired
                                && (1..=2).contains(&self.client_side)
                                && objects[*o].get("side") == Some(&Value::Int(self.client_side)),
                        ),
                    );
                }
                if let Some(r) =
                    crate::kismet_card::call(objects, *o, name, args, self.active_side)?
                {
                    return Ok(Some(r));
                }
            }
        }
        // U_CardFunctionsNotifier forwards to receiver interfaces (online match, HUD, daily
        // missions, campaign, tutorial). Those are presentation and network, not rules. The
        // methods that return a value (blacklist/reserved checks, campaign strategy) are
        // queries into a receiver and stay unmapped.
        if let Value::Obj(o) = recv {
            if objects[*o].class == "U_CardFunctionsNotifier_C" {
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("notify")
                    && !matches!(
                        lower.as_str(),
                        "notifycheckcardblacklisted" | "notifycheckcardreserved"
                    )
                {
                    self.ui_log.push(name.to_string());
                    return done();
                }
            }
        }
        if UI_ONLY.iter().any(|u| u.eq_ignore_ascii_case(name)) {
            self.ui_log.push(name.to_string());
            return done();
        }
        let lname = name.to_ascii_lowercase();
        match lname.as_str() {
            "getgamemode" => {
                let actors = self
                    .scene_actors
                    .get("BP_Logic_C")
                    .ok_or("Scene has no BP_Logic game mode")?;
                if actors.len() != 1 {
                    return Err("Scene must contain one BP_Logic game mode".into());
                }
                Ok(Some(NativeOut {
                    ret: Some(Value::Obj(actors[0])),
                    writes: vec![],
                }))
            }
            "getgamestate" => {
                let actors = self
                    .scene_actors
                    .get("BP_GameState_Battle_C")
                    .ok_or("Scene has no battle game state")?;
                if actors.len() != 1 {
                    return Err("Scene must contain one battle game state".into());
                }
                Ok(Some(NativeOut {
                    ret: Some(Value::Obj(actors[0])),
                    writes: vec![],
                }))
            }
            "getallactorsofclass" => {
                let Some(Value::Str(class)) = args.get(1) else {
                    return Err("GetAllActorsOfClass: missing class".into());
                };
                let actors = self
                    .scene_actors
                    .get(class)
                    .ok_or_else(|| format!("Unmapped scene actor class {class}"))?;
                Ok(Some(NativeOut {
                    ret: None,
                    writes: vec![(
                        2,
                        Value::Array(actors.iter().map(|o| Value::Obj(*o)).collect()),
                    )],
                }))
            }
            "getclientsidelocationcard" => {
                let hqs: Vec<_> = objects
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| {
                        o.get("Type") == Some(&Value::Int(1))
                            && o.get("side") == Some(&Value::Int(self.client_side))
                            && o.get("Location")
                                == Some(&Value::Int(if self.client_side == 1 { 5 } else { 6 }))
                    })
                    .map(|(i, _)| Value::Obj(i))
                    .collect();
                if hqs.len() != 1 {
                    return Err("Scene must contain one local HQ".into());
                }
                Ok(Some(NativeOut {
                    ret: None,
                    writes: vec![(0, hqs[0].clone())],
                }))
            }
            "getclientside" | "getopponentside" => {
                if !(1..=2).contains(&self.client_side) {
                    return Err("Client side is not configured".into());
                }
                write(
                    0,
                    if lname == "getclientside" {
                        self.client_side
                    } else {
                        3 - self.client_side
                    },
                )
            }
            "getplayingside" => {
                if !(1..=2).contains(&self.active_side) {
                    return Err("Active side is not configured".into());
                }
                write(0, self.active_side)
            }
            "getenginesubsystem" if args == [Value::Str("ConfigSubsystem".into())] => {
                Ok(Some(NativeOut {
                    ret: Some(Value::Str("ConfigSubsystem".into())),
                    writes: vec![],
                }))
            }
            "getint" if recv == &Value::Str("ConfigSubsystem".into()) => {
                let Some(Value::Str(key)) = args.first() else {
                    return Err("ConfigSubsystem.GetInt: missing key".into());
                };
                let value = self.config_ints.get(key);
                Ok(Some(NativeOut {
                    ret: Some(Value::Bool(value.is_some())),
                    writes: vec![(1, Value::Int(value.copied().unwrap_or(0)))],
                }))
            }
            "getbool" if recv == &Value::Str("ConfigSubsystem".into()) => {
                let Some(Value::Str(key)) = args.first() else {
                    return Err("ConfigSubsystem.GetBool: missing key".into());
                };
                let value = self.config_flags.get(key);
                Ok(Some(NativeOut {
                    ret: Some(Value::Bool(value.is_some())),
                    writes: vec![(1, Value::Bool(value.copied().unwrap_or(false)))],
                }))
            }
            "getsupportlinebyside" => {
                let location = if idx(&args[0])? == 0 {
                    crate::kismet_card::loc::HQ_LEFT
                } else {
                    crate::kismet_card::loc::HQ_RIGHT
                };
                Ok(Some(NativeOut {
                    ret: Some(Value::Int(location)),
                    writes: vec![],
                }))
            }
            "getkreditbyside" => write(1, self.players[idx(&args[0])?].kredits),
            "getkreditslotbyside" => write(1, self.players[idx(&args[0])?].slots),
            // KismetNodeHelperLibrary: (Enum, value) -> enumerator name. Flora's jmap gives the raw
            // names; if a display-name override exists the strings would differ, but they only
            // feed log text and buff bookkeeping keys in the bytecode read so far.
            "getenumeratoruserfriendlyname" => match (args.first(), args.get(1)) {
                (Some(Value::Str(e)), Some(Value::Int(v))) => {
                    let names = crate::kismet_enums::names(e)
                        .ok_or_else(|| format!("enum {e} is not in kismet_enums"))?;
                    let n = names
                        .get(*v as usize)
                        .ok_or_else(|| format!("{e} has no value {v}"))?;
                    Ok(Some(NativeOut {
                        ret: Some(Value::Str((*n).into())),
                        writes: vec![],
                    }))
                }
                other => Err(format!("GetEnumeratorUserFriendlyName: {other:?}")),
            },
            // FunctionLibrary: (a, b) -> out EnumAreTheyEqual.
            "enumcomparecardlocation"
            | "enumcompareside"
            | "enumcomparefaction"
            | "enumcomparetype" => write(
                2,
                if args.first() == args.get(1) {
                    crate::kismet_enums::EQUAL
                } else {
                    crate::kismet_enums::NOT_EQUAL
                },
            ),
            "getframecount" => Ok(Some(NativeOut {
                ret: Some(Value::Int(self.frame)),
                writes: vec![],
            })),
            // kardsGameState::GetEncryptionKey: anti-tamper only.
            "get is server config" => match args.first() {
                Some(Value::Str(key)) => write_v(
                    args.len() - 1,
                    Value::Bool(self.config_flags.get(key).copied().unwrap_or(false)),
                ),
                other => Err(format!("Get Is Server Config: {other:?}")),
            },
            // DT_CardImages only holds image metadata for the card art; a headless host has none,
            // so the row is "not found" and the bytecode skips SetImageDataTableRow.
            "getdatatablerowfromname" => match args.first() {
                Some(Value::Str(t)) if t.contains("DT_CardImages") => Ok(Some(NativeOut {
                    ret: Some(Value::Bool(false)),
                    writes: vec![],
                })),
                other => Err(format!(
                    "GetDataTableRowFromName: table {other:?} is not available"
                )),
            },
            // CombatHelperFunctions::GetHandLocationBySide(side) -> ECardLocationEnum Hand_Left/Hand_Right.
            "gethandlocationbyside" => {
                let loc = if idx(&args[0])? == 0 {
                    crate::kismet_card::loc::HAND_LEFT
                } else {
                    crate::kismet_card::loc::HAND_RIGHT
                };
                Ok(Some(NativeOut {
                    ret: Some(Value::Int(loc)),
                    writes: vec![],
                }))
            }
            "getencryptionkey" => write(0, 1),
            "randomintegerinrangefromstream" => random_range(args),
            "getmaxpossiblekredits" => write(0, MAX_KREDITS),
            // key1/key2/FrameCount are anti-tamper inputs checked by the
            // native; this host stores the plain value.
            "setkreditslotbyside" => {
                self.players[idx(&args[0])?].slots = int(args, 1)?;
                done()
            }
            "setkreditbyside" => {
                self.players[idx(&args[0])?].kredits = int(args, 1)?;
                done()
            }
            _ => Ok(None),
        }
    }
}

/// UE 5.6 `FRandomStream::RandRange`, as verified in HeadlessKards/Randomness
/// (ClientRandom.Range): LCG step, mantissa fill, truncate. Arguments are
/// (stream, min, max), as called in provideKeysAndFrameCount; the advanced
/// stream is written back to argument 0.
fn random_range(args: &[Value]) -> Res<Option<NativeOut>> {
    let (min, max) = (int(args, 1)?, int(args, 2)?);
    let Some(Value::Struct(stream)) = args.get(0) else {
        return Err("RandomIntegerInRangeFromStream: stream is not a struct".into());
    };
    let seed = match stream.get("Seed") {
        Some(Value::Int(v)) => *v as u32,
        other => return Err(format!("stream Seed: {other:?}")),
    };
    let width = (max - min + 1) as i32;
    if width <= 0 {
        return Ok(Some(NativeOut {
            ret: Some(Value::Int(min)),
            writes: vec![],
        }));
    }
    let seed = seed.wrapping_mul(196314165).wrapping_add(907633515);
    let fraction = f32::from_bits(0x3F80_0000 | (seed >> 9)) - 1.0;
    let mut next = stream.clone();
    next.insert("Seed".into(), Value::Int(seed as i64));
    Ok(Some(NativeOut {
        ret: Some(Value::Int(min + (fraction * width as f32) as i64)),
        writes: vec![(0, Value::Struct(next))],
    }))
}

/// Native and user structs the card functions declare, with member defaults
/// from `jmap_class` / the exported struct assets.
pub fn register_game_structs(p: &mut Program) {
    use crate::kismet::Value::*;
    p.register_struct(
        "CardBuffData",
        vec![("cardName", Str(String::new())), ("BuffMap", Map(vec![]))],
    );
    p.register_struct(
        "RandomStream",
        vec![("InitialSeed", Int(0)), ("Seed", Int(0))],
    );
    p.register_struct(
        "S_SalvagedCardInfo",
        vec![
            ("isSalvaged", Bool(false)),
            ("salvageFaction", Int(0)),
            ("salvagedCardID", Int(0)),
        ],
    );
    p.register_struct(
        "CardsGivingAbility",
        vec![("CardsGivingAbility", Array(vec![]))],
    );
    p.register_struct("CardIDs", vec![("CardIDs", Array(vec![]))]);
    // BP_GameState_Battle.UpdateCardFunctionTriggerMap: user struct containing
    // the `ints` SetProperty (stored as an insertion-ordered unique array).
    p.register_struct("integerSetStruct", vec![("ints", Array(vec![]))]);
}
