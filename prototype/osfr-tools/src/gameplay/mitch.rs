//! Going to Set it Straight. The journal owns the four ordered discoveries;
//! the illusion, sentries and overheard speech belong to this session only.
//! Global.Text 406784, 412531–35, 412537–41. (R) Staging, line pairing,
//! detection, body, duration and recovery choice are not captured retail rules.
use super::*;
use crate::consumable_effects::{Emit, Kind, Spec};
use crate::quest_engine::{ObjectiveKind, QuestStatus};
use crate::world::OPEN_WORLD_ZONE;

pub(super) const QUEST: u32 = 3_958_628;
pub(super) const MITCH: u64 = 9_500_000_836;
const FIRST: u64 = 9_600_000_070;
const FOURTH: u64 = FIRST + 3;
const LAST: u64 = FOURTH + 2;
const GUARDS: [[f32; 3]; 2] = [[655., 75.75, 1702.], [636., 80.2, 1716.]];
const MODEL: i32 = 3922;
const ILLUSION: Spec = Spec {
    kind: Kind::Transform { model_id: MODEL, poof_effect_id: 21 },
    duration_ms: 900_000,
    icon_id: 3843,
    name_id: 406785,
};
const YES: i32 = 303;

pub(super) fn private_actor(guid: u64) -> bool {
    (FIRST..=LAST).contains(&guid)
}

pub(super) fn yes_row() -> [u32; 5] {
    npc_interaction::dialogue_choice_row(YES, 93472)
}

#[derive(Clone, Debug)]
pub(super) struct Disguise {
    owner: u64,
    // No buff on relog, after detection, or while another transform owns the slot.
    worn: Option<(i32, [f32; 3])>,
    // Keep just the fourth actor long enough for the last speech bubble.
    last_line_until: Option<u64>,
}

fn show(guid: u64, model: i32, name: i32, at: [f32; 3]) -> io::Result<Vec<u8>> {
    let mut spawn = crate::world::content_spawn_template();
    spawn.actor_id = guid;
    spawn.model_id = model;
    spawn.name_string_id = name;
    spawn.position = [at[0], at[1], at[2], 1.];
    spawn.rotation = [0., 0., if guid & 1 == 0 { 1. } else { -1. }, 0.];
    spawn.is_interactable = 0;
    spawn.interact_range = 0;
    crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&spawn))
}

fn emit(change: Emit, out: &mut Outcome) {
    out.changed |= !change.to_nearby.is_empty();
    out.replies.extend(change.to_self);
    out.nearby.extend(change.to_nearby);
}

fn squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum()
}

// (R) Test the closest point on the accepted segment, not just the two
// reports. A chord clipping the edge of a sentry's sphere also gives us away.
fn exposed(from: [f32; 3], to: [f32; 3]) -> bool {
    let length2 = squared(from, to);
    GUARDS.iter().any(|&guard| {
        let dot: f32 = (0..3).map(|i| (guard[i] - from[i]) * (to[i] - from[i])).sum();
        let t = if length2 > 0. { (dot / length2).clamp(0., 1.) } else { 0. };
        let nearest = std::array::from_fn(|i| from[i] + t * (to[i] - from[i]));
        squared(nearest, guard) <= 6. * 6.
    })
}

impl Gameplay {
    fn mitch_stage(&self) -> Option<usize> {
        let quests = self.npc_quests.as_ref()?;
        let progress = quests.progress(QUEST)?;
        if progress.status != QuestStatus::Active || !quests.is_enabled(QUEST) {
            return None;
        }
        progress.counts.get(..4)?.iter().position(|&count| count == 0)
    }

    fn mitch_speaker(&self, i: usize) -> io::Result<([f32; 3], f32)> {
        let goal = self.npc_quests.as_ref().and_then(|q| q.personal_objectives(QUEST))
            .and_then(|goals| goals.get(i))
            .ok_or_else(|| invalid("Mitch needs four Manguana positions"))?;
        match goal.kind {
            ObjectiveKind::VisitPosition { zone_id: OPEN_WORLD_ZONE, position, radius } => Ok((position, radius)),
            _ => Err(invalid("Manguana speaker must be a world visit")),
        }
    }

