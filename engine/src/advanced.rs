use crate::{model::*, Core};

pub fn row_key(c: &Card) -> (Zone, Side) {
    (
        c.zone,
        if matches!(c.zone, Zone::Front | Zone::Discard) {
            Side::Left
        } else {
            c.side
        },
    )
}
pub fn position(s: &State, id: i32) -> i32 {
    s.battle
        .as_ref()
        .and_then(|b| b.positions.get(&id).copied())
        .unwrap_or(id)
}

pub(crate) fn hand_edges(state: &State, card: &Card) -> i32 {
    let card_position = position(state, card.id);
    let mut left = true;
    let mut right = true;
    for other in &state.cards {
        if other.id != card.id && other.side == card.side && other.zone == Zone::Hand {
            let other_position = position(state, other.id);
            left &= card_position <= other_position;
            right &= card_position >= other_position;
        }
    }
    i32::from(left) | (i32::from(right) << 1)
}

pub(crate) fn started_in_deck(state: &State, card: &Card) -> bool {
    if let Some(decks) = state.battle.as_ref().and_then(|battle| battle.history.starting_decks.as_ref()) {
        return decks[card.side.index()].contains(&card.id);
    }
    // Older snapshots have no starting-deck list. Native generated IDs begin at 1001.
    card.id < 1000 && card.script.as_ref().and_then(|script| script.original_owner).unwrap_or(card.side) == card.side
}

pub(crate) fn has_damage_floor(core: &Core, card: &Card) -> bool {
    !card.suppressed() && card.script.as_ref().is_none_or(|script| script.veteran_definition.is_none())
        && core.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.rookie_damage_floor)
}

pub(crate) fn cap_damage_at_floor(core: &Core, card: &Card, damage: i32) -> i32 {
    if has_damage_floor(core, card) { damage.min((card.defense - 1).max(0)) } else { damage }
}
pub fn initialize(s: &mut State) {
    let mut positions = std::collections::BTreeMap::new();
    for c in &s.cards {
        let number = match c.zone {
            Zone::Deck => {
                s.players[c.side.index()]
                    .deck
                    .iter()
                    .position(|id| *id == c.id)
                    .unwrap_or(0) as i32
                    + if c.side == Side::Left { 4 } else { 5 }
            }
            _ => s
                .cards
                .iter()
                .filter(|other| row_key(other) == row_key(c))
                .take_while(|other| other.id != c.id)
                .count() as i32,
        };
        positions.insert(c.id, number);
    }
    s.battle = Some(Battle {
        positions,
        spawn_turn: s.turn,
        ..Battle::default()
    });
}
pub fn can_retreat(core: &Core, card: &Card) -> bool {
    card.board() && card.defense > 0 && core.defs[&card.definition].kind != Kind::Hq
        && !core.defs[&card.definition].combat.as_ref().is_some_and(|combat| combat.cannot_retreat)
        && !card.script.as_ref().is_some_and(|script|
            script.abilities.iter().any(|ability| ability.key == "cantRetreat"))
}

