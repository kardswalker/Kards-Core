//! Audited BP_Logic.Do Units Die / BP_CardFunctions.CalculateDamageDealt subset.
//! Combat keywords and before/after attack hooks.
use crate::{model::*, Core};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct CombatPreview {
    pub damage_to_attacker: i32,
    pub damage_to_defender: i32,
    pub attacker_dies: bool,
    pub defender_dies: bool,
}
fn traits(core: &Core, state: &State, card: &Card) -> Combat {
    let mut t = if card.suppressed() {
        Combat::default()
    } else {
        core.defs[&card.definition]
            .combat
            .clone()
            .unwrap_or_default()
    };
    if let Some(veteran) = card.script.as_ref().and_then(|script| script.veteran_definition.as_ref())
        .and_then(|id| core.defs.get(id)).and_then(|def| def.combat.as_ref()).filter(|_| !card.suppressed())
    {
        t.ground_combat_damage_reduction = t.ground_combat_damage_reduction.max(veteran.ground_combat_damage_reduction);
    }
    t.armor = crate::advanced::armor(core, card);
    t.lethal = crate::advanced::has_lethal(core, card);
    if core.defs[&card.definition].kind == Kind::Infantry && state.cards.iter().any(|source| {
        source.side == card.side && source.board() && source.defense > 0 && !source.suppressed()
            && core.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.caps_infantry_combat_damage)
    }) {
        t.combat_damage_cap = if t.combat_damage_cap == 0 { 2 } else { t.combat_damage_cap.min(2) };
    }
    t.immune = crate::advanced::immune(core, state, card);
    t.ambush = crate::advanced::has_ambush(core,card);
    if !card.suppressed() && card.zone == Zone::Support && t.support_ambush {
        t.ambush = true;
    }
    t
}
fn modify_combat_hit(raw: i32, armor_and_reduction: i32, recipient: &Combat) -> i32 {
    let damage = (raw.saturating_mul(recipient.incoming_combat_factor.max(1)) - armor_and_reduction).max(0);
    if recipient.combat_damage_cap > 0 { damage.min(recipient.combat_damage_cap) } else { damage }
}

impl Core {
    pub(crate) fn adjacent_damage_reduction(&self, state: &State, card: &Card) -> Result<i32> {
        if card.suppressed() || !self.def(card)?.combat.as_ref().is_some_and(|rules| rules.adjacent_damage_reduction) {
            return Ok(0);
        }
        let neighbors = crate::advanced::adjacent(state, card.id)?;
        Ok(2 * state.cards.iter().filter(|unit| neighbors.contains(&unit.id) && unit.defense > 0
            && !matches!(self.defs[&unit.definition].kind, Kind::Hq | Kind::Order)).count() as i32)
    }

    pub fn combat_preview(
        &self,
        state: &State,
        attacker_id: i32,
        defender_id: i32,
    ) -> Result<CombatPreview> {
        self.combat_preview_inner(state, attacker_id, defender_id, true)
    }

    pub(crate) fn combat_preview_inner(
        &self, state: &State, attacker_id: i32, defender_id: i32, apply_adjacent_reduction: bool,
    ) -> Result<CombatPreview> {
        let attacker = state
            .cards
            .iter()
            .find(|c| c.id == attacker_id)
            .ok_or("Unknown attacker")?;
        let defender = state
            .cards
            .iter()
            .find(|c| c.id == defender_id)
            .ok_or("Unknown defender")?;
        if !attacker.board() || !defender.board() || attacker.defense <= 0 || defender.defense <= 0
        {
            return Err("Combat preview requires living board cards".into());
        }
        let a = traits(self, state, attacker);
        let d = traits(self, state, defender);
        let ak = self.def(attacker)?.kind;
        let dk = self.def(defender)?.kind;
        // Original CalculateDamageDealt: a bomber attacker is only answered by a fighter
        // or an anti-air unit (ETypeEnum antiair, authored here as the "antiair" tag).
        let anti_air = self
            .def(defender)?
            .tags
            .as_ref()
            .is_some_and(|t| t.iter().any(|x| x.eq_ignore_ascii_case("antiair")));
        let mut attack = if d.immune {
            0
        } else {
            let armor = if a.ignores_attack_armor { 0 } else { d.armor };
            let reduction = if matches!(ak, Kind::Infantry | Kind::Tank | Kind::Artillery) { d.ground_combat_damage_reduction } else { 0 };
            modify_combat_hit(self.damage_amount_vs(state, attacker, attacker.attack, defender, true, true)?, armor + reduction, &d)
        };
        if self.veteran_navy_damage(state, attacker) { attack *= 2; }
        let mut retaliation = if a.immune
            || (crate::advanced::shock(self,attacker) && dk != Kind::Hq)
            || ak == Kind::Artillery
            || dk == Kind::Bomber
            || (ak == Kind::Bomber && dk != Kind::Fighter && !anti_air)
        {
            0
        } else {
            let reduction = if matches!(dk, Kind::Infantry | Kind::Tank | Kind::Artillery) { a.ground_combat_damage_reduction } else { 0 };
            modify_combat_hit(self.damage_amount_vs(state, defender, defender.attack, attacker, true, true)?, a.armor + reduction, &a)
        };
        if self.veteran_navy_damage(state, defender) { retaliation *= 2; }
        // Pinned prevents initiating operations, not defending in combat.
        // Ambush only cancels the incoming strike if its first strike kills.
        let was_attacked = state
            .battle
            .as_ref()
            .is_some_and(|b| b.attacked_this_turn.contains(&defender.id));
        let effective_retaliation = crate::advanced::cap_damage_at_floor(self, attacker,
            (retaliation - self.adjacent_damage_reduction(state, attacker)?).max(0));
        let attacker_dies = effective_retaliation >= attacker.defense || (effective_retaliation > 0 && d.lethal
            && !crate::advanced::has_damage_floor(self, attacker));
        if d.ambush && !was_attacked && attacker_dies {
            attack = 0;
        }
        let effective_attack = crate::advanced::cap_damage_at_floor(self, defender,
            (attack - self.adjacent_damage_reduction(state, defender)?).max(0));
        Ok(CombatPreview {
            damage_to_attacker: if apply_adjacent_reduction { effective_retaliation } else { retaliation },
            damage_to_defender: if apply_adjacent_reduction { effective_attack } else { attack },
            attacker_dies,
            defender_dies: effective_attack >= defender.defense || (effective_attack > 0 && a.lethal
                && dk != Kind::Hq && !crate::advanced::has_damage_floor(self, defender)),
        })
    }
}
