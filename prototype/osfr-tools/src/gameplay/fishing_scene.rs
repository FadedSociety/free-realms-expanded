//! T514: a fishing round at a hole whose scene the client has (`client_scene_cached`) is fished
//! in that scene, in the housing pattern (`gameplay/housing.rs`). Go fish! keeps the world pose
//! and zones the player into the hole; the round's start packets wait until the hole has loaded;
//! every end of the round zones the player back to the kept pose, once. The round itself is
//! `crate::fishing_service`; this file only binds it to the session.
use super::*;
use crate::fishing_service::{Change, FISHERMAN_PROFILE};
use crate::world_events::piece_052 as patrol;

pub(super) const DEREK: u64 = 9_500_000_783;
pub(super) const SHALLOWS: u32 = 562;
const DEREK_ROUTE: &[(u64, [f32; 3])] = include!("../../data/content/shallows_walk.in");

// A time interval and a horizontal heading are required for every leg.
const _: () = {
    assert!(DEREK_ROUTE.len() >= 2 && DEREK_ROUTE[0].0 == 0);
    let mut i = 1;
    while i < DEREK_ROUTE.len() {
        let (start, from) = DEREK_ROUTE[i - 1];
        let (end, to) = DEREK_ROUTE[i];
        assert!(end > start && (from[0] != to[0] || from[2] != to[2]));
        i += 1;
    }
};

#[derive(Clone, Debug)]
pub(super) struct FishingHole {
    /// The world pose captured at Go fish!.
    return_to: CharacterState,
    /// The round's start packets (its 39/16 offer and what makes it ready), sent once the hole
    /// scene has loaded.
    pending: Vec<Vec<u8>>,
    greetings: crate::npc_ambient::Greetings,
    speech_ms: u64,
    /// The hole scene sent at Go fish!. `current_zone` reports it, so the membership registry
    /// gives the visit its own instance, as for a house lot.
    scene: crate::zone_transition::ZoneTransition,
}

impl FishingHole {
    fn matches(&self, character: &CharacterState) -> bool {
        self.return_to.guid == character.guid
            && u32::try_from(self.scene.id) == Ok(character.zone_id)
    }
}

impl Gameplay {
    // A zone ID alone cannot reveal fishing actors or award exploration credit.
    pub(super) fn outside_fishing_visit(&self, character: &CharacterState) -> bool {
        // All six client fishing maps are private, even without a guide table loaded.
        matches!(character.zone_id, 560..=565) && !self.in_loaded_hole(character)
    }

    pub(super) fn in_loaded_hole(&self, character: &CharacterState) -> bool {
        self.fishing_hole.as_ref().is_some_and(|hole| {
            hole.pending.is_empty() && hole.matches(character)
                && self.fishing.instance_id(character.guid).is_some()
        })
    }

