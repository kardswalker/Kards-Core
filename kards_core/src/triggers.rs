//! Trigger dispatch: fire an event and let every subscribed card's blueprint handler run.
//!
//! The Python host registers each card's declared `usedTriggers` (see `register_card_triggers`) and, when an event
//! happens, dispatches on the card object: the card's own asset module first, then `BP_BaseCard`, then
//! `BP_CardFunctions` (`EngineHost.dispatch` step 2c). This module reproduces that lookup order so the *original*
//! blueprint handler runs, not a re-implementation of it.

use crate::carddb::CardType;
use crate::state::{CardState, Loc};
use crate::value::Value;
use crate::vm::Vm;

/// Event spellings the card definitions and the card blueprints disagree on (`kismet/sim/fn_index.py` ALIASES).
///
/// `usedTriggers` says `OnStartofTurn` / `OnOtherUnitUnpinned`; the blueprint functions are called
/// `OnStartOfTurn` / `OnOtherUnitUnPinned` (that is also the name Python's `EngineHost.dispatch` resolves). The
/// registry and every lookup go through this map so one spelling is enough.
pub fn canonical_event(event: &str) -> &str {
    match event {
        "OnStartofTurn" => "OnStartOfTurn",
        "OnOtherUnitUnpinned" => "OnOtherUnitUnPinned",
        other => other,
    }
}

/// The blueprint entry that handles `event` for a card definition, following the host's dispatch order.
pub fn handler_for(vm: &Vm, def_id: &str, event: &str) -> Option<String> {
    let event = canonical_event(event);
    let candidates = [
        format!("{}.{}", def_id, event),
        format!("BP_BaseCard.{}", event),
        format!("BP_CardFunctions.{}", event),
    ];
    candidates
        .into_iter()
        .find(|name| vm.program.func_by_name(name).is_some())
}

/// One **successfully invoked** blueprint trigger handler, as recorded for `--trace-json` (TRACE_SPEC.md §2).
///
/// Only the paths that actually found and ran a handler are recorded; a subscribed card whose definition has no
/// handler for the event is not. The Rust dispatch has no HQ listeners yet, so `hq` is always `false` here (Python's
/// `CardDispatch.fire_hq` entries are `hq: true` and are only counted, not compared).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerFired {
    /// The registered event name, spelled as the card definitions declare it (`OnStartofTurn`, ...).
    pub event: String,
    /// The card the handler belongs to.
    pub card: i32,
    /// The event source passed to the handler (`source` argument); the card itself for self-events.
    pub source: i32,
    /// The qualified blueprint entry that was called (`<module>.<function>`).
    pub handler: String,
    /// True for an HQ listener. Rust does not dispatch HQ listeners yet, so this is always false.
    pub hq: bool,
    /// Which dispatch layer invoked the handler (TRACE_SPEC.md §2): this module reproduces the host's card-module
    /// dispatch (`BP_BaseCard`/`BP_CardFunctions` fallback included), so every record here is `"dispatch"`.
    pub via: &'static str,
}

/// Record one successful invocation when tracing is enabled. This is side-effect-free for the VM itself: the
/// `triggers_fired` statistics are still derived from the return values of the fire functions, never from this log.
#[allow(dead_code)]
fn record(vm: &mut Vm, event: &str, card: i32, source: i32, handler: &str) {
    if vm.trace_enabled {
        vm.trigger_trace.push(TriggerFired {
            event: event.to_string(),
            card,
            source,
            handler: handler.to_string(),
            hq: false,
            via: "dispatch",
        });
    }
}

/// Fire `event` for one specific card (its own handler, e.g. `OnPlayedFromHand`).
pub fn fire_for_card(vm: &mut Vm, card_id: i32, event: &str) -> bool {
    let event = canonical_event(event);
    let Some(card) = vm.state.card(card_id).cloned() else { return false };
    let Some(entry) = handler_for(vm, &card.def_id, event) else { return false };
    let receiver = vm.arena.mirror_card(&card);
    vm.arena.sync_card(&card);
    let args = vec![Value::Obj(receiver), Value::Int(card_id)];
    if vm.call_blueprint(&entry, args).is_some() {
        true
    } else {
        false
    }
}

