//! Exercise the table menu and the movie's report protocol, not injected quest events.
use super::*;
use mining_quest_chain::{type8_frame as frame, type8_payload as payload};
use npc_quest_chain::{coins, counts};
use osfr_tools::tower_defense::{CONTENT_FILE, TdContent, TdGameRow};
use std::sync::LazyLock;

static TD: LazyLock<TdContent> = LazyLock::new(|| TdContent::load(&content_dir()).unwrap());

pub(super) fn game(o: &serde_json::Value, run: u32) -> Option<&'static TdGameRow> {
    // History Comes Alive! takes either map. Use the other one after reconnect.
    let leaf = if o["kind"] == "any_of" { &o["alternatives"][(run - 1) as usize] } else { o };
    if leaf["kind"] != "finish_minigame" {
        return None;
    }
    let id = leaf["minigame_id"].as_i64()?;
    TD.games.iter().find(|g| i64::from(g.game_id) == id)
}

#[test]
fn defense_orders_require_a_real_table_and_the_last_wave_before_hand_in() {
    let fixture = gathering::fixture();
    fixture.copy_content(CONTENT_FILE);
    fixture.copy_content("board_tables.json");
    check_records(fixture, "Tower Defense", |q| q.objectives.iter().any(|o| game(o, 1).is_some()));
}

impl Client {
    pub(super) fn defend(&mut self, q: &RawQuest, index: usize, game: &TdGameRow) {
        let quest = q.id;
        let map = game.game_id;
        let click = index.checked_sub(1).filter(|&i| q.objectives[i]["kind"] == "interact_actor");
        let table = TD.tables.iter().filter(|t| t.games.contains(&(map as u32)))
            .filter(|t| click.is_none_or(|i| q.objectives[i]["actor_guid"] == t.npc))
            .min_by_key(|t| {
                t.position.iter().zip(self.at.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>().to_bits()
            }).unwrap_or_else(|| panic!("quest {quest}: no table for {map}"));
        let stages: u32 = game.map.split('^').nth(8).unwrap().parse().unwrap();
        match quest {
            3150018 | 3954612 => assert_eq!((table.npc, stages), (100_000_002_344, 10)),
            3953106 => assert_eq!((table.npc, stages), (100_000_004_094, 25)),
            3953107 => assert_eq!((table.npc, map, stages), (100_000_004_627, 257, 25)),
            3957099 => assert_eq!((table.npc, map), (100_000_033_388, 259)),
            _ => {}
        }
        self.at = character_at_for(CHARACTER, 0, table.position);
        self.now += 10;
        self.game.on_location(&self.at, self.now).unwrap();
        if let Some(i) = click {
            assert_eq!(counts(&self.game, quest)[i], 0, "quest {quest}: proximity is not a click");
        }
        // Lose, then claim a win after replaying an older wave. Neither run pays or
        // advances the objective; a clean retry from the same table still can.
        for (last, rewind, verdict) in [
            (stages - 1, false, "FRServer_GameLost"),
            (stages, true, "FRServer_GameWon"),
            (stages, false, "FRServer_GameWon"),
        ] {
            let won = last == stages && !rewind;
            let menu = self.send(npc_interact(table.npc)).unwrap();
            if let Some(i) = click {
                assert_eq!(counts(&self.game, quest)[i], 1, "quest {quest}: click");
            }
            let choice = menu_option(&menu, game.name_id as u32);
            let offer = self.send(npc_select(table.npc, choice)).unwrap();
            let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("map offer");
            assert_eq!(card[11..15], map.to_le_bytes());
            let id = i32::from_le_bytes(card[3..7].try_into().unwrap());
            let wallet = coins(&self.game);
            self.send(frame(5, id)).unwrap();
            self.send(payload(id, "OnConnectMsg")).unwrap();
            let data = self.send(payload(id, "FRServer_ReadyForGameData")).unwrap();
            assert!(data.replies.iter().any(|p| p.starts_with(&[39, 0, 14])));
            for stage in 0..=last {
                self.now += u64::from(TD.min_stage_ms);
                self.send(payload(id, &format!("FRServer_CompletedStage\t{stage}"))).unwrap();
                if rewind && stage == 1 {
                    self.send(payload(id, "FRServer_CompletedStage\t0")).unwrap();
                }
            }
            self.send(payload(id, "FRServer_ScoreSet\t9000")).unwrap();
            assert_eq!(counts(&self.game, quest)[index], 0, "quest {quest}: before verdict");
            let end = payload(id, &format!("{verdict}\t9000"));
            let result = self.send(end.clone()).unwrap();
            let screen = result.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).expect("verdict");
            assert_eq!(screen[15], u8::from(won), "quest {quest}: map {map}");
            let again = self.send(end).unwrap();
            assert!(!again.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
            self.send(payload(id, "FRServer_GameOver")).unwrap();
            self.send(vec![26, 0, 42, 0]).unwrap();
            assert_eq!(coins(&self.game), wallet + u32::from(won) * TD.win_coins, "quest {quest}: coins");
            assert_eq!(counts(&self.game, quest)[index], u32::from(won), "quest {quest}: map {map}");
        }
        println!("quest {quest}: table {}, map {map}, {stages} waves, loss, rewind, win", table.npc);
    }
}
