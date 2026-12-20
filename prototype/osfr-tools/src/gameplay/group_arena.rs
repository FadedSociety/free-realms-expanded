//! T441: a group's shared battle run, as one member's gameplay sees it. The arena itself is the
//! World's (`encounter::SharedArena`); these only lend it to the engine for one action and carry
//! the member's own results through `apply_encounter` like every other encounter outcome.

use super::*;
use crate::encounter::{EncounterPhase, FieldParticipant, SharedArena};

impl Gameplay {
    pub fn open_arena(&self, guid: u64) -> Option<SharedArena> {
        self.encounter.as_ref()?.open_arena(guid)
    }

    pub fn enter_arena(&mut self, arena: &SharedArena, guid: u64) -> bool {
        self.encounter
            .as_mut()
            .is_some_and(|engine| engine.enter_arena(arena, guid))
    }

    pub fn leave_arena(&mut self, arena: &mut SharedArena) {
        if let Some(engine) = &mut self.encounter {
            engine.leave_arena(arena);
        }
    }

    pub(crate) fn arena_blocks_step(&self, character: &CharacterState, to: [f32; 3]) -> bool {
        let Some(run) = self.encounter.as_ref().and_then(|e| e.fight_run()) else {
            return false;
        };
        let fight = run.definition();
        character.zone_id == fight.place.zone && fight.place.rooms.iter().any(|room| {
            let Some(key) = &room.blocked_by else { return false };
            room.crosses(character.position, to) && !room.contains(character.position)
                && fight.roster.iter().enumerate().any(|(i, slot)| {
                    slot.key == *key && run.life(fight.guid(Some(i))) == Some(crate::encounter::director::Life::Alive)
                })
        })
    }

    pub(crate) fn arena_relocation(&self, character: &CharacterState) -> Option<dev_teleport::Relocation> {
        let run = self.encounter.as_ref()?.fight_run()?;
        let place = &run.definition().place;
        if character.zone_id != place.zone {
            return None;
        }
        if let Some(dst) = run.room_landing(character.position) {
            return Some(dev_teleport::Relocation { position: dst.at, rotation: dst.heading });
        }
        (character.position[1] < place.fall_below?).then_some(dev_teleport::Relocation {
            position: place.arrive,
            rotation: character.rotation,
        })
    }

    pub fn arena_participant(&self, character: &CharacterState) -> Option<FieldParticipant> {
        if self.arena_relocation(character).is_some() {
            return None;
        }
        self.encounter
            .as_ref()?
            .arena_participant(character.guid, character.position)
    }

    pub fn run_phase(&self) -> Option<EncounterPhase> {
        self.encounter.as_ref()?.run_phase()
    }

    pub fn tick_arena_enemies(
        &mut self,
        players: &[FieldParticipant],
        now_ms: u64,
        elapsed: u64,
    ) -> Vec<(u64, u32, Vec<Vec<u8>>)> {
        self.encounter.as_mut().map_or_else(Vec::new, |e| {
            let mut hits = e.tick_arena_enemies(players, now_ms, elapsed);
            // A fight file's waves, goals and door advance once for the whole run, here.
            let fight = e.tick_shared_run(players, now_ms);
            if let (false, Some(first)) = (fight.is_empty(), players.first()) {
                hits.push((first.guid, 0, fight));
            }
            hits
        })
    }

    /// The shared enemies hit this member: its own health, knockout and results screen.
    pub fn receive_arena_damage(&mut self, damage: u32, now_ms: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if let Some(engine) = &mut self.encounter {
            let mut result = engine.receive_arena_damage(damage, now_ms);
            engine.react_to_arena_hits(now_ms, &mut result)?;
            self.apply_encounter(result, &mut out)?;
        }
        Ok(out)
    }

    /// Another member won the shared run: this member's own results, prize and quest credit.
    pub fn finish_arena_win(&mut self, now_ms: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if let Some(engine) = &mut self.encounter {
            let result = engine.finish_shared_win(now_ms);
            self.apply_encounter(result, &mut out)?;
        }
        Ok(out)
    }
}
