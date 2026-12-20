//! The current player's Pixiewood route, including unbound ambient actors.
use super::*;
use crate::npc_interaction::{self, INTERACTION_RADIUS};

impl Gameplay {
    fn treat_distance(&self, at: &CharacterState, guid: u64) -> Option<f32> {
        if at.zone_id != 0 { return None; }
        let (_, _, pos) = self.npc_visibility.as_ref()?.model_location(guid)?;
        let distance: f32 = pos.iter().zip(at.position).map(|(&a, b)| (a - b).powi(2)).sum();
        (distance <= (INTERACTION_RADIUS * INTERACTION_RADIUS) as f32).then_some(distance)
    }

    pub(super) fn scare_treat_giver(&mut self, at: &CharacterState, out: &mut Outcome) {
        let Some(run) = self.npc_quests.as_ref().and_then(|engine| engine.treats()) else { return };
        // 67/3 has no actor target. Choose one marked body, never the entire crowd.
        let nearest = run.targets()
            .filter_map(|guid| Some((guid, self.treat_distance(at, guid)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((guid, _)) = nearest
            && self.npc_quests.as_mut().is_some_and(|engine| engine.scare(guid))
        {
            out.changed = true;
            // AnimationGroups.xml: emo_startled. Player-specific, not an ambient broadcast.
            out.replies.push(crate::encounter::animation(guid, 3368, false));
        }
    }

    pub(in crate::gameplay) fn treat_interaction(&mut self, at: &CharacterState, guid: u64) -> io::Result<Option<Outcome>> {
        let Some(engine) = self.npc_quests.as_ref() else { return Ok(None) };
        let Some((ready, line)) = engine.treat_line(guid) else { return Ok(None) };
        let mut out = Outcome::default();
        if self.in_rehearsal() || self.blocks(|gates| gates.location) || self.treat_distance(at, guid).is_none() {
            return Ok(Some(out));
        }
        // L8GVYeD4dKE 0:34: a close-up with a single Exit row, not a floating chat bubble.
        let exit = npc_interaction::dialogue_choice_row(npc_interaction::GOODBYE_CHOICE_RESPONSE, 3104);
        let mut dialogue = crate::gameplay::npc::dialogue_packet_rows(line as u32, vec![exit])
            .map_err(|_| invalid("could not encode trick-or-treat dialogue"))?;
        crate::gameplay::npc::patch_npc_actor(&mut dialogue, guid);
        if ready {
            // Stage the bag before spending the actor's receipt. A full bag keeps the
            // reaction and marker, so the same click can be retried after making room.
            let staged = if let Some(candy) = engine.treat_candy(guid) {
                let mut bag = self.inventory.clone();
                let grant = bag.grant(0, candy, 1)?;
                if bag.state().items.len() > self.inventory.state().bag_capacity() {
                    out.replies.push(crate::chat::system("Make room in your bag for the candy."));
                    return Ok(Some(out));
                }
                Some((bag, grant))
            } else {
                None
            };
            self.npc_quest_event(crate::quest_engine::QuestEvent::TreatClaim { actor: guid }, &mut out)?;
            if !out.changed { return Ok(Some(out)); }
            if let Some((bag, grant)) = staged {
                self.inventory = bag;
                out.granted_items.extend(grant.granted);
                out.replies.extend(grant.replies);
            }
        }
        self.pending_quest_choice = None;
        self.pending_choice_packets.clear();
        self.quest_conversation = None;
        if let Some(interaction) = &mut self.npc_interaction {
            interaction.open_direct_dialogue();
        }
        out.replies.push(dialogue);
        Ok(Some(out))
    }
}