/// Fire `event` for every subscribed card, passing `source` as the second argument (the "other card" events).
/// Without a source the subscriber's own id is passed, which is what the self-events expect.
///
/// The broadcast events (`OnOtherCard*`) never reach the card that caused them: its own event is the non-"Other"
/// one (`OnPlayedFromHand`), and Python's blueprint dispatch loop skips the source card as well. Firing the source
/// itself would double its effect.
pub fn fire_with_source(vm: &mut Vm, event: &str, source: Option<i32>) -> usize {
    let event = canonical_event(event);
    let subscribers: Vec<i32> = vm.state.subscribers(event).to_vec();
    let mut invoked = 0;
    if std::env::var("KARDS_FIRE_TRACE").is_ok() {
        eprintln!("[fire] event={} subscribers={}", event, subscribers.len());
    }
    let step = std::env::var("KARDS_FIRE_STEP").is_ok();
    let skip_source = source.is_some() && event.starts_with("OnOther");
    for (idx, card_id) in subscribers.iter().copied().enumerate() {
        if skip_source && source == Some(card_id) {
            if step { eprintln!("[step] {}/{} card={} is the source, skipped", idx, subscribers.len(), card_id); }
            continue;
        }
        if step { eprintln!("[step] {}/{} card={} begin", idx, subscribers.len(), card_id); }
        let Some(card) = vm.state.card(card_id).cloned() else { continue };
        // Match Python's Engine.fire_trigger/trigger_order: ordinary listeners are on the board; activated
        // countermeasures can listen from hand, selected start-turn effects can listen from deck, and a small
        // explicit set of effects remains active from discard. Registering a blueprint handler is not enough to
        // make it active in every zone. In particular, a destroyed 11th Signal Battalion must not keep granting HQ
        // defense when a later friendly unit is destroyed.
        let active_in_zone = match card.loc {
            Loc::Board | Loc::Frontline => true,
            Loc::Hand => card.kind == CardType::Gotcha && card.gotcha_activated > 0,
            Loc::Deck => event == "OnStartOfTurn",
            Loc::Discard => matches!(event,
                "OnStartOfTurn"
                    | "OnEndOfTurn"
                    | "OnOtherCardDrawnFromDeck"
                    | "OnOtherCardSpawnedInHand"
                    | "OnOtherCardReset"
                    | "OnOtherCardPlayedFromHand"),
            Loc::None_ | Loc::Removed => false,
        };
        if !active_in_zone {
            if step { eprintln!("[step] {}/{} card={} inactive in {:?} for {}", idx, subscribers.len(), card_id, card.loc, event); }
            continue;
        }
        let Some(entry) = handler_for(vm, &card.def_id, event) else {
            if step { eprintln!("[step] {}/{} card={} no handler", idx, subscribers.len(), card_id); }
            continue
        };
        if std::env::var("KARDS_FIRE_TRACE").is_ok() {
            eprintln!("[fire]   card={} def={} entry={}", card_id, card.def_id, entry);
        }
        let receiver = vm.arena.mirror_card(&card);
        vm.arena.sync_card(&card);
        let source_id = source.unwrap_or(card_id);
        if step { eprintln!("[step] {}/{} card={} calling {}", idx, subscribers.len(), card_id, entry); }
        let result = vm.call_blueprint(&entry, vec![Value::Obj(receiver), Value::Int(source_id)]);
        if step { eprintln!("[step] {}/{} card={} returned", idx, subscribers.len(), card_id); }
        if result.is_some() {
            invoked += 1;
        }
    }
    invoked
}

/// Fire `event`: every registered card runs its handler. Returns how many handlers were actually invoked.
pub fn fire(vm: &mut Vm, event: &str) -> usize {
    fire_with_source(vm, event, None)
}

/// Dispatch everything queued while a rule ran. Returns how many handlers were invoked. Capped so a trigger that
/// queues more work cannot spin forever.
pub fn drain(vm: &mut Vm) -> usize {
    // Cap both the number of queued events and the handlers they invoke: a trigger cascade that keeps re-queueing
    // must stop, otherwise one action can run for minutes.
    const LIMIT: usize = 256;
    const HANDLER_LIMIT: usize = 512;
    let mut invoked = 0;
    let mut rounds = 0;
    while let Some(item) = vm.state.pending.first().cloned() {
        vm.state.pending.remove(0);
        rounds += 1;
        if rounds > LIMIT || invoked >= HANDLER_LIMIT {
            break;
        }
        if std::env::var("KARDS_TRIGGER_TRACE").is_ok() && rounds <= 40 {
            let subs = vm.state.subscribers(&item.event).len();
            eprintln!("[drain {}/{}] {} source={} self_only={} subs={}", rounds, LIMIT, item.event, item.source, item.self_only, subs);
        }
        if item.self_only {
            if fire_for_card(vm, item.source, &item.event) {
                invoked += 1;
            }
        } else {
            invoked += fire_with_source(vm, &item.event, Some(item.source));
        }
    }
    invoked
}

