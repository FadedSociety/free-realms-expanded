//! Western Shores. The 3 + 4 + 3 arms and the head share a single field life.
//! Never infer a wave clear from `present`: a shared action temporarily masks
//! every actor outside its sender’s interest set, including siblings still alive.
use super::*;

pub(super) const QUEST: u32 = 3_000_097;
pub(super) const BODY: u64 = 100_000_003_839 | (1 << 48);
pub(super) const WATCHING: u64 = BODY + 11;
const ORIGIN: [f32; 3] = [-513.6173, -47.705, -1526.495];
const ORIGINALS: [u64; 6] = [100_000_003_839, 100_000_003_843, 100_000_003_844,
    100_000_003_856, 100_000_003_852, 100_000_003_862];

pub(crate) fn part(id: u64) -> bool {
    (BODY..WATCHING).contains(&id)
}

pub(super) fn filter(journal: Option<&crate::quest_engine::QuestEngine>, hidden: &mut BTreeSet<u64>) {
    let progress = journal.and_then(|q| q.progress(QUEST));
    let active = progress.is_some_and(|p| p.field_active(QUEST));
    if active || progress.is_some_and(|p| p.counts.first() == Some(&1)) {
        hidden.extend(ORIGINALS);
    }
    if !active {
        hidden.extend(BODY..=WATCHING);
        hidden.extend(field::CrayBubble::nekark_ids(BODY));
    }
}

// Rows are validated in filmed order. Reset all eleven together only after
// the head falls. A slow soloist must never race a tentacle respawn clock.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub(super) first: usize,
    pub(super) ready_at: u64,
    pub(super) watching: bool,
}

impl Run {
    fn rows(self) -> std::ops::Range<usize> { self.first..self.first + 11 }

    pub(super) fn phase(self, enemies: &[FieldEnemy]) -> std::ops::Range<u64> {
        match enemies[self.rows()].iter().position(|f| f.state.health > 0) {
            Some(0..=2) => BODY + 1..BODY + 4,
            Some(3..=6) => BODY + 4..BODY + 8,
            Some(7..=9) => BODY + 8..BODY + 11,
            Some(_) => BODY..BODY + 1,
            None => BODY..BODY,
        }
    }
}

impl shared::FieldSim {
    pub(super) fn nekark_phase(&mut self, active: &BTreeSet<u32>) -> std::ops::Range<u64> {
        let Some(run) = &mut self.nekark else { return BODY..BODY };
        let phase = run.phase(&self.enemies);
        run.watching = active.contains(&QUEST) && phase.start > BODY;
        phase
    }

    pub(super) fn defeated_part(&mut self, guid: u64, now: u64) {
        let Some(run) = self.nekark else { return };
        if guid == BODY {
            let reset = now.saturating_add(self.enemies[run.first + 10].respawn_ms);
            for f in &mut self.enemies[run.rows()] { f.respawn_at = Some(reset); }
        } else if !run.phase(&self.enemies).contains(&guid) {
            // (R) Let the new set surface before it can swing.
            let phase = run.phase(&self.enemies);
            let rise = if phase.start == BODY { 0 } else { 1_800 };
            self.nekark = Some(Run { ready_at: now.saturating_add(rise), ..run });
        }
    }

    pub(super) fn watcher(&self) -> Option<crate::world::NpcInterest> {
        self.nekark.filter(|run| run.watching).map(|_| crate::world::NpcInterest {
            guid: WATCHING, position: ORIGIN, engaged: false,
        })
    }
}

pub(super) fn watcher_packet() -> Vec<u8> {
    let [x, y, z] = ORIGIN;
    let (dx, dz) = 0.341213_f32.sin_cos();
    let actor = crate::startup_world::NpcSpawn {
        actor_id: WATCHING, name_string_id: 5_101_119, model_id: 4429,
        position: [x, y, z, 1.], rotation: [dx, 0., dz, 0.], animation_id: 1301,
        stand_animation_id: 1301, hide_nameplate: 1, is_interactable: 0, interact_range: 0,
        ..crate::world::content_spawn_template()
    };
    crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&actor))
        .expect("AddNpc builder produces a framed tunnel")
}

// The 1151 clip carries the splash. Queue a delayed, effect-free removal,
// not the generic combatant's knockout burst on top of that water.
pub(crate) fn collapse(guid: u64, packets: &mut Vec<Vec<u8>>) {
    packets.push(wire::animation(guid, 1151, false));
    let death = wire::templates::Death { animate: false, effect_id: 0, duration_ms: 0 };
    packets.push(wire::death_with(&death, guid, if guid == BODY { 3_000 } else { 2_000 }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_nekark_waits_for_each_set_then_resets_the_whole_reef() {
        let dir = crate::content::bundled_content();
        let mut e = EncounterEngine::load(&dir, None).unwrap();
        e.load_behaviours(&dir.join("behaviours.json")).unwrap();
        e.load_field_enemies(&dir.join("field_enemies.json")).unwrap();
        e.load_field_camps(&dir).unwrap();
        e.load_field_battles(&dir.join("field_battles.json")).unwrap();
        e.set_player_job(11, 20);
        e.on_zone_ready(11, 0).unwrap();
        let active = BTreeSet::from([QUEST]);
        let mut now = 0;
        for phase in [&[1, 3, 2][..], &[7, 6, 4, 5], &[10, 9, 8], &[0]] {
            e.set_active_quests(&active);
            let targets: BTreeSet<_> = e.field_teleport_targets().into_iter()
                .filter(|t| part(t.guid)).map(|t| t.guid - BODY).collect();
            assert_eq!(targets, phase.iter().copied().collect());
            for &n in phase {
                now += 100_000;
                let id = BODY + n;
                let at = e.field_sim.enemies.iter().find(|f| f.actor.guid == id).unwrap().state.position;
                let ko = e.strike(id, at, 8., 1_000_000, now).unwrap();
                assert_eq!(ko.kills.len(), 1);
                assert!(ko.replies.contains(&wire::animation(id, 1151, false)));
                if n == 0 {
                    let [paid] = ko.rewards.as_slice() else { panic!("expected one boss payout") };
                    assert_eq!((paid.coins, paid.job_xp), (0, 105));
                    assert!(paid.items.is_empty() && paid.bonus_items.is_empty());
                    let repeat = e.strike(id, at, 8., 1_000_000, now + 1_000).unwrap();
                    assert!(repeat.kills.is_empty() && repeat.rewards.is_empty());
                } else {
                    assert!(ko.rewards.is_empty(), "limb {n} is not another boss");
                }
                e.set_active_quests(&active);
                assert!(!e.field_teleport_targets().iter().any(|t| t.guid == id));
            }
        }
        let mut tick = |t| {
            e.tick_field(ORIGIN, t, 100, &mut EncounterOutcome::default(), &mut 0, None, &mut vec![]);
            e.set_active_quests(&active);
            e.field_teleport_targets().into_iter().filter(|t| part(t.guid)).count()
        };
        assert_eq!(tick(now + 89_999), 0);
        assert_eq!(tick(now + 90_000), 3);
    }
}