pub fn place(s: &mut State, id: i32, zone: Zone, at: Option<i32>) -> Result<()> {
    let index = s
        .cards
        .iter()
        .position(|c| c.id == id)
        .ok_or("Unknown placed card")?;
    let old = row_key(&s.cards[index]);
    s.cards[index].zone = zone;
    let new = row_key(&s.cards[index]);
    if s.battle.is_none() {
        return Ok(());
    }
    if old == new && at.is_none() {
        return Ok(());
    }
    let mut ids = s
        .cards
        .iter()
        .filter(|c| c.id != id && row_key(c) == new)
        .map(|c| c.id)
        .collect::<Vec<_>>();
    ids.sort_by_key(|id| position(s, *id));
    let target = at.unwrap_or(ids.len() as i32);
    if target < 0 || target as usize > ids.len() {
        return Err("Invalid insertion position".into());
    }
    if matches!(zone, Zone::Support | Zone::Front) {
        ids.insert(target as usize, id);
        for (i, id) in ids.into_iter().enumerate() {
            s.battle.as_mut().unwrap().positions.insert(id, i as i32);
        }
    } else {
        let tail = ids.iter().map(|id| position(s, *id)).max().unwrap_or(-1) + 1;
        s.battle.as_mut().unwrap().positions.insert(id, tail);
    }
    if matches!(old.0, Zone::Support | Zone::Front) {
        let mut ids = s
            .cards
            .iter()
            .filter(|c| row_key(c) == old)
            .map(|c| c.id)
            .collect::<Vec<_>>();
        ids.sort_by_key(|id| position(s, *id));
        for (i, id) in ids.into_iter().enumerate() {
            s.battle.as_mut().unwrap().positions.insert(id, i as i32);
        }
    }
    Ok(())
}
pub fn adjacent(s: &State, id: i32) -> Result<Vec<i32>> {
    let c = s
        .cards
        .iter()
        .find(|c| c.id == id)
        .ok_or("Unknown adjacent anchor")?;
    if !c.board() {
        return Ok(vec![]);
    }
    let mut row = s
        .cards
        .iter()
        .filter(|other| row_key(other) == row_key(c))
        .map(|c| c.id)
        .collect::<Vec<_>>();
    row.sort_by_key(|id| position(s, *id));
    let at = position(s, id);
    Ok(row
        .into_iter()
        .filter(|other| position(s, *other).abs_diff(at) == 1)
        .collect())
}
/// Guard from the definition, from a support-line clause, or granted by an effect.
pub fn has_guard(core: &Core, c: &Card) -> bool {
    if unrevealed_covert(core, c) { return false; }
    let script = c.script.as_ref();
    let printed = core.defs[&c.definition].combat.as_ref();
    script.is_some_and(|m| m.granted_guard || m.aura_guard)
        || (!c.suppressed() && !script.is_some_and(|m| m.guard_removed)
            && (script.and_then(|m| m.veteran_guard).unwrap_or_else(|| printed.is_some_and(|m| m.guard))
                || printed.is_some_and(|m| (m.guard_without_mobilize && !mobilized(core, c))
                    || (m.support_guard && c.zone == Zone::Support))))
}

pub(crate) fn unrevealed_covert(core: &Core, card: &Card) -> bool {
    !card.suppressed()
        && core.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.covert)
        && !card.script.as_ref().is_some_and(|script| script.covert_revealed)
}

pub(crate) fn hand_intel_bonus(core: &Core, state: &State, card: &Card) -> i32 {
    state.cards.iter().filter(|source| source.id != card.id && source.side == card.side
        && source.board() && source.defense > 0 && !source.suppressed() && !unrevealed_covert(core, source)
        && core.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.grants_friendly_intel))
        .count() as i32
}

pub(crate) fn intel(core: &Core, state: &State, card: &Card) -> i32 {
    let printed = core.defs[&card.definition].combat.as_ref().map_or(0, |rules| rules.cipher);
    let bonus = if card.zone == Zone::Hand {
        hand_intel_bonus(core, state, card)
    } else {
        card.script.as_ref().map_or(0, |script| script.played_intel_bonus)
    };
    printed.saturating_add(bonus)
}
fn keyword_definition<'a>(core: &'a Core, card: &Card) -> &'a Definition {
    card.script.as_ref().and_then(|script| script.veteran_definition.as_ref())
        .and_then(|id| core.defs.get(id)).unwrap_or(&core.defs[&card.definition])
}

pub fn mobilized(core: &Core, card: &Card) -> bool {
    !card.suppressed() && card.script.as_ref().and_then(|s| s.mobilize)
        .unwrap_or_else(|| keyword_definition(core, card).combat.as_ref().is_some_and(|c| c.mobilize))
}

pub fn is_tank(core: &Core, card: &Card) -> bool {
    core.defs[&card.definition].kind == Kind::Tank
        || (!card.suppressed() && core.defs[&card.definition].combat.as_ref().is_some_and(|m| m.also_tank))
}
pub fn guarded(core: &Core, s: &State, c: &Card) -> bool {
    if !c.board() || has_guard(core, c) {
        return false;
    }
    adjacent(s, c.id).unwrap_or_default().into_iter().any(|id| {
        s.cards
            .iter()
            .any(|g| g.id == id && g.side == c.side && g.defense > 0 && has_guard(core, g))
    })
}
pub fn has_fury(core:&Core,c:&Card)->bool {
    c.script.as_ref().is_some_and(|m|m.temp_fury || !m.fury_givers.is_empty())
        || (!c.suppressed() && (keyword_definition(core, c).combat.as_ref().is_some_and(|m| m.fury)
            || core.defs[&c.definition].combat.as_ref()
                .is_some_and(|m| m.undamaged_fury && c.defense >= max_defense(core, c))))
}
pub fn has_blitz(core:&Core,c:&Card)->bool {
    c.script.as_ref().is_some_and(|m|m.temp_blitz || m.granted_blitz || m.aura_blitz || !m.blitz_givers.is_empty())
        || (!c.suppressed() && keyword_definition(core, c).blitz)
}
pub fn has_ambush(core:&Core,c:&Card)->bool {
    c.script.as_ref().is_some_and(|m|m.pincer_ambush || !m.ambush_givers.is_empty())
        || (!c.suppressed() && !c.script.as_ref().is_some_and(|m| m.ambush_removed)
            && (keyword_definition(core, c).combat.as_ref().is_some_and(|m| m.ambush)
                || (c.zone == Zone::Support && core.defs[&c.definition].combat.as_ref()
                    .is_some_and(|m| m.support_ambush))))
}
pub fn operations(core:&Core,c:&Card)->i32 { if has_fury(core,c) {2} else {1} }

