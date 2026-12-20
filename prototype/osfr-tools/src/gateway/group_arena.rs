//! T441: a group's shared battle run, as one session's gateway sees it: lend the World's arena to
//! the engine around one staged action, and the member-side steps of the arena tick.

use super::Gateway;
use crate::chess::{ChessMessage, ChessParticipant, ChessTable};
use crate::hosted_table::HostedTable;
use crate::{derby_gateway::{DerbySeat, HostedDerby}, game_room::Limits};
use crate::encounter::{EncounterPhase, FieldParticipant, SharedArena};
use crate::gameplay::Outcome;
use std::io;

impl Gateway {
    /// A lobby game's offer for this player: the replies, and the run's instance if they took it.
    pub fn begin_hosted(
        &mut self,
        lobby_type: u32,
        table_id: u64,
        now_ms: u64,
    ) -> io::Result<(Vec<Vec<u8>>, Option<i32>)> {
        let guid = self.state.guid;
        let Some(game) = self.gameplay.as_deref_mut() else {
            return Ok((Vec::new(), None));
        };
        let (out, instance) = game.begin_hosted(lobby_type, guid, table_id, now_ms)?;
        Ok((out.replies, instance))
    }

    pub fn can_host(&self) -> bool {
        self.gameplay.as_deref().is_some_and(|game| game.can_host())
    }

    /// The other seat of a drawn lobby game, with the table lent: the replies.
    pub fn settle_hosted_chess(&mut self, now_ms: u64) -> io::Result<Vec<Vec<u8>>> {
        let guid = self.state.guid;
        let Some(game) = self.gameplay.as_deref_mut() else {
            return Ok(Vec::new());
        };
        Ok(game.settle_hosted_chess(guid, now_ms)?.replies)
    }

    /// A new two-seat table for the World to own.
    pub fn open_hosted_chess(
        &mut self,
        table_id: u64,
        white: ChessParticipant,
        black: ChessParticipant,
    ) -> io::Result<ChessTable> {
        let game = self.gameplay.as_deref_mut().ok_or_else(|| io::Error::other("no gameplay"))?;
        game.open_hosted_chess(table_id, white, black)
    }

    pub fn hosted_table(&self) -> Option<u64> {
        self.gameplay.as_deref()?.hosted_table()
    }

    /// The World no longer holds the game this player sits in.
    pub fn orphan_table(&mut self) {
        if let Some(game) = self.gameplay.as_mut() {
            game.orphan_table();
        }
    }

    /// A new room's limits from its host's options: `Ok(None)` a two-seat board game, `Err` a
    /// room whose options make no match.
    pub fn lobby_limits(&self, lobby_type: u32, options: &[(u32, u32)]) -> Result<Option<Limits>, ()> {
        self.gameplay.as_ref().map_or(Ok(None), |game| game.lobby_limits(lobby_type, options))
    }

    pub fn is_derby_lobby(&self, lobby_type: u32) -> bool {
        self.gameplay.as_ref().is_some_and(|game| game.is_derby_lobby(lobby_type))
    }

    pub fn can_host_soccer(&self) -> bool {
        self.gameplay.as_deref().is_some_and(|game| game.can_host_soccer())
    }

    pub fn host_soccer(
        &self,
        room: u32,
        options: &[(u32, u32)],
        seats: &[u64],
    ) -> io::Result<crate::soccer_entry::HostedSoccer> {
        let game = self.gameplay.as_ref().ok_or_else(|| io::Error::other("no gameplay"))?;
        game.host_soccer(room, options, seats)
    }

    pub fn sit_soccer(&mut self, table: &crate::soccer_entry::HostedSoccer) {
        if let Some(game) = self.gameplay.as_mut() {
            game.sit_soccer(table, &self.state);
        }
    }

    /// This player as a driver of a room's derby.
    pub fn derby_seat(&self, name: String) -> Option<DerbySeat> {
        self.gameplay.as_ref()?.derby_seat(self.state.guid, name)
    }

    /// A room's derby with every seat in it, for the World to own.
    pub fn host_derby(
        &self,
        room: u32,
        options: &[(u32, u32)],
        seats: &[DerbySeat],
    ) -> io::Result<HostedDerby> {
        let game = self.gameplay.as_ref().ok_or_else(|| io::Error::other("no gameplay"))?;
        game.host_derby(room, options, seats)
    }

