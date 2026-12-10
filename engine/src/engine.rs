use crate::advanced;
use crate::{ir::*, model::*};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

const NATURAL_KREDIT_SLOTS: i32 = 12;
pub(crate) const MAX_KREDITS: i32 = 24;

pub struct Core {
    pub defs: BTreeMap<String, Definition>,
    pub hash: String,
}
pub fn hash<T: Serialize>(value: &T) -> String {
    format!("{:X}", Sha256::digest(serde_json::to_vec(value).unwrap()))
}
/// 把 JSON 里的 {"expr":"has_campaign_upgrade","id":k} 换成 0/1 常量，返回是否有改动。
fn fold_upgrade_checks(v: &mut Value, ids: &[i32]) -> bool {
    match v {
        Value::Object(m) => {
            if m.get("expr").and_then(Value::as_str) == Some("has_campaign_upgrade") {
                if let Some(k) = m.get("id").and_then(Value::as_i64) {
                    *v = json!(i32::from(ids.contains(&(k as i32))));
                    return true;
                }
            }
            let mut changed = false;
            for x in m.values_mut() { changed |= fold_upgrade_checks(x, ids); }
            changed
        }
        Value::Array(a) => {
            let mut changed = false;
            for x in a.iter_mut() { changed |= fold_upgrade_checks(x, ids); }
            changed
        }
        _ => false,
    }
}
impl Core {
    pub fn new(definitions: Vec<Definition>, supplied_hash: Option<String>) -> Result<Self> {
        let mut defs = BTreeMap::new();
        for d in definitions {
            if d.id.is_empty()
                || !(0..=100000).contains(&d.cost)
                || !(0..=100000).contains(&d.operation_cost)
                || !(0..=100000).contains(&d.attack)
                || !(0..=100000).contains(&d.defense)
                || (d.kind != Kind::Order && d.defense == 0)
                || defs.contains_key(&d.id)
            {
                return Err(format!("Invalid/duplicate card {}", d.id));
            }
            if let Some(bindings) = &d.effects {
                if bindings.len() > 64 {
                    return Err("Too many trigger bindings".into());
                }
                let mut nodes = 0;
                for b in bindings {
                    validate_effects(&b.effects, 0, &mut nodes)?;
                }
            }
            defs.insert(d.id.clone(), d);
        }
        if defs.is_empty() || defs.len() > 10000 {
            return Err("Catalog must contain 1..10000 definitions".into());
        }
        fn refs(effects: &[Effect], defs: &BTreeMap<String, Definition>) -> Result<()> {
            for e in effects {
                match e {
                    Effect::Create { card, .. } | Effect::CreateInDeck { card, .. } => {
                        if !defs.contains_key(card) {
                            return Err(format!("Create references undefined card {card}"));
                        }
                    }
                    Effect::If {
                        then, otherwise, ..
                    } => {
                        refs(then, defs)?;
                        refs(otherwise, defs)?;
                    }
                    Effect::ForEach { effects, .. }
                    | Effect::Repeat { effects, .. }
                    | Effect::Schedule { effects, .. }
                    | Effect::Bind { effects, .. }
                    | Effect::ForTargets { effects, .. }
                    | Effect::Capture { effects, .. } => refs(effects, defs)?,
                    _ => {}
                }
            }
            Ok(())
        }
        for d in defs.values() {
            if let Some(bs) = &d.effects {
                for b in bs {
                    refs(&b.effects, &defs)?;
                }
            }
        }
        crate::catalog_validation::catalog(&defs)?;
        let fingerprint = hash(
            &serde_json::to_value(defs.values().collect::<Vec<_>>()).map_err(|e| e.to_string())?,
        );
        if supplied_hash
            .as_ref()
            .is_some_and(|expected| expected != &fingerprint)
        {
            return Err("Catalog fingerprint does not match definitions".into());
        }
        Ok(Self {
            defs,
            hash: fingerprint,
        })
    }
    pub(crate) fn can_be_buffed(&self,c:&Card)->bool {!(c.board() && advanced::unrevealed_covert(self, c))}
    /// 攻击伤害：`victim` 为战斗对手（用于「对坦克 ×N」）；非战斗伤害传 None。
    pub(crate) fn damage_amount_vs(&self,state:&State,dealer:&Card,amount:i32,victim:&Card,
        attack_or_fight:bool, from_attack: bool)->Result<i32> {
        let amount = if attack_or_fight && !dealer.suppressed() && self.def(dealer)?.combat.as_ref()
            .is_some_and(|rules| rules.damage_uses_defense) { dealer.defense } else { amount };
        let amount=self.damage_amount(state,dealer,amount)?;
        let tank_factor=(!dealer.suppressed()).then(||self.defs[&dealer.definition].combat.as_ref().map(|m|m.tank_factor)).flatten().unwrap_or(0);
        let victim_kind = self.def(victim)?.kind;
        if tank_factor>0 && advanced::is_tank(self, victim) {
            return amount.checked_mul(tank_factor).ok_or("Damage multiplier overflow".into());
        }
        let hits: Vec<_> = self.defs[&dealer.definition].combat.iter()
            .filter(|_| !dealer.suppressed()).flat_map(|combat| &combat.damage_bonus)
            .filter(|bonus| (bonus.kinds.contains(&victim_kind) || (bonus.kinds.contains(&Kind::Tank) && advanced::is_tank(self, victim)))
                && (!bonus.against_higher_attack || victim.attack > dealer.attack)
                && (!bonus.against_blitz_only || advanced::has_blitz(self, victim))
                && (!bonus.against_frontline_only || victim.zone == Zone::Front)
                && (!bonus.against_guard_only || advanced::has_guard(self, victim))
                && bonus.choice.is_none_or(|choice| dealer.script.as_ref()
                    .and_then(|script| script.memory.get("breakthrough_damage_choice")) == Some(&choice))
                && (!bonus.attack_or_fight_only || attack_or_fight)).collect();
        let factor=hits.iter().map(|b|b.factor).filter(|f|*f>0).max().unwrap_or(1);
        let bonus:i32=hits.iter().map(|b|b.amount).sum();
        let mut damage = amount.checked_mul(factor).ok_or("Damage multiplier overflow")? + bonus
            - if amount > 0 { advanced::enemy_damage_reduction(self, state, dealer.side) } else { 0 };
        if victim_kind == Kind::Hq && dealer.definition == "card_unit_sissi" && victim.side != dealer.side {
            damage += 4 * state.cards.iter().filter(|source| source.side == dealer.side && source.board()
                && source.defense > 0 && !source.suppressed()
                && self.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.boosts_sissi_hq_damage)).count() as i32;
        }
        if from_attack && matches!(self.def(dealer)?.kind, Kind::Infantry | Kind::Tank | Kind::Artillery)
            && state.cards.iter().any(|card| card.side == dealer.side && card.zone == Zone::Discard
                && card.script.as_ref().and_then(|script| script.memory.get("combat_with_defense_turn")) == Some(&state.turn))
        {
            damage += dealer.defense - dealer.attack;
        }
        let attacking_unit = from_attack && !matches!(victim_kind, Kind::Hq | Kind::Order);
        if attacking_unit && !matches!(self.def(dealer)?.kind, Kind::Hq | Kind::Order)
            && state.cards.iter().any(|card| card.zone == Zone::Discard
            && card.script.as_ref().is_some_and(|script| script.memory.get("desert_raid_active") == Some(&1)))
        {
            damage = 1;
        }
        if attacking_unit && damage == 1 && state.cards.iter().any(|card| card.side == dealer.side
            && card.board() && card.defense > 0 && !card.suppressed()
            && self.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.boost_friendly_single_combat_damage))
        {
            damage = 3;
        }
        if !from_attack || !advanced::has_ambush(self, dealer) || matches!(victim_kind, Kind::Hq | Kind::Order) {
            return Ok(damage);
        }
        state.cards.iter().filter(|card| card.side == dealer.side && card.board()
            && card.defense > 0 && !card.suppressed() && self.defs[&card.definition].combat.as_ref()
                .is_some_and(|combat| combat.ambush_attack_damage_bonus))
            .try_fold(damage, |damage, _| damage.checked_mul(2).ok_or_else(|| "Damage multiplier overflow".into()))
    }
    pub(crate) fn veteran_navy_damage(&self, state: &State, source: &Card) -> bool {
        !source.suppressed() && self.defs[&source.definition].combat.as_ref()
            .is_some_and(|rules| rules.doubles_veteran_damage_with_navy)
            && source.script.as_ref().is_some_and(|script| script.veteran_definition.is_some())
            && state.players[source.side.index()].deck.first().and_then(|id| index(state, *id).ok())
                .is_some_and(|i| {
                    let top = &state.cards[i];
                    self.defs[&top.definition].tags.as_ref().is_some_and(|tags|
                        tags.iter().any(|tag| tag == "subtype.navy"))
                        || top.script.as_ref().is_some_and(|script| script.abilities.iter()
                            .any(|ability| ability.key == "tag.subtype.navy"))
                })
    }
    pub(crate) fn damage_amount(&self,state:&State,dealer:&Card,mut amount:i32)->Result<i32> {
        let kind = self.def(dealer)?.kind;
        if amount > 0 && kind != Kind::Hq {
            amount += state.cards.iter().filter(|source| source.board()
                && source.defense > 0 && !source.suppressed()
                && self.defs[&source.definition].combat.as_ref().is_some_and(|rules| match kind {
                    Kind::Order => rules.boosts_all_order_damage,
                    _ => source.side == dealer.side && rules.boosts_friendly_unit_damage,
                })).count() as i32;
        }
        if dealer.definition == "card_event_blast" {
            amount += state.cards.iter().filter(|source| source.side == dealer.side && source.board()
                && source.defense > 0 && !source.suppressed()
                && self.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.boosts_blast_damage)).count() as i32;
        }
        if amount > 0 && dealer.board() && dealer.attack >= 4
            && matches!(self.def(dealer)?.kind, Kind::Infantry | Kind::Tank | Kind::Artillery)
        {
            amount += 3 * state.cards.iter().filter(|source| source.side == dealer.side && source.board()
                && source.defense > 0 && !source.suppressed()
                && self.defs[&source.definition].combat.as_ref()
                    .is_some_and(|rules| rules.boosts_strong_friendly_ground_damage)).count() as i32;
        }
        if dealer.board() && !dealer.suppressed()
            && self.defs[&dealer.definition].combat.as_ref().is_some_and(|rules| rules.double_damage_with_empty_frontline)
            && !state.cards.iter().any(|card| card.zone == Zone::Front)
        {
            amount = amount.checked_mul(2).ok_or("Damage multiplier overflow")?;
        }
        let Some(factor)=(!dealer.suppressed()).then(||self.defs[&dealer.definition].combat.as_ref().and_then(|m|m.damage_factor.as_ref())).flatten() else {return Ok(amount);};
        let factor=read_number(self,state,factor,&Context::source(dealer.id),0)?;
        if !(0..=1000).contains(&factor) {return Err("Invalid damage multiplier".into());}
        amount.checked_mul(factor).ok_or("Damage multiplier overflow".into())
    }
    /// 开局时按玩家已选的战役升级改写卡牌定义（`picked`：卡牌 id -> 升级编号），返回本局专用的 Core。
    pub fn with_campaign_upgrades(&self, picked: &BTreeMap<String, Vec<i32>>) -> Result<Core> {
        let mut defs: Vec<Definition> = self.defs.values().cloned().collect();
        for d in &mut defs {
            let Some(ids) = picked.get(&d.id) else { continue };
            // 行为类升级：卡牌效果里的 has_campaign_upgrade 条件按已选编号固化为常量
            if let Ok(mut v) = serde_json::to_value(&*d) {
                if fold_upgrade_checks(&mut v, ids) {
                    if let Ok(nd) = serde_json::from_value::<Definition>(v) { *d = nd; }
                }
            }
            for u in d.campaign_upgrades.clone().iter().filter(|u| ids.contains(&u.id)) {
                d.attack = u.set_attack.unwrap_or(d.attack) + u.attack;
                d.defense = u.set_defense.unwrap_or(d.defense) + u.defense;
                d.operation_cost = (u.set_operation_cost.unwrap_or(d.operation_cost) + u.operation_cost).max(0);
                d.cost = (u.set_kredit_cost.unwrap_or(d.cost) + u.kredit_cost).max(0);
                let c = d.combat.get_or_insert_with(Combat::default);
                if let Some(a) = u.armor { c.armor = a; }
                for (list, on) in [(&u.add, true), (&u.remove, false)] {
                    for k in list {
                        match k.as_str() {
                            "guard" => c.guard = on,
                            "ambush" => c.ambush = on,
                            "fury" => c.fury = on,
                            "smokescreen" => c.smokescreen = on,
                            "blitz" => d.blitz = on,
                            _ => {}
                        }
                    }
                }
            }
        }
        Core::new(defs, None)
    }
    pub fn def<'a>(&'a self, c: &Card) -> Result<&'a Definition> {
        self.defs
            .get(&c.definition)
            .ok_or_else(|| format!("Unsupported card {}", c.definition))
    }
    pub fn new_game(&self, setup: Setup) -> Result<State> {
        let mut s = State {
            schema_version: 2,
            rules_version: RULES.into(),
            catalog_hash: self.hash.clone(),
            seed: setup.seed,
            logic_random: Some(RandomState::new(setup.seed)),
            revision: 0,
            turn: 1,
            active: Side::Left,
            outcome: None,
            players: [Player::default(), Player::default()],
            cards: vec![],
            battle: None,
        };
        let demo = vec![
            "card_unit_12th_infantry_regiment_tut",
            "card_unit_121st_regiment_tut",
            "card_unit_panzer_35_t_tut",
            "card_unit_12th_infantry_regiment_tut",
            "card_unit_t_34",
            "card_unit_panzer_35_t_tut",
            "card_unit_121st_regiment_tut",
            "card_unit_t_34",
            "card_unit_12th_infantry_regiment_tut",
            "card_unit_panzer_35_t_tut",
            "card_unit_121st_regiment_tut",
            "card_unit_t_34",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        for side in [Side::Left, Side::Right] {
            let hq = setup
                .headquarters
                .as_ref()
                .map(|h| h[side.index()].as_str())
                .unwrap_or(if side == Side::Left {
                    "card_location_london"
                } else {
                    "card_location_berlin"
                });
            let id = s.cards.len() as i32 + 1;
            s.cards.push(self.card(id, hq, side, Zone::Support)?);
            let deck = if side == Side::Left {
                setup.left_deck.as_ref()
            } else {
                setup.right_deck.as_ref()
            }
            .unwrap_or(&demo);
            if deck.is_empty() || deck.len() > 200 {
                return Err("Test deck must contain 1..200 cards".into());
            }
            for key in deck {
                let id = s.cards.len() as i32 + 1;
                let c = self.card(id, key, side, Zone::Deck)?;
                if self.def(&c)?.kind == Kind::Hq {
                    return Err("HQ cannot be in deck".into());
                }
                s.cards.push(c);
                s.players[side.index()].deck.push(id);
            }
            let mut ids = s.players[side.index()].deck.clone();
            s.logic_random.as_mut().unwrap().shuffle(&mut ids);
            s.players[side.index()].deck = ids;
            for _ in 0..if side == Side::Left { 4 } else { 5 } {
                if !s.players[side.index()].deck.is_empty() {
                    let _ = self.draw(&mut s, side, false)?;
                }
            }
        }
        if self
            .defs
            .values()
            .any(|d| d.combat.is_some() || d.auras.is_some() || d.native_code.is_some())
            || setup.rng_profile.as_deref() == Some("client")
        {
            advanced::initialize(&mut s);
        }
        if let (Some(st),Some(b))=(setup.campaign_strategy,s.battle.as_mut()) {b.campaign=Some(CampaignState{strategy:st,..Default::default()});}
        Self::record_starting_decks(&mut s);
        match setup.rng_profile.as_deref() {
            None | Some("reference") => {}
            Some("client") => {
                s.battle.as_mut().unwrap().client_random = Some(ClientRandom {
                    initial_seed: setup.seed,
                    seed: setup.seed as u32,
                    draws: 0,
                });
            }
            _ => return Err("Unknown RNG profile".into()),
        }
        self.start_game_once(&mut s)?;
        self.start(&mut s, false)?;
        Ok(s)
    }
    fn start_game_once(&self,s:&mut State)->Result<()> {
        if !self.defs.values().any(|d|d.effects.as_ref().is_some_and(|bs|bs.iter().any(|b|b.on==Trigger::StartGame))) {return Ok(());}
        if s.battle.as_ref().is_some_and(|b|b.start_game_ran){return Ok(());}
        if s.battle.is_none(){advanced::initialize(s);}
        s.battle.as_mut().unwrap().start_game_ran=true;
        self.event(s,Event::global(Trigger::StartGame,s.active))
    }
    fn record_starting_decks(state: &mut State) {
        if let Some(battle) = state.battle.as_mut().filter(|battle| battle.history.starting_decks.is_none()) {
            battle.starting_side = Some(state.active);
            battle.history.starting_decks = Some(std::array::from_fn(|side| state.cards.iter()
                .filter(|card| card.side.index() == side && matches!(card.zone, Zone::Hand | Zone::Deck))
                .map(|card| card.id).collect()));
        }
    }
    fn def_of(&self, key: &str) -> Result<&Definition> {
        self.defs
            .get(key)
            .ok_or_else(|| format!("Unsupported card {key}"))
    }
    fn card(&self, id: i32, key: &str, side: Side, zone: Zone) -> Result<Card> {
        let d = self
            .defs
            .get(key)
            .ok_or_else(|| format!("Unsupported card {key}"))?;
        Ok(Card {
            id,
            definition: key.into(),
            side,
            zone,
            attack: d.attack,
            defense: d.defense,
            moves: 0,
            attacks: 0,
            script: None,
        })
    }
    pub(crate) fn validate(&self, s: &State) -> Result<()> {
        if s.schema_version != 2 || s.rules_version != RULES || s.catalog_hash != self.hash {
            return Err("Incompatible state/catalog".into());
        }
        if s.cards.len() > 10000 || s.turn < 1 || s.revision < 0 {
            return Err("Invalid state bounds".into());
        }
        if let Some(r) = &s.logic_random {
            r.validate()?;
        }
        let mut ids = HashSet::new();
        for c in &s.cards {
            self.def(c)?;
            if let Some(script)=&c.script {
                if script.abilities.len()>128 {return Err("Granted ability budget exceeded".into());}
                for ability in &script.abilities {
                    if ability.giver<=0 || ability.key.is_empty() || ability.key.len()>128 || ability.bindings.len()>64 {return Err("Invalid granted ability".into());}
                    crate::catalog_validation::runtime_bindings(&self.defs,&ability.bindings)?;
                }
            }
            if self.defs[&c.definition].kind == Kind::Hq && !c.board() {
                return Err("HQ must remain on the board".into());
            }
            if c.id <= 0 || !ids.insert(c.id) {
                return Err("Duplicate/invalid card id".into());
            }
        }
        if let Some(b)=&s.battle {
            if b.play_callbacks.len() > 20000 || b.play_callbacks.iter().any(|c| {
                !ids.contains(&c.holder) || !ids.contains(&c.played) || match c.on {
                    Trigger::Deploy | Trigger::SelectionCompleted => c.holder != c.played,
                    Trigger::OtherPlayedFromHand | Trigger::OtherEnterPlay | Trigger::OtherDeveloped => false,
                    _ => true,
                }
            }) {
                return Err("Invalid deferred play callbacks".into());
            }
            if b.gameplay_rules.len()>128||b.campaign_levels.len()>10000 {return Err("Extended battle state budget exceeded".into());}
            if let Some(selection)=&b.pending_selection {
                if b.pending_hand.is_some(){return Err("Multiple pending selections".into());}
                let prompt=selection.pending.prompt.as_ref().ok_or("Missing selection prompt")?;
                let source=&s.cards[index(s,prompt.source)?];if prompt.owner!=source.side || prompt.id>s.revision as u64 || prompt.min!=1 || prompt.max!=1 {return Err("Invalid pending selection owner/revision/bounds".into());}
                let mut check=crate::selection::Pending::default();check.open(prompt.clone()).map_err(|e|format!("Invalid persisted prompt: {e:?}"))?;
                for candidate in &prompt.candidates {match candidate {crate::selection::Candidate::Instance(id)=>{index(s,*id)?;},crate::selection::Candidate::Definition(id)=>{self.def_of(id)?;}}}
                if let Some(resume)=&selection.resume {if resume.source!=prompt.source || resume.saved.len()>10000 || resume.created_all.len()>10000 {return Err("Invalid selection continuation context".into());}}
                crate::catalog_validation::runtime_bindings(&self.defs,&[Binding{on:Trigger::Deploy,effects:selection.effects.clone(),active_in:None,turn_side:None}])?;
            }
        }
        for side in [Side::Left, Side::Right] {
            if s.cards
                .iter()
                .filter(|c| c.side == side && self.defs[&c.definition].kind == Kind::Hq)
                .count()
                != 1
            {
                return Err("Require one HQ per side".into());
            }
        }
        Ok(())
    }
    pub fn action_cost(&self, state: &State, card: &Card, action: ActionKind, target_id: i32) -> i32 {
        let base = if action == ActionKind::Deploy {
            if self.defs[&card.definition].combat.as_ref().is_some_and(|combat| combat.countermeasure)
                && card.script.as_ref().is_some_and(|script| script.gotcha_activated > 0) { 0 }
            else { advanced::play_cost(self, state, card) }
        } else {
            advanced::cost(self, card)
        };
        base + state.cards.iter().find(|target| target.id == target_id)
            .map_or(0, |target| advanced::target_fee(self, state, card.side, target))
    }

    pub fn legal(&self, s: &State) -> Result<Vec<Command>> {
        self.legal_with_pending_move(s, false)
    }

    fn legal_with_pending_move(&self, s: &State, allow_pending_move: bool) -> Result<Vec<Command>> {
        self.validate(s)?;
        if s.outcome.is_some() {
            return Ok(vec![]);
        }
        let mut prepared = s.clone();
        self.refresh(&mut prepared)?;
        let s = &prepared;
        let side = s.active;
        if let Some(selection)=s.battle.as_ref().and_then(|b|b.pending_selection.as_ref()) {
            let prompt=selection.pending.prompt.as_ref().ok_or("Invalid persisted selection")?;
            // A movement packet can arrive before a forecast or deck peek is answered.
            let can_move = allow_pending_move && prompt.owner == side
                && (selection.effects.iter().any(|effect| matches!(effect, Effect::ResolveDeckPeek { .. }))
                    || (prompt.is_effect && is_forecast_card(&s.cards[index(s, prompt.source)?].definition)));
            if !can_move {
                return Ok((0..prompt.candidates.len()).map(|index|Command{ second_target_id: 0,side:prompt.owner,kind:ActionKind::Select,card_id:prompt.source,target_id:index as i32}).collect());
            }
        }
        if let Some(p) = s.battle.as_ref().and_then(|b| b.pending_hand.as_ref()) {
            let mut picks = select(self, s, &p.query, &Context::source(p.source))?;
            if picks.is_empty() && p.confirm_empty {
                picks.push(0);
            }
            picks.sort();
            return Ok(picks
                .into_iter()
                .map(|id| Command { second_target_id: 0,
                    side,
                    kind: ActionKind::HandTarget,
                    card_id: p.source,
                    target_id: id,
                })
                .collect());
        }
        let money = s.players[side.index()].kredits;
        if s.battle.as_ref().is_some_and(|b|b.force_end_turn) {
            return Ok(vec![Command { second_target_id: 0, side, kind: ActionKind::EndTurn, card_id:0, target_id:0 }]);
        }
        let mut result = vec![];
        let mut cards = s
            .cards
            .iter()
            .filter(|c| c.side == side)
            .collect::<Vec<_>>();
        cards.sort_by_key(|c| c.id);
        for c in cards {
            let d = self.def(c)?;
            if d.kind == Kind::Hq {
                continue;
            }
            let activated=d.combat.as_ref().is_some_and(|m|m.countermeasure) && c.script.as_ref().is_some_and(|m|m.gotcha_activated>0);
            if c.zone == Zone::Hand && (activated || money >= advanced::play_cost(self, s, c)) {
                if let Some(requirement) = &d.play_requirement {
                    let mut preview = s.clone();
                    if !Transaction::new(self, &mut preview).condition(requirement, &Context::source(c.id), 0)? {
                        continue;
                    }
                }
                if d.kind==Kind::Order && !d.combat.as_ref().is_some_and(|m|m.countermeasure) && s.battle.as_ref().is_some_and(|b|b.order_restrictions.values().any(|owner|*owner==side)) {continue;}
                if d.kind == Kind::Order
                    || s.cards
                        .iter()
                        .filter(|t| t.side == side && t.zone == Zone::Support)
                        .count()
                        < 5
                {
                    if d.second_targeting.is_some() {
                        let mut targets = BTreeSet::new();
                        for choice in 0..d.choose_one_count.max(1) as i32 {
                            targets.extend(self.deployment_pairs(s, c, d, choice)?);
                        }
                        for (target_id, second_target_id) in targets {
                            if self.action_cost(s, c, ActionKind::Deploy, target_id) <= money {
                                result.push(Command { side, kind: ActionKind::Deploy,
                                    card_id: c.id, target_id, second_target_id });
                            }
                        }
                    } else if !d.choice_targets.is_empty() {
                        for target_id in self.deployment_choice_targets(s, c, d)?.into_iter().flatten().collect::<BTreeSet<_>>() {
                            if self.action_cost(s, c, ActionKind::Deploy, target_id) > money { continue; }
                            result.push(Command { second_target_id: 0, side, kind: ActionKind::Deploy, card_id: c.id, target_id });
                        }
                    } else if let Some(q) = &d.targeting {
                        let context = Context::source(c.id);
                        let mut targets = select(self, s, q, &context)?;
                        if d.kind == Kind::Order {
                            targets.retain(|id| index(s, *id).is_ok_and(|index| {
                                let target = &s.cards[index];
                                target.side == side || !target.board() || target.suppressed()
                                    || !self.defs[&target.definition].combat.as_ref()
                                        .is_some_and(|combat| combat.enemy_order_untargetable)
                            }));
                        }
                        if targets.is_empty() && (d.targeting_optional || (d.kind != Kind::Order && d.has_deployment)) {
                            result.push(Command { second_target_id: 0,
                                side,
                                kind: ActionKind::Deploy,
                                card_id: c.id,
                                target_id: 0,
                            });
                        }
                        for target in targets {
                            if self.action_cost(s, c, ActionKind::Deploy, target) > money { continue; }
                            result.push(Command { second_target_id: 0,
                                side,
                                kind: ActionKind::Deploy,
                                card_id: c.id,
                                target_id: target,
                            });
                        }
                    } else {
                        result.push(Command { second_target_id: 0,
                            side,
                            kind: ActionKind::Deploy,
                            card_id: c.id,
                            target_id: 0,
                        });
                    }
                }
            }
            if !c.board()
                || c.defense <= 0
                || money < advanced::cost(self, c)
                || d.kind == Kind::Order
                || (advanced::pinned(c) && !s.cards.iter().any(|source| source.side == c.side && source.board()
                    && source.defense > 0 && !source.suppressed()
                    && source.script.as_ref().is_some_and(|script| script.veteran_definition.is_some())
                    && self.defs[&source.definition].combat.as_ref().is_some_and(|rules| rules.veteran_allows_pinned_operations)))
            {
                continue;
            }
            if c.zone == Zone::Support
                && !d.combat.as_ref().is_some_and(|m| m.cannot_move && advanced::restrictions_active(c, m))
                && c.moves > 0
                && s.cards.iter().filter(|t| t.zone == Zone::Front).count() < advanced::frontline_capacity(self, s)
                && !s
                    .cards
                    .iter()
                    .any(|t| t.zone == Zone::Front && t.side != side)
            {
                result.push(Command { second_target_id: 0,
                    side,
                    kind: ActionKind::Move,
                    card_id: c.id,
                    target_id: 0,
                });
            }
            if c.attacks <= 0 || (!c.suppressed() && c.script.as_ref()
                .is_some_and(|m| m.abilities.iter().any(|a| a.key == "cantAttack"))) || d.combat.as_ref().is_some_and(|m| m.cannot_attack && advanced::restrictions_active(c, m)) {
                continue;
            }
            let mut targets = s
                .cards
                .iter()
                .filter(|t| t.side != side && t.board() && t.defense > 0)
                .collect::<Vec<_>>();
            targets.sort_by_key(|t| t.id);
            for t in targets {
                if advanced::can_attack(self, s, c, t)
                    && self.action_cost(s, c, ActionKind::Attack, t.id) <= money {
                    result.push(Command { second_target_id: 0,
                        side,
                        kind: ActionKind::Attack,
                        card_id: c.id,
                        target_id: t.id,
                    });
                }
            }
        }
        result.push(Command { second_target_id: 0,
            side,
            kind: ActionKind::EndTurn,
            card_id: 0,
            target_id: 0,
        });
        if let Some(b)=&s.battle {result.retain(|command|{
            let Some(c)=s.cards.iter().find(|c|c.id==command.card_id) else{return true;};let kind=self.defs[&c.definition].kind;
            match command.kind {
                ActionKind::Deploy if kind == Kind::Order => {
                    let counter = self.defs[&c.definition].combat.as_ref().is_some_and(|m| m.countermeasure);
                    let order_limit = b.history.played.iter().any(|play| play.turn == s.turn && play.side == side
                        && self.defs.get(&play.definition).is_some_and(|definition| definition.kind == Kind::Order))
                        && s.cards.iter().any(|unit| unit.board() && unit.defense > 0 && !unit.suppressed()
                            && self.defs[&unit.definition].combat.as_ref().is_some_and(|m| m.limits_orders_per_turn));
                    counter || (!order_limit && !b.restricted(side, GameplayRestriction::NoOrders))
                },
                ActionKind::Deploy => !b.restricted(side, GameplayRestriction::NoDeployment),
                ActionKind::Attack=>!b.restricted(side,GameplayRestriction::NoGroundAttack)||!matches!(kind,Kind::Infantry|Kind::Tank|Kind::Artillery),
                _=>true,
            }
        });}
        Ok(result)
    }
    /// Cards matching `q` as seen from `source` (read-only; used by tools and tests).
    pub fn select_ids(&self, s: &State, source: i32, q: &Query) -> Result<Vec<i32>> {
        select(self, s, q, &Context::source(source))
    }
    pub fn apply(
        &self,
        before: &State,
        command: Command,
        revision: i32,
        defer: bool,
    ) -> Result<State> {
        self.apply_at(before, command, revision, defer, None)
    }
    pub fn apply_at_choice(&self, before: &State, command: Command, revision: i32, defer: bool,
        insertion: Option<i32>, choice: Option<i32>) -> Result<State> {
        if command.kind != ActionKind::Deploy {
            return self.apply_impl(before, command, revision, defer, insertion);
        }
        let i = index(before, command.card_id)?;
        let card = &before.cards[i];
        let def = self.def(card)?;
        let count = def.choose_one_count;
        let choice = match choice { Some(choice) => choice, None => self.choice_for(before, &command)? };
        if (count == 0 && !matches!(choice, -1 | 0)) || (count > 0 && (choice < 0 || choice as usize >= count)) {
            return Err("Invalid Choose One index".into());
        }
        if def.second_targeting.is_some() && !self.deployment_pairs(before, card, def, choice.max(0))?
            .contains(&(command.target_id, command.second_target_id)) {
            return Err("Illegal deployment target pair".into());
        }
        if count == 0 {
            return self.apply_impl(before, command, revision, defer, insertion);
        }
        if !def.choice_targets.is_empty() && !self.deployment_choice_targets(before, card, def)?[choice as usize].contains(&command.target_id) {
            return Err("Illegal target for Choose One branch".into());
        }
        let mut input = before.clone();
        input.cards[i].script.get_or_insert_with(CardScript::default).choose_one_index = choice;
        self.apply_impl(&input, command, revision, defer, insertion)
    }

    fn deployment_choice_targets(&self, state: &State, card: &Card, def: &Definition) -> Result<Vec<Vec<i32>>> {
        def.choice_targets.iter().map(|branch| {
            let Some(query) = branch else { return Ok(vec![0]); };
            let mut targets = select(self, state, query, &Context::source(card.id))?;
            targets.retain(|id| index(state, *id).is_ok_and(|i| {
                let target = &state.cards[i];
                def.kind != Kind::Order || target.side == card.side || !target.board() || target.suppressed()
                    || !self.defs[&target.definition].combat.as_ref().is_some_and(|c| c.enemy_order_untargetable)
            }));
            Ok(targets)
        }).collect()
    }

    fn can_swap_control(&self, state: &State, first: &Card, second: &Card) -> bool {
        if first.side == second.side || !first.board() || !second.board() { return false; }
        let count = |side| state.cards.iter().filter(|c| c.side == side && c.zone == Zone::Support).count();
        let (left, right) = (count(first.side), count(second.side));
        if first.zone == Zone::Front { left < 5 }
        else if second.zone == Zone::Front { right < 5 }
        else { left < 5 || right < 5 }
    }

    fn deployment_pairs(&self, state: &State, card: &Card, def: &Definition, choice: i32) -> Result<Vec<(i32, i32)>> {
        let rule = def.second_targeting.as_ref().ok_or("missing second-target rule")?;
        let mut context = Context::source(card.id);
        let primary = if def.choice_targets.is_empty() {
            def.targeting.as_ref().ok_or("missing first-target rule")?
        } else {
            def.choice_targets[choice as usize].as_ref().ok_or("missing first-target branch")?
        };
        let targetable = |id: i32| {
            index(state, id).is_ok_and(|i| {
                let target = &state.cards[i];
                (target.side == card.side || !advanced::unrevealed_covert(self, target))
                    && (def.kind != Kind::Order || target.side == card.side || !target.board() || target.suppressed()
                        || !self.defs[&target.definition].combat.as_ref().is_some_and(|c| c.enemy_order_untargetable))
            })
        };
        let mut pairs = Vec::new();
        let enabled = (rule.choices.is_empty() || rule.choices.contains(&choice)) &&
            match &rule.when {
                Some(condition) => Transaction::new(self, &mut state.clone()).condition(condition, &context, 0)?,
                None => true,
            };
        for first in select(self, state, primary, &context)?.into_iter().filter(|id| targetable(*id)) {
            if !enabled {
                pairs.push((first, 0));
                continue;
            }
            context.chosen = Some(first);
            let owner = state.cards[index(state, first)?].side;
            for second in select(self, state, &rule.query, &context)? {
                if second != first && targetable(second)
                    && (!rule.same_controller || state.cards[index(state, second)?].side == owner)
                    && (!rule.swap_control || self.can_swap_control(state,
                        &state.cards[index(state, first)?], &state.cards[index(state, second)?])) {
                    pairs.push((first, second));
                }
            }
        }
        if pairs.is_empty() && (def.targeting_optional || (def.kind != Kind::Order && def.has_deployment)) {
            pairs.push((0, 0));
        }
        Ok(pairs)
    }

    pub(crate) fn choices_for(&self, state: &State, command: &Command) -> Result<Vec<i32>> {
        if command.kind != ActionKind::Deploy { return Ok(vec![0]); }
        let card = &state.cards[index(state, command.card_id)?];
        let def = self.def(card)?;
        if def.second_targeting.is_some() {
            let mut choices = Vec::new();
            for choice in 0..def.choose_one_count.max(1) as i32 {
                if self.deployment_pairs(state, card, def, choice)?.contains(&(command.target_id, command.second_target_id)) {
                    choices.push(choice);
                }
            }
            return Ok(choices);
        }
        if def.choice_targets.is_empty() {
            return Ok((0..def.choose_one_count.max(1) as i32).collect());
        }
        Ok(self.deployment_choice_targets(state, card, def)?.iter().enumerate()
            .filter_map(|(i, ids)| ids.contains(&command.target_id).then_some(i as i32)).collect())
    }

    pub fn choice_for(&self, state: &State, command: &Command) -> Result<i32> {
        self.choices_for(state, command)?.first().copied().ok_or("No matching Choose One branch".into())
    }

    pub fn apply_at(&self, before: &State, command: Command, revision: i32, defer: bool, insertion: Option<i32>) -> Result<State> {
        self.apply_at_choice(before, command, revision, defer, insertion, None)
    }

    fn apply_impl(&self, before: &State, mut command: Command, revision: i32, defer: bool, insertion: Option<i32>) -> Result<State> {
        if before.revision != revision {
            return Err("Stale revision".into());
        }
        if !self.legal_with_pending_move(before, command.kind == ActionKind::Move)?.contains(&command) {
            return Err("Illegal action".into());
        }
        let mut s = before.clone();
        self.initialize_auto_play_queue(&mut s);
        if let Some(b) = s.battle.as_mut() {
            b.stop_further_card_actions = false;
            b.cancel_order_remove = None;
            b.empty_hand_selection = None;
        }
        self.refresh(&mut s)?;
        if command.kind==ActionKind::Select {
            let mut selection=s.battle.as_mut().and_then(|b|b.pending_selection.take()).ok_or("No pending selection")?;
            let prompt=selection.pending.prompt.as_ref().ok_or("Invalid selection state")?;
            let chosen=prompt.candidates.get(command.target_id as usize).cloned().ok_or("Invalid selection index")?;
            let prompt_id=prompt.id;
            let result=selection.pending.answer(command.side,prompt_id,&[chosen])?;
            let mut ctx=selection.resume.take().unwrap_or_else(||Context::source(command.card_id));ctx.chosen=selection.chosen;
            match &result[0] {crate::selection::Candidate::Instance(id)=>{ctx.saved=vec![*id];ctx.bound=Some(*id);},crate::selection::Candidate::Definition(id)=>ctx.selected_definition=Some(id.clone())}
            let mut tx=Transaction::new(self,&mut s);tx.execute(&selection.effects,&ctx,0)?;tx.run()?;
            let source = &s.cards[index(&s, ctx.source)?];
            if self.def(source)?.tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| tag == "ability.develop")) {
                let mut callbacks = s.cards.iter().filter(|card| card.id != ctx.source && card.side == source.side
                    && self.defs[&card.definition].effects.as_ref()
                        .is_some_and(|bindings| bindings.iter().any(|binding| binding.on == Trigger::OtherDeveloped)))
                    .map(|card| DeferredPlayCallback { holder: card.id, played: ctx.source, on: Trigger::OtherDeveloped })
                    .collect::<Vec<_>>();
                callbacks.sort_by_key(|callback| callback.holder);
                if let Some(battle) = s.battle.as_mut() {
                    battle.play_callbacks.extend(callbacks);
                }
            }
            self.resume_play_reactions(&mut s, Some(command.card_id))?;
        } else if command.kind == ActionKind::HandTarget {
            let pending = s
                .battle
                .as_mut()
                .and_then(|b| b.pending_hand.take())
                .ok_or("No hand-target prompt is pending")?;
            let mut tx = Transaction::new(self, &mut s);
            let ctx = Context {
                source: pending.source,
                instigator: Some(pending.source),
                giver:None,
            selected_definition:None,
            repeated:false,
            method:0,old_location:0,new_location:0,move_reason:0,combat_damage:false,counter_damage:false,
            dying:vec![],
                subject: None,
                chosen: pending.chosen,
                second_chosen: None,
                bound: None,
                created: None,
                created_all: vec![],
                saved: (command.target_id != 0).then_some(command.target_id).into_iter().collect(),
                amount: 0,
                event_side: None,
                source_side_override: None,
            };
            tx.execute(&pending.effects, &ctx, 0)?;
            tx.deaths(pending.source)?;
            tx.run()?;
            self.resume_play_reactions(&mut s, None)?;
        } else if command.kind == ActionKind::EndTurn {
            if let Some(b) = s.battle.as_mut() { b.force_end_turn = false; }
            self.event(&mut s, Event::global(Trigger::EndTurn, before.active))?;
            advanced::clear_temporary(&mut s);
            let doomed: Vec<i32> = s
                .cards
                .iter()
                .filter(|c| {
                    c.side == before.active && c.board() && c.defense > 0 && !c.suppressed()
                })
                .filter(|c| c.script.as_ref().is_some_and(|m| m.doomed))
                .map(|c| c.id)
                .collect();
            if !doomed.is_empty() {
                for id in &doomed {
                    let k = index(&s, *id)?;
                    s.cards[k].defense = 0;
                }
                let mut tx = Transaction::new(self, &mut s);
                tx.deaths(doomed[0])?;
                tx.run()?;
            }
            s.active = s.active.other();
            s.turn = s.turn.checked_add(1).ok_or("Turn overflow")?;
            if !defer {
                self.start(&mut s, true)?;
            }
        } else {
            let i = index(&s, command.card_id)?;
            let d = self.def(&s.cards[i])?.clone();
            let paid = self.action_cost(&s, &s.cards[i], command.kind, command.target_id);
            s.players[s.active.index()].kredits -= paid;
            if matches!(command.kind, ActionKind::Move | ActionKind::Attack) {
                let operation = advanced::cost(self, &s.cards[i]);
                if let Some(battle) = s.battle.as_mut() {
                    battle.history.record_operation(s.turn, command.side, paid);
                }
                self.event(&mut s, Event::local(Trigger::OperationPaid, command.card_id,
                    Some(command.card_id), None, paid))?;
                if operation >= 3 {
                    self.event(&mut s, Event::local(Trigger::OtherOperationSpent, command.card_id,
                        Some(command.card_id), None, operation))?;
                }
            }
            match command.kind {
                ActionKind::Deploy => {
                    if d.combat.as_ref().is_some_and(|m|m.countermeasure) {
                        if s.cards[i].script.as_ref().is_some_and(|m|m.gotcha_activated>0) {
                            let m=s.cards[i].script.as_mut().unwrap();m.gotcha_activated=0;
                            let refund=m.memory.remove("kreditsPayed").unwrap_or(0);
                            s.players[command.side.index()].kredits=(s.players[command.side.index()].kredits+refund).clamp(0,MAX_KREDITS);
                        } else {
                            s.cards[i].script.get_or_insert_with(CardScript::default).memory.insert("kreditsPayed".into(),paid);
                            let mut tx=Transaction::new(self,&mut s);tx.execute(&[Effect::ActivateCountermeasure{target:Target::Source}],&Context::source(command.card_id),0)?;tx.run()?;
                        }
                    } else {
                    let intel_bonus = advanced::hand_intel_bonus(self, &s, &s.cards[i]);
                    let hand_edges = advanced::hand_edges(&s, &s.cards[i]);
                    let play_cost = advanced::play_cost(self, &s, &s.cards[i]);
                    let script = s.cards[i].script.get_or_insert_with(CardScript::default);
                    script.played_intel_bonus = intel_bonus;
                    script.played_hand_edges = hand_edges;
                    script.played_kredit_cost = play_cost;
                    script.played_card_seen = script.card_seen;
                    script.memory.insert("enter_play_turn".into(), s.turn);
                    if d.kind != Kind::Order {
                        // PlayCardFromHand resets a deployed unit to its printed (or salvaged) cost.
                        script.kredit_base = None;
                    }
                    advanced::place(
                        &mut s,
                        command.card_id,
                        if d.kind == Kind::Order {
                            Zone::Discard
                        } else {
                            Zone::Support
                        },
                        if d.kind == Kind::Order {
                            None
                        } else {
                            insertion
                        },
                    )?;
                    if let Some(b) = s.battle.as_mut() {
                        if d.kind != Kind::Order {
                            b.entered_this_turn.push(command.card_id);
                        }
                    }
                    if let Some(b)=s.battle.as_mut() {b.history.record_play(crate::history::PlayedCard{side:command.side,card_id:command.card_id,definition:d.id.clone(),turn:s.turn,tags:d.tags.clone().unwrap_or_default()});b.stop_further_card_actions=false;b.cancel_order_remove=None;}
                    let ready = advanced::has_blitz(self, &s.cards[i]) || advanced::guard_blitz_with_three_units(self, &s, &s.cards[i]);
                    if let Some(m)=s.cards[i].script.as_mut() {m.card_seen=false;}
                    s.cards[i].moves = if ready { 1 } else { 0 };
                    s.cards[i].attacks = if ready {
                        advanced::operations(self, &s.cards[i])
                    } else {
                        0
                    };
                    self.alpine_entry(&mut s,command.card_id)?;
                    self.refresh(&mut s)?;
                    self.before_play_countermeasures(&mut s, command.card_id, command.target_id)?;
                    self.before_other_played_from_hand(&mut s, command.card_id, command.target_id)?;
                    if !s.battle.as_ref().is_some_and(|b|b.stop_further_card_actions)
                        && !self.bond_fatigue(&mut s, i)?
                    {
                    let cipher = advanced::intel(self, &s, &s.cards[i]);
                    if cipher > 0 {
                        let mut tx=Transaction::new(self,&mut s);
                        tx.cipher(command.side,cipher,command.card_id)?;
                        tx.run()?;
                    }
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::EnterPlay,
                            command.card_id,
                            Some(command.card_id),
                            None,
                            0,
                        ).method(1),
                    )?;
                    let blocked = d.has_deployment && d.kind != Kind::Order
                        && self.before_deployment(&mut s, command.card_id, command.target_id)?;
                    let callbacks = self.play_callbacks(&s, command.card_id)?;
                    if !blocked {
                        let extra = if d.has_deployment && d.kind != Kind::Order && command.target_id == 0 {
                            self.extra_deployments(&s, command.side)
                        } else { 0 };
                        for repetition in 0..=extra {
                            if repetition > 0 {
                                if let Some(battle) = s.battle.as_mut().filter(|b|
                                    b.pending_selection.is_some() || b.pending_hand.is_some())
                                {
                                    // Resume repeated deployments after their preceding choice resolves.
                                    battle.play_callbacks.extend((repetition..=extra).map(|_| DeferredPlayCallback {
                                        holder: command.card_id,
                                        played: command.card_id,
                                        on: Trigger::Deploy,
                                    }));
                                    break;
                                }
                            }
                            self.event(&mut s, Event::local(Trigger::Deploy, command.card_id,
                                Some(command.card_id), Some(command.target_id), 0).with_second_target(command.second_target_id))?;
                        }
                    }
                    self.play_reactions(&mut s, command.card_id, callbacks)?;
                    } else if s.battle.as_ref().is_some_and(|b|b.cancel_order_remove==Some(command.card_id)) && d.kind==Kind::Order {advanced::place(&mut s,command.card_id,Zone::Hand,None)?;}
                    }
                }
                ActionKind::Move => {
                    let vacant = !s.cards.iter().any(|c| c.zone == Zone::Front);
                    advanced::place(&mut s, command.card_id, Zone::Front, insertion)?;
                    self.remove_smokescreen(&mut s, command.card_id)?;
                    s.cards[i].moves -= 1;
                    if !advanced::mobile(self, &s.cards[i]) {
                        s.cards[i].attacks = 0;
                    }
                    self.refresh(&mut s)?;
                    if vacant {
                        let mut event = Event::global(Trigger::FrontlineChanged, before.active);
                        event.subject = Some(command.card_id);
                        self.event(
                            &mut s,
                            event,
                        )?;
                    }
                    // Original MoveCardToFrontline: after the move (and the frontline update inside
                    // it), the unit's own OnMoveToFrontline, then the other registered cards.
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::MoveToFrontline,
                            command.card_id,
                            Some(command.card_id),
                            None,
                            paid,
                        ),
                    )?;
                    self.event(&mut s, Event::local(Trigger::OperationCompleted, command.card_id,
                        Some(command.card_id), None, paid))?;

                }
                ActionKind::Attack => 'attack: {
                    command.target_id = self.redirect_combat_defender(&mut s, command.card_id, command.target_id)?;
                    let mut tx=Transaction::new(self,&mut s);
                    tx.execute(&[Effect::Reveal{target:Target::Source},Effect::Reveal{target:Target::Chosen}],&Context{chosen:Some(command.target_id),..Context::source(command.card_id)},0)?;tx.run()?;
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::BeforeAttack,
                            command.card_id,
                            Some(command.target_id),
                            None,
                            0,
                        ),
                    )?;
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::OtherBeforeAttack,
                            command.card_id,
                            Some(command.card_id),
                            Some(command.target_id),
                            0,
                        ),
                    )?;
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::BeforeDefend,
                            command.target_id,
                            Some(command.card_id),
                            None,
                            0,
                        ),
                    )?;
                    // AttackCard removes smoke after before-attack callbacks and before
                    // calculating damage, so smoke-loss buffs affect this strike.
                    self.remove_smokescreen(&mut s,command.card_id)?;
                    let j = index(&s, command.target_id)?;
                    if !s.cards[i].board() || s.cards[i].defense <= 0 {
                        break 'attack;
                    }
                    if !s.cards[j].board() || s.cards[j].defense <= 0
                        || s.battle.as_ref().is_some_and(|battle| battle.stop_further_card_actions)
                    {
                        self.spend_attack(&mut s.cards[i]);
                        self.event(&mut s, Event::local(
                            Trigger::AttackStopped, command.card_id, None, None, 0,
                        ))?;
                        break 'attack;
                    }
                    let preview = self.combat_preview_inner(&s, command.card_id, command.target_id, false)?;
                    let against_unit = self.defs[&s.cards[j].definition].kind != Kind::Hq;
                    let attack_damage = self.friendly_fire_attack(&mut s, command.card_id, command.target_id,
                        preview.damage_to_defender, preview.attacker_dies)?;
                    let ((attack_target, mut attack), (retaliation_target, retaliation)) = {
                        let mut tx = Transaction::new(self, &mut s);
                        (tx.route_damage(command.card_id, command.target_id, attack_damage)?,
                         tx.route_damage(command.target_id, command.card_id, preview.damage_to_attacker)?)
                    };
                    let attack_redirected = attack_target != command.target_id;
                    let retaliation_redirected = retaliation_target != command.card_id;
                    let mut excess = 0;
                    let defending_side = s.cards[j].side;
                    let attacker = &s.cards[i];
                    let has_excess = attacker.script.as_ref().is_some_and(|script| script.temp_excess_damage)
                        || (!attacker.suppressed() && d.combat.as_ref().is_some_and(|combat| combat.excess_damage));
                    if against_unit && !attack_redirected && has_excess && attack > s.cards[j].defense
                    {
                        excess = attack - s.cards[j].defense;
                        attack = s.cards[j].defense;
                    }
                    let shock_attack = advanced::shock(self, &s.cards[i]) && against_unit;
                    if shock_attack
                        && !d.combat.as_ref().is_some_and(|m|m.cannot_lose_shock) {
                        let script=s.cards[i].script.get_or_insert_with(CardScript::default);
                        script.shock_spent=true;
                        script.granted_shock=false;
                        self.event(&mut s,Event::local(Trigger::AbilitiesChanged,command.card_id,Some(command.card_id),None,0))?;
                    }
                    if let Some(b) = s.battle.as_mut() {
                        if !b.attacked_this_turn.contains(&command.target_id) {
                            b.attacked_this_turn.push(command.target_id);
                        }
                    }
                    let damaged = index(&s, attack_target)?;
                    let counter_damaged = index(&s, retaliation_target)?;
                    s.cards[damaged].defense -= attack;
                    if self.defs[&s.cards[damaged].definition].kind == Kind::Hq {
                        if let Some(b)=s.battle.as_mut() { b.history.record_hq_damage(s.turn,s.cards[damaged].side,attack); }
                    }
                    s.cards[counter_damaged].defense -= retaliation;
                    let lethal = |card: &Card| advanced::has_lethal(self, card);
                    let lethal_to_defender = attack > 0 && against_unit && !attack_redirected
                        && lethal(&s.cards[i]) && !advanced::has_damage_floor(self, &s.cards[j]);
                    let lethal_to_attacker = retaliation > 0 && !retaliation_redirected
                        && lethal(&s.cards[j]) && !advanced::has_damage_floor(self, &s.cards[i]);
                    self.spend_attack(&mut s.cards[i]);
                    let mut tx = Transaction::new(self, &mut s);
                    let mut killers = BTreeMap::new();
                    for (dealer, recipient, amount, counter, redirected) in [
                        (command.card_id, attack_target, attack, false, attack_redirected),
                        (command.target_id, retaliation_target, retaliation, true, retaliation_redirected),
                    ] {
                        if amount <= 0 { continue; }
                        let mut damage = Event::local(Trigger::Damage, dealer, Some(recipient), None, amount);
                        let mut damaged = Event::local(Trigger::Damaged, recipient, Some(dealer), None, amount);
                        if !redirected {
                            damage = damage.damage(counter);
                            damaged = damaged.damage(counter);
                            killers.insert(recipient, dealer);
                        }
                        tx.events.push_back(damage);
                        tx.events.push_back(damaged);
                    }
                    tx.reactions()?;
                    for (i, lethal) in [(i, lethal_to_attacker), (j, lethal_to_defender)] {
                        if lethal && tx.state.cards[i].board() {
                            tx.state.cards[i].defense = tx.state.cards[i].defense.min(0);
                        }
                    }
                    tx.deaths_mapped(command.card_id, &killers, &[command.target_id, command.card_id])?;
                    tx.run()?;
                    if excess > 0 {
                        let headquarters = s.cards.iter().find(|card|
                            card.side == defending_side && self.defs[&card.definition].kind == Kind::Hq)
                            .map(|card| card.id);
                        if let Some(hq) = headquarters {
                            let mut tx = Transaction::new(self, &mut s);
                            tx.execute(&[Effect::Damage {target: Target::Id {value: Box::new(Number::Constant(hq))},
                                amount: Number::Constant(excess)}], &Context::source(command.card_id), 0)?;
                            tx.run()?;
                        }
                    }
                    if against_unit {
                        for (survivor, opponent) in [(command.card_id, command.target_id),
                                                    (command.target_id, command.card_id)] {
                            let unit = &s.cards[index(&s, survivor)?];
                            if unit.board() && unit.defense > 0 {
                                self.event(&mut s, Event::local(Trigger::SurvivedCombat, survivor,
                                    Some(opponent), None, 0))?;
                                self.event(&mut s, Event::local(Trigger::OtherSurvivedCombat, survivor,
                                    Some(survivor), Some(opponent), 0))?;
                            }
                        }
                    }
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::AfterAttack,
                            command.card_id,
                            Some(command.target_id),
                            None,
                            i32::from(shock_attack),
                        ),
                    )?;
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::AfterDefend,
                            command.target_id,
                            Some(command.card_id),
                            None,
                            0,
                        ),
                    )?;
                    self.event(
                        &mut s,
                        Event::local(
                            Trigger::OtherAfterAttack,
                            command.card_id,
                            Some(command.card_id),
                            Some(command.target_id),
                            0,
                        ),
                    )?;
                    self.event(&mut s, Event::local(Trigger::OperationCompleted, command.card_id,
                        Some(command.card_id), Some(command.target_id), paid))?;
                }
                _ => {}
            }
            self.refresh(&mut s)?;
            self.finish(&mut s)?;
        }
        self.settle_auto_play(&mut s)?;
        s.revision = s.revision.checked_add(1).ok_or("Revision overflow")?;
        Ok(s)
    }
    /// 从联机起始数据重建的状态进入对局：校验、初始化战斗扩展状态、刷新并执行开局脚本（一次）。
    pub fn bootstrap(&self, mut state: State) -> Result<State> {
        self.validate(&state)?;
        if state.battle.is_none() {
            advanced::initialize(&mut state);
        }
        self.initialize_auto_play_queue(&mut state);
        if state.turn == 1 && state.revision == 0 {
            Self::record_starting_decks(&mut state);
        }
        self.refresh(&mut state)?;
        self.start_game_once(&mut state)?;
        Ok(state)
    }
    fn friendly_fire_attack(&self, state: &mut State, attacker: i32, defender: i32,
        original_damage: i32, ambush_kills_attacker: bool) -> Result<i32> {
        let attacker_card = &state.cards[index(state, attacker)?];
        let defender_card = &state.cards[index(state, defender)?];
        let side = attacker_card.side;
        if self.countermeasures_blocked(state) { return Ok(original_damage); }
        // The post-calculation damage hook walks registered cards and stops
        // after the first matching Friendly Fire. Other hooks may use activation order.
        let counter = state.cards.iter().find(|card| {
            card.side != side && card.zone == Zone::Hand && !card.suppressed()
                && card.script.as_ref().is_some_and(|script| script.gotcha_activated > 0)
                && self.defs[&card.definition].combat.as_ref()
                    .is_some_and(|rules| rules.redirects_enemy_attack_damage)
        });
        let Some(counter) = counter.map(|card| card.id) else { return Ok(original_damage); };
        let attack_stopped = ambush_kills_attacker && crate::advanced::has_ambush(self, defender_card)
            && !state.battle.as_ref().is_some_and(|battle| battle.attacked_this_turn.contains(&defender));
        let amount = if attack_stopped { 0 } else {
            self.damage_amount_vs(state, attacker_card, attacker_card.attack, defender_card, true, true)?
        };
        let ctx = Context { subject: Some(attacker), ..Context::source(counter) };
        let mut tx = Transaction::new(self, state);
        tx.execute(&[Effect::TriggerCountermeasure { target: Target::Source, stop_further_actions: false,
            skip_discarding_order: false, instigator: Some(Target::Subject) }], &ctx, 0)?;
        let candidates = tx.state.cards.iter().filter(|card| card.id != attacker && card.side == side
            && card.board() && card.defense > 0 && self.can_be_buffed(card)).map(|card| card.id).collect::<Vec<_>>();
        if amount > 0 {
            if let Some(target) = tx.choose_card(&candidates)? {
                tx.execute(&[Effect::Damage { target: Target::Id { value: Box::new(Number::Constant(target)) },
                    amount: Number::Constant(amount) }], &ctx, 0)?;
                tx.run()?;
                return Ok(0);
            }
        }
        tx.run()?;
        Ok(original_damage)
    }
    fn spend_attack(&self, card: &mut Card) {
        card.attacks = (card.attacks - 1).max(0);
        card.script.get_or_insert_with(CardScript::default).attacks_made += 1;
        if !advanced::mobile(self, card) {
            card.moves = 0;
        }
    }
    pub fn begin(&self, before: &State, revision: i32, draw: bool) -> Result<State> {
        if before.revision != revision || before.outcome.is_some() {
            return Err("Invalid pending turn".into());
        }
        self.validate(before)?;
        let mut s = before.clone();
        if let Some(battle) = s.battle.as_mut() {
            battle.empty_hand_selection = None;
        }
        self.start(&mut s, draw)?;
        self.settle_auto_play(&mut s)?;
        s.revision = s.revision.checked_add(1).ok_or("Revision overflow")?;
        Ok(s)
    }
    fn settle_auto_play(&self, state: &mut State) -> Result<()> {
        self.initialize_auto_play_queue(state);
        for _ in 0..256 {
            if state.outcome.is_some() || state.battle.as_ref().is_some_and(|battle| battle.pending_selection.is_some()) {
                return Ok(());
            }
            let Some(queue) = state.battle.as_ref().and_then(|battle| battle.auto_play_queue.as_ref())
            else { return Ok(()); };
            // The forced draws from RESISTANCE finish before an omen opens its weather offer.
            let next = queue.iter().position(|id| state.cards.iter().find(|card| card.id == *id)
                .is_none_or(|card| !is_forecast_card(&card.definition))).unwrap_or(0);
            let Some(id) = queue.get(next).copied() else { return Ok(()); };
            let hand_card = state.cards.iter().find(|card| card.id == id && card.zone == Zone::Hand);
            let forecast = hand_card.is_some_and(|card| is_forecast_card(&card.definition));
            // A forced order drawn by a unit resolves before its hand-target answer.
            // Forecast still needs an empty choice slot of its own.
            if forecast && state.battle.as_ref().is_some_and(|battle| battle.pending_hand.is_some()) {
                return Ok(());
            }
            state.battle.as_mut().unwrap().auto_play_queue.as_mut().unwrap().remove(next);
            if hand_card.is_none() {
                continue;
            }
            advanced::place(state, id, Zone::Discard, None)?;
            let i = index(state, id)?;
            state.cards[i].script.get_or_insert_with(CardScript::default)
                .memory.insert("enter_play_turn".into(), state.turn);
            if let Some(battle) = state.battle.as_mut() {
                battle.stop_further_card_actions = false;
            }
            // CardPlayedFromHand runs only the selector's own effect for these forecast cards.
            if forecast {
                self.event(state, Event::local(Trigger::Deploy, id, Some(id), None, 0))?;
                self.finish(state)?;
                continue;
            }
            self.before_play_countermeasures(state, id, 0)?;
            self.before_other_played_from_hand(state, id, 0)?;
            if state.outcome.is_some() || state.battle.as_ref().is_some_and(|battle| battle.stop_further_card_actions) {
                continue;
            }
            let callbacks = self.play_callbacks(state, id)?;
            self.event(state, Event::local(Trigger::Deploy, id, Some(id), None, 0))?;
            self.play_reactions(state, id, callbacks)?;
            self.finish(state)?;
        }
        Err("Automatic play budget exhausted".into())
    }

    fn initialize_auto_play_queue(&self, state: &mut State) {
        if let Some(battle) = state.battle.as_mut() {
            battle.auto_play_queue.get_or_insert_with(|| state.cards.iter()
                .filter(|card| card.zone == Zone::Hand && self.defs[&card.definition]
                    .combat.as_ref().is_some_and(|rules| rules.auto_play))
                .map(|card| card.id).collect());
        }
    }

    fn queue_auto_play(&self, state: &mut State, id: i32) -> Result<()> {
        let card = &state.cards[index(state, id)?];
        if card.zone == Zone::Hand && self.defs[&card.definition].combat.as_ref()
            .is_some_and(|rules| rules.auto_play)
        {
            self.initialize_auto_play_queue(state);
            if let Some(queue) = state.battle.as_mut().and_then(|battle| battle.auto_play_queue.as_mut()) {
                if !queue.contains(&id) {
                    queue.push_back(id);
                }
            }
        }
        Ok(())
    }

    fn start(&self, s: &mut State, draw: bool) -> Result<()> {
        self.initialize_auto_play_queue(s);
        if self.defs.contains_key("card_unit_asahikawa_regiment") {
            let mut defenses = [0, 0];
            for card in s.cards.iter().filter(|card| self.defs[&card.definition].kind == Kind::Hq && card.board()) {
                defenses[card.side.index()] = card.defense;
            }
            if let Some(battle) = s.battle.as_mut() { battle.starting_hq_defense = Some(defenses); }
        }
        if let Some(b) = s.battle.as_mut() {
            b.history.begin_turn(s.turn);
            if b.spawn_turn != s.turn {b.spawn_turn = s.turn;b.spawn_count = 0;}
            b.attacked_this_turn.clear();
            b.entered_this_turn.clear();
        }
        let unpinned=s.cards.iter().filter(|c|c.script.as_ref().is_some_and(|m|m.pinned_turns==1)).map(|c|c.id).collect::<Vec<_>>();
        for c in &mut s.cards {
            if let Some(m) = c.script.as_mut() {
                m.pinned_turns = (m.pinned_turns - 1).max(0);
                m.attacks_made=0;
                if c.side == s.active && m.gotcha_activated > 0 {
                    m.gotcha_activated = 0;
                    m.memory.remove("kreditsPayed");
                }
            }
            if c.side == s.active && c.board() && self.defs[&c.definition].kind != Kind::Hq {
                c.moves = 1;
                c.attacks = advanced::operations(self, c);
            }
        }
        for id in unpinned {self.event(s,Event::local(Trigger::OtherUnpinned,id,Some(id),None,0))?;}
        let bond_factions = s.cards.iter().filter(|card| {
            let def = &self.defs[&card.definition];
            card.side == s.active && card.board() && !matches!(def.kind, Kind::Hq | Kind::Order)
                && !(!card.suppressed() && def.combat.as_ref().is_some_and(|m| m.covert)
                    && !card.script.as_ref().is_some_and(|m| m.covert_revealed))
        }).filter_map(|card| advanced::faction(self, card).map(str::to_owned)).collect();
        if let Some(battle) = s.battle.as_mut() {
            battle.bond_factions = bond_factions;
        }
        let p = &mut s.players[s.active.index()];
        if p.max_kredits < NATURAL_KREDIT_SLOTS
            && !s.battle.as_ref().is_some_and(|b|b.restricted(s.active,GameplayRestriction::NoStartSlot))
        {
            p.max_kredits += 1;
        }
        p.kredits = p.max_kredits;
        self.event(s,Event::global(Trigger::BeforeStartTurn,s.active))?;
        if draw && !s.battle.as_ref().is_some_and(|b|b.restricted(s.active,GameplayRestriction::NoStartDraw)) {
            if let Some(id) = self.draw(s, s.active, true)? {
                self.event(s, Event::local(Trigger::Drawn, id, Some(id), None, 1))?;
                self.event(s, Event::local(Trigger::OtherDrawn, id, Some(id), None, 1))?;
                self.queue_auto_play(s, id)?;
            }
        }
        let growing: Vec<_> = s.cards.iter()
            .filter(|c| c.side == s.active && c.board() && c.defense > 0 && advanced::mobilized(self, c))
            .map(|c| c.id).collect();
        for id in growing {
            let mut tx = Transaction::new(self, s);
            tx.execute(&[
                Effect::NativeStat { target: Target::Source, stat: Stat::Attack, amount: Number::Constant(1) },
                Effect::NativeStat { target: Target::Source, stat: Stat::Defense, amount: Number::Constant(1) },
            ], &Context::source(id), 0)?;
            tx.run()?;
        }
        self.event(s, Event::global(Trigger::StartTurn, s.active))?;
        let delayed = if let Some(b) = s.battle.as_mut() {
            let pending = std::mem::take(&mut b.delayed);
            let (due, later): (Vec<_>, Vec<_>) = pending.into_iter().partition(|e| e.due <= s.turn);
            b.delayed = later;
            due
        } else {
            vec![]
        };
        for entry in delayed {
            let mut tx = Transaction::new(self, s);
            tx.execute(&entry.effects, &Context::source(entry.source), 0)?;
            tx.run()?;
        }
        self.refresh(s)
    }
    fn bond_fatigue(&self, state: &mut State, played: usize) -> Result<bool> {
        let card = &state.cards[played];
        let has_bond = advanced::has_bond(self, card);
        let matched = advanced::faction(self, card).is_some_and(|faction| {
            state.battle.as_ref().is_some_and(|battle| battle.bond_factions.contains(faction))
        });
        if has_bond && !matched {
            let owner = card.side;
            self.apply_fatigue(state, owner)?;
        }
        Ok(state.outcome.is_some())
    }

    fn apply_fatigue(&self, state: &mut State, side: Side) -> Result<()> {
        let player = &mut state.players[side.index()];
        player.fatigue += 1;
        let hq = state.cards.iter_mut().find(|card| {
            card.side == side && self.defs[&card.definition].kind == Kind::Hq
        }).ok_or("Missing HQ")?;
        hq.defense -= player.fatigue;
        if let Some(battle) = state.battle.as_mut() {
            battle.history.record_hq_damage(state.turn, side, player.fatigue);
        }
        self.finish(state)
    }

    fn hand_full(&self, state: &State, side: Side) -> bool {
        state.cards.iter().filter(|card| card.side == side && card.zone == Zone::Hand
            && !self.defs[&card.definition].tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| tag == "autoplay"))
        ).count() >= 9
    }

    /// Draw the top card. `Some(id)` only when it entered the hand: a fatigue draw or a
    /// card discarded because the hand was full has no drawn-card hooks (DrawTopCardFromDeck).
    fn draw(&self, s: &mut State, side: Side, notify_deck_change: bool) -> Result<Option<i32>> {
        if s.players[side.index()].deck.is_empty() {
            self.apply_fatigue(s, side)?;
            return Ok(None);
        }
        let id = s.players[side.index()].deck.remove(0);
        if notify_deck_change {
            self.event(s, Event::global(Trigger::DeckChanged, side))?;
        }
        let full = self.hand_full(s, side);
        advanced::place(s, id, if full { Zone::Discard } else { Zone::Hand }, None)?;
        Ok(if full { None } else { Some(id) })
    }
    fn finish(&self, s: &mut State) -> Result<()> {
        let dead = |side| {
            s.cards
                .iter()
                .find(|c| c.side == side && self.defs[&c.definition].kind == Kind::Hq)
                .map(|c| c.defense <= 0)
                .ok_or("Missing HQ".to_string())
        };
        s.outcome = s.battle.as_ref().and_then(|b|b.forced_outcome.clone()).or(match (dead(Side::Left)?, dead(Side::Right)?) {
            (true, true) => Some("draw".into()),
            (true, false) => Some("right".into()),
            (false, true) => Some("left".into()),
            _ => None,
        });
        if s.outcome.is_some() && !s.battle.as_ref().is_some_and(|b|b.end_game_ran) && self.defs.values().any(|d|d.effects.as_ref().is_some_and(|bs|bs.iter().any(|b|b.on==Trigger::EndGame))) {
            if s.battle.is_none(){advanced::initialize(s);}
            s.battle.as_mut().unwrap().end_game_ran=true;
            self.event(s,Event::global(Trigger::EndGame,s.active))?;
        }
        Ok(())
    }
    fn refresh(&self, s: &mut State) -> Result<()> {
        let mut events = VecDeque::new();
        self.refresh_auras(s, &mut events)?;
        if events.is_empty() {
            return Ok(());
        }
        let mut tx = Transaction::new(self, s);
        tx.events = events;
        tx.run()
    }

    fn refresh_auras(&self, s: &mut State, events: &mut VecDeque<Event>) -> Result<()> {
        let mut undamaged_attack = BTreeMap::new();
        for card in &mut s.cards {
            if !self.defs[&card.definition].combat.as_ref().is_some_and(|combat| combat.undamaged_fury) {
                continue;
            }
            let active = card.board() && !card.suppressed() && card.defense > 0
                && card.defense >= advanced::max_defense(self, card);
            let script = card.script.get_or_insert_with(CardScript::default);
            if active != script.undamaged_fury_active {
                if active && card.attacks > 0 { card.attacks = (card.attacks + 1).min(2 - script.attacks_made.min(2)); }
                if !active { card.attacks = card.attacks.min(1 - script.attacks_made.min(1)); }
                script.undamaged_fury_active = active;
            }
            if active { undamaged_attack.insert(card.id, 2); }
        }
        if undamaged_attack.is_empty() && !self.defs.values().any(|d| d.auras.is_some()
            || d.combat.as_ref().is_some_and(|rules| rules.guard_blitz_with_three_units)) && !s.cards.iter().any(|c|
            c.script.as_ref().is_some_and(|m| m.aura_attack != 0 || !m.attack_givers.is_empty()
                || m.pincer_stat.is_some() || m.pincer_armor != 0 || m.aura_operation != 0
                || m.pincer_ambush || m.aura_blitz || m.aura_guard || m.abilities.iter().any(|ability| ability.key == "support_column"))) {
            return Ok(());
        }
        let mut ground_protection = BTreeSet::new();
        let mut grants = undamaged_attack;
        let mut aura_attack_givers = BTreeMap::<i32, BTreeMap<i32, i32>>::new();
        let mut blitz = BTreeSet::new();
        let mut guard = BTreeSet::new();
        let mut mobile = BTreeSet::new();
        let mut operation = BTreeMap::<i32, i32>::new();
        let mut armor = BTreeMap::<i32, i32>::new();
        let mut ambush = BTreeSet::new();
        let mut lethal = BTreeSet::new();
        let mut unrestricted_hq_attack = BTreeSet::new();
        let mut free_operations = BTreeSet::new();
        for c in &mut s.cards {
            if let Some(m) = c.script.as_mut() {
                c.attack = c.attack.checked_sub(m.aura_attack).ok_or("Aura overflow")?;
                m.aura_attack = 0;
                if !m.attack_givers.is_empty() {
                    *grants.entry(c.id).or_default() += m.attack_givers.values().sum::<i32>();
                }
            }
        }
        let sources = s
            .cards
            .iter()
            .filter(|c| c.board() && c.defense > 0 && !c.suppressed())
            .map(|c| c.id)
            .collect::<Vec<_>>();
        let mut tx = Transaction::new(self, s);
        for id in sources {
            let source = &tx.state.cards[index(tx.state, id)?];
            if let (Some(partner), Some((_, stat, amount))) = (active_pincer_partner(tx.state, source),
                source.script.as_ref().and_then(|m| m.pincer_stat)) {
                for member in [id, partner] {
                    match stat {
                        PairStat::Attack => *grants.entry(member).or_default() += amount,
                        PairStat::Operation => *operation.entry(member).or_default() += amount,
                        PairStat::Armor => *armor.entry(member).or_default() += amount,
                        PairStat::Ambush => { ambush.insert(member); }
                        PairStat::Blitz => { blitz.insert(member); }
                        PairStat::Lethal => { lethal.insert(member); }
                        PairStat::Link | PairStat::ReturnToDeck | PairStat::TargetFee | PairStat::RedirectDamage => {}
                    }
                }
            }
            if advanced::guard_blitz_with_three_units(self, tx.state, source) {
                guard.insert(id);
                blitz.insert(id);
            }
            if self.def(source)?.combat.as_ref().is_some_and(|rules| rules.free_operations_after_exile)
                && tx.state.battle.as_ref().is_some_and(|battle| battle.history.played.iter().any(|play|
                    play.side == source.side && play.turn == tx.state.turn && play.tags.iter().any(|tag| tag == "exile")))
            {
                blitz.insert(id);
                free_operations.insert(id);
            }
            if self.def(source)?.combat.as_ref().is_some_and(|rules| rules.free_operations_after_weather)
                && tx.state.battle.as_ref().is_some_and(|battle| battle.history.played.iter().any(|play|
                    play.turn == tx.state.turn && play.tags.iter().any(|tag| matches!(tag.as_str(), "subtype.sunny" | "subtype.rain"))))
            {
                blitz.insert(id);
                free_operations.insert(id);
            }
            let support_columns: Vec<_> = source.script.iter().flat_map(|script| &script.abilities)
                .filter(|ability| ability.key == "support_column")
                .map(|ability| ability.giver).collect();
            if !support_columns.is_empty() {
                for adjacent in advanced::adjacent(tx.state, id)? {
                    let unit = &tx.state.cards[index(tx.state, adjacent)?];
                    if matches!(self.def(unit)?.kind, Kind::Infantry | Kind::Tank | Kind::Artillery)
                        && self.can_be_buffed(unit)
                    {
                        let amount = support_columns.len() as i32;
                        *grants.entry(adjacent).or_default() += amount;
                        *operation.entry(adjacent).or_default() -= amount;
                        let givers = aura_attack_givers.entry(adjacent).or_default();
                        for &giver in &support_columns {
                            *givers.entry(giver).or_default() += 1;
                        }
                    }
                }
            }
            let auras = self.def(source)?.auras.clone().unwrap_or_default();
            let veteran = source.script.as_ref().is_some_and(|script| script.veteran_definition.is_some());
            let source_attack = source.attack;
            let ctx = Context::source(id);
            for aura in auras {
                if let Some(condition) = &aura.condition {
                    if !tx.condition(condition, &ctx, 0)? { continue; }
                }
                if (aura.veteran_only && !veteran)
                    || aura.source_min_attack.is_some_and(|minimum| source_attack < minimum) { continue; }
                if aura.source_in_front && tx.state.cards[index(tx.state, id)?].zone != Zone::Front {
                    continue;
                }
                let fixed_amount = (!aura.attack_per_target).then(|| tx.number(&aura.attack, &ctx, 0)).transpose()?;
                for target in tx.targets(&aura.target, &ctx, false)? {
                    let amount = match fixed_amount {
                        Some(amount) => amount,
                        None => tx.number(&aura.attack, &Context { bound: Some(target), ..ctx.clone() }, 0)?,
                    };
                    if !(-100000..=100000).contains(&amount) { return Err("Invalid aura amount".into()); }
                    *grants.entry(target).or_default() += amount;
                    if aura.triggers_attack_gain && amount > 0 {
                        *aura_attack_givers.entry(target).or_default().entry(id).or_default() += amount;
                    }
                    if aura.protects_against_ground { ground_protection.insert(target); }
                    if aura.blitz { blitz.insert(target); }
                    if aura.mobile { mobile.insert(target); }
                    *operation.entry(target).or_default() += aura.operation;
                    *armor.entry(target).or_default() += aura.armor;
                    if aura.allow_hq_attack { unrestricted_hq_attack.insert(target); }
                }
            }
        }
        for (id, amount) in grants {
            let i = index(tx.state, id)?;
            let c = &mut tx.state.cards[i];
            let attack = c.attack.checked_add(amount).ok_or("Aura overflow")?.max(0);
            c.script.get_or_insert_with(CardScript::default).aura_attack = attack - c.attack;
            c.attack = attack;
        }
        let mut new_gains = VecDeque::new();
        for c in &mut tx.state.cards {
            let givers = aura_attack_givers.remove(&c.id).unwrap_or_default();
            if !givers.is_empty() || c.script.as_ref().is_some_and(|script| !script.aura_attack_givers.is_empty()) {
                let previous = &mut c.script.get_or_insert_with(CardScript::default).aura_attack_givers;
                for (&giver, &amount) in &givers {
                    let gain = amount - previous.get(&giver).copied().unwrap_or(0);
                    if gain > 0 {
                        new_gains.push_back(Event::local(Trigger::GainedAttack, c.id, Some(c.id), Some(giver), gain));
                    }
                }
                *previous = givers;
            }
            let protected = ground_protection.contains(&c.id);
            if protected || c.script.as_ref().is_some_and(|m| m.aura_protected_from_ground) {
                c.script.get_or_insert_with(CardScript::default).aura_protected_from_ground = protected;
            }
            let aura_guard = guard.contains(&c.id);
            if aura_guard || c.script.as_ref().is_some_and(|script| script.aura_guard) {
                c.script.get_or_insert_with(CardScript::default).aura_guard = aura_guard;
            }
            let pincer_lethal = lethal.contains(&c.id);
            if pincer_lethal || c.script.as_ref().is_some_and(|m| m.pincer_lethal) {
                c.script.get_or_insert_with(CardScript::default).pincer_lethal = pincer_lethal;
            }
            let pincer_ambush = ambush.contains(&c.id);
            if pincer_ambush || c.script.as_ref().is_some_and(|m| m.pincer_ambush) {
                c.script.get_or_insert_with(CardScript::default).pincer_ambush = pincer_ambush;
            }
            let pincer_armor = armor.remove(&c.id).unwrap_or(0);
            if pincer_armor != 0 || c.script.as_ref().is_some_and(|m| m.pincer_armor != 0) {
                c.script.get_or_insert_with(CardScript::default).pincer_armor = pincer_armor;
            }
            let allow_hq_attack = unrestricted_hq_attack.contains(&c.id);
            if allow_hq_attack || c.script.as_ref().is_some_and(|m| m.aura_allows_hq_attack) {
                c.script.get_or_insert_with(CardScript::default).aura_allows_hq_attack = allow_hq_attack;
            }
            let free = free_operations.contains(&c.id);
            if free || c.script.as_ref().is_some_and(|m| m.aura_free_operations) {
                c.script.get_or_insert_with(CardScript::default).aura_free_operations = free;
            }
            let aura = blitz.contains(&c.id);
            let mobile = mobile.contains(&c.id);
            let operation = operation.get(&c.id).copied().unwrap_or(0);
            if operation != 0 || c.script.as_ref().is_some_and(|m| m.aura_operation != 0) {
                c.script.get_or_insert_with(CardScript::default).aura_operation = operation;
            }
            if mobile || c.script.as_ref().is_some_and(|m| m.aura_mobile) {
                c.script.get_or_insert_with(CardScript::default).aura_mobile = mobile;
            }
            if !aura && !c.script.as_ref().is_some_and(|m| m.aura_blitz) { continue; }
            let before = advanced::has_blitz(self, c);
            c.script.get_or_insert_with(CardScript::default).aura_blitz = aura;
            let fresh = tx.state.battle.as_ref().is_some_and(|battle| battle.entered_this_turn.contains(&c.id));
            advanced::update_blitz_readiness(self, c, fresh, before);
        }
        if !new_gains.is_empty() {
            new_gains.append(events);
            *events = new_gains;
        }
        Ok(())
    }
    fn countermeasures_blocked(&self, state: &State) -> bool {
        state.cards.iter().any(|card| {
            card.board() && card.defense > 0 && !card.suppressed()
                && self.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.blocks_countermeasures)
        })
    }

    fn ordered_countermeasures(&self, s: &State, after_play: bool) -> Result<Vec<i32>> {
        use crate::countermeasure::{CountermeasureKind, CountermeasureScheduler};
        if self.countermeasures_blocked(s) { return Ok(Vec::new()); }
        let mut scheduler = CountermeasureScheduler::default();
        for card in s.cards.iter().filter(|c| c.side != s.active && c.zone == Zone::Hand) {
            let Some(order) = card.script.as_ref().map(|m| m.gotcha_activated).filter(|n| *n > 0) else {
                continue;
            };
            if !self.defs[&card.definition].combat.as_ref()
                .is_some_and(|m| m.countermeasure && m.counter_after_play == after_play)
            {
                continue;
            }
            let kind = match card.definition.as_str() {
                "card_event_ultra" => CountermeasureKind::Ultra,
                "card_event_interception" => CountermeasureKind::Interception,
                _ => CountermeasureKind::Generic,
            };
            scheduler.install(card.id, card.side.index() as u8, order, kind)
                .map_err(|error| format!("Invalid active countermeasure: {error:?}"))?;
        }
        Ok(scheduler.ordered().into_iter().map(|counter| counter.card_id).collect())
    }

    fn redirect_combat_defender(&self, state: &mut State, attacker: i32, defender: i32) -> Result<i32> {
        let holders = self.ordered_countermeasures(state, false)?;
        let mut tx = Transaction::new(self, state);
        for holder in holders {
            let event = Event::local(Trigger::AttackSwitchTarget, holder, Some(attacker), Some(defender), 0);
            let replacement = tx.ask_event(event)?;
            if replacement > 0 {
                return Ok(replacement);
            }
        }
        Ok(defender)
    }

    fn before_deployment(&self, state: &mut State, deployed: i32, target: i32) -> Result<bool> {
        let mut holders = self.ordered_countermeasures(state, false)?;
        let mut observers: Vec<_> = state.cards.iter()
            .filter(|card| card.id != deployed && !self.defs[&card.definition].combat.as_ref()
                .is_some_and(|combat| combat.countermeasure))
            .filter(|card| self.defs[&card.definition].effects.as_ref().is_some_and(|bindings|
                bindings.iter().any(|binding| binding.on == Trigger::BeforeOtherDeployment))
                || card.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability|
                    ability.bindings.iter().any(|binding| binding.on == Trigger::BeforeOtherDeployment))))
            .map(|card| card.id)
            .collect();
        observers.sort_unstable();
        holders.extend(observers);
        let mut tx = Transaction::new(self, state);
        for holder in holders {
            let event = Event::local(Trigger::BeforeOtherDeployment, holder, Some(deployed),
                Some(target).filter(|id| *id > 0), 0);
            if tx.ask_event(event)? > 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn before_play_countermeasures(&self, state: &mut State, played: i32, target: i32) -> Result<()> {
        for holder in self.ordered_countermeasures(state, false)? {
            if state.battle.as_ref().is_some_and(|battle| battle.stop_further_card_actions) {
                break;
            }
            self.event(state, Event::local(Trigger::OtherPlayedFromHand, holder, Some(played),
                (target > 0).then_some(target), 0))?;
        }
        Ok(())
    }

    /// Capture listeners before resolving the played card's own effect:
    /// first those with an OtherPlayedFromHand binding, then those with only an
    /// OtherEnterPlay binding, each card getting both hooks in turn. Suppressed
    /// cards are skipped when their turn comes (BP_CardFunctions.CardPlayedFromHand).
    fn before_other_played_from_hand(&self, state: &mut State, played: i32, target: i32) -> Result<()> {
        let mut holders: Vec<_> = state.cards.iter().filter(|card| {
            let definition = &self.defs[&card.definition];
            card.id != played && !definition.combat.as_ref().is_some_and(|rules| rules.counter_after_play)
                && (definition.effects.as_ref().is_some_and(|bindings|
                    bindings.iter().any(|binding| binding.on == Trigger::BeforeOtherPlayedFromHand))
                    || card.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability|
                        ability.bindings.iter().any(|binding| binding.on == Trigger::BeforeOtherPlayedFromHand))))
        }).map(|card| card.id).collect();
        holders.sort_unstable();
        for holder in holders {
            if state.battle.as_ref().is_some_and(|battle| battle.stop_further_card_actions) {
                break;
            }
            self.event(state, Event::local(
                Trigger::BeforeOtherPlayedFromHand, holder, Some(played), (target > 0).then_some(target), 0,
            ))?;
        }
        Ok(())
    }

    fn play_callbacks(&self, s: &State, played: i32) -> Result<Vec<DeferredPlayCallback>> {
        let has = |c: &Card, t: Trigger| {
            if self.defs[&c.definition].combat.as_ref().is_some_and(|m| m.countermeasure) {
                return false;
            }
            c.script.as_ref().is_some_and(|s|s.abilities.iter().any(|a|a.bindings.iter().any(|b|b.on==t))) || self.def(c)
                .ok()
                .and_then(|d| d.effects.as_ref())
                .is_some_and(|b| b.iter().any(|x| x.on == t))
        };
        let mut first: Vec<i32> = s
            .cards
            .iter()
            .filter(|c| c.id != played && has(c, Trigger::OtherPlayedFromHand))
            .map(|c| c.id)
            .collect();
        let mut second: Vec<i32> = s
            .cards
            .iter()
            .filter(|c| c.id != played && has(c, Trigger::OtherEnterPlay) && !first.contains(&c.id))
            .map(|c| c.id)
            .collect();
        first.sort();second.sort();
        let mut after = self.ordered_countermeasures(s, true)?;
        after.extend(first.into_iter().chain(second));
        Ok(after.into_iter().flat_map(|holder|[DeferredPlayCallback{holder,played,on:Trigger::OtherPlayedFromHand},DeferredPlayCallback{holder,played,on:Trigger::OtherEnterPlay}]).collect())
    }
    fn play_reactions(&self, s: &mut State, played: i32, callbacks: Vec<DeferredPlayCallback>) -> Result<()> {
        let c=&s.cards[index(s,played)?];
        if self.def(c)?.combat.as_ref().is_some_and(|m|m.covert) && !c.script.as_ref().is_some_and(|m|m.covert_revealed) {
            self.event(s,Event::local(Trigger::OtherCovertPlayedFromHand,played,Some(played),None,0))?;
        }
        if s.battle.is_none() && callbacks.is_empty(){return Ok(());}
        if s.battle.is_none(){advanced::initialize(s);}
        s.battle.as_mut().unwrap().play_callbacks.extend(callbacks);
        self.drain_play_reactions(s, None)
    }
    fn resume_play_reactions(&self, s: &mut State, answered_selection: Option<i32>) -> Result<()> {
        if let Some(b)=s.battle.as_mut(){if !b.play_callbacks.is_empty(){b.stop_further_card_actions=false;}}
        self.drain_play_reactions(s, answered_selection)
    }
    fn extra_deployments(&self, state: &State, side: Side) -> usize {
        state.cards.iter().filter(|card| card.side == side && card.board() && card.defense > 0
            && !card.suppressed() && self.defs[&card.definition].combat.as_ref()
                .is_some_and(|rules| rules.repeat_friendly_deployment)).count()
    }

    fn drain_play_reactions(&self, s: &mut State, answered_selection: Option<i32>) -> Result<()> {
        loop {
            let Some(b)=s.battle.as_mut() else{return Ok(());};
            if b.pending_hand.is_some() { return Ok(()); }
            if let Some(prompt) = b.pending_selection.as_ref().and_then(|selection| selection.pending.prompt.as_ref()) {
                if prompt.is_effect || prompt.candidates.is_empty() { return Ok(()); }
                let Some(callback) = b.play_callbacks.first().filter(|callback| callback.played == prompt.source)
                    else { return Ok(()); };
                let holder = s.cards.iter().find(|card| card.id == callback.holder).ok_or("Missing callback holder")?;
                let played = s.cards.iter().find(|card| card.id == callback.played).ok_or("Missing played card")?;
                if played.definition != "card_event_the_rock_of_gibraltar"
                    && prompt.candidates.iter().any(|candidate| !matches!(candidate, crate::selection::Candidate::Definition(_)))
                {
                    return Ok(());
                }
                let after_play_counter = self.defs[&holder.definition].combat.as_ref()
                    .is_some_and(|rules| rules.countermeasure && rules.counter_after_play);
                // These orders omit the native wait flag and run their after-play
                // callbacks as soon as the first choice is announced.
                let runs_during_choice = match played.definition.as_str() {
                    "card_event_bpf" | "card_event_pams" | "card_event_sabotage" | "card_event_the_rock_of_gibraltar" => true,
                    "card_event_baker_street_irregulars" => answered_selection == Some(played.id),
                    _ => prompt.candidates.iter().all(|candidate| {
                        matches!(candidate, crate::selection::Candidate::Definition(id) if is_forecast_card(id))
                    }),
                };
                if !after_play_counter && !runs_during_choice { return Ok(()); }
            }
            if b.stop_further_card_actions{b.play_callbacks.clear();return Ok(());}
            if b.play_callbacks.is_empty(){return Ok(());}
            let callback=b.play_callbacks.remove(0);
            let event = if callback.on == Trigger::Deploy {
                Event::local(Trigger::Deploy, callback.holder, Some(callback.holder), Some(0), 0)
            } else {
                Event::local(callback.on, callback.holder, Some(callback.played), None, 0).method(1)
            };
            self.event(s, event)?;
        }
    }
    fn event(&self, s: &mut State, event: Event) -> Result<()> {
        let mut tx = Transaction::new(self, s);
        tx.events.push_back(event);
        tx.run()
    }
    fn remove_smokescreen(&self,s:&mut State,id:i32)->Result<()> {
        let mut tx=Transaction::new(self,s);
        tx.lose_smoke(id)?;
        tx.run()
    }
    fn alpine_entry(&self, s: &mut State, id:i32) -> Result<()> {
        let c=&s.cards[index(s,id)?];
        if !c.board() || c.suppressed() || c.defense<=0 || !advanced::alpine(self,s,c) {return Ok(());}
        let count=s.cards.iter().filter(|other| other.id!=id && other.side==c.side && other.board() && other.defense>0 && advanced::alpine(self,s,other)).count() as i32;
        let mut tx=Transaction::new(self,s);
        tx.execute(&[Effect::NativeStat{target:Target::Source,stat:Stat::Attack,amount:Number::Constant(count)},Effect::NativeStat{target:Target::Source,stat:Stat::Defense,amount:Number::Constant(count)}],&Context::source(id),0)?;
        tx.run()
    }
}
pub(crate) fn active_pincer_partner(state: &State, source: &Card) -> Option<i32> {
    let script = source.script.as_ref()?;
    let partner = script.pincer_stat.map(|(partner, _, _)| partner).or(script.pin_protection_partner)?;
    if !source.board() || source.defense <= 0 || source.suppressed() { return None; }
    state.cards.iter().find(|card| card.id == partner && card.side == source.side
        && card.board() && card.defense > 0 && !card.suppressed()).map(|card| card.id)
}

fn capture_destination(state: &State, card: &Card, side: Side) -> Option<Zone> {
    if !card.board() || card.side == side || card.defense <= 0 { return None; }
    if card.zone == Zone::Front && !state.cards.iter().any(|other| other.id != card.id && other.zone == Zone::Front) {
        return Some(Zone::Front);
    }
    (state.cards.iter().filter(|other| other.zone == Zone::Support && other.side == side).count() < 5)
        .then_some(Zone::Support)
}

fn original_owner(card: &Card) -> Side {
    card.script.as_ref().and_then(|script| script.original_owner).unwrap_or(card.side)
}

fn index(s: &State, id: i32) -> Result<usize> {
    s.cards
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| format!("Unknown card id {id}"))
}

// BP_CardFunctions.GetNewLocationNumbers interleaves retreating units with the
// existing support line, including its HQ. Units beyond these slots go to hand.
fn retreat_positions(support: usize, retreating: usize) -> &'static [i32] {
    match (support, retreating) {
        (1, 1) => &[1],
        (1, 2) => &[0, 2],
        (1, 3) => &[0, 2, 3],
        (1, 4..) => &[0, 1, 3, 4],
        (2, 1) => &[1],
        (2, 2) => &[1, 3],
        (2, 3..=4) => &[0, 2, 4],
        (2, 5) => &[0, 1, 3],
        (3, 1) => &[2],
        (3, 2..=3) => &[1, 3],
        (3, 4..) => &[0, 2],
        (4, 1..=2) => &[2],
        (4, 3..=4) => &[1],
        (4, 5) => &[0],
        _ => &[],
    }
}
fn native_location(c:&Card)->i32 {match c.zone {Zone::Deck=>if c.side==Side::Left {1}else{2},Zone::Hand=>if c.side==Side::Left {3}else{4},Zone::Support=>if c.side==Side::Left {5}else{6},Zone::Front=>7,Zone::Discard=>8}}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DestructionBinding {
    Intrinsic,
    GrantedBy(i32),
}

#[derive(Clone)]
struct Event {
    kind: Trigger,
    source: i32,
    subject: Option<i32>,
    chosen: Option<i32>,
    second_chosen: Option<i32>,
    amount: i32,
    side: Option<Side>,
    dying: Vec<i32>,
    /// Internal continuation after destruction callbacks, before OnAfterDestroyed.
    settle_killer: Option<i32>,
    ticket:Option<u64>,
    repeated:bool,
    destruction_binding: Option<DestructionBinding>,
    method:i32,
    old_location:i32,
    new_location:i32,
    move_reason:i32,
    combat_damage:bool,
    counter_damage:bool,
}
impl Event {
    fn with_second_target(mut self, id: i32) -> Self {
        self.second_chosen = (id > 0).then_some(id);
        self
    }
    fn damage(mut self,counter:bool)->Self {self.combat_damage=true;self.counter_damage=counter;self}
    fn method(mut self,value:i32)->Self {self.method=value;self}
    fn movement(mut self,old:i32,new:i32,reason:i32)->Self {self.old_location=old;self.new_location=new;self.move_reason=reason;self}

    fn global(kind: Trigger, side: Side) -> Self {
        Self {
            kind,
            source: 0,
            subject: None,
            chosen: None,
            second_chosen: None,
            amount: 0,
            side: Some(side),
            dying: vec![],
            settle_killer: None,
            ticket:None,
            repeated:false,
            destruction_binding: None,
            method:0,old_location:0,new_location:0,move_reason:0,combat_damage:false,counter_damage:false,
        }
    }
    fn local(
        kind: Trigger,
        source: i32,
        subject: Option<i32>,
        chosen: Option<i32>,
        amount: i32,
    ) -> Self {
        Self {
            kind,
            source,
            subject,
            chosen,
            second_chosen: None,
            amount,
            side: None,
            dying: vec![],
            settle_killer: None,
            ticket:None,
            repeated:false,
            destruction_binding: None,
            method:0,old_location:0,new_location:0,move_reason:0,combat_damage:false,counter_damage:false,
        }
    }
}
type Context=EffectContext;
impl Context {
    fn source(source: i32) -> Self {
        Self {
            source,
            instigator: Some(source),
            giver:None,
            selected_definition:None,
            repeated:false,
            method:0,old_location:0,new_location:0,move_reason:0,combat_damage:false,counter_damage:false,
            dying:vec![],
            subject: None,
            chosen: None,
            second_chosen: None,
            bound: None,
            created: None,
            created_all: vec![],
            saved: vec![],
            amount: 0,
            event_side: None,
            source_side_override: None,
        }
    }
}
fn first_selected(core: &Core, state: &State, query: &Query, ctx: &Context) -> Result<Vec<i32>> {
    let mut ids = select(core, state, query, ctx)?;
    if !query.registration_order {
        ids.sort_by_key(|id| {
            let card = &state.cards[index(state, *id).unwrap()];
            let position = if card.zone == Zone::Deck {
                state.players[card.side.index()].deck.iter().position(|entry| entry == id).unwrap_or(usize::MAX)
            } else {
                advanced::position(state, *id).max(0) as usize
            };
            (card.side.index(), position)
        });
    }
    ids.truncate(1);
    Ok(ids)
}
fn replacement_candidates<'a>(core: &Core, card: &Card, replacement: &'a StaticReplacement) -> impl Iterator<Item = &'a String> {
    let faction = replacement.faction.as_deref().or_else(|| advanced::faction(core, card)).map(str::to_owned);
    let cost = advanced::base_cost(core, card).saturating_add(replacement.cost_delta);
    replacement.pool.iter().filter(move |id| core.defs.get(*id).is_some_and(|definition| {
        definition.cost == cost && definition.faction == faction
    })).collect::<Vec<_>>().into_iter()
}

fn is_forecast_card(definition: &str) -> bool {
    matches!(definition, "card_event_sunny1_blue_sky" | "card_event_rain1_mist" | "card_event_storm1_gale")
}

fn select(core: &Core, state: &State, q: &Query, ctx: &Context) -> Result<Vec<i32>> {
    let any_of = if q.any_of.is_empty() {
        None
    } else {
        let mut allowed = BTreeSet::new();
        for branch in &q.any_of { allowed.extend(select(core, state, branch, ctx)?); }
        Some(allowed)
    };
    let side = ctx.source_side_override.unwrap_or(state.cards[index(state, ctx.source)?].side);
    if q.friendly_frontline_required {
        if !state.cards.iter().any(|card| card.zone == Zone::Front && card.side == side) {
            return Ok(vec![]);
        }
    }
    if let Some(h) = &q.hand_required {
        if select(core, state, h, &Context::source(ctx.source))?.is_empty() {
            return Ok(vec![]);
        }
    }
    let source = &state.cards[index(state, ctx.source)?];
    let different_faction = match q.different_faction_from.as_deref() {
        Some(Target::Bound) => {
            let Some(id) = ctx.bound else { return Ok(Vec::new()); };
            advanced::faction(core, &state.cards[index(state, id)?])
        }
        Some(_) => return Err("Faction comparison requires a bound unit".into()),
        None => None,
    };
    let same_faction = if q.same_faction_as_bound {
        let Some(id) = ctx.bound else { return Ok(Vec::new()); };
        advanced::faction(core, &state.cards[index(state, id)?])
    } else { None };
    fn comparable_definition(card: &Card, ignore_end_of_turn_variant: bool) -> &str {
        let id = card.definition.as_str();
        if ignore_end_of_turn_variant { id.strip_suffix("eot").unwrap_or(id) } else { id }
    }
    let same_definition = if let Some(target) = &q.same_definition_as {
        let id = match target.as_ref() {
            Target::Source => Some(ctx.source),
            Target::Instigator => ctx.instigator,
            Target::Giver => ctx.giver,
            Target::Subject => ctx.subject,
            Target::Chosen => ctx.chosen,
            Target::Bound => ctx.bound,
            Target::Created => ctx.created,
            _ => return Err("Definition anchor must be a single bound card".into()),
        };
        if let Some(id) = id {
            Some(comparable_definition(&state.cards[index(state, id)?], q.ignore_end_of_turn_variant))
        } else {
            return Ok(vec![]);
        }
    } else {
        None
    };
    let adjacent = if let Some(target) = &q.adjacent_to {
        let id = match target.as_ref() {
            Target::Source => Some(ctx.source),
            Target::Instigator => ctx.instigator,
            Target::Giver => ctx.giver,
            Target::Subject => ctx.subject,
            Target::Chosen => ctx.chosen,
            Target::Bound => ctx.bound,
            Target::Created => ctx.created,
            _ => return Err("Adjacent anchor must be a bound card".into()),
        };
        Some(if let Some(id) = id {
            advanced::adjacent(state, id)?
        } else {
            vec![]
        })
    } else {
        None
    };
    let max_attack = q
        .max_attack_expr
        .as_ref()
        .map(|n| read_number(core, state, n, ctx, 0))
        .transpose()?;
    let left_anchor = q.left_of.and_then(|anchor| match anchor {
        BoardAnchor::Source => Some(ctx.source),
        BoardAnchor::Subject => ctx.subject,
    }).and_then(|id| state.cards.iter().find(|card| card.id == id && card.board()));
    let destroyed_turn=q.destroyed_on_turn.as_ref().map(|n|read_number(core,state,n,ctx,0)).transpose()?;
    let mut ids = state
        .cards
        .iter()
        .filter(|c| {
            let d = &core.defs[&c.definition];
            let side_ok = match q.side {
                RelativeSide::Any => true,
                RelativeSide::Friendly => c.side == side,
                RelativeSide::Enemy => c.side != side,
            };
            let zone = match q.area {
                Area::Board => c.board(),
                Area::Hand => c.zone == Zone::Hand,
                Area::Deck => c.zone == Zone::Deck,
                Area::Support => c.zone == Zone::Support,
                Area::Front => c.zone == Zone::Front,
                Area::Discard => c.zone == Zone::Discard,
                Area::Any => true,
            };
            side_ok && zone
                && q.absolute_side.is_none_or(|side| c.side == side)
                && q.replacement.as_ref().is_none_or(|pool| replacement_candidates(core, c, pool).next().is_some())
                && (!q.same_faction_as_bound || advanced::faction(core, c) == same_faction)
                && (!q.exclude_chosen || ctx.chosen != Some(c.id))
                && q.played_card_seen.is_none_or(|value| value == c.script.as_ref().is_some_and(|script| script.played_card_seen))
                && (!q.entered_play_this_turn || c.script.as_ref()
                    .and_then(|script| script.memory.get("enter_play_turn")) == Some(&state.turn))
                && q.forecast_omen.is_none_or(|expected| expected == is_forecast_card(&c.definition))
                && (!q.rightmost_hand || (c.zone == Zone::Hand && advanced::hand_edges(state, c) & 2 != 0))
                && q.started_in_deck.is_none_or(|value| value == advanced::started_in_deck(state, c))
                && (q.left_of.is_none() || left_anchor.is_some_and(|anchor| c.board()
                    && advanced::row_key(anchor) == advanced::row_key(c)
                    && advanced::position(state, c.id) < advanced::position(state, anchor.id)))
                && (!q.capturable || capture_destination(state, c, side).is_some())
                && q.suppressed.is_none_or(|value| c.suppressed() == value)
                && q.countermeasure.is_none_or(|value| d.combat.as_ref().is_some_and(|m| m.countermeasure) == value)
                && q.alpine.is_none_or(|v|v==advanced::alpine(core,state,c))
                && (destroyed_turn.is_none() && !q.destroyed_by_source
                    || state.battle.as_ref().is_some_and(|b| b.history.destroyed.iter().any(|h|
                        h.card_id == c.id && destroyed_turn.is_none_or(|turn| h.turn == turn)
                            && (!q.destroyed_by_source || h.killer_id == ctx.source))))
                && (!q.pinnable_only || advanced::can_be_pinned(core, state, c))
                && (!q.pinned_or_suppressed || advanced::pinned(c) || c.suppressed())
                && (!q.units_only || !matches!(d.kind, Kind::Hq | Kind::Order))
                && (!q.infantry_or_tank || d.kind == Kind::Infantry || advanced::is_tank(core, c))
                && (!q.exclude_source || c.id != source.id)
                && q.kind.is_none_or(|k| k == d.kind || (k == Kind::Tank && advanced::is_tank(core, c)))
                && q.mobilized.is_none_or(|value| advanced::mobilized(core, c) == value)
                && q.max_defense.is_none_or(|maximum| c.defense <= maximum)
                && q.max_total_stats.is_none_or(|maximum| c.attack.saturating_add(c.defense) <= maximum)
                && (!q.active_pincer || active_pincer_partner(state, c).is_some()
                    || state.cards.iter().any(|source| active_pincer_partner(state, source) == Some(c.id)))
                && (!q.untargeted_deployment || (d.has_deployment && d.targeting.is_none() && d.choose_one_count == 0))
                && q.min_adjacent_units.is_none_or(|min|advanced::adjacent(state,c.id).is_ok_and(|ids|ids.iter().filter(|id|state.cards.iter().find(|c|c.id==**id).is_some_and(|neighbor|!matches!(core.defs[&neighbor.definition].kind,Kind::Hq|Kind::Order))).count()>=min))
                && q.shock.is_none_or(|value|advanced::shock(core,c)==value)
                && q.unrevealed_covert.is_none_or(|value| value == advanced::unrevealed_covert(core, c))
                && (!q.covert_only || (!c.suppressed() && d.combat.as_ref().is_some_and(|rules| rules.covert)))
                && q.card_seen.is_none_or(|seen|c.script.as_ref().is_some_and(|m|m.card_seen)==seen)
                && q.salvaged.is_none_or(|value|c.script.as_ref().is_some_and(|m|m.salvaged.is_some())==value)
                && (!q.attacked_this_turn || state.battle.as_ref().is_some_and(|b| b.attacked_this_turn.contains(&c.id)))
                && q.kinds.as_ref().is_none_or(|ks| ks.contains(&d.kind) || (ks.contains(&Kind::Tank) && advanced::is_tank(core, c)))
                && q.max_attack.is_none_or(|a| c.attack <= a)
                && max_attack.is_none_or(|a| c.attack <= a)
                && q.operation_cost
                    .is_none_or(|a| advanced::cost(core, c) == a)
                && q.rarity.as_ref().is_none_or(|r| {
                    d.tags
                        .as_ref()
                        .is_some_and(|ts| ts.contains(&format!("rarity.{r}")))
                })
                && q.cost.is_none_or(|cost| advanced::base_cost(core, c) == cost)
                && q.even_cost.is_none_or(|even| (advanced::base_cost(core, c) % 2 == 0) == even)
                && q.exile.is_none_or(|exile| advanced::is_exile(core, c) == exile)
                && q.intel.is_none_or(|intel| (advanced::intel(core, state, c) > 0) == intel)
                && q.min_armor.is_none_or(|min| advanced::armor(core, c) >= min)
                && q.faction
                    .as_ref()
                    .is_none_or(|f| advanced::faction(core,c) == Some(f.as_str()))
                && q.card.as_ref().is_none_or(|id| &c.definition == id)
                && same_definition.is_none_or(|id| comparable_definition(c, q.ignore_end_of_turn_variant) == id)
                && (!q.air_only || matches!(d.kind, Kind::Fighter | Kind::Bomber))
                && q.not_faction
                    .as_ref()
                    .is_none_or(|f| advanced::faction(core,c) != Some(f.as_str()))
                && q.min_cost.is_none_or(|v| advanced::base_cost(core, c) >= v)
                && q.max_cost.is_none_or(|v| advanced::base_cost(core, c) <= v)
                && q.max_total_cost.is_none_or(|v| advanced::play_cost(core, state, c) <= v)
                && q.min_total_cost.is_none_or(|v| advanced::play_cost(core, state, c) >= v)
                && q.max_combat_keywords.is_none_or(|maximum| advanced::combat_keyword_count(core, c) <= maximum)
                && q.min_combat_keywords.is_none_or(|minimum| advanced::combat_keyword_count(core, c) >= minimum)
                && q.bond.is_none_or(|expected| advanced::has_bond(core, c) == expected)
                && different_faction.is_none_or(|faction| advanced::faction(core, c) != Some(faction))
                && q.veteran.is_none_or(|enabled| c.script.as_ref().is_some_and(|script|
                    script.veteran_definition.is_some()) == enabled)
                && (!q.original_side_active || original_owner(c) == state.active)
                && q.has_granted_ability.as_ref().is_none_or(|key| c.script.as_ref().is_some_and(|script|
                    script.abilities.iter().any(|ability| ability.giver == ctx.source && ability.key == *key)))
                && q.ambush.is_none_or(|enabled| advanced::has_ambush(core, c) == enabled)
                && q.fury.is_none_or(|enabled| advanced::has_fury(core, c) == enabled)
                && q.smokescreen.is_none_or(|enabled| advanced::smoke(core, c) == enabled)
                && (!q.active_countermeasure || c.script.as_ref().is_some_and(|script| script.gotcha_activated > 0))
                && (!q.inactive_countermeasure || (d.combat.as_ref().is_some_and(|rules| rules.countermeasure)
                    && !c.script.as_ref().is_some_and(|script|
                        script.gotcha_activated > 0 || script.memory.get("is_kurmark_target") == Some(&1))))
                && (!q.can_advance || advanced::can_advance(core, state, c))
                && q.min_attack.is_none_or(|v| c.attack >= v)
                && (!q.ground_only
                    || matches!(d.kind, Kind::Infantry | Kind::Tank | Kind::Artillery))
                && (!q.guard_only || advanced::has_guard(core,c))
                && q.blitz.is_none_or(|blitz| blitz == advanced::has_blitz(core,c))
                && (!q.not_guard || !advanced::has_guard(core,c))
                && (!q.retreatable_only || advanced::can_retreat(core, c))
                && (!q.suppressible_only || (!d.combat.as_ref().is_some_and(|combat| combat.cannot_be_suppressed)
                    && !c.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability| ability.key == "cantBeSuppressed"))))
                && any_of.as_ref().is_none_or(|allowed| allowed.contains(&c.id))
                && (!q.damaged_only || c.defense < advanced::max_defense(core, c))
                && (!q.undamaged_only || c.defense == advanced::max_defense(core, c))
                && (!q.has_destruction || (!c.suppressed()
                    && !c.script.as_ref().is_some_and(|script| script.destruction_removed)
                    && (d.effects.as_ref().is_some_and(|bindings| bindings.iter().any(|binding| binding.on == Trigger::Death))
                        || c.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability|
                            ability.bindings.iter().any(|binding| binding.on == Trigger::Death))))))
                && q.min_card_id.is_none_or(|minimum| c.id >= minimum)
                && (!q.deck_top_only || (c.zone == Zone::Deck
                    && state.players[c.side.index()].deck.first() == Some(&c.id)))
                && q.deck_top_limit.is_none_or(|limit| c.zone == Zone::Deck
                    && state.players[c.side.index()].deck.iter().take(limit).any(|id| *id == c.id))
                && q.tag.as_ref().is_none_or(|t| {
                    let matches_tag = |tag: &str| tag == t || tag.strip_prefix(t.as_str()).is_some_and(|suffix| suffix.starts_with('.'));
                    d.tags.as_ref().is_some_and(|tags| tags.iter().any(|tag| matches_tag(tag)))
                        || c.script.as_ref().is_some_and(|script| script.abilities.iter().any(|ability|
                            ability.key.strip_prefix("tag.").is_some_and(matches_tag)))
                })
                && !q.without_tag.as_ref().is_some_and(|tag| {
                    d.tags.as_ref().is_some_and(|tags| tags.iter().any(|value| {
                        value == tag || value.strip_prefix(tag.as_str()).is_some_and(|suffix| suffix.starts_with('.'))
                    }))
                })
                && adjacent.as_ref().is_none_or(|ids| ids.contains(&c.id))
        })
        .map(|c| c.id)
        .collect::<Vec<_>>();
    if let Some(n) = &q.min_defense_expr {
        let mut filtered = Vec::new();
        for id in ids {
            let mut bound = ctx.clone();
            bound.bound = Some(id);
            if state.cards[index(state, id)?].defense >= read_number(core, state, n, &bound, 0)? {
                filtered.push(id);
            }
        }
        ids = filtered;
    }
    if let Some(extreme) = q.extreme_cost {
        let cost = |id| {
            let card = &state.cards[index(state, id).unwrap()];
            if q.printed_cost_extreme { core.defs[&card.definition].cost } else { advanced::play_cost(core, state, card) }
        };
        let costs = ids.iter().copied().map(cost);
        let extreme = match extreme { CostExtreme::Cheapest => costs.min(), CostExtreme::Costliest => costs.max() };
        ids.retain(|id| extreme == Some(cost(*id)));
    }
    if q.hand_order {
        ids.sort_by_key(|id| (advanced::position(state, *id), *id));
    } else if q.deck_order {
        ids.sort_by_key(|id| {
            let side = state.cards[index(state, *id).unwrap()].side;
            (side.index(), state.players[side.index()].deck.iter()
                .position(|entry| entry == id).unwrap_or(usize::MAX))
        });
    } else if !q.registration_order && state
        .battle
        .as_ref()
        .and_then(|b| b.client_random.as_ref())
        .is_none()
    {
        ids.sort();
    }
    if let Some(limit) = q.limit { ids.truncate(limit); }
    Ok(ids)
}
/// Pure number evaluation shared by effect graphs, auras and target validation. It never draws RNG.
fn read_number(core: &Core, state: &State, n: &Number, ctx: &Context, depth: usize) -> Result<i32> {
    if depth > 24 {
        return Err("Expression nesting exceeds 24".into());
    }
    let eval = |n: &Number| read_number(core, state, n, ctx, depth + 1);
    match n {
        Number::Constant(v) => Ok(*v),
        Number::Expression(e) => match e {
            Expression::CampaignStrategy=>Ok(state.battle.as_ref().and_then(|b|b.campaign.as_ref()).map_or(0,|c|c.strategy)),
            Expression::CampaignObjective=>Ok(state.battle.as_ref().and_then(|b|b.campaign.as_ref()).map_or(0,|c|c.objective_counter)),
            Expression::DestroyedCount { side, faction } => {
                let owner = state.cards[index(state, ctx.source)?].side;
                let side = match side {
                    RelativeSide::Friendly => Some(owner),
                    RelativeSide::Enemy => Some(owner.other()),
                    RelativeSide::Any => None,
                };
                Ok(state.battle.as_ref().map_or(0, |battle| battle.history.destroyed.iter()
                    .filter(|record| side.is_none_or(|side| record.side == side)
                        && faction.as_ref().is_none_or(|faction|
                            core.defs[&record.definition].faction.as_ref() == Some(faction)))
                    .count() as i32))
            }
            Expression::CampaignLevel=>Ok(state.battle.as_ref().and_then(|b|b.campaign_levels.get(&state.cards[index(state,ctx.source).ok()?].definition)).copied().unwrap_or(0)),
            Expression::HasCampaignUpgrade {id}=>Ok(i32::from(state.cards[index(state,ctx.source)?].script.as_ref().is_some_and(|m|m.campaign_upgrades.contains(id)))),
            Expression::ActiveSide {side}=>{let owner=state.cards[index(state,ctx.source)?].side;Ok(i32::from(match side {RelativeSide::Friendly=>owner==state.active,RelativeSide::Enemy=>owner!=state.active,RelativeSide::Any=>false}))},
            Expression::TotalSlotsLost {side} | Expression::HqDamageThisTurn {side} | Expression::OperationKredits {side} | Expression::PlayedCount {side,..} => {
                let owner=state.cards[index(state,ctx.source)?].side;
                let side=match side {RelativeSide::Friendly=>owner,RelativeSide::Enemy=>owner.other(),RelativeSide::Any=>return Err("History expression requires one side".into())};
                let Some(b)=&state.battle else {return Ok(0);};
                Ok(match e {
                    Expression::TotalSlotsLost {..}=>b.history.resource_slots_lost[side.index()],
                    Expression::HqDamageThisTurn {..}=>b.history.hq_damage(side,state.turn),
                    Expression::OperationKredits { .. } => b.history.operation_kredits(state.turn, side),
                    Expression::PlayedCount { definition, tag, kind, without_tag, this_turn, units_only, faction, turn_offset, .. } => {
                        b.history.played.iter().filter(|play| {
                            let has_tag = |tag: &str| play.tags.iter().any(|value| {
                                value == tag || value.strip_prefix(tag).is_some_and(|suffix| suffix.starts_with('.'))
                            });
                            play.side == side && (!this_turn || play.turn == state.turn)
                                && turn_offset.is_none_or(|offset| play.turn == state.turn.saturating_sub(offset))
                                && faction.as_ref().is_none_or(|faction| core.defs.get(&play.definition)
                                    .and_then(|def| def.faction.as_ref()) == Some(faction))
                                && definition.as_ref().is_none_or(|id| *id == play.definition)
                                && kind.is_none_or(|kind| core.defs.get(&play.definition).is_some_and(|def| def.kind == kind))
                                && (!units_only || core.defs.get(&play.definition)
                                    .is_some_and(|def| !matches!(def.kind, Kind::Hq | Kind::Order)))
                                && tag.as_deref().is_none_or(has_tag)
                                && !without_tag.as_deref().is_some_and(has_tag)
                        }).count() as i32
                    },
                    _=>0
                })
            },
            Expression::Count { query } => Ok(select(core, state, query, ctx)?.len() as i32),
            Expression::DistinctDefinitions { query } => {
                let ids = select(core, state, query, ctx)?;
                let names: BTreeSet<_> = state.cards.iter().filter(|card| ids.contains(&card.id))
                    .map(|card| card.definition.as_str()).collect();
                Ok(names.len() as i32)
            }
            Expression::StartingHqDefense { side } => {
                let side = match side {
                    RelativeSide::Friendly => state.cards[index(state, ctx.source)?].side,
                    RelativeSide::Enemy => state.cards[index(state, ctx.source)?].side.other(),
                    RelativeSide::Any => return Err("Starting HQ defense requires one side".into()),
                };
                Ok(state.battle.as_ref().and_then(|battle| battle.starting_hq_defense)
                    .map_or_else(|| state.cards.iter().find(|c| c.side == side && c.board() &&
                        core.defs[&c.definition].kind == Kind::Hq).map_or(0, |c| c.defense),
                        |defenses| defenses[side.index()]))
            }
            Expression::HighestAttack { query } => Ok(select(core, state, query, ctx)?.into_iter()
                .map(|id| state.cards[index(state, id).unwrap()].attack).max().unwrap_or(0)),
            Expression::EventAmount => Ok(ctx.amount),
            Expression::Turn => Ok(state.turn),
            Expression::Revision => Ok(state.revision),
            Expression::EventMethod=>Ok(ctx.method),
            Expression::EventOldLocation=>Ok(ctx.old_location),
            Expression::EventNewLocation=>Ok(ctx.new_location),
            Expression::EventMoveReason=>Ok(ctx.move_reason),
            Expression::EventCombatDamage=>Ok(i32::from(ctx.combat_damage)),
            Expression::EventCounterDamage=>Ok(i32::from(ctx.counter_damage)),
            Expression::TriggeredAgain=>Ok(i32::from(ctx.repeated)),
            Expression::ChooseOne=>Ok(state.cards[index(state,ctx.source)?].script.as_ref().map_or(0,|m|m.choose_one_index)),
            Expression::SelfAlsoDestroyed=>Ok(i32::from(ctx.dying.contains(&ctx.source))),
            Expression::DistinctKinds { side, include_tanks } => {
                let owner = state.cards[index(state, ctx.source)?].side;
                let side = match side {
                    RelativeSide::Friendly => owner,
                    RelativeSide::Enemy => owner.other(),
                    RelativeSide::Any => return Err("Ambiguous kinds side".into()),
                };
                let mut kinds: Vec<Kind> = Vec::new();
                for c in state.cards.iter().filter(|c| c.side == side && c.board() && c.defense > 0) {
                    let k = core.defs.get(&c.definition).ok_or("Unknown card")?.kind;
                    if *include_tanks && !core.can_be_buffed(c) { continue; }
                    if *include_tanks && advanced::is_tank(core, c) && !kinds.contains(&Kind::Tank) {
                        kinds.push(Kind::Tank);
                    }
                    if matches!(k, Kind::Infantry | Kind::Artillery | Kind::Fighter | Kind::Bomber) && !kinds.contains(&k) {
                        kinds.push(k);
                    }
                }
                Ok(kinds.len() as i32)
            }
            Expression::Slots { side } | Expression::Kredits { side } => {
                let owner = state.cards[index(state, ctx.source)?].side;
                let side = match side {
                    RelativeSide::Friendly => owner,
                    RelativeSide::Enemy => owner.other(),
                    RelativeSide::Any => return Err("Ambiguous slots side".into()),
                };
                Ok(if matches!(e, Expression::Slots {..}) {state.players[side.index()].max_kredits} else {state.players[side.index()].kredits})
            }
            Expression::AttacksMade { target } | Expression::Attack { target } | Expression::PrintedAttack { target }
            | Expression::BaseAttack { target }
            | Expression::Position { target }
            | Expression::PlayedHandEdge { target, .. }
            | Expression::PlayedKreditCost { target }
            | Expression::CardId { target }
            | Expression::Defense { target }
            | Expression::MaxDefense { target }
            | Expression::CountermeasureActive { target }
            | Expression::IsVeteran {target}
            | Expression::Operation { target }
            | Expression::Shock { target }
            | Expression::KreditCost { target }
            | Expression::TotalKreditCost { target }
            | Expression::CombatKeywordCount { target }
            | Expression::Memory { target, .. } => {
                let ids = match target.as_ref() {
                    Target::Source => vec![ctx.source],
                    Target::PincerPartner => active_pincer_partner(state, &state.cards[index(state, ctx.source)?]).into_iter().collect(),
                    Target::Instigator => ctx.instigator.into_iter().collect(),
                    Target::Giver => ctx.giver.into_iter().collect(),
                    Target::Neighbors { .. } => return Err("Neighbors cannot be used as a single stat target".into()),
                    Target::Subject => ctx.subject.into_iter().collect(),
                    Target::Chosen => ctx.chosen.into_iter().collect(),
                    Target::SecondChosen => ctx.second_chosen.into_iter().collect(),
                    Target::Bound => ctx.bound.into_iter().collect(),
                    Target::Created => ctx.created.into_iter().collect(),
                    Target::CreatedAll => ctx.created_all.clone(),
                    Target::Saved => ctx.saved.clone(),
                    Target::Id { value } => {
                        let id=read_number(core,state,value,ctx,depth+1)?;
                        state.cards.iter().find(|c|c.id==id).map(|c|c.id).into_iter().collect()
                    },
                    Target::All { query } => select(core, state, query, ctx)?,
                    Target::DestroyedThisTurn { .. } | Target::FriendlyUnitsDestroyedSince { .. }
                    | Target::LastDestroyedUnit | Target::List { .. } | Target::Remembered { .. } => return Err("Invalid target in a stat expression".into()),
                    Target::First {query}=>first_selected(core,state,query,ctx)?,
                    Target::Random { .. } | Target::Strongest { .. } | Target::Sample { .. } => {
                        return Err("Random target in read-only expression".into())
                    }
                };
                // An omitted deployment or order target is sent as card ID 0.
                if ids.is_empty() && matches!(e, Expression::CardId { .. })
                    && matches!(target.as_ref(), Target::Chosen)
                {
                    return Ok(0);
                }
                if ids.len() != 1 {
                    return Err("Stat expression requires exactly one target".into());
                }
                let card = &state.cards[index(state, ids[0])?];
                Ok(match e {
                    Expression::AttacksMade { .. } => card.script.as_ref().map_or(0, |s| s.attacks_made),
                    Expression::Attack { .. } => card.attack,
                    Expression::BaseAttack { .. } => card.script.as_ref().map_or(card.attack, |script| {
                        (card.attack - script.temp_attack - script.aura_attack).clamp(0, 99)
                    }),
                    Expression::PrintedAttack { .. } => advanced::base_attack(core, card),
                    Expression::CardId { .. } => card.id,
                    Expression::Position { .. } => advanced::position(state,card.id),
                    Expression::PlayedHandEdge { right, .. } => i32::from(card.script.as_ref()
                        .is_some_and(|script| script.played_hand_edges & if *right { 2 } else { 1 } != 0)),
                    Expression::PlayedKreditCost { .. } => card.script.as_ref().map_or(0, |script| script.played_kredit_cost),
                    Expression::Defense { .. } => card.defense,
                    Expression::MaxDefense { .. } => advanced::max_defense(core,card),
                    Expression::IsVeteran {..}=>i32::from(card.script.as_ref().is_some_and(|m|m.veteran_definition.is_some())),
                    Expression::CountermeasureActive {..}=>card.script.as_ref().map_or(0,|m|m.gotcha_activated),
                    Expression::Shock { .. } => i32::from(advanced::shock(core,card)),
                    Expression::KreditCost { .. } => advanced::base_cost(core, card),
                    Expression::TotalKreditCost { .. } => advanced::play_cost(core, state, card),
                    Expression::CombatKeywordCount { .. } => advanced::combat_keyword_count(core, card) as i32,
                    Expression::Memory { key, .. } => card.script.as_ref().and_then(|s| s.memory.get(key)).copied().unwrap_or(0),
                    _ => advanced::cost(core, card),
                })
            }
            Expression::Add { left, right } => eval(left)?
                .checked_add(eval(right)?)
                .ok_or("Expression overflow".into()),
            Expression::Divide { left, right } => eval(left)?.checked_div(eval(right)?).ok_or("Invalid division".into()),
            Expression::Multiply { left, right } => eval(left)?
                .checked_mul(eval(right)?)
                .ok_or("Expression overflow".into()),
            Expression::Subtract { left, right } => eval(left)?
                .checked_sub(eval(right)?)
                .ok_or("Expression overflow".into()),
            Expression::Maximum { left, right } => Ok(eval(left)?.max(eval(right)?)),
            Expression::IfLess {
                left,
                right,
                yes,
                no,
            } => eval(if eval(left)? < eval(right)? { yes } else { no }),
        },
    }
}
struct Transaction<'a> {
    core: &'a Core,
    state: &'a mut State,
    events: VecDeque<Event>,
    fuel: usize,
    event_depth: usize,
    reply:i32,
    replies:BTreeMap<u64,i32>,
    next_ticket:u64,
    /// Destructions already recorded when the action began.
    previous_destructions: usize,
    /// Cards whose leave-board hooks are running; they are not collected as dead again.
    leaving: Vec<i32>,
}
impl<'a> Transaction<'a> {
    fn new(core: &'a Core, state: &'a mut State) -> Self {
        let previous_destructions = state.battle.as_ref().map_or(0, |battle| battle.history.destroyed.len());
        Self {
            core,
            state,
            events: VecDeque::new(),
            fuel: 10000,
            event_depth: 0,
            reply:0,
            replies:BTreeMap::new(),
            next_ticket:0,
            previous_destructions,
            leaving: vec![],
        }
    }
    // Complete reactions to this instruction before the next instruction runs.
    // Keep already pending events behind those reactions, with a bounded stack.
    fn reactions(&mut self) -> Result<()> {
        // Leave enough stack for native callback settlement on Windows worker threads.
        if self.event_depth >= 12 {
            return Err("Effect event recursion budget exhausted; transaction discarded".into());
        }
        self.event_depth += 1;
        let result = self.run();
        self.event_depth -= 1;
        result
    }
    /// Discard from hand: BETTY-style redirects, then the Discarded / OtherDiscarded hooks.
    fn discard_card(&mut self, id: i32, discarder: i32, side: Side) -> Result<()> {
        let i = index(self.state, id)?;
        if self.state.cards[i].zone != Zone::Hand || self.state.battle.as_ref().is_some_and(|b|b.restricted(self.state.cards[i].side,GameplayRestriction::NoHandDiscard)) { return Ok(()); }
        if self.state.cards.iter().any(|card| card.side == side && card.board() && card.defense > 0
            && !card.suppressed() && self.core.defs[&card.definition].combat.as_ref()
                .is_some_and(|rules| rules.prevents_friendly_hand_discard)) {
            return Ok(());
        }
        let behavior = self.core.defs[&self.state.cards[i].definition].combat.as_ref()
            .filter(|_| !self.state.cards[i].suppressed());
        let enemy_redirect = behavior.is_some_and(|combat| combat.discard_to_support_from_enemy)
            && index(self.state, discarder).is_ok_and(|at| self.state.cards[at].side != side);
        let has_space = self.support_count(side) < 5;
        if enemy_redirect && !has_space {
            return Ok(());
        }
        let redirect = has_space && (enemy_redirect || behavior.is_some_and(|combat| combat.discard_to_support));
        if redirect {
            // A discard redirect adds the unit to the board without a deployment.
            self.add_unit_from_hand_to_support(id, discarder)?;
        } else {
            advanced::place(self.state, id, Zone::Discard, None)?;
            self.events.push_back(Event::local(
                Trigger::Discarded,
                id,
                Some(discarder),
                None,
                0,
            ));
            self.events
                .push_back(Event::local(Trigger::OtherDiscarded, id, Some(id), Some(discarder), 0));
        }
        Ok(())
    }
    fn restore_held(&mut self, id: i32, depth: usize) -> Result<()> {
        let i = index(self.state, id)?;
        let Some((card, owner)) = self.state.cards[i]
            .script
            .as_mut()
            .and_then(|m| m.held.take())
        else {
            return Ok(());
        };
        let relative = if owner == self.state.cards[i].side {
            RelativeSide::Friendly
        } else {
            RelativeSide::Enemy
        };
        let effect = Effect::Create {
            card,
            side: relative,
            zone: Zone::Support,
            give_blitz: false, muster: false,
                            position: None,
        };
        self.execute(&[effect], &Context::source(id), depth + 1)
    }
    fn lose_smoke(&mut self,id:i32)->Result<()> {
        let i=index(self.state,id)?;
        if !advanced::smoke(self.core,&self.state.cards[i]) {return Ok(());}
        let m=self.state.cards[i].script.get_or_insert_with(CardScript::default);
        m.revealed=true;
        m.smoke_givers.clear();
        let waiting=std::mem::take(&mut self.events);
        self.events.push_back(Event::local(Trigger::OtherLoseSmokescreen,id,Some(id),None,0));
        self.reactions()?;
        self.events.push_back(Event::local(Trigger::AbilitiesChanged,id,Some(id),None,0));
        self.reactions()?;
        self.events=waiting;
        Ok(())
    }
    fn salvage_kill(&mut self,dead:i32,killer:i32)->Result<()> {
        let Ok(i)=index(self.state,killer) else {return Ok(());};
        let victim=&self.state.cards[index(self.state,dead)?];
        let attacker=&self.state.cards[i];
        if killer<=0 || !advanced::salvage(self.core,self.state,attacker) || attacker.side!=self.state.active || attacker.side==victim.side
            || (!victim.suppressed() && self.core.defs[&victim.definition].combat.as_ref().is_some_and(|m|m.cannot_be_salvaged)) {return Ok(());}
        self.salvage_cards(&[dead],killer).map(|_|())
    }
    fn salvage_cards(&mut self,ids:&[i32],source:i32)->Result<Vec<i32>> {
        let owner=self.state.cards[index(self.state,source)?].side;
        let mut created=vec![];
        for old_id in ids {
            self.tick()?;
            if self.core.hand_full(self.state, owner) {continue;}
            let Ok(i)=index(self.state,*old_id) else {continue;};
            let old=&self.state.cards[i];
            let definition=old.definition.clone();
            if matches!(self.core.defs[&definition].kind,Kind::Order|Kind::Hq) {return Err("Salvage requires a unit".into());}
            let gold=old.script.as_ref().is_some_and(|s|s.gold);
            let faction=advanced::faction(self.core,&self.state.cards[index(self.state,source)?]).unwrap_or("NotAvailable").to_owned();
            let id=advanced::spawned_id(self.state)?;
            let mut c=self.core.card(id,&definition,owner,Zone::Discard)?;
            c.attack=1;c.defense=1;
            c.script=Some(CardScript{salvaged:Some(Salvaged{faction,original_id:*old_id}),gold,card_seen:true,max_defense:Some(1),..CardScript::default()});
            self.state.cards.push(c);
            advanced::place(self.state,id,Zone::Hand,None)?;
            created.push(id);
            self.events.push_back(Event::local(Trigger::OtherCreatedAltered,source,Some(id),None,3).method(3));
            self.reactions()?;
            self.events.push_back(Event::local(Trigger::OtherSalvaged,source,Some(id),Some(*old_id),0));
            self.reactions()?;
        }
        // SalvageMultipleUnits creates/alters the entire result before any SpawnedInHand hooks.
        for id in &created {
            self.events.push_back(Event::local(Trigger::SpawnHand,*id,Some(*id),None,0));
            self.events.push_back(Event::local(Trigger::OtherSpawnHand,source,Some(*id),None,0));
            self.reactions()?;
        }
        Ok(created)
    }
    fn ask(&mut self,kind:Trigger,source:i32,subject:i32,amount:i32)->Result<i32> {
        self.ask_event(Event::local(kind, source, Some(subject), None, amount))
    }
    fn ask_event(&mut self, mut event: Event) -> Result<i32> {
        self.next_ticket=self.next_ticket.checked_add(1).ok_or("Callback ticket overflow")?;
        let ticket=self.next_ticket;event.ticket=Some(ticket);
        let waiting=std::mem::take(&mut self.events);self.events.push_back(event);self.reactions()?;self.events=waiting;
        self.replies.remove(&ticket).ok_or("Missing callback response".into())
    }
    fn keyword(&mut self,id:i32,giver:i32,keyword:Keyword,enabled:bool)->Result<()> {
        let i=index(self.state,id)?;
        let card = &self.state.cards[i];
        if card.zone == Zone::Discard || card.defense <= 0 || !self.core.can_be_buffed(card)
            || matches!(self.core.defs[&card.definition].kind, Kind::Order | Kind::Hq) { return Ok(()); }
        let before=match keyword {Keyword::Fury=>advanced::has_fury(self.core,&self.state.cards[i]),Keyword::Blitz=>advanced::has_blitz(self.core,&self.state.cards[i]),Keyword::Ambush=>advanced::has_ambush(self.core,&self.state.cards[i])};
        let c=&mut self.state.cards[i];
        let m=c.script.get_or_insert_with(CardScript::default);
        let givers=match keyword {Keyword::Ambush=>&mut m.ambush_givers,Keyword::Blitz=>&mut m.blitz_givers,Keyword::Fury=>&mut m.fury_givers};
        let changed=if enabled {if givers.contains(&giver) {false} else {givers.push(giver);true}} else {let n=givers.len();givers.retain(|v|*v!=giver);givers.len()!=n};
        if !changed {return Ok(());}
        let after=match keyword {Keyword::Fury=>advanced::has_fury(self.core,&self.state.cards[i]),Keyword::Blitz=>advanced::has_blitz(self.core,&self.state.cards[i]),Keyword::Ambush=>advanced::has_ambush(self.core,&self.state.cards[i])};
        let fresh=self.state.battle.as_ref().is_some_and(|b|b.entered_this_turn.contains(&id));
        let c=&mut self.state.cards[i];
        let made=c.script.as_ref().map_or(0,|m|m.attacks_made);
        if keyword==Keyword::Fury && before!=after {
            if after && made<2 && (c.attacks>0 || made==1) {c.attacks+=1;}
            if !after && c.attacks>0 {c.attacks-=1;}
        }
        if keyword == Keyword::Blitz {
            advanced::update_blitz_readiness(self.core, c, fresh, before);
        }
        self.events.push_back(Event::local(Trigger::AbilitiesChanged,id,Some(id),Some(giver),0));
        Ok(())
    }
    fn draw_specific(&mut self,id:i32,source:i32,seen:bool)->Result<()> {
        let i=index(self.state,id)?;if self.state.cards[i].zone!=Zone::Deck {return Err("Specific draw requires a deck instance".into());}
        let side=self.state.cards[i].side;
        self.state.players[side.index()].deck.retain(|v|*v!=id);
        let mut changed=Event::local(Trigger::DeckChanged,source,Some(source),None,0);changed.side=Some(side);self.events.push_back(changed);self.reactions()?;
        let full=self.core.hand_full(self.state, side);
        advanced::place(self.state,id,if full {Zone::Discard}else{Zone::Hand},None)?;
        if !full {self.events.push_back(Event::local(Trigger::Drawn,id,Some(id),None,0));self.events.push_back(Event::local(Trigger::OtherDrawn,id,Some(id),None,0));self.reactions()?;}
        self.core.queue_auto_play(self.state, id)?;
        if seen {let i=index(self.state,id)?;self.state.cards[i].script.get_or_insert_with(CardScript::default).card_seen=true;}
        Ok(())
    }
    fn discard_top(&mut self,side:Side,count:i32,discarder:i32)->Result<()> {
        if !(0..=200).contains(&count) {return Err("Discard-top count exceeds 200".into());}
        for _ in 0..count {
            self.tick()?;
            let Some(id)=self.state.players[side.index()].deck.first().copied() else {break;};
            self.discard_deck_card(side, id, discarder)?;
        }
        Ok(())
    }
    fn discard_deck_card(&mut self, side: Side, id: i32, discarder: i32) -> Result<()> {
        let card = &self.state.cards[index(self.state, id)?];
        if card.zone != Zone::Deck { return Ok(()); }
        if self.core.def(card)?.combat.as_ref().is_some_and(|combat| combat.spawn_copy_on_deck_discard) {
            let create = Effect::Create { card: card.definition.clone(), side: RelativeSide::Friendly,
                zone: Zone::Support, position: None, give_blitz: false, muster: false };
            self.execute(&[create], &Context::source(id), 0)?;
        }
        // Deck discards do not run hand-discard redirects.
        self.state.players[side.index()].deck.retain(|card| *card != id);
        let mut event = Event::local(Trigger::DeckChanged, discarder, Some(id), None, 0);
        event.side = Some(side);
        self.events.push_back(event);
        self.reactions()?;
        advanced::place(self.state, id, Zone::Discard, None)?;
        self.reactions()
    }
    fn reset_card(&mut self,id:i32)->Result<()> {
        let i=index(self.state,id)?;
        let old=&self.state.cards[i];
        if self.core.defs[&old.definition].kind==Kind::Hq {return Err("Resetting headquarters is unsupported".into());}
        let memory=old.script.as_ref().map(|s|s.memory.clone()).unwrap_or_default();
        let salvaged=old.script.as_ref().and_then(|s|s.salvaged.clone());
        let original_owner=old.script.as_ref().and_then(|s|s.original_owner);
        let gold=old.script.as_ref().is_some_and(|s|s.gold);
        let mut fresh=self.core.card(id,&old.definition,old.side,old.zone)?;
        if salvaged.is_some() {fresh.attack=1;fresh.defense=1;}
        fresh.script=Some(CardScript{memory,salvaged,gold,original_owner,..CardScript::default()});
        self.state.cards[i]=fresh;
        self.events.push_back(Event::local(Trigger::Reset,id,Some(id),None,0));
        self.events.push_back(Event::local(Trigger::OtherReset,id,Some(id),None,0));
        Ok(())
    }
    fn shuffle_deck(&mut self, side:Side, source:i32)->Result<()> {
        let mut ids=self.state.players[side.index()].deck.clone();
        if ids.is_empty() {return Ok(());}
        if let Some(rng)=self.state.battle.as_mut().and_then(|b|b.client_random.as_mut()) {
            rng.shuffle(&mut ids)?;
        } else {
            self.state.logic_random.as_mut().ok_or("Deck shuffle requires an authoritative RNG")?.shuffle(&mut ids);
        }
        self.state.players[side.index()].deck=ids;
        for kind in [Trigger::DeckChanged,Trigger::DeckShuffled] {
            let mut event=Event::local(kind,source,Some(source),None,0);
            event.side=Some(side);
            self.events.push_back(event);
        }
        Ok(())
    }
    fn cipher(&mut self,owner:Side,count:i32,source:i32)->Result<()> {
        if !(0..=200).contains(&count) {return Err("Invalid cipher count".into());}
        let mut event=Event::local(Trigger::Intel,source,Some(source),None,count);
        event.side=Some(owner);
        self.events.push_back(event);
        self.reactions()?;
        let mut unseen:Vec<i32>=self.state.cards.iter().filter(|c|c.side==owner.other() && c.zone==Zone::Hand
            && !is_forecast_card(&c.definition) && !c.script.as_ref().is_some_and(|m|m.card_seen)).map(|c|c.id).collect();
        if unseen.is_empty() {return Ok(());}
        if let Some(rng)=self.state.battle.as_mut().and_then(|b|b.client_random.as_mut()) {rng.shuffle(&mut unseen)?;}
        else {self.state.logic_random.as_mut().ok_or("Cipher needs an authoritative RNG")?.shuffle(&mut unseen);}
        for id in unseen.into_iter().take(count as usize) {
            let i=index(self.state,id)?;
            if self.state.cards[i].zone==Zone::Hand {self.state.cards[i].script.get_or_insert_with(CardScript::default).card_seen=true;}
        }
        Ok(())
    }
    fn tick(&mut self) -> Result<()> {
        if self.fuel == 0 {
            Err("Effect instruction/event budget exhausted; transaction discarded".into())
        } else {
            self.fuel -= 1;
            Ok(())
        }
    }
    fn run(&mut self) -> Result<()> {
        loop {
            self.core.refresh_auras(self.state, &mut self.events)?;
            let Some(mut event) = self.events.pop_front() else { break; };
            self.tick()?;
            if event.kind == Trigger::Death && event.destruction_binding.is_none() {
                let card = &self.state.cards[index(self.state, event.source)?];
                let mut bindings = Vec::new();
                if let Some(script) = &card.script {
                    for ability in &script.abilities {
                        let binding = DestructionBinding::GrantedBy(ability.giver);
                        if ability.bindings.iter().any(|binding| binding.on == Trigger::Death)
                            && !bindings.contains(&binding)
                        {
                            bindings.push(binding);
                        }
                    }
                }
                // The native engine notifies observers and handles extra triggers after
                // the printed destruction and after each independent giver's destruction.
                for binding in bindings.into_iter().rev() {
                    let mut scoped = event.clone();
                    scoped.destruction_binding = Some(binding);
                    self.events.push_front(scoped);
                }
                event.destruction_binding = Some(DestructionBinding::Intrinsic);
            }
            let previous_reply=std::mem::replace(&mut self.reply,0);
            if let Some(killer)=event.settle_killer {
                let waiting=std::mem::take(&mut self.events);
                self.salvage_kill(event.source,killer)?;
                // Continue the event pump instead of recursively entering it for every death.
                // Salvage performs its creation callbacks synchronously before returning.
                self.events.push_back(Event::local(Trigger::AfterDestroyed,event.source,Some(event.source),Some(killer),0));
                self.events.extend(waiting);
                self.reply=previous_reply;
                continue;
            }
            if event.kind == Trigger::Damaged && event.amount > 0 {
                let i = index(self.state, event.source)?;
                let card = &mut self.state.cards[i];
                if advanced::mobilized(self.core, card) {
                    card.script.get_or_insert_with(CardScript::default).mobilize = Some(false);
                    self.events.push_front(Event::local(Trigger::LoseMobilize, card.id, Some(card.id), event.subject, 0));
                }
            }
            if event.kind == Trigger::Death && self.state.cards[index(self.state, event.source)?]
                .script.as_ref().is_some_and(|m| m.destruction_removed) {
                self.reply = previous_reply;
                continue;
            }
            let mut sources = self
                .state
                .cards
                .iter()
                .filter(|c| {
                    let callback=if c.id!=event.source {match event.kind{Trigger::Damage=>Trigger::OtherDamage,Trigger::MoveToFrontline=>Trigger::OtherMoveToFrontline,_=>event.kind}}else{event.kind};
                    if c.suppressed() && !(event.kind == Trigger::Suppressed && c.id == event.source) && !self.core.defs[&c.definition].suppression_exceptions.contains(&callback) {
                        return false;
                    }
                    match event.kind {
                        Trigger::StartTurn | Trigger::BeforeStartTurn | Trigger::EndTurn => true,
                        Trigger::FrontlineChanged => true,
                        Trigger::ExtraSlot | Trigger::OtherOperationSpent | Trigger::OperationPaid | Trigger::OperationCompleted => true,
                        Trigger::DeckChanged | Trigger::DeckShuffled => true,
                        Trigger::Intel => true,
                        Trigger::AbilitiesChanged => true,
                        Trigger::OtherLoseSmokescreen => true,
                        Trigger::OtherOperationChanged | Trigger::OtherOperationBuffsReset => c.id != event.subject.unwrap_or(0),
                        Trigger::OtherCreatedAltered | Trigger::OtherSalvaged | Trigger::DestructionTriggered | Trigger::CountermeasureTriggered => true,
                        Trigger::OtherRevealed | Trigger::OtherForecasted | Trigger::OtherBecomingVeteran | Trigger::OtherFullyRepaired => c.id != event.subject.unwrap_or(0),
                        Trigger::BeforeRepair | Trigger::BeforeOtherGainDefense | Trigger::OtherGainedDefense | Trigger::OtherUnpinned | Trigger::OtherPinned => true,
                        Trigger::OtherEnterPlay if event.method!=1 => c.id!=event.subject.unwrap_or(0),
                        Trigger::StartGame | Trigger::EndGame | Trigger::BeforeFight => true,
                        Trigger::Damage | Trigger::MoveToFrontline => true,
                        Trigger::OtherConverted=>true,
                        Trigger::OtherRetreat => true,
                        Trigger::OtherLocationMoved | Trigger::OtherCovertSpawned | Trigger::OtherSurvivedCombat => c.id!=event.subject.unwrap_or(0),
                        Trigger::OtherSuppressed => c.id != event.subject.unwrap_or(0),
                        Trigger::BeforeOtherDeath
                        | Trigger::OtherDeath
                        | Trigger::OtherSpawnHand
                        | Trigger::OtherLeaveBoard
                        | Trigger::AfterOtherLeaveBoard
                        | Trigger::OtherDrawn
                        | Trigger::OtherBeforeAttack
                        | Trigger::OtherAfterAttack
                        | Trigger::OtherCovertPlayedFromHand
                        | Trigger::OtherDiscarded
                        | Trigger::OtherMoveToFrontline => c.id != event.subject.unwrap_or(0),
                        Trigger::OtherReset | Trigger::OtherMovedHandToDeck => true,
                        _ => c.id == event.source,
                    }
                })
                .map(|c| c.id)
                .collect::<Vec<_>>();
            if event.kind == Trigger::EndTurn {
                // Confusion's native endofturn2 phase releases control after ordinary end-turn effects.
                let last = |id| self.state.cards.iter().find(|card| card.id == id)
                    .and_then(|card| self.core.defs[&card.definition].effects.as_ref())
                    .is_some_and(|bindings| bindings.iter().any(|binding| binding.on == Trigger::EndTurn
                        && binding.effects.iter().any(|effect| matches!(effect, Effect::ReleaseControl { .. }))));
                sources.sort_by_key(|id| (last(*id), *id));
            } else if event.kind == Trigger::StartTurn {
                // ExecuteStartOfTurnEvents makes three passes over the registered callbacks.
                // Keep registration order within each native start-of-turn phase.
                sources.sort_by_key(|id| {
                    let card = &self.state.cards[index(self.state, *id).unwrap()];
                    match card.definition.as_str() {
                        "card_unit_p_61_black_widow" | "card_unit_japan_ki_100_goshiken" => 0,
                        definition if is_forecast_card(definition) => 0,
                        "card_event_supply_shortage" => 1,
                        _ => 2,
                    }
                });
            } else {
                sources.sort_unstable();
            }
            let staged=matches!(event.kind,Trigger::Damage|Trigger::MoveToFrontline);
            if staged {
                let mut scheduler=crate::countermeasure::CountermeasureScheduler::default();
                for c in self.state.cards.iter().filter(|c|c.side!=self.state.active) {if let Some(order)=c.script.as_ref().map(|m|m.gotcha_activated).filter(|v|*v>0) {let kind=match c.definition.as_str(){"card_event_ultra"=>crate::countermeasure::CountermeasureKind::Ultra,"card_event_interception"=>crate::countermeasure::CountermeasureKind::Interception,_=>crate::countermeasure::CountermeasureKind::Generic};scheduler.install(c.id,c.side.index() as u8,order,kind).map_err(|e|format!("Invalid active countermeasure {e:?}"))?;}}
                let ordered=scheduler.ordered();sources.sort_by_key(|id|ordered.iter().position(|c|c.card_id==*id).map(|n|(0,n as i32)).unwrap_or(if *id==event.source {(1,0)}else{(2,*id)}));
            }
            let mut destruction_ran=false;
            for source in sources {
                if staged && self.state.battle.as_ref().is_some_and(|b|b.stop_further_card_actions){break;}
                let callback_kind=if source!=event.source {match event.kind{Trigger::Damage=>Trigger::OtherDamage,Trigger::MoveToFrontline=>Trigger::OtherMoveToFrontline,_=>event.kind}}else{event.kind};
                let i = index(self.state, source)?;
                let card = &self.state.cards[i];
                if card.zone == Zone::Hand && self.core.defs[&card.definition].combat.as_ref()
                    .is_some_and(|rules| rules.countermeasure) && self.core.countermeasures_blocked(self.state)
                {
                    continue;
                }
                let bindings = self
                    .core
                    .def(&self.state.cards[i])?
                    .effects
                    .clone()
                    .unwrap_or_default();
                let mut callbacks=bindings.into_iter().map(|b|(b,None)).collect::<Vec<_>>();
                if let Some(script)=&self.state.cards[i].script {
                    for ability in &script.abilities {callbacks.extend(ability.bindings.iter().cloned().map(|b|(b,Some(ability.giver))));}
                }
                for (binding,giver) in callbacks {
                    if binding.on == callback_kind {
                        if event.kind == Trigger::Death && event.destruction_binding.is_some_and(|scope|
                            scope != giver.map_or(DestructionBinding::Intrinsic, DestructionBinding::GrantedBy))
                        {
                            continue;
                        }
                        if let (Some(side), false) = (
                            binding.turn_side,
                            matches!(event.kind, Trigger::StartTurn | Trigger::BeforeStartTurn | Trigger::EndTurn),
                        ) {
                            // Original IsSideActive: the binding only fires on the owner's own
                            // turn (friendly) or the opponent's turn (enemy).
                            let owner = self.state.cards[i].side;
                            let on = match side {
                                RelativeSide::Friendly => self.state.active == owner,
                                RelativeSide::Enemy => self.state.active != owner,
                                RelativeSide::Any => true,
                            };
                            if !on {
                                continue;
                            }
                        }
                        if matches!(event.kind, Trigger::StartTurn | Trigger::BeforeStartTurn | Trigger::EndTurn) {
                            let owner = self.state.cards[i].side;
                            let enabled = match binding.turn_side.unwrap_or(RelativeSide::Friendly)
                            {
                                RelativeSide::Friendly => event.side == Some(owner),
                                RelativeSide::Enemy => event.side == Some(owner.other()),
                                RelativeSide::Any => true,
                            };
                            if !enabled {
                                continue;
                            }
                        }
                        if let Some(area) = binding.active_in {
                            let zone = self.state.cards[i].zone;
                            let active = match area {
                                Area::Board => self.state.cards[i].board(),
                                Area::Hand => zone == Zone::Hand,
                                Area::Deck => zone == Zone::Deck,
                                Area::Support => zone == Zone::Support,
                                Area::Front => zone == Zone::Front,
                                Area::Discard => zone == Zone::Discard,
                                Area::Any => true,
                            };
                            if !active {
                                continue;
                            }
                        } else {
                            let enabled = match event.kind {
                                Trigger::StartTurn
                                | Trigger::BeforeStartTurn
                                | Trigger::EndTurn
                                | Trigger::FrontlineChanged => self.state.cards[i].board(),
                                Trigger::OtherDeath => {
                                    self.state.cards[i].board() || event.dying.contains(&source)
                                }
                                _ => true,
                            };
                            if !enabled {
                                continue;
                            }
                        }
                        let context = Context {
                            source,
                            instigator: if matches!(event.kind,Trigger::Death|Trigger::DestructionTriggered|Trigger::CountermeasureTriggered|Trigger::OtherDiscarded) {event.chosen.filter(|v|*v>0)} else if event.kind==Trigger::Damaged {event.subject} else if event.kind == Trigger::GainedAttack { event.chosen } else {Some(event.source).filter(|v|*v>0)},
                            giver,
                            selected_definition:None,
                            repeated:event.repeated,
                            method:event.method,old_location:event.old_location,new_location:event.new_location,move_reason:event.move_reason,combat_damage:event.combat_damage,counter_damage:event.counter_damage,
                            dying:event.dying.clone(),
                            subject: event.subject,
                            chosen: event.chosen.filter(|v| *v > 0),
                            second_chosen: event.second_chosen,
                            bound: None,
                            created: None,
                            created_all: vec![],
                            saved: vec![],
                            amount: event.amount,
                            event_side: event.side,
                            source_side_override: if source == event.source
                                && matches!(event.kind, Trigger::Death | Trigger::DestructionTriggered) { event.side } else { None },
                        };
                        if event.kind==Trigger::Death {destruction_ran=true;}
                        self.execute(&binding.effects, &context, 0).map_err(|e| {
                            format!(
                                "card {} trigger {:?}: {e}",
                                self.state.cards[i].definition, event.kind
                            )
                        })?;
                    }
                }
            }
            if event.kind==Trigger::Death && destruction_ran {
                let mut notification=Event::local(Trigger::DestructionTriggered,event.source,Some(event.source),event.chosen,0);
                notification.dying=event.dying.clone();notification.repeated=event.repeated;notification.side=event.side;
                notification.destruction_binding = event.destruction_binding;
                self.events.push_front(notification);
            }
            let response=std::mem::replace(&mut self.reply,previous_reply);
            if let Some(ticket)=event.ticket {self.replies.insert(ticket,response);}
            if event.kind==Trigger::DestructionTriggered && !event.repeated && response>0 {
                for _ in 0..response {
                    let mut repeated=Event::local(Trigger::Death,event.source,event.subject,event.chosen,0);
                    repeated.dying=event.dying.clone();repeated.repeated=true;repeated.side=event.side;
                    repeated.destruction_binding = event.destruction_binding;
                    self.events.push_front(repeated);
                }
            }
        }
        self.core.finish(self.state)
    }
    fn side(&self, relative: RelativeSide, ctx: &Context) -> Result<Side> {
        let side = ctx.source_side_override.unwrap_or(self.state.cards[index(self.state, ctx.source)?].side);
        match relative {
            RelativeSide::Friendly => Ok(side),
            RelativeSide::Enemy => Ok(side.other()),
            RelativeSide::Any => Err("Ambiguous operation side".into()),
        }
    }
    fn query(&self, q: &Query, ctx: &Context) -> Result<Vec<i32>> {
        select(self.core, self.state, q, ctx)
    }
    fn targets(&mut self, t: &Target, ctx: &Context, allow_random: bool) -> Result<Vec<i32>> {
        match t {
            Target::Saved => Ok(ctx.saved.clone()),
            Target::Remembered { key } => Ok(self.state.cards[index(self.state, ctx.source)?].script.as_ref()
                .and_then(|script| script.remembered_targets.get(key)).cloned().unwrap_or_default()),
            Target::Id { value } => {
                let id=self.number(value,ctx,0)?;
                Ok(self.state.cards.iter().find(|c|c.id==id).map(|c|c.id).into_iter().collect())
            },
            Target::Source => Ok(vec![ctx.source]),
            Target::PincerPartner => Ok(active_pincer_partner(self.state,
                &self.state.cards[index(self.state, ctx.source)?]).into_iter().collect()),
            Target::Instigator => Ok(ctx.instigator.into_iter().collect()),
            Target::Giver => Ok(ctx.giver.into_iter().collect()),
            Target::First {query}=>first_selected(self.core,self.state,query,ctx),
            Target::Neighbors { target, include_self } => {
                let mut result=vec![];
                for id in self.targets(target,ctx,false)? {
                    if *include_self && !result.contains(&id) {result.push(id);}
                    for neighbor in advanced::adjacent(self.state,id)? {if !result.contains(&neighbor) {result.push(neighbor);}}
                }
                Ok(result)
            },
            Target::Subject => Ok(ctx.subject.into_iter().collect()),
            Target::Chosen => Ok(ctx.chosen.into_iter().collect()),
            Target::SecondChosen => Ok(ctx.second_chosen.into_iter().collect()),
            Target::Bound => Ok(ctx.bound.into_iter().collect()),
            Target::Created => Ok(ctx.created.into_iter().collect()),
            Target::CreatedAll => Ok(ctx.created_all.clone()),
            Target::List { targets } => {
                let mut ids = Vec::new();
                for target in targets {
                    for id in self.targets(target, ctx, allow_random)? {
                        if !ids.contains(&id) { ids.push(id); }
                    }
                }
                Ok(ids)
            }
            Target::All { query } => self.query(query, ctx),
            Target::DestroyedThisTurn { faction } => {
                let side = self.state.cards[index(self.state, ctx.source)?].side;
                Ok(self.state.battle.iter().flat_map(|b| &b.history.destroyed)
                    .filter(|entry| entry.turn == self.state.turn && entry.side == side)
                    .filter(|entry| self.core.defs.get(&entry.definition).is_some_and(|d|
                        !matches!(d.kind, Kind::Order | Kind::Hq) && d.faction.as_deref() == Some(faction)))
                    .map(|entry| entry.card_id).collect())
            }
            Target::LastDestroyedUnit => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                Ok(self.state.battle.iter().flat_map(|battle| battle.history.destroyed.iter().rev())
                    .find(|entry| entry.side == side && self.core.defs.get(&entry.definition)
                        .is_some_and(|definition| !matches!(definition.kind, Kind::Order | Kind::Hq)))
                    .map(|entry| entry.card_id).into_iter().collect())
            }
            Target::FriendlyUnitsDestroyedSince { turn } => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                let first_turn = self.number(turn, ctx, 0)?;
                Ok(self.state.battle.iter().flat_map(|battle| &battle.history.destroyed)
                    .filter(|entry| entry.side == side && entry.turn >= first_turn
                        && self.core.defs.get(&entry.definition).is_some_and(|definition|
                            !matches!(definition.kind, Kind::Order | Kind::Hq)))
                    .map(|entry| entry.card_id).collect())
            }
            Target::Sample { query, count, direct_stream, skip_single } => {
                if !allow_random { return Err("Random target sample is not allowed here".into()); }
                let mut pool = self.query(query, ctx)?;
                let mut selected = Vec::new();
                for _ in 0..(*count).min(pool.len()) {
                    let picked = if *skip_single && pool.len() == 1 {
                        pool.first().copied()
                    } else if *direct_stream {
                        let max = pool.len() as i32 - 1;
                        let index = if let Some(rng) = self.state.battle.as_mut().and_then(|battle| battle.client_random.as_mut()) {
                            rng.range(0, max)?
                        } else {
                            self.state.logic_random.as_mut().ok_or("Random sample needs an authoritative stream")?.range(0, max)?
                        };
                        pool.get(index as usize).copied()
                    } else {
                        self.choose_card(&pool)?
                    };
                    let Some(id) = picked else { break; };
                    pool.retain(|candidate| *candidate != id);
                    selected.push(id);
                }
                Ok(selected)
            }
            Target::Strongest { query } => {
                if !allow_random { return Err("Random selection is unavailable here".into()); }
                let mut highest = None;
                let mut attack = 0;
                for id in select(self.core, self.state, query, ctx)? {
                    let contender = self.state.cards[index(self.state, id)?].attack;
                    if contender > attack || (contender == attack && self.random_inclusive(1)? == 1) {
                        highest = Some(id);
                        attack = contender;
                    }
                }
                Ok(highest.into_iter().collect())
            }
            Target::Random { query } => {
                if !allow_random {
                    return Err(
                        "Random target is not allowed inside a condition/number expression".into(),
                    );
                }
                let ids = self.query(query, ctx)?;
                if ids.is_empty() {
                    return Ok(vec![]);
                }
                Ok(self.choose_card(&ids)?.into_iter().collect())
            }
        }
    }
    fn peek_deck(&self, side: Side, count: usize, units_only: bool) -> Vec<i32> {
        self.state.players[side.index()].deck.iter().copied()
            .filter(|id| !units_only || self.state.cards.iter().find(|c| c.id == *id)
                .is_some_and(|c| !matches!(self.core.defs[&c.definition].kind, Kind::Order | Kind::Hq)))
            .take(count).collect()
    }

    fn draw_peeked(&mut self, id: i32, source: i32, free_with_blitz: bool) -> Result<()> {
        self.draw_specific(id, source, false)?;
        if free_with_blitz {
            let i = index(self.state, id)?;
            let script = self.state.cards[i].script.get_or_insert_with(CardScript::default);
            script.kredit_base = Some(0);
            script.granted_blitz = true;
        }
        Ok(())
    }

    fn random_inclusive(&mut self, maximum: i32) -> Result<i32> {
        if let Some(rng) = self.state.battle.as_mut().and_then(|battle| battle.client_random.as_mut()) {
            return Ok(rng.card_index(maximum as usize + 1)? as i32);
        }
        Ok(self.state.logic_random.as_mut().ok_or("Board rearrangement needs RNG")?.next(maximum + 1))
    }

    fn stream_index(&mut self, count: usize) -> Result<usize> {
        let upper = i32::try_from(count).map_err(|_| "Random range overflow")? - 1;
        if upper < 0 { return Err("Empty random range".into()); }
        let pick = if let Some(rng) = self.state.battle.as_mut().and_then(|battle| battle.client_random.as_mut()) {
            rng.range(0, upper)?
        } else {
            self.state.logic_random.as_mut().ok_or("Unknown RNG state")?.range(0, upper)?
        };
        Ok(pick as usize)
    }

    fn draw_pool_card(&mut self, pool: &[&String]) -> Result<Option<String>> {
        let indices = (0..pool.len() as i32).collect::<Vec<_>>();
        Ok(advanced::choose(self.state, &indices)?.map(|at| pool[at as usize].clone()))
    }

    fn spawn_pool_card(&mut self, card: String, zone: Zone, give_blitz: bool, ctx: &Context, depth: usize) -> Result<()> {
        self.execute(&[Effect::Create { card, zone, give_blitz, muster: false, side: RelativeSide::Friendly, position: None }], ctx, depth + 1)
    }

    fn choose_card(&mut self, candidates: &[i32]) -> Result<Option<i32>> {
        let preferred = candidates.iter().copied().filter(|id|
            self.state.cards.iter().find(|card| card.id == *id).is_some_and(|card|
                !card.suppressed() && self.core.defs[&card.definition].combat.as_ref()
                    .is_some_and(|combat| combat.preferred_random_target)))
            .collect::<Vec<_>>();
        advanced::choose(self.state, if preferred.is_empty() { candidates } else { &preferred })
    }

    fn sample_deck(&mut self, side: RelativeSide, count: usize, ctx: &Context, effects: Vec<Effect>) -> Result<()> {
        let owner = self.state.cards[index(self.state, ctx.source)?].side;
        if self.core.hand_full(self.state, owner) {
            return Ok(());
        }
        let side = self.side(side, ctx)?;
        let mut cards = self.state.cards.iter().filter(|card|
            card.side == side && card.zone == Zone::Deck).map(|card| card.id).collect::<Vec<_>>();
        if let Some(rng) = self.state.battle.as_mut().and_then(|battle| battle.client_random.as_mut()) {
            rng.shuffle(&mut cards)?;
        } else if cards.len() > 1 {
            self.state.logic_random.as_mut().ok_or("Deck selection requires authoritative RNG")?.shuffle(&mut cards);
        }
        cards.truncate(count);
        self.open_selection(ctx, cards.into_iter().map(crate::selection::Candidate::Instance).collect(), false, effects)
    }

    fn open_selection(&mut self, ctx: &Context, candidates: Vec<crate::selection::Candidate>,
        is_effect: bool, effects: Vec<Effect>) -> Result<()> {
        if candidates.is_empty() { return Ok(()); }
        let owner = self.state.cards[index(self.state, ctx.source)?].side;
        // Native selectCardToDraw skips ordinary offers that would create a card in a full hand.
        // Forecast omens auto-play and are exempt from the hand limit.
        if !is_effect && candidates.iter().all(|candidate| matches!(
            candidate, crate::selection::Candidate::Definition(id) if !is_forecast_card(id)
        )) && self.core.hand_full(self.state, owner) {
            return Ok(());
        }
        if self.state.battle.as_ref().is_some_and(|b| b.pending_hand.is_some() || b.pending_selection.is_some()) {
            return Err("Another card choice is pending".into());
        }
        let mut pending = crate::selection::Pending::default();
        pending.open(crate::selection::Prompt { id: self.state.revision as u64, owner, source: ctx.source,
            candidates, min: 1, max: 1, keep_order: true, is_effect })?;
        self.state.battle.as_mut().ok_or("Selection requires battle state")?.pending_selection =
            Some(CardSelection { pending, effects, chosen: ctx.chosen, resume: Some(ctx.clone()) });
        Ok(())
    }

    fn number(&mut self, n: &Number, ctx: &Context, depth: usize) -> Result<i32> {
        self.tick()?;
        read_number(self.core, self.state, n, ctx, depth)
    }
    fn condition(&mut self, c: &Condition, ctx: &Context, depth: usize) -> Result<bool> {
        self.tick()?;
        if depth > 24 {
            return Err("Condition nesting exceeds 24".into());
        }
        match c {
            Condition::HasAbility {target,key,own_source} => Ok(self.targets(target,ctx,false)?.iter().any(|id|index(self.state,*id).is_ok_and(|i|self.state.cards[i].script.as_ref().is_some_and(|s|s.abilities.iter().any(|a|a.key==*key && (!own_source || a.giver==ctx.source)))))),
            Condition::Any { query } => Ok(!self.query(query, ctx)?.is_empty()),
            Condition::EventSide { side } => Ok(ctx.event_side == Some(self.side(*side, ctx)?)),
            Condition::MainFaction { faction } => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                let configured = self.state.battle.as_ref().and_then(|battle| battle.main_factions.as_ref())
                    .map(|factions| factions[side.index()].as_str()).filter(|value| !value.is_empty());
                let main = configured.or_else(|| self.state.cards.iter().find_map(|card| {
                    let def = &self.core.defs[&card.definition];
                    (card.side == side && def.kind == Kind::Hq).then_some(def.faction.as_deref()).flatten()
                }));
                Ok(main.is_some_and(|main| main.eq_ignore_ascii_case(faction)))
            }
            Condition::AllyFaction { faction } => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                Ok(self.state.battle.as_ref().and_then(|battle| battle.ally_factions.as_ref())
                    .is_some_and(|factions| factions[side.index()].eq_ignore_ascii_case(faction)))
            }
            Condition::MemoryExists { target, key } => {
                Ok(self.targets(target, ctx, false)?.into_iter().any(|id| index(self.state,id).is_ok_and(|i| self.state.cards[i].script.as_ref().is_some_and(|s| s.memory.contains_key(key)))))
            }
            Condition::LessOrEqual { left, right } => {
                Ok(self.number(left, ctx, 0)? <= self.number(right, ctx, 0)?)
            }
            Condition::Not { condition } => Ok(!self.condition(condition, ctx, depth + 1)?),
            Condition::And { conditions } => {
                for c in conditions {
                    if !self.condition(c, ctx, depth + 1)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Exists { target } => Ok(!self.targets(target, ctx, false)?.is_empty()),
            Condition::Matches { target, query } => {
                let ids = self.targets(target, ctx, false)?;
                let selected = self.query(query, ctx)?;
                Ok(ids.iter().any(|id| selected.contains(id)))
            }
            Condition::SubjectMatches { query } => Ok(ctx
                .subject
                .is_some_and(|id| self.query(query, ctx).is_ok_and(|ids| ids.contains(&id)))),
            Condition::FrontlineOwned => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                Ok(self
                    .state
                    .cards
                    .iter()
                    .any(|c| c.zone == Zone::Front && c.side == side))
            }
            Condition::FrontlineHasSpace => {
                let side = self.side(RelativeSide::Friendly, ctx)?;
                let mut front = self.state.cards.iter().filter(|card| card.zone == Zone::Front);
                Ok(front.clone().count() < advanced::frontline_capacity(self.core, self.state)
                    && front.all(|card| card.side == side))
            }
            Condition::Pinned { target } => {
                let ids = self.targets(target, ctx, false)?;
                Ok(ids.into_iter().any(|id| {
                    index(self.state, id).is_ok_and(|i| advanced::pinned(&self.state.cards[i]))
                }))
            }
            Condition::Smokescreen { target } => {
                Ok(self.targets(target, ctx, false)?.into_iter().any(|id| {
                    index(self.state, id)
                        .is_ok_and(|i| advanced::smoke(self.core, &self.state.cards[i]))
                }))
            }
        }
    }
    fn deaths(&mut self, killer: i32) -> Result<()> {
        self.deaths_mapped(killer, &BTreeMap::new(), &[])
    }
    fn deaths_mapped(&mut self, killer: i32, killers: &BTreeMap<i32, i32>, combat_order: &[i32]) -> Result<()> {
        let mut dead = self
            .state
            .cards
            .iter()
            .filter(|c| {
                c.board()
                    && c.defense <= 0
                    && self.core.defs[&c.definition].kind != Kind::Hq
                    && !self.leaving.contains(&c.id)
            })
            .map(|c| c.id)
            .collect::<Vec<_>>();
        // ExecuteAttackCard settles the defender before the attacker on mutual destruction.
        if !combat_order.is_empty() {
            dead.sort_by_key(|id| combat_order.iter().position(|card| card == id).unwrap_or(combat_order.len()));
        }
        self.leave_board_mapped(dead, killer, true, killers)
    }
    fn leave_board(&mut self, dead: Vec<i32>, killer: i32, destroyed: bool) -> Result<()> {
        self.leave_board_mapped(dead,killer,destroyed,&BTreeMap::new())
    }
    fn fight(&mut self, first: i32, second: i32, allow_friendly: bool) -> Result<()> {
        let a = &self.state.cards[index(self.state, first)?];
        let b = &self.state.cards[index(self.state, second)?];
        if a.id == b.id || (!allow_friendly && a.side == b.side) || !a.board() || !b.board()
            || a.defense <= 0 || b.defense <= 0
            || [a, b].iter().any(|card| self.core.defs[&card.definition].kind == Kind::Hq)
        {
            return Ok(());
        }
        self.events.push_back(Event::local(Trigger::BeforeFight, first, Some(first), Some(second), 0));
        self.reactions()?;
        let a = &self.state.cards[index(self.state, first)?];
        let b = &self.state.cards[index(self.state, second)?];
        if !a.board() || !b.board() || a.defense <= 0 || b.defense <= 0 { return Ok(()); }
        let damage = |dealer: &Card, victim: &Card| {
            if advanced::immune(self.core, self.state, victim) {
                Ok(0)
            } else {
                self.core.damage_amount_vs(self.state, dealer, dealer.attack, victim, true, false)
            }
        };
        let hits = [(first, second, damage(a, b)?), (second, first, damage(b, a)?)];
        for (dealer, victim, amount) in hits {
            let amount = self.adjust_incoming_damage(dealer, victim, amount)?;
            let index = index(self.state, victim)?;
            let amount = advanced::cap_damage_at_floor(self.core, &self.state.cards[index], amount);
            if amount <= 0 || !self.state.cards[index].board() {
                continue;
            }
            self.state.cards[index].defense -= amount;
            self.events.push_back(Event::local(Trigger::Damage, dealer, Some(victim), None, amount));
            self.events.push_back(Event::local(Trigger::Damaged, victim, Some(dealer), None, amount));
            self.reactions()?;
            if self.state.cards[index].defense <= 0 {
                self.deaths_mapped(dealer, &BTreeMap::from([(victim, dealer)]), &[victim])?;
            } else {
                self.deaths(dealer)?;
            }
        }
        Ok(())
    }

    fn route_damage(&mut self, dealer: i32, victim: i32, amount: i32) -> Result<(i32, i32)> {
        let amount = self.adjust_incoming_damage(dealer, victim, amount)?;
        if amount == 0 { return Ok((victim, 0)); }
        let redirect = self.state.cards.iter().filter_map(|source| {
            let (_, stat, _) = source.script.as_ref()?.pincer_stat?;
            if stat != PairStat::RedirectDamage { return None; }
            let partner = active_pincer_partner(self.state, source)?;
            let destination = if victim == source.id { partner } else if victim == partner { source.id } else { return None; };
            Some((source.id, destination))
        }).min();
        let Some((_, recipient)) = redirect else {
            let target = &self.state.cards[index(self.state, victim)?];
            return Ok((victim, advanced::cap_damage_at_floor(self.core, target, amount)));
        };
        let target = &self.state.cards[index(self.state, recipient)?];
        if advanced::immune(self.core, self.state, target) || !self.core.can_be_buffed(target) {
            return Ok((recipient, 0));
        }
        let amount = self.adjust_incoming_damage(dealer, recipient, amount)?;
        let target = &self.state.cards[index(self.state, recipient)?];
        Ok((recipient, advanced::cap_damage_at_floor(self.core, target, amount)))
    }

    fn adjust_incoming_damage(&mut self, dealer: i32, victim: i32, mut amount: i32) -> Result<i32> {
        if amount <= 0 { return Ok(amount); }
        let dealer_card = &self.state.cards[index(self.state, dealer)?];
        if !matches!(self.core.def(dealer_card)?.kind, Kind::Hq | Kind::Order)
            && self.state.cards.iter().any(|card| card.board() && card.defense > 0 && !card.suppressed()
                && self.core.defs[&card.definition].combat.as_ref()
                    .is_some_and(|rules| rules.caps_unit_damage_at_printed_attack)) {
            amount = amount.min(self.core.def(dealer_card)?.attack);
        }
        let target = &self.state.cards[index(self.state, victim)?];
        let side = target.side;
        let headquarters = self.core.defs[&target.definition].kind == Kind::Hq;
        amount = (amount - self.core.adjacent_damage_reduction(self.state, target)?).max(0);
        if !headquarters && self.core.defs[&self.state.cards[index(self.state, dealer)?].definition].kind == Kind::Order
            && self.state.cards.iter().any(|c| c.side == side && c.board() && c.defense > 0 && !c.suppressed()
                && self.core.defs[&c.definition].combat.as_ref().is_some_and(|m| m.armor_blocks_orders)) {
            let armor = target.script.as_ref().and_then(|m| m.armor_base).unwrap_or_else(||
                if target.suppressed() { 0 } else { self.core.defs[&target.definition].combat.as_ref().map_or(0, |m| m.armor) });
            amount = (amount - armor).max(0);
        }
        if headquarters {
            let defenders = self.state.cards.iter().filter(|c| c.side == side && c.board()
                && c.defense > 0 && !c.suppressed()).filter_map(|c| {
                    self.core.defs[&c.definition].combat.as_ref().map(|combat| (c.zone, combat))
                });
            let mut minimum_defense = 0;
            for (zone, combat) in defenders {
                if (combat.protect_headquarters_on_own_turn && side == self.state.active)
                    || (combat.protect_headquarters_on_enemy_turn && side != self.state.active) {
                    return Ok(0);
                }
                if combat.reduce_headquarters_damage {
                    amount = (amount - 1).max(0);
                }
                if combat.hq_reduction_by_friendly_attack > 0 {
                    let qualifying = self.state.cards.iter().filter(|card| card.side == side
                        && card.board() && card.defense > 0 && card.attack >= combat.hq_reduction_by_friendly_attack
                        && !matches!(self.core.defs[&card.definition].kind, Kind::Hq | Kind::Order)
                        && self.core.can_be_buffed(card)).count() as i32;
                    amount = (amount - qualifying).max(0);
                }
                if zone == Zone::Front && combat.protect_headquarters_in_front {
                    minimum_defense = 1;
                }
            }
            if amount == 0 { return Ok(0); }
            let cap = self.state.cards.iter().filter(|card| card.side == side && card.board()
                && card.defense > 0 && !card.suppressed())
                .filter_map(|card| self.core.defs[&card.definition].combat.as_ref())
                .map(|combat| combat.hq_damage_cap_per_turn).filter(|limit| *limit > 0).min();
            let already_dealt = self.state.battle.as_ref().map_or(0, |battle|
                battle.history.hq_damage(side, self.state.turn));
            let mut damage_limit = cap.map_or(i32::MAX, |limit| (limit - already_dealt).max(0));
            if minimum_defense > 0 { damage_limit = damage_limit.min((target.defense - minimum_defense).max(0)); }
            let protects_hq = |card: &Card| card.side == side
                && self.core.defs[&card.definition].combat.as_ref().is_some_and(|combat| combat.headquarters_damage_counter);
            if self.state.cards.iter().any(|card| protects_hq(card) && card.script.as_ref()
                .and_then(|m| m.memory.get("hq_damage_counter_turn")) == Some(&self.state.turn))
            {
                return Ok(1.min(damage_limit));
            }
            if side != self.state.active && self.state.cards[index(self.state, dealer)?].side != side {
                let counter = self.core.ordered_countermeasures(self.state, false)?.into_iter()
                    .find(|id| index(self.state, *id).is_ok_and(|i| protects_hq(&self.state.cards[i])));
                if let Some(counter) = counter {
                    for other in self.state.cards.iter_mut().filter(|c| c.id != counter && c.zone == Zone::Hand && protects_hq(c)) {
                        if let Some(m) = other.script.as_mut() {
                            m.gotcha_activated = 0;
                            m.memory.remove("kreditsPayed");
                        }
                    }
                    let context = Context { subject: Some(dealer), ..Context::source(counter) };
                    self.execute(&[Effect::TriggerCountermeasure { target: Target::Source,
                        stop_further_actions: false, skip_discarding_order: false, instigator: None }], &context, 0)?;
                    let i = index(self.state, counter)?;
                    self.state.cards[i].script.get_or_insert_with(CardScript::default)
                        .memory.insert("hq_damage_counter_turn".into(), self.state.turn);
                    return Ok(1.min(damage_limit));
                }
            }
            amount = amount.min(damage_limit);
        }
        let escort = self.state.cards.iter()
            .filter(|c| c.id != victim && c.side == side && c.board() && c.defense > 0 && !c.suppressed())
            .filter(|c| self.core.defs[&c.definition].combat.as_ref().is_some_and(|combat|
                (headquarters && combat.escorts_headquarters)
                    || combat.escorts_definition.as_deref() == Some(target.definition.as_str())))
            .map(|c| c.id).min();
        if let Some(escort) = escort.filter(|_| amount > 0) {
            let i = index(self.state, escort)?;
            if !advanced::immune(self.core, self.state, &self.state.cards[i]) {
                self.state.cards[i].defense -= amount;
                self.events.push_back(Event::local(Trigger::Damage, dealer, Some(escort), None, amount));
                self.events.push_back(Event::local(Trigger::Damaged, escort, Some(dealer), None, amount));
                self.reactions()?;
                self.deaths(dealer)?;
                self.reactions()?;
            }
            return Ok(0);
        }
        if headquarters && amount > 0 && self.state.cards[index(self.state, victim)?].defense > 0 {
            let reflection = self.core.ordered_countermeasures(self.state, false)?.into_iter().find(|id| {
                index(self.state, *id).is_ok_and(|i| {
                    let card = &self.state.cards[i];
                    card.side == side && self.core.defs[&card.definition].combat.as_ref()
                        .is_some_and(|combat| combat.reflect_headquarters_damage)
                })
            });
            if let Some(counter) = reflection {
                let target = self.state.cards.iter().find(|card|
                    card.side != side && self.core.defs[&card.definition].kind == Kind::Hq)
                    .ok_or("Cannot reflect damage without an opposing headquarters")?.id;
                let context = Context { subject: Some(dealer), chosen: Some(target), ..Context::source(counter) };
                self.execute(&[
                    Effect::TriggerCountermeasure { target: Target::Source, stop_further_actions: false,
                        skip_discarding_order: false, instigator: None },
                    Effect::Damage { target: Target::Chosen, amount: Number::Constant(amount) },
                ], &context, 0)?;
                return Ok(0);
            }
        }
        if headquarters && amount >= self.state.cards[index(self.state, victim)?].defense {
            let counter = self.core.ordered_countermeasures(self.state, false)?.into_iter().find(|id| {
                index(self.state, *id).is_ok_and(|i| {
                    let card = &self.state.cards[i];
                    card.side == side && self.core.defs[&card.definition].combat.as_ref()
                        .is_some_and(|combat| combat.prevents_lethal_hq_damage)
                })
            });
            if let Some(counter) = counter {
                let context = Context { subject: Some(dealer), chosen: Some(victim), ..Context::source(counter) };
                self.execute(&[
                    Effect::TriggerCountermeasure { target: Target::Source, stop_further_actions: false,
                        skip_discarding_order: false, instigator: None },
                    Effect::NativeStat { target: Target::Chosen, stat: Stat::Defense, amount: Number::Constant(6) },
                ], &context, 0)?;
            }
        }
        Ok(amount)
    }
    fn leave_board_mapped(&mut self, dead: Vec<i32>, killer: i32, destroyed: bool,killers:&BTreeMap<i32,i32>) -> Result<()> {
        self.leave_board_to(dead,killer,destroyed,killers,Zone::Discard,if destroyed {1}else{2},if destroyed {10}else{11})
    }
    fn retreat(&mut self, ids: Vec<i32>, instigator: i32) -> Result<()> {
        let mut front = Vec::new();
        let mut support = Vec::new();
        for id in ids {
            let card = &self.state.cards[index(self.state, id)?];
            if advanced::can_retreat(self.core, card) {
                match card.zone {
                    Zone::Front => front.push(id),
                    Zone::Support => support.push(id),
                    _ => {}
                }
            }
        }
        front.sort_by_key(|id| (advanced::position(self.state, *id), *id));
        support.sort_by_key(|id| (advanced::position(self.state, *id), *id));
        let first_front = front.first().copied();
        let front_count = front.len();
        let support_targets = support.len();
        let mut placements: &[i32] = &[];
        for (offset, id) in support.into_iter().chain(front).enumerate() {
            if offset == support_targets {
                if let Some(first) = first_front {
                    let card = &self.state.cards[index(self.state, first)?];
                    placements = retreat_positions(self.support_count(card.side), front_count);
                }
            }
            let card = self.state.cards[index(self.state, id)?].clone();
            if !advanced::can_retreat(self.core, &card)
                || (!card.suppressed() && self.ask(Trigger::BeforeRetreat, id, id, 0)? > 0)
            {
                continue;
            }
            // Registered observers run before the card moves. Their stop output is
            // logged but ignored by BP_CardFunctions.ApplyMakeCardRetreat.
            self.events.push_back(Event::local(Trigger::OtherRetreat, instigator, Some(id), None, 0));
            self.reactions()?;

            let i = index(self.state, id)?;
            let card = &self.state.cards[i];
            if !advanced::can_retreat(self.core, card) { continue; }
            let support_count = self.support_count(card.side);
            if card.zone == Zone::Front && support_count < 5 {
                let old_location = native_location(card);
                let at = offset.checked_sub(support_targets)
                    .and_then(|i| placements.get(i)).copied().map(|pos| pos.min(support_count as i32));
                self.state.cards[i].moves = (self.state.cards[i].moves - 1).max(0);
                advanced::place(self.state, id, Zone::Support, at)?;
                let new_location = native_location(&self.state.cards[i]);
                for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved] {
                    self.events.push_back(Event::local(kind, id, Some(id), Some(instigator), 0)
                        .movement(old_location, new_location, 9));
                }
                if !self.state.cards.iter().any(|c| c.zone == Zone::Front) {
                    self.events.push_back(Event::global(Trigger::FrontlineChanged, self.state.active));
                }
                self.reactions()?;
            } else {
                self.return_to_hand(id, instigator)?;
            }
        }
        Ok(())
    }

    fn deploy_unit_from_hand_free(&mut self, id: i32, source: i32) -> Result<()> {
        let i = index(self.state, id)?;
        let card = &self.state.cards[i];
        let side = card.side;
        let def = self.core.def(card)?;
        if side != self.state.active || card.zone != Zone::Hand || matches!(def.kind, Kind::Hq | Kind::Order) {
            return Ok(());
        }
        if self.support_count(side) >= 5 {
            self.discard_card(id, source, side)?;
            return self.reactions();
        }
        self.add_unit_from_hand_to_support(id, source)
    }

    fn add_unit_from_hand_to_support(&mut self, id: i32, source: i32) -> Result<()> {
        let i = index(self.state, id)?;
        let card = &self.state.cards[i];
        let def = self.core.def(card)?;
        let old_location = native_location(card);
        let baseline = if card.script.as_ref().is_some_and(|script| script.salvaged.is_some()) {
            def.cost.min(3)
        } else {
            def.cost
        };
        advanced::place(self.state, id, Zone::Support, None)?;
        if let Some(battle) = self.state.battle.as_mut() {
            battle.entered_this_turn.push(id);
        }
        let card = &mut self.state.cards[i];
        card.moves = 0;
        card.attacks = 0;
        let script = card.script.get_or_insert_with(CardScript::default);
        script.card_seen = false;
        script.kredit_base = Some(baseline);
        script.memory.remove("countdown_timer");
        let new_location = native_location(card);
        for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved] {
            self.events.push_back(Event::local(kind, id, Some(id), Some(source), 0)
                .movement(old_location, new_location, 8));
        }
        self.reactions()?;
        for kind in [Trigger::EnterPlay, Trigger::OtherEnterPlay] {
            self.events.push_back(Event::local(kind, id, Some(id), Some(source), 0).method(2));
        }
        self.reactions()?;
        self.core.alpine_entry(self.state, id)

    }

    fn support_count(&self, side: Side) -> usize {
        self.state.cards.iter().filter(|card| card.side == side && card.zone == Zone::Support).count()
    }

    fn change_unit_control(&mut self, id: i32, source: i32, side: Side, destination: Zone,
        release: bool) -> Result<()> {
        let card = self.state.cards[index(self.state, id)?].clone();
        if !card.board() || card.defense <= 0 || card.side == side { return Ok(()); }
        let old_location = native_location(&card);
        let mut moved = card.clone();
        moved.side = side;
        moved.zone = destination;
        let new_location = native_location(&moved);
        let reason = if release { 5 } else { 6 };
        let before_front = self.state.cards.iter().find(|card| card.zone == Zone::Front).map(|card| card.side);
        for (kind, event_source) in [(Trigger::LeaveBoard, id), (Trigger::OtherLeaveBoard, source)] {
            self.events.push_back(Event::local(kind, event_source, Some(id), None, 0)
                .method(5).movement(old_location, new_location, reason));
        }
        self.reactions()?;
        let i = index(self.state, id)?;
        if !self.state.cards[i].board() || self.state.cards[i].side != card.side { return Ok(()); }
        advanced::place(self.state, id, Zone::Discard, None)?;
        let moved = &mut self.state.cards[i];
        moved.side = side;
        moved.script.get_or_insert_with(CardScript::default).original_owner =
            (side != original_owner(&card)).then_some(original_owner(&card));
        if !release {
            moved.moves = 1;
            moved.attacks = advanced::operations(self.core, moved);
        }
        advanced::place(self.state, id, destination, release.then_some(0))?;
        self.clear_pincer_links(&[id]);
        for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved, Trigger::AfterLeaveBoard,
            Trigger::AfterOtherLeaveBoard, Trigger::EnterPlay, Trigger::OtherEnterPlay] {
            let event_source = if matches!(kind, Trigger::AfterOtherLeaveBoard | Trigger::OtherEnterPlay) { source } else { id };
            self.events.push_back(Event::local(kind, event_source, Some(id), Some(source), 0)
                .movement(old_location, new_location, reason));
        }
        let after_front = self.state.cards.iter().find(|card| card.zone == Zone::Front).map(|card| card.side);
        if before_front != after_front {
            let mut event = Event::global(Trigger::FrontlineChanged, self.state.active);
            event.subject = Some(id);
            self.events.push_back(event);
        }
        self.reactions()
    }

    fn clear_pincer_links(&mut self, leaving: &[i32]) {
        for card in &mut self.state.cards {
            if let Some(script) = card.script.as_mut() {
                if leaving.contains(&card.id) || script.pin_protection_partner.is_some_and(|id| leaving.contains(&id)) {
                    script.pin_protection_partner = None;
                }
                if leaving.contains(&card.id) || script.pincer_stat.is_some_and(|(partner, _, _)| leaving.contains(&partner)) {
                    script.pincer_stat = None;
                }
            }
        }
    }

    fn play_free_unit(&mut self, id: i32, zone: Zone, position: Option<i32>, source: i32) -> Result<()> {
        let i = index(self.state, id)?;
        if self.state.cards[i].zone != Zone::Hand
            || matches!(
                self.core.def(&self.state.cards[i])?.kind,
                Kind::Hq | Kind::Order
            )
        {
            return Err("Free play requires a unit in hand".into());
        }
        let side = self.state.cards[i].side;
        let full = if zone == Zone::Support {
            self.state
                .cards
                .iter()
                .filter(|c| c.side == side && c.zone == zone)
                .count()
                >= 5
        } else {
            self.state
                .cards
                .iter()
                .filter(|c| c.zone == Zone::Front)
                .count()
                >= advanced::frontline_capacity(self.core, self.state)
                || self
                    .state
                    .cards
                    .iter()
                    .any(|c| c.zone == Zone::Front && c.side != side)
        };
        if !full {
            advanced::place(self.state, id, zone, position)?;
            if zone==Zone::Front {self.lose_smoke(id)?;}
            let ready = advanced::has_blitz(self.core, &self.state.cards[i]);
            self.state.cards[i].moves = if ready { 1 } else { 0 };
            self.state.cards[i].attacks = if ready {
                advanced::operations(self.core, &self.state.cards[i])
            } else {
                0
            };
            self.core.alpine_entry(self.state,id)?;
            self.events.push_back(Event::local(
                Trigger::EnterPlay,
                id,
                Some(id),
                None,
                0,
            ).method(2));
            self.events.push_back(Event::local(Trigger::OtherEnterPlay,id,Some(id),Some(source),0).method(2));
        }
        Ok(())
    }

    fn return_to_hand(&mut self, id: i32, instigator: i32) -> Result<()> {
        let card = &self.state.cards[index(self.state, id)?];
        if !card.board() || self.core.defs[&card.definition].kind == Kind::Hq {
            return Ok(());
        }
        let owner = original_owner(card);
        let full = self.core.hand_full(self.state, owner);
        let destination = if full { Zone::Discard } else { Zone::Hand };
        self.leave_board_to(vec![id], instigator, false, &BTreeMap::new(), destination, 3, 2)?;
        let i = index(self.state, id)?;
        self.state.cards[i].side = owner;
        if let Some(script) = self.state.cards[i].script.as_mut() { script.original_owner = None; }
        self.reactions()?;
        if !full {
            self.reset_card(id)?;
            let i = index(self.state, id)?;
            self.state.cards[i].script.get_or_insert_with(CardScript::default).card_seen = true;
            self.reactions()?;
        }
        Ok(())
    }

    fn leave_board_to(&mut self,dead:Vec<i32>,killer:i32,destroyed:bool,killers:&BTreeMap<i32,i32>,destination:Zone,method:i32,reason:i32)->Result<()> {
        let before = self
            .state
            .cards
            .iter()
            .find(|c| c.zone == Zone::Front)
            .map(|c| c.side);
        // Original ApplyRemoveCardFromBoard: the leave-board hooks run while the card is still in
        // play, then it moves to the discard pile, then the after-leave hooks, then the
        // destroyed hooks. Only the leave-board hooks run synchronously, so events queued
        // earlier keep their place behind them.
        let old_locations=dead.iter().map(|id|Ok((*id,native_location(&self.state.cards[index(self.state,*id)?])))).collect::<Result<BTreeMap<_,_>>>()?;
        let dying_sides = dead.iter().map(|id| Ok((*id, self.state.cards[index(self.state, *id)?].side)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let mut rescued = BTreeSet::new();
        if destroyed {
            for card in &self.state.cards {
                let Some((partner, PairStat::ReturnToDeck, _)) = card.script.as_ref().and_then(|s| s.pincer_stat)
                    else { continue; };
                let other = &self.state.cards[index(self.state, partner)?];
                if card.board() && other.board() && card.side == other.side && !card.suppressed() && !other.suppressed() {
                    rescued.extend([card.id, partner].into_iter().filter(|id| dead.contains(id)));
                }
            }
        }
        let transition = |id| if rescued.contains(&id) { (Zone::Deck, 4, 3) } else { (destination, method, reason) };
        let destination_locations = dead.iter().map(|id| {
            let mut card = self.state.cards[index(self.state, *id)?].clone();
            card.zone = transition(*id).0;
            if matches!(card.zone, Zone::Hand | Zone::Deck) { card.side = original_owner(&card); }
            Ok((*id, native_location(&card)))
        }).collect::<Result<BTreeMap<_, _>>>()?;
        let queued = std::mem::take(&mut self.events);
        self.leaving.extend(dead.iter().copied());
        if destroyed {
            for id in &dead {
                let killer = killers.get(id).copied().unwrap_or(killer);
                let mut event = Event::local(Trigger::BeforeOtherDeath, killer, Some(*id), None, 0);
                event.combat_damage = killers.contains_key(id);
                self.events.push_back(event);
            }
            self.reactions()?;
        }
        for id in &dead {
            let killer=killers.get(id).copied().unwrap_or(killer);
            let (_, method, reason) = transition(*id);
            self.events
                .push_back(Event::local(Trigger::LeaveBoard, *id, Some(*id), None, 0).method(method).movement(old_locations[id],destination_locations[id],reason));
            self.events.push_back(Event::local(
                Trigger::OtherLeaveBoard,
                killer,
                Some(*id),
                None,
                0,
            ).method(method).movement(old_locations[id],destination_locations[id],reason));
        }
        self.reactions()?;
        self.events = queued;
        for id in &dead {
            let (destination, _, reason) = transition(*id);
            advanced::place(self.state, *id, destination, None)?;
            if matches!(destination, Zone::Hand | Zone::Deck) {
                let index = index(self.state, *id)?;
                self.state.cards[index].side = original_owner(&self.state.cards[index]);
                if let Some(script) = self.state.cards[index].script.as_mut() { script.original_owner = None; }
            }
            if rescued.contains(id) {
                let index = index(self.state, *id)?;
                let owner = self.state.cards[index].side;
                self.state.players[owner.index()].deck.insert(0, *id);
                if let Some(battle) = self.state.battle.as_mut() { battle.positions.insert(*id, 0); }
            }
            for kind in [Trigger::LocationMoved,Trigger::OtherLocationMoved] {self.events.push_back(Event::local(kind,*id,Some(*id),Some(killer),0).movement(old_locations[id],destination_locations[id],reason));}
        }
        self.leaving.retain(|id| !dead.contains(id));
        self.clear_pincer_links(&dead);
        self.core.refresh_auras(self.state, &mut self.events)?;
        for id in &dead {
            let killer=killers.get(id).copied().unwrap_or(killer);
            let (_, method, reason) = transition(*id);
            self.events.push_back(Event::local(
                Trigger::AfterLeaveBoard,
                *id,
                Some(*id),
                None,
                0,
            ).method(method).movement(old_locations[id],destination_locations[id],reason));
            self.events.push_back(Event::local(
                Trigger::AfterOtherLeaveBoard,
                killer,
                Some(*id),
                None,
                0,
            ).method(method).movement(old_locations[id],destination_locations[id],reason));
        }
        for id in dead.iter().filter(|id| rescued.contains(id)) {
            self.reset_card(*id)?;
            let mut event = Event::local(Trigger::DeckChanged, *id, Some(*id), None, 0);
            event.side = Some(self.state.cards[index(self.state, *id)?].side);
            self.events.push_back(event);
        }
        for id in dead.iter().filter(|_| destroyed) {
            let killer=killers.get(id).copied().unwrap_or(killer);
            let c=&self.state.cards[index(self.state,*id)?];
            if let Some(b)=self.state.battle.as_mut() {b.history.record_destroyed(crate::history::DestroyedCard{side:dying_sides[id],card_id:*id,definition:c.definition.clone(),turn:self.state.turn,killer_id:killer});}
            let mut death=Event::local(Trigger::Death,*id,Some(*id),Some(killer),0);
            death.dying=dead.clone();self.events.push_back(death);
            let mut event = Event::local(Trigger::OtherDeath, killer, Some(*id), None, 0);
            event.dying = dead.clone();
            event.combat_damage = killers.contains_key(id);
            self.events.push_back(event);
            let mut settlement=Event::local(Trigger::AfterDestroyed,*id,Some(*id),Some(killer),0);
            settlement.settle_killer=Some(killer);
            self.events.push_back(settlement);
        }
        if before.is_some() && !self.state.cards.iter().any(|c| c.zone == Zone::Front) {
            self.events
                .push_back(Event::global(Trigger::FrontlineChanged, self.state.active));
        }
        Ok(())
    }
    fn convert_card(&mut self,id:i32,source:i32,definition:&str,salvage:Option<Salvaged>,skip_trigger:bool)->Result<Option<i32>> {
        let old=self.state.cards[index(self.state,id)?].clone();
        if self.core.defs[&old.definition].kind==Kind::Hq {return Ok(None);}
        if self.core.def_of(definition)?.kind==Kind::Hq {return Err("Cannot convert a unit/order into headquarters".into());}
        let position=advanced::position(self.state,id);
        let deck_at=self.state.players[old.side.index()].deck.iter().position(|v|*v==id);
        if old.board() {self.leave_board_to(vec![id],source,false,&BTreeMap::new(),Zone::Discard,6,13)?;self.reactions()?;}
        else {advanced::place(self.state,id,Zone::Discard,None)?;}
        self.state.players[old.side.index()].deck.retain(|v|*v!=id);
        let destination=if old.zone==Zone::Discard {Zone::Hand}else{old.zone};
        let full=destination==Zone::Hand && self.core.hand_full(self.state, old.side);
        let new_id=advanced::spawned_id(self.state)?;
        let mut new=self.core.card(new_id,definition,old.side,Zone::Discard)?;
        let gold=old.script.as_ref().is_some_and(|m|m.gold);
        if salvage.is_some() {new.attack=1;new.defense=1;}
        if gold||salvage.is_some(){new.script=Some(CardScript{gold,salvaged:salvage,..Default::default()});}
        if old.board() && advanced::has_blitz(self.core, &new) {
            new.moves = 1;
            new.attacks = advanced::operations(self.core, &new);
        }
        self.state.cards.push(new);
        advanced::place(self.state,new_id,if full {Zone::Discard}else{destination},if old.board(){Some(position)}else{None})?;
        if let Some(battle) = self.state.battle.as_mut() {
            if old.zone == Zone::Hand && !full {
                battle.positions.insert(new_id, position);
            }
            if battle.cancel_order_remove == Some(id) {
                battle.cancel_order_remove = None;
            }
        }
        if destination==Zone::Deck {let deck=&mut self.state.players[old.side.index()].deck;deck.insert(deck_at.unwrap_or(deck.len()).min(deck.len()),new_id);let mut e=Event::local(Trigger::DeckChanged,source,Some(new_id),Some(id),0);e.side=Some(old.side);self.events.push_back(e);self.reactions()?;}
        if destination == Zone::Hand {
            self.events.push_back(Event::local(Trigger::SpawnHand, new_id, Some(new_id), None, 0));
            self.events.push_back(Event::local(Trigger::OtherSpawnHand, source, Some(new_id), None, 0));
            self.reactions()?;
            let replacement_index = index(self.state, new_id)?;
            let replacement = &mut self.state.cards[replacement_index];
            if replacement.zone == Zone::Hand {
                replacement.script.get_or_insert_with(CardScript::default).card_seen = true;
            }
        }
        if old.board() {if let Some(b)=self.state.battle.as_mut(){b.entered_this_turn.push(new_id);}for kind in [Trigger::LocationMoved,Trigger::OtherLocationMoved]{self.events.push_back(Event::local(kind,new_id,Some(new_id),Some(source),0).movement(0,native_location(&self.state.cards[index(self.state,new_id)?]),13));}self.reactions()?;for kind in [Trigger::EnterPlay,Trigger::OtherEnterPlay]{self.events.push_back(Event::local(kind,new_id,Some(new_id),Some(source),0).method(5));self.reactions()?;}}
        if !skip_trigger {self.events.push_back(Event::local(Trigger::OtherConverted,source,Some(new_id),Some(id),0));self.reactions()?;}
        Ok(Some(new_id))
    }
    fn execute(&mut self, effects: &[Effect], ctx: &Context, depth: usize) -> Result<()> {
        if depth > 24 {
            return Err("Runtime effect nesting exceeds 24".into());
        }
        let mut context = ctx.clone();
        let ctx = &mut context;
        for effect in effects {
            let mut creation_salvage=None;
            let mut creation_veteran = None;
            let mut inherited_destruction = None;
            let selected=match effect {
                Effect::PassDestruction { pool } => {
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    if self.state.active == owner || self.support_count(owner) >= 5 {
                        continue;
                    }
                    let candidates: Vec<i32> = (0..pool.len() as i32).collect();
                    let Some(pick) = advanced::choose(self.state, &candidates)? else { continue; };
                    inherited_destruction = Some(pool);
                    Some(Effect::Create { card: pool[pick as usize].clone(), side: RelativeSide::Friendly,
                        zone: Zone::Support, give_blitz: false, muster: false, position: None })
                }
                Effect::CreateSelected {side,zone}=>Some(Effect::Create{card:ctx.selected_definition.clone().ok_or("No static card selected")?,side:*side,zone:*zone,give_blitz:false, muster: false,position:None}),
                Effect::FreshCopy {from,side,zone,give_blitz,position,to_original_owner}=>{
                    let ids=self.targets(from,ctx,false)?;
                    if ids.len()!=1 {return Err("Fresh copy needs exactly one source".into());}
                    let c=&self.state.cards[index(self.state,ids[0])?];
                    creation_salvage=c.script.as_ref().and_then(|m|m.salvaged.as_ref()).map(|m|Salvaged{faction:m.faction.clone(),original_id:0});
                    let side = if *to_original_owner {
                        if original_owner(c) == self.side(RelativeSide::Friendly, ctx)? {
                            RelativeSide::Friendly
                        } else {
                            RelativeSide::Enemy
                        }
                    } else { *side };
                    if *zone == Zone::Deck {
                        Some(Effect::CreateInDeck { card: c.definition.clone(), side, count: Number::Constant(1),
                            bottom: false, shuffle: false, random_position: false })
                    } else {
                        Some(Effect::Create{card:c.definition.clone(),side,zone:*zone,give_blitz:*give_blitz, muster: false,position:position.clone()})
                    }
                },
                Effect::CopyToOwnerDeck { target, count } => {
                    let ids = self.targets(target, ctx, false)?;
                    let Some(id) = ids.first() else { continue; };
                    let card = &self.state.cards[index(self.state, *id)?];
                    let source = &self.state.cards[index(self.state, ctx.source)?];
                    let side = if original_owner(card) == source.side { RelativeSide::Friendly } else { RelativeSide::Enemy };
                    creation_salvage = card.script.as_ref().and_then(|m| m.salvaged.as_ref())
                        .map(|m| Salvaged { faction: m.faction.clone(), original_id: 0 });
                    Some(Effect::CreateInDeck { card: card.definition.clone(), side, count: count.clone(),
                        bottom: false, shuffle: false, random_position: false })
                },
                Effect::SpawnVeteranBeside => {
                    let source = &self.state.cards[index(self.state, ctx.source)?];
                    if !source.board() { continue; }
                    creation_veteran = self.core.def(source)?.veteran_upgrade.clone();
                    if creation_veteran.is_none() { continue; }
                    creation_salvage = source.script.as_ref().and_then(|m| m.salvaged.as_ref()).cloned();
                    Some(Effect::Create { card: source.definition.clone(), side: RelativeSide::Friendly,
                        zone: source.zone, give_blitz: false, muster: false,
                        position: Some(Number::Constant(advanced::position(self.state, source.id) + 1)) })
                },
                _=>None,
            };
            let effect=selected.as_ref().unwrap_or(effect);
            self.tick()?;
            let pending = std::mem::take(&mut self.events);
            match effect {
                Effect::GameplayRule {side,restriction,enabled}=>{let side=self.side(*side,ctx)?;let b=self.state.battle.as_mut().ok_or("Gameplay rule requires battle state")?;b.gameplay_rules.retain(|r|!(r.source==ctx.source&&r.side==side&&r.restriction==*restriction));if *enabled{b.gameplay_rules.push(GameplayRule{source:ctx.source,side,restriction:*restriction});}if b.gameplay_rules.len()>128{return Err("Gameplay rule budget exceeded".into());}},
                Effect::EndMatch {winner}=>{let side=self.side(*winner,ctx)?;let b=self.state.battle.as_mut().ok_or("EndMatch requires battle state")?;b.forced_outcome=Some(if side==Side::Left{"left"}else{"right"}.into());},
                Effect::CampaignObjective {amount}=>{let n=self.number(amount,ctx,0)?;let c=self.state.battle.as_mut().ok_or("Campaign requires battle state")?.campaign.get_or_insert_with(CampaignState::default);c.objective_counter=c.objective_counter.checked_add(n).filter(|n|(0..=100000).contains(n)).ok_or("Invalid campaign objective counter")?;},
                Effect::CampaignStar {id,status}=>{let c=self.state.battle.as_mut().ok_or("Campaign requires battle state")?.campaign.get_or_insert_with(CampaignState::default);if let Some(status)=status{c.star_status.insert(*id,*status);}else{c.stars.insert(*id);}},
                Effect::CampaignMessage {text,once}=>{let c=self.state.battle.as_mut().ok_or("Campaign requires battle state")?.campaign.get_or_insert_with(CampaignState::default);if !*once||!c.messages.contains(text){c.messages.push(text.clone());}if c.messages.len()>1024{return Err("Campaign message budget exceeded".into());}},
                Effect::FreshCopy {..}=>unreachable!("Fresh copy normalized before execution"),
                Effect::PassDestruction { .. } => unreachable!("Destruction transfer normalized before execution"),
                Effect::CopyToOwnerDeck { .. } => unreachable!("Deck copy normalized before execution"),
                Effect::SpawnVeteranBeside => unreachable!("Veteran copy normalized before execution"),
                Effect::DestroyAndPurgeCopies { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        let side = original_owner(card);
                        let definition = card.definition.clone();
                        self.leave_board(vec![id], ctx.source, true)?;
                        let mut hand = self.state.cards.iter()
                            .filter(|card| card.side == side && card.zone == Zone::Hand && card.definition == definition)
                            .map(|card| card.id).collect::<Vec<_>>();
                        hand.sort_by_key(|id| self.state.battle.as_ref()
                            .and_then(|battle| battle.positions.get(id).copied()).unwrap_or(0));
                        for copy in hand {
                            self.discard_card(copy, ctx.source, side)?;
                            self.reactions()?;
                        }
                        let copies = self.state.players[side.index()].deck.iter().copied().filter(|id|
                            self.state.cards.iter().any(|card| card.id == *id && card.definition == definition))
                            .collect::<Vec<_>>();
                        for copy in copies {
                            self.discard_deck_card(side, copy, ctx.source)?;
                        }
                    }
                },
                Effect::SampleCards {pool,count,is_effect,include_spawnable,accumulated_pool,effects}=>{
                    let source_index = index(self.state, ctx.source)?;
                    let source = &self.state.cards[source_index];
                    if pool.is_empty() || (!is_effect && self.core.hand_full(self.state, source.side))
                    {
                        self.events.extend(pending);
                        continue;
                    }
                    let source_reserved=self.core.defs[&source.definition].tags.as_ref().is_some_and(|tags|tags.iter().any(|t|t=="reserved"));
                    for id in pool {
                        let definition = self.core.def_of(id)?;
                        if definition.tags.as_ref().is_some_and(|tags| tags.iter().any(|tag|
                            matches!(tag.as_str(), "stub" | "unsupported" | "not_attainable" | "blacklisted")
                                || (tag == "only_spawnable" && !include_spawnable)
                                || (tag == "reserved" && !source_reserved)))
                        {
                            return Err(format!("Sample pool contains unsupported/ineligible card {id}"));
                        }
                    }
                    let mut pool = if let Some(key) = accumulated_pool {
                        // Some Blueprint cards append to an instance array on every offer.
                        let script = self.state.cards[source_index].script.get_or_insert_with(CardScript::default);
                        let copies = script.memory.entry(key.clone()).or_default();
                        *copies = copies.saturating_add(1);
                        let len = usize::try_from(*copies).ok().and_then(|n| n.checked_mul(pool.len()))
                            .filter(|&n| n <= 10000).ok_or("Accumulated sample pool is too large")?;
                        pool.iter().cycle().take(len).cloned().collect()
                    } else {
                        pool.clone()
                    };
                    if let Some(rng) = self.state.battle.as_mut().and_then(|b| b.client_random.as_mut()) {
                        // The native shuffle advances the stream even for a single candidate.
                        rng.shuffle(&mut pool)?;
                    } else if pool.len() > 1 {
                        let mut ids = (0..pool.len() as i32).collect::<Vec<_>>();
                        self.state.logic_random.as_mut().ok_or("Sample requires authoritative RNG")?.shuffle(&mut ids);
                        pool = ids.iter().map(|i| pool[*i as usize].clone()).collect();
                    }
                    pool.truncate(*count);
                    self.execute(&[Effect::SelectCard {pool,query:None,is_effect:*is_effect,effects:effects.clone()}],ctx,depth+1)?;
                },
                Effect::GiveRandomCombatKeyword {target}=>{
                    for id in self.targets(target,ctx,true)? {
                        let c=&self.state.cards[index(self.state,id)?];if !self.core.can_be_buffed(c){continue;}
                        let combat=self.core.defs[&c.definition].combat.as_ref().cloned().unwrap_or_default();
                        let armor=c.script.as_ref().and_then(|m|m.armor_base).unwrap_or(if c.suppressed(){0}else{combat.armor});
                        let mut pool=vec![];
                        for k in 1..=7 {let present=match k {1=>advanced::has_ambush(self.core,c),2=>advanced::has_blitz(self.core,c),3=>advanced::has_fury(self.core,c),4=>advanced::has_guard(self.core,c),5=>armor>0,6=>advanced::shock(self.core,c),7=>advanced::smoke(self.core,c),_=>false};let forbidden=k==7&&(self.core.defs[&c.definition].kind==Kind::Fighter||advanced::has_guard(self.core,c)||c.zone==Zone::Front);if !present&&!forbidden{pool.push(k);}}
                        let Some(k)=advanced::choose(self.state,&pool)? else{continue;};let target=Target::Id{value:Box::new(Number::Constant(id))};
                        match k {1=>self.keyword(id,ctx.source,Keyword::Ambush,true)?,2=>self.keyword(id,ctx.source,Keyword::Blitz,true)?,3=>self.keyword(id,ctx.source,Keyword::Fury,true)?,4=>self.execute(&[Effect::GrantGuard{target}],ctx,depth+1)?,5=>{let i=index(self.state,id)?;self.state.cards[i].script.get_or_insert_with(CardScript::default).armor_base=Some(armor+1);self.events.push_back(Event::local(Trigger::AbilitiesChanged,id,Some(id),Some(ctx.source),0));},6=>self.execute(&[Effect::GrantShock{target}],ctx,depth+1)?,7=>self.execute(&[Effect::GrantSmokescreen{target}],ctx,depth+1)?,_=>unreachable!()};self.reactions()?;
                    }
                },
                Effect::Convert {target,card,copy_from,skip_trigger}=>{
                    let copy=copy_from.as_ref().map(|t|self.targets(t,ctx,false)).transpose()?.and_then(|ids|ids.first().copied()).map(|id|self.state.cards[index(self.state,id).unwrap()].clone());
                    if copy_from.is_some() && copy.is_none() { continue; }
                    let definition=copy.as_ref().map_or(card.as_str(),|c|c.definition.as_str()).to_string();
                    let salvage=copy.as_ref().and_then(|c|c.script.as_ref()).and_then(|m|m.salvaged.as_ref()).map(|m|Salvaged{faction:m.faction.clone(),original_id:0});
                    let targets = self.targets(target, ctx, true)?;
                    ctx.created=None;ctx.created_all.clear();
                    let mut first = None;
                    for id in targets {
                        if let Some(new) = self.convert_card(id, ctx.source, &definition, salvage.clone(), true)? {
                            first.get_or_insert((id, new));
                            ctx.created = Some(new);
                            ctx.created_all.push(new);
                        }
                    }
                    if let Some((old, new)) = first.filter(|_| !skip_trigger) {
                        self.events.push_back(Event::local(Trigger::OtherConverted, ctx.source, Some(new), Some(old), 0));
                        self.reactions()?;
                    }
                },
                Effect::RandomBranch { branches, direct_stream } => {
                    let chosen = if *direct_stream {
                        self.stream_index(branches.len())?
                    } else {
                        let ids = (0..branches.len() as i32).collect::<Vec<_>>();
                        advanced::choose(self.state, &ids)?.ok_or("Empty random branches")? as usize
                    };
                    self.execute(&branches[chosen], ctx, depth + 1)?;
                }
                Effect::CampaignLevel {amount,set}=>{let amount=self.number(amount,ctx,0)?;let key=self.state.cards[index(self.state,ctx.source)?].definition.clone();let b=self.state.battle.as_mut().ok_or("Campaign level requires battle state")?;let old=b.campaign_levels.get(&key).copied().unwrap_or(0);let next=if *set {amount}else{old.checked_add(amount).ok_or("Campaign level overflow")?};if !(0..=10000).contains(&next){return Err("Campaign level must be 0..10000".into());}b.campaign_levels.insert(key,next);},
                Effect::SourcedOperationCost {target,amount,remove}=>{let amount=self.number(amount,ctx,0)?;if amount.unsigned_abs()>10000 {return Err("Invalid operation delta".into());}for id in self.targets(target,ctx,true)? {let i=index(self.state,id)?;let map=&mut self.state.cards[i].script.get_or_insert_with(CardScript::default).operation_givers;if *remove {map.remove(&ctx.source);}else{map.insert(ctx.source,amount);if map.len()>128{return Err("Operation giver budget exceeded".into());}}for kind in [Trigger::OperationChanged,Trigger::OtherOperationChanged]{self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0));}self.reactions()?;}},
                Effect::SourcedAttack { target, amount, remove } => {
                    let amount = self.number(amount, ctx, 0)?;
                    if amount.unsigned_abs() > 10000 {
                        return Err("Invalid sourced attack delta".into());
                    }
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let grants = &mut self.state.cards[i].script.get_or_insert_with(CardScript::default).attack_givers;
                        if *remove {
                            grants.remove(&ctx.source);
                        } else {
                            grants.insert(ctx.source, amount);
                            if grants.len() > 128 { return Err("Attack giver budget exceeded".into()); }
                        }
                    }
                    self.core.refresh_auras(self.state, &mut self.events)?;
                }
                Effect::ChangePin {target,amount}=> {
                    let amount=self.number(amount,ctx,0)?;
                    if amount.unsigned_abs()>100 {return Err("Invalid pin duration delta".into());}
                    for id in self.targets(target,ctx,true)? {let i=index(self.state,id)?;if self.state.cards[i].board() && !matches!(self.core.defs[&self.state.cards[i].definition].kind,Kind::Hq|Kind::Order) {let m=self.state.cards[i].script.get_or_insert_with(CardScript::default);m.pinned_turns=(m.pinned_turns+amount).clamp(0,5);}}
                },
                Effect::GrantMobilize { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        if self.state.cards[i].board() && !self.state.cards[i].suppressed() {
                            self.state.cards[i].script.get_or_insert_with(CardScript::default).mobilize = Some(true);
                            self.events.push_back(Event::local(Trigger::AbilitiesChanged, id, Some(id), Some(ctx.source), 0));
                        }
                    }
                }
                Effect::StripPatrolKeywords { target } => {
                    for id in self.targets(target, ctx, true)? {
                        self.lose_smoke(id)?;
                        let i = index(self.state, id)?;
                        let script = self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        script.guard_removed = true;
                        script.guard_givers.clear();
                        script.granted_guard = false;
                        script.destruction_removed = true;
                        self.events.push_back(Event::local(Trigger::AbilitiesChanged, id, Some(id), Some(ctx.source), 0));
                    }
                }
                Effect::RemoveDestruction { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        self.state.cards[i].script.get_or_insert_with(CardScript::default).destruction_removed = true;
                        self.events.push_back(Event::local(Trigger::AbilitiesChanged, id, Some(id), Some(ctx.source), 0));
                    }
                }
                Effect::PairPinProtection { partner } => {
                    if let Some(id) = self.targets(partner, ctx, false)?.first().copied() {
                        let i = index(self.state, ctx.source)?;
                        self.state.cards[i].script.get_or_insert_with(CardScript::default).pin_protection_partner = Some(id);
                        for recipient in [ctx.source, id] {
                            self.events.push_back(Event::local(Trigger::PincerReceived, recipient, Some(recipient), Some(ctx.source), 0));
                        }
                        self.reactions()?;
                    }
                }
                Effect::PairStat { partner, stat, amount } => {
                    if let Some(partner) = self.targets(partner, ctx, true)?.first().copied() {
                        let source = index(self.state, ctx.source)?;
                        self.state.cards[source].script.get_or_insert_with(CardScript::default)
                            .pincer_stat = Some((partner, *stat, *amount));
                        self.core.refresh_auras(self.state, &mut self.events)?;
                        for recipient in [ctx.source, partner] {
                            self.events.push_back(Event::local(Trigger::PincerReceived, recipient, Some(recipient), Some(ctx.source), 0));
                        }
                        self.reactions()?;
                    }
                }
                Effect::GrantTemporaryExcess { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        self.state.cards[i].script.get_or_insert_with(CardScript::default).temp_excess_damage = true;
                    }
                }
                Effect::StripProtection { target, smoke_only, preserve_guard } => {
                    for id in self.targets(target, ctx, true)? {
                        if *smoke_only {
                            let i = index(self.state, id)?;
                            if let Some(script) = self.state.cards[i].script.as_mut() {
                                script.smoke_givers.retain(|giver| *giver != ctx.source);
                            }
                        } else {
                            self.lose_smoke(id)?;
                            let i = index(self.state, id)?;
                    let card = &mut self.state.cards[i];
                            let script = card.script.get_or_insert_with(CardScript::default);
                            script.ambush_removed = true;
                            script.ambush_givers.clear();
                            if !preserve_guard {
                                script.guard_removed = true;
                                script.guard_givers.clear();
                                script.granted_guard = false;
                            }
                            self.events.push_back(Event::local(Trigger::AbilitiesChanged, id, Some(id), Some(ctx.source), 0));
                        }
                    }
                }
                Effect::AdvanceUnits { target, forced } => {
                    for id in self.targets(target, ctx, true)? {
                        let c = &self.state.cards[index(self.state, id)?];
                        let side = c.side;
                        let mut front = self.state.cards.iter().filter(|c| c.zone == Zone::Front).peekable();
                        let vacant = front.peek().is_none();
                        let full = front.clone().count() >= advanced::frontline_capacity(self.core, self.state) || front.any(|c| c.side != side);
                        if *forced {
                            if !advanced::can_advance(self.core, self.state, c) { continue; }
                        } else if c.zone != Zone::Support || full || advanced::pinned(c) {
                            continue;
                        }
                        advanced::place(self.state, id, Zone::Front, None)?;
                        self.lose_smoke(id)?;
                        self.core.refresh_auras(self.state, &mut self.events)?;
                        if vacant {
                            let mut event = Event::global(Trigger::FrontlineChanged, side);
                            event.subject = Some(id);
                            self.events.push_back(event);
                        }
                        if *forced {
                            for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved] {
                                self.events.push_back(Event::local(kind, id, Some(id), Some(ctx.source), 0)
                                    .movement(5 + side.index() as i32, 7, 0));
                            }
                        }
                        self.events.push_back(Event::local(Trigger::MoveToFrontline, id, Some(id), None, 0));
                        self.reactions()?;
                    }
                }
                Effect::RecordDamageDealer { reset, remove } => {
                    let source = index(self.state, ctx.source)?;
                    let script = self.state.cards[source].script.get_or_insert_with(CardScript::default);
                    if *reset {
                        script.damage_dealers.clear();
                    } else if let Some(id) = ctx.subject {
                        if *remove { script.damage_dealers.retain(|dealer| *dealer != id); }
                        else if !script.damage_dealers.contains(&id) { script.damage_dealers.push(id); }
                    }
                }
                Effect::DamageRecordedDealers { amount } => {
                    let source = index(self.state, ctx.source)?;
                    let ids = self.state.cards[source].script.as_ref().map(|script| script.damage_dealers.clone())
                        .unwrap_or_default();
                    let target = Target::Saved;
                    let child = Context { saved: ids, ..ctx.clone() };
                    self.execute(&[Effect::Damage { target, amount: amount.clone() }], &child, depth + 1)?;
                }
                Effect::RecoverLastDestroyedUnit => {
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    if let Some(id) = self.state.battle.as_ref().and_then(|battle| battle.history.destroyed.iter().rev()
                        .find(|record| record.side == owner && self.core.defs.get(&record.definition)
                            .is_some_and(|def| !matches!(def.kind, Kind::Hq | Kind::Order))).map(|record| record.card_id))
                    {
                        self.execute(&[Effect::FreshCopy { from: Target::Id { value: Box::new(Number::Constant(id)) },
                            side: RelativeSide::Friendly, zone: Zone::Hand, give_blitz: false, position: None,
                            to_original_owner: false }], ctx, depth+1)?;
                    }
                }
                Effect::DiscardTopEvenOperation { count } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    let mut even = 0;
                    for _ in 0..*count {
                        let Some(id) = self.state.players[side.index()].deck.first().copied() else { break; };
                        let cost = advanced::base_cost(self.core, &self.state.cards[index(self.state,id)?]);
                        self.discard_top(side, 1, ctx.source)?;
                        even += i32::from(cost % 2 == 0);
                    }
                    self.execute(&[Effect::OperationCost { target: Target::Source,
                        amount: Number::Constant(-even), temporary: false }], ctx, depth+1)?;
                }
                Effect::ReplaceBoardUnits { card } => {
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    let front_owner = self.state.cards.iter().find(|unit| unit.zone == Zone::Front).map(|unit| unit.side);
                    let front = (Zone::Front, front_owner.unwrap_or(owner));
                    let rows = [(Zone::Support, owner), front, (Zone::Support, owner.other())];
                    let per_row = rows.map(|(zone, side)| self.state.cards.iter().filter(|unit|
                        unit.side == side && unit.zone == zone && unit.defense > 0 && self.core.can_be_buffed(unit)
                         && !matches!(self.core.defs[&unit.definition].kind, Kind::Hq | Kind::Order))
                        .map(|unit| unit.id).collect::<Vec<_>>());
                    for ids in &per_row { self.leave_board(ids.clone(), ctx.source, false)?; self.reactions()?; }
                    for ((zone, side), ids) in rows.into_iter().zip(per_row) {
                        for _ in ids {
                            self.execute(&[Effect::Create { card: card.clone(), zone,
                                side: if side == owner { RelativeSide::Friendly } else { RelativeSide::Enemy },
                                give_blitz: false, muster: false, position: None }], ctx, depth+1)?;
                            self.reactions()?;
                        }
                    }
                }
                Effect::CopyLastDestroyedGroundUnit => {
                    let side = self.state.cards[index(self.state, ctx.source)?].side;
                    // The client records destroyed units from the sub-actions after card callbacks run.
                    let found = self.state.battle.as_ref().and_then(|battle| battle.history.destroyed.iter()
                        .take(self.previous_destructions).rev()
                        .find(|record| record.side == side && record.card_id != ctx.source
                            && self.core.defs.get(&record.definition).is_some_and(|definition|
                                matches!(definition.kind, Kind::Infantry | Kind::Tank | Kind::Artillery))));
                    if let Some(record) = found {
                        self.execute(&[Effect::Create { card: record.definition.clone(), side: RelativeSide::Friendly,
                            zone: Zone::Support, give_blitz: false, muster: false, position: None }], ctx, depth + 1)?;
                    }
                }
                Effect::RecruitDeckInfantry => {
                    let side = self.state.cards[index(self.state, ctx.source)?].side;
                    let infantry = self.state.cards.iter().find(|card| card.side == side && card.zone == Zone::Deck
                        && advanced::faction(self.core, card) == Some("Soviet")
                        && self.core.defs[&card.definition].kind == Kind::Infantry).cloned();
                    if let Some(card) = infantry {
                        let effect = Effect::Create { card: card.definition.clone(), side: RelativeSide::Friendly,
                            zone: Zone::Support, give_blitz: false, muster: false, position: Some(Number::Constant(0)) };
                        let first_new = self.state.cards.len();
                        self.execute(&[effect], ctx, depth + 1)?;
                        if card.script.as_ref().is_some_and(|script| script.gold) {
                            if let Some(created) = self.state.cards.get_mut(first_new) {
                                created.script.get_or_insert_with(CardScript::default).gold = true;
                            }
                        }
                        self.discard_deck_card(side, card.id, 0)?;
                    }
                }
                Effect::DeployFromHandFree { target } => {
                    if let Some(id) = self.targets(target, ctx, false)?.first().copied() {
                        self.deploy_unit_from_hand_free(id, ctx.source)?;
                    }
                }
                Effect::ConvertRandomSameCost { target, pool } => {
                    if let Some(id) = self.targets(target, ctx, false)?.first().copied() {
                        let card = &self.state.cards[index(self.state, id)?];
                        if card.zone != Zone::Hand { continue; }
                        let cost = advanced::base_cost(self.core, card);
                        let choices: Vec<_> = pool.iter().filter(|name| self.core.defs[*name].cost == cost).collect();
                        let indices = (0..choices.len() as i32).collect::<Vec<_>>();
                        if let Some(at) = advanced::choose(self.state, &indices)? {
                            self.convert_card(id, ctx.source, choices[at as usize], None, false)?;
                        }
                    }
                }
                Effect::ReplaceFromStaticPool { target, replacement, give_blitz } => {
                    if let Some(id) = self.targets(target, ctx, false)?.first().copied() {
                        let sacrifice = &self.state.cards[index(self.state, id)?];
                        if !sacrifice.board() || sacrifice.defense <= 0 { continue; }
                        let zone = sacrifice.zone;
                        let choices = replacement_candidates(self.core, sacrifice, replacement).collect::<Vec<_>>();
                        if let Some(card) = self.draw_pool_card(&choices)? {
                            self.execute(&[Effect::Destroy { target: Target::Id { value: Box::new(Number::Constant(id)) } }], ctx, depth + 1)?;
                            self.spawn_pool_card(card, zone, *give_blitz, ctx, depth)?;
                        }
                    }
                }
                Effect::SpawnStaticCostCombination { pool, combinations } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    let slots = self.state.players[side.index()].max_kredits.clamp(3, 24);
                    let mut buckets = BTreeMap::<i32, Vec<&String>>::new();
                    for name in pool { buckets.entry(self.core.defs[name].cost).or_default().push(name); }
                    let combos = (3..=slots).rev().find_map(|slots| {
                        let eligible = combinations.iter().filter(|group| group.slots == slots)
                            .flat_map(|group| &group.choices)
                            .filter(|row| row.iter().all(|cost| buckets.contains_key(cost)))
                            .collect::<Vec<_>>();
                        (!eligible.is_empty()).then_some(eligible)
                    });
                    if let Some(combos) = combos {
                        // The native cost-table roll uses the same burn as GetRandomCard.
                        let combo = self.random_inclusive(combos.len() as i32 - 1)? as usize;
                        let mut picked = Vec::new();
                        for cost in combos[combo] {
                            if let Some(card) = self.draw_pool_card(&buckets[cost])? { picked.push(card); }
                        }
                        for card in picked { self.spawn_pool_card(card, Zone::Support, false, ctx, depth)?; }
                    }
                }
                Effect::SpawnStaticAttackPair { pool, total } => {
                    let mut possible = (0..=*total).collect::<Vec<_>>();
                    for _ in 0..=total / 2 {
                        let Some(attack) = advanced::choose(self.state, &possible)? else { break; };
                        let other = total - attack;
                        let bucket = |value| pool.iter().filter(|name| self.core.defs[*name].attack == value).collect::<Vec<_>>();
                        let (first, second) = (bucket(attack), bucket(other));
                        // Equal values fill only the first bucket, leaving no pair.
                        if attack == other || first.is_empty() || second.is_empty() {
                            possible.retain(|value| *value != attack && *value != other);
                            continue;
                        }
                        let a = self.draw_pool_card(&first)?.ok_or("Missing first static unit")?;
                        let b = self.draw_pool_card(&second)?.ok_or("Missing second static unit")?;
                        for card in [a, b] { self.spawn_pool_card(card, Zone::Front, false, ctx, depth)?; }
                        break;
                    }
                }
                Effect::SpawnStaticChoices { pools, count, place_beside_headquarters, damage_headquarters } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    if self.support_count(side) >= 5 { continue; }
                    let headquarters = self.state.cards.iter().find(|card| card.side == side
                        && self.core.defs[&card.definition].kind == Kind::Hq).ok_or("Missing headquarters")?.id;
                    let limit = self.number(count, ctx, 0)?.clamp(0, pools.len() as i32) as usize;
                    let mut picked = Vec::with_capacity(pools.len());
                    for pool in pools {
                        if let Some(card) = self.draw_pool_card(&pool.iter().collect::<Vec<_>>())? { picked.push(card); }
                    }
                    for card in picked.into_iter().take(limit) {
                        if self.support_count(side) >= 5 { break; }
                        let position = place_beside_headquarters.then(|| Number::Constant(advanced::position(self.state, headquarters) + 1));
                        let defense = self.core.defs[&card].defense;
                        self.execute(&[Effect::Create { card, zone: Zone::Support, give_blitz: false, muster: false,
                            side: RelativeSide::Friendly, position }], ctx, depth + 1)?;
                        if *damage_headquarters {
                            self.execute(&[Effect::Damage { target: Target::Id { value: Box::new(Number::Constant(headquarters)) },
                                amount: Number::Constant(defense) }], ctx, depth + 1)?;
                        }
                    }
                }
                Effect::RadarAlert { pool, target } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    if self.support_count(side) >= 5 { continue; }
                    let Some(id) = self.targets(target, ctx, false)?.first().copied() else { continue; };
                    let target = &self.state.cards[index(self.state, id)?];
                    let mut cost = target.script.as_ref().map_or_else(|| advanced::play_cost(self.core, self.state, target),
                        |script| script.played_kredit_cost);
                    let maximum = pool.iter().map(|name| self.core.defs[name].cost).max().ok_or("Empty radar pool")?;
                    for _ in 0..512 {
                        let bucket = pool.iter().filter(|name| self.core.defs[*name].cost == cost).collect::<Vec<_>>();
                        if let Some(card) = self.draw_pool_card(&bucket)? {
                            self.execute(&[Effect::TriggerCountermeasure { target: Target::Source, stop_further_actions: false,
                                skip_discarding_order: false, instigator: Some(Target::Subject) }], ctx, depth + 1)?;
                            self.spawn_pool_card(card, Zone::Support, false, ctx, depth)?;
                            break;
                        }
                        cost = if cost > maximum { maximum } else { cost + if self.stream_index(2)? == 1 { 1 } else { -1 } };
                    }
                }
                Effect::RollReinforcement { target } => {
                    if let Some(id) = self.targets(target, ctx, false)?.first().copied() {
                        loop {
                            self.tick()?;
                            let roll = advanced::choose(self.state, &[0, 1, 2])?.ok_or("Empty reinforcement roll")?;
                            let unit = &self.state.cards[index(self.state, id)?];
                            match roll {
                                1 if !advanced::has_blitz(self.core, unit) => {
                                    self.keyword(id, ctx.source, Keyword::Blitz, true)?;
                                    break;
                                }
                                2 if !advanced::has_ambush(self.core, unit) => {
                                    self.keyword(id, ctx.source, Keyword::Ambush, true)?;
                                    break;
                                }
                                0 => {
                                    let target = Target::Id { value: Box::new(Number::Constant(id)) };
                                    self.execute(&[Effect::NativeStat { target: target.clone(), stat: Stat::Attack,
                                        amount: Number::Constant(1) }, Effect::NativeStat { target, stat: Stat::Defense,
                                        amount: Number::Constant(1) }], ctx, depth + 1)?;
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Effect::RepeatDeployment { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        let def = self.core.def(card)?;
                        if card.board() && !card.suppressed() && def.has_deployment && def.targeting.is_none()
                            && def.choose_one_count == 0 {
                            self.events.push_back(Event::local(Trigger::Deploy, id, Some(id), None, 0));
                            self.reactions()?;
                        }
                    }
                }
                Effect::GrantArmor { target, amount } => {
                    let amount = self.number(amount, ctx, 0)?;
                    if !(0..=10000).contains(&amount) { return Err("Invalid armor grant".into()); }
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let card = &self.state.cards[i];
                        if !card.board() || card.defense <= 0 || !self.core.can_be_buffed(card) { continue; }
                        let printed = if card.suppressed() { 0 } else {
                            self.core.def(card)?.combat.as_ref().map_or(0, |combat| combat.armor)
                        };
                        let script = self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        script.armor_base = Some((script.armor_base.unwrap_or(printed) + amount).min(100000));
                        self.events.push_back(Event::local(Trigger::AbilitiesChanged, id, Some(id), Some(ctx.source), 0));
                        self.reactions()?;
                    }
                }
                Effect::MarkHandSeen { target } => {
                    for id in self.targets(target, ctx, false)? {
                        let i = index(self.state, id)?;
                        if self.state.cards[i].zone == Zone::Hand {
                            self.state.cards[i].script.get_or_insert_with(CardScript::default).card_seen = true;
                        }
                    }
                }
                Effect::MakeVeteran {target}=> {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;let old=&self.state.cards[i];let original=self.core.def(old)?;
                        let Some(upgrade_id)=&original.veteran_upgrade else {continue;};
                        if old.script.as_ref().is_some_and(|m|m.veteran_definition.is_some()) || !old.board() || old.defense<=0 {continue;}
                        let upgrade=self.core.defs.get(upgrade_id).ok_or("Missing Veteran upgrade")?;
                        let had_blitz = advanced::has_blitz(self.core, old);
                        let attacks_made = old.script.as_ref().map_or(0, |script| script.attacks_made);
                        let gains_fury_attack = !advanced::has_fury(self.core, old) && attacks_made < 2
                            && (old.attacks > 0 || attacks_made == 1)
                            && upgrade.combat.as_ref().is_some_and(|rules| rules.fury);
                        let fresh = self.state.battle.as_ref().is_some_and(|battle| battle.entered_this_turn.contains(&id));
                        let transition=crate::card_transition::make_veteran(old,original,upgrade,crate::card_transition::VeteranPolicy{has_veteran_upgrade:true,already_veteran:false,has_custom_guard_ability:old.script.as_ref().is_some_and(|m|m.abilities.iter().any(|a|a.key=="guard"))})?;
                        let guard=transition.guard_override;let lose_smoke=transition.remove_smokescreen;
                        self.state.cards[i]=transition.card;
                        let script=self.state.cards[i].script.as_mut().unwrap();script.veteran_definition=Some(transition.veteran_definition);script.armor_base=Some(transition.armor_base);
                        script.operation_base=Some(transition.operation_base-script.operation_buff);
                        if let Some(guard) = guard {
                            script.veteran_guard = Some(guard);
                            script.guard_removed = false;
                        }
                        if gains_fury_attack {
                            self.state.cards[i].attacks += 1;
                        }
                        advanced::update_blitz_readiness(self.core, &mut self.state.cards[i], fresh, had_blitz);
                        if lose_smoke {self.lose_smoke(id)?;}
                        for kind in [Trigger::OtherBecomingVeteran,Trigger::AbilitiesChanged,Trigger::BecomingVeteran] {self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0));self.reactions()?;}
                    }
                },
                Effect::SwapControl { first, second } => {
                    let (Some(a), Some(b)) = (self.targets(first, ctx, false)?.first().copied(),
                        self.targets(second, ctx, false)?.first().copied()) else { continue; };
                    let (left, right) = (&self.state.cards[index(self.state, a)?],
                        &self.state.cards[index(self.state, b)?]);
                    if !self.core.can_swap_control(self.state, left, right) { continue; }
                    let (left_side, right_side) = (left.side, right.side);
                    let first_on_front = left.zone == Zone::Front;
                    if !first_on_front && self.support_count(right_side) < 5 {
                        self.change_unit_control(a, ctx.source, right_side, Zone::Support, false)?;
                        self.change_unit_control(b, ctx.source, left_side, Zone::Support, false)?;
                    } else {
                        self.change_unit_control(b, ctx.source, left_side, Zone::Support, false)?;
                        self.change_unit_control(a, ctx.source, right_side, Zone::Support, false)?;
                    }
                }
                Effect::MusterCopy { target, side } => {
                    ctx.created = None;
                    if let Some(id) = self.targets(target, ctx, true)?.first() {
                        let card = self.state.cards[index(self.state, *id)?].definition.clone();
                        self.execute(&[Effect::Create { card, side: *side, zone: Zone::Support,
                            position: None, give_blitz: false, muster: true }], ctx, depth + 1)?;
                    }
                }
                Effect::CancelCardEffect => {
                    if let Some(battle) = self.state.battle.as_mut() {
                        battle.stop_further_card_actions = true;
                    }
                }
                Effect::TakeControl { target, temporary } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        let Some(destination) = capture_destination(self.state, card, side) else { continue; };
                        let previous = (id, card.side, card.zone);
                        self.change_unit_control(id, ctx.source, side, destination, false)?;
                        if *temporary {
                            let source = index(self.state, ctx.source)?;
                            self.state.cards[source].script.get_or_insert_with(CardScript::default)
                                .controlled_unit = Some(previous);
                        }
                    }
                }
                Effect::ReleaseControl { to_hand } => {
                    let source = index(self.state, ctx.source)?;
                    let controller = self.state.cards[source].side;
                    if let Some((id, owner, row)) = self.state.cards[source].script.as_mut()
                        .and_then(|script| script.controlled_unit.take())
                    {
                        let card = &self.state.cards[index(self.state, id)?];
                        if card.board() && card.side == controller && card.defense > 0 {
                            if *to_hand {
                                self.return_to_hand(id, ctx.source)?;
                            } else {
                                let frontline_blocked = row == Zone::Front && self.state.cards.iter()
                                    .any(|unit| unit.id != id && unit.zone == Zone::Front && unit.side != owner);
                                let destination = if frontline_blocked { Zone::Support } else { row };
                                let retreat_to_hand = destination == Zone::Support && self.support_count(owner) >= 5;
                                self.change_unit_control(id, ctx.source, owner, destination, true)?;
                                if retreat_to_hand { self.return_to_hand(id, ctx.source)?; }
                            }
                        }
                    }
                }
                Effect::DrawEnemyTop => {
                    ctx.created = None;
                    ctx.created_all.clear();
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    let enemy = owner.other();
                    if let Some(id) = self.state.players[enemy.index()].deck.first().copied() {
                        self.state.players[enemy.index()].deck.remove(0);
                        let full = self.core.hand_full(self.state, owner);
                        let i = index(self.state, id)?;
                        let card = &mut self.state.cards[i];
                        let original = original_owner(card);
                        card.script.get_or_insert_with(CardScript::default).original_owner = Some(original);
                        card.side = owner;
                        advanced::place(self.state, id, if full { Zone::Discard } else { Zone::Hand }, None)?;
                        let mut changed = Event::local(Trigger::DeckChanged, ctx.source, Some(id), None, 0);
                        changed.side = Some(enemy);
                        self.events.push_back(changed);
                        if !full {
                            ctx.created = Some(id);
                            ctx.created_all.push(id);
                            self.events.push_back(Event::local(Trigger::Drawn, id, Some(id), None, 0));
                            self.events.push_back(Event::local(Trigger::OtherDrawn, id, Some(id), None, 0));
                            self.reactions()?;
                            self.core.queue_auto_play(self.state, id)?;
                        }
                    }
                }
                Effect::DrawCards { target, seen } => {
                    for id in self.targets(target, ctx, true)? {
                        self.draw_specific(id, ctx.source, *seen)?;
                    }
                }
                Effect::DiscardDeckCards { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let side = self.state.cards[index(self.state, id)?].side;
                        self.discard_deck_card(side, id, ctx.source)?;
                    }
                }
                Effect::DiscardCards {target}=> {
                    for id in self.targets(target,ctx,false)? {
                        let c=&self.state.cards[index(self.state,id)?];let side=c.side;
                        match c.zone {
                            Zone::Deck=>{let deck=&mut self.state.players[side.index()].deck;deck.retain(|v|*v!=id);deck.insert(0,id);self.discard_top(side,1,ctx.source)?;},
                            Zone::Hand=>{self.discard_card(id,ctx.source,side)?;self.reactions()?;},
                            _=>{}
                        }
                    }
                },
                Effect::LoseGuard {target}=>{
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let m=self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        m.guard_removed=true;m.guard_givers.clear();m.granted_guard=false;
                    }
                },
                Effect::Retreat { target } => {
                    let ids = self.targets(target, ctx, true)?;
                    self.retreat(ids, ctx.source)?;
                }
                Effect::ReturnToHand { target } => {
                    for id in self.targets(target, ctx, true)? {
                        self.return_to_hand(id, ctx.source)?;
                    }
                }
                Effect::ResetOperations { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let card = &mut self.state.cards[i];
                        if card.board() && self.core.defs[&card.definition].kind != Kind::Hq {
                            card.moves = 1;
                            card.attacks = advanced::operations(self.core, card);
                        }
                    }
                }
                Effect::MoveCard {target,zone,reset,top}=>{
                    for id in self.targets(target,ctx,true)? {
                        let old=self.state.cards[index(self.state,id)?].clone();
                        let side = if *zone == Zone::Deck { original_owner(&old) } else { old.side };
                        if self.core.defs[&old.definition].kind==Kind::Hq {return Err("Cannot move headquarters".into());}
                        if old.zone==*zone {continue;}
                        let full=match zone{Zone::Hand=>self.core.hand_full(self.state, side),Zone::Support=>self.state.cards.iter().filter(|c|c.side==side&&c.zone==*zone).count()>=5,Zone::Front=>self.state.cards.iter().filter(|c|c.zone==Zone::Front).count()>=advanced::frontline_capacity(self.core, self.state)||self.state.cards.iter().any(|c|c.zone==Zone::Front&&c.side!=side),_=>false};
                        let destination=if full {Zone::Discard}else{*zone};
                        if old.board() {
                            let (method, reason) = match zone {
                                Zone::Hand => (3, 11),
                                Zone::Deck => (4, 3),
                                _ => (2, 11),
                            };
                            self.leave_board_to(vec![id], ctx.source, false, &BTreeMap::new(), destination, method, reason)?;
                            self.reactions()?;
                        } else {
                            if destination == Zone::Deck {
                                let index = index(self.state, id)?;
                                let card = &mut self.state.cards[index];
                                card.side = side;
                                if let Some(script) = card.script.as_mut() { script.original_owner = None; }
                            }
                            advanced::place(self.state, id, destination, None)?;
                        }
                        for p in &mut self.state.players {p.deck.retain(|v|*v!=id);}
                        if *reset{self.reset_card(id)?;self.reactions()?;}
                        if destination==Zone::Deck {if *top {self.state.players[side.index()].deck.insert(0,id);} else {self.state.players[side.index()].deck.push(id);}let mut e=Event::local(Trigger::DeckChanged,ctx.source,Some(id),None,0);e.side=Some(side);self.events.push_back(e);}
                        if matches!(destination,Zone::Support|Zone::Front) {for kind in [Trigger::EnterPlay,Trigger::OtherEnterPlay]{self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0).method(if old.zone==Zone::Hand{2}else{3}));}}
                    }
                },
                Effect::MoveToTopOfDeck { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        if card.zone != Zone::Deck { continue; }
                        let side = card.side;
                        let deck = &mut self.state.players[side.index()].deck;
                        deck.retain(|entry| *entry != id);
                        deck.insert(0, id);
                        let mut changed = Event::local(Trigger::DeckChanged, ctx.source, Some(id), None, 0);
                        changed.side = Some(side);
                        self.events.push_back(changed);
                        self.reactions()?;
                    }
                }
                Effect::MoveToLeftOfHand { target } => {
                    for id in self.targets(target, ctx, false)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        if card.zone != Zone::Hand { continue; }
                        let mut others = self.state.cards.iter().filter(|other|
                            other.side == card.side && other.zone == Zone::Hand && other.id != id)
                            .map(|other| other.id).collect::<Vec<_>>();
                        others.sort_by_key(|other| advanced::position(self.state, *other));
                        let battle = self.state.battle.as_mut().ok_or("Hand reorder requires battle state")?;
                        for (index, card_id) in std::iter::once(id).chain(others).enumerate() {
                            battle.positions.insert(card_id, index as i32);
                        }
                    }
                }
                Effect::Reveal {target} => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        if !self.core.defs[&self.state.cards[i].definition].combat.as_ref().is_some_and(|m|m.covert) || self.state.cards[i].script.as_ref().is_some_and(|m|m.covert_revealed) {continue;}
                        self.state.cards[i].script.get_or_insert_with(CardScript::default).covert_revealed=true;
                        for (kind,source) in [(Trigger::OtherRevealed,ctx.source),(Trigger::Revealed,id),(Trigger::EnterPlay,id),(Trigger::OtherEnterPlay,ctx.source)] {
                            let mut event=Event::local(kind,source,Some(id),None,0);event.method=4;self.events.push_back(event);self.reactions()?;
                        }
                        let location=native_location(&self.state.cards[index(self.state,id)?]);for kind in [Trigger::LocationMoved,Trigger::OtherLocationMoved]{self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0).movement(location,location,12));}self.reactions()?;
                    }
                },
                Effect::QueueSelectionCompleted => {
                    let battle = self.state.battle.as_mut().ok_or("Selection requires battle state")?;
                    battle.play_callbacks.push(DeferredPlayCallback {
                        holder: ctx.source,
                        played: ctx.source,
                        on: Trigger::SelectionCompleted,
                    });
                }
                Effect::QueueDeployment => {
                    // AddToTriggerQueue counts Marauder before enqueuing the callbacks.
                    let side = self.state.cards[index(self.state, ctx.source)?].side;
                    let repetitions = 1 + self.core.extra_deployments(self.state, side);
                    let battle = self.state.battle.as_mut().ok_or("Deployment queue requires battle state")?;
                    battle.play_callbacks.extend((0..repetitions).map(|_| DeferredPlayCallback {
                        holder: ctx.source,
                        played: ctx.source,
                        on: Trigger::Deploy,
                    }));
                }
                Effect::ForecastCompleted {target} => {
                    for id in self.targets(target,ctx,true)? {self.events.push_back(Event::local(Trigger::SelectionCompleted,ctx.source,Some(id),Some(ctx.source),0));self.reactions()?;self.events.push_back(Event::local(Trigger::OtherForecasted,ctx.source,Some(id),Some(ctx.source),0));self.reactions()?;}
                },
                Effect::EventReply {value} => {let value=self.number(value,ctx,0)?;if !(0..=100).contains(&value) {return Err("Invalid callback reply".into());}self.reply=self.reply.checked_add(value).filter(|n|*n<=100).ok_or("Callback reply budget exceeded")?;},
                Effect::NewCombatDefender { target } => {
                    if let Some(id) = self.targets(target, ctx, false)?.first() {
                        let card = &self.state.cards[index(self.state, *id)?];
                        if card.board() && card.defense > 0 {
                            self.reply = *id;
                        }
                    }
                }
                Effect::SelectCard { pool, query, effects, is_effect } => {
                    let candidates = if let Some(query) = query {
                        self.query(query, ctx)?.into_iter().map(crate::selection::Candidate::Instance).collect()
                    } else {
                        pool.iter().cloned().map(crate::selection::Candidate::Definition).collect()
                    };
                    self.open_selection(ctx, candidates, *is_effect, effects.clone())?;
                }
                Effect::SelectFromGroups { groups, effects } => {
                    let mut candidates = Vec::with_capacity(groups.len());
                    for group in groups {
                        let indices = (0..group.len() as i32).collect::<Vec<_>>();
                        if let Some(index) = advanced::choose(self.state, &indices)? {
                            candidates.push(crate::selection::Candidate::Definition(group[index as usize].clone()));
                        }
                    }
                    self.open_selection(ctx, candidates, true, effects.clone())?;
                }
                Effect::DevelopFromDeck { count } => {
                    self.sample_deck(RelativeSide::Friendly, *count, ctx, vec![
                        Effect::FreshCopy { from: Target::Bound, side: RelativeSide::Friendly, zone: Zone::Hand,
                            give_blitz: false, position: None, to_original_owner: false },
                        Effect::ExtraSlot { side: RelativeSide::Friendly, gain: false }])?;
                }
                Effect::SampleDeck { side, count, effects } => {
                    self.sample_deck(*side, *count, ctx, effects.clone())?;
                }
                Effect::DiscardThenDrawHigher { target } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    for id in self.targets(target, ctx, false)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        if card.side != side || card.zone != Zone::Hand { continue; }
                        let cost = advanced::play_cost(self.core, self.state, card);
                        self.discard_card(id, ctx.source, side)?;
                        self.reactions()?;
                        let candidates = self.state.cards.iter().filter(|card| card.side == side
                            && card.zone == Zone::Deck && advanced::base_cost(self.core, card) > cost)
                            .map(|card| card.id).collect::<Vec<_>>();
                        if let Some(chosen) = advanced::choose(self.state, &candidates)? {
                            self.draw_specific(chosen, ctx.source, false)?;
                        }
                    }
                }
                Effect::SwapHandUnit { target } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    if let (Some(on_board), Some(in_hand)) = (ctx.chosen, self.targets(target, ctx, false)?.first().copied()) {
                        let board_card = &self.state.cards[index(self.state, on_board)?];
                        let hand_card = &self.state.cards[index(self.state, in_hand)?];
                        if board_card.side == side && hand_card.side == side && board_card.board()
                            && hand_card.zone == Zone::Hand && !matches!(self.core.def(hand_card)?.kind, Kind::Hq | Kind::Order)
                            && !matches!(self.core.def(board_card)?.kind, Kind::Hq | Kind::Order)
                        {
                            let zone = board_card.zone;
                            let position = advanced::position(self.state, on_board);
                            self.return_to_hand(on_board, ctx.source)?;
                            let remaining = self.state.cards.iter()
                                .filter(|card| card.zone == zone && card.side == side).count() as i32;
                            if self.state.cards[index(self.state, in_hand)?].zone == Zone::Hand {
                                self.play_free_unit(in_hand, zone, Some(position.min(remaining)), ctx.source)?;
                            }
                            self.core.refresh_auras(self.state, &mut self.events)?;
                        }
                    }
                }
                Effect::PeekDeck { count, units_only, free_with_blitz } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    let cards = self.peek_deck(side, *count, *units_only);
                    match cards.as_slice() {
                        [] => {},
                        [id] => self.draw_peeked(*id, ctx.source, *free_with_blitz)?,
                        _ => self.open_selection(ctx, cards.into_iter().map(crate::selection::Candidate::Instance).collect(),
                            false, vec![Effect::ResolveDeckPeek { count: *count, units_only: *units_only, free_with_blitz: *free_with_blitz }])?,
                    }
                }
                Effect::ResolveDeckPeek { count, units_only, free_with_blitz } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    let chosen = ctx.bound.ok_or("Missing selected deck card")?;
                    let mut eligible = self.peek_deck(side, *count, *units_only);
                    if !eligible.contains(&chosen) { return Err("Selected card is outside the peeked deck window".into()); }
                    let deck = &mut self.state.players[side.index()].deck;
                    if *units_only {
                        deck.retain(|id| !eligible.contains(id));
                        eligible.append(deck);
                        *deck = eligible;
                    }
                    let peeked = (*count).min(deck.len());
                    let mut bottom: Vec<_> = deck.drain(..peeked).filter(|id| *id != chosen).collect();
                    deck.insert(0, chosen);
                    deck.append(&mut bottom);
                    self.draw_peeked(chosen, ctx.source, *free_with_blitz)?;
                }
                Effect::SabotageHand { count, replacement } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    if self.core.hand_full(self.state, side) {
                        self.events.extend(pending);
                        continue;
                    }
                    // Native GetCardsInHandBySide walks the battle's card instances
                    // in creation order and excludes the three forecast cards.
                    let mut hand = self.state.cards.iter().filter(|card| {
                        card.side != side && card.zone == Zone::Hand && !is_forecast_card(&card.definition)
                    }).map(|card| card.id).collect::<Vec<_>>();
                    if let Some(rng) = self.state.battle.as_mut().and_then(|b| b.client_random.as_mut()) {
                        rng.shuffle(&mut hand)?;
                    } else {
                        for i in 1..hand.len() {
                            let j = advanced::choose(self.state, &(0..=i as i32).collect::<Vec<_>>())?.unwrap_or(0);
                            hand.swap(i, j as usize);
                        }
                    }
                    let mut candidates = Vec::new();
                    for id in hand.into_iter().take(*count) {
                        let i = index(self.state, id)?;
                    let card = &mut self.state.cards[i];
                        card.script.get_or_insert_with(CardScript::default).card_seen = true;
                        candidates.push(crate::selection::Candidate::Definition(card.definition.clone()));
                    }
                    let resolve = replacement.as_ref().map_or(Effect::ResolveSabotage, |card|
                        Effect::ResolveHandConversion { card: card.clone() });
                    self.open_selection(ctx, candidates, false, vec![resolve])?;
                }
                Effect::ResolveSabotage | Effect::ResolveHandConversion { .. } => {
                    let definition = ctx.selected_definition.as_deref().ok_or("Missing hand selection")?;
                    let side = self.side(RelativeSide::Enemy, ctx)?;
                    let matching = self.state.cards.iter().find(|card| card.side == side
                        && card.zone == Zone::Hand && card.definition == definition).map(|card| card.id);
                    if let Some(id) = matching {
                        if let Effect::ResolveHandConversion { card } = effect {
                            let target = Target::List { targets: vec![Target::Created,
                                Target::Id { value: Box::new(Number::Constant(id)) }] };
                            self.execute(&[Effect::CreateSelected { side: RelativeSide::Friendly, zone: Zone::Hand },
                                Effect::Convert { target, card: card.clone(), copy_from: None, skip_trigger: false }], ctx, depth + 1)?;
                        } else {
                            self.execute(&[Effect::CreateSelected { side: RelativeSide::Friendly, zone: Zone::Hand },
                                Effect::MarkHandSeen { target: Target::Created }], ctx, depth + 1)?;
                            self.discard_card(id, ctx.source, side)?;
                            self.reactions()?;
                        }
                    }
                }
                Effect::CreateSelected {side,zone} => {
                    let definition=ctx.selected_definition.clone().ok_or("No static card selected")?;
                    self.execute(&[Effect::Create{card:definition,side:*side,zone:*zone,give_blitz:false, muster: false,position:None}],ctx,depth+1)?;
                },
                Effect::BorrowDestruction {target} => {
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    for id in self.targets(target, ctx, true)? {
                        let index = index(self.state, id)?;
                        let enemy = self.state.cards[index].side != owner;
                        let mut event = Event::local(Trigger::Death, id, Some(id), Some(ctx.source), 0);
                        if enemy { event.side = Some(owner); }
                        self.events.push_back(event);
                        self.reactions()?;
                        if enemy {
                            self.state.cards[index].script.get_or_insert_with(CardScript::default).destruction_removed = true;
                        }
                    }
                }
                Effect::TriggerDestruction {target} => {
                    for id in self.targets(target,ctx,true)? {self.events.push_back(Event::local(Trigger::Death,id,Some(id),Some(ctx.source),0));self.reactions()?;}
                },
                Effect::ActivateCountermeasure {target} => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let c=&self.state.cards[i];
                        if c.zone!=Zone::Hand || c.side!=self.state.active || !self.core.defs[&c.definition].combat.as_ref().is_some_and(|m|m.countermeasure) {return Err("Invalid countermeasure activation".into());}
                        if c.script.as_ref().is_some_and(|m|m.gotcha_activated>0) {continue;}
                        let owner=c.side;
                        let next=self.state.cards.iter().filter(|c|c.side==owner).filter_map(|c|c.script.as_ref().map(|m|m.gotcha_activated)).max().unwrap_or(0).checked_add(1).ok_or("Countermeasure activation overflow")?;
                        self.state.cards[i].script.get_or_insert_with(CardScript::default).gotcha_activated=next;
                    }
                },
                Effect::TriggerCountermeasure {target,stop_further_actions,skip_discarding_order,instigator} => {
                    let interrupted=if let Some(target)=instigator {let ids=self.targets(target,ctx,false)?;if ids.len()!=1{return Err("Countermeasure instigator must be one card".into());}ids.first().copied()}else{ctx.subject};
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        if self.state.cards[i].side==self.state.active || !self.core.defs[&self.state.cards[i].definition].combat.as_ref().is_some_and(|m|m.countermeasure) || self.state.cards[i].script.as_ref().is_none_or(|m|m.gotcha_activated<=0) {continue;}
                        let owner = self.state.cards[i].side;
                        let cipher = advanced::intel(self.core, self.state, &self.state.cards[i]);
                        let intel_bonus = advanced::hand_intel_bonus(self.core, self.state, &self.state.cards[i]);
                        let hand_edges = advanced::hand_edges(self.state, &self.state.cards[i]);
                        let script = self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        script.played_intel_bonus = intel_bonus;
                        script.played_hand_edges = hand_edges;
                        script.gotcha_activated = 0;
                        script.memory.remove("kreditsPayed");
                        script.memory.insert("enter_play_turn".into(), self.state.turn);
                        advanced::place(self.state, id, Zone::Discard, None)?;
                        if cipher > 0 {
                            self.cipher(owner, cipher, id)?;
                        }
                        self.events.push_back(Event::local(Trigger::CountermeasureTriggered,id,Some(id),interrupted,0));
                        self.reactions()?;
                        if *stop_further_actions {
                            if let Some(script) = interrupted.and_then(|id| index(self.state, id).ok())
                                .and_then(|i| self.state.cards[i].script.as_mut())
                            {
                                script.memory.remove("enter_play_turn");
                            }
                        }
                        let b=self.state.battle.as_mut().ok_or("Countermeasure requires battle state")?;
                        b.stop_further_card_actions|=*stop_further_actions;
                        if *skip_discarding_order {b.cancel_order_remove=interrupted;}
                    }
                },
                Effect::GrantAbility {target,key,bindings} => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let abilities=&mut self.state.cards[i].script.get_or_insert_with(CardScript::default).abilities;
                        if let Some(existing)=abilities.iter_mut().find(|a|a.giver==ctx.source&&a.key==*key) {existing.bindings=bindings.clone();}
                        else {abilities.push(GrantedAbility{giver:ctx.source,key:key.clone(),bindings:bindings.clone()});}
                        if abilities.len()>128 {return Err("Granted ability budget exceeded".into());}
                    }
                },
                Effect::RemoveAbility {target,key} => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        if let Some(script)=self.state.cards[i].script.as_mut() {script.abilities.retain(|a|a.giver!=ctx.source||a.key!=*key);}
                    }
                },
                Effect::HqAttackRule {target,enabled} => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        if matches!(self.core.defs[&self.state.cards[i].definition].kind,Kind::Hq|Kind::Order) {continue;}
                        let rules=&mut self.state.cards[i].script.get_or_insert_with(CardScript::default).hq_attack_rules;
                        if let Some(enabled)=enabled {rules.insert(ctx.source,*enabled);} else {rules.remove(&ctx.source);}
                        if rules.len()>128 {return Err("HQ attack rule budget exceeded".into());}
                    }
                },
                Effect::RestrictOrders {side,enabled} => {
                    let side=self.side(*side,ctx)?;
                    let b=self.state.battle.as_mut().ok_or("Order restriction requires battle state")?;
                    if *enabled {b.order_restrictions.insert(ctx.source,side);} else if b.order_restrictions.get(&ctx.source)==Some(&side) {b.order_restrictions.remove(&ctx.source);}
                    if b.order_restrictions.len()>128 {return Err("Order restriction budget exceeded".into());}
                },
                Effect::SourcedKreditCost {target,amount,remove} => {
                    let amount=self.number(amount,ctx,0)?;
                    if amount.unsigned_abs()>10000 {return Err("Invalid sourced kredit modifier".into());}
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let map=&mut self.state.cards[i].script.get_or_insert_with(CardScript::default).kredit_givers;
                        if *remove {map.remove(&ctx.source);} else {
                            let delta=map.get(&ctx.source).copied().unwrap_or(0).checked_add(amount).ok_or("Sourced cost overflow")?;
                            map.insert(ctx.source,delta);
                            if map.len()>128 {return Err("Sourced cost budget exceeded".into());}
                        }
                    }
                },
                Effect::Keyword {target,keyword,enabled} => {
                    for id in self.targets(target,ctx,true)? {self.keyword(id,ctx.source,*keyword,*enabled)?;self.reactions()?;}
                },
                Effect::DiscardTop {side,count} => {let side=self.side(*side,ctx)?;let count=self.number(count,ctx,0)?;self.discard_top(side,count,ctx.source)?;},
                Effect::ForceEndTurn => {
                    if self.state.battle.is_none() {advanced::initialize(self.state);}
                    self.state.battle.as_mut().unwrap().force_end_turn=true;
                }
                Effect::Reset { target } => {
                    for id in self.targets(target,ctx,false)? {self.reset_card(id)?;}
                }
                Effect::Salvage { target } => {
                    let ids=self.targets(target,ctx,true)?;
                    ctx.created_all=self.salvage_cards(&ids,ctx.source)?;
                    ctx.created=ctx.created_all.last().copied();
                }
                Effect::BoardToOwnerDeck { target, from_discard } => {
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        if self.core.def(card)?.kind == Kind::Hq { continue; }
                        let owner = original_owner(card);
                        if card.board() {
                            self.leave_board_to(vec![id], ctx.source, false, &BTreeMap::new(), Zone::Deck, 4, 3)?;
                        } else if *from_discard && card.zone == Zone::Discard {
                            advanced::place(self.state, id, Zone::Deck, None)?;
                        } else {
                            continue;
                        }
                        let i = index(self.state, id)?;
                        self.state.cards[i].side = owner;
                        if let Some(script) = &mut self.state.cards[i].script { script.original_owner = None; }
                        self.state.players[owner.index()].deck.insert(0, id);
                        if let Some(battle) = &mut self.state.battle { battle.positions.insert(id, 0); }
                        self.reset_card(id)?;
                        let mut changed = Event::local(Trigger::DeckChanged, ctx.source, Some(id), None, 0);
                        changed.side = Some(owner);
                        self.events.push_back(changed);
                        self.reactions()?;
                    }
                }
                Effect::HandToDeck { target, random_position, allow_created_discard } => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let old_zone = self.state.cards[i].zone;
                        if old_zone != Zone::Hand && !(*allow_created_discard && old_zone == Zone::Discard && ctx.created == Some(id)) {
                            return Err("Hand-to-deck requires a hand card".into());
                        }
                        let owner = original_owner(&self.state.cards[i]);
                        self.state.cards[i].side = owner;
                        if let Some(script) = self.state.cards[i].script.as_mut() {
                            script.original_owner = None;
                        }
                        advanced::place(self.state, id, Zone::Deck, None)?;
                        if let Some(battle) = self.state.battle.as_mut() {
                            battle.positions.insert(id, 0);
                        }
                        self.reset_card(id)?;
                        self.state.players[owner.index()].deck.retain(|entry| *entry != id);
                        let at = if *random_position {
                            let end = self.state.players[owner.index()].deck.len() as i32;
                            self.random_inclusive(end)? as usize
                        } else {
                            0
                        };
                        self.state.players[owner.index()].deck.insert(at, id);
                        let mut event=Event::local(Trigger::DeckChanged,ctx.source,Some(ctx.source),None,0);
                        event.side=Some(owner);
                        self.events.push_back(event);
                        if old_zone == Zone::Hand {
                            self.events.push_back(Event::local(Trigger::MovedHandToDeck,id,Some(id),None,0));
                            self.events.push_back(Event::local(Trigger::OtherMovedHandToDeck,ctx.source,Some(id),None,0));
                        }
                        self.reactions()?;
                    }
                }
                Effect::ShuffleDeck { side } => {
                    let side=self.side(*side,ctx)?;
                    self.shuffle_deck(side,ctx.source)?;
                }
                Effect::Cipher { side,count } => {
                    let owner=self.side(*side,ctx)?;
                    let count=self.number(count,ctx,0)?;
                    self.cipher(owner,count,ctx.source)?;
                }
                Effect::Heal { target, amount } => {
                    let amount = self.number(amount, ctx, 0)?;
                    if !(0..=100000).contains(&amount) {
                        return Err("Invalid healing amount".into());
                    }
                    let reversed = advanced::hq_gain_reversed(self.core, self.state);
                    let repairs_blocked = self.state.cards.iter().any(|card| card.board()
                        && card.defense > 0 && !card.suppressed()
                        && self.core.defs[&card.definition].combat.as_ref().is_some_and(|rules| rules.blocks_unit_repairs));
                    for id in self.targets(target, ctx, true)? {
                        if repairs_blocked && self.core.defs[&self.state.cards[index(self.state, id)?].definition].kind != Kind::Hq {
                            continue;
                        }
                        if self.ask(Trigger::BeforeRepair,ctx.source,id,amount)?>0 || self.ask(Trigger::BeforeOtherGainDefense,ctx.source,id,amount)?>0 {continue;}
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        if !c.board() || c.defense <= 0 {
                            continue;
                        }
                        let maximum = c.script.as_ref().and_then(|s| s.max_defense).unwrap_or(
                            advanced::base_defense(self.core,c)
                                .checked_add(c.script.as_ref().map_or(0, |m| m.defense_buff))
                                .ok_or("Health cap overflow")?,
                        );
                        let restored = amount.min((maximum - c.defense).max(0));
                        let is_hq = self.core.defs[&c.definition].kind == Kind::Hq;
                        if is_hq && restored > 0 && reversed {
                            c.defense -= restored;
                            if let Some(b)=self.state.battle.as_mut(){b.history.record_hq_damage(self.state.turn,c.side,restored);}
                            self.events.push_back(Event::local(
                                Trigger::Damage,
                                ctx.source,
                                Some(id),
                                None,
                                restored,
                            ));
                            continue;
                        }
                        c.defense = c.defense.checked_add(restored).ok_or("Healing overflow")?;
                        if restored > 0 && c.defense == maximum {
                            for kind in [Trigger::FullyRepaired, Trigger::OtherFullyRepaired] {
                                self.events.push_back(Event::local(kind, id, Some(id), Some(ctx.source), restored));
                            }
                        }
                        if restored>0 {self.events.push_back(Event::local(Trigger::OtherGainedDefense,ctx.source,Some(id),None,restored));}
                    }
                    self.deaths(ctx.source)?;
                }
                Effect::HandTarget { query, effects, confirm_empty } => {
                    let picks = select(self.core, self.state, query, ctx)?;
                    if self.state.battle.is_none() {
                        advanced::initialize(self.state);
                    }
                    let battle = self.state.battle.as_mut().unwrap();
                    if picks.is_empty() && !confirm_empty {
                        battle.empty_hand_selection = Some(ctx.source);
                    } else {
                        battle.pending_hand = Some(PendingHand {
                            source: ctx.source,
                            chosen: ctx.chosen,
                            query: query.clone(),
                            effects: effects.clone(),
                            confirm_empty: *confirm_empty,
                        });
                    }
                }
                Effect::Discard { target } => {
                    let side = self
                        .state
                        .cards
                        .iter()
                        .find(|c| c.id == ctx.source)
                        .map(|c| c.side);
                    for id in self.targets(target, ctx, false)? {
                        let i = index(self.state, id)?;
                        if self.state.cards[i].zone == Zone::Hand {
                            let owner = self.state.cards[i].side;
                            let _ = side;
                            self.discard_card(id, ctx.source, owner)?;
                        }
                    }
                }
                Effect::CreateRandom {
                    give_blitz,
                    muster,
                    side,
                    zone,
                    faction,
                    kind,
                    max_cost,
                    units_only,
                    pool,
                } => {
                    let source_reserved = self
                        .state
                        .cards
                        .iter()
                        .find(|c| c.id == ctx.source)
                        .and_then(|c| self.core.defs[&c.definition].tags.as_ref())
                        .is_some_and(|t| t.iter().any(|x| x == "reserved"));
                    let tagged = |d: &Definition, name: &str| {
                        d.tags.as_ref().is_some_and(|t| t.iter().any(|x| x == name))
                    };
                    let candidates: Vec<String> = if let Some(pool) = pool {
                        pool.clone()
                    } else {
                        self.core
                            .defs
                            .values()
                            .filter(|d| d.kind != Kind::Hq)
                            .filter(|d| {
                                !tagged(d, "only_spawnable")
                                    && !tagged(d, "not_attainable")
                                    && !tagged(d, "blacklisted")
                                    && (source_reserved || !tagged(d, "reserved"))
                            })
                            .filter(|d| {
                                faction
                                    .as_ref()
                                    .is_none_or(|f| d.faction.as_ref() == Some(f))
                            })
                            .filter(|d| kind.is_none_or(|k| d.kind == k))
                            .filter(|d| !*units_only || d.kind != Kind::Order)
                            .filter(|d| max_cost.is_none_or(|m| d.cost <= m))
                            .map(|d| d.id.clone())
                            .collect()
                    };
                    // Refuse an incomplete pool before advancing the authoritative RNG.
                    for id in &candidates {
                        if !self
                            .core
                            .defs
                            .get(id)
                            .is_some_and(|d| !tagged(d, "stub") && !tagged(d, "unsupported"))
                        {
                            return Err(format!("Random pool contains unsupported card {id}"));
                        }
                    }
                    if !candidates.is_empty() {
                        let at = advanced::choose(
                            self.state,
                            &(0..candidates.len() as i32).collect::<Vec<_>>(),
                        )?
                        .unwrap_or(0);
                        let effect = Effect::Create {
                            card: candidates[at as usize].clone(),
                            side: *side,
                            zone: *zone,
                            give_blitz: *give_blitz, muster: *muster,
                            position: None,
                        };
                        self.execute(&[effect], ctx, depth + 1)?;
                    }
                }
                Effect::Doom { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        if c.board() && c.defense > 0 {
                            c.script.get_or_insert_with(CardScript::default).doomed = true;
                        }
                    }
                }
                Effect::GrantSmokescreen { target } => {
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let m=self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        if m.smoke_givers.contains(&ctx.source) {continue;}
                        m.smoke_givers.push(ctx.source);
                        m.guard_removed=true;
                        // RemoveGuard(cardID, cardID, skipAction=false, RemoveAllGivers=true).
                        m.guard_givers.clear();
                        m.granted_guard=false;
                        self.events.push_back(Event::local(Trigger::AbilitiesChanged,id,Some(id),None,0));
                    }
                }
                Effect::GrantShock { target } => {
                    for id in self.targets(target,ctx,false)? {
                        let i=index(self.state,id)?;
                        let m=self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        m.shock_spent=false;
                        m.granted_shock=true;
                        self.events.push_back(Event::local(Trigger::AbilitiesChanged,ctx.source,Some(id),None,0));
                    }
                }
                Effect::SetBond { target, enabled } => {
                    for id in self.targets(target, ctx, true)? {
                        let at = index(self.state, id)?;
                        self.state.cards[at].script.get_or_insert_with(CardScript::default).bond_override = Some(*enabled);
                    }
                }
                Effect::GrantBlitz { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let fresh = ctx.created == Some(id) || self.state.battle.as_ref()
                            .is_some_and(|b| b.entered_this_turn.contains(&id));
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        if !matches!(c.zone, Zone::Deck | Zone::Hand | Zone::Support | Zone::Front)
                            || c.defense <= 0 || matches!(self.core.defs[&c.definition].kind, Kind::Hq | Kind::Order) {
                            continue;
                        }
                        c.script
                            .get_or_insert_with(CardScript::default)
                            .granted_blitz = true;
                        if c.board() && fresh && c.moves == 0 && c.attacks == 0 {
                            c.moves = 1;
                            c.attacks = advanced::operations(self.core, c);
                        }
                    }
                }
                Effect::GrantGuard { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        if c.board() && c.defense > 0 {
                            let m=c.script.get_or_insert_with(CardScript::default);
                            if m.guard_givers.contains(&ctx.source) {continue;}
                            m.granted_guard = true;
                            m.guard_givers.push(ctx.source);
                            self.lose_smoke(id)?;
                            self.events.push_back(Event::local(Trigger::AbilitiesChanged,id,Some(id),None,0));
                        }
                    }
                }
                Effect::RemoveHeld { target } => {
                    if let Some(id) = self.targets(target, ctx, true)?.first().copied() {
                        let i = index(self.state, id)?;
                        if self.state.cards[i].board() {
                            let held = (
                                self.state.cards[i].definition.clone(),
                                self.state.cards[i].side,
                            );
                            let j = index(self.state, ctx.source)?;
                            self.state.cards[j]
                                .script
                                .get_or_insert_with(CardScript::default)
                                .held = Some(held);
                            self.leave_board_mapped(vec![id], ctx.source, false, &BTreeMap::new())?;
                            self.reactions()?;
                        }
                    }
                }
                Effect::RestoreHeld => {
                    self.restore_held(ctx.source, depth)?;
                }
                Effect::Temporary {
                    target,
                    attack,
                    operation,
                    fury,
                    blitz,
                    immune,
                    move_and_attack,
                    once,
                } => {
                    for id in self.targets(target, ctx, true)? {
                        if !self.core.can_be_buffed(&self.state.cards[index(self.state,id)?]) {continue;}
                        let i = index(self.state, id)?;
                        let fresh = self
                            .state
                            .battle
                            .as_ref()
                            .is_some_and(|b| b.entered_this_turn.contains(&id));
                        let core = self.core;
                        let c = &mut self.state.cards[i];
                        if !c.board() || c.defense <= 0 {
                            continue;
                        }
                        if *once && c.script.as_ref().is_some_and(|m| m.temp_attack != 0) {
                            continue;
                        }
                        if *attack != 0 {
                            let before = c.attack;
                            let m = c.script.get_or_insert_with(CardScript::default);
                            m.temp_attack = m
                                .temp_attack
                                .checked_add(*attack)
                                .ok_or("Attack overflow")?;
                            c.attack = c
                                .attack
                                .checked_add(*attack)
                                .ok_or("Attack overflow")?
                                .clamp(0, 99);
                            if c.attack > before {
                                self.events.push_back(Event::local(Trigger::GainedAttack, id, Some(id), Some(ctx.source), c.attack - before));
                            }
                        }
                        let m = c.script.get_or_insert_with(CardScript::default);
                        if *operation != 0 {
                            m.temp_operation += operation;
                            m.operation_buff += operation;
                        }
                        if *immune {
                            m.temp_immune = true;
                        }
                        if *move_and_attack {
                            m.move_and_attack = true;
                        }
                        let add_fury = *fury && !m.temp_fury;
                        let add_blitz = *blitz && !m.temp_blitz;
                        if add_fury {
                            m.temp_fury = true;
                        }
                        if add_blitz {
                            m.temp_blitz = true;
                        }
                        if add_fury && c.attacks > 0 {
                            c.attacks += 1;
                        }
                        // Deployment sickness only: a unit that already acted stays spent.
                        if add_blitz && fresh && c.moves == 0 && c.attacks == 0 {
                            c.moves = 1;
                            c.attacks = advanced::operations(core, c);
                        }
                    }
                }
                Effect::SetStat {
                    target,
                    stat,
                    value,
                    keep_attack_buffs,
                    set_maximum,
                } => {
                    let value = self.number(value, ctx, 0)?;
                    if !(0..=99).contains(&value) {
                        return Err("Invalid set-value amount".into());
                    }
                    for id in self.targets(target, ctx, true)? {
                        if !self.core.can_be_buffed(&self.state.cards[index(self.state,id)?]) {continue;}
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        if !c.board() || c.defense <= 0 {
                            continue;
                        }
                        let m = c.script.get_or_insert_with(CardScript::default);
                        match stat {
                            Stat::Attack => {
                                let new_attack = if *keep_attack_buffs {
                                    (value + m.temp_attack + m.aura_attack).max(0)
                                } else {
                                    value
                                };
                                let change = new_attack - c.attack;
                                m.attack_buff += change;
                                c.attack = new_attack;
                                if change > 0 {
                                    self.events.push_back(Event::local(Trigger::GainedAttack, id, Some(id), Some(ctx.source), change));
                                }
                            }
                            Stat::Defense => {
                                c.defense = value;
                                if *set_maximum { m.max_defense = Some(value); }
                            }
                        }
                    }
                    self.deaths(ctx.source)?;
                }
                Effect::Fight { target } => {
                    for id in self.targets(target, ctx, true)? {
                        self.fight(ctx.source, id, false)?;
                    }
                }
                Effect::FightAs { dealer, target, allow_friendly } => {
                    let targets = self.targets(target, ctx, true)?;
                    for id in self.targets(dealer, ctx, false)? {
                        for target in &targets { self.fight(id, *target, *allow_friendly)?; }
                    }
                }
                Effect::FightRandomInSequence { dealer, query } => {
                    for id in self.targets(dealer, ctx, false)? {
                        let mut opponents = select(self.core, self.state, query, ctx)?;
                        while !opponents.is_empty() {
                            let dealer = &self.state.cards[index(self.state, id)?];
                            if !dealer.board() || dealer.defense <= 0 {
                                break;
                            }
                            let Some(opponent) = self.choose_card(&opponents)? else { break; };
                            opponents.retain(|candidate| *candidate != opponent);
                            self.fight(id, opponent, false)?;
                        }
                    }
                }
                Effect::StealToDeck { target } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    for id in self.targets(target, ctx, true)? {
                        let card = self.state.cards[index(self.state, id)?].clone();
                        if !card.board() || self.core.def(&card)?.kind == Kind::Hq { continue; }
                        self.leave_board(vec![id], ctx.source, false)?;
                        self.reactions()?;
                        let new_id = advanced::spawned_id(self.state)?;
                        let mut copy = self.core.card(new_id, &card.definition, side, Zone::Deck)?;
                        if let Some(salvaged) = card.script.and_then(|script| script.salvaged) {
                            copy.attack = 1;
                            copy.defense = 1;
                            copy.script = Some(CardScript { salvaged: Some(Salvaged { original_id: id,
                                ..salvaged }), ..Default::default() });
                        }
                        self.state.cards.push(copy);
                        advanced::place(self.state, new_id, Zone::Deck, None)?;
                        self.state.players[side.index()].deck.insert(0, new_id);
                        self.shuffle_deck(side, ctx.source)?;
                    }
                }
                Effect::Damage { target, .. } | Effect::RedirectedDamage { target, .. }
                | Effect::Firebomb { target } => {
                    let firebomb = matches!(effect, Effect::Firebomb { .. });
                    let redirected = matches!(effect, Effect::RedirectedDamage { .. });
                    let mut excess = 0;
                    let mut amount = match effect {
                        Effect::Damage { amount, .. } | Effect::RedirectedDamage { amount, .. } =>
                            self.number(amount, ctx, 0)?,
                        _ => 5,
                    };
                    if !(0..=100000).contains(&amount) {
                        return Err("Invalid damage amount".into());
                    }
                    // DamageCard receives the redirected amount after outgoing modifiers.
                    if amount > 0 && !redirected {
                        let source = &self.state.cards[index(self.state, ctx.source)?];
                        amount = self.core.damage_amount(self.state, source, amount)?;
                        if self.core.veteran_navy_damage(self.state, source) {
                            amount = amount.checked_mul(2).ok_or("Damage multiplier overflow")?;
                        }
                        if !matches!(self.core.def(source)?.kind, Kind::Hq | Kind::Order) {
                            amount += self.state.cards.iter().filter(|card| card.side == source.side
                                && card.board() && card.defense > 0 && !card.suppressed()
                                && self.core.defs[&card.definition].combat.as_ref()
                                    .is_some_and(|combat| combat.boosts_friendly_unit_direct_damage)).count() as i32;
                        }
                        if let Some(src) = self.state.cards.iter().find(|c| c.id == ctx.source) {
                            if self.core.defs[&src.definition].kind == Kind::Order {
                                let side = src.side;
                                amount += advanced::order_bonus(self.core, self.state, side);
                                let turn = self.state.turn;
                                for buff in self.state.cards.iter_mut().filter(|c| c.side == side && c.zone == Zone::Discard
                                    && c.id != ctx.source && self.core.defs[&c.definition].combat.as_ref().is_some_and(|m| m.boost_next_damage_order)) {
                                    let Some(memory) = buff.script.as_mut().map(|m| &mut m.memory) else { continue; };
                                    if memory.get("damage_boost_turn") == Some(&turn)
                                        && *memory.entry("damage_boost_dealer".into()).or_insert(ctx.source) == ctx.source {
                                        amount += 1;
                                    }
                                }
                            }
                        }
                    }
                    if amount > 0 && !redirected {
                        let side = self.state.cards[index(self.state, ctx.source)?].side;
                        amount = (amount - advanced::enemy_damage_reduction(self.core, self.state, side)).max(0);
                    }
                    let ids = self.targets(target, ctx, true)?;
                    for id in ids {
                        let i = index(self.state, id)?;
                        if !self.state.cards[i].board() {
                            continue;
                        }
                        // ExecuteOnDealDamageAddDamageAfterCalc checks immunity
                        // for direct damage too. Heavy armor only reduces combat.
                        let target = &self.state.cards[i];
                        if advanced::immune(self.core, self.state, target) || (!target.suppressed() && self.core.defs[&target.definition].combat.as_ref().is_some_and(|m|m.covert) && !target.script.as_ref().is_some_and(|m|m.covert_revealed)) {
                            continue;
                        }
                        let (id, mut amount) = self.route_damage(ctx.source, id, amount)?;
                        let dealer = &self.state.cards[index(self.state, ctx.source)?];
                        if amount > 0 && self.core.def(dealer)?.effects.as_ref().is_some_and(|bindings|
                            bindings.iter().any(|binding| binding.on == Trigger::BeforeDealDamage))
                        {
                            self.ask(Trigger::BeforeDealDamage, ctx.source, id, amount)?;
                        }
                        let i = index(self.state, id)?;
                        if firebomb && !matches!(self.core.def(&self.state.cards[i])?.kind, Kind::Hq | Kind::Order) {
                            let defense = self.state.cards[i].defense.max(0);
                            excess += (amount - defense).max(0);
                            amount = amount.min(defense);
                        }
                        self.state.cards[i].defense -= amount;
                        if self.core.defs[&self.state.cards[i].definition].kind==Kind::Hq {if let Some(b)=self.state.battle.as_mut(){b.history.record_hq_damage(self.state.turn,self.state.cards[i].side,amount);}}
                        if amount > 0 {
                            self.events.push_back(Event::local(
                                Trigger::Damage,
                                ctx.source,
                                Some(id),
                                None,
                                amount,
                            ));
                            self.events.push_back(Event::local(
                                Trigger::Damaged,
                                id,
                                Some(ctx.source),
                                None,
                                amount,
                            ));
                        }
                    }
                    self.reactions()?;
                    self.deaths(ctx.source)?;
                    if firebomb && excess > 0 {
                        let owner = self.side(RelativeSide::Friendly, ctx)?;
                        if self.state.players[owner.index()].kredits >= 2 {
                            for _ in 0..excess {
                                self.tick()?;
                                let candidates = self.state.cards.iter().filter(|card| card.side != owner
                                    && card.board() && card.defense > 0 && !advanced::immune(self.core, self.state, card)
                                    && self.core.can_be_buffed(card)).map(|card| card.id).collect::<Vec<_>>();
                                let Some(victim) = self.choose_card(&candidates)? else { break };
                                let (victim, amount) = self.route_damage(ctx.source, victim, 1)?;
                                if amount == 0 { continue; }
                                let victim_index = index(self.state, victim)?;
                                let card = &mut self.state.cards[victim_index];
                                card.defense -= amount;
                                if self.core.def(&*card)?.kind == Kind::Hq {
                                    if let Some(battle) = self.state.battle.as_mut() {
                                        battle.history.record_hq_damage(self.state.turn, card.side, amount);
                                    }
                                }
                                self.events.push_back(Event::local(Trigger::Damage, ctx.source, Some(victim), None, amount));
                                self.events.push_back(Event::local(Trigger::Damaged, victim, Some(ctx.source), None, amount));
                                self.reactions()?;
                                self.deaths(ctx.source)?;
                            }
                        }
                    }
                }
                Effect::RepeatDamageOnDeath { query, amount } => {
                    loop {
                        let before = self.state.battle.as_ref().map_or(0, |battle| battle.history.destroyed.len());
                        self.execute(&[Effect::Damage { target: Target::All { query: query.clone() },
                            amount: Number::Constant(*amount) }], ctx, depth + 1)?;
                        let killed = self.state.battle.as_ref().is_some_and(|battle| battle.history.destroyed
                            .iter().skip(before).any(|card| card.killer_id == ctx.source));
                        if !killed { break; }
                        self.tick()?;
                    }
                }
                Effect::DiscardThenCreate { card, operation_cost } => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    let mut hand = self.state.cards.iter().filter(|card| card.side == side && card.zone == Zone::Hand)
                        .map(|card| card.id).collect::<Vec<_>>();
                    hand.sort_by_key(|id| advanced::position(self.state, *id));
                    let mut discarded = 0;
                    for id in hand {
                        self.discard_card(id, ctx.source, side)?;
                        self.reactions()?;
                        if self.state.cards[index(self.state, id)?].zone == Zone::Discard { discarded += 1; }
                    }
                    for _ in 0..discarded {
                        self.execute(&[
                            Effect::Create { card: card.clone(), side: RelativeSide::Friendly,
                                zone: Zone::Hand, give_blitz: false, muster: false, position: None },
                            Effect::OperationBase { target: Target::Created,
                                value: Number::Constant(*operation_cost) },
                        ], ctx, depth + 1)?;
                    }
                }
                Effect::ScatterDamage { target, count } => {
                    let mut candidates = self.targets(target, ctx, false)?;
                    for _ in 0..*count {
                        candidates.retain(|id| index(self.state, *id).is_ok_and(|i|
                            self.state.cards[i].board() && self.state.cards[i].defense > 0
                                && self.core.can_be_buffed(&self.state.cards[i])));
                        let Some(id) = self.choose_card(&candidates)? else { break; };
                        let bound = Context { bound: Some(id), ..ctx.clone() };
                        self.execute(&[Effect::Damage { target: Target::Bound,
                            amount: Number::Constant(1) }], &bound, depth + 1)?;
                    }
                }
                Effect::DamageAs { dealer, target, amount } => {
                    let amount = self.number(amount, ctx, 0)?;
                    let targets = self.targets(target, ctx, true)?;
                    for dealer in self.targets(dealer, ctx, false)? {
                        let mut child = Context::source(dealer);
                        for victim in &targets {
                            child.bound = Some(*victim);
                            self.execute(&[Effect::Damage { target: Target::Bound,
                                amount: Number::Constant(amount) }], &child, depth + 1)?;
                        }
                    }
                }
                Effect::RemoveHighestCost { side } => {
                    let side = self.side(*side, ctx)?;
                    let mut cards = self.state.cards.iter().filter(|card| card.side == side
                        && (card.zone == Zone::Hand || (card.board() && self.core.can_be_buffed(card)))
                        && self.core.defs[&card.definition].kind != Kind::Hq).collect::<Vec<_>>();
                    cards.sort_by_key(|card| (card.zone == Zone::Hand,
                        if card.zone == Zone::Hand { advanced::position(self.state, card.id) } else { card.id }));
                    if let Some(maximum) = cards.iter().map(|card| advanced::play_cost(self.core, self.state, card)).max() {
                        let candidates = cards.into_iter().filter(|card|
                            advanced::play_cost(self.core, self.state, card) == maximum)
                            .map(|card| card.id).collect::<Vec<_>>();
                        if let Some(id) = self.choose_card(&candidates)? {
                            if self.state.cards[index(self.state, id)?].board() {
                                self.leave_board(vec![id], ctx.source, false)?;
                            } else {
                                self.discard_card(id, ctx.source, side)?;
                            }
                        }
                    }
                }
                Effect::Remove { target } => {
                    let ids = self
                        .targets(target, ctx, true)?
                        .into_iter()
                        .filter(|id| {
                            self.state.cards.iter().any(|c| {
                                c.id == *id
                                    && c.board()
                                    && self.core.defs[&c.definition].kind != Kind::Hq
                            })
                        })
                        .collect();
                    self.leave_board(ids, ctx.source, false)?;
                }
                Effect::Destroy { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        if self.state.cards[i].board() {
                            self.state.cards[i].defense = 0;
                        }
                    }
                    self.deaths(ctx.source)?;
                }
                Effect::NativeStat {
                    target,
                    stat,
                    amount,
                } => {
                    let amount = &self.number(amount, ctx, 0)?;
                    if !(0..=10000).contains(amount) {
                        return Err("Invalid native stat delta".into());
                    }
                    if *amount > 0 {
                        let reversed = *stat == Stat::Defense
                            && advanced::hq_gain_reversed(self.core, self.state);
                        for id in self.targets(target, ctx, true)? {
                        if !self.core.can_be_buffed(&self.state.cards[index(self.state,id)?]) {continue;}
                            if *stat==Stat::Defense && self.ask(Trigger::BeforeOtherGainDefense,ctx.source,id,*amount)?>0 {continue;}
                            let i = index(self.state, id)?;
                            let mut adjusted = *amount;
                            if *stat == Stat::Defense && self.core.defs[&self.state.cards[i].definition].kind == Kind::Hq {
                                let owner = self.state.cards[i].side;
                                adjusted += self.state.cards.iter().filter(|c| c.side == owner && c.board()
                                    && !c.suppressed() && c.defense > 0 && self.core.defs[&c.definition].combat.as_ref()
                                        .is_some_and(|combat| combat.hq_defense_bonus)).count() as i32;
                            }
                            let amount = &adjusted;
                            let c = &mut self.state.cards[i];
                            if c.defense <= 0 {
                                continue;
                            }
                            if reversed && self.core.defs[&c.definition].kind == Kind::Hq {
                                c.defense -= *amount;
                                if let Some(b)=self.state.battle.as_mut(){b.history.record_hq_damage(self.state.turn,c.side,*amount);}
                                self.events.push_back(Event::local(
                                    Trigger::Damage,
                                    ctx.source,
                                    Some(id),
                                    None,
                                    *amount,
                                ));
                                continue;
                            }
                            let defense_before=c.defense;
                            let script = c.script.get_or_insert_with(CardScript::default);
                            match stat {
                                Stat::Attack => {
                                    let before = c.attack;
                                    c.attack = c
                                        .attack
                                        .checked_add(*amount)
                                        .ok_or("Attack overflow")?
                                        .clamp(0, 99);
                                    script.attack_buff = script
                                        .attack_buff
                                        .checked_add(*amount)
                                        .ok_or("Attack buff overflow")?;
                                    if c.attack > before {
                                        self.events.push_back(Event::local(Trigger::GainedAttack, id, Some(id), Some(ctx.source), c.attack - before));
                                    }
                                }
                                Stat::Defense => {
                                    let old_max = script.max_defense.unwrap_or(
                                        (if script.salvaged.is_some() {1i32} else {self.core.defs[&c.definition].defense})
                                            .checked_add(script.defense_buff)
                                            .ok_or("Health cap overflow")?,
                                    );
                                    c.defense = c
                                        .defense
                                        .checked_add(*amount)
                                        .ok_or("Defense overflow")?
                                        .clamp(1, 99);
                                    // Native permBuff repairs damage before raising maxDefense.
                                    script.max_defense = Some(old_max.max(c.defense));
                                    script.defense_buff = script
                                        .defense_buff
                                        .checked_add(*amount)
                                        .ok_or("Defense buff overflow")?;
                                    self.events.push_back(Event::local(Trigger::OtherGainedDefense,ctx.source,Some(id),None,c.defense-defense_before));
                                }
                            }
                        }
                    }
                }
                Effect::Modify {
                    target,
                    attack,
                    defense,
                } => {
                    let a = self.number(attack, ctx, 0)?;
                    let d = self.number(defense, ctx, 0)?;
                    if a.unsigned_abs() > 10000 || d.unsigned_abs() > 10000 {
                        return Err("Invalid stat modifier".into());
                    }
                    for id in self.targets(target, ctx, true)? {
                        if !self.core.can_be_buffed(&self.state.cards[index(self.state,id)?]) {continue;}
                        let at = index(self.state, id)?;
                        let c = &mut self.state.cards[at];
                        let attack_before = c.attack;
                        c.attack = c.attack.checked_add(a).ok_or("Attack overflow")?.max(0);
                        if c.attack > attack_before {
                            self.events.push_back(Event::local(Trigger::GainedAttack, id, Some(id), Some(ctx.source), c.attack - attack_before));
                        }
                        c.defense = c.defense.checked_add(d).ok_or("Defense overflow")?;
                        let script = c.script.get_or_insert_with(CardScript::default);
                        script.attack_buff = script
                            .attack_buff
                            .checked_add(a)
                            .ok_or("Attack buff overflow")?;
                        script.defense_buff = script
                            .defense_buff
                            .checked_add(d)
                            .ok_or("Defense buff overflow")?;
                        if let Some(maximum) = script.max_defense.as_mut() {
                            *maximum = maximum.checked_add(d).ok_or("Health cap overflow")?;
                        }
                    }
                    self.deaths(ctx.source)?;
                }
                Effect::Suppress { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let card = &self.state.cards[index(self.state, id)?];
                        if self.core.defs[&card.definition].combat.as_ref().is_some_and(|c| c.cannot_be_suppressed)
                            || card.script.as_ref().is_some_and(|s| s.abilities.iter().any(|a| a.key == "cantBeSuppressed")) {
                            continue;
                        }
                        self.restore_held(id, depth)?;
                        self.execute(&[Effect::Reveal{target:Target::Id{value:Box::new(Number::Constant(id))}}],ctx,depth+1)?;
                        self.lose_smoke(id)?;
                        let i = index(self.state, id)?;
                        let c = &mut self.state.cards[i];
                        c.defense = c.defense.min(advanced::base_defense(self.core,c));
                        c.attack = advanced::base_attack(self.core,c);
                        let memory = c.script.as_mut().map(|m|std::mem::take(&mut m.memory)).unwrap_or_default();
                        let salvaged=c.script.as_ref().and_then(|m|m.salvaged.clone());
                        let gold=c.script.as_ref().is_some_and(|m|m.gold);
                        let card_seen=c.script.as_ref().is_some_and(|m|m.card_seen);
                        let attacks_made=c.script.as_ref().map_or(0,|m|m.attacks_made);
                        let original_owner=c.script.as_ref().and_then(|m|m.original_owner);
                        let lost_mobilize = advanced::mobilized(self.core, c);
                        c.script = Some(CardScript {
                            attacks_made,
                            original_owner,
                            suppressed: true,
                            memory,
                            salvaged,gold,card_seen,
                            ..CardScript::default()
                        });
                        if lost_mobilize {
                            self.events.push_back(Event::local(Trigger::LoseMobilize, id, Some(id), Some(ctx.source), 0));
                        }
                        self.events.push_back(Event::local(Trigger::Suppressed, id, Some(id), None, 0));
                        self.events.push_back(Event::local(Trigger::OtherSuppressed, ctx.source, Some(id), None, 0));
                    }
                    self.deaths(ctx.source)?;
                }
                Effect::CycleTop { side } => {
                    let side = self.side(*side, ctx)?;
                    if let Some(id) = self.core.draw(self.state, side, true)? {
                        let waiting = std::mem::take(&mut self.events);
                        self.events.push_back(Event::local(Trigger::Drawn, id, Some(id), None, 0));
                        self.events.push_back(Event::local(Trigger::OtherDrawn, id, Some(id), None, 0));
                        self.reactions()?;
                        self.discard_card(id, ctx.source, side)?;
                        self.reactions()?;
                        self.events = waiting;
                    }
                }
                Effect::Draw { side, count } | Effect::DiscardRandom { side, count, .. } => {
                    let only = if let Effect::DiscardRandom { kind, .. } = effect {
                        *kind
                    } else {
                        None
                    };
                    let side = self.side(*side, ctx)?;
                    let count = self.number(count, ctx, 0)?;
                    if !(0..=200).contains(&count) {
                        return Err("Draw/discard count exceeds 200".into());
                    }
                    if matches!(effect,Effect::Draw {..}) {ctx.created_all.clear();ctx.created=None;}
                    for _ in 0..count {
                        self.tick()?;
                        if matches!(effect, Effect::Draw { .. }) {
                            if let Some(id) = self.core.draw(self.state, side, true)? {
                                ctx.created_all.push(id);ctx.created=Some(id);
                                self.events.push_back(Event::local(
                                    Trigger::Drawn,
                                    id,
                                    Some(id),
                                    None,
                                    0,
                                ));
                                self.events.push_back(Event::local(
                                    Trigger::OtherDrawn,
                                    id,
                                    Some(id),
                                    None,
                                    0,
                                ));
                                self.reactions()?;
                                self.core.queue_auto_play(self.state, id)?;
                            }
                        } else {
                            let mut ids = self
                                .state
                                .cards
                                .iter()
                                .filter(|c| {
                                    c.side == side
                                        && c.zone == Zone::Hand
                                        && only
                                            .is_none_or(|k| self.core.defs[&c.definition].kind == k)
                                })
                                .map(|c| c.id)
                                .collect::<Vec<_>>();
                            ids.sort();
                            if self
                                .state
                                .battle
                                .as_ref()
                                .and_then(|b| b.client_random.as_ref())
                                .is_some()
                            {
                                ids.sort_by_key(|id| index(self.state, *id).unwrap());
                            }
                            if let Some(id) = self.choose_card(&ids)? {
                                self.discard_card(id, ctx.source, side)?;
                            }
                        }
                    }
                }
                Effect::CreateInDeck {
                    card,
                    side,
                    count,
                    bottom,
                    shuffle,
                    random_position,
                } => {
                    ctx.created=None;
                    ctx.created_all.clear();
                    let side = self.side(*side, ctx)?;
                    let count = self.number(count, ctx, 0)?;
                    if !(0..=50).contains(&count) {
                        return Err("Deck spawn count must be 0..50".into());
                    }
                    if self.core.def_of(card)?.kind == Kind::Hq {
                        return Err("Cannot create an additional HQ".into());
                    }
                    for _ in 0..count {
                        self.tick()?;
                        let id = advanced::spawned_id(self.state)?;
                        let mut c = self.core.card(id, card, side, Zone::Discard)?;
                        if let Some(salvaged) = creation_salvage.clone() {
                            c.attack = 1;
                            c.defense = 1;
                            c.script = Some(CardScript { salvaged: Some(salvaged), ..Default::default() });
                        }
                        self.state.cards.push(c);
                        advanced::place(self.state, id, Zone::Deck, None)?;
                        let length = self.state.players[side.index()].deck.len();
                        // SpawnCardInDeckBySide rolls a slot even when the card is placed at a fixed end.
                        let slots: Vec<i32> = (0..=length as i32).collect();
                        let rolled_slot = advanced::choose(self.state, &slots)?.unwrap_or(0) as usize;
                        let at = if *random_position {
                            rolled_slot
                        } else if *bottom {
                            length
                        } else {
                            0
                        };
                        self.state.players[side.index()].deck.insert(at, id);
                        ctx.created = Some(id);
                        ctx.created_all.push(id);
                        self.events.push_back(Event::global(Trigger::DeckChanged, side));
                        self.events.push_back(Event::local(Trigger::OtherCreatedAltered,ctx.source,Some(id),None,0).method(0));self.reactions()?;
                    }
                    if *shuffle && count > 0 {
                        self.shuffle_deck(side,ctx.source)?;
                    }
                }
                Effect::Create {
                    card,
                    side,
                    zone,
                    give_blitz,
                    position,
                    muster,
                } => {
                    ctx.created = None;
                    ctx.created_all.clear();
                    let side = self.side(*side, ctx)?;
                    let full = match zone {
                        // Forecast omens play immediately, including when the player has nine cards.
                        Zone::Hand if is_forecast_card(card) => false,
                        Zone::Hand => self.core.hand_full(self.state, side),
                        Zone::Support => {
                            self.state
                                .cards
                                .iter()
                                .filter(|c| c.side == side && c.zone == *zone)
                                .count()
                                >= 5
                        }
                        Zone::Front => {
                            self.state
                                .cards
                                .iter()
                                .filter(|c| c.zone == Zone::Front)
                                .count()
                                >= advanced::frontline_capacity(self.core, self.state)
                                || self
                                    .state
                                    .cards
                                    .iter()
                                    .any(|c| c.zone == Zone::Front && c.side != side)
                        }
                        Zone::Discard => false,
                        _ => true,
                    };
                    // CreateCard creates an overflow hand card in discard and
                    // consumes its ID. SpawnCardToBoard returns before creation
                    // when the destination row is full.
                    if !full || *zone == Zone::Hand {
                        let captures_front = *zone == Zone::Front
                            && !self.state.cards.iter().any(|c| c.zone == Zone::Front);
                        let id = advanced::spawned_id(self.state)?;
                        let mut c = self.core.card(id, card, side, Zone::Discard)?;
                        if let Some(salvaged)=creation_salvage.clone(){c.attack=1;c.defense=1;c.script=Some(CardScript{salvaged:Some(salvaged),..Default::default()});}
                        if let Some(upgrade) = &creation_veteran {
                            let veteran = self.core.def_of(upgrade)?;
                            c.attack = veteran.attack;
                            c.defense = veteran.defense;
                            let script = c.script.get_or_insert_with(CardScript::default);
                            script.veteran_definition = Some(upgrade.clone());
                            script.max_defense = Some(veteran.defense);
                            script.operation_base = Some(veteran.operation_cost);
                            script.armor_base = Some(veteran.combat.as_ref().map_or(0, |combat| combat.armor));
                        }
                        if self.core.def(&c)?.kind == Kind::Hq {
                            return Err("Cannot create an additional HQ".into());
                        }
                        if *give_blitz && !matches!(self.core.def(&c)?.kind, Kind::Hq | Kind::Order) {
                            c.script.get_or_insert_with(CardScript::default).granted_blitz = true;
                        }
                        if matches!(zone, Zone::Support | Zone::Front) {
                            let ready = advanced::has_blitz(self.core, &c);
                            if *zone == Zone::Front
                                && self
                                    .core
                                    .def(&c)?
                                    .combat
                                    .as_ref()
                                    .is_some_and(|m| m.smokescreen)
                            {
                                c.script.get_or_insert_with(CardScript::default).revealed = true;
                            }
                            c.moves = if ready { 1 } else { 0 };
                            c.attacks = if ready {
                                advanced::operations(self.core, &c)
                            } else {
                                0
                            };
                        }
                        self.state.cards.push(c);
                        advanced::place(
                            self.state,
                            id,
                            if full { Zone::Discard } else { *zone },
                            position.as_ref().map(|n|read_number(self.core,self.state,n,ctx,0)).transpose()?,
                        )?;
                        self.core.queue_auto_play(self.state, id)?;
                        if matches!(zone, Zone::Support | Zone::Front) {
                            if let Some(battle) = self.state.battle.as_mut() {
                                battle.entered_this_turn.push(id);
                            }
                        }
                        let created_index = index(self.state, id)?;
                        if advanced::guard_blitz_with_three_units(self.core, self.state, &self.state.cards[created_index]) {
                            self.state.cards[created_index].moves = 1;
                            self.state.cards[created_index].attacks = advanced::operations(self.core, &self.state.cards[created_index]);
                        }
                        self.core.refresh_auras(self.state, &mut self.events)?;
                        ctx.created = Some(id);
                        ctx.created_all.push(id);
                        self.events.push_back(Event::local(Trigger::OtherCreatedAltered,ctx.source,Some(id),None,0).method(0));
                        self.reactions()?;
                        if matches!(zone, Zone::Support | Zone::Front) {
                            self.core.alpine_entry(self.state,id)?;
                        }
                        if *zone == Zone::Hand {
                            self.events.push_back(Event::local(
                                Trigger::SpawnHand,
                                id,
                                Some(id),
                                None,
                                0,
                            ));
                            self.events.push_back(Event::local(
                                Trigger::OtherSpawnHand,
                                ctx.source,
                                Some(id),
                                None,
                                0,
                            ));
                        }
                        if matches!(zone, Zone::Support | Zone::Front) {
                            let entry_method = if *muster { 6 } else { 3 };
                            let covert=self.core.defs[&self.state.cards[index(self.state,id)?].definition].combat.as_ref().is_some_and(|c|c.covert);
                            if covert {self.events.push_back(Event::local(Trigger::OtherCovertSpawned,id,Some(id),Some(ctx.source),0));}else{
                            self.events.push_back(Event::local(
                                Trigger::EnterPlay,
                                id,
                                Some(id),
                                None,
                                0,
                            ).method(entry_method));
                            self.events.push_back(Event::local(Trigger::OtherEnterPlay,id,Some(id),None,0).method(entry_method));
                            }
                            self.events.push_back(Event::local(Trigger::LocationMoved,id,Some(id),Some(ctx.source),0).movement(0,native_location(&self.state.cards[index(self.state,id)?]),12));
                            self.events.push_back(Event::local(Trigger::OtherLocationMoved,id,Some(id),Some(ctx.source),0).movement(0,native_location(&self.state.cards[index(self.state,id)?]),12));
                            if captures_front {
                                let mut event = Event::global(Trigger::FrontlineChanged, side);
                                event.subject = Some(id);
                                self.events.push_back(event);
                            }
                        }
                        if let Some(pool) = inherited_destruction {
                            self.reactions()?;
                            let recipient = &self.state.cards[index(self.state, id)?];
                            if recipient.board() && recipient.defense > 0 && !recipient.suppressed() {
                                let mut grant = Context::source(ctx.giver.unwrap_or(ctx.source));
                                grant.created = Some(id);
                                self.execute(&[Effect::GrantAbility {
                                    target: Target::Created,
                                    key: "destruction".into(),
                                    bindings: vec![Binding { on: Trigger::Death, active_in: None,
                                        turn_side: None, effects: vec![Effect::PassDestruction { pool: pool.clone() }] }],
                                }], &grant, depth + 1)?;
                            }
                        }
                    }
                }
                Effect::Memory { target, key, value } => {
                    let value = value.as_ref().map(|v| self.number(v, ctx, 0)).transpose()?;
                    for id in self.targets(target, ctx, false)? {
                        let i = index(self.state,id)?;
                        let memory = &mut self.state.cards[i].script.get_or_insert_with(CardScript::default).memory;
                        if let Some(value) = value { memory.insert(key.clone(),value); } else { memory.remove(key); }
                        if memory.len() > 128 { return Err("Card custom-field budget exceeded".into()); }
                    }
                }
                Effect::RememberTargets { key, target } => {
                    let targets = target.as_ref().map(|target| self.targets(target, ctx, false)).transpose()?;
                    let source = index(self.state, ctx.source)?;
                    let memory = &mut self.state.cards[source].script.get_or_insert_with(CardScript::default).remembered_targets;
                    if let Some(ids) = targets { memory.insert(key.clone(), ids); } else { memory.remove(key); }
                    if memory.len() > 128 { return Err("Card target-memory budget exceeded".into()); }
                }
                Effect::KreditCost { target, amount, set, temporary } => {
                    let amount = self.number(amount,ctx,0)?;
                    if amount.unsigned_abs() > 10000 { return Err("Invalid kredit modifier".into()); }
                    for id in self.targets(target,ctx,true)? {
                        let i = index(self.state,id)?;
                        let old = advanced::base_cost(self.core,&self.state.cards[i]);
                        let m = self.state.cards[i].script.get_or_insert_with(CardScript::default);
                        if *temporary {
                            m.kredit_buff = m.kredit_buff.checked_add(amount).ok_or("Kredit overflow")?;
                            m.temp_kredit = m.temp_kredit.checked_add(amount).ok_or("Kredit overflow")?;
                        } else {
                            m.kredit_base = Some(if *set {amount} else {old.checked_add(amount).ok_or("Kredit overflow")?}.clamp(0,99));
                        }
                    }
                }
                Effect::ExtraSlot { side, gain } => {
                    let owner = self.side(*side,ctx)?;
                    self.execute(&[Effect::Slots {side:*side,amount:Number::Constant(if *gain {1} else {-1})}],ctx,depth+1)?;
                    let waiting = std::mem::take(&mut self.events);
                    let mut event = Event::local(Trigger::ExtraSlot,ctx.source,if *gain {Some(ctx.source)} else {None},None,if *gain {1} else {-1});
                    event.side = Some(owner);
                    self.events.push_back(event);
                    self.reactions()?;
                    self.events = waiting;
                }
                Effect::Kredits { side, amount } | Effect::Slots { side, amount } => {
                    let side = self.side(*side, ctx)?;
                    let amount = self.number(amount, ctx, 0)?;
                    if amount.unsigned_abs() > 100 {
                        return Err("Invalid resource delta".into());
                    }
                    let p = &mut self.state.players[side.index()];
                    if matches!(effect, Effect::Slots { .. }) {
                        let before=p.max_kredits;
                        p.max_kredits = (p.max_kredits + amount).clamp(0, MAX_KREDITS);
                        if let Some(b)=self.state.battle.as_mut() {b.history.record_slot_change(side,before,p.max_kredits);}
                        // ChangeKreditSlotsBySide changes slots, preserving the
                        // current balance (which can exceed remaining slots).
                    } else {
                        p.kredits = (p.kredits + amount).clamp(0, MAX_KREDITS);
                    }
                }
                Effect::If {
                    condition,
                    then,
                    otherwise,
                } => {
                    if self.condition(condition, ctx, 0)? {
                        self.execute(then, ctx, depth + 1)?;
                    } else {
                        self.execute(otherwise, ctx, depth + 1)?;
                    }
                }
                Effect::ForEach { query, effects } => {
                    let ids = self.query(query, ctx)?;
                    for id in ids {
                        let mut child = ctx.clone();
                        child.bound = Some(id);
                        self.execute(effects, &child, depth + 1)?;
                    }
                }
                Effect::Repeat { count, effects } => {
                    let count = self.number(count, ctx, 0)?;
                    if !(0..=200).contains(&count) {
                        return Err("Repeat count exceeds 200".into());
                    }
                    for _ in 0..count {
                        self.execute(effects, ctx, depth + 1)?;
                    }
                }
                Effect::Bind { target, effects } => {
                    let mut child = ctx.clone();
                    child.bound = self.targets(target, ctx, true)?.first().copied();
                    self.execute(effects, &child, depth + 1)?;
                }
                Effect::ForTargets { target,effects } => {
                    let ids=self.targets(target,ctx,true)?;
                    for id in ids {
                        let mut child=ctx.clone();
                        child.bound=Some(id);
                        self.execute(effects,&child,depth+1)?;
                    }
                }
                Effect::Capture { target, effects } => {
                    let mut child = ctx.clone();
                    child.saved = self.targets(target, ctx, true)?;
                    self.execute(effects, &child, depth + 1)?;
                }
                Effect::Schedule { turns, effects } => {
                    if self.state.battle.is_none() {
                        advanced::initialize(self.state);
                    }
                    let due = self.state.turn.checked_add(*turns).ok_or("Turn overflow")?;
                    self.state.battle.as_mut().unwrap().delayed.push(Delayed {
                        due,
                        source: ctx.source,
                        effects: effects.clone(),
                    });
                }
                Effect::OperationBase { target,value } => {
                    let value=self.number(value,ctx,0)?;
                    for id in self.targets(target,ctx,true)? {
                        let i=index(self.state,id)?;
                        let card = &mut self.state.cards[i];
                        let printed = self.core.defs[&card.definition].operation_cost;
                        let script = card.script.get_or_insert_with(CardScript::default);
                        let previous = script.operation_base.unwrap_or(printed)
                            .saturating_add(script.operation_buff.saturating_sub(script.temp_operation));
                        let value = value.clamp(0, 99);
                        script.operation_base = Some(value);
                        script.operation_buff = script.temp_operation;
                        if previous == value { continue; }
                        for kind in [Trigger::OperationChanged,Trigger::OtherOperationChanged,Trigger::OtherOperationBuffsReset] {
                            self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0));
                        }
                        self.reactions()?;
                    }
                }
                Effect::OperationCost {
                    target,
                    amount,
                    temporary,
                } => {
                    let amount = self.number(amount, ctx, 0)?;
                    if amount.unsigned_abs() > 100 {
                        return Err("Invalid operation modifier".into());
                    }
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let m = self.state.cards[i]
                            .script
                            .get_or_insert_with(CardScript::default);
                        m.operation_buff = m
                            .operation_buff
                            .checked_add(amount)
                            .ok_or("Operation overflow")?;
                        if *temporary {
                            m.temp_operation = m
                                .temp_operation
                                .checked_add(amount)
                                .ok_or("Operation overflow")?;
                        }
                        if amount!=0 {
                            for kind in [Trigger::OperationChanged,Trigger::OtherOperationChanged] {
                                self.events.push_back(Event::local(kind,id,Some(id),Some(ctx.source),0));
                            }
                            self.reactions()?;
                        }
                    }
                }
                Effect::Unpin { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        let was_pinned=advanced::pinned(&self.state.cards[i]);
                        if let Some(script) = &mut self.state.cards[i].script {script.pinned_turns=0;}
                        if was_pinned {self.events.push_back(Event::local(Trigger::OtherUnpinned,ctx.source,Some(id),None,0));self.reactions()?;}
                    }
                }
                Effect::Pin { target } => {
                    for id in self.targets(target, ctx, true)? {
                        let i = index(self.state, id)?;
                        if !self.state.cards[i].board()
                            || self.state.cards[i].defense <= 0
                            || self.core.defs[&self.state.cards[i].definition].kind == Kind::Hq
                        {
                            continue;
                        }
                        if !advanced::can_be_pinned(self.core, self.state, &self.state.cards[i]) { continue; }
                        let turns = if self.state.cards[i].side == self.state.active {
                            3
                        } else {
                            2
                        };
                        let m = self.state.cards[i]
                            .script
                            .get_or_insert_with(CardScript::default);
                        m.pinned_turns = m.pinned_turns.max(turns);
                        self.events.push_back(Event::local(Trigger::OtherPinned, ctx.source, Some(id), None, 0));
                    }
                }
                Effect::DrawSelected { query, count, seen } => {
                    for _ in 0..*count {
                        let ids = self.query(query, ctx)?;
                        if let Some(id) = self.choose_card(&ids)? {
                            self.draw_specific(id, ctx.source, *seen)?;
                        }
                    }
                }
                Effect::PlayFree { target, zone } => {
                    for id in self.targets(target, ctx, true)? {
                        self.play_free_unit(id, *zone, None, ctx.source)?;
                    }
                    self.core.refresh_auras(self.state, &mut self.events)?;
                }
                Effect::RearrangeEnemyBoard => {
                    let side = self.side(RelativeSide::Enemy, ctx)?;
                    let front_capacity = advanced::frontline_capacity(self.core, self.state) as i32;
                    let mut movable = Vec::new();
                    let mut support = 1;
                    let mut front = 0;
                    let front_blocked = self.state.cards.iter().any(|card| card.zone == Zone::Front && card.side != side);
                    for card in self.state.cards.iter().filter(|card| card.side == side && card.board() && card.defense > 0) {
                        let def = self.core.def(card)?;
                        if matches!(def.kind, Kind::Hq | Kind::Order) { continue; }
                        if !self.core.can_be_buffed(card) || (!card.suppressed() && def.combat.as_ref().is_some_and(|rules| rules.cannot_move)) {
                            if card.zone == Zone::Front { front += 1; } else { support += 1; }
                        } else {
                            movable.push(card.id);
                        }
                    }
                    // GetCardsOnBoardBySide walks the battle registration order.
                    if self.state.battle.as_ref().and_then(|battle| battle.client_random.as_ref()).is_none() {
                        movable.sort_unstable();
                    }
                    for id in movable {
                        let card_index = index(self.state, id)?;
                        if !self.state.cards[card_index].board() { continue; }
                        let to_front = !front_blocked
                            && (support >= 5 || (front < front_capacity && self.random_inclusive(1)? == 1));
                        let (zone, bound) = if to_front {
                            let bound = front + 1;
                            front += 1;
                            (Zone::Front, bound)
                        } else {
                            let bound = support + i32::from(front_blocked);
                            support += 1;
                            (Zone::Support, bound)
                        };
                        let roll = self.random_inclusive(bound)?;
                        let positions = self.state.cards.iter().filter(|card| card.id != id && card.side == side && card.zone == zone).count();
                        let old_location = native_location(&self.state.cards[card_index]);
                        let at = roll.min(positions as i32);
                        if self.state.cards[card_index].zone == zone && advanced::position(self.state, id) == at { continue; }
                        let occupied_front = self.state.cards.iter().any(|card| card.zone == Zone::Front);
                        advanced::place(self.state, id, zone, Some(at))?;
                        if occupied_front != self.state.cards.iter().any(|card| card.zone == Zone::Front) {
                            let mut event = Event::global(Trigger::FrontlineChanged, side);
                            event.subject = Some(id);
                            self.events.push_back(event);
                        }
                        let new_location = native_location(&self.state.cards[card_index]);
                        for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved] {
                            self.events.push_back(Event::local(kind, id, Some(id), Some(ctx.source), 0).movement(old_location, new_location, 7));
                        }
                        self.core.refresh_auras(self.state, &mut self.events)?;
                        self.reactions()?;
                    }
                }
                Effect::DeployHighestHandUnits => {
                    let owner = self.side(RelativeSide::Friendly, ctx)?;
                    let picks = [owner, owner.other()].map(|side| {
                        self.state.cards.iter().filter(|card| card.side == side && card.zone == Zone::Hand
                            && !matches!(self.core.defs[&card.definition].kind, Kind::Hq | Kind::Order))
                            .map(|card| (advanced::play_cost(self.core, self.state, card), card.id))
                            .filter(|(cost, _)| *cost > 0)
                            .min_by_key(|(cost, id)| (-*cost, *id)).map(|(_, id)| id)
                    });
                    for id in picks.into_iter().flatten() {
                        if self.state.cards[index(self.state, id)?].zone == Zone::Hand {
                            let mut child = ctx.clone();
                            child.bound = Some(id);
                            self.execute(&[Effect::PlayFree { target: Target::Bound, zone: Zone::Support }], &child, depth + 1)?;
                            self.reactions()?;
                        }
                    }
                }
                Effect::SwapBoardPositions { target, first } => {
                    let Some(other) = self.targets(target, ctx, true)?.first().copied() else { continue; };
                    let first_id = match first {
                        Some(first) => match self.targets(first, ctx, false)?.first() {
                            Some(id) => *id,
                            None => continue,
                        },
                        None => ctx.source,
                    };
                    let a = index(self.state, first_id)?;
                    let b = index(self.state, other)?;
                    let (first, second) = (&self.state.cards[a], &self.state.cards[b]);
                    if a == b || !first.board() || !second.board() || first.side != second.side { continue; }
                    if [first, second].iter().any(|card| !card.suppressed() && self.core.defs[&card.definition]
                        .combat.as_ref().is_some_and(|rules| rules.cannot_move)) { continue; }
                    let (first_position, second_position) = (advanced::position(self.state, first_id), advanced::position(self.state, other));
                    let (first_location, second_location) = (native_location(first), native_location(second));
                    let (first_zone, second_zone) = (first.zone, second.zone);
                    self.state.cards[a].zone = second_zone;
                    self.state.cards[b].zone = first_zone;
                    let positions = &mut self.state.battle.as_mut().ok_or("Missing battle positions")?.positions;
                    positions.insert(first_id, second_position);
                    positions.insert(other, first_position);
                    for (id, old, new) in [(other, second_location, first_location), (first_id, first_location, second_location)] {
                        for kind in [Trigger::LocationMoved, Trigger::OtherLocationMoved] {
                            self.events.push_back(Event::local(kind, id, Some(id), Some(ctx.source), 0).movement(old, new, 7));
                        }
                    }
                    self.core.refresh_auras(self.state, &mut self.events)?;
                    self.reactions()?;
                }
                Effect::DeployRandomHandPinned => {
                    let side = self.side(RelativeSide::Friendly, ctx)?;
                    // GetCardsInHandBySide returns a snapshot in battle registration order.
                    let mut hand = self.state.cards.iter().filter(|card| card.side == side
                        && card.zone == Zone::Hand && !matches!(self.core.defs[&card.definition].kind, Kind::Hq | Kind::Order))
                        .map(|card| card.id).collect::<Vec<_>>();
                    while self.support_count(side) < 5 {
                        let Some(id) = self.choose_card(&hand)? else { break; };
                        hand.retain(|candidate| *candidate != id);
                        let mut child = ctx.clone();
                        child.bound = Some(id);
                        if self.state.cards[index(self.state, id)?].zone == Zone::Hand {
                            self.execute(&[Effect::PlayFree { target: Target::Bound, zone: Zone::Support }], &child, depth + 1)?;
                        }
                        self.execute(&[
                            Effect::Pin { target: Target::Bound },
                            Effect::GrantAbility { target: Target::Bound, key: "scorching_sun_pin".into(), bindings: vec![] },
                        ], &child, depth + 1)?;
                    }
                }
            }
            if !self.events.is_empty() {
                self.reactions()?;
            }
            self.events.extend(pending);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    #[serde(default)]
    cards: Vec<Definition>,
    #[serde(default)]
    catalog_hash: Option<String>,
    #[serde(default)]
    state: Option<State>,
    #[serde(default)]
    setup: Option<Setup>,
    #[serde(default)]
    command: Option<Command>,
    #[serde(default)]
    expected_revision: Option<i32>,
    #[serde(default)]
    defer_next_start: bool,
    #[serde(default)]
    draw: bool,
    #[serde(default)]
    pack: Option<Pack>,
    #[serde(default)]
    insertion: Option<i32>,
    #[serde(default)]
    bytecode_source: Option<String>,
    #[serde(default)]
    choice:Option<i32>,
}
fn process(r: Request) -> Result<Value> {
    if r.op == "validate_pack" {
        let mut pack = r.pack.ok_or("pack required")?;
        if pack.version != 1 || pack.id.is_empty() {
            return Err("Unsupported pack version/id".into());
        }
        let core = Core::new(pack.cards, None)?;
        pack.cards = core.defs.into_values().collect();
        return Ok(json!({"pack":pack,"hash":hash(&pack)}));
    }
    let core = Core::new(r.cards, r.catalog_hash)?;
    if r.op == "catalog" {
        return Ok(json!({"hash":core.hash}));
    }
    if r.op == "new" {
        return serde_json::to_value(core.new_game(r.setup.ok_or("setup required")?)?)
            .map_err(|e| e.to_string());
    }
    let state = r.state.ok_or("state required")?;
    match r.op.as_str() {
        "bootstrap" => {
            let mut state = state;
            core.validate(&state)?;
            if state.battle.is_none() {
                advanced::initialize(&mut state);
            }
            core.refresh(&mut state)?;
            core.start_game_once(&mut state)?;
            Ok(json!(state))
        }
        "legal" => Ok(json!(core.legal(&state)?)),
        "combat_preview" => {
            core.validate(&state)?;
            let command = r.command.ok_or("command required")?;
            Ok(json!(core.combat_preview(
                &state,
                command.card_id,
                command.target_id
            )?))
        }
        "think" => Ok(json!(core.think(&state)?)),
        "apply" => Ok(json!(core.apply_at_choice(
            &state,
            r.command.ok_or("command required")?,
            r.expected_revision.ok_or("expected_revision required")?,
            r.defer_next_start,
            r.insertion,
            r.choice
        )?)),
        "begin" => Ok(json!(core.begin(
            &state,
            r.expected_revision.ok_or("expected_revision required")?,
            r.draw
        )?)),
        _ => Err("Unknown core operation".into()),
    }
}
pub fn request_json(text: &str) -> String {
    let result = if text.len() > 16 * 1024 * 1024 {
        Err("Request too large".into())
    } else {
        serde_json::from_str::<Request>(text)
            .map_err(|e| e.to_string())
            .and_then(process)
    };
    match result {
        Ok(value) => json!({"ok":true,"result":value}).to_string(),
        Err(error) => json!({"ok":false,"error":error}).to_string(),
    }
}
