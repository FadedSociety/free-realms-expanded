//! The activity catalogue plus hosted queues. Queue 51 is formed by the
//! staged SharedWorld; the Pirates line applies requests after commit.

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
        if self.snow_line_stats.is_some() && matches!(crate::matchmaking::snow_request(inner),
            Some(crate::matchmaking::SnowRequest::Join { .. } | crate::matchmaking::SnowRequest::Answer { .. }))
        {
            return Ok(Some(Outcome::default()));
        }
        let listings = self.match_listings()?;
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

    pub(super) fn match_listings(&self) -> io::Result<crate::matchmaking::Listings> {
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
        if let Some(stats) = self.snow_line_stats.filter(|_| self.event_running("snow_days")) {
            listings = listings.with_hosted_queue(crate::matchmaking::snow_row(), stats)
                .map_err(|e| invalid(e.to_string()))?;
        }
        Ok(listings)
    }
}
