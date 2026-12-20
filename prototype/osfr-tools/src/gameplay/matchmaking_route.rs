//! Matchmaking list/stat replies, the empty in-progress list, and the lobby
//! close request. The wire codecs and the reconstructed listing policy live in
//! `crate::matchmaking`; this module only connects them to the activity
//! catalogue the portal already publishes.
//!
//! A join is refused without touching queue, character or session state, but for
//! Pirate's Plunder's own queue: its 141/3 join and 141/6 cancel stage a request
//! the World applies after the commit (`pirates_queue_packet`), and its row is
//! in the list.

use super::*;

impl Gameplay {
    pub(super) fn handle_matchmaking(&mut self, inner: &[u8]) -> io::Result<Option<Outcome>> {
        // Cheap family gate: every other in-world packet returns before the
        // catalogue is turned into queue rows.
        if !crate::matchmaking::handles(inner) {
            return Ok(None);
        }
        if let Some(out) = self.pirates_queue_packet(inner) {
            return Ok(Some(out));
        }
        let mut listings = crate::matchmaking::Listings::from_activities(self.activities.activities())
            .map_err(|error| invalid(error.to_string()))?;
        if let (Some(rules), Some(stats)) = (self.pirates_queue_rules(), self.pirates_link.line) {
            // (R) Free for all: each player is a team of one.
            let most = u32::try_from(rules.max_players).unwrap_or(1);
            let row = crate::matchmaking::QueueRow::new(
                rules.queue_id,
                rules.name_id,
                0,
                1,
                most,
                1,
                most,
                0,
                [0; 7],
                rules.description_id,
                rules.icon_id,
                [0; 2],
                0,
                0,
            );
            listings = listings.with_hosted_queue(row, stats).map_err(|error| invalid(error.to_string()))?;
        }
        let Some(result) = crate::matchmaking::route(inner, &listings)
            .map_err(|error| invalid(error.to_string()))?
        else {
            return Ok(None);
        };
        let mut out = Outcome {
            replies: result.replies,
            ..Outcome::default()
        };
        if let Some(refusal) = result.refusal {
            out.replies.push(chat::system(refusal.message()));
        }
        Ok(Some(out))
    }
}
