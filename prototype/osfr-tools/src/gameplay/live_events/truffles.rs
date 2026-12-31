//! Fenwink gives five of a single flavor for trading (FR_Quest:Truffle_Shuffle).
//! A starter is not a completion: abandoning or reopening must not mint more sweets.
use super::*;
use crate::quest_engine::TRUFFLE_SHUFFLE;

const FLAVORS: [i32; 5] = [77_324, 77_325, 77_326, 77_327, 77_328];

pub(in crate::gameplay) enum Batch {
    None,
    Full,
    Ready(Inventory, Vec<Vec<u8>>, u64),
}

impl Gameplay {
    /// Stage the grant before accepting, but install it only when the event and
    /// quest gates have allowed 49/2. A refused accept cannot issue a receipt.
    pub(in crate::gameplay) fn prepare_truffle_batch(&self, quest: u32, accept: bool) -> io::Result<Batch> {
        if !accept || quest != TRUFFLE_SHUFFLE
            || self.npc_quests.as_ref().and_then(|q| q.state().pending_offer) != Some(quest)
        {
            return Ok(Batch::None);
        }
        let now = self.event_watch.clock.unwrap_or_else(unix_now_ms);
        if self.truffle_batch_ms.is_some_and(|last| now.saturating_sub(last) < 86_400_000) {
            return Ok(Batch::None);
        }
        let mut roll = [0; 4];
        getrandom::getrandom(&mut roll).map_err(|_| invalid("truffle draw unavailable"))?;
        let flavor = FLAVORS[u32::from_le_bytes(roll) as usize % FLAVORS.len()];
        match self.inventory.staged_bundle(0, std::iter::once((flavor, 5))) {
            Ok((staged, grant)) => Ok(Batch::Ready(staged, grant.replies, now)),
            Err(error) if crate::inventory::is_full_error(&error) => Ok(Batch::Full),
            Err(error) => Err(error),
        }
    }
}
