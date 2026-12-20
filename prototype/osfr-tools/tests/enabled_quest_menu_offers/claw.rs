//! Cracked Claw traversal order, not a collision or camera replay. Visit the
//! reported positions on each deck instead of attacking in actor-key order.
use super::*;
use osfr_tools::startup_world::parse_add_npc;

// NtXTmB-wPW0: release a spirit at each of the six stops before the boss.
// Each leg ends at the next pile; log summons are not quest targets.
const LEGS: &[&[&str]] = &[
    &["entry", "bend", "pool"],
    &["narrows", "tunnel_2"],
    &["rise", "west", "tunnel"],
    &["crossing", "tunnel_4"],
    &["bridge"],
    &["approach", "pearls", "crayling"],
];

fn actor(fight: &Fight, key: &str) -> (u64, [f32; 3]) {
    let slot = fight.roster.iter().position(|s| s.key == key).unwrap_or_else(|| panic!("no {key}"));
    (fight.guid(Some(slot)), fight.roster[slot].spot)
}

fn for_actor(p: &[u8], sub: u8, guid: u64) -> bool {
    p.starts_with(&[35, 0, sub, 0]) && p[4..12] == guid.to_le_bytes()
}

impl Client {
    fn cave_kill(&mut self, arena: &mut CharacterState, guid: u64, key: &str) -> Outcome {
        for swing in 0..40 {
            let run = self.game.state().encounter.unwrap().active.unwrap();
            assert_eq!(run.phase, EncounterPhase::Fighting, "at {key}");
            let actor = run.enemies.iter().find(|e| e.guid == guid).unwrap();
            assert!(!actor.dormant && actor.health > 0, "{key} not active");
            arena.position = actor.position;
            self.now += 700;
            if swing == 0 {
                send(&mut self.game, arena, &npc_interact(guid), self.now);
            }
            let hit = send(&mut self.game, arena, &npc_select(guid, 103), self.now);
            if enemy_hp(&hit.replies, guid) == Some(0) {
                return hit;
            }
            self.game.tick(arena, self.now).unwrap();
        }
        panic!("could not defeat {key}");
    }

    fn release_explorer(&mut self, arena: &mut CharacterState, fight: &Fight, n: u32, quest: u32) {
        let (bones, spot) = actor(fight, &format!("bones_{n}"));
        let key = format!("spirit_{n}");
        let (ghost, _) = actor(fight, &key);
        let before = counts(&self.game, quest)[0];
        arena.position = spot;
        self.now += 100;
        let clicked = send(&mut self.game, arena, &npc_interact(bones), self.now);
        assert!(clicked.replies.iter().any(|p| p.starts_with(&[103, 0]) && p[2..6] == 139366_i32.to_le_bytes()));
        assert!(!clicked.replies.iter().any(|p| for_actor(p, 2, ghost)));
        assert_eq!(counts(&self.game, quest)[0], before, "pile {n} is not a kill");
        self.now += 2299;
        let waiting = self.game.tick(arena, self.now).unwrap();
        assert!(!waiting.replies.iter().any(|p| for_actor(p, 2, ghost)));
        self.now += 1;
        let wake = self.game.tick(arena, self.now).unwrap();
        let add = wake.replies.iter().position(|p| for_actor(p, 2, ghost)).expect("miner spawn");
        let miner = parse_add_npc(&wake.replies[add]).unwrap();
        assert_eq!((miner.model_id, miner.name_string_id), (10, 139363));
        assert_eq!((miner.hide_nameplate, miner.unknown_flag_41), (0, 1));
        assert_eq!(wake.replies[add + 1..].iter().filter(|p| {
            for_actor(p, 41, ghost) && p[16..20] == 5332_i32.to_le_bytes()
        }).count(), 1, "one shimmer on miner {n}");
        assert_eq!(counts(&self.game, quest)[0], before, "spawn is not a kill");
        assert!(!npc_quest_chain::removed(&wake, bones), "pile {n} vanished before the kill");
        let kill = self.cave_kill(arena, ghost, &key);
        assert!(npc_quest_chain::removed(&kill, bones), "pile {n} survived its Explorer");
        assert!(kill.replies.iter().any(|p| p.starts_with(&[45, 0, 2])
            && p[3..7] == 139367_i32.to_le_bytes() && p[7..11] == n.to_le_bytes()), "bonus {n}/6");
        let expected = if quest == 3957912 { n } else { before };
        assert_eq!(counts(&self.game, quest)[0], expected, "after {key}");
    }