pub(crate) fn update_blitz_readiness(core: &Core, card: &mut Card, fresh: bool, had_blitz: bool) {
    if !fresh || card.script.as_ref().is_some_and(|script| script.attacks_made != 0) {
        return;
    }
    let has_blitz = has_blitz(core, card);
    if had_blitz == has_blitz {
        return;
    }
    if has_blitz && card.moves == 0 && card.attacks == 0 {
        card.moves = 1;
        card.attacks = operations(core, card);
    } else if !has_blitz && card.moves > 0 {
        card.moves = 0;
        card.attacks = 0;
    }
}

pub fn max_defense(core:&Core,c:&Card)->i32 {
    c.script.as_ref().and_then(|m|m.max_defense).unwrap_or_else(||base_defense(core,c)+c.script.as_ref().map_or(0,|m|m.defense_buff))
}
/// Tanks (and units with CanMoveAndAttackInTheSameTurn) keep their other action after acting.
pub fn mobile(core: &Core, c: &Card) -> bool {
    is_tank(core, c)
        || (!c.suppressed() && core.defs[&c.definition].combat.as_ref().is_some_and(|m| m.move_and_attack))
        || c.script.as_ref().is_some_and(|s| s.move_and_attack || s.aura_mobile)
}
pub fn immune(core: &Core, state: &State, c: &Card) -> bool {
    if core.defs[&c.definition].kind == Kind::Hq && state.cards.iter().any(|unit|
        unit.side == c.side && unit.board() && unit.defense > 0 && !unit.suppressed()
            && unit.script.as_ref().is_some_and(|script|
                script.abilities.iter().any(|ability| ability.key == "hel_headquarters_immunity")))
    {
        return true;
    }
    c.script.as_ref().is_some_and(|s| s.temp_immune)
        || (!c.suppressed()
            && core.defs[&c.definition]
                .combat
                .as_ref()
                .is_some_and(|m| m.immune))
}
/// End of turn: undo every until-end-of-turn grant.
pub fn clear_temporary(s: &mut State) {
    for c in &mut s.cards {
        let Some(m) = c.script.as_mut() else { continue };
        if m.temp_attack != 0 {
            c.attack = (c.attack - m.temp_attack).max(0);
            m.temp_attack = 0;
        }
        m.operation_buff -= m.temp_operation;
        m.temp_operation = 0;
        m.kredit_buff -= m.temp_kredit;
        m.temp_kredit = 0;
        m.temp_fury = false;
        m.temp_blitz = false;
        m.temp_immune = false;
        m.temp_excess_damage = false;
        m.move_and_attack = false;
    }
}
/// Extra damage dealt by an order of `side` (sum of its on-board order_damage cards).
pub fn order_bonus(core: &Core, s: &State, side: Side) -> i32 {
    s.cards
        .iter()
        .filter(|c| c.side == side && c.board() && c.defense > 0 && !c.suppressed())
        .map(|c| {
            core.defs[&c.definition]
                .combat
                .as_ref()
                .map_or(0, |m| m.order_damage)
        })
        .sum()
}
/// A card with hq_gain_damages is active: headquarters defense gains turn into damage.
pub fn hq_gain_reversed(core: &Core, s: &State) -> bool {
    s.cards.iter().any(|c| {
        c.board()
            && c.defense > 0
            && !c.suppressed()
            && core.defs[&c.definition]
                .combat
                .as_ref()
                .is_some_and(|m| m.hq_gain_damages)
    })
}
/// Kredits needed to play `c` from hand (HOME DEFENSE costs less while the HQ is low).
pub fn is_exile(core: &Core, card: &Card) -> bool {
    core.defs[&card.definition].tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| tag == "exile"))
}