    /// Take this player's seat in a room's derby; their next tick starts it for them.
    pub fn sit_derby(&mut self, table: &HostedDerby) {
        let guid = self.state.guid;
        if let Some(game) = self.gameplay.as_mut() {
            game.sit_derby(table, guid);
        }
    }

    /// This session runs under the shared World: Play joins its Pirate's Plunder line.
    pub fn open_pirates_line(&mut self, stats: (u32, u32)) {
        if let Some(game) = self.gameplay.as_deref_mut() {
            game.open_pirates_line(stats);
        }
    }

    /// A change to the Pirate's Plunder line this transaction asked for.
    pub fn take_pirates_request(&mut self) -> Option<crate::ship_combat::QueueRequest> {
        self.gameplay.as_deref_mut()?.take_pirates_request()
    }

    pub fn pirates_queue_rules(&self) -> Option<crate::ship_combat::QueueRules> {
        self.gameplay.as_deref()?.pirates_queue_rules()
    }

    /// Free to start a queued Pirate's Plunder match.
    pub fn can_sail(&self) -> bool {
        self.gameplay.as_deref().is_some_and(crate::gameplay::Gameplay::can_sail)
    }

    /// A queued match for `players` (guid, name), for the World to own as `id`.
    pub fn host_pirates(
        &self,
        id: u32,
        players: &[(u64, String)],
    ) -> io::Result<crate::ship_combat::HostedPirates> {
        let game = self.gameplay.as_deref().ok_or_else(|| io::Error::other("no gameplay"))?;
        game.host_pirates(id, players)
    }

    /// Take this player's seat in the World's match `id`; their next tick starts it for them.
    pub fn sit_pirates(&mut self, id: u32) {
        if let Some(game) = self.gameplay.as_deref_mut() {
            game.sit_pirates(id);
        }
    }

    pub fn lend_table(&mut self, table: HostedTable) {
        if let Some(game) = self.gameplay.as_deref_mut() {
            game.lend_table(table);
        }
    }

    pub fn reclaim_table(&mut self) -> Option<(HostedTable, Vec<ChessMessage>)> {
        self.gameplay.as_deref_mut()?.reclaim_table()
    }

    /// Copy this player's live battle run into a new shared arena.
    pub fn open_arena(&self) -> Option<SharedArena> {
        self.gameplay.as_deref()?.open_arena(self.state.guid)
    }

    /// Lend `arena` to this player's engine for the staged action. `false`: not in that run.
    pub fn enter_arena(&mut self, arena: &SharedArena) -> bool {
        let guid = self.state.guid;
        self.gameplay
            .as_deref_mut()
            .is_some_and(|game| game.enter_arena(arena, guid))
    }

    pub fn leave_arena(&mut self, arena: &mut SharedArena) {
        if let Some(game) = &mut self.gameplay {
            game.leave_arena(arena);
        }
    }

    /// This player as a target of the arena's enemies, once its scene is loaded.
    pub fn arena_participant(&self) -> Option<FieldParticipant> {
        if !self.loaded {
            return None;
        }
        self.gameplay.as_deref()?.arena_participant(&self.state)
    }

    pub fn run_phase(&self) -> Option<EncounterPhase> {
        self.gameplay.as_deref()?.run_phase()
    }

    pub fn tick_arena_enemies(
        &mut self,
        players: &[FieldParticipant],
        now_ms: u64,
        elapsed: u64,
    ) -> Vec<(u64, u32, Vec<Vec<u8>>)> {
        self.gameplay.as_deref_mut().map_or_else(Vec::new, |game| {
            game.tick_arena_enemies(players, now_ms, elapsed)
        })
    }

    pub fn receive_arena_damage(&mut self, damage: u32, now_ms: u64) -> io::Result<Outcome> {
        self.gameplay
            .as_deref_mut()
            .ok_or_else(|| super::invalid("arena damage requires gameplay"))?
            .receive_arena_damage(damage, now_ms)
    }

    pub fn finish_arena_win(&mut self, now_ms: u64) -> io::Result<Outcome> {
        self.gameplay
            .as_deref_mut()
            .ok_or_else(|| super::invalid("arena win requires gameplay"))?
            .finish_arena_win(now_ms)
    }
}
