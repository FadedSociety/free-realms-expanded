//! L962: Tower Defense's glue for `Gameplay`: Play on a Games window row offers that game, and its
//! lifecycle and movie packets route to it. The rules live in `crate::tower_defense`.
use super::*;
use crate::tower_defense::{CONTENT_FILE, TdContent, TowerDefense};

/// The Tower Defense games when `tower_defense.json` is present; without it no row is published.
pub(super) fn load_tower_defense(content: &Path) -> io::Result<Option<Box<TowerDefense>>> {
    if !content.join(CONTENT_FILE).is_file() {
        return Ok(None);
    }
    TowerDefense::new(&TdContent::load(content)?).map(|td| Some(Box::new(td)))
}

/// Makes the world's game tables and the dock's book stands clickable: each answers as NPC content
/// under its own guid.
pub(super) fn bind_tables(
    content: &Path,
    (td, ships, sword, spot, music, treasure_war): (
        &Option<Box<TowerDefense>>,
        &Option<Arc<crate::ship_combat::Content>>,
        &Option<Box<crate::sword_game::SwordGame>>,
        &Option<Box<crate::spot_game::SpotGame>>,
        &Option<crate::music_game::MusicGame>,
        &Option<Box<crate::treasure_war_table::TreasureWarTable>>,
    ),
    interaction: &mut Option<NpcInteraction>,
    visibility: &mut Option<crate::world::NpcVisibility>,
) -> io::Result<()> {
    let stands = ships.as_ref().map(|ships| ships.stand_menus()).unwrap_or_default();
    let mut boards = super::checkers_table::board_table_menus(content)?;
    boards.extend(super::sword_table::dummy_menus(sword));
    boards.extend(super::spot_table::telescope_menus(spot));
    boards.extend(super::music_table::stand_menus(music));
    boards.extend(super::treasure_war_table::arena_menus(treasure_war));
    if let Some(interaction) = interaction {
        interaction.set_pirates_stands(&stands);
        interaction.set_board_tables(&boards);
        if let Some(td) = td {
            interaction.set_tower_defense_tables(td.tables());
        }
    }
    if let Some(visibility) = visibility {
        visibility.bind_content_keys(stands.keys().copied());
        visibility.bind_content_keys(boards.keys().copied());
        if let Some(td) = td {
            visibility.bind_content_keys(td.tables().keys().copied());
        }
    }
    Ok(())
}

impl Gameplay {
    /// Play on a Tower Defense row: the 39/16 offer, or one refusal line.
    pub(super) fn begin_tower_defense(&mut self, id: u32) -> io::Result<Outcome> {
        let refused = |text: &str| Outcome {
            replies: vec![chat::system(text)],
            ..Outcome::default()
        };
        let game = i32::try_from(id).map_err(|_| invalid("tower defense game id"))?;
        let Some(td) = self.tower_defense.as_deref_mut() else {
            return Ok(refused("Tower Defense is not available."));
        };
        Ok(match td.begin(game)? {
            Some(run) => Outcome {
                changed: run.changed,
                replies: run.replies,
                ..Outcome::default()
            },
            None => refused("Finish your Tower Defense game first."),
        })
    }

    /// Only GameWon can pay in these four movies. Don't copy inventory and job
    /// profiles for every score frame, wave, or wheel-stop acknowledgement.
    pub(super) fn table_win_rewards(&self, inner: &[u8]) -> Option<crate::rewards::RewardState> {
        if !inner.starts_with(&[39, 0, 14]) {
            return None;
        }
        crate::minigame::movie_text(inner)
            .is_ok_and(|text| text.starts_with("FRServer_GameWon\t"))
            .then(|| self.reward_snapshot().with_gender(self.gender))
    }

    /// One packet for whichever table game is open, in the order the hub used to ask them one by one.
    pub(super) fn handle_table_games(
        &mut self,
        inner: &[u8],
        player_id: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if let Some(out) = self.handle_music(inner, player_id, now_ms)? {
            return Ok(Some(out));
        }
        if let Some(out) = self.handle_sword(inner, player_id, now_ms)? {
            return Ok(Some(out));
        }
        if let Some(out) = self.handle_spot(inner, player_id, now_ms)? {
            return Ok(Some(out));
        }
        if let Some(out) = self.handle_tower_defense(inner, player_id, now_ms)? {
            return Ok(Some(out));
        }
        self.handle_treasure_war(inner, player_id, now_ms)
    }

    /// One packet while a game is open (`None` otherwise). As for the songs (L961), only the lifecycle
    /// result (39/18) credits the minigame, once, and a win pays its coins first. The 39/18 score is the
    /// client's own total, so only the game id is quest authority (T787).
    pub(super) fn handle_tower_defense(
        &mut self,
        inner: &[u8],
        player_id: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if !(self.tower_defense.as_deref()).is_some_and(TowerDefense::is_active) {
            return Ok(None);
        }
        let rewards = self.table_win_rewards(inner);
        let Some(td) = self.tower_defense.as_deref_mut() else {
            return Ok(None);
        };
        let payer = rewards.as_ref().map(|state| (player_id, state));
        let Some(mut run) = td.route_with(inner, now_ms, payer)? else {
            return Ok(None);
        };
        let mut out = Outcome {
            changed: run.changed,
            ..Outcome::default()
        };
        // Only a validated win stages a grant. Credit the settled map (including Medium
        // Hive) through the existing quest objectives, never a movie report or a loss.
        if let Some(next) = run.reward_state {
            self.adopt_reward_state(next, &mut out)?;
            out.replies.extend(run.reward_packets);
            if let Some(result) = run.replies.iter().find(|p| p.starts_with(&[39, 0, 18])) {
                self.npc_movie_win(std::slice::from_ref(result), &mut out)?;
            }
        }
        run.replies.append(&mut out.replies);
        out.replies = run.replies;
        Ok(Some(out))
    }
}
