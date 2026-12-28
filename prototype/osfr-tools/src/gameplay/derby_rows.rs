//! Derby row selection at ordinary NPC entry (T791).
//!
//! A trainer offers the first open journal challenge it hosts. Otherwise prefer its local
//! free-play arena over a challenge that happens to occur earlier in the row table.

use super::*;

impl Gameplay {
    /// The `game_id` the derby option at `npc_id` enters now. `None` only when this NPC hosts no
    /// row, which the caller's `DerbyGateway::admit` already refuses.
    pub(super) fn derby_row_for(&self, npc_id: u64) -> Option<i32> {
        let derby = self.derby.as_ref()?;
        let wanted = self
            .npc_quests
            .as_ref()
            .map(crate::quest_engine::QuestEngine::open_finish_minigame_ids)
            .unwrap_or_default();
        for id in wanted {
            if let Some(row) = derby.rows_for(npc_id).find(|row| row.game_id() as u32 == id) {
                return Some(row.game_id());
            }
        }
        let mut first = None;
        for row in derby.rows_for(npc_id) {
            first.get_or_insert(row.game_id());
            if row.package().goal.as_ref().is_none_or(|goal| goal.is_empty()) {
                return Some(row.game_id());
            }
        }
        first
    }
}
