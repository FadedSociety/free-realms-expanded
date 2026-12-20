//! Two independent personal rescues in Grexan's Camp. Only a successful site
//! interaction creates an actor. Neither the trainer kill, a cocoon click, nor
//! restoring a journal at the return step can summon a companion.
use super::*;
use crate::encounter::director::grexan::{CAMP, Spider};
use crate::quest_engine::{QuestEngine, QuestStatus};

const ZONE: u32 = 1233;
const UNTAMED: u32 = 3_958_550;
const FRIEND: u32 = 3_958_551;
const CAGE: &str = "quest-spider-cage-q3958550";
const SLEEPY: &str = "quest-sleepy-spider-q3958551";
const WILD_GUID: u64 = 9_600_000_030;
const PET_GUID: u64 = 9_600_000_031;

pub(super) fn is_grexan(node_type: &str) -> bool {
    matches!(node_type, CAGE | SLEEPY)
}

pub(super) fn private_actor(guid: u64) -> bool {
    matches!(guid, WILD_GUID | PET_GUID)
}

#[derive(Clone)]
pub(in crate::gameplay) struct Rescues {
    owner: u64,
    instance: i32,
    wild: bool,
    pet: Option<(QuestEscort, Spider)>,
}

fn rescued(quests: &QuestEngine, quest: u32) -> bool {
    // Only the pet's touch is preceded by a trainer kill.
    let touch = if quest == FRIEND { 1 } else { 0 };
    quests.progress(quest).is_some_and(|p| p.status == QuestStatus::Active
        && p.counts.get(touch) == Some(&1))
}

// (R) Model 52 is the camp's existing Trained Spider body. Global.Text
// 19183 names the cage occupant and 390655 the sleeping pet. The latter loses
// its sleep effect on touch; neither released body is another pickup.
fn release(guid: u64, at: [f32; 3]) -> io::Result<Vec<u8>> {
    let mut spawn = crate::world::content_spawn_template();
    spawn.actor_id = guid;
    spawn.name_string_id = if guid == WILD_GUID { 19183 } else { 390655 };
    spawn.model_id = 52;
    spawn.position = [at[0], at[1], at[2], 1.];
    spawn.rotation = [0., 0., 1., 0.];
    spawn.is_interactable = 0;
    spawn.interact_range = 0;
    if guid == PET_GUID {
        spawn.speed = patrol::MAX_PATROL_SPEED;
        (spawn.walk_animation_id, spawn.run_animation_id, spawn.stand_animation_id) =
            patrol::locomotion_animation_ids();
    }
    private_spawn(&spawn)
}

impl Gameplay {
    pub(super) fn pick_up_grexan(
        &mut self, node_type: &str, at: [f32; 3], now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        let quest = if node_type == CAGE { UNTAMED } else { FRIEND };
        let quests = self.npc_quests.as_ref().filter(|q| rescued(q, quest))
            .ok_or_else(|| io::Error::other("Grexan rescue did not advance the active quest"))?;
        let engine = self.encounter.as_mut()
            .ok_or_else(|| io::Error::other("Grexan rescue outside an encounter"))?;
        let instance = engine.state().active.as_ref()
            .filter(|a| a.encounter_id == CAMP && a.phase == EncounterPhase::Fighting)
            .ok_or_else(|| io::Error::other("Grexan rescue outside the camp"))?.instance_id;
        let owner = quests.state().character_id;
        let rescues = self.grexan.get_or_insert_with(|| Box::new(Rescues {
            owner, instance, wild: false, pet: None,
        }));
        if quest == UNTAMED {
            rescues.wild = true;
            out.replies.push(release(WILD_GUID, at)?);
        } else {
            let mut escort = QuestEscort::new(instance, at, now_ms);
            escort.guid = PET_GUID;
            escort.visible = true;
            out.replies.push(release(PET_GUID, at)?);
            let pet = engine.rescue_spider(owner, PET_GUID, at, &mut out.replies)
                .ok_or_else(|| io::Error::other("Grexan pet requires the camp's Trained Spider and bite"))?;
            rescues.pet = Some((escort, pet));
        }
        Ok(())
    }

    pub(super) fn retire_grexan(&mut self, out: &mut Outcome) {
        let Some(rescues) = self.grexan.as_mut() else { return };
        let quests = self.npc_quests.as_ref().filter(|q| {
            q.state().character_id == rescues.owner && self.encounter.as_ref()
                .and_then(|e| e.state().active.as_ref())
                .is_some_and(|a| a.encounter_id == CAMP && a.instance_id == rescues.instance
                    && a.phase == EncounterPhase::Fighting)
        });
        if rescues.wild && !quests.is_some_and(|q| rescued(q, UNTAMED)) {
            out.replies.push(crate::encounter::SharedFieldState::removal(WILD_GUID));
            rescues.wild = false;
        }
        if rescues.pet.as_ref().is_some_and(|(_, pet)| !pet.alive() || !quests.is_some_and(|q| rescued(q, FRIEND)))
            && let Some((mut escort, _)) = rescues.pet.take()
        {
            escort.hide(out);
            if let Some(engine) = &mut self.encounter {
                engine.dismiss_spider(rescues.owner);
            }
        }
        if !rescues.wild && rescues.pet.is_none() { self.grexan = None; }
    }

    pub(super) fn note_grexan_step(&mut self, character: &CharacterState) {
        if let Some(rescues) = &mut self.grexan
            && rescues.owner == character.guid && character.zone_id == ZONE
            && let Some((escort, _)) = &mut rescues.pet
        {
            escort.record(character.position);
        }
    }

    pub(super) fn tick_grexan(
        &mut self, character: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        let Some(rescues) = &mut self.grexan else { return Ok(()) };
        if character.zone_id != ZONE || character.guid != rescues.owner { return Ok(()); }
        let Some((escort, pet)) = &mut rescues.pet else { return Ok(()) };
        let Some(engine) = &mut self.encounter else { return Ok(()) };
        if engine.state().player_health > 0 {
            escort.record(character.position);
            escort.follow(now_ms, out);
        } else {
            escort.last_ms = now_ms;
        }
        let mut result = EncounterOutcome::default();
        engine.spider_step(pet, escort.position, now_ms, &mut result);
        if result.changed || !result.replies.is_empty() {
            self.apply_encounter(result, out)?;
        }
        Ok(())
    }
}