    /// (R) Credit at the paid reel, not on a later animation, inventory diff or login.
    /// Three names belong to two different holes. XL sets instead name the exact item.
    #[inline(never)]
    pub(super) fn record_fishing_catch(
        &mut self,
        character: &CharacterState,
        fish: crate::fishing_service::CaughtFish,
        out: &mut Outcome,
    ) -> io::Result<()> {
        if !self.in_loaded_hole(character) {
            return Ok(());
        }
        let Some(world) = self.collections.clone() else { return Ok(()) };
        let catalogue = world.catalogue();
        let regional = catalogue.collection(fish.collection_id)
            .and_then(|set| set.entries.iter().find(|entry| entry.name_id == fish.name_id))
            .map(|entry| entry.id);
        let xl = fish.xl_item
            .and_then(|item| catalogue.entry_for_item(item))
            .filter(|&id| catalogue.entry(id).is_some_and(|(_, set)| matches!(set.id, 307 | 308)));
        for entry in [regional, xl].into_iter().flatten() {
            if self.progression_extras.collections().is_collected(entry) {
                continue;
            }
            // A refused trophy leaves this set retryable, without rolling back the
            // paid fish, a different set, or committing a partial Expert chain.
            let mut staged = Box::new(self.clone());
            let mut update = Outcome::default();
            match staged.record_collection_entry(&world, entry, character.guid, &mut update) {
                Ok(()) => {
                    staged.fishing.queue_catch_updates(character.guid, update.replies);
                    *self = *staged;
                    out.changed = true;
                }
                Err(error) if error.get_ref().is_some_and(|e| e.is::<crate::rewards::GrantFailure>()) => {
                    out.replies.push(chat::system(
                        "Your fish was kept, but its collection reward couldn't be added. Make room and catch it again.",
                    ));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Only the first matching Loaded consumes the offer, credits arrival and
    /// starts the visit clock. A duplicate load must not rewind a visible actor.
    pub(super) fn fishing_scene_loaded(
        &mut self, character: &CharacterState, now_ms: u64,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let Some(hole) = &mut self.fishing_hole else { return Ok(out) };
        if !hole.matches(character) || hole.pending.is_empty()
            || self.fishing.instance_id(character.guid).is_none()
        {
            return Ok(out);
        }
        out.replies = std::mem::take(&mut hole.pending);
        if character.zone_id == SHALLOWS
            && let Some(view) = &mut self.npc_visibility
        {
            view.start_private_walk(SHALLOWS, DEREK, DEREK_ROUTE, now_ms);
        }
        self.npc_location_event(character, &mut out)?;
        self.sync_tracked_target(character, &mut out);
        Ok(out)
    }

    pub(super) fn sample_fishing_walk(&mut self, character: &CharacterState, now_ms: u64) {
        if character.zone_id == SHALLOWS && self.in_loaded_hole(character)
            && let Some(view) = &mut self.npc_visibility
        {
            view.sample_private_walk(now_ms);
        }
    }

    fn tick_fishing_walk(
        &mut self, character: &CharacterState, now_ms: u64, out: &mut Outcome,
    ) -> io::Result<()> {
        if character.zone_id != SHALLOWS || !self.in_loaded_hole(character) {
            return Ok(());
        }
        if let Some(view) = &mut self.npc_visibility {
            view.sample_private_walk(now_ms);
            if view.walk_needs_view(character.position) {
                out.replies.extend(self.update_npc_visibility(character)?);
            }
        }
        if let Some(view) = &mut self.npc_visibility {
            view.stream_private_walk(&mut out.replies);
        }
        Ok(())
    }

    /// The NPC menu's admitted Go fish!. An in-place round answers now; a hole round zones the
    /// player into the hole and holds its start packets for the load.
    pub(super) fn start_fishing_trip(
        &mut self,
        change: Change,
        character: &CharacterState,
        out: &mut Outcome,
    ) {
        // Match ensure_tool: kits with a rod equip it on entry. Validate that
        // weapon family again at cast time, not just the entry inventory snapshot.
        if let Some(class) = self.profiles.as_ref().and_then(|profiles| {
            profiles
                .starter_items(FISHERMAN_PROFILE)
                .iter()
                .copied()
                .find(|&item| self.inventory.definition_slot(item) == Some(7))
                .and_then(|item| self.inventory.definition_class(item))
        }) {
            self.fishing.require_rod(character.guid, class);
        }
        out.changed = true;
        let Some(scene) = change.scene else {
            out.replies = change.replies;
            return;
        };
        self.close_hole_menu();
        out.scene_zoning = Some(scene.clone());
        self.fishing_hole = Some(FishingHole {
            return_to: character.clone(),
            pending: change.replies,
            greetings: Default::default(),
            speech_ms: 0,
            scene,
        });
    }

    /// Other minigame scenes release their held start packets after loading.
    pub(super) fn minigame_scene_loaded(&mut self, now_ms: u64) -> Option<Vec<Vec<u8>>> {
        self.derby_arena_loaded()
            .or_else(|| self.pirates_arena_loaded(now_ms))
            .or_else(|| self.garage_loaded())
    }

    /// Private scenes reported to the membership registry, including exploration visits.
    pub(super) fn minigame_scene(&self) -> Option<&crate::zone_transition::ZoneTransition> {
        let hole = self.fishing_hole.as_ref().map(|hole| &hole.scene);
        let pirates = self.pirates.as_ref().filter(|arena| arena.entered)
            .map(|arena| &arena.scene)
            .or_else(|| self.garage.as_ref().map(|garage| &garage.scene));
        hole.or_else(|| self.derby_arena_scene()).or(pirates)
            .or_else(|| self.exploration.as_ref().map(|visit| &visit.scene))
    }

    /// The hole, or the derby arena while its visit lasts, is where the player is
    /// (`supports_location`).
    pub(super) fn in_minigame_scene(&self, character: &CharacterState) -> bool {
        let hole = self.fishing_hole.as_ref().map(|hole| &hole.scene);
        hole.is_some_and(|scene| u32::try_from(scene.id) == Ok(character.zone_id))
            || self.derby_arena_scene().is_some()
            || self.pirates.as_ref().is_some_and(|arena| arena.entered)
            || self.garage.as_ref().is_some_and(|garage| garage.entered)
            || self.exploration.as_ref().is_some_and(|visit| visit.matches(character))
    }

    /// A save taken in a house or a fishing hole stores the world pose, never scene coordinates.
    pub fn scene_return(&self) -> Option<CharacterState> {
        let hole = self
            .fishing_hole
            .as_ref()
            .map(|hole| hole.return_to.clone());
        // L931: a derby arena match stores its entry pose the same way.
        let arena = self
            .derby
            .as_ref()
            .and_then(|derby| derby.arena_return().cloned());
        let pirates = self.pirates.as_ref().filter(|visit| visit.entered)
            .map(|visit| visit.return_to.clone());
        // Off the offer the player is still in the world and may have walked on.
        let garage = (self.garage.as_ref().filter(|visit| visit.entered))
            .map(|visit| visit.return_to.clone());
        self.house_return().or(hole).or(arena).or(pirates).or(garage)
            .or_else(|| self.exploration.as_ref().map(|visit| visit.back.clone()))
            .or_else(|| self.encounter.as_ref()?.rehearsal_return().cloned())
    }

    /// A reconnect leaves a house or a fishing hole and resumes at the world pose. The fishing
    /// round itself goes with `reset_session`, which runs next.
    pub fn abandon_scene_for_reconnect(&mut self) -> Option<CharacterState> {
        let hole = self.fishing_hole.take().map(|hole| hole.return_to);
        if hole.is_some() {
            if let Some(view) = &mut self.npc_visibility {
                view.stop_private_walk();
            }
            self.close_hole_menu();
        }
        let arena = self
            .derby
            .as_mut()
            .and_then(crate::derby_gateway::DerbyGateway::leave_arena);
        let pirates = self.pirates.take().filter(|visit| visit.entered)
            .map(|visit| visit.return_to);
        let garage = (self.garage.take().filter(|visit| visit.entered))
            .map(|visit| visit.return_to);
        self.abandon_house_for_reconnect()
            .or(hole)
            .or(arena)
            .or(pirates)
            .or(garage)
            .or_else(|| self.exploration.take().map(|visit| visit.back.clone()))
            .or_else(|| self.encounter.as_mut()?.abandon_rehearsal())
    }

    /// W160 per-tick upkeep: the bite timers and the end of a round that left its spot (nothing
    /// here is saved), then the way out of a hole whose round ended.
    pub(super) fn supervise_fishing(
        &mut self,
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if let Ok(Some(change)) = self.fishing.supervise(
            character.guid,
            character.zone_id,
            character.position,
            now_ms,
        ) {
            out.replies = change.replies;
        }
        self.leave_fishing_hole(&mut out)?;
        self.tick_fishing_walk(character, now_ms, &mut out)?;
        // Only the owner of a fully loaded hole knows its private cast. The gateway
        // dispatches shared-field speech, never these actors.
        if self.in_loaded_hole(character) && self.npc_ambient().is_some()
            && let (Some(hole), Some(ambient), Some(view)) = (
                &mut self.fishing_hole, &self.npc_ambient, &self.npc_visibility,
            )
            && now_ms > hole.speech_ms
        {
            let known = view.visible();
            hole.greetings.retain_known(known);
            let mut updates = Vec::new();
            ambient.speech_for_known(
                known, |_| true, 0, (hole.speech_ms, now_ms),
                |guid, position, radius, cooldown| {
                    let distance_sq: f32 = character.position.iter().zip(position)
                        .map(|(a, b)| (a - b).powi(2)).sum();
                    let near = distance_sq <= radius * radius;
                    match cooldown {
                        Some(ms) => hole.greetings.enter(guid, near, now_ms, ms),
                        None => near.then_some(now_ms),
                    }
                },
                &mut updates,
            );
            hole.speech_ms = now_ms;
            for update in updates {
                out.replies.extend(update.packets(character.guid));
            }
        }
        Ok(out)
    }

    /// Menus are transient; never carry a shop, reply or choice over a cast or transfer.
    pub(super) fn close_hole_menu(&mut self) {
        if let Some(menu) = &mut self.npc_interaction {
            menu.consume_active();
        }
        if let Some(shop) = &mut self.npc_coin_shop {
            shop.open_merchant(Vec::new());
        }
        self.pending_quest_choice = None;
        self.pending_choice_packets.clear();
        self.quest_conversation = None;
        self.last_npc_dialogue = None;
    }

    /// Every end of a hole round (39/6, 26/42, 41/109, a server `end`) zones the player back to
    /// the world pose kept at Go fish!. The visit is consumed here, so the return happens once.
    pub(super) fn leave_fishing_hole(&mut self, out: &mut Outcome) -> io::Result<()> {
        if let Some(hole) = self
            .fishing_hole
            .as_ref()
            .filter(|_| self.fishing.is_empty())
        {
            out.scene_zoning = Some(self.world_zoning(&hole.return_to)?);
            if let Some(view) = &mut self.npc_visibility
                && let Some(guid) = view.stop_private_walk()
            {
                out.replies.push(patrol::animation_packet(guid, patrol::ANIM_ID_STAND, true));
            }
            self.fishing_hole = None;
            self.close_hole_menu();
        }
        Ok(())
    }
}
