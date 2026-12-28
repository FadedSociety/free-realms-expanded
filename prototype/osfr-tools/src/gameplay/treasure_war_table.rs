//! Treasure War's glue for `Gameplay`: Play on the Games window row, the client's own card
//! doors (they send the same join) or the arena keeper offers a game against the computer, and
//! its lifecycle and movie packets route to it. A lobby reaches the two-player game through the
//! `*_hosted_treasure_war` functions, which mirror `hosted_chess.rs`. The rules live in
//! `crate::treasure_war`, the tables in `crate::treasure_war_table`.
use super::*;
use crate::{
    chess::ChessMessage,
    hosted_table::{TREASURE_WAR_CHOICE, TREASURE_WAR_LOBBY},
    kart_lobby_native::{
        LobbyDisplayRow, LobbyGamesRow, LobbyNativeBody, LobbyOptionsRow, LobbySettingsRow, LobbyValuesRow,
    },
    npc_interaction::{TableMenu, TableMenus},
    power_ups::Rng,
    treasure_war::{CONTENT_FILE, Content},
    treasure_war_table::{HostedMatch, TreasureWarTable},
};

/// The table when `treasure_war.json` is present; without it the row stays closed.
pub(super) fn load_treasure_war(content: &Path) -> io::Result<Option<Box<TreasureWarTable>>> {
    if !content.join(CONTENT_FILE).is_file() {
        return Ok(None);
    }
    let table = TreasureWarTable::new(Content::load(content)?, Rng::from_entropy()?)?;
    Ok(Some(Box::new(table)))
}

/// Whether players can start the game.
pub(super) fn is_open(table: &Option<Box<TreasureWarTable>>) -> bool {
    table.as_deref().is_some_and(TreasureWarTable::is_open)
}

/// Jackson's two-seat Quickplay. Like Chess, the fixed game setting is hidden;
/// the client uses its value to resolve the joined room's description and icon.
pub(super) fn register_lobby(
    table: &Option<Box<TreasureWarTable>>,
    body: &mut LobbyNativeBody,
) -> io::Result<()> {
    let Some(table) = table.as_deref().filter(|t| t.is_open()) else {
        return Ok(());
    };
    let key = TREASURE_WAR_LOBBY;
    let (setting, value) = TREASURE_WAR_CHOICE;
    if body.games.iter().any(|row| row.key == key)
        || body.settings.iter().any(|row| row.key == setting)
        || body.values.iter().any(|row| row.key == setting)
        || body.display.iter().any(|row| row.key == value)
    {
        return Err(invalid("Treasure War lobby or game selector id already in use"));
    }
    body.games.push(LobbyGamesRow {
        key,
        id: key as i32,
        game_type: key as i32,
        unknown: table.content().game_id,
        name_id: table.content().name_id,
    });
    // Kind 4 selects a game; 3038 is the native list's game-name column.
    body.settings.push(LobbySettingsRow {
        key: setting,
        fields: [setting as i32, 4, 3038, 0, value as i32],
    });
    body.values.push(LobbyValuesRow { key: setting, unknown: [setting as i32, value as i32, 1] });
    body.display.push(LobbyDisplayRow {
        key: value,
        unknown: value as i32,
        locale_id: table.content().name_id,
        text: table.content().game_id.to_string().into_bytes(),
    });
    for (setting, position) in [(11, 1), (setting as i32, 2), (13, 3)] {
        body.options.push(LobbyOptionsRow {
            key,
            unknown: [key as i32, setting, position],
        });
    }
    Ok(())
}

/// The arena keeper's menu: solo or the two-seat Quickplay list.
pub(super) fn arena_menus(table: &Option<Box<TreasureWarTable>>) -> TableMenus {
    let Some(content) = table
        .as_deref()
        .filter(|table| table.is_open())
        .map(|table| table.content())
    else {
        return TableMenus::new();
    };
    // `validate` holds both ids above 0.
    let menu = TableMenu {
        name: content.arena.name.clone(),
        position: content.arena.position,
        games: vec![(content.game_id as u32, content.name_id as u32)],
        lobbies: vec![(TREASURE_WAR_LOBBY, 433324)],
    };
    TableMenus::from([(content.arena.npc, menu)])
}

