//! Reject unsupported/ambiguous IR before a match starts.
use crate::{ir::*, model::*};
use std::collections::BTreeMap;

pub fn catalog(defs: &BTreeMap<String, Definition>) -> Result<()> {
    let mut v = Validator {
        defs,
        remaining: 200_000,
    };
    for d in defs.values() {
        if let Some(upgrade)=&d.veteran_upgrade {if !defs.contains_key(upgrade) {return Err(format!("Missing Veteran upgrade {upgrade}"));}}
        if d.choose_one_count>64 {return Err("Choose One candidate count exceeds 64".into());}
        if !d.choice_targets.is_empty() && d.choice_targets.len() != d.choose_one_count {
            return Err(format!("{}: Choose One requires one targeting rule per branch", d.id));
        }
        for q in d.choice_targets.iter().flatten() { v.query(q, 0)?; }
        if let Some(rule) = &d.second_targeting {
            if (d.targeting.is_none() && d.choice_targets.is_empty())
                || d.choice_targets.iter().any(Option::is_none)
                || rule.choices.iter().any(|i| *i < 0 || *i as usize >= d.choose_one_count) {
                return Err(format!("{}: invalid second-target configuration", d.id));
            }
            v.query(&rule.query, 0)?;
            if let Some(condition) = &rule.when { v.condition(condition, 0)?; }
        }
        if let Some(requirement) = &d.play_requirement { v.condition(requirement, 0)?; }
        if d.combat
            .as_ref()
            .is_some_and(|c| !(0..=100000).contains(&c.armor))
        {
            return Err(format!("{}: invalid armor amount", d.id));
        }
        if d.combat.as_ref().is_some_and(|m| !(0..=9).contains(&m.cipher)) { return Err(format!("{}: invalid cipher",d.id)); }
        if d.targeting_optional && d.targeting.is_none() {
            return Err(format!(
                "{}: optional targeting requires a target query",
                d.id
            ));
        }
        if let Some(factor)=d.combat.as_ref().and_then(|m|m.damage_factor.as_ref()) {v.number(factor,false,0)?;}
        if let Some(q) = &d.targeting {
            v.query(q, 0)?;
        }
        for binding in d.effects.iter().flatten() {
            v.effects(&binding.effects, 0)?;
        }
        for aura in d.auras.iter().flatten() {
            v.target(&aura.target, false, 0)?;
            v.number(&aura.attack, true, 0)?;
            if let Some(condition) = &aura.condition { v.condition(condition, 0)?; }
        }
    }
    Ok(())
}
struct Validator<'a> {
    defs: &'a BTreeMap<String, Definition>,
    remaining: usize,
}
impl Validator<'_> {
    fn memory_key(key: &str) -> Result<()> {
        if key.is_empty() || key.len() > 128 { return Err("Custom-field key must contain 1..128 bytes".into()); }
        Ok(())
    }
    fn step(&mut self, depth: usize) -> Result<()> {
        if depth > 24 || self.remaining == 0 {
            return Err("IR validation budget/nesting exceeded".into());
        }
        self.remaining -= 1;
        Ok(())
    }
    fn query(&mut self, q: &Query, depth: usize) -> Result<()> {
        self.step(depth)?;
        for branch in &q.any_of { self.query(branch, depth + 1)?; }
        if q.different_faction_from.as_deref().is_some_and(|target| !matches!(target, Target::Bound)) {
            return Err("Faction comparison requires a bound unit".into());
        }
        if q.cost.is_some_and(|n| n < 0) || q.max_attack.is_some_and(|n| n < 0)
            || q.max_total_cost.is_some_and(|n| n < 0)
        {
            return Err("Query cost/attack must be nonnegative".into());
        }
        if let Some(id) = &q.card {
            if !self.defs.contains_key(id) {
                return Err(format!("Query references undefined card {id}"));
            }
        }
        if let Some(n)=&q.destroyed_on_turn {self.number(n,false,depth+1)?;}
        if let Some(n) = &q.max_attack_expr {
            self.number(n, false, depth + 1)?;
        }
        if let Some(n) = &q.min_defense_expr {
            self.number(n, false, depth + 1)?;
        }
        if let Some(q) = &q.hand_required {
            self.query(q, depth + 1)?;
        }
        if let Some(replacement) = &q.replacement { self.static_pool(&replacement.pool, depth + 1)?; }
        if let Some(t) = &q.adjacent_to {
            if !matches!(
                t.as_ref(),
                Target::Source | Target::PincerPartner | Target::Subject | Target::Chosen | Target::Bound | Target::Created
            ) {
                return Err("Adjacent anchor must be a single bound card".into());
            }
        }
        if let Some(t) = &q.same_definition_as {
            if !matches!(
                t.as_ref(),
                Target::Source | Target::PincerPartner | Target::Subject | Target::Chosen | Target::Bound | Target::Created
            ) {
                return Err("Definition anchor must be a single bound card".into());
            }
        }
        Ok(())
    }
    fn static_pool(&mut self, pool: &[String], depth: usize) -> Result<()> {
        self.step(depth)?;
        if pool.is_empty() || pool.len() > self.defs.len() || pool.iter().any(|id| self.defs.get(id)
            .is_none_or(|def| matches!(def.kind, Kind::Order | Kind::Hq))) {
            return Err("Static unit pool contains an unsupported definition".into());
        }
        Ok(())
    }
    fn target(&mut self, t: &Target, random: bool, depth: usize) -> Result<()> {
        self.step(depth)?;
        match t {
            Target::Random { .. } | Target::Strongest { .. } if !random => {
                Err("Random target is forbidden in conditions, expressions and auras".into())
            }
            Target::Sample { query, count, .. } => {
                if !random || !(1..=20).contains(count) { return Err("Invalid random target sample".into()); }
                self.query(query, depth + 1)
            }
            Target::Neighbors { target, .. } => self.target(target, false, depth+1),
            Target::List { targets } if random => {
                for target in targets { self.target(target, true, depth + 1)?; }
                Ok(())
            }
            Target::List { .. } => Err("Target list requires an effect".into()),
            Target::First {query} | Target::All { query } | Target::Random { query } | Target::Strongest { query } => self.query(query, depth + 1),
            Target::Id { value } => self.number(value, false, depth+1),
            Target::Remembered { key } => Self::memory_key(key),
            Target::FriendlyUnitsDestroyedSince { turn } => self.number(turn, false, depth+1),
            _ => Ok(()),
        }
    }
    fn number(&mut self, n: &Number, aura: bool, depth: usize) -> Result<()> {
        self.step(depth)?;
        match n {
            Number::Constant(_) => Ok(()),
            Number::Expression(e) => match e {
                Expression::CampaignStrategy | Expression::CampaignObjective =>Ok(()),
                Expression::StartingHqDefense { side } if *side == RelativeSide::Any => Err("Starting HQ defense requires one side".into()),
                Expression::StartingHqDefense { .. } | Expression::DestroyedCount {..} => Ok(()),
                Expression::CampaignLevel | Expression::HasCampaignUpgrade {..} =>Ok(()),
                Expression::ActiveSide {side}=>if *side==RelativeSide::Any {Err("Active-side expression requires one side".into())}else{Ok(())},
                Expression::TotalSlotsLost {side} | Expression::HqDamageThisTurn {side} | Expression::OperationKredits {side} | Expression::PlayedCount {side,..} => if *side==RelativeSide::Any {Err("History expression requires one side".into())} else {Ok(())},
                Expression::IsVeteran {target}=>self.target(target,false,depth+1),
                Expression::CountermeasureActive {target}=>self.target(target,false,depth+1),
                Expression::Count { query } | Expression::DistinctDefinitions { query } | Expression::HighestAttack { query } => self.query(query, depth + 1),
                Expression::Attack { .. } | Expression::BaseAttack { .. } | Expression::PrintedAttack { .. }
                | Expression::Operation { .. }
                | Expression::KreditCost { .. }
                | Expression::TotalKreditCost { .. }
                | Expression::Memory { .. }
                | Expression::EventAmount
                    if aura =>
                {
                    Err(
                        "Aura amount cannot depend on mutable attack values or an event payload"
                            .into(),
                    )
                }
                Expression::AttacksMade { target } | Expression::Attack { target } | Expression::PrintedAttack { target }
                | Expression::BaseAttack { target }
                | Expression::Position { target }
                | Expression::PlayedHandEdge { target, .. }
                | Expression::PlayedKreditCost { target }
                | Expression::CardId { target }
                | Expression::Shock { target }
                | Expression::Defense { target }
                | Expression::MaxDefense { target }
                | Expression::CombatKeywordCount { target }
                | Expression::Operation { target } => self.target(target, false, depth + 1),
                Expression::KreditCost { target } | Expression::TotalKreditCost { target } => self.target(target, false, depth + 1),
                Expression::Memory { target, key } => {
                    Self::memory_key(key)?;
                    self.target(target,false,depth+1)
                }
                Expression::Slots {
                    side: RelativeSide::Any,
                } => Err("Slots expression requires friendly or enemy side".into()),
                Expression::Slots { .. } => Ok(()),
                Expression::DistinctKinds { side: RelativeSide::Any, .. } => Err("DistinctKinds requires one side".into()),
                Expression::DistinctKinds { .. } => Ok(()),
                Expression::Kredits { side: RelativeSide::Any } => Err("Kredits expression requires one side".into()),
                Expression::Kredits { .. } => Ok(()),
                Expression::EventAmount => Ok(()),
                Expression::Turn | Expression::Revision | Expression::SelfAlsoDestroyed | Expression::TriggeredAgain | Expression::ChooseOne | Expression::EventMethod | Expression::EventOldLocation | Expression::EventNewLocation | Expression::EventMoveReason | Expression::EventCombatDamage | Expression::EventCounterDamage => Ok(()),
                Expression::Add { left, right }
                | Expression::Multiply { left, right }
                | Expression::Divide { left, right }
                | Expression::Subtract { left, right }
                | Expression::Maximum { left, right } => {
                    self.number(left, aura, depth + 1)?;
                    self.number(right, aura, depth + 1)
                }
                Expression::IfLess {
                    left,
                    right,
                    yes,
                    no,
                } => {
                    for n in [left, right, yes, no] {
                        self.number(n, aura, depth + 1)?;
                    }
                    Ok(())
                }
            },
        }
    }
    fn condition(&mut self, c: &Condition, depth: usize) -> Result<()> {
        self.step(depth)?;
        match c {
            Condition::Any { query } | Condition::SubjectMatches { query } => {
                self.query(query, depth + 1)
            }
            Condition::Matches { target, query } => {
                self.target(target, false, depth + 1)?;
                self.query(query, depth + 1)
            }
            Condition::HasAbility {target,key,..} => {Self::memory_key(key)?;self.target(target,false,depth+1)},
            Condition::Exists { target }
            | Condition::Pinned { target }
            | Condition::Smokescreen { target } => self.target(target, false, depth + 1),
            Condition::LessOrEqual { left, right } => {
                self.number(left, false, depth + 1)?;
                self.number(right, false, depth + 1)
            }
            Condition::Not { condition } => self.condition(condition, depth + 1),
            Condition::And { conditions } => {
                for c in conditions {
                    self.condition(c, depth + 1)?;
                }
                Ok(())
            }
            Condition::FrontlineOwned | Condition::FrontlineHasSpace => Ok(()),
            Condition::EventSide { side: RelativeSide::Any } => Err("Event-side comparison requires one side".into()),
            Condition::EventSide { .. } => Ok(()),
            Condition::MainFaction { .. } | Condition::AllyFaction { .. } => Ok(()),
            Condition::MemoryExists { target, key } => {
                Self::memory_key(key)?;
                self.target(target,false,depth+1)
            }
        }
    }
    fn effects(&mut self, es: &[Effect], depth: usize) -> Result<()> {
        for e in es {
            self.step(depth)?;
            match e {
                Effect::SwapControl { first, second } => {
                    self.target(first, false, depth + 1)?;
                    self.target(second, false, depth + 1)?;
                }
                Effect::MusterCopy { target, side } => {
                    if *side == RelativeSide::Any { return Err("Muster requires one side".into()); }
                    self.target(target, true, depth + 1)?;
                }
                Effect::SwapBoardPositions { target, first } => {
                    self.target(target, true, depth + 1)?;
                    if let Some(first) = first { self.target(first, false, depth + 1)?; }
                }
                Effect::GameplayRule {side,..}|Effect::EndMatch {winner:side}=>if *side==RelativeSide::Any{return Err("Gameplay rule/outcome needs one side".into());},
                Effect::CampaignObjective {amount}=>self.number(amount,false,depth+1)?,
                Effect::CampaignStar {id,status}=>if !(1..=100).contains(id)||status.is_some_and(|s|!(0..=3).contains(&s)){return Err("Invalid campaign star/status".into());},
                Effect::CampaignMessage {text,..}=>if text.len()>4096 {return Err("Campaign message exceeds limit".into());},
                Effect::SampleCards {pool,count,effects,..}=>{if *count==0||*count>200||pool.len()>10000 {return Err("Invalid sample count/pool".into());}let mut unique=std::collections::HashSet::new();for id in pool {if !unique.insert(id)||!self.defs.contains_key(id){return Err(format!("Duplicate/undefined sample candidate {id}"));}}self.effects(effects,depth+1)?;},
                Effect::GiveRandomCombatKeyword {target}=>self.target(target,true,depth+1)?,
                Effect::FreshCopy {from,side,zone,give_blitz,position,..}=>{
                    self.target(from,false,depth+1)?;
                    if *side==RelativeSide::Any||!matches!(zone,Zone::Support|Zone::Front|Zone::Hand|Zone::Deck){return Err("Invalid fresh-copy destination".into());}
                    if *give_blitz && !matches!(zone, Zone::Front | Zone::Support) { return Err("GiveBlitz on copy requires a board destination".into()); }
                    if let Some(position) = position { self.number(position, false, depth + 1)?; }
                },
                Effect::Convert {target,card,copy_from,..}=>{self.target(target,true,depth+1)?;if let Some(t)=copy_from {self.target(t,false,depth+1)?;}else if !self.defs.contains_key(card){return Err(format!("Undefined conversion definition {card}"));}},
                Effect::RandomBranch {branches,..}=>{if branches.is_empty()||branches.len()>200 {return Err("Invalid random branch count".into());}for branch in branches {self.effects(branch,depth+1)?;}},
                Effect::CampaignLevel {amount,..}=>self.number(amount,false,depth+1)?,
                Effect::SourcedOperationCost {target,amount,..} | Effect::SourcedAttack {target,amount,..}=>{
                    self.target(target,true,depth+1)?;
                    self.number(amount,false,depth+1)?;
                },
                Effect::ChangePin {target,amount} | Effect::GrantArmor {target,amount} => {
                    self.target(target,true,depth+1)?;
                    self.number(amount,false,depth+1)?;
                },
                Effect::MakeVeteran {target}=>self.target(target,true,depth+1)?,
                Effect::TakeControl { target, .. } => self.target(target, true, depth + 1)?,
                Effect::ReleaseControl { .. } | Effect::SpawnVeteranBeside => {},
                Effect::SampleDeck { side, count, effects } => {
                    if *side == RelativeSide::Any || !(1..=50).contains(count) { return Err("Invalid sampled deck".into()); }
                    self.effects(effects, depth + 1)?;
                }
                Effect::SabotageHand { replacement: Some(card), .. } if !self.defs.contains_key(card) => {
                    return Err(format!("Undefined hand conversion {card}"));
                }
                Effect::DevelopFromDeck { count } | Effect::PeekDeck { count, .. } | Effect::ResolveDeckPeek { count, .. } | Effect::SabotageHand { count, .. } => {
                    if !(1..=9).contains(count) { return Err("Invalid card selection count".into()); }
                },
                Effect::ResolveSabotage => {},
                Effect::ResolveHandConversion { card } => {
                    if !self.defs.contains_key(card) { return Err(format!("Undefined hand conversion {card}")); }
                }
                Effect::GrantMobilize { target } | Effect::StripProtection { target, .. } | Effect::AdvanceUnits { target, .. }
                | Effect::StripPatrolKeywords { target } | Effect::GrantTemporaryExcess { target }
                | Effect::PairPinProtection { partner: target }
                | Effect::RepeatDeployment { target } | Effect::DrawCards {target,..} | Effect::DiscardCards {target}
                | Effect::DiscardDeckCards {target} | Effect::BoardToOwnerDeck { target, .. } | Effect::Retreat {target}
                | Effect::ReturnToHand {target} | Effect::ResetOperations {target} | Effect::MarkHandSeen {target}
                | Effect::LoseGuard {target} | Effect::MoveCard {target,..} | Effect::MoveToTopOfDeck {target}
                | Effect::MoveToLeftOfHand {target}=>self.target(target,true,depth+1)?,
                Effect::PairStat { partner, amount, .. } => {
                    if !(-10..=10).contains(amount) { return Err("Invalid pincer stat amount".into()); }
                    self.target(partner, true, depth + 1)?;
                }
                Effect::CopyToOwnerDeck { target, count } => {
                    self.target(target, true, depth + 1)?;
                    self.number(count, false, depth + 1)?;
                }
                Effect::DestroyAndPurgeCopies { target } => self.target(target, true, depth + 1)?,
                Effect::Reveal {target} | Effect::ForecastCompleted {target} => self.target(target,true,depth+1)?,
                Effect::RecordDamageDealer { .. } | Effect::CopyLastDestroyedGroundUnit | Effect::RecoverLastDestroyedUnit
                | Effect::RecruitDeckInfantry | Effect::QueueSelectionCompleted | Effect::QueueDeployment => {},
                Effect::DamageRecordedDealers { amount } => self.number(amount, false, depth+1)?,
                Effect::RollReinforcement { target } | Effect::DeployFromHandFree { target } => self.target(target, false, depth+1)?,
                Effect::ConvertRandomSameCost { target, pool } => {
                    self.target(target, false, depth+1)?;
                    if pool.is_empty() || pool.iter().any(|id| !self.defs.contains_key(id)) {
                        return Err("Incomplete conversion pool".into());
                    }
                }
                Effect::EventReply {value}=>self.number(value,false,depth+1)?,
                Effect::NewCombatDefender {target} => self.target(target, false, depth+1)?,
                Effect::SelectCard {pool,query,effects,..} => {
                    if pool.is_empty()==query.is_none() {return Err("Selection needs exactly one static pool or instance query".into());}
                    if let Some(q)=query {self.query(q,depth+1)?;}
                    for id in pool {if !self.defs.contains_key(id) {return Err(format!("Undefined selection candidate {id}"));}}
                    self.effects(effects,depth+1)?;
                },
                Effect::SelectFromGroups { groups, effects } => {
                    if groups.is_empty() || groups.len() > 3 || groups.iter().any(Vec::is_empty) {
                        return Err("Invalid selection groups".into());
                    }
                    for id in groups.iter().flatten() {
                        if !self.defs.contains_key(id) { return Err(format!("Undefined selection candidate {id}")); }
                    }
                    self.effects(effects, depth + 1)?;
                },
                Effect::CreateSelected {side,zone} => {if *side==RelativeSide::Any || !matches!(zone,Zone::Hand|Zone::Support|Zone::Front|Zone::Discard) {return Err("Invalid selected-card creation destination".into());}},
                Effect::TriggerDestruction {target} | Effect::BorrowDestruction {target} => self.target(target,true,depth+1)?,
                Effect::ActivateCountermeasure {target} => self.target(target,true,depth+1)?,
                Effect::TriggerCountermeasure {target,instigator,..}=>{self.target(target,true,depth+1)?;if let Some(t)=instigator{self.target(t,false,depth+1)?;}},
                Effect::GrantAbility {target,key,bindings} => {
                    Self::memory_key(key)?;self.target(target,true,depth+1)?;
                    if bindings.len()>64 {return Err("Ability binding budget exceeded".into());}
                    for b in bindings {self.effects(&b.effects,depth+1)?;}
                },
                Effect::RemoveAbility {target,key} => {Self::memory_key(key)?;self.target(target,true,depth+1)?;},
                Effect::SourcedKreditCost {target,amount,..} => {self.target(target,true,depth+1)?;self.number(amount,false,depth+1)?;},
                Effect::HqAttackRule {target,..} => self.target(target,true,depth+1)?,
                Effect::RestrictOrders {side:RelativeSide::Any,..} => return Err("Order restriction requires one side".into()),
                Effect::RestrictOrders {..} => {},
                Effect::Keyword { target, .. } | Effect::RemoveDestruction { target } => self.target(target,true,depth+1)?,
                Effect::ReplaceFromStaticPool { target, replacement, .. } => {
                    self.target(target, false, depth + 1)?;
                    self.static_pool(&replacement.pool, depth + 1)?;
                }
                Effect::SpawnStaticCostCombination { pool, combinations } => {
                    self.static_pool(pool, depth + 1)?;
                    if combinations.iter().any(|group| !(0..=crate::engine::MAX_KREDITS).contains(&group.slots)
                        || group.choices.iter().any(|row| row.iter().any(|cost| !(0..=99).contains(cost))
                            || row.iter().sum::<i32>() != group.slots)) { return Err("Invalid static cost combination".into()); }
                }
                Effect::SpawnStaticAttackPair { pool, total } => {
                    self.static_pool(pool, depth + 1)?;
                    if !(1..=20).contains(total) { return Err("Invalid total attack for static pair".into()); }
                }
                Effect::SpawnStaticChoices { pools, count, .. } => {
                    if !(1..=5).contains(&pools.len()) { return Err("Invalid static choice count".into()); }
                    for pool in pools { self.static_pool(pool, depth + 1)?; }
                    self.number(count, false, depth + 1)?;
                }
                Effect::RadarAlert { pool, target } => {
                    self.static_pool(pool, depth + 1)?;
                    self.target(target, false, depth + 1)?;
                }
                Effect::DiscardTop { side:RelativeSide::Any,.. } => return Err("Discard-top requires one side".into()),
                Effect::DiscardTop { count,.. } => self.number(count,false,depth+1)?,
                Effect::ForceEndTurn | Effect::CancelCardEffect => {},
                Effect::Reset { target } | Effect::HandToDeck { target, .. } => self.target(target,true,depth+1)?,
                Effect::ShuffleDeck { side: RelativeSide::Any } => return Err("Shuffle requires one side".into()),
                Effect::ShuffleDeck { .. } => {},
                Effect::Cipher { side: RelativeSide::Any, .. } => return Err("Cipher requires one side".into()),
                Effect::Cipher { count, .. } => self.number(count,false,depth+1)?,
                Effect::ExtraSlot { side: RelativeSide::Any, .. } => return Err("Extra slot requires one side".into()),
                Effect::ExtraSlot { .. } => {},
                Effect::Memory { target, key, value } => {
                    Self::memory_key(key)?;
                    self.target(target,false,depth+1)?;
                    if let Some(n) = value { self.number(n,false,depth+1)?; }
                }
                Effect::RememberTargets { key, target } => {
                    Self::memory_key(key)?;
                    if let Some(target) = target { self.target(target, false, depth+1)?; }
                }
                Effect::KreditCost { target, amount, set, temporary } => {
                    if *set && *temporary { return Err("Temporary cost assignment is unsupported; use an additive buff".into()); }
                    self.target(target,true,depth+1)?;
                    self.number(amount,false,depth+1)?;
                }
                Effect::Damage { target, amount } | Effect::RedirectedDamage { target, amount }
                | Effect::Heal { target, amount } => {
                    self.target(target, true, depth + 1)?;
                    self.number(amount, false, depth + 1)?;
                }
                Effect::RestoreHeld => {}
                Effect::CycleTop { side: RelativeSide::Any } => return Err("Cycle draw requires one side".into()),
                Effect::CycleTop { .. } => {}
                Effect::CreateRandom {
                    side, zone, pool, ..
                } => {
                    if *side == RelativeSide::Any
                        || !matches!(zone, Zone::Hand | Zone::Support | Zone::Front)
                    {
                        return Err(
                            "Random creation requires one side and a hand/board destination".into(),
                        );
                    }
                    if let Some(pool) = pool {
                        let mut unique = std::collections::BTreeSet::new();
                        if pool.len() > 10000 || !pool.iter().all(|id| unique.insert(id)) {
                            return Err("Invalid/duplicate entries in random static pool".into());
                        }
                    }
                }
                Effect::PassDestruction { pool } => {
                    let unique = pool.iter().collect::<std::collections::BTreeSet<_>>();
                    if pool.is_empty() || pool.len() > 10000 || unique.len() != pool.len() {
                        return Err("Invalid Destruction transfer pool".into());
                    }
                    for id in pool {
                        let candidate = self.defs.get(id).ok_or_else(|| format!("Missing Destruction transfer candidate {id}"))?;
                        if !matches!(candidate.kind, Kind::Infantry | Kind::Tank | Kind::Artillery)
                            || candidate.tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| matches!(tag.as_str(), "stub" | "unsupported")))
                        {
                            return Err(format!("Invalid Destruction transfer candidate {id}"));
                        }
                    }
                }
                Effect::HandTarget { query, effects, .. } => {
                    self.query(query, depth + 1)?;
                    self.effects(effects, depth + 1)?;
                }
                Effect::Discard { target } => self.target(target, false, depth + 1)?,
                Effect::Doom { target }
                | Effect::GrantShock { target }
                | Effect::SetBond { target, .. }
                | Effect::GrantSmokescreen { target }
                | Effect::Salvage { target }
                | Effect::GrantGuard { target }
                | Effect::GrantBlitz { target }
                | Effect::RemoveHeld { target } => self.target(target, true, depth + 1)?,
                Effect::Temporary { target, .. } => self.target(target, true, depth + 1)?,
                Effect::SetStat { target, value, .. } => {
                    self.target(target, true, depth + 1)?;
                    self.number(value, false, depth + 1)?;
                }
                Effect::NativeStat { target, amount, .. } => {
                    self.target(target, true, depth + 1)?;
                    self.number(amount, false, depth + 1)?;
                }
                Effect::Fight { target }
                | Effect::Destroy { target }
                | Effect::Remove { target }
                | Effect::Suppress { target }
                | Effect::DiscardThenDrawHigher { target }
                | Effect::SwapHandUnit { target }
                | Effect::Firebomb { target }
                | Effect::Pin { target }
                | Effect::Unpin { target } => self.target(target, true, depth + 1)?,
                Effect::OperationCost { target, amount, .. } => {
                    self.target(target, true, depth + 1)?;
                    self.number(amount, false, depth + 1)?;
                }
                Effect::OperationBase { target, value } => {
                    self.target(target,true,depth+1)?;
                    self.number(value,false,depth+1)?;
                }
                Effect::Modify {
                    target,
                    attack,
                    defense,
                } => {
                    self.target(target, true, depth + 1)?;
                    self.number(attack, false, depth + 1)?;
                    self.number(defense, false, depth + 1)?;
                }
                Effect::Draw { count, .. }
                | Effect::DiscardRandom { count, .. }
                | Effect::Kredits { amount: count, .. }
                | Effect::Slots { amount: count, .. } => self.number(count, false, depth + 1)?,
                Effect::If {
                    condition,
                    then,
                    otherwise,
                } => {
                    self.condition(condition, depth + 1)?;
                    self.effects(then, depth + 1)?;
                    self.effects(otherwise, depth + 1)?;
                }
                Effect::ForEach { query, effects } => {
                    self.query(query, depth + 1)?;
                    self.effects(effects, depth + 1)?;
                }
                Effect::Repeat { count, effects } => {
                    self.number(count, false, depth + 1)?;
                    self.effects(effects, depth + 1)?;
                }
                Effect::Bind { target, effects } | Effect::ForTargets { target, effects } | Effect::Capture { target, effects } => {
                    self.target(target, true, depth + 1)?;
                    self.effects(effects, depth + 1)?;
                }
                Effect::Schedule { effects, .. } => self.effects(effects, depth + 1)?,
                Effect::DrawSelected { query, .. } => {
                    if query.area != Area::Deck {
                        return Err("Selected draw requires a deck query".into());
                    }
                    self.query(query, depth + 1)?;
                }
                Effect::PlayFree { target, .. } => self.target(target, true, depth + 1)?,
                Effect::DrawEnemyTop => {},
                Effect::RepeatDamageOnDeath { query, amount } => {
                    if !(1..=99).contains(amount) { return Err("Invalid repeated damage".into()); }
                    self.query(query, depth + 1)?;
                }
                Effect::DiscardThenCreate { card, operation_cost } => {
                    if !(0..=99).contains(operation_cost) || !self.defs.get(card).is_some_and(|def|
                        !matches!(def.kind, Kind::Hq | Kind::Order)) {
                        return Err("Invalid discard replacement".into());
                    }
                }
                Effect::ScatterDamage { target, count } => {
                    if !(1..=99).contains(count) { return Err("Invalid scatter damage count".into()); }
                    self.target(target, false, depth + 1)?;
                }
                Effect::DamageAs { dealer, target, amount } => {
                    self.target(dealer, false, depth + 1)?;
                    self.target(target, true, depth + 1)?;
                    self.number(amount, false, depth + 1)?;
                },
                Effect::FightAs { dealer, target, .. } => {
                    self.target(dealer, false, depth + 1)?;
                    self.target(target, true, depth + 1)?;
                },
                Effect::FightRandomInSequence { dealer, query } => {
                    self.target(dealer, false, depth + 1)?;
                    self.query(query, depth + 1)?;
                }
                Effect::StealToDeck { target } => self.target(target, true, depth + 1)?,
                Effect::RemoveHighestCost { side } if *side == RelativeSide::Any => return Err("Removal requires one side".into()),
                Effect::DiscardTopEvenOperation { count } => {
                    if !(0..=40).contains(count) {return Err("Invalid deck discard count".into());}
                }
                Effect::ReplaceBoardUnits { card } => {
                    if !self.defs.get(card).is_some_and(|def| !matches!(def.kind, Kind::Hq | Kind::Order)) {
                        return Err(format!("Invalid board replacement unit {card}"));
                    }
                }
                Effect::RemoveHighestCost { .. } | Effect::DeployRandomHandPinned | Effect::DeployHighestHandUnits | Effect::RearrangeEnemyBoard => {},
                Effect::CreateInDeck { card, count, .. } => {
                    self.number(count, false, depth + 1)?;
                    let def = self
                        .defs
                        .get(card)
                        .ok_or_else(|| format!("Undefined created card {card}"))?;
                    if def.kind == Kind::Hq {
                        return Err("Create cannot spawn an HQ".into());
                    }
                }
                Effect::Create { card, zone, position, .. } => {
                    if let Some(position)=position {
                        if !matches!(zone,Zone::Support|Zone::Front) {return Err("Create position requires a board destination".into());}
                        self.number(position,false,depth+1)?;
                    }
                    let def = self
                        .defs
                        .get(card)
                        .ok_or_else(|| format!("Undefined created card {card}"))?;
                    if def.kind == Kind::Hq || (def.kind == Kind::Order && *zone != Zone::Hand) {
                        return Err(
                            "Create cannot spawn an HQ or place an order on the board".into()
                        );
                    }
                }
            }
        }
        Ok(())
    }
}

pub fn runtime_bindings(defs:&BTreeMap<String,Definition>,bindings:&[Binding])->Result<()> {
 let mut validator=Validator{defs,remaining:10000};
 for b in bindings {validator.effects(&b.effects,0)?;}
 Ok(())
}