pub fn has_lethal(core: &Core, card: &Card) -> bool {
    !card.suppressed() && (core.defs[&card.definition].combat.as_ref().is_some_and(|combat| combat.lethal)
        || card.script.as_ref().is_some_and(|script| script.pincer_lethal
            || script.abilities.iter().any(|ability| ability.key == "lethal")))
}

pub fn combat_keyword_count(core: &Core, card: &Card) -> usize {
    [has_fury(core, card), has_guard(core, card), has_ambush(core, card),
        has_blitz(core, card), shock(core, card), armor(core, card) > 0, smoke(core, card)]
        .into_iter().filter(|enabled| *enabled).count()
}

pub(crate) fn has_bond(core: &Core, card: &Card) -> bool {
    card.script.as_ref().and_then(|script| script.bond_override).unwrap_or_else(|| {
        core.defs[&card.definition].tags.as_ref().is_some_and(|tags| tags.iter().any(|tag|
            tag == "ability.bond" || tag.starts_with("ability.bond.")))
            && !card.script.as_ref().is_some_and(|script| script.abilities.iter()
                .any(|ability| ability.key == "bond_removed"))
    })
}

pub fn frontline_capacity(core: &Core, state: &State) -> usize {
    state.cards.iter().filter(|card| card.board() && card.defense > 0 && !card.suppressed())
        .filter_map(|card| core.defs[&card.definition].combat.as_ref())
        .filter_map(|rules| usize::try_from(rules.frontline_limit).ok().filter(|limit| *limit > 0))
        .min().unwrap_or(5).min(5)
}

pub fn restrictions_active(card: &Card, combat: &crate::model::Combat) -> bool {
    !card.suppressed() && !(combat.restrictions_end_when_veteran
        && card.script.as_ref().is_some_and(|script| script.veteran_definition.is_some()))
}

pub fn can_advance(core: &Core, state: &State, card: &Card) -> bool {
    card.zone == Zone::Support && !matches!(core.defs[&card.definition].kind, Kind::Hq | Kind::Order)
        && !core.defs[&card.definition].combat.as_ref().is_some_and(|combat|
            combat.cannot_move && restrictions_active(card, combat))
        && !card.script.as_ref().is_some_and(|script| script.abilities.iter().any(|a| a.key == "cantMove"))
        && state.cards.iter().filter(|unit| unit.zone == Zone::Front).count() < frontline_capacity(core, state)
        && !state.cards.iter().any(|unit| unit.zone == Zone::Front && unit.side != card.side)
}

pub fn enemy_damage_reduction(core: &Core, state: &State, side: Side) -> i32 {
    state.cards.iter().filter(|unit| unit.side != side && unit.board() && unit.defense > 0 && !unit.suppressed())
        .filter_map(|unit| core.defs[&unit.definition].combat.as_ref())
        .map(|combat| combat.enemy_damage_reduction).sum()
}

pub fn armor(core: &Core, card: &Card) -> i32 {
    let printed = if card.suppressed() { 0 } else {
        core.defs[&card.definition].combat.as_ref().map_or(0, |combat| combat.armor)
    };
    card.script.as_ref().map_or(printed, |script| script.armor_base.unwrap_or(printed) + script.pincer_armor)
}

