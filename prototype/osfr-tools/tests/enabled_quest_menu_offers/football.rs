//! Soccer quest trials with the shipped two halves, keepers and field AI.
//! Chase loose balls, tackle the opposing carrier and shoot across the keeper.
use super::*;
use osfr_tools::soccer_entry::{Content, Game};
use std::sync::LazyLock;

#[path = "../support/soccer_play.rs"]
mod play;

static CONTENT: LazyLock<Content> =
    LazyLock::new(|| Content::load(&content_dir().join("soccer.json")).unwrap());

pub(super) fn row(step: &serde_json::Value) -> Option<&'static Game> {
    CONTENT.game(step.get("minigame_id")?.as_u64()? as u32)
}

#[test]
fn soccer_matches_reach_their_own_end_screen_and_pay_once() {
    // Close must zone back through the opening world's encounter engine.
    let fixture = Fixture::new();
    fixture.copy_content("soccer.json");
    assert!(CONTENT.config().bot_ai);
    check_routes(fixture, "soccer", |steps| {
        steps.iter().any(|o| o["kind"] == "finish_minigame")
            && steps.iter().all(|o| o["kind"] == "talk_to_npc" || row(o).is_some())
    });
}

impl Client {
    pub(super) fn play_soccer(&mut self, quest: u32, index: usize, game: &Game) {
        self.now = play::win_regulation(&mut self.game, &self.at, self.now, &CONTENT, game);
        assert_eq!(npc_quest_chain::counts(&self.game, quest)[index], 1);
        assert!(self.send(vec![26, 0, 42, 0]).unwrap().scene_zoning.is_some());
        assert!(!self.game.is_soccer_active());
    }
}
