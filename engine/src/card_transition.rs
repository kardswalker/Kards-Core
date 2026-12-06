//! Pure card-instance transitions that need both original and upgraded definitions.
use crate::{Card, CardScript, Definition, Kind, Zone};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VeteranPolicy {
    /// Result of the source `getHasVeteranUpgrade()` check.
    pub has_veteran_upgrade: bool,
    /// Result of `IsVeteran()` for this instance.
    pub already_veteran: bool,
    /// Result of `HasCustomAbility("guard")` in `MakeVeteran`.
    pub has_custom_guard_ability: bool,
}

#[derive(Clone, Debug)]
pub struct VeteranTransition {
    /// Updated same-ID instance. Its printed identity remains the original definition.
    pub card: Card,
    pub original_definition: String,
    pub veteran_definition: String,
    /// `ChangeAttack(..., veteranSet)` sets this exact static baseline.
    pub attack_base: i32,
    /// `ChangeDefense(..., veteranSet)` sets both current defense and maxDefense to this value.
    pub defense_base: i32,
    pub operation_base: i32,
    /// `ChangeHeavyArmor(..., veteranSet)` sets the total to this value.
    pub armor_base: i32,
    /// MakeVeteran preserves custom Guard and otherwise synchronizes printed Guard.
    pub guard_override: Option<bool>,
    /// The source removes Smokescreen after the guard sync when the resulting guard is true.
    pub remove_smokescreen: bool,
    /// The source calls UpdateGuarded after its conditional guard/smokescreen update.
    pub update_guarded: bool,
    /// The source writes JSON `veteran=true` and invokes the notifier hook.
    pub set_veteran_marker: bool,
}

/// Apply the observable state part of `MakeVeteran` without dispatching its event callbacks.
///
/// `veteran_set` is an absolute setter, not a delta: attack, current defense, max defense,
/// operation cost, and heavy armor become the values from the static Veteran upgrade. Existing
/// buff/source metadata, abilities, memory, card ID, original definition, side, zone, and action
/// counters stay on the same instance. The caller resolves the static upgrade and emits
/// `OnBecomingVeteran` / `OnOtherCardBecomingVeteran` at the source-defined event boundary.
pub fn make_veteran(
    instance: &Card,
    original: &Definition,
    upgrade: &Definition,
    policy: VeteranPolicy,
) -> Result<VeteranTransition, String> {
    if instance.definition != original.id {
        return Err("Veteran transition original definition does not match instance".into());
    }
    if original.kind != upgrade.kind || !matches!(original.kind, Kind::Infantry | Kind::Tank | Kind::Fighter | Kind::Bomber | Kind::Artillery) {
        return Err("Veteran upgrade must preserve unit kind".into());
    }
    if !matches!(instance.zone, Zone::Support | Zone::Front) || instance.defense <= 0 {
        return Err("Only a living unit on the board can become Veteran".into());
    }
    if !policy.has_veteran_upgrade {
        return Err("Card has no static Veteran upgrade".into());
    }
    if policy.already_veteran {
        return Err("Card is already Veteran".into());
    }

    let mut card = instance.clone();
    card.attack = upgrade.attack;
    card.defense = upgrade.defense;
    let script = card.script.get_or_insert_with(CardScript::default);
    // Type 5 writes the upgraded total; metadata still records the previously applied buffs.
    script.max_defense = Some(upgrade.defense);
    script.operation_base = Some(upgrade.operation_cost);
    let upgraded_keywords = upgrade.combat.as_ref();
    script.mobilize = Some(upgraded_keywords.is_some_and(|rules| rules.mobilize));
    if upgraded_keywords.is_some_and(|rules| rules.ambush) {
        script.ambush_removed = false;
    }
    if upgraded_keywords.is_some_and(|rules| rules.shock) {
        script.shock_spent = false;
    }
    if upgraded_keywords.is_some_and(|rules| rules.smokescreen) {
        script.revealed = false;
    }

    let original_guard = original.combat.as_ref().is_some_and(|c| c.guard);
    let upgrade_guard = upgrade.combat.as_ref().is_some_and(|c| c.guard);
    let guard_changed = !policy.has_custom_guard_ability && original_guard != upgrade_guard;
    let guard_override = guard_changed.then_some(upgrade_guard);

    Ok(VeteranTransition {
        card,
        original_definition: original.id.clone(),
        veteran_definition: upgrade.id.clone(),
        attack_base: upgrade.attack,
        defense_base: upgrade.defense,
        operation_base: upgrade.operation_cost,
        armor_base: upgrade.combat.as_ref().map_or(0, |c| c.armor),
        guard_override,
        remove_smokescreen: guard_changed && upgrade_guard,
        update_guarded: true,
        set_veteran_marker: true,
    })
}
