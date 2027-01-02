//! (R) Private PC scenes and Rio's Cloud World coin run. Never accept a scene name,
//! spawn or return pose from chat. Like fishing holes, visits do not survive a reconnect.
use super::*;
use crate::zone_transition::ZoneTransition as Scene;

pub(super) const USAGE: &str = "Explore: realm explore cloud / realm explore gloam / realm explore racetrack / realm explore rumbledome.";
pub(super) const CLOUD_COINS: [&str; 2] = ["quest-coins", "quest-coins-2"];
// (R) FR Minigame: Cloud World confirms a timed collection, not the exact duration.
const CLOUD_SECONDS: u64 = 90;

#[derive(Clone)]
struct CloudRound {
    until: u64,
    objective: Option<&'static str>,
    remaining: Vec<(u64, [f32; 3])>,
}

#[derive(Deserialize)]
struct Area<'a> {
    key: &'a str,
    scene: &'a str,
    zone_id: i32,
    sky: &'a str,
    arrive: [f32; 3],
    heading: [f32; 3],
}

#[derive(Clone)]
pub(super) struct Visit {
    pub(super) back: CharacterState,
    pub(super) scene: Scene,
    round: Option<CloudRound>,
}

impl Visit {
    pub(super) fn expired(&self, now_ms: u64) -> bool {
        self.round.as_ref().is_some_and(|round| now_ms >= round.until)
    }

    pub(super) fn matches(&self, character: &CharacterState) -> bool {
        self.back.guid == character.guid && u32::try_from(self.scene.id) == Ok(character.zone_id)
    }
}

fn instructions() -> Outcome {
    Outcome {
        replies: vec![chat::system(
            "Type realm explore return or use Teleport to Safety to go back.",
        )],
        ..Outcome::default()
    }
}

