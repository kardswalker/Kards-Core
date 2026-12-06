//! Create Blueprint VM sessions with locally supplied KIR and client tables.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use kards_core::{
    carddb::{client_faction, CardDb},
    classvars::Declarations,
    ir::Program,
    prims::Prims,
    session::{Session, SessionConfig},
    start_info::{StartCard, StartInfo},
    state::{Loc, Side},
    vm::Vm,
};

use crate::{models::MatchStartingInfo, ClientData};

pub struct BlueprintBackend {
    program: Arc<Program>,
    cards: Arc<CardDb>,
    declarations: Arc<Declarations>,
    static_card_order: Arc<[String]>,
}

impl BlueprintBackend {
    pub fn load(data: &ClientData) -> Result<Self, String> {
        let program = kards_core::ir_load::parse(&data.read("training.kir")?)?;
        let mut cards = CardDb::from_json(&data.read("training_cards.json")?)?;
        let declarations = Declarations::from_json(&data.read("classvars.json")?)
            .map_err(|error| format!("classvars.json: {error}"))?;
        let static_card_order: Vec<String> =
            serde_json::from_str(&data.read("client_static_order.json")?)
                .map_err(|error| format!("client_static_order.json: {error}"))?;

        let table = data.deck_codes()?;
        let mut entries: Vec<_> = table.values().collect();
        entries.sort_unstable_by(|a, b| (a.id, &a.deck_code_id).cmp(&(b.id, &b.deck_code_id)));
        let mut codes = HashMap::new();
        for entry in entries {
            codes
                .entry(entry.card.clone())
                .or_insert_with(|| entry.deck_code_id.clone());
        }
        cards.set_native_codes(codes);
        cards.add_native_code_aliases(table.into_iter().map(|(code, entry)| (code, entry.card)));

        Ok(Self {
            program: Arc::new(program),
            cards: Arc::new(cards),
            declarations: Arc::new(declarations),
            static_card_order: static_card_order.into(),
        })
    }

    pub fn session(
        &self,
        info: &MatchStartingInfo,
        initial_order: Option<Vec<i32>>,
    ) -> Result<Session, String> {
        let data = &info.match_and_starting_data;
        let md = &data.match_data;
        let sd = &data.starting_data;
        let left_hq = sd.location_card_left.as_ref().ok_or("缺少玩家总部")?;
        let right_hq = sd.location_card_right.as_ref().ok_or("缺少人机总部")?;
        let side_cards = |side,
                          hq: &crate::models::MatchLocation,
                          hand: &[crate::models::MatchCard],
                          deck: &[crate::models::MatchCard]| {
            let mut cards = vec![StartCard {
                card_id: hq.card_id,
                name: hq.name.clone(),
                side,
                loc: Loc::Board,
                location_number: hq.location_number,
            }];
            for (loc, group) in [(Loc::Hand, hand), (Loc::Deck, deck)] {
                cards.extend(group.iter().map(|card| StartCard {
                    card_id: card.card_id,
                    name: card.name.clone(),
                    side,
                    loc,
                    location_number: card.location_number,
                }));
            }
            cards
        };
        let start = StartInfo {
            match_id: md.match_id as u32,
            turn: 1,
            players: [i64::from(md.player_id_left), i64::from(md.player_id_right)],
            left: side_cards(Side::Left, left_hq, &sd.starting_hand_left, &sd.deck_left),
            right: side_cards(
                Side::Right,
                right_hq,
                &sd.starting_hand_right,
                &sd.deck_right,
            ),
            factions: [
                client_faction(&left_hq.faction),
                client_faction(&sd.ally_faction_left),
                client_faction(&right_hq.faction),
                client_faction(&sd.ally_faction_right),
            ],
        };
        let unknown = start
            .left
            .iter()
            .chain(&start.right)
            .filter(|card| self.cards.get(&card.name).is_none())
            .map(|card| card.name.as_str())
            .collect::<BTreeSet<_>>();
        if !unknown.is_empty() {
            return Err(format!("静态卡牌定义缺失：{unknown:?}"));
        }
        let first_side = if md.start_side == "right" {
            Side::Right
        } else {
            Side::Left
        };
        let mut vm = Vm::new(Arc::clone(&self.program), Box::new(Prims));
        vm.arena.string_sink = Some(Vec::new());
        vm.state = start.build_state_with_db(start.match_id, Some(&self.cards));
        if let Some(order) = initial_order {
            vm.state.initial_card_order = order;
        }
        let hq = (
            i64::from(vm.state.right.hq_defense),
            i64::from(vm.state.left.hq_defense),
        );
        vm.db = Some(Arc::clone(&self.cards));
        vm.declarations = Arc::clone(&self.declarations);
        vm.static_card_order = Arc::clone(&self.static_card_order);
        let mut session = Session::new(
            SessionConfig {
                players: start.players.to_vec(),
                first_side,
                checksum_key: format!("{:02}", md.match_id % 100),
                hq,
            },
            vm,
            HashMap::new(),
        );
        session.sync_clock();
        session.register_triggers(&self.cards);
        Ok(session)
    }
}

#[cfg(all(test, feature = "client-data-tests"))]
mod tests {
    use super::*;
    use crate::models::{MatchAndStartingData, MatchData, MatchLocation, StartingData};

    #[test]
    fn opens_r126_blueprint_session_with_client_tables() {
        let backend = BlueprintBackend::load(&ClientData::from_env()).unwrap();
        let hq = |card_id, side, name: &str, faction: &str| MatchLocation {
            card_id,
            name: name.into(),
            faction: faction.into(),
            location: format!("board_hq{side}"),
            location_number: 0,
            is_gold: false,
        };
        let info = MatchStartingInfo {
            local_subactions: true,
            match_and_starting_data: MatchAndStartingData {
                match_data: MatchData {
                    match_id: 123456,
                    start_side: "left".into(),
                    player_id_left: 1,
                    player_id_right: 2,
                    ..Default::default()
                },
                starting_data: StartingData {
                    location_card_left: Some(hq(1, "left", "card_location_london", "Britain")),
                    location_card_right: Some(hq(41, "right", "card_location_berlin", "Germany")),
                    ..Default::default()
                },
            },
        };

        let session = backend.session(&info, Some(vec![1, 41])).unwrap();
        assert_eq!(session.vm.state.left.hq_defense, 20);
        assert_eq!(session.vm.state.right.hq_defense, 20);
        assert_eq!(session.vm.state.initial_card_order, [1, 41]);
        assert!(session.vm.static_card_order.len() > 1000);
    }
}
