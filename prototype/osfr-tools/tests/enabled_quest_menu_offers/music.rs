//! Feeling the Beat! selects a song via the drawn stand's menu. The movie reports
//! the score; only a timed, settled win can advance the difficulty objective.
use super::*;
use mining_quest_chain::{type8_frame as frame, type8_payload as payload};
use npc_quest_chain::{coins, counts};
use osfr_tools::music_game::{CONTENT_FILE, MusicContent};
use std::sync::LazyLock;

static MUSIC: LazyLock<MusicContent> = LazyLock::new(|| MusicContent::load(&content_dir()).unwrap());

pub(super) fn stand_click(o: &serde_json::Value) -> bool {
    o["kind"] == "talk_to_npc" && o["text_string_id"] == 94539
}

pub(super) fn song(o: &serde_json::Value) -> bool {
    o["kind"] == "finish_minigame" && matches!(o["minigame_id"].as_u64(), Some(201..=205))
}

#[test]
fn music_orders_require_the_right_stand_and_the_filmed_difficulty() {
    let fixture = gathering::fixture();
    fixture.copy_content(CONTENT_FILE);
    check_records(fixture, "music stand", |q| q.objectives.iter().any(song));
}

impl Client {
    pub(super) fn perform(&mut self, q: &RawQuest, index: usize) {
        // iECU7wt9uvc: Novice, Musician, Bandmaster, Conductor, Maestro.
        let game = match q.id {
            3954977 => 201,
            3954907 | 3954939 => 202,
            3954981 => 203,
            3955024 => 204,
            3958130 => 205,
            _ => panic!("unknown music quest {}", q.id),
        };
        let stand = if index == 0 {
            // Holiday Recital and The Next Big Star need a win, no prior click.
            9_500_005_843
        } else {
            let click = &q.objectives[index - 1];
            assert!(stand_click(click));
            assert_eq!(counts(&self.game, q.id)[index - 1], 0);
            click["npc_id"].as_u64().unwrap()
        };
        if game == 205 {
            // The wrong stand cannot stand in for Snowhill, even with a Maestro win.
            let old = counts(&self.game, q.id);
            self.play_song(9_500_003_432, game, false);
            assert_eq!(counts(&self.game, q.id), old);
            for easier in 201..205 {
                self.play_song(stand, easier, false);
                assert_eq!(counts(&self.game, q.id), [1, 0, 0], "game {easier}");
            }
            self.play_song(stand, game, true);
            assert_eq!(counts(&self.game, q.id), [1, 0, 0], "too early");
        }
        self.play_song(stand, game, false);
        let progress = counts(&self.game, q.id);
        assert_eq!(progress[index], 1, "quest {} game {game}", q.id);
        if index > 0 {
            assert_eq!(progress[index - 1], 1);
        }
    }

    fn play_song(&mut self, stand: u64, game: i32, early: bool) {
        let (at, actor) = shipped().giver(CHARACTER, stand).unwrap();
        self.at = at;
        let song = MUSIC.games.iter().find(|r| r.game_id == game).unwrap();
        let menu = self.send(npc_interact(actor)).unwrap();
        let option = menu_option(&menu, song.name_id as u32);
        let offer = self.send(npc_select(actor, option)).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(card[11..15], game.to_le_bytes());
        let id = i32::from_le_bytes(card[3..7].try_into().unwrap());
        let before = coins(&self.game);
        self.send(frame(5, id)).unwrap();
        self.send(payload(id, "OnConnectMsg")).unwrap();
        let data = self.send(payload(id, "FRServer_ReadyForGameData")).unwrap();
        let phase = format!("OnPhaseDataMsg\t{}^{game}^", song.phase_id);
        assert!(data.replies.iter().any(|p| p.get(19..).is_some_and(|s| s.starts_with(phase.as_bytes()))));
        let duration = [37_000, 40_000, 49_500, 55_000, 58_000][(game - 201) as usize];
        // Client::send adds 10 ms. Report one ms early or at the song boundary.
        self.now += duration - 10 - u64::from(early);
        let report = payload(id, "FRServer_GameWon\t23710\t0");
        let out = self.send(report.clone()).unwrap();
        let verdict = out.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
        assert_eq!(verdict[15], u8::from(!early));
        let paid = coins(&self.game);
        if early {
            assert_eq!(paid, before);
        } else {
            assert!(paid >= before + song.win_coins);
        }
        self.send(report).unwrap();
        self.send(payload(id, "FRServer_GameOver")).unwrap();
        self.send(vec![26, 0, 42, 0]).unwrap();
        assert_eq!(coins(&self.game), paid);
    }
}