/// Register every card already in the state whose definition declares triggers. `used_triggers` is looked up by the
/// caller (from the card table) because the Rust `CardState` deliberately does not keep the whole CDO.
pub fn register_cards(vm: &mut Vm, used_triggers: &dyn Fn(&CardState) -> Vec<String>) {
    let cards: Vec<CardState> = vm.state.cards.clone();
    for card in cards {
        let events = used_triggers(&card);
        if !events.is_empty() {
            vm.state.register_triggers(card.id, &events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{Func, Op, Program};
    use crate::prims::Prims;
    use crate::state::{CardState, Side};

    fn vm_with_handler() -> Vm {
        // one blueprint handler: card_unit_x.OnDestroyed -> 7
        let body = vec![
            Op::LoadConst { dst: 0, value: Value::Int(7) },
            Op::Return { src: Some(0) },
        ];
        let mut program = Program::new(vec![Func::new(2, 1, body)], 0);
        program.names = vec!["card_unit_x.OnDestroyed".to_string()];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(Prims));
        vm.arena.card_id_field = vm.program.string_id("cardID");
        vm.arena.defense_field = vm.program.string_id("defense");
        vm
    }

    #[test]
    fn fires_the_subscribed_cards_blueprint_handler() {
        let mut vm = vm_with_handler();
        vm.state.add_card(CardState::new(21, "card_unit_x", "x", Side::Left, crate::carddb::CardType::Infantry));
        vm.state.place(21, crate::state::Loc::Board);
        vm.state.register_triggers(21, &["OnDestroyed".to_string()]);

        assert_eq!(vm.state.subscribers("OnDestroyed"), &[21]);
        assert_eq!(fire(&mut vm, "OnDestroyed"), 1, "the handler ran");

        // a card that does not declare the trigger is not subscribed
        assert!(vm.state.subscribers("OnStartOfTurn").is_empty());
        assert_eq!(fire(&mut vm, "OnStartOfTurn"), 0);
    }

    #[test]
    fn a_subscribed_card_without_a_handler_module_is_skipped() {
        let mut vm = vm_with_handler();
        vm.state.add_card(CardState::new(22, "card_unit_unknown", "u", Side::Right, crate::carddb::CardType::Order));
        vm.state.register_triggers(22, &["OnDestroyed".to_string()]);
        // card 22 has no `OnDestroyed` anywhere, so nothing is invoked even though it is subscribed
        assert_eq!(fire(&mut vm, "OnDestroyed"), 0);
    }

    #[test]
    fn alias_spellings_reach_the_blueprint_handler() {
        // the CDO spells the trigger `OnStartofTurn`, the blueprint function `OnStartOfTurn`
        let body = vec![Op::LoadConst { dst: 0, value: Value::Int(7) }, Op::Return { src: Some(0) }];
        let mut program = Program::new(vec![Func::new(2, 1, body)], 0);
        program.names = vec!["card_unit_x.OnStartOfTurn".to_string()];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(Prims));
        vm.state.add_card(CardState::new(31, "card_unit_x", "x", Side::Left, crate::carddb::CardType::Infantry));
        vm.state.register_triggers(31, &["OnStartofTurn".to_string()]);

        assert_eq!(vm.state.subscribers("OnStartOfTurn"), &[31], "registration is canonicalised");
        assert_eq!(fire(&mut vm, "OnStartOfTurn"), 1, "the handler runs under the blueprint spelling");
        assert_eq!(fire(&mut vm, "OnStartofTurn"), 1, "and under the CDO spelling");
    }

    #[test]
    fn a_broadcast_event_skips_the_source_card() {
        // two units subscribe to the broadcast; the card that caused it must not receive its own "other card" event
        let body = |v: i32| vec![Op::LoadConst { dst: 0, value: Value::Int(v) }, Op::Return { src: Some(0) }];
        let mut program = Program::new(vec![Func::new(2, 1, body(1)), Func::new(2, 1, body(2))], 0);
        program.names = vec![
            "card_unit_x.OnOtherCardPlayedFromHand".to_string(),
            "card_unit_y.OnOtherCardPlayedFromHand".to_string(),
        ];
        let mut vm = Vm::new(std::sync::Arc::new(program), Box::new(Prims));
        for (id, def) in [(21, "card_unit_x"), (22, "card_unit_y")] {
            vm.state.add_card(CardState::new(id, def, def, Side::Left, crate::carddb::CardType::Infantry));
            vm.state.place(id, crate::state::Loc::Board);
            vm.state.register_triggers(id, &["OnOtherCardPlayedFromHand".to_string()]);
        }

        assert_eq!(fire_with_source(&mut vm, "OnOtherCardPlayedFromHand", Some(21)), 1, "only the other card runs");
        assert_eq!(fire_with_source(&mut vm, "OnOtherCardPlayedFromHand", Some(23)), 2, "an unknown source excludes nobody");
        assert_eq!(vm.trigger_trace.len(), 0, "tracing is off by default");
    }
}
