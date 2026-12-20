//! Play at the local table, not through a synthetic minigame win.
use super::*;
use mining_quest_chain::{type8_frame as frame, type8_payload as payload};
use npc_quest_chain::{coins, counts};
use osfr_tools::{checkers::{Board, COMPUTER, HUMAN}, power_ups::Rng};

pub(super) fn board_game(o: &serde_json::Value) -> bool {
    o["kind"] == "finish_minigame" && matches!(o["minigame_id"].as_u64(), Some(20 | 21))
}

#[test]
fn chess_and_checkers_orders_settle_at_the_table_before_hand_in() {
    let fixture = gathering::fixture();
    fixture.copy_content("board_tables.json");
    fixture.copy_content(osfr_tools::chess_service::CONTENT_FILE);
    check_records(fixture, "board game", |q| q.objectives.iter().any(board_game));
}

impl Client {
    pub(super) fn play_table(&mut self, q: &RawQuest, index: usize) {
        let quest = q.id;
        let game = q.objectives[index]["minigame_id"].as_u64().unwrap() as i32;
        let click = index.checked_sub(1).filter(|&i| q.objectives[i]["kind"] == "interact_actor");
        let tables = read_json(&content_dir().join("board_tables.json"));
        let (table, position, distance) = tables["tables"].as_array().unwrap().iter().map(|t| {
            let position: [f32; 3] = serde_json::from_value(t["position"].clone()).unwrap();
            let distance = position.iter().zip(self.at.position).map(|(a, b)| (a-b).powi(2)).sum::<f32>();
            (t["npc"].as_u64().unwrap(), position, distance)
        }).min_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        assert!(distance < 15.0_f32.powi(2), "quest {quest}: no nearby board");
        if let Some(i) = click {
            assert_eq!(q.objectives[i]["actor_guid"], table);
            assert_eq!(counts(&self.game, quest)[i], 0);
        }
        self.at = character_at_for(CHARACTER, 0, position);
        self.game.seed_chess(22);
        self.game.seed_checkers(9);
        let mut human = Rng::seeded(7);
        // The seeded checkers line loses twice before winning. Play through
        // results and reopen the same table; neither loss should pay or advance.
        for attempt in 1..=3 {
            let menu = self.send(npc_interact(table)).unwrap();
            if let Some(i) = click {
                assert_eq!(counts(&self.game, quest)[i], 1, "quest {quest}: table");
            }
            let row = menu_option(&menu, if game == 20 { 103183 } else { 103185 });
            let offer = self.send(npc_select(table, row)).unwrap();
            let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("game offer");
            assert_eq!(card[11..15], game.to_le_bytes());
            let id = i32::from_le_bytes(card[3..7].try_into().unwrap());
            self.send(frame(5, id)).unwrap();
            self.send(payload(id, "OnConnectMsg")).unwrap();
            self.send(payload(id, "OnStartGameMsg\t0")).unwrap();
            let wallet = coins(&self.game);
            let before = counts(&self.game, quest);
            assert_eq!(before[index], 0);
            let over = payload(id, "FRServer_GameOver");
            let early = self.send(over.clone()).unwrap();
            assert!(!early.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
            let (won, turns) = if game == 20 {
                let (end, line) = chess_bot::play_line(|text| self.board_move(id, text));
                (end == chess_bot::EndOfGame::Won, line.len())
            } else {
                self.checkers_line(id, &mut human)
            };
            println!("quest {quest}: table {table}, attempt {attempt}, {turns} turns, won={won}");
            assert_eq!(counts(&self.game, quest), before, "credit before ack");
            assert_eq!(coins(&self.game), wallet);
            let result = self.send(over.clone()).unwrap();
            let end = result.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
            assert_eq!(end[15], u8::from(won));
            let paid = coins(&self.game);
            if won {
                assert!(paid > wallet);
            } else {
                assert_eq!(paid, wallet, "loss paid as a win");
            }
            self.send(over).unwrap();
            self.send(vec![26, 0, 42, 0]).unwrap();
            assert_eq!(coins(&self.game), paid, "duplicate payout");
            assert_eq!(counts(&self.game, quest)[index], u32::from(won), "quest {quest}");
            if won {
                return;
            }
        }
        panic!("quest {quest}: no win in the seeded series");
    }

    fn board_move(&mut self, id: i32, text: &str) -> Vec<String> {
        self.send(payload(id, text)).unwrap().replies.iter()
            .filter(|p| p.starts_with(&[39, 0, 14]))
            .map(|p| std::str::from_utf8(&p[19..p.len()-1]).unwrap().to_owned()).collect()
    }

    fn checkers_line(&mut self, id: i32, human: &mut Rng) -> (bool, usize) {
        self.send(payload(id, "OnReadyMsg")).unwrap();
        let mut board = Board::default();
        for turn in 1..=200 {
            let (start, path) = board.computer_turn(HUMAN, human).unwrap();
            board.play(HUMAN, start, &path).unwrap();
            let steps = path.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
            let messages = self.board_move(id, &format!("OnMoveMsg\t{start}\t{steps}"));
            if let Some(end) = chess_bot::terminal(&messages) {
                return (end == chess_bot::EndOfGame::Won, turn);
            }
            // Rebuild the opponent's entire jump from the reply, not its random seed.
            let mut moves = messages.iter().skip_while(|s| *s != "OnCheckersEventMsg\t1\t1")
                .filter_map(|s| s.strip_prefix("OnCheckersEventMsg\t10\t"))
                .map(|s| s.split_once('\t').unwrap());
            let (from, to) = moves.next().expect("no opponent turn");
            let mut path = vec![to.parse().unwrap()];
            path.extend(moves.map(|(_, to)| to.parse::<u8>().unwrap()));
            board.play(COMPUTER, from.parse().unwrap(), &path).unwrap();
        }
        panic!("seeded checkers game did not finish");
    }
}