pub fn play_cost(core: &Core, s: &State, c: &Card) -> i32 {
    let sourced=c.script.as_ref().map_or(0,|m|m.kredit_givers.values().map(|v|i64::from(*v)).sum::<i64>());
    let d = &core.defs[&c.definition];
    let mut discount = 0;
    let active_provider = |source: &&Card| source.side == c.side && source.board()
        && source.defense > 0 && !source.suppressed() && !unrevealed_covert(core, source);
    if c.zone == Zone::Hand && !matches!(d.kind, Kind::Order | Kind::Hq) && !started_in_deck(s, c) {
        discount += 2 * s.cards.iter().filter(active_provider).filter(|source| core.defs[&source.definition]
            .combat.as_ref().is_some_and(|rules| rules.discounts_generated_units)).count() as i32;
    }
    if matches!(c.zone, Zone::Hand | Zone::Deck) && !matches!(d.kind, Kind::Order | Kind::Hq) {
        discount -= s.cards.iter().filter(|source| source.side != c.side && source.zone == Zone::Discard
            && source.script.as_ref().is_some_and(|script| script.memory.get("campaign_naval_patrol") == Some(&1)))
            .count() as i32;
    }
    if c.zone == Zone::Hand && c.attack >= 5 && !matches!(d.kind, Kind::Order | Kind::Hq)
        && faction(core, c) == Some("Soviet") {
        discount += s.cards.iter().filter(active_provider).filter(|source| core.defs[&source.definition]
            .combat.as_ref().is_some_and(|rules| rules.discounts_strong_soviet_units)).count() as i32;
    }
    if c.zone == Zone::Hand && d.tags.as_ref().is_some_and(|tags| tags.iter()
        .any(|tag| matches!(tag.as_str(), "subtype.sunny" | "subtype.rain" | "subtype.storm"))) {
        discount += s.cards.iter().filter(active_provider).filter(|source| core.defs[&source.definition]
            .combat.as_ref().is_some_and(|rules| rules.discounts_weather)).count() as i32;
    }
    if let Some(rules) = d.combat.as_ref().filter(|_| matches!(c.zone, Zone::Hand | Zone::Deck)) {
        let starter = s.battle.as_ref().and_then(|battle| battle.starting_side)
            .unwrap_or(if s.turn % 2 == 1 { s.active } else { s.active.other() });
        if rules.discount_with_hq_lead > 0 {
            let hq_defense = |side| s.cards.iter().find(|card| card.side == side && card.board()
                && core.defs[&card.definition].kind == Kind::Hq).map_or(0, |card| card.defense);
            if hq_defense(c.side) > hq_defense(c.side.other()) { discount += rules.discount_with_hq_lead; }
        }
        if rules.starter_side_surcharge && c.side == starter { discount -= 1; }
        if rules.discount_by_operation_kredits {
            discount += s.battle.as_ref().map_or(0, |battle| battle.history.operation_kredits(s.turn, c.side));
        }
        if rules.discount_rightmost_hand && c.zone == Zone::Hand && hand_edges(s, c) & 2 != 0 {
            discount += 1;
        }
        if rules.discount_after_rain && s.battle.as_ref().is_some_and(|battle| battle.history.played.iter()
            .any(|play| play.turn == s.turn && play.tags.iter().any(|tag| tag == "subtype.rain"))) {
            discount += 3;
        }
    }
    if c.zone == Zone::Hand && c.script.as_ref().is_some_and(|script| script.salvaged.is_some()) {
        discount += 2 * s.cards.iter().filter(|source| source.side == c.side && source.board()
            && source.defense > 0 && !source.suppressed() && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|rules| rules.discounts_salvaged_units)).count() as i32;
    }
    if c.zone == Zone::Hand && !matches!(d.kind, Kind::Hq | Kind::Order) {
        discount += 2 * s.cards.iter().filter(|source| source.side == c.side
            && source.board() && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|rules| rules.discounts_friendly_units)).count() as i32;
    }
    if c.zone == Zone::Hand && d.tags.as_ref().is_some_and(|tags|
        tags.iter().any(|tag| tag == "subtype.spitfire"))
    {
        discount += 2 * s.cards.iter().filter(|source| source.side == c.side
            && source.board() && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|combat| combat.discounts_friendly_spitfires)).count() as i32;
    }
    if c.zone == Zone::Hand && d.combat.as_ref().is_some_and(|combat| combat.covert) {
        discount += s.cards.iter().filter(|source| source.side == c.side && source.board()
            && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|combat| combat.discounts_friendly_covert)).count() as i32;
    }
    if c.zone == Zone::Hand {
        let is_sherman = d.tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| tag == "subtype.sherman"));
        let is_plan = c.definition == "card_event_plan";
        if is_sherman || is_plan {
            discount += s.cards.iter().filter(|source| source.side == c.side && source.board()
                && source.defense > 0 && !source.suppressed() && core.defs[&source.definition].combat.as_ref()
                    .is_some_and(|rules| (is_sherman && rules.discounts_friendly_shermans)
                        || (is_plan && rules.discounts_friendly_plans))).count() as i32;
        }
    }
    if c.zone == Zone::Hand && faction(core, c) != Some("Britain") {
        discount -= s.cards.iter().filter(|source| source.side == c.side && source.board()
            && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|combat| combat.taxes_friendly_non_british)).count() as i32;
    }
    if c.zone == Zone::Hand && is_exile(core, c) {
        discount += s.cards.iter().filter(|source| source.side == c.side && source.board()
            && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref()
                .is_some_and(|combat| combat.discounts_friendly_exiles)).count() as i32;
    }
    if let Some(rules) = d.combat.as_ref().filter(|_| c.zone == Zone::Hand) {
        if rules.discount_enemy_hand {
            discount += s.cards.iter().filter(|card| card.side != c.side && card.zone == Zone::Hand).count() as i32;
        }
        let friendly_board = || s.cards.iter().filter(|unit| unit.side == c.side && unit.board()
            && unit.defense > 0 && !matches!(core.defs[&unit.definition].kind, Kind::Hq | Kind::Order));
        let units = || friendly_board().filter(|unit| core.can_be_buffed(unit));
        if rules.discount_highest_bomber_attack {
            discount += units().filter(|unit| core.defs[&unit.definition].kind == Kind::Bomber)
                .map(|unit| unit.attack).max().unwrap_or(0);
        }
        if rules.discount_friendly_exiles > 0 {
            discount += rules.discount_friendly_exiles * units().filter(|unit|
                !unit.suppressed() && is_exile(core, unit)).count() as i32;
        }
        if rules.discount_friendly_board {
            // Korsun counts friendly units even while they are covert.
            discount += friendly_board().count() as i32;
        }
        if rules.discount_with_expensive_operations > 0 && units().any(|unit| cost(core, unit) >= 3) {
            discount += rules.discount_with_expensive_operations;
        }
        if rules.discount_friendly_air {
            discount += units().filter(|unit| matches!(core.defs[&unit.definition].kind, Kind::Fighter | Kind::Bomber))
                .count() as i32;
        }
        if let Some(definition) = &rules.discount_friendly_definition {
            discount += units().filter(|unit| &unit.definition == definition).count() as i32;
        }
        if let Some(friendly_faction) = rules.discount_friendly_faction.as_deref() {
            discount += units().filter(|unit| faction(core, unit) == Some(friendly_faction)).count() as i32;
        }
        if rules.discount_enemy_frontline > 0
            && s.cards.iter().any(|unit| unit.zone == Zone::Front && unit.side != c.side) {
            discount += rules.discount_enemy_frontline;
        }
        if rules.discount_when_friendly_unit_lost && s.battle.as_ref().is_some_and(|battle|
            battle.history.destroyed.iter().any(|unit| unit.side == c.side && unit.turn == s.turn
                && !matches!(core.defs[&unit.definition].kind, Kind::Hq | Kind::Order))) {
            discount += base_cost(core, c);
        }
    }
    if let Some(m) = d.combat.as_ref().filter(|m| m.discount_hq_max > 0) {
        let low = s.cards.iter().any(|h| {
            h.side == c.side
                && core.defs[&h.definition].kind == Kind::Hq
                && h.defense <= m.discount_hq_max
        });
        if low {
            return (i64::from(m.discount_cost) + sourced + i64::from(c.script.as_ref().map_or(0, |m|m.kredit_buff))).clamp(0,99) as i32;
        }
    }
    let mut cost = (i64::from(base_cost(core,c)) + sourced - i64::from(discount)
        + i64::from(c.script.as_ref().map_or(0, |m|m.kredit_buff))).clamp(0,99) as i32;
    if c.zone == Zone::Hand {
        if cost > 1 && hand_edges(s, c) & 1 != 0 {
            let providers = s.cards.iter().filter(active_provider).filter(|source| {
                source.script.as_ref().is_some_and(|script| script.veteran_definition.is_some())
                    && core.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.veteran_discounts_leftmost)
            }).count() as i32;
            cost = (cost - 2 * providers).max(1);
        }
        if let Some(fixed) = s.cards.iter().filter(|source| source.side == c.side && source.board()
            && source.defense > 0 && !source.suppressed())
            .filter_map(|source| core.defs[&source.definition].combat.as_ref())
            .map(|combat| combat.sets_friendly_hand_cost).find(|cost| *cost > 0) {
            cost = fixed;
        }
        if s.active == c.side && s.battle.as_ref().is_some_and(|battle|
            !battle.history.played.iter().any(|play| play.turn == s.turn && play.side == c.side))
            && s.cards.iter().any(|source| source.side != c.side && source.board() && source.defense > 0
                && !source.suppressed() && core.defs[&source.definition].combat.as_ref()
                    .is_some_and(|combat| combat.double_first_enemy_play))
        {
            cost = (cost * 2).min(99);
        }
    }
    cost
}