impl Gameplay {
    /// Whether `game` is the open Treasure War game (a game table's choice).
    pub(super) fn is_treasure_war(&self, game: u32) -> bool {
        (self.treasure_war.as_deref())
            .is_some_and(|table| table.is_open() && table.content().game_id as u32 == game)
    }

    /// Play: the 39/16 offer, or one refusal line. The caller has refused a busy player.
    pub(super) fn begin_treasure_war(&mut self) -> io::Result<Outcome> {
        let refused = |text: &str| Outcome {
            replies: vec![chat::system(text)],
            ..Outcome::default()
        };
        let Some(table) = self
            .treasure_war
            .as_deref_mut()
            .filter(|table| table.is_open())
        else {
            return Ok(refused(
                &crate::activity_portal::Refusal::TreasureWarClosed.message(),
            ));
        };
        Ok(match table.begin()? {
            Some(run) => Outcome {
                changed: run.changed,
                replies: run.replies,
                ..Outcome::default()
            },
            None => refused("Finish your game first."),
        })
    }

    /// One packet while a game is open (`None` otherwise). As for checkers, only the lifecycle
    /// result (39/18) credits the minigame, once, and a win pays its coins first.
    pub(super) fn handle_treasure_war(
        &mut self,
        inner: &[u8],
        player_id: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if !(self.treasure_war.as_deref()).is_some_and(TreasureWarTable::is_active) {
            return Ok(None);
        }
        let rewards = self.reward_snapshot();
        let Some(table) = self.treasure_war.as_deref_mut() else {
            return Ok(None);
        };
        let Some(run) = table.route_with(inner, now_ms, Some((player_id, &rewards)))? else {
            return Ok(None);
        };
        let mut out = Outcome {
            changed: run.changed,
            replies: run.replies.clone(),
            ..Outcome::default()
        };
        if let Some(next) = run.reward_state {
            self.adopt_reward_state(next, &mut out)?;
        }
        out.replies.extend(run.reward_packets);
        if run.replies.iter().any(|p| p.starts_with(&[39, 0, 18])) {
            self.npc_movie_win(&run.replies, &mut out)?;
        }
        Ok(Some(out))
    }

    /// A lobby game's content, for the World to deal the shared game from; `None` while closed.
    pub fn treasure_war_content(&self) -> Option<Arc<Content>> {
        let table = self
            .treasure_war
            .as_deref()
            .filter(|table| table.is_open())?;
        Some(table.content().clone())
    }

    /// Check both seats again at the countdown, before offering either run.
    pub fn can_host_treasure_war(&self) -> bool {
        is_open(&self.treasure_war) && self.warp_blocker().is_none() && self.hosted_table().is_none()
    }

    /// The lobby game's offer for this player, as `begin_hosted` is for chess and checkers: the
    /// run's instance, or `None` when they cannot take it.
    pub fn begin_hosted_treasure_war(
        &mut self,
        table_id: u64,
        now_ms: u64,
    ) -> io::Result<(Outcome, Option<i32>)> {
        let mut out = Outcome::default();
        if !self.can_host_treasure_war() {
            return Ok((out, None));
        }
        let Some((run, instance)) = self
            .treasure_war
            .as_deref_mut()
            .map(|t| t.begin_hosted(table_id, now_ms))
            .transpose()?
            .flatten()
        else {
            return Ok((out, None));
        };
        out.changed = run.changed;
        out.replies = run.replies;
        Ok((out, Some(instance)))
    }

    /// The lobby game this player's run belongs to.
    pub fn hosted_treasure_war(&self) -> Option<u64> {
        self.treasure_war
            .as_deref()
            .and_then(TreasureWarTable::hosted_table)
    }

    /// Lend the World's game for one message.
    pub fn lend_treasure_war(&mut self, game: HostedMatch) {
        if let Some(table) = self.treasure_war.as_deref_mut() {
            table.lend(game);
        }
    }

    /// The lent game back, with what the other seat is owed.
    pub fn reclaim_treasure_war(&mut self) -> Option<(HostedMatch, Vec<ChessMessage>)> {
        self.treasure_war
            .as_deref_mut()
            .and_then(TreasureWarTable::reclaim)
    }
}