impl Gameplay {
    pub(super) fn explore(
        &mut self,
        command: &str,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        // The fixed list ships with the server. Each landing has continuous ground over an
        // 8 m square and a clear 3 m standing column against placed CDTA triangles.
        let areas: [Area<'_>; 4] = serde_json::from_str(include_str!(
            "../../data/content/historic_maps.json"
        )).map_err(invalid)?;
        let mut words = command.split_whitespace().skip(1);
        let key = words.next();
        let Some(area) = areas.iter().find(|a| Some(a.key) == key).filter(|_| words.next().is_none()) else {
            out.replies.push(chat::system(USAGE));
            return Ok(());
        };
        if character.zone_id != piece_077::OPEN_WORLD_ZONE
            || !self.encounter.as_ref().is_some_and(|e| e.supports_location(character))
            || self.travel_presence() != Presence::Free
            || self.activity_busy()
            || self.pad_flight.is_some()
        {
            out.replies.push(chat::system("Finish your activity and return to the open world before exploring."));
            return Ok(());
        }
        if let Err(reason) = self.warp.charge(now_ms) {
            out.replies.extend(reason.notice().map(chat::system));
            return Ok(());
        }
        let [x, y, z] = area.arrive;
        let [rx, ry, rz] = area.heading;
        let scene = Scene {
            envelope_flag: 1,
            scene: area.scene.to_owned(),
            type_id: 2,
            position: [x, y, z, 1.0],
            rotation: [rx, ry, rz, 0.0],
            sky: area.sky.to_owned(),
            id: area.zone_id,
            geometry_id: 214, // (R) same as the region's outdoor instances in entrances.json
            unknown: 1,
            ..Scene::default()
        };
        out.scene_zoning = Some(scene.clone());
        self.exploration = Some(Arc::new(Visit { back: character.clone(), scene, round: None }));
        Ok(())
    }

    pub(super) fn exploration_loaded(
        &mut self, character: &CharacterState, now_ms: u64,
    ) -> io::Result<Outcome> {
        let Some(visit) = self.exploration.as_mut().filter(|v| v.matches(character)) else {
            return Ok(Outcome::default());
        };
        if visit.scene.scene != "sg_coin_cloud_climb" {
            return Ok(instructions());
        }
        if visit.round.is_some() {
            return Ok(Outcome::default());
        }
        let mut out = instructions();
        let objective = CLOUD_COINS.into_iter().find(|key| self.npc_quests.as_ref().is_some_and(|q| {
            q.state().character_id == character.guid && q.wants_node(key)
        }));
        if objective.is_none() {
            out.replies.push(chat::system(
                "Explore Cloud World at your own pace. For a timed coin run, take a quest from Rio Cloudjumps.",
            ));
            return Ok(out);
        }

        // Both quests play the same course. Start the clock only after the scene loads.
        let nodes = self.gathering_nodes.as_ref().ok_or_else(|| unloaded("Cloud World coins"))?;
        let mut remaining = Vec::new();
        for node in nodes.actors().filter(|n| n.zone_id == character.zone_id) {
            if nodes.pickup_kind(node.guid).is_some_and(|key| CLOUD_COINS.contains(&key)) {
                let spawn = crate::harvest_nodes::node_spawn(node, true);
                out.replies.push(quest_pickups::private_spawn(&spawn)?);
                remaining.push((node.guid, node.position));
            }
        }
        out.replies.push(chat::system(&format!(
            "Cloud World: {CLOUD_SECONDS} seconds! Run through the coins or click them up close. Jump pads lead to more coins. Keep what you collect!",
        )));
        Arc::make_mut(visit).round = Some(CloudRound {
            until: now_ms.saturating_add(CLOUD_SECONDS * 1000), objective, remaining,
        });
        Ok(out)
    }

    pub(super) fn cloud_pickup(
        &mut self, character: &CharacterState, now_ms: u64, target: Option<u64>,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let Some(visit) = self.exploration.as_mut().filter(|v| v.matches(character)) else {
            return Ok(out);
        };
        let Some(round) = &visit.round else { return Ok(out) };
        if now_ms >= round.until { return Ok(out) }
        let Some(index) = round.remaining.iter().position(|&(guid, pos)| {
            target.is_none_or(|id| id == guid) && quest_pickups::distance(character.position, pos) <= 2.
        }) else { return Ok(out) };
        if !self.inventory.can_grant_coins(1) { return Ok(out) }
        out.replies.extend(self.inventory.grant_coins(1)?.replies);
        out.changed = true;
        let round = Arc::make_mut(visit).round.as_mut().unwrap();
        let (guid, _) = round.remaining.swap_remove(index);
        out.replies.push(crate::encounter::SharedFieldState::removal(guid));
        if round.remaining.is_empty() {
            out.replies.push(chat::system("You found every cloud coin! Return to Rio Cloudjumps."));
        }
        // Rio asks for one collection. The rest are still worth money until time runs out.
        if let Some(key) = round.objective.take() {
            self.npc_quest_event(crate::quest_engine::QuestEvent::CollectNode {
                node_type: key.to_owned(),
            }, &mut out)?;
        }
        Ok(out)
    }

    // World interactions and other scene launches must not use this visit's coordinates.
    // Op 122 is also the client's automatic fall rescue; never charge or gate the way out.
    pub(super) fn exploration_input(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let out = Outcome::default();
        let Some(visit) = self.exploration.as_ref().filter(|v| v.matches(character)) else {
            return Ok(out);
        };
        if visit.round.is_some() && inner.starts_with(&[26, 0, 8, 0]) {
            let request = npc_interaction::decode_npc_interact_26_8(inner)
                .map_err(|_| invalid("invalid NPC interaction request"))?;
            return self.cloud_pickup(character, now_ms, Some(request.target));
        }
        if inner != piece_077::ZONE_SAFE_TELEPORT_REQUEST_OPCODE.to_le_bytes() {
            let Some(text) = chat::request(inner, character.guid)? else { return Ok(out) };
            match text.trim().to_ascii_lowercase().as_str() {
                "realm explore return" | "realm exit" => {}
                command if command.starts_with("realm ") => return Ok(instructions()),
                _ => return Ok(out),
            }
        }
        self.end_exploration()
    }

    pub(super) fn end_exploration(&mut self) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let Some(visit) = &self.exploration else { return Ok(out) };
        out.scene_zoning = Some(self.world_zoning(&visit.back)?);
        if let Some(round) = &visit.round {
            out.replies.push(chat::system(if round.objective.is_some() {
                "No coins this time. Try again with Rio Cloudjumps."
            } else {
                "Cloud World complete! Talk to Rio Cloudjumps to finish your quest."
            }));
        }
        self.exploration = None;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> (Gameplay, CharacterState) {
        let content = crate::content::bundled_content();
        let mut game = Gameplay::load(&content, None).unwrap();
        game.encounter = Some(EncounterEngine::load(&content, None).unwrap());
        game.set_role(crate::account_store::AccountRole::Player);
        game.set_dev_tools(false);
        let home = CharacterState {
            guid: 1, zone_id: 0, position: [17., 13., -25.], rotation: [0., 0., -1.],
        };
        (game, home)
    }

    #[test]
    fn player_visits_keep_the_world_pose_through_load_escape_and_disconnect() {
        let (mut game, home) = player();
        for (time, key, name) in [
            (1000, "gloam", "gl_gloam_invasion"),
            (61000, "racetrack", "gw_racetrack_01"),
            (121000, "rumbledome", "ssv_rumbledome_lot_01"),
            (181000, "cloud", "sg_coin_cloud_climb"),
        ] {
            let enter = chat::local_request(&format!("realm explore {key}"));
            let scene = game.handle_in_world(&enter, &home, time).unwrap().scene_zoning.unwrap();
            assert_eq!(scene.scene, name);
            assert_eq!(game.current_zone().unwrap().name, name);
            assert_eq!(game.scene_return().as_ref(), Some(&home));
            let mut interrupted = game.clone();
            assert_eq!(interrupted.abandon_scene_for_reconnect().as_ref(), Some(&home));
            assert_eq!(interrupted.current_zone().unwrap().zone_id, home.zone_id);
            let mut visitor = CharacterState {
                zone_id: scene.id as u32, position: scene.position[..3].try_into().unwrap(), ..home.clone()
            };
            assert!(game.supports_location(&visitor));
            assert_ne!(game.travel_presence(), Presence::Free);
            game.initialize_world(&visitor, time + 1).unwrap();
            visitor.position[0] += 4.;
            assert!(!game.on_location(&visitor, time + 2).unwrap().changed);
            assert!(game.handle_in_world(&enter, &visitor, time + 3).unwrap().scene_zoning.is_none());
            assert!(game.handle_in_world(&[122, 0, 1], &visitor, time + 4).unwrap().scene_zoning.is_none());
            let quit = if key == "racetrack" { vec![122, 0] } else { chat::local_request("realm explore return") };
            let back = game.handle_in_world(&quit, &visitor, time + 5).unwrap().scene_zoning.unwrap();
            assert_eq!(back.id, 0);
            assert_eq!(back.position[..3], home.position);
            assert_eq!(back.rotation[..3], home.rotation);
            assert!(game.scene_return().is_none());
            assert_eq!(game.travel_presence(), Presence::Free);
        }
    }

    #[test]
    fn cloud_round_starts_on_load_pays_once_per_site_and_expires_even_at_rest() {
        let (mut game, home) = player();
        game.bind_npc_quest_catalogue(&crate::content::bundled_content(), home.guid).unwrap();
        let book = game.npc_quests.as_mut().unwrap();
        assert!(book.dev_mark_offered(3_951_174));
        assert!(book.accept(3_951_174).denial.is_none());
        let enter = chat::local_request("realm explore cloud");
        let scene = game.handle_in_world(&enter, &home, 1000).unwrap().scene_zoning.unwrap();
        let mut at = CharacterState {
            zone_id: scene.id as u32, position: scene.position[..3].try_into().unwrap(), ..home.clone()
        };
        let sites: Vec<_> = game.gathering_nodes.as_ref().unwrap().actors()
            .filter(|a| a.zone_id == at.zone_id).map(|a| (a.guid, a.position)).collect();
        let click = npc_interaction::NpcInteractRequest { target: sites[0].0, trailing_flag: false }.encode();
        let before = game.inventory_state().coins;
        let first = CharacterState { position: sites[0].1, ..at.clone() };
        assert!(!game.on_location(&first, 1100).unwrap().changed);
        let start = 101_000;
        let loaded = game.initialize_world(&at, start).unwrap();
        assert_eq!(loaded.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0])).count(), sites.len());
        assert!(!game.handle_in_world(&click, &at, start + 1).unwrap().changed);
        let other = CharacterState { guid: home.guid + 1, ..first.clone() };
        assert!(!game.on_location(&other, start + 2).unwrap().changed);
        assert!(game.handle_in_world(&click, &first, start + 3).unwrap().changed);
        assert!(!game.on_location(&first, start + 4).unwrap().changed);
        assert!(game.initialize_world(&first, start + 5).unwrap().replies.is_empty());
        assert!(!game.handle_in_world(&click, &first, start + 6).unwrap().changed);
        at.position = sites[1].1;
        assert!(game.on_location(&at, start + 7).unwrap().changed);
        assert!(game.take_group_credits().is_empty());
        let end = start + CLOUD_SECONDS * 1000;
        assert!(game.tick(&at, end - 1).unwrap().scene_zoning.is_none());
        at.position = sites[2].1;
        assert!(!game.on_location(&at, end).unwrap().changed);
        assert!(game.needs_personal_tick(end));
        assert_eq!(game.tick(&at, end).unwrap().scene_zoning.unwrap().position[..3], home.position);
        assert_eq!(game.inventory_state().coins, before + 2);
        let retry = game.handle_in_world(&enter, &home, end + 1000).unwrap().scene_zoning.unwrap();
        assert_eq!(retry.id, scene.id);
        game.initialize_world(&at, end + 1500).unwrap();
        assert!(!game.on_location(&at, end + 2000).unwrap().changed);
        assert!(game.tick(&at, end + 100_000).unwrap().scene_zoning.is_none());
    }

    #[test]
    fn player_cannot_name_arbitrary_scenes_override_spawns_or_escape_combat() {
        let (mut game, mut home) = player();
        for text in ["realm explore gw_rumbledome", "realm explore gloam 0 0 0"] {
            let out = game.handle_in_world(&chat::local_request(text), &home, 1000).unwrap();
            assert!(out.scene_zoning.is_none());
        }
        let enter = chat::local_request("realm explore gloam");
        game.field_engaged = true;
        assert!(game.handle_in_world(&enter, &home, 1000).unwrap().scene_zoning.is_none());
        game.field_engaged = false;
        home.zone_id = 33;
        assert!(game.handle_in_world(&enter, &home, 1000).unwrap().scene_zoning.is_none());
        assert!(game.scene_return().is_none());
    }
}