pub fn target_fee(core: &Core, state: &State, side: Side, target: &Card) -> i32 {
    if target.side == side || !target.board() || target.suppressed() { return 0; }
    let printed = core.defs[&target.definition].combat.as_ref().map_or(0, |combat| combat.enemy_target_fee);
    let grim_day = if core.defs[&target.definition].kind != Kind::Hq {
        2 * state.cards.iter().filter(|source| source.side == target.side && source.zone == Zone::Discard
            && source.script.as_ref().is_some_and(|script| script.memory.get("winter_grim_day") == Some(&1))).count() as i32
    } else { 0 };
    let sissi_fee = target.script.as_ref().map_or(0, |script| script.abilities.iter()
        .filter(|ability| ability.key == "blood_iron_sissi_fee").count() as i32);
    printed + grim_day + sissi_fee + state.cards.iter().filter_map(|source| {
        let (_, stat, amount) = source.script.as_ref()?.pincer_stat?;
        (stat == crate::ir::PairStat::TargetFee
            && crate::engine::active_pincer_partner(state, source)
                .is_some_and(|partner| target.id == source.id || target.id == partner)).then_some(amount)
    }).sum::<i32>()
}
pub fn base_cost(core: &Core, c: &Card) -> i32 {
    c.script.as_ref().and_then(|m|m.kredit_base).unwrap_or_else(|| if c.script.as_ref().is_some_and(|m|m.salvaged.is_some()) {core.defs[&c.definition].cost.min(3)} else {core.defs[&c.definition].cost})
}
pub fn faction<'a>(core:&'a Core,c:&'a Card)->Option<&'a str> {
    c.script.as_ref().and_then(|m|m.salvaged.as_ref()).map(|s|s.faction.as_str()).or(core.defs[&c.definition].faction.as_deref())
}
pub fn base_attack(core:&Core,c:&Card)->i32 {
    if c.script.as_ref().is_some_and(|m|m.salvaged.is_some()) {1} else {core.defs[&c.definition].attack}
}
pub fn base_defense(core:&Core,c:&Card)->i32 {
    if c.script.as_ref().is_some_and(|m|m.salvaged.is_some()) {1} else {core.defs[&c.definition].defense}
}
pub fn salvage(core: &Core, state: &State, card: &Card) -> bool {
    !card.suppressed() && (core.defs[&card.definition].combat.as_ref().is_some_and(|rules|
        rules.salvage || (rules.salvage_when_guarded && guarded(core, state, card)))
        || card.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability| ability.key == "salvage")))
}

