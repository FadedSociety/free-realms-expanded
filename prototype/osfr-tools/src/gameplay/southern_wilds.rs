//! Job Center is an opening stage, not a second, independently payable world quest.
//! Its final conversation opens the Southern Wilds in the regional journal.
//! Bartle and Valerian use session-only Thanks panels for the two preceding reports.
use super::*;
use crate::encounter::{SharedFieldAction, SharedFieldState};
use crate::opening::{JOB_CENTER, JobCenterDialogue};
use crate::opening_abilities::{HIDE, SPRAY, TRAINING_SLOT};
use crate::quest_engine::QuestEvent;

const WAY: u32 = 3_000_064;
const SUNSPARK: u64 = 9_500_000_565;

#[derive(Clone, Copy, Debug)]
pub(super) enum Panel {
    Offer(u64, u32),
    Talk(u64, &'static [u32]),
    TurnIn(u64, u32),
}

const SHOWDOWN: u32 = 910011;
const TO_QUEEN: u32 = 910012;

fn queen_offer_ready(opening: &OpeningEngine, actor: u64) -> bool {
    opening.active_stage().is_some_and(|stage| stage.id == TO_QUEEN && stage.giver_guid == actor)
        && !opening.state().stages[&TO_QUEEN].accepted
}

// JrQj6bJmXhE 482–496 and yrpmMEqgcL4 0–12: each report precedes the
// same speaker's next offer. Valerian's Thanks itself supplies the last Talk.
fn report(opening: &OpeningEngine, actor: u64) -> Option<(u32, u32)> {
    let stage = opening.active_stage()?;
    if stage.turnin_guid != actor || !opening.tracking(stage.id) { return None; }
    let text = match (stage.id, opening.state().stages[&stage.id].counts.as_slice()) {
        (SHOWDOWN, [1]) => 4420108,
        (TO_QUEEN, [1, _]) => 4420116,
        _ => return None,
    };
    Some((stage.id, text))
}

impl Gameplay {
    pub(super) fn show_story_panel(&mut self, actor: u64, out: &mut Outcome) -> io::Result<bool> {
        let opening = self.opening()?;
        let (panel, screen) = if let Some((id, text)) = report(opening, actor) {
            (Panel::TurnIn(actor, id), crate::opening_journal::turnin_screen(actor, id, text))
        } else if queen_offer_ready(opening, actor) {
            let screen = crate::opening_journal::offer_screen(actor, TO_QUEEN, 4420113, 4420114, 4420115)?;
            (Panel::Offer(actor, TO_QUEEN), screen)
        } else if let Some(dialogue) = opening.job_center_dialogue(actor) {
            self.show_job_center(actor, dialogue, out)?;
            return Ok(true);
        } else {
            return Ok(false);
        };
        self.opening_panel = Some(panel);
        out.replies.push(screen);
        Ok(true)
    }

    fn show_job_center(
        &mut self, actor: u64, dialogue: JobCenterDialogue, out: &mut Outcome,
    ) -> io::Result<()> {
        let (panel, packet) = match dialogue {
            JobCenterDialogue::Offer => (Panel::Offer(actor, JOB_CENTER), JobCenterDialogue::offer_packet(actor)?),
            JobCenterDialogue::TurnIn => (Panel::TurnIn(actor, JOB_CENTER), JobCenterDialogue::turnin_packet(actor)?),
            JobCenterDialogue::Talk(lines) => {
                let &text = lines.first().ok_or_else(|| invalid("empty Job Center dialogue"))?;
                // yrpmMEqgcL4 92–100, 124–130, 158–164 and 194–228.
                let label = match text {
                    5100564 => 421937, // Like what?
                    5100566 | 5100578 => 2045, // Got it!
                    5100568 => 4645, // Go on.
                    5100574 => 423904, // Ok, got it.
                    5100576 => 434686, // Neat! Tell me more.
                    5100617 => 428912, // Okay
                    5100619 => 427239, // Okay!
                    _ => return Err(invalid("unknown Job Center dialogue")),
                };
                let row = npc_interaction::dialogue_choice_row(1, label);
                let mut packet = npc::dialogue_packet_rows(text, vec![row])
                    .map_err(|_| invalid("Job Center dialogue"))?;
                npc::patch_npc_actor(&mut packet, actor);
                (Panel::Talk(actor, lines), packet)
            }
        };
        self.opening_panel = Some(panel);
        out.replies.push(packet);
        Ok(())
    }

