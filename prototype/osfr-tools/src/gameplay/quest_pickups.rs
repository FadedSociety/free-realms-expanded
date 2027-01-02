//! T503: quest-only pickup nodes. A click (26/8) on a `quest_nodes.json` site credits one
//! counted `collect_node` objective of an active quest, hides the node for this player and
//! schedules its return after the pool's respawn time.
//!
//! The admission rule is reconstructed behaviour (R) from Lxzxrus Free Realms Server dac754e
//! (Ariel's 2026-10-16 playtest): a pickup is limited to a player on the matching Collect
//! step. Every refusal answers one chat line before anything is staged, so it changes nothing.
use super::*;
use crate::encounter::{ActiveEncounter, EncounterPhase, EnemyState};
pub(super) use crate::harvest_nodes::INJURED_BIXIE;
use crate::world_events::piece_052 as patrol;
use std::collections::VecDeque;

pub(super) mod grexan;
mod raven_chest;
mod trail_medic;

const KIMS_CATS: &str = "quest-cat-2";
const BASIN_ICE: &str = "quest-ice-hole-q3070038";
const BASIN_BEARS: &str = "quest-bear-2";
const BAYOU_INK: &str = "quest-pour-ink-q3070021";
const CRAY_EGGS: &str = "quest-cray-eggs-q3090030";
const MAC_ARTIFACT: &str = "quest-temple-precursor-artifact";
const TOMMY_RESEARCH: &str = "quest-temple-tommy-research";
const RISKY_RESEARCH: u32 = 3_090_030;
const ACADE: u64 = 9_500_000_546;
const CRAY_CAVES: u32 = 14_064;
const UPPER_ZONE: u32 = 1209;

// (R) Risky Research (fr_quest_Medic_Risky_Research_997e2c83) and Global.Text
// 74849 require Acade to collect, protected by a Medic, before the crevice.
// Use the upper crays' notice radius and the human farm_kneel slot
// (AnimationTypes.xml). The follow gap, reach, pose and timing are inferred.
const GUARD_RADIUS: f32 = 13.0;
const EGG_REACH: f32 = 3.0;
const KNEEL: i32 = 3_900_000;
const GATHER_MS: u64 = 1_500;

/// Session-only, never part of the shared fight or a source of damage/health.
/// A lost life pauses the trail; only a new visit starts again at the entrance.
#[derive(Clone)]
pub(super) struct QuestEscort {
    guid: u64,
    instance: i32,
    position: [f32; 3],
    trail: VecDeque<[f32; 3]>,
    remaining: f32,
    last_ms: u64,
    moving: bool,
    visible: bool,
    gathering_until: u64,
    finished: bool,
}

// Gameplay replies carry the inner 35/2; the gateway adds the tunnel.
pub(super) fn private_spawn(spawn: &crate::startup_world::NpcSpawn) -> io::Result<Vec<u8>> {
    crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(spawn))
}

pub(super) fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn heading(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let d = flat_distance(from, to);
    if d > 0. {
        [(to[0] - from[0]) / d, 0., (to[2] - from[2]) / d]
    } else {
        [0., 0., 1.]
    }
}

impl QuestEscort {
    fn new(instance: i32, position: [f32; 3], now_ms: u64) -> Self {
        Self {
            guid: ACADE,
            instance,
            position,
            trail: VecDeque::new(),
            remaining: 0.0,
            last_ms: now_ms,
            moving: false,
            visible: false,
            gathering_until: 0,
            finished: false,
        }
    }

    fn hide(&mut self, out: &mut Outcome) {
        if self.visible {
            out.replies.push(crate::encounter::SharedFieldState::removal(self.guid));
            self.visible = false;
            self.moving = false;
        }
    }

    fn record(&mut self, at: [f32; 3]) {
        // Keep bends and elevations from accepted movement. Never bridge a
        // relocation or shed the oldest corner to catch up with a runaway.
        let step = distance(self.trail.back().copied().unwrap_or(self.position), at);
        if (0.2..=5.0).contains(&step) && self.trail.len() < 1024 {
            self.trail.push_back(at);
            self.remaining += step;
        }
    }

    fn collect(&mut self, egg: [f32; 3], now_ms: u64, out: &mut Outcome) {
        self.locomotion(false, out);
        out.replies.push(patrol::movement_packet(self.guid, self.position, heading(self.position, egg)));
        out.replies.push(crate::encounter::animation(self.guid, KNEEL, false));
        self.gathering_until = now_ms.saturating_add(GATHER_MS);
    }

    fn locomotion(&mut self, moving: bool, out: &mut Outcome) {
        if self.moving != moving {
            self.moving = moving;
            let id = if moving { patrol::ANIM_ID_RUN } else { patrol::ANIM_ID_STAND };
            out.replies.push(crate::encounter::animation(self.guid, id, true));
        }
    }

