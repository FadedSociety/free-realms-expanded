//! Play at the nearest shipped Practice Dummy. Only the movie reports technique
//! totals; exercise the server referee, not the rendered sword gestures.
use super::*;
use mining_quest_chain::{type8_frame as frame, type8_payload as payload};
use npc_quest_chain::{coins, counts, find_menu_option};
use osfr_tools::sword_game::{CONTENT_FILE, SwordContent};
use std::sync::LazyLock;

static GAME: LazyLock<SwordContent> = LazyLock::new(|| SwordContent::load(&content_dir()).unwrap());

#[test]
fn practice_dummy_orders_distinguish_a_win_from_derps_score() {
    let fixture = gathering::fixture();
    fixture.copy_content(CONTENT_FILE);
    check_records(fixture, "practice dummy", |q| {
        q.objectives.iter().any(|o| o["minigame_id"] == GAME.game_id)
    });
}

impl Client {
    pub(super) fn practice(&mut self, quest: u32, index: usize) {
        let distance = |p: [f32; 3]| p.iter().zip(self.at.position)
            .map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        let dummy = GAME.dummies.iter().min_by(|a, b| {
            distance(a.position).total_cmp(&distance(b.position))
        }).unwrap();
        println!("quest {quest}: dummy {} at {:.1} m", dummy.npc, distance(dummy.position).sqrt());
        self.at = character_at_for(CHARACTER, 0, dummy.position);
        let old = counts(&self.game, quest);
        assert_eq!(old[index], 0);
        if quest == 3020011 {
            // A perfect score claim beyond the six rounds' ceiling loses; a
            // legitimate win one point short pays the game but not Derp's order.
            self.swing(quest, dummy.npc, 30_001, false);
            assert_eq!(counts(&self.game, quest), old);
            self.swing(quest, dummy.npc, 11_999, true);
            assert_eq!(counts(&self.game, quest), old);
            self.swing(quest, dummy.npc, 12_000, true);
        } else {
            // 2OACNzhHYME 0:58–1:06: The Armor Shipment advances at 3,392 points.
            self.swing(quest, dummy.npc, 3_392, true);
        }
        assert_eq!(counts(&self.game, quest)[index], 1, "quest {quest}");
    }

    fn swing(&mut self, quest: u32, actor: u64, score: u32, won: bool) {
        let menu = self.send(npc_interact(actor)).unwrap();
        let row = find_menu_option(&menu, GAME.name_id as u32).expect("dummy's game row");
        let offer = self.send(npc_select(actor, row)).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(card[11..15], GAME.game_id.to_le_bytes());
        let id = i32::from_le_bytes(card[3..7].try_into().unwrap());
        let before = counts(&self.game, quest);
        let wallet = coins(&self.game);
        self.send(frame(5, id)).unwrap();
        self.send(payload(id, "OnConnectMsg")).unwrap();
        let data = self.send(payload(id, "FRServer_ReadyForGameData")).unwrap();
        let rounds = data.replies.iter().filter(|p| p.get(19..)
            .is_some_and(|s| s.starts_with(b"OnPhaseDataMsg\t"))).count() as u32;
        assert_eq!(rounds as usize, GAME.rounds.len());
        for round in 1..=rounds {
            self.now += 5_000;
            let total = score * round / rounds;
            self.send(payload(id, &format!("FRServer_ScoreSet\t{total}"))).unwrap();
            self.send(payload(id, "FRServer_CompleteLevel")).unwrap();
        }
        self.send(payload(id, &format!("FRServer_StopLevel\t{rounds}\t1"))).unwrap();
        assert_eq!(counts(&self.game, quest), before, "no quest credit on ScoreSet");
        let report = payload(id, &format!("FRServer_GameWon\t{score}\t0"));
        let result = self.send(report.clone()).unwrap();
        let end = result.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
        assert_eq!(end[15] == 1, won);
        if won {
            assert_eq!(end[24..28], score.to_le_bytes());
            assert!(coins(&self.game) > wallet);
        } else {
            assert_eq!(coins(&self.game), wallet);
        }
        let paid = coins(&self.game);
        let credited = counts(&self.game, quest);
        self.send(report).unwrap();
        assert_eq!(coins(&self.game), paid);
        assert_eq!(counts(&self.game, quest), credited);
        self.send(payload(id, "FRServer_GameOver")).unwrap();
        self.send(vec![26, 0, 42, 0]).unwrap();
    }
}