    pub(super) fn listening_for_mitch(&self, c: &CharacterState) -> bool {
        self.mitch.as_ref().is_some_and(|m| m.owner == c.guid && m.last_line_until.is_none())
            && c.zone_id == OPEN_WORLD_ZONE && self.mitch_stage().is_some()
    }

    pub(super) fn mitch_needs_disguise(&self) -> bool {
        self.mitch_stage().is_some() && self.mitch_expiry().is_none()
    }

    fn mitch_expiry(&self) -> Option<u64> {
        let (id, _) = self.mitch.as_ref()?.worn?;
        let (buff, model, until) = self.consumable_effects.transform_buff()?;
        (buff == id && model == MODEL).then_some(until)
    }

    fn drop_illusion(&mut self, out: &mut Outcome) {
        let owned = self.mitch_expiry().is_some();
        if let Some(m) = &mut self.mitch
            && let Some((id, _)) = m.worn.take()
            && owned
            && let Some(change) = self.consumable_effects.strip(m.owner, id)
        {
            emit(change, out);
        }
    }

    pub(super) fn end_mitch(&mut self, out: &mut Outcome) {
        if self.mitch.is_none() { return; }
        self.close_mitch_prompt();
        self.drop_illusion(out);
        if let Some(m) = self.mitch.take() {
            let visible = if m.last_line_until.is_some() { FOURTH..=FOURTH } else { FIRST..=LAST };
            out.replies.extend(visible.map(crate::encounter::SharedFieldState::removal));
        }
    }

    /// Reconcile visibility and the slot, never advance a goal or grant an illusion.
    pub(super) fn tick_mitch(
        &mut self, c: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        let stage = self.mitch_stage();
        if stage.is_none() && self.mitch.is_none() { return Ok(()); }
        if self.mitch.as_ref().is_some_and(|m| m.owner != c.guid) { return Ok(()); }
        if c.zone_id != OPEN_WORLD_ZONE || self.activity_busy() || self.in_rehearsal()
            || self.npc_quests.as_ref().is_none_or(|q| q.state().character_id != c.guid)
            || squared(c.position, GUARDS[0]) > 100. * 100.
        {
            self.end_mitch(out);
            return Ok(());
        }
        if stage.is_none() {
            let speaking = self.mitch.as_ref().and_then(|m| m.last_line_until)
                .is_some_and(|until| now_ms < until)
                && self.npc_quests.as_ref().is_some_and(|q| q.is_enabled(QUEST)
                    && q.progress(QUEST).is_some_and(|p| p.status == QuestStatus::Active));
            if !speaking { self.end_mitch(out); }
            return Ok(());
        }
        if self.mitch.as_ref().is_some_and(|m| m.last_line_until.is_some()) {
            self.end_mitch(out);
        }
        if self.mitch.is_none() {
            for i in 0..4 {
                let (position, _) = self.mitch_speaker(i)?;
                out.replies.push(show(FIRST + i as u64, MODEL, 412531 + i as i32, position)?);
            }
            for (i, at) in GUARDS.into_iter().enumerate() {
                out.replies.push(show(FOURTH + 1 + i as u64, 3993, 412537, at)?);
            }
            self.mitch = Some(Box::new(Disguise { owner: c.guid, worn: None, last_line_until: None }));
        } else if self.mitch_expiry().is_none_or(|until| now_ms >= until)
            || self.is_mounted() || self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
        {
            self.drop_illusion(out);
        }
        Ok(())
    }