    pub(super) fn clear_cave(&mut self, arena: &mut CharacterState, fight: &Fight, quest: u32) {
        use npc_quest_chain::{pickups, removed};
        let fragments = pickups("quest-fragments-of-crystal-q3957936");
        assert_eq!(fragments.len(), 8);
        let mut samples = 0;
        let mut viewer = self.game.clone();
        let _ = viewer.take_shared_fields();
        for node in &fragments {
            let camp = character_at_for(CHARACTER, 0, node.position);
            assert!(!viewer.update_npc_visibility(&camp).unwrap().iter().any(|p| for_actor(p, 2, node.guid)));
            assert!(!viewer.shared_npc_view(&camp, &[], &BTreeSet::new()).unwrap().0.contains(&node.guid));
            let here = character_at_for(CHARACTER, arena.zone_id, node.position);
            let seen = viewer.update_npc_visibility(&here).unwrap();
            assert_eq!(seen.iter().any(|p| for_actor(p, 2, node.guid)), quest == CRYSTALS);
            if quest == CRYSTALS && node.guid == fragments[0].guid {
                let request = npc_interact(node.guid);
                let now = self.now + 1;
                let hit = send(&mut viewer, &here, &request, now);
                assert!(removed(&hit, node.guid));
                assert_eq!(counts(&viewer, quest)[0], 1);
                assert_eq!(counts(&self.game, quest)[0], 0, "personal pickup");
                viewer.tick(&here, now + 29_999).unwrap();
                assert!(viewer.npc_model(node.guid).is_none());
                let back = viewer.tick(&here, now + 30_000).unwrap();
                assert!(back.replies.iter().any(|p| for_actor(p, 2, node.guid)));
            }
        }
        let (mut crays, mut brood, mut adults, mut elders) = (0_u32, 0_u32, 0_u32, 0_u32);
        for (leg, rooms) in LEGS.iter().enumerate() {
            for &room in *rooms {
                let mut killed = 0;
                for (slot, actor) in fight.roster.iter().enumerate() {
                    let group = actor.key.rsplit_once('_').map(|(prefix, _)| prefix);
                    if actor.key != room && (group != Some(room) || room == "tunnel") {
                        continue;
                    }
                    self.cave_kill(arena, fight.guid(Some(slot)), &actor.key);
                    killed += 1;
                    if matches!(room, "entry" | "bend") {
                        assert_eq!(actor.definition_id, 930059, "opening toad {}", actor.key);
                    }
                    match actor.definition_id {
                        1400706 => brood += 1,
                        930075 => adults += 1,
                        930078 => elders += 1,
                        _ => {}
                    }
                    crays = brood + adults + elders;
                    let expected = match quest {
                        3010016 => crays.min(6),
                        3030020 => crays.min(12),
                        3110005 => {
                            assert_eq!(counts(&self.game, quest), [brood.min(5), adults.min(7), elders.min(1), 0]);
                            brood.min(5)
                        }
                        3957912 => leg as u32,
                        CRYSTALS => samples as u32,
                        COMBATING_THE_CRAY => 0,
                        _ => crays.min(20),
                    };
                    assert_eq!(counts(&self.game, quest)[0], expected, "after {}", actor.key);
                }
                assert!(killed > 0, "empty room {room}");
                if quest == CRYSTALS && matches!(room, "entry" | "bend" | "pool" | "narrows" | "rise" | "crossing" | "bridge" | "approach") {
                    let node = &fragments[samples];
                    arena.position = node.position;
                    arena.position[0] += 1.5;
                    let request = npc_interact(node.guid);
                    self.now += 100;
                    let mut outside = arena.clone();
                    outside.zone_id = 0;
                    assert!(!send(&mut self.game, &outside, &request, self.now).changed);
                    self.game.update_npc_visibility(arena).unwrap();
                    let picked = send(&mut self.game, arena, &request, self.now + 1);
                    assert!(removed(&picked, node.guid), "retire sample in {room}");
                    samples += 1;
                    assert!(!send(&mut self.game, arena, &request, self.now + 2).changed);
                    assert_eq!(counts(&self.game, quest)[0], samples as u32);
                }
            }
            self.release_explorer(arena, fight, leg as u32 + 1, quest);
        }
        assert!(fragments.iter().all(|node| self.game.npc_model(node.guid).is_none()));
        let (boss, at) = actor(fight, "boss");
        arena.position = at;
        self.now += 100;
        self.game.tick(arena, self.now).unwrap();
        let hit = self.cave_kill(arena, boss, "Cracked Claw");
        if quest == COMBATING_THE_CRAY {
            assert_eq!(counts(&self.game, quest), [1, 0], "only the boss credits Donovan’s order");
        }
        assert!(hit.replies.iter().any(|p| for_actor(p, 2, fight.guid(None))), "boss opens exit");
        self.take_exit(arena, fight);
        println!("quest {quest}: {crays} non-boss crays, six miners and Cracked Claw");
    }
}