    pub(super) fn opening_panel_reply(
        &mut self, inner: &[u8], character: &CharacterState,
    ) -> io::Result<Option<Outcome>> {
        let Some(panel) = self.opening_panel else { return Ok(None) };
        let (actor, accept) = match (panel, inner) {
            (Panel::Offer(actor, expected), [49, 0, 2, 0, ..]) => {
                let (id, yes) = npc_interaction::decode_quest_reply_49_2(inner)
                    .map_err(|_| invalid("invalid opening answer"))?;
                if id != expected { return Ok(None); }
                (actor, yes)
            }
            (Panel::TurnIn(actor, expected), [49, 0, 14, 0, ..]) => {
                let id = npc_interaction::decode_quest_end_reply_49_14(inner)
                    .map_err(|_| invalid("invalid opening receipt"))?;
                if id != expected { return Ok(None); }
                (actor, true)
            }
            (Panel::Talk(actor, _), [26, 0, 6, 0, ..]) => {
                let answer = npc_interaction::decode_dialogue_response_26_6(inner)
                    .map_err(|_| invalid("invalid trainer response"))?;
                (actor, answer == 1)
            }
            (Panel::TurnIn(_, SHOWDOWN | TO_QUEEN), [26, 0, 4, 0])
            | (_, [26, 0, 8 | 10, 0, ..]) => {
                self.opening_panel = None;
                return Ok(None);
            }
            _ => return Ok(None),
        };
        self.opening_panel = None;
        let mut out = Outcome::default();
        let close = || {
            let mut replies = vec![END_DIALOG_26_4.to_vec()];
            if matches!(panel, Panel::TurnIn(_, SHOWDOWN | TO_QUEEN) | Panel::Offer(_, TO_QUEEN)) {
                replies.push(npc::DISMISS_QUEST_26_29.to_vec());
            }
            Some(Outcome { replies, ..Outcome::default() })
        };
        let opening = self.opening()?;
        if !accept || self.activity_busy() || self.actor_hidden(actor)
            || !opening.actors().iter().any(|a| a.guid == actor && a.zone_id == character.zone_id
                && a.position.iter().zip(character.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>()
                    <= a.interaction_radius.powi(2))
        {
            return Ok(close());
        }
        if let Panel::TurnIn(_, id @ (SHOWDOWN | TO_QUEEN)) = panel {
            if report(opening, actor).map(|(quest, _)| quest) != Some(id) { return Ok(close()); }
            // As for a direct opening interaction, commit the stage only if the grant succeeds.
            let mut staged = self.clone();
            staged.finish_opening_dialogue(actor, &mut out)?;
            let paid = staged.inventory_state().coins - self.inventory_state().coins;
            if paid > 0 {
                out.replies.push(crate::kart_rewards::reward_bundle_toast(actor, character.guid, paid, 0)?);
            }
            if !staged.show_story_panel(actor, &mut out)? {
                out.replies.push(npc::DISMISS_QUEST_26_29.to_vec());
            }
            *self = staged;
            return Ok(Some(out));
        }
        match (panel, opening.job_center_dialogue(actor)) {
            (Panel::Offer(_, TO_QUEEN), _) if queen_offer_ready(opening, actor) => {}
            (Panel::Offer(_, JOB_CENTER), Some(JobCenterDialogue::Offer))
            | (Panel::TurnIn(_, JOB_CENTER), Some(JobCenterDialogue::TurnIn)) => {}
            (Panel::Talk(_, lines), Some(JobCenterDialogue::Talk(current))) if current.ends_with(lines) => {
                if lines.len() > 1 {
                    self.show_job_center(actor, JobCenterDialogue::Talk(&lines[1..]), &mut out)?;
                    return Ok(Some(out));
                }
            }
            _ => return Ok(close()),
        }
        self.finish_opening_dialogue(actor, &mut out)?;
        if let Panel::Offer(_, quest) = panel {
            // 49/3 force-selects locally. The client need not echo a 47/12.
            self.opening_focus = Some(quest);
            // Accept hides the card but not the conversation HUD layer. As for
            // regional offers the dismiss must follow the journal updates.
            out.replies.push(npc::DISMISS_QUEST_26_29.to_vec());
        }
        if matches!(panel, Panel::TurnIn(_, JOB_CENTER)) && self.opening()?.job_center_complete()
            && let Some(engine) = self.npc_quests.as_mut()
        {
            engine.set_job_center_complete(true);
            if engine.can_offer(WAY, SUNSPARK) {
                let offer = engine.offer(WAY, SUNSPARK);
                self.append_npc_quest_outcome(offer, &mut out)?;
                for packet in &mut out.replies {
                    if packet.starts_with(&[49, 0, 1, 0]) { npc::patch_npc_actor(packet, actor); }
                }
            }
        }
        Ok(Some(out))
    }

    fn finish_opening_dialogue(&mut self, actor: u64, out: &mut Outcome) -> io::Result<()> {
        let before = self.opening()?.journal_entries();
        let result = self.opening_mut()?.on_interaction(actor)?;
        self.apply_opening(result, out)?;
        self.opening_equipment_events(out)?;
        self.sync_world_stage(out)?;
        self.append_journal_updates(&before, out)?;
        out.replies.push(END_DIALOG_26_4.to_vec());
        Ok(())
    }

    pub(super) fn bixie_spray_available(&self) -> bool {
        self.encounter.as_ref().is_some_and(|e| !e.active())
            && self.npc_quests.as_ref().is_some_and(|q| q.needs_bixie_spray())
    }

    // Handle only the displayed self action. Never interpret a field cast as a weapon
    // attack just because a hostile NPC was selected when the player pressed the key.
    pub(super) fn wilds_cast(
        &mut self, inner: &[u8], character: &CharacterState, now: u64,
    ) -> io::Result<Option<Outcome>> {
        if !inner.starts_with(&[36, 0, 10, 0]) || le::i32(inner, 4) != Some(1) {
            return Ok(None);
        }
        let Some(engine) = &self.encounter else { return Ok(None) };
        let spray = match le::i32(inner, 8) {
            Some(0) if self.active_profile() == Some(1) && self.opening.is_some() => false,
            Some(TRAINING_SLOT) if self.bixie_spray_available() => true,
            _ => return Ok(None),
        };
        if crate::abilities::unsupported_cast(inner)?.is_some() || self.activity_busy()
            || character.zone_id != engine.world().zone_id || engine.active()
        {
            return Ok(Some(refused(286)));
        }
        if spray {
            if engine.uses_shared_field() {
                return Ok(Some(Outcome {
                    shared_field: Some(SharedFieldAction::Ability { slot: TRAINING_SLOT, target: character.guid }),
                    ..Outcome::default()
                }));
            }
            return self.use_bixie_spray(character, now, None).map(Some);
        }
        if !matches!(le::u64(inner, 16), Some(target) if target == 0 || target == character.guid) {
            return Ok(Some(refused(286)));
        }
        if let Err(id) = self.encounter_mut()?.start_field_skill(HIDE, now) {
            return Ok(Some(refused(id)));
        }
        let (energy, max) = self.encounter()?.player_energy();
        let mut out = Outcome::default();
        out.replies.push(crate::abilities::build_energy(energy, max));
        // yrpmMEqgcL4 212–214: dark smoke at the feet. (R) Client invisibility
        // indicator 15570; retire the looping emitter with the effect clock.
        use crate::consumable_effects::{Kind, Spec};
        let (_, smoke) = self.consumable_effects.apply(character.guid, character.position, Spec {
            kind: Kind::Burst { composite_effect_id: 15570, target: 0 },
            duration_ms: 5_000, icon_id: 8345, name_id: HIDE,
        }, now).map_err(|_| invalid("Hide smoke"))?;
        out.replies.extend(smoke.to_self);
        out.nearby.extend(smoke.to_nearby);
        let before = self.opening()?.journal_entries();
        let result = self.opening_mut()?.on_event(OpeningEvent::AbilityUsed { ability_id: HIDE })?;
        self.apply_opening(result, &mut out)?;
        self.append_journal_updates(&before, &mut out)?;
        Ok(Some(out))
    }

    pub(super) fn use_bixie_spray(
        &mut self, character: &CharacterState, now: u64, field: Option<&mut SharedFieldState>,
    ) -> io::Result<Outcome> {
        if self.activity_busy() || character.zone_id != self.encounter()?.world().zone_id {
            return Ok(refused(286));
        }
        let engine = self.encounter_mut()?;
        if let Err(id) = engine.start_field_skill(SPRAY, now) {
            return Ok(refused(id));
        }
        let (effect, hits) = match field {
            Some(field) => engine.with_shared_fields(field, character.guid, |engine| {
                Ok(engine.spray_bixies(character.position, now))
            })?,
            None => engine.spray_bixies(character.position, now),
        };
        let mut out = Outcome::default();
        self.apply_encounter(effect, &mut out)?;
        for kind in hits {
            self.npc_quest_event(QuestEvent::UseAbility {
                ability_id: SPRAY, target_actor_kind_id: Some(kind),
            }, &mut out)?;
        }
        self.sync_tracked_target(character, &mut out);
        self.append_quest_markers(&mut out.replies);
        Ok(out)
    }
}

fn refused(id: i32) -> Outcome {
    Outcome { replies: vec![crate::abilities::build_failure(id)], ..Outcome::default() }
}
