//! Deterministic one-ply card evaluation. Previews use cloned state/RNG.
use crate::{model::*, Core};
use crate::ir::Trigger;

impl Core {
    fn position_value(&self, s: &State, side: Side, slot_weight: f64) -> f64 {
        let mut value = 0.0;
        for c in &s.cards {
            let sign = if c.side == side { 1.0 } else { -1.0 };
            if c.board() && c.defense > 0 {
                let d = &self.defs[&c.definition];
                let worth = if d.kind == Kind::Hq {
                    c.defense as f64 * 8.0
                } else {
                    3.0 + c.attack as f64 * 1.2 + c.defense as f64 * 0.7 + d.cost as f64 * 0.5
                };
                value += sign * worth;
            } else if c.zone == Zone::Hand {
                value += sign * 1.5;
            }
        }
        value += (s.players[side.index()].max_kredits - s.players[side.other().index()].max_kredits)
            as f64
            * slot_weight;
        value
    }
    pub fn think(&self, s: &State) -> Result<Option<Command>> {
        Ok(self.think_with_choice(s)?.map(|(command, _)| command))
    }

    pub fn think_with_choice(&self, s: &State) -> Result<Option<(Command, i32)>> {
        let legal = self.legal(s)?;
        let regular_match = s.battle.as_ref().is_none_or(|battle| battle.campaign.is_none());
        let slot_weight = if regular_match { 2.0 } else { 0.5 };
        let mut best = None;
        let mut value = f64::NEG_INFINITY;
        for a in legal {
            for choice in self.choices_for(s, &a)? {
                let score = if a.kind==ActionKind::Select {1000.0-a.target_id as f64} else if a.kind == ActionKind::HandTarget {
                    // Prefer discarding the cheapest card.
                    let c = s
                        .cards
                        .iter()
                        .find(|c| c.id == a.target_id)
                        .ok_or("Unknown hand target")?;
                    1000.0 - self.def(c)?.cost as f64
                } else if a.kind == ActionKind::EndTurn {
                    -1000.0
                } else {
                    let c = s
                        .cards
                        .iter()
                        .find(|c| c.id == a.card_id)
                        .ok_or("Unknown AI source")?;
                    let d = self.def(c)?;
                    match a.kind {
                        ActionKind::Deploy if d.combat.as_ref().is_some_and(|m|m.countermeasure) => if c.script.as_ref().is_some_and(|m|m.gotcha_activated>0) {-1200.0} else {5.0},
                        ActionKind::Deploy if d.kind == Kind::Order || d.targeting.is_some() => {
                            let mut after = self.apply_at_choice(s, a.clone(), s.revision, true, None, Some(choice))
                                .map_err(|error| format!("Preview of {} (instance {}, target {}, choice {choice}): {error}",
                                    d.id, a.card_id, a.target_id))?;
                            let mut hand_choice = false;
                            if regular_match && d.kind == Kind::Order && after.battle.as_ref()
                                .is_some_and(|battle| battle.pending_hand.is_some())
                            {
                                if let Some((followup, _)) = self.think_with_choice(&after)? {
                                    hand_choice = true;
                                    after = self.apply_at_choice(&after, followup, after.revision, true, None, None)
                                        .map_err(|error| format!("Hand choice preview for {} (instance {}): {error}", d.id, a.card_id))?;
                                }
                            }
                            if after.outcome.as_deref()
                                == Some(if a.side == Side::Left {
                                    "left"
                                } else {
                                    "right"
                                })
                            {
                                100000.0
                            } else {
                                let mut gain = self.position_value(&after, a.side, slot_weight)
                                    - self.position_value(s, a.side, slot_weight);
                                if regular_match && d.kind == Kind::Order {
                                    let new_hand_cards = after.cards.iter().filter(|card| {
                                        card.side == a.side && card.zone == Zone::Hand
                                            && !s.cards.iter().any(|old| old.id == card.id
                                                && old.side == a.side && old.zone == Zone::Hand)
                                    }).count();
                                    gain += 0.75 * new_hand_cards as f64;
                                    if hand_choice && new_hand_cards > 0 {
                                        gain += 1.0;
                                    }
                                    let hand_count = |state: &State| state.cards.iter()
                                        .filter(|card| card.side == a.side && card.zone == Zone::Hand).count();
                                    if hand_count(s) >= 9 && hand_count(&after) < 9 {
                                        gain += 1.0;
                                    }
                                    if after.battle.as_ref().is_some_and(|battle| battle.pending_selection.is_some()) {
                                        gain += 2.0;
                                    }
                                    // Copies with a draw trigger contribute only once they
                                    // have actually been added to the player's deck.
                                    let copied_orders = after.cards.iter().filter(|card| {
                                        card.side == a.side && card.zone == Zone::Deck
                                            && card.script.as_ref().is_some_and(|script|
                                                script.abilities.iter().any(|ability|
                                                    ability.giver == a.card_id && ability.key == "colossus_draw"))
                                            && !s.players[a.side.index()].deck.contains(&card.id)
                                    }).count();
                                    gain += 0.85 * copied_orders as f64;
                                    if after.cards.iter().any(|card| card.id == a.card_id && card.zone == Zone::Discard
                                        && card.script.as_ref().is_some_and(|script|
                                            script.memory.get("legions_hq_active") == Some(&1)))
                                    {
                                        gain += 2.0;
                                    }
                                }
                                if gain <= 0.0 && d.kind == Kind::Order {
                                    -1100.0
                                } else {
                                    10.0 + gain
                                }
                            }
                        }
                        ActionKind::Deploy => 10.0 + c.attack as f64 + c.defense as f64 * 0.5,
                        ActionKind::Move => 20.0 + c.attack as f64,
                        _ => {
                            let t = s
                                .cards
                                .iter()
                                .find(|c| c.id == a.target_id)
                                .ok_or("Unknown AI target")?;
                            let preview = self.combat_preview(s, c.id, t.id)?;
                            let has_attack_callback = d.effects.as_ref().is_some_and(|effects|
                                effects.iter().any(|effect| matches!(effect.on, Trigger::BeforeAttack | Trigger::AfterAttack)));
                            if regular_match && c.attack == 0 && preview.damage_to_defender == 0 && !has_attack_callback {
                                -1100.0
                            } else if self.def(t)?.kind == Kind::Hq {
                                if preview.defender_dies {
                                    100000.0
                                } else {
                                    50.0 + preview.damage_to_defender as f64
                                }
                            } else {
                                let mut score = (preview.damage_to_defender.min(t.defense)
                                    - preview.damage_to_attacker.min(c.defense))
                                    as f64;
                                if preview.defender_dies {
                                    score += 25.0 + self.def(t)?.cost as f64;
                                }
                                if preview.attacker_dies {
                                    score -= 20.0 + d.cost as f64;
                                }
                                score
                            }
                        }
                    }
                };
                if score > value {
                    value = score;
                    best = Some((a.clone(), choice));
                }
            }
        }
        Ok(best)
    }
}
