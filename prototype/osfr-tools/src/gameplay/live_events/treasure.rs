//! Abominable's Treasure: a winning participant must answer the chest, not just see it.
use super::*;
use crate::{
    gameplay::npc::{dialogue_packet_rows, patch_npc_actor},
    hash::mix64,
    inventory::{BAG_STACKS, MAX_ITEMS},
    world_events::snowfall::CHEST,
};

// (R) A distinct response after Mitch's 303. The client echoes the offered id
// (009f6aa0); the answer carries neither the actor nor the battle it came from.
const CLAIM: i32 = 304;
const PROMPT_MS: u64 = 30_000; // (R) Short-lived even if the chest stays up longer.

#[derive(Clone)]
pub(super) struct Prompt {
    player: u64,
    run: u64,
    position: [f32; 3],
    opened_ms: u64,
}

impl Gameplay {
    pub(in crate::gameplay) fn clear_treasure_prompt(&mut self) {
        self.event_watch.treasure = None;
    }

    fn treasure_access(&self, character: &CharacterState) -> Option<(u64, bool)> {
        let (run, eligible) = self.event_watch.raid.claim?;
        if character.zone_id != crate::world::OPEN_WORLD_ZONE || self.activity_busy()
            || self.in_rehearsal() || !self.event_running("snow_days")
        {
            return None;
        }
        let at = self.npc_table()?.actor_position(CHEST)?;
        let distance: f64 = at.into_iter().zip(character.position)
            .map(|(a, b)| (f64::from(a) - f64::from(b)).powi(2)).sum();
        (distance <= npc_interaction::INTERACTION_RADIUS.powi(2))
            .then_some((run, eligible && !self.event_watch.claimed))
    }

    pub(in crate::gameplay) fn treasure_packet(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if inner.starts_with(&[26, 0, 8, 0]) {
            self.clear_treasure_prompt();
            if le::u64(inner, 4) != Some(CHEST) {
                return Ok(None);
            }
            npc_interaction::decode_npc_interact_26_8(inner)
                .map_err(|_| invalid("invalid NPC interaction request"))?;
            let Some((run, eligible)) = self.treasure_access(character) else {
                return Ok(Some(Outcome::default()));
            };
            // NJHypBoFXY4 3:18: one green plus. Image/background pairs from
            // Sanctuary QuestDialogue; (R) PC 421219-20 for a locked chest.
            let (text, mut row) = if eligible {
                (421217, npc_interaction::dialogue_choice_row(CLAIM, 421218))
            } else {
                (421219, npc_interaction::dialogue_choice_row(npc_interaction::GOODBYE_CHOICE_RESPONSE, 421220))
            };
            row[3] = if eligible { 303 } else { 4008 };
            row[4] = 17;
            let mut dialogue = dialogue_packet_rows(text, vec![row])
                .map_err(|_| invalid("could not encode Abominable's Treasure dialogue"))?;
            patch_npc_actor(&mut dialogue, CHEST);
            self.pending_quest_choice = None;
            self.pending_choice_packets.clear();
            self.quest_conversation = None;
            if let Some(menu) = &mut self.npc_interaction {
                menu.open_direct_dialogue();
            }
            self.event_watch.treasure = eligible.then_some(Prompt {
                player: character.guid,
                run,
                position: character.position,
                opened_ms: now_ms,
            });
            return Ok(Some(Outcome { replies: vec![dialogue], ..Outcome::default() }));
        }
        if inner == [26, 0, 4, 0] {
            self.clear_treasure_prompt();
        }
        if !inner.starts_with(&[26, 0, 6, 0]) {
            return Ok(None);
        }
        let Some(prompt) = self.event_watch.treasure.take() else { return Ok(None) };
        let selected = npc_interaction::decode_dialogue_response_26_6(inner)
            .map_err(|_| invalid("invalid dialogue response"))?;
        let mut out = Outcome::default();
        out.replies.push(npc_interaction::encode_dialogue_close_26_4());
        if selected != CLAIM || prompt.player != character.guid || prompt.position != character.position
            || now_ms.checked_sub(prompt.opened_ms).is_none_or(|age| age >= PROMPT_MS)
            || self.treasure_access(character) != Some((prompt.run, true))
        {
            return Ok(Some(out));
        }

        // NJHypBoFXY4 3:22, B7L6WWbJZ0I 2:00, JtQ8pYVYxIo 0:08.
        // (R) Equal weights over the filmed stacks. Reopening cannot reroll a full bag.
        let prize = match mix64(character.guid ^ mix64(prompt.run)) % 3 {
            0 => (76621, 2),
            1 => (76625, 2),
            _ => (76624, 1),
        };
        let limit = self.inventory.state().bag_stacks().max(BAG_STACKS);
        let (bag, grant) = match self.inventory.staged_bundle(0, std::iter::once(prize)) {
            Ok((bag, grant)) if bag.state().bag_stacks() <= limit => (bag, grant),
            Err(error) if self.inventory.state().items.len() < MAX_ITEMS => return Err(error),
            _ => {
                out.replies.push(chat::system("Make room in your bag, then open Abominable's Treasure again."));
                return Ok(Some(out));
            }
        };
        let item = bag.presentation(prize.0)?;
        out.replies.extend(grant.replies);
        for &(instance, quantity) in &grant.granted {
            out.replies.push(mystery_chest::item_toast(
                CHEST, character.guid, instance, prize.0, quantity, 0, item,
            )?);
        }
        self.inventory = bag;
        out.granted_items = grant.granted;
        out.changed = true;
        self.event_watch.claimed = true;
        self.apply_achievement_events(vec![("abominable_treasure_claimed".into(), 1)], &mut out);
        Ok(Some(out))
    }
}
