//! Experimental recovered-rule scene with a validated local unit/order play
//! entry and low-level function probes. It is not the network engine's IR State
//! adapter or a complete match/action implementation. Public action helpers
//! apply a rollback boundary; direct `vm` access remains a development escape.
use crate::kismet::*;
use crate::kismet_card::{init_card, loc};
use crate::kismet_host::{register_game_structs, GameHost};

pub struct BattleVm {
    pub vm: Vm<GameHost>,
    pub card_functions: usize,
    pub game_state: usize,
    pub logic: Option<usize>,
}

#[derive(Debug, serde::Serialize)]
pub struct PlayReceipt {
    pub card_id: i64,
    pub side: i64,
    pub kredits_before: i64,
    pub kredits_after: i64,
    pub location: i64,
}

impl BattleVm {
    /// Validated local-client unit/order play. Validation uses BP_Logic and the
    /// original card/target-library hooks; settlement uses PlayCardFromHand.
    /// Counters, covert cards and choice continuations are not admitted yet.
    pub fn play_from_hand(
        &mut self,
        side: i64,
        card_id: i64,
        target_id: i64,
        position: Option<i64>,
    ) -> Res<PlayReceipt> {
        let logic = self.logic.ok_or("Play requires the BP_Logic export")?;
        let (cf, gs) = (self.card_functions, self.game_state);
        self.vm.transaction(|vm| {
            if !(1..=2).contains(&side)
                || side != vm.host.active_side
                || side != vm.host.client_side
            {
                return Err("Play requires the active local-client side".into());
            }
            if vm.objects[gs].get("MatchFinished") == Some(&Value::Bool(true)) {
                return Err("Match is finished".into());
            }
            let scope = vm.call(gs, "IsActionProcess", vec![])?;
            if scope.outs.get("actionprocess") != Some(&Value::Bool(false)) {
                return Err("Cannot start a player action during another action".into());
            }
            let lookup = |vm: &Vm<GameHost>, id: i64| -> Res<usize> {
                if id <= 0 {
                    return Err("Invalid card ID".into());
                }
                vm.objects
                    .iter()
                    .position(|o| o.get("CardID") == Some(&Value::Int(id)))
                    .ok_or_else(|| format!("Unknown card ID {id}"))
            };
            let card = lookup(vm, card_id)?;
            let hand = if side == 1 {
                loc::HAND_LEFT
            } else {
                loc::HAND_RIGHT
            };
            let row = if side == 1 {
                loc::HQ_LEFT
            } else {
                loc::HQ_RIGHT
            };
            let c = &vm.objects[card];
            if c.get("side") != Some(&Value::Int(side))
                || c.get("Location") != Some(&Value::Int(hand))
            {
                return Err("Card must be in the acting player's hand".into());
            }
            let kind = match c.get("Type") {
                Some(Value::Int(k)) => *k,
                _ => return Err("Invalid card type".into()),
            };
            if !(2..=10).contains(&kind)
                || c.get("hasCovert") == Some(&Value::Bool(true))
                || c.get("waitWithOnOtherCardPlayedUntilHandTargetSelected")
                    == Some(&Value::Bool(true))
                || !matches!(c.get("chooseOneCards"),Some(Value::Array(v)) if v.is_empty())
            {
                return Err("Unsupported counter/covert/choice play".into());
            }
            let targeted = c.get("selectTargetOnPlayedFromHand") == Some(&Value::Bool(true));
            if kind == 2 && targeted && target_id == 0 {
                return Err("Order requires a target".into());
            }
            if !targeted && target_id != 0 {
                return Err("Card does not select a target".into());
            }
            let target = if target_id == 0 {
                Value::Null
            } else {
                Value::Obj(lookup(vm, target_id)?)
            };
            // Native row positions include the HQ. Append after every card in
            // the row, matching FetchCardsByLocation/GetNextCardLocationNumber.
            let count = vm
                .objects
                .iter()
                .filter(|o| o.get("Location") == Some(&Value::Int(row)))
                .count() as i64;
            let at = position.unwrap_or(count);
            if kind != 2 && !(0..=count).contains(&at) {
                return Err("Invalid support-line insertion position".into());
            }
            vm.objects[logic].set("mySide", Value::Int(side));
            vm.objects[logic].set("myRealSide", Value::Int(side));
            vm.objects[card].set("targetOverride", Value::Null);
            vm.objects[card].set("CurrentTarget", target.clone());
            let validation = vm.call(
                logic,
                "CanPlayCardFromHand",
                vec![("cardID".into(), Value::Int(card_id))],
            )?;
            if validation.outs.get("yes") != Some(&Value::Bool(true)) {
                return Err("BP_Logic rejected the play".into());
            }
            if target_id > 0 {
                vm.objects[card].set("targetOverride", target.clone());
                let args = vec![
                    Value::Bool(false),
                    Value::Str(String::new()),
                    Value::Str(String::new()),
                    Value::Str(String::new()),
                    target.clone(),
                ];
                let own = vm.call_positional(card, "CanPlayFromHand", args)?;
                if !own.writes.contains(&(0, Value::Bool(true))) {
                    return Err("Card rejected the selected target".into());
                }
                if own
                    .writes
                    .iter()
                    .any(|(i, value)| *i == 4 && value != &target)
                {
                    return Err("Target redirection/continuation is not supported yet".into());
                }
                let checks = vm.default_object("cardsCheckFunctions_C")?;
                let selected = vm.call_positional(
                    checks,
                    "CanSelectAsTarget",
                    vec![
                        target,
                        Value::Obj(card),
                        Value::Bool(true),
                        Value::Obj(logic),
                        Value::Bool(false),
                        Value::Str(String::new()),
                        Value::Str(String::new()),
                        Value::Str(String::new()),
                    ],
                )?;
                if !selected.writes.contains(&(4, Value::Bool(true))) {
                    return Err("Target library rejected the selected target".into());
                }
            }
            vm.objects[card].set("targetOverride", Value::Null);
            let before = vm.host.players[(side - 1) as usize].kredits;
            vm.call(gs, "StartActionProcess", vec![])?;
            vm.call(
                cf,
                "PlayCardFromHand",
                vec![
                    ("cardID".into(), Value::Int(card_id)),
                    ("instigatorID".into(), Value::Int(card_id)),
                    (
                        "NewLocationNumber".into(),
                        Value::Int(if kind == 2 { 0 } else { at }),
                    ),
                    ("targetCardID".into(), Value::Int(target_id)),
                    (
                        "NewNonVisualLocationNumber".into(),
                        Value::Int(if kind == 2 { 0 } else { at }),
                    ),
                    ("receiveFromLocal".into(), Value::Bool(true)),
                ],
            )?;
            let wait = vm.call(gs, "GetExecuteWaitPlayFromHand", vec![])?;
            if wait.outs.values().any(|v| v == &Value::Bool(true)) {
                return Err("Play requires an unsupported choice continuation".into());
            }
            vm.call(cf, "RefreshLocationStatus", vec![])?;
            vm.call(gs, "StopActionProcess", vec![])?;
            let location = match vm.objects[card].get("Location") {
                Some(Value::Int(v)) => *v,
                _ => return Err("Invalid settled location".into()),
            };
            Ok(PlayReceipt {
                card_id,
                side,
                kredits_before: before,
                kredits_after: vm.host.players[(side - 1) as usize].kredits,
                location,
            })
        })
    }
    /// Caller loads BP_CardFunctions, BP_GameState_Battle and the required card
    /// classes from the local export. Missing exports remain execution errors.
    /// Player actions additionally need BP_Logic and its utility/target libraries.
    pub fn new(mut program: Program, host: GameHost) -> Res<Self> {
        program.load_card_hooks();
        register_game_structs(&mut program);
        if !program.has_class("BP_CardFunctions_C") || !program.has_class("BP_GameState_Battle_C") {
            return Err(
                "BattleVm requires BP_CardFunctions and BP_GameState_Battle exports".into(),
            );
        }
        let mut vm = Vm::new(program, host);
        let card_functions = vm.spawn("BP_CardFunctions_C");
        let game_state = vm.spawn("BP_GameState_Battle_C");
        let notifier = vm.spawn("U_CardFunctionsNotifier_C");
        vm.objects[card_functions].set("GameStateRef", Value::Obj(game_state));
        vm.objects[card_functions].set("CardFunctionsNotifier", Value::Obj(notifier));
        vm.host
            .scene_actors
            .insert("BP_CardFunctions_C".into(), vec![card_functions]);
        vm.host
            .scene_actors
            .insert("BP_GameState_Battle_C".into(), vec![game_state]);
        let logic = if vm.program.has_class("BP_Logic_C") {
            let o = vm.spawn("BP_Logic_C");
            vm.objects[o].set("cardFunction", Value::Obj(card_functions));
            vm.objects[o].set("GameStateRef", Value::Obj(game_state));
            vm.host.scene_actors.insert("BP_Logic_C".into(), vec![o]);
            Some(o)
        } else {
            None
        };
        vm.call(game_state, "IsActionProcess", vec![])?;
        Ok(Self {
            vm,
            card_functions,
            game_state,
            logic,
        })
    }