pub fn alpine(core: &Core, state: &State, card: &Card) -> bool {
    !card.suppressed() && (core.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.alpine)
        || (card.definition == "card_unit_light_infantry" && state.cards.iter().any(|source|
            source.side == card.side && source.board() && source.defense > 0 && !source.suppressed()
                && core.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.gives_light_infantry_alpine))))
}

pub fn guard_blitz_with_three_units(core: &Core, state: &State, card: &Card) -> bool {
    card.board() && !card.suppressed() && core.defs[&card.definition].combat.as_ref()
        .is_some_and(|rules| rules.guard_blitz_with_three_units)
        && state.cards.iter().filter(|unit| unit.side == card.side && unit.board() && unit.defense > 0
            && !matches!(core.defs[&unit.definition].kind, Kind::Hq | Kind::Order)).take(3).count() == 3
}
pub fn cost(core: &Core, c: &Card) -> i32 {
    if c.script.as_ref().is_some_and(|script| script.aura_free_operations) {
        return 0;
    }
    if !c.suppressed() && core.defs[&c.definition].combat.as_ref().is_some_and(|m|m.covert) && !c.script.as_ref().is_some_and(|m|m.covert_revealed) {return 1;}
    (c.script.as_ref().and_then(|s|s.operation_base).unwrap_or(core.defs[&c.definition].operation_cost) + c.script.as_ref().map_or(0, |s| s.operation_buff.saturating_add(s.aura_operation).saturating_add(s.operation_givers.values().copied().fold(0i32,i32::saturating_add))))
        .max(0)
}
pub fn pinned(c: &Card) -> bool {
    c.script.as_ref().is_some_and(|s| s.pinned_turns > 0)
}
pub fn can_be_pinned(core: &Core, state: &State, card: &Card) -> bool {
    let eligible = |c: &Card| c.board() && c.defense > 0 && !c.suppressed();
    if card.suppressed() { return true; }
    if core.defs[&card.definition].combat.as_ref().is_some_and(|m| m.cannot_be_pinned)
        || card.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability| ability.key == "cantBePinned"))
    { return false; }
    !state.cards.iter().filter(|c| eligible(c)).any(|source| {
        let Some(partner) = source.script.as_ref().and_then(|m| m.pin_protection_partner) else { return false; };
        (source.id == card.id && state.cards.iter().any(|c| c.id == partner && eligible(c)))
            || (partner == card.id && eligible(card))
    })
}
pub fn shock(core:&Core,c:&Card)->bool {
    !c.script.as_ref().is_some_and(|m|m.shock_spent)
        && (c.script.as_ref().is_some_and(|m|m.granted_shock) || (!c.suppressed()
            && keyword_definition(core, c).combat.as_ref().is_some_and(|m|m.shock)))
}
pub fn smoke(core: &Core, c: &Card) -> bool {
    c.script.as_ref().is_some_and(|s| !s.smoke_givers.is_empty())
        || (!c.suppressed() && !c.script.as_ref().is_some_and(|s| s.revealed)
        && keyword_definition(core, c)
            .combat
            .as_ref()
            .is_some_and(|m| m.smokescreen))
}
fn c_is_ground(kind: Kind) -> bool {
    matches!(kind, Kind::Infantry | Kind::Tank | Kind::Artillery)
}
pub fn cannot_attack_hq(core:&Core,c:&Card)->bool {
    let rules=c.script.as_ref().map(|m|&m.hq_attack_rules);
    if rules.is_some_and(|r|r.values().any(|v|*v)) {return true;}
    if rules.is_some_and(|r|r.values().any(|v|!*v))
        || c.script.as_ref().is_some_and(|script| script.aura_allows_hq_attack) {return false;}
    !c.suppressed() && core.defs[&c.definition].combat.as_ref().is_some_and(|m|m.cannot_attack_hq)
}
pub fn can_attack(core: &Core, s: &State, c: &Card, target: &Card) -> bool {
    if c.attack >= 4 && s.cards.iter().any(|unit| unit.board() && unit.defense > 0
        && !unit.suppressed() && core.defs[&unit.definition].combat.as_ref()
            .is_some_and(|combat| combat.blocks_high_attack_units))
    {
        return false;
    }
    if smoke(core, target) {
        return false;
    }
    let kind = core.defs[&c.definition].kind;
    if core.defs[&target.definition].kind == Kind::Hq
        && cannot_attack_hq(core,c)
    {
        return false;
    }
    if c_is_ground(kind) && target.script.as_ref().is_some_and(|m| m.aura_protected_from_ground) {
        return false;
    }
    if c_is_ground(kind)
        && target.zone == Zone::Support
        && !target.suppressed()
        && core.defs[&target.definition]
            .combat
            .as_ref()
            .is_some_and(|m| m.support_ground_immune)
    {
        return false;
    }
    if !matches!(kind, Kind::Bomber | Kind::Artillery) && guarded(core, s, target) {
        return false;
    }
    if kind == Kind::Bomber
        && (core.defs[&target.definition].kind != Kind::Fighter || unrevealed_covert(core, target))
        && s.cards.iter().any(|other| {
            other.side == target.side
                && row_key(other) == row_key(target)
                && other.board()
                && other.defense > 0
                && core.defs[&other.definition].kind == Kind::Fighter
                && !unrevealed_covert(core, other)
        })
    {
        return false;
    }
    c.zone == Zone::Front
        || target.zone == Zone::Front
        || matches!(kind, Kind::Fighter | Kind::Bomber | Kind::Artillery)
}
pub fn choose(s: &mut State, ids: &[i32]) -> Result<Option<i32>> {
    if ids.is_empty() {
        return Ok(None);
    }
    let at = if let Some(r) = s.battle.as_mut().and_then(|b| b.client_random.as_mut()) {
        r.card_index(ids.len())?
    } else {
        s.logic_random
            .as_mut()
            .ok_or("Unknown RNG state; cannot execute random effect")?
            .range(0, ids.len() as i32 - 1)? as usize
    };
    Ok(Some(ids[at]))
}
pub fn spawned_id(s: &mut State) -> Result<i32> {
    if let Some(b) = s.battle.as_mut() {
        if b.spawn_turn != s.turn {
            b.spawn_turn = s.turn;
            b.spawn_count = 0;
        }
        b.spawn_count += 1;
        let id = s
            .turn
            .checked_mul(1000)
            .and_then(|v| v.checked_add(b.spawn_count))
            .ok_or("Spawn id overflow")?;
        if s.cards.iter().any(|c| c.id == id) {
            return Err(format!("Native spawned card id collision: id {id} turn {} count {}", s.turn, b.spawn_count).into());
        }
        Ok(id)
    } else {
        s.cards
            .iter()
            .map(|c| c.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or("Card id overflow".into())
    }
}