    fn follow(&mut self, now_ms: u64, out: &mut Outcome) {
        let elapsed = now_ms.saturating_sub(self.last_ms.max(self.gathering_until));
        if elapsed < patrol::TICK_MS {
            return;
        }
        self.last_ms = now_ms;
        let budget = patrol::MAX_PATROL_SPEED * elapsed.min(patrol::MAX_STEP_MS) as f32 / 1000.;
        let mut left = budget.min(self.remaining - 1.0);
        self.locomotion(left > 0., out);
        while left > 0. {
            let Some(&to) = self.trail.front() else { break };
            let from = self.position;
            let length = distance(from, to);
            let travel = left.min(length);
            if travel >= length {
                self.position = to;
                self.trail.pop_front();
            } else {
                self.position = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * travel / length);
            }
            self.remaining -= travel;
            left -= travel;
            out.replies.push(patrol::movement_packet(self.guid, self.position, heading(from, to)));
        }
    }

    fn can_collect(
        &self,
        egg: [f32; 3],
        enemies: &[EnemyState],
        now_ms: u64,
    ) -> Result<(), &'static str> {
        if now_ms < self.gathering_until {
            return Err("Wait for Acade to finish collecting.");
        }
        if distance(self.position, egg) > EGG_REACH {
            return Err("Guide Acade closer to the egg and wait for him to catch up.");
        }
        if enemies.iter().any(|e| {
            e.health > 0 && !e.dormant
                && (distance(e.position, egg) <= GUARD_RADIUS
                    || distance(e.position, self.position) <= GUARD_RADIUS)
        }) {
            return Err("Clear the nearby crays so Acade can collect the egg safely.");
        }
        Ok(())
    }
}

const WAND_CHEST: &str = "quest-morgulg-wand-q3160015";
const TRAVELERS: &str = "quest-shadow-travelers-q3110011";
const CAPTIVE_SVEN: &str = "quest-sven-q3160033";
const HE_TOLD_YOU_SO: u32 = 3_960_108;
// Landon's list is personal. Milford's ordinary samples in the same swamp
// still regrow and share credit, even with both errands in the journal.
const LANDON_HERBS: [&str; 3] = [
    "quest-strangleroot-q3960108",
    "quest-bogwart-q3960108",
    "quest-blossom-q3960108",
];
pub(super) const FIRST_AID: i32 = 4901;
pub(super) const FIREBALL: i32 = 62009;
pub(super) const YAREN_ICE: &str = "quest-yaren-ice-q3160012";
const YAREN_RESCUED: &str = "quest-yaren-rescued-q3160012";

// A shared map does not establish the required mission or active job.
fn mission_site(node_type: &str) -> Option<(u32, Option<i32>)> {
    match node_type {
        "quest-chicory-q3958194" | "quest-spotted-mushrooms-q3958194" => Some((13032, None)),
        "quest-eggs-q3957859" => Some((14001, None)),
        "quest-mineral-water-q3957980" => Some((14013, None)),
        "quest-vicki-arrows-q3010013" => Some((13041, Some(35))),
        "quest-vicki-bow-q3010014" => Some((13075, Some(35))),
        "quest-patterwings-medicine-q3110023" => Some((14016, Some(2))),
        "quest-dewpetal-leaves-q3090020" => Some((13007, Some(11))),
        "quest-stolen-paddles-q3090025" => Some((14079, Some(11))),
        "quest-spirit-container-q3150024" => Some((14072, Some(32))),
        YAREN_ICE | YAREN_RESCUED => Some((14013, Some(12))),
        WAND_CHEST => Some((14037, Some(12))),
        "quest-shadow-clue-q3110011" | TRAVELERS => Some((14044, Some(2))),
        CAPTIVE_SVEN => Some((14003, Some(12))),
        "quest-ruthenium-q3010032" => Some((14003, Some(35))),
        _ => None,
    }
}

fn fishing_node(node_type: &str) -> bool {
    matches!(node_type, KIMS_CATS | BASIN_ICE | BASIN_BEARS | BAYOU_INK)
}

pub(super) fn tracked_site(node_type: &str) -> bool {
    matches!(node_type, "quest-caravan-cargo-q3000066" | "quest-scouting-note-q3000073"
        | "quest-obstacle-course-q3000078" | "quest-mysterious-artifact-q3000085"
        | "quest-cray-pearl-q3000091" | crate::harvest_nodes::CLEANSE_PEARL
        | "archer-oath-stump" | "quest-sap-samples-q3010008" | "quest-barrels-of-sasparilla")
}