    /// Import an existing scene card, without creation or enter-play hooks.
    /// Gameplay generation uses the original wrappers through `execute` instead.
    pub fn add_card(&mut self, class: &str, id: i64, side: i64, location: i64) -> Res<usize> {
        if id <= 0 || !(1..=2).contains(&side) || !(0..=9).contains(&location) {
            return Err("Invalid scene card ID, side or location".into());
        }
        if self
            .vm
            .objects
            .iter()
            .any(|o| o.get("cardID") == Some(&Value::Int(id)))
        {
            return Err(format!("Duplicate scene card ID {id}"));
        }
        if !self.vm.program.has_class(class) {
            return Err(format!("Unknown scene card class {class}"));
        }
        let (cf, gs) = (self.card_functions, self.game_state);
        self.vm.transaction(|vm| {
            let o = vm.spawn(class);
            init_card(&mut vm.objects[o], side, id, location);
            vm.objects[o].set("cardFunction", Value::Obj(cf));
            vm.call(
                gs,
                "AddCardToAllCardsInBattle",
                vec![("cardToAdd".into(), Value::Obj(o))],
            )?;
            let triggers = vm.program.card_triggers(class);
            vm.objects[o].set("usedTriggers", Value::Array(triggers.clone()));
            for trigger in triggers {
                vm.call(
                    gs,
                    "UpdateCardFunctionTriggerMap",
                    vec![
                        ("cardFunctionTrigger".into(), trigger),
                        ("card_ID_To_Add".into(), Value::Int(id)),
                    ],
                )?;
            }
            if vm.objects[o].get("Type") == Some(&Value::Int(1))
                && matches!(location, loc::HQ_LEFT | loc::HQ_RIGHT)
            {
                vm.call(
                    gs,
                    "SetLocationCardBySide",
                    vec![
                        ("SideToSet".into(), Value::Int(side)),
                        ("inLocationCard".into(), Value::Obj(o)),
                    ],
                )?;
            }
            Ok(o)
        })
    }

