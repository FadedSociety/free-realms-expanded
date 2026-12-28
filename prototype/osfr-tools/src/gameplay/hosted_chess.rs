//! A lobby game, as one player's `Gameplay` sees it: the offer, and the World's table lent around
//! one message. The rules are `crate::chess` and `crate::checkers_lobby`;
//! `bin/osfr_gateway/room_routing.rs` owns the table.
use super::*;
use crate::chess::{ChessMessage, ChessParticipant, ChessTable};
use crate::hosted_table::{CHECKERS_LOBBY, HostedTable, TREASURE_WAR_LOBBY};

impl Gameplay {
    /// The lobby game's offer for this player; `None` when they cannot take it, with a line why.
    pub(crate) fn begin_hosted(
        &mut self,
        lobby_type: u32,
        player_id: u64,
        table_id: u64,
        now_ms: u64,
    ) -> io::Result<(Outcome, Option<i32>)> {
        let mut out = Outcome::default();
        if lobby_type == TREASURE_WAR_LOBBY {
            return self.begin_hosted_treasure_war(table_id, now_ms);
        }
        if lobby_type == CHECKERS_LOBBY {
            let Some((table, instance)) = self.checkers.begin_hosted(table_id, now_ms)? else {
                return Ok((out, None));
            };
            out.changed = table.changed;
            out.replies = table.replies;
            return Ok((out, Some(instance)));
        }
        let Some(chess) = self.chess.as_mut() else {
            return Ok((out, None));
        };
        match chess.begin_hosted(player_id, table_id, now_ms) {
            Ok((change, instance)) => {
                self.apply_chess(change, &mut out)?;
                Ok((out, Some(instance)))
            }
            Err(denied) => {
                out.replies.push(chat::system(denied.message()));
                Ok((out, None))
            }
        }
    }

    /// Free to sit down when a countdown ends.
    pub(crate) fn can_host(&self) -> bool {
        self.chess.is_some() && self.warp_blocker().is_none()
    }

    pub(crate) fn settle_hosted_chess(
        &mut self,
        player_id: u64,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let rewards = self.reward_snapshot();
        let Some(chess) = self.chess.as_mut() else {
            return Ok(out);
        };
        let change = chess.settle_hosted(player_id, now_ms, &rewards)?;
        self.apply_chess(change, &mut out)?;
        Ok(out)
    }

    pub(crate) fn open_hosted_chess(
        &mut self,
        table_id: u64,
        white: ChessParticipant,
        black: ChessParticipant,
    ) -> io::Result<ChessTable> {
        let chess = self.chess.as_mut().ok_or_else(|| invalid("chess is not loaded"))?;
        chess.open_hosted(table_id, white, black)
    }

    pub(crate) fn hosted_table(&self) -> Option<u64> {
        let chess = self.chess.as_ref().and_then(ChessService::hosted_table);
        let derby = || self.derby.as_ref()?.hosted_room().map(u64::from);
        let pirates = || self.pirates_table().map(u64::from);
        chess.or(self.checkers.hosted_table())
            .or_else(|| self.hosted_treasure_war())
            .or_else(derby).or_else(pirates)
            .or_else(|| self.soccer_room.as_ref().map(|room| u64::from(room.id)))
            .or_else(|| self.snow_seat.as_ref().map(|seat| u64::from(seat.id)))
    }

    /// The World no longer holds the game this player sits in.
    pub(crate) fn orphan_table(&mut self) {
        if let Some(derby) = self.derby.as_mut() {
            derby.orphan();
        }
        self.orphan_pirates();
        if let Some(seat) = &mut self.snow_seat { seat.lost = true; }
        if let Some(room) = &mut self.soccer_room {
            room.lost = true;
        }
    }

    pub(crate) fn lend_table(&mut self, table: HostedTable) {
        match table {
            HostedTable::Chess(table) => {
                if let Some(chess) = self.chess.as_mut() {
                    chess.lend(table);
                }
            }
            HostedTable::Checkers(game) => self.checkers.lend(game),
            HostedTable::TreasureWar(game) => self.lend_treasure_war(*game),
            HostedTable::Derby(derby) => {
                if let Some(mine) = self.derby.as_mut() {
                    mine.lend(*derby);
                }
            }
            HostedTable::Pirates(pirates) => self.lend_pirates(*pirates),
            HostedTable::Soccer(table) => self.lend_soccer(table),
            HostedTable::Snowfight(game) => self.snow_table = Some(game),
        }
    }

    pub(crate) fn reclaim_table(&mut self) -> Option<(HostedTable, Vec<ChessMessage>)> {
        if let Some(table) = self.snow_table.take() {
            return Some((HostedTable::Snowfight(table), crate::hosted_table::messages(std::mem::take(&mut self.snow_relay))));
        }
        let chess = self.chess.as_mut().and_then(ChessService::reclaim);
        let chess = chess.map(|(table, relay)| (HostedTable::Chess(table), relay));
        let checkers = self.checkers.reclaim();
        let derby = || {
            let (table, relay) = self.derby.as_mut()?.reclaim()?;
            Some((HostedTable::Derby(Box::new(table)), crate::hosted_table::messages(relay)))
        };
        let board = chess.or(checkers.map(|(game, relay)| (HostedTable::Checkers(game), relay)));
        if let Some(found) = board.or_else(derby) {
            return Some(found);
        }
        if let Some((game, relay)) = self.reclaim_treasure_war() {
            return Some((HostedTable::TreasureWar(Box::new(game)), relay));
        }
        if let Some((table, relay)) = self.reclaim_soccer() {
            return Some((HostedTable::Soccer(table), crate::hosted_table::messages(relay)));
        }
        let (table, relay) = self.reclaim_pirates()?;
        Some((HostedTable::Pirates(Box::new(table)), crate::hosted_table::messages(relay)))
    }
}