pub(super) fn personal_node(node_type: &str) -> bool {
    fishing_node(node_type) || tracked_site(node_type) || exploration::CLOUD_COINS.contains(&node_type)
        || matches!(node_type, "quest-jarvie-mushrooms-q3160014" | "quest-animal-cage-q3010021" | "quest-flower-2" | "quest-golden-bear")
        || LANDON_HERBS.contains(&node_type)
        || instance_node(node_type)
}

fn instance_node(node_type: &str) -> bool {
    matches!(node_type, CRAY_EGGS | "quest-vale-strange-artifact" | "quest-joey-q3958560"
        | "quest-oasis-water" | "quest-oasis-scrap-wood"
        | MAC_ARTIFACT | TOMMY_RESEARCH | "quest-temple-boril-greybeard"
        | "quest-dirt-pile-q3958561" | "quest-ice-lotus-q3090031" | "quest-clovers-gear-q3090012"
        | "quest-kluggenkrush-stash" | "quest-tanglewood-axes"
        | "quest-druid-stone-q3958570" | "quest-rare-flower-q3958571" | "quest-fastvi-weapons-q3150020")
        || mission_site(node_type).is_some()
        || grexan::is_grexan(node_type)
        || trail_medic::personal(node_type)
}

pub(super) enum NodeAction<'a> {
    Interact(&'a [u8]),
    Cast(&'a crate::opening_abilities::JobAbility),
}

impl Gameplay {
    /// Shared combat must not relay a viewer's escort or quest-node diffs.
    pub fn personal_quest_actor(guid: u64) -> bool {
        // harvest_nodes: "NOD", quest/companion tag, spawn id.
        guid == ACADE || guid == super::harley::HARLEY || super::mitch::private_actor(guid)
            || grexan::private_actor(guid) || matches!(guid >> 32, 0x4e4f_4403 | 0x4e4f_4404)
    }

    fn escort_run(&self) -> Option<&ActiveEncounter> {
        let active = self.encounter.as_ref()?.state().active.as_ref()?;
        (active.encounter_id == CRAY_CAVES
            && active.phase == EncounterPhase::Fighting
            && !self.in_rehearsal()
            && self.profiles.as_ref()?.active() == 11
            && self.npc_quests.as_ref()?.progress(RISKY_RESEARCH)?.status
                == crate::quest_engine::QuestStatus::Active)
            .then_some(active)
    }

    fn dismiss_escort(&mut self, out: &mut Outcome) {
        if let Some(mut escort) = self.quest_escort.take() {
            escort.hide(out);
        }
    }

    pub(super) fn retire_quest_escort(&mut self, out: &mut Outcome) {
        self.retire_grexan(out);
        let Some(escort) = &self.quest_escort else { return };
        if !self.escort_run().is_some_and(|run| run.instance_id == escort.instance) {
            self.dismiss_escort(out);
        } else if self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
            && let Some(escort) = &mut self.quest_escort
        {
            escort.hide(out);
        }
    }

    pub(super) fn note_escort_step(&mut self, character: &CharacterState) {
        self.note_grexan_step(character);
        if let Some(escort) = &mut self.quest_escort
            && escort.visible && !escort.finished && character.zone_id == UPPER_ZONE
            && self.npc_quests.as_ref().is_some_and(|q| q.state().character_id == character.guid)
        {
            escort.record(character.position);
        }
    }

    pub(super) fn tick_quest_escort(
        &mut self,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        self.tick_grexan(character, now_ms, out)?;
        self.tick_acade(character, now_ms, out)
    }

    fn tick_acade(&mut self, character: &CharacterState, now_ms: u64, out: &mut Outcome) -> io::Result<()> {
        if character.zone_id != UPPER_ZONE {
            self.dismiss_escort(out);
            return Ok(());
        }
        let Some(run) = self.escort_run() else {
            self.dismiss_escort(out);
            return Ok(());
        };
        let Some(engine) = &self.encounter else { return Ok(()) };
        let Some(fight) = engine.fight_run() else { return Ok(()) };
        let Some(quests) = &self.npc_quests else { return Ok(()) };
        let place = &fight.definition().place;
        if quests.state().character_id != character.guid
            || place.rooms.iter().any(|r| {
                matches!(r.id.as_str(), "fall" | "shaft" | "lower") && r.contains(character.position)
            })
            || self.quest_escort.as_ref().is_some_and(|e| e.finished && now_ms >= e.gathering_until)
        {
            self.dismiss_escort(out);
            return Ok(());
        }
        if engine.state().player_health == 0 {
            return Ok(());
        }
        if self.quest_escort.as_ref().is_none_or(|e| !e.visible) {
            if !quests.wants_node(CRAY_EGGS) {
                return Ok(());
            }
            // Use the actual beach actor's body and name, but no second
            // interaction target. Only the owner's replies carry this spawn.
            let Some((_, actor)) = self.npc_table().and_then(|view| {
                view.drawn_spawns().find(|(_, actor)| actor.actor_id == ACADE)
            }) else { return Ok(()) };
            let mut spawn = actor.clone();
            let instance = run.instance_id;
            let escort = self.quest_escort.get_or_insert_with(|| {
                Box::new(QuestEscort::new(instance, place.arrive, now_ms))
            });
            spawn.position[..3].copy_from_slice(&escort.position);
            spawn.rotation[..3].copy_from_slice(&place.heading);
            spawn.is_interactable = 0;
            spawn.interact_range = 0;
            spawn.animation_id = patrol::ANIM_ID_STAND;
            spawn.speed = patrol::MAX_PATROL_SPEED;
            (spawn.walk_animation_id, spawn.run_animation_id, spawn.stand_animation_id) =
                patrol::locomotion_animation_ids();
            out.replies.push(private_spawn(&spawn)?);
            escort.visible = true;
            escort.last_ms = now_ms;
        }
        self.note_escort_step(character);
        if let Some(escort) = &mut self.quest_escort {
            escort.follow(now_ms, out);
        }
        Ok(())
    }

    fn escort_collection(
        &self,
        character: &CharacterState,
        target: u64,
        now_ms: u64,
    ) -> Result<[f32; 3], &'static str> {
        let missing = "Enter the Cray Caves as a Medic and guide Acade to the eggs.";
        let run = self.escort_run().ok_or(missing)?;
        let escort = self.quest_escort.as_ref().filter(|e| {
            e.instance == run.instance_id && e.visible && !e.finished
                && character.zone_id == UPPER_ZONE
                && self.npc_quests.as_ref().is_some_and(|q| q.state().character_id == character.guid)
        }).ok_or(missing)?;
        let egg = self.npc_table().and_then(|v| v.actor_position(target)).ok_or(missing)?;
        escort.can_collect(egg, &run.enemies, now_ms)?;
        Ok(egg)
    }

    /// Campaign-only gather props and disappearing resources follow the opening step.
    /// Shared tutorial plants use the wild actor's visibility and cooldown instead.
    pub(super) fn actor_hidden(&self, guid: u64) -> bool {
        if self.npc_table().is_some_and(|view| view.quest_hidden(guid)) {
            return true;
        }
        if self.disappearing_actors.contains(&guid) {
            return !self.opening.as_ref().is_some_and(|o| o.wants_actor(guid));
        }
        self.opening_twins.contains(&guid) && self.npc_table().is_some_and(|v| v.plant_spent(guid))
    }

    /// Retire the spent opening resource and draw the next one with its cursor,
    /// without waiting for a new scene. The same predicate gates login and use.
    pub(super) fn refresh_opening_pickups(
        &self,
        before: &Self,
        zone: u32,
        out: &mut Outcome,
    ) -> io::Result<()> {
        if !out.changed || self.disappearing_actors.is_empty() || self.encounter()?.active() {
            return Ok(());
        }
        for &guid in &self.disappearing_actors {
            let hidden = self.actor_hidden(guid);
            if hidden == before.actor_hidden(guid) {
                continue;
            }
            let Some(actor) = self.opening()?.actors().iter()
                .find(|actor| actor.guid == guid && actor.zone_id == zone)
            else {
                continue;
            };
            if hidden {
                out.replies.push(crate::encounter::SharedFieldState::removal(guid));
            } else {
                let world = self.world.as_ref().ok_or_else(|| unloaded("world"))?;
                out.replies.extend(world.initialization(std::slice::from_ref(actor), zone));
            }
        }
        Ok(())
    }

    /// Reconcile once per journal or calendar change, never once per spawn per quest.
    /// A gate change neither advances a respawn clock nor closes an active gathering run.
    /// The caller refreshes the solo view when it has an outcome; shared views diff the
    /// same actor table by its revision.
    pub(super) fn sync_node_gates(&mut self, calendar_changed: bool) -> bool {
        let (Some(nodes), Some(view)) = (&mut self.gathering_nodes, &mut self.npc_visibility) else {
            return false;
        };
        let mut needed: BTreeSet<_> = self
            .npc_quests
            .iter()
            .flat_map(|engine| engine.open_pickup_types())
            // Rio's timed round owns these spawns until the player leaves Cloud World.
            .filter(|kind| !exploration::CLOUD_COINS.contains(kind))
            .map(str::to_owned)
            .collect();
        // Draw Sven for Find and Defeat as well as Talk. Admission still uses
        // wants_node, so he cannot hand over the parts before Hailstorm falls.
        if self.npc_quests.as_ref().is_some_and(|q| q.progress(3_160_033).is_some_and(|p| {
            p.status == crate::quest_engine::QuestStatus::Active && p.counts.get(2) == Some(&0)
        })) {
            needed.insert(CAPTIVE_SVEN.to_owned());
        }
        // (R) One dais, two independent inspections. Mac goes first; the same
        // set controls drawing and click admission until he advances or is dropped.
        if needed.contains(MAC_ARTIFACT) {
            needed.remove(TOMMY_RESEARCH);
        }
        let released = self.npc_quests.as_ref().map_or(&[][..], |q| q.state().rescues.as_slice());
        let pearls_changed = nodes.sync_pearls(view, released);
        if !nodes.set_pickup_objectives(needed) && !calendar_changed {
            return pearls_changed;
        }
        let visited = self.encounter.as_ref().and_then(|e| e.state().active.as_ref()).map(|r| &r.material_nodes);
        let changes = nodes.sync_with_spent(0, true, visited, released);
        let changed = pearls_changed || !changes.is_empty();
        apply_node_changes(view, changes);
        changed
    }

    /// The client may address the lesson key to self rather than a non-hostile
    /// prop. Resolve that key only against the player's current ice objective.
    pub(super) fn cast_on_yaren(
        &mut self,
        spell: &crate::opening_abilities::JobAbility,
        slot: i32,
        character: &CharacterState,
        target: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(nodes) = &self.gathering_nodes else { return Ok(None) };
        let lesson = slot == crate::opening_abilities::TRAINING_SLOT
            && self.active_lesson() == Some(3_160_012)
            && self.npc_quests.as_ref().is_some_and(|q| q.wants_node(YAREN_ICE));
        let ice = if nodes.pickup_kind(target) == Some(YAREN_ICE) {
            target
        } else if lesson {
            let Some(ice) = nodes.actors().find(|a| nodes.pickup_kind(a.guid) == Some(YAREN_ICE))
                .filter(|_| target == 0 || target == character.guid) else {
                return Ok(Some(Outcome { replies: vec![crate::abilities::build_failure(288)], ..Default::default() }));
            };
            ice.guid
        } else {
            return Ok(None);
        };
        self.pick_up_quest_node(NodeAction::Cast(spell), character, ice, now_ms)
    }

    // First Aid heals the caster even without a patient. Only route the cast
    // through the personal site when there is an open, in-reach treatment.
    pub(super) fn cast_on_bixie(
        &mut self,
        spell: &crate::opening_abilities::JobAbility,
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if self.active_lesson() != Some(3_090_002) {
            return Ok(None);
        }
        let Some(patient) = self.gathering_nodes.as_ref().and_then(|nodes| {
            nodes.nearby_pickup(INJURED_BIXIE, character.zone_id, character.position)
        }) else { return Ok(None) };
        self.pick_up_quest_node(NodeAction::Cast(spell), character, patient, now_ms)
    }

    /// Admit clicks and targeted spells through the same visibility, range,
    /// mission and active-objective checks before spending a personal site.
    pub(super) fn pick_up_quest_node(
        &mut self,
        action: NodeAction<'_>,
        character: &CharacterState,
        target: u64,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if let NodeAction::Interact(inner) = action && crate::encounter::is_pickup_guid(target) {
            if let Some(out) = self.open_raven_chest(inner, character, target, now_ms)? {
                return Ok(Some(out));
            }
            return self.pick_up_quest_drop(inner, character, target);
        }
        let Some(node_type) = self
            .gathering_nodes
            .as_ref()
            .and_then(|nodes| nodes.pickup_kind(target))
        else {
            return Ok(None);
        };
        if let NodeAction::Interact(inner) = action {
            npc_interaction::decode_npc_interact_26_8(inner)
                .map_err(|_| invalid("invalid node interaction request"))?;
        }
        let mut out = Outcome::default();
        let needs = self
            .npc_quests
            .as_ref()
            .is_some_and(|quests| quests.wants_node(node_type));
        let busy = if fishing_node(node_type) {
            // Fishing is the visit itself. Interact between casts, never
            // from a different player's journal or while the scene is loading.
            !self.in_loaded_hole(character)
                || !self.fishing.can_visit_npc(character.guid, character.zone_id)
                || self.busy_except(occupation::Occupation::Fishing)
                || self.npc_quests.as_ref().is_none_or(|q| q.state().character_id != character.guid)
                || self.npc_visibility.as_ref().is_none_or(|view| !view.visible().contains(&target))
        } else if character.zone_id == 0 {
            self.activity_busy()
        } else {
            // Rehearsals can be Fighting, but suppress quest events. Refuse before
            // spending the player's node, just as during loading, knockout or results.
            !self.encounter.as_ref().is_some_and(|engine| {
                !engine.in_rehearsal()
                    && engine.state().player_health > 0
                    && engine.run_phase() == Some(crate::encounter::EncounterPhase::Fighting)
                    && engine.supports_location(character)
            }) || self.busy_except(occupation::Occupation::Encounter)
        };
        let denied = self.gathering_nodes.as_ref().and_then(|nodes| {
            nodes
                .admit_pickup(target, character.zone_id, character.position, busy, needs, self.npc_visibility.as_ref())
                .err()
        });
        if let Some(denied) = denied {
            out.replies.push(chat::system(&denied.message()));
            return Ok(Some(out));
        }
        if let Some((fight, job)) = mission_site(node_type)
            && (self.encounter.as_ref().and_then(|e| e.fight_run()).is_none_or(|r| r.definition().id != fight)
                || job.is_some_and(|id| self.profiles.as_ref().is_none_or(|p| p.active() != id)))
        {
            out.replies.push(chat::system("This pickup requires the right mission and job."));
            return Ok(Some(out));
        }
        if node_type == WAND_CHEST && !self.encounter.as_ref().and_then(|e| e.fight_run()).is_some_and(|run| {
            let fight = run.definition();
            fight.roster.iter().enumerate().any(|(i, slot)| {
                slot.key == "great_white_snake"
                    && run.life(fight.guid(Some(i))) == Some(crate::encounter::director::Life::Dead)
            })
        }) {
            out.replies.push(chat::system("Defeat the Great White Snake first."));
            return Ok(Some(out));
        }
        if matches!(node_type, MAC_ARTIFACT | TOMMY_RESEARCH | "quest-temple-boril-greybeard")
            && !self.encounter.as_ref().and_then(|e| e.fight_run())
                .is_some_and(|run| run.definition().id == 13076 && run.exit_is_open())
        {
            out.replies.push(chat::system("Defeat Venoxa first."));
            return Ok(Some(out));
        }
        if node_type == INJURED_BIXIE && matches!(action, NodeAction::Interact(_)) {
            out.replies.push(chat::notice(387198, 1));
            return Ok(Some(out));
        }
        if node_type == YAREN_ICE && matches!(action, NodeAction::Interact(_)) {
            out.replies.push(chat::notice(74864, 1));
            return Ok(Some(out));
        }
        let egg = if node_type == CRAY_EGGS {
            match self.escort_collection(character, target, now_ms) {
                Ok(position) => Some(position),
                Err(why) => {
                    out.replies.push(chat::system(why));
                    return Ok(Some(out));
                }
            }
        } else {
            None
        };
        // Play the personal interaction where the target stood, before the
        // journal update removes it. Other players may be on a different step.
        let effect = match node_type {
            BAYOU_INK => Some(15497),
            BASIN_ICE => Some(5244),
            _ => None,
        };
        if let Some(effect) = effect
            && let Some(pos) = self.npc_table().and_then(|v| v.actor_position(target))
        {
            out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(
                target, effect, pos,
            ));
        }
        let mut staged = self.clone();
        if instance_node(node_type) && (self.in_rehearsal()
            || !staged.encounter.as_mut().is_some_and(|e| e.take_material_node(target)))
        {
            out.replies.push(chat::system("This site is unavailable in the current battle."));
            return Ok(Some(out));
        }
        if let NodeAction::Cast(spell) = action {
            // A refused cast must leave the site available. The lesson cannot
            // splash an enemy or turn a treatment into a kill.
            let profile = staged.profiles()?.active();
            let cast = staged.encounter_mut()?.job_ability_on(
                spell, None, character.position, profile, now_ms, None,
            )?;
            if !cast.facts.iter().any(|fact| matches!(fact,
                crate::encounter::FightFact::Used { ability, .. } if *ability == spell.definition_id))
            {
                out.replies.extend(cast.replies);
                return Ok(Some(out));
            }
            staged.apply_encounter(cast, &mut out)?;
        }
        if !trail_medic::pickup(&mut staged, node_type, target, &mut out) {
            return Ok(Some(out));
        }
        if let (Some(egg), Some(escort)) = (egg, &mut staged.quest_escort) {
            escort.collect(egg, now_ms, &mut out);
        }
        match node_type {
            "quest-joey-q3958560" => out.replies.push(chat::string_say(target, 18073)),
            "quest-chicory-q3958194" => out.replies.push(chat::string_say(target, 5484)),
            _ => {}
        }
        let once_per_quest = match node_type {
            TRAVELERS => Some(3_110_011),
            INJURED_BIXIE => Some(3_090_002),
            herb if LANDON_HERBS.contains(&herb) => Some(HE_TOLD_YOU_SO),
            _ => None,
        };
        if (fishing_node(node_type) || tracked_site(node_type) || once_per_quest.is_some())
            && !staged.npc_quests.as_mut().is_some_and(|q| {
                (once_per_quest != Some(HE_TOLD_YOU_SO) || q.state().character_id == character.guid)
                    && q.claim_pickup(node_type, target)
            })
        {
            return Ok(Some(out));
        }
        if node_type == YAREN_RESCUED {
            out.replies.push(chat::string_say(target, 130652));
        }
        if node_type == CAPTIVE_SVEN {
            out.replies.push(chat::string_say(target, 116354));
        }
        let hide = staged
            .gathering_nodes
            .as_mut()
            .and_then(|nodes| nodes.consume(target, now_ms));
        if let (Some(hide), Some(visibility)) = (hide, staged.npc_visibility.as_mut()) {
            apply_node_changes(visibility, vec![hide]);
        }
        staged.npc_quest_event(
            crate::quest_engine::QuestEvent::CollectNode {
                node_type: node_type.to_owned(),
            },
            &mut out,
        )?;
        if grexan::is_grexan(node_type) {
            let position = self.npc_table().and_then(|v| v.actor_position(target))
                .ok_or_else(|| invalid("missing Grexan pickup position"))?;
            staged.pick_up_grexan(node_type, position, now_ms, &mut out)?;
        }
        if egg.is_some() && let Some(escort) = &mut staged.quest_escort
            && staged.npc_quests.as_ref().is_some_and(|q| !q.wants_node(CRAY_EGGS))
        {
            escort.finished = true;
            out.replies.push(chat::notice(75974, 1));
        }
        // Completing the step may already have refreshed the whole pool.
        if let Some(view) = staged.npc_visibility.as_mut()
            && view.visible().contains(&target)
        {
            out.replies.extend(view.refresh()?);
        }
        trail_medic::finish(node_type, target, &mut out);
        out.changed = true;
        *self = staged;
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harvest_nodes::{GatheringNodes, NodeChange};

    #[test]
    fn escort_replays_the_bend_and_slope_without_leaping_a_gap_or_banking_idle_time() {
        let mut acade = QuestEscort::new(7, [0.; 3], 0);
        let mut out = Outcome::default();
        let egg = [4., 0., 4.];
        acade.record(egg); // discontinuous move, no route to the egg
        acade.follow(30_000, &mut out);
        assert!(out.replies.is_empty());
        assert!(acade.can_collect(egg, &[], 30_000).is_err());

        acade.record([4., 2., 0.]);
        acade.record(egg);
        acade.follow(60_000, &mut out);
        assert!(acade.position[0] > 0. && acade.position[0] < 4.);
        assert_eq!(acade.position[2], 0., "still on the first leg");
        assert!((acade.position[1] * 2. - acade.position[0]).abs() < 0.001);
        assert!(acade.can_collect(egg, &[], 60_000).is_err());
        for n in 1..=20 {
            acade.follow(60_000 + n * 100, &mut out);
        }
        assert_eq!(acade.position[0], 4.);
        assert!(acade.position[2] < egg[2], "leave space for the Medic");
        assert!(acade.can_collect(egg, &[], 62_000).is_ok());
        assert!(!out.changed, "following does not save");
        assert!(out.nearby.is_empty());
    }

    #[test]
    fn landons_herbs_are_personal_and_spent_sites_stay_spent_after_relogin() {
        use crate::quest_engine::QuestEvent;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let login = |state| {
            let mut game = Gameplay::load(&root, state).unwrap();
            game.bind_npc_quest_catalogue(&root, 73).unwrap();
            game
        };
        let mut game = login(None);
        let nodes = game.gathering_nodes.as_ref().unwrap();
        let sites = LANDON_HERBS.map(|kind| {
            nodes.actors().filter(|a| nodes.pickup_kind(a.guid) == Some(kind))
                .map(|a| (a.guid, CharacterState {
                    guid: 73, zone_id: 0, position: a.position, rotation: [0.; 3],
                })).collect::<Vec<_>>()
        });
        let click = |game: &mut Gameplay, guid: u64, at: &CharacterState, ms| {
            let mut packet = vec![26, 0, 8, 0];
            packet.extend(guid.to_le_bytes());
            packet.push(0);
            game.handle_in_world(&packet, at, ms).unwrap()
        };
        fn counts(game: &Gameplay) -> &[u32] {
            &game.npc_quests.as_ref().unwrap().progress(HE_TOLD_YOU_SO).unwrap().counts
        }
        let book = game.npc_quests.as_mut().unwrap();
        assert!(book.dev_mark_offered(HE_TOLD_YOU_SO));
        assert_eq!(book.accept(HE_TOLD_YOU_SO).denial, None);
        let (first, here) = &sites[2][0];
        assert!(game.npc_model(*first).is_none());
        click(&mut game, *first, here, 1);
        assert_eq!(counts(&game), [0, 0, 0, 0, 0]);
        game.npc_quest_event(
            QuestEvent::TalkToNpc { npc_id: 9_500_000_037 }, &mut Outcome::default(),
        ).unwrap();

        // The graveyard is far from the other two pools. A party member's
        // collection and a remote 26/8 must not substitute for visiting it.
        game.receive_group_credit(QuestEvent::CollectNode {
            node_type: LANDON_HERBS[2].into(),
        }, None).unwrap();
        click(&mut game, *first, &sites[0][0].1, 2);
        click(&mut game, *first, &CharacterState { zone_id: 33, ..*here }, 3);
        click(&mut game, *first, &CharacterState { guid: 74, ..*here }, 4);
        assert_eq!(counts(&game), [1, 0, 0, 0, 0]);
        game.update_npc_visibility(here).unwrap();
        let picked = click(&mut game, *first, here, 5);
        assert!(picked.replies.iter().any(|p|
            p.starts_with(&[35, 0, 3, 0]) && p[6..14] == first.to_le_bytes()
        ));
        assert!(!game.take_group_credits().iter().any(|event|
            matches!(event, QuestEvent::CollectNode { .. })
        ));
        assert_eq!(counts(&game), [1, 0, 0, 1, 0]);

        let save = serde_json::to_vec(&game.state()).unwrap();
        game = login(Some(serde_json::from_slice(&save).unwrap()));
        assert!(game.npc_model(*first).is_none());
        click(&mut game, *first, here, 90_000);
        assert_eq!(counts(&game), [1, 0, 0, 1, 0]);
        let mut ms = 90_000;
        for pool in &sites {
            for (guid, at) in pool {
                if guid == first {
                    continue;
                }
                assert!(game.npc_model(*guid).is_some());
                ms += 1;
                click(&mut game, *guid, at, ms);
                assert!(game.npc_model(*guid).is_none());
            }
        }
        assert_eq!(counts(&game), [1, 3, 3, 3, 0]);
        assert!(game.npc_quests.as_ref().unwrap().current_objectives(HE_TOLD_YOU_SO)
            .iter().any(|goal| goal.id == 5));
    }

    #[test]
    fn sampled_nest_stays_hidden_for_this_visit_only() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut nodes = GatheringNodes::load(&dir).unwrap().unwrap();
        nodes.set_pickup_objectives(BTreeSet::from([CRAY_EGGS.to_owned()]));
        let nest = nodes.sync_with_spent(0, true, None, &[])
            .into_iter()
            .find_map(|change| match change {
                NodeChange::Show(n) if nodes.pickup_kind(n.guid) == Some(CRAY_EGGS) => Some(n),
                _ => None,
            }).unwrap();
        let visited = BTreeSet::from([nest.guid]);
        nodes.consume(nest.guid, 1).unwrap();
        let shows_nest = |change: &NodeChange| matches!(change, NodeChange::Show(n) if n.guid == nest.guid);
        assert!(!nodes.sync_with_spent(86_400_000, true, Some(&visited), &[]).iter().any(shows_nest));
        assert!(nodes.admit_pickup(nest.guid, nest.zone_id, nest.position, false, true, None).is_err());
        assert!(nodes.sync_with_spent(86_400_001, true, None, &[]).iter().any(shows_nest));
        assert!(nodes.admit_pickup(nest.guid, nest.zone_id, nest.position, false, true, None).is_ok());
    }

    #[test]
    fn escort_must_be_safe_and_nearby_and_finishes_kneeling_before_moving() {
        let mut acade = QuestEscort::new(7, [0.; 3], 0);
        let egg = [1., 0., 0.];
        let mut guard = EnemyState { guid: 19, position: egg, health: 20, dormant: false };
        assert!(acade.can_collect(egg, std::slice::from_ref(&guard), 0).is_err());
        guard.dormant = true;
        assert!(acade.can_collect(egg, std::slice::from_ref(&guard), 0).is_ok());
        guard.dormant = false;
        guard.health = 0;
        assert!(acade.can_collect(egg, &[guard], 0).is_ok());

        let mut out = Outcome::default();
        acade.collect(egg, 0, &mut out);
        assert_eq!(out.replies.last(), Some(&crate::encounter::animation(ACADE, KNEEL, false)));
        acade.record([3., 0., 0.]);
        acade.follow(GATHER_MS / 2, &mut out);
        assert_eq!(acade.position, [0.; 3], "don't slide while kneeling");
        assert!(acade.can_collect(egg, &[], GATHER_MS / 2).is_err());
        assert!(acade.can_collect(egg, &[], 60_000).is_ok());
    }
}