    /// Execute a recovered function inside the original action-process scope.
    /// This does not validate play costs or simulate a complete player action.
    pub fn execute(&mut self, function: &str, args: Vec<(String, Value)>) -> Res<CallResult> {
        self.execute_on(self.card_functions, function, args)
    }

    /// Invoke an implemented card hook in the imported scene. This is a hook
    /// boundary for differential testing, not the complete CardPlayedFromHand
    /// orchestration (which also handles counters, costs and other hooks).
    pub fn card_hook(
        &mut self,
        card_id: i64,
        hook: &str,
        args: Vec<(String, Value)>,
    ) -> Res<CallResult> {
        let o = self
            .vm
            .objects
            .iter()
            .position(|o| o.get("cardID") == Some(&Value::Int(card_id)))
            .ok_or_else(|| format!("Unknown scene card ID {card_id}"))?;
        self.execute_on(o, hook, args)
    }

    fn execute_on(
        &mut self,
        receiver: usize,
        function: &str,
        args: Vec<(String, Value)>,
    ) -> Res<CallResult> {
        let gs = self.game_state;
        self.vm.transaction(|vm| {
            let was = vm.call(gs, "IsActionProcess", vec![])?;
            let active = was.outs.get("actionprocess") == Some(&Value::Bool(true));
            if !active {
                vm.call(gs, "StartActionProcess", vec![])?;
            }
            let result = vm.call(receiver, function, args)?;
            if !active {
                vm.call(gs, "StopActionProcess", vec![])?;
            }
            Ok(result)
        })
    }
}