    /// Only a committed accept or the recorded Yes row can reach here. No
    /// inventory item, job change or competing consumable is spent to recover.
    pub(super) fn disguise_at_mitch(
        &mut self, c: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        self.tick_mitch(c, now_ms, out)?;
        if !self.listening_for_mitch(c) || !self.mitch_needs_disguise()
            || !self.npc_interaction.as_ref().is_some_and(|n| n.in_reach(MITCH, c.zone_id, c.position))
        {
            return Ok(());
        }
        if self.consumable_effects.has_transform() || self.is_mounted()
            || self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0
                || e.has_status(c.guid, "quackers", now_ms))
        {
            out.replies.push(chat::system("Return to Mitch on foot and without another transformation."));
            return Ok(());
        }
        let Some(m) = &mut self.mitch else { return Ok(()) };
        let (id, change) = self.consumable_effects.apply(c.guid, c.position, ILLUSION, now_ms)
            .map_err(|_| invalid("invalid Manguana illusion"))?;
        m.worn = Some((id, c.position));
        emit(change, out);
        Ok(())
    }

    fn mitch_prompt(&self) -> bool {
        let Some((OPEN_WORLD_ZONE, actor, MITCH, _)) = &self.last_npc_dialogue else { return false };
        self.npc_interaction.as_ref().is_some_and(|n| n.dialogue_has_row(*actor, yes_row()))
    }

    pub(super) fn close_mitch_prompt(&mut self) {
        if self.mitch_prompt() && let Some(menu) = &mut self.npc_interaction {
            menu.close_dialogue();
        }
    }

    pub(super) fn answer_mitch(
        &mut self, selected: i32, c: &CharacterState, now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if !self.mitch_prompt() { return Ok(None); }
        let yes = matches!(selected, YES | 0) && self.listening_for_mitch(c)
            && self.last_npc_dialogue.as_ref().is_some_and(|d| self.content_npc_key(d.1) == Some(MITCH))
            && self.npc_interaction.as_ref().is_some_and(|n| !n.foreign_click()
                && n.in_reach_of_active(MITCH, c.zone_id, c.position));
        self.close_mitch_prompt();
        let mut out = Outcome::default();
        out.replies.push(npc_interaction::encode_dialogue_close_26_4());
        if yes { self.disguise_at_mitch(c, now_ms, &mut out)?; }
        Ok(Some(out))
    }

    /// Called only after server movement validation, never for a journal sync,
    /// party credit, scene load or click. Detection wins over a nearby speaker.
    pub(super) fn step_mitch(
        &mut self, c: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        self.tick_mitch(c, now_ms, out)?;
        let Some((_, from)) = self.mitch.as_mut().filter(|m| m.owner == c.guid)
            .and_then(|m| m.worn.as_mut()) else { return Ok(()) };
        let before = std::mem::replace(from, c.position);
        // (R) A single report longer than the hearing diameter can skip a
        // whole listener. Do not turn a discontinuity into a stealth route.
        if squared(before, c.position) > 8. * 8. || exposed(before, c.position) {
            self.drop_illusion(out);
            return Ok(());
        }
        let Some(index) = self.mitch_stage() else { return Ok(()) };
        let (position, radius) = self.mitch_speaker(index)?;
        if squared(position, c.position) > radius * radius { return Ok(()); }
        if self.encounter.as_ref().is_some_and(|e| e.has_status(c.guid, "quackers", now_ms)) {
            self.drop_illusion(out);
            return Ok(());
        }
        let Some(quests) = &mut self.npc_quests else { return Ok(()) };
        let result = quests.personal_visit(QUEST, 0, c.position)?;
        if !result.changed { return Ok(()); }
        let speaker = FIRST + index as u64;
        out.replies.push(chat::string_say(speaker, 412538 + index as i32));
        self.append_npc_quest_outcome_synced(result, out)?;
        self.sync_client_objectives(out);
        if speaker == FOURTH {
            self.drop_illusion(out);
            out.replies.extend((FIRST..=LAST).filter(|&id| id != FOURTH)
                .map(crate::encounter::SharedFieldState::removal));
            if let Some(m) = &mut self.mitch {
                m.last_line_until = Some(now_ms.saturating_add(5_000));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_swept_guard_boundary_includes_a_tangent_but_not_a_path_above_it() {
        for [x, y, z] in GUARDS {
            let from = [x - 3., y, z + 6.];
            let to = [x + 3., y, z + 6.];
            assert!(!exposed(from, from) && !exposed(to, to));
            assert!(exposed(from, to));
            assert!(!exposed([x - 3., y + 1., z + 6.], [x + 3., y + 1., z + 6.]));
        }
    }

    fn talk(game: &mut Gameplay, at: &CharacterState, now: u64) -> npc_interaction::DialoguePacket26_3 {
        let click = npc_interaction::NpcInteractRequest { target: MITCH, trailing_flag: false }.encode();
        let out = game.handle_in_world(&click, at, now).unwrap();
        let menu = out.replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
        let mut pick = vec![26, 0, 10, 0];
        pick.extend(MITCH.to_le_bytes());
        pick.extend_from_slice(&menu[17..21]);
        game.handle_in_world(&pick, at, now).unwrap().replies.iter()
            .find_map(|p| npc_interaction::decode_dialogue_26_3(p).ok()).unwrap()
    }

    #[test]
    fn disguise_is_timed_and_recovery_is_a_single_in_range_answer_not_a_replay() {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load_session(&content, None).unwrap();
        game.bind_npc_quest_catalogue(&content, 1).unwrap();
        let (_, position) = game.npc_interaction.as_ref().unwrap().location(MITCH).unwrap();
        let at = CharacterState { guid: 1, zone_id: 0, position, rotation: [0., 0., 1.] };
        game.update_npc_visibility(&at).unwrap();
        assert!(game.npc_quests.as_mut().unwrap().dev_mark_offered(QUEST));
        let mut accept = vec![49, 0, 2, 0, 0, 0];
        accept.extend(QUEST.to_le_bytes());
        accept.push(1);
        game.handle_in_world(&accept, &at, 100).unwrap();
        let (id, _, until) = game.consumable_effects().transform_buff().unwrap();
        let reminder = talk(&mut game, &at, 200);
        assert_eq!(reminder.initial_dwords[0], 411008);
        assert!(!reminder.choices.contains(&yes_row()));
        assert_eq!(game.mitch_expiry(), Some(until));

        let mut cancel = vec![35, 0, 33, 0];
        cancel.extend(id.to_le_bytes());
        game.handle_in_world(&cancel, &at, 300).unwrap();
        let mut yes = vec![26, 0, 6, 0];
        yes.extend(YES.to_le_bytes());
        game.handle_in_world(&accept, &at, 350).unwrap();
        game.handle_in_world(&yes, &at, 360).unwrap();
        assert!(!game.consumable_effects().has_transform());

        let prompt = talk(&mut game, &at, 400);
        assert_eq!(prompt.initial_dwords[0], 412535);
        assert!(prompt.choices.contains(&yes_row()));
        game.handle_in_world(&[26, 0, 4, 0], &at, 410).unwrap();
        game.handle_in_world(&yes, &at, 420).unwrap();
        assert!(!game.consumable_effects().has_transform());
        talk(&mut game, &at, 500);
        let far = CharacterState { position: GUARDS[1], ..at };
        game.handle_in_world(&yes, &far, 510).unwrap();
        game.handle_in_world(&yes, &at, 520).unwrap();
        assert!(!game.consumable_effects().has_transform());

        talk(&mut game, &at, 600);
        let answer = game.handle_in_world(&yes, &at, 610).unwrap();
        assert!(answer.replies.contains(&npc_interaction::encode_dialogue_close_26_4()));
        let (new, _, until) = game.consumable_effects().transform_buff().unwrap();
        assert_ne!(new, id);
        game.handle_in_world(&yes, &at, 620).unwrap();
        assert_eq!(game.mitch_expiry(), Some(until));
        let mut out = Outcome::default();
        game.step_mitch(&at, until, &mut out).unwrap();
        assert!(!game.consumable_effects().has_transform());
        assert!(out.nearby.contains(&crate::consumable_effects::encode_remove_temporary_appearance(1)));

        // Another source can put on even the same body. Neither the guard
        // nor quest abandonment owns that replacement's buff or appearance.
        talk(&mut game, &at, until + 1);
        game.handle_in_world(&yes, &at, until + 2).unwrap();
        game.apply_consumable_effect(1, position, ILLUSION, until + 3).unwrap();
        let other = game.consumable_effects().transform_buff();
        game.step_mitch(&far, until + 4, &mut out).unwrap();
        assert!(game.mitch_needs_disguise());
        let mut abandon = vec![26, 0, 23, 0];
        abandon.extend(QUEST.to_le_bytes());
        let result = game.handle_in_world(&abandon, &at, until + 5).unwrap();
        assert!(result.replies.contains(&crate::encounter::SharedFieldState::removal(FIRST)));
        assert_eq!(game.consumable_effects().transform_buff(), other);
    }
}
