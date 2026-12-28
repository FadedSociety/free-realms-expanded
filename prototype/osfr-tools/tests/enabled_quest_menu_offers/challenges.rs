//! Quest-linked timed courses. Use the actors the server actually sends on Go
//! and at each stage change. Position reports test contacts, not walkability.
use super::*;
use npc_quest_chain::{coins, counts, find_menu_option};
use osfr_tools::{
    startup_world::parse_add_npc,
    world_challenge::{Challenge, Challenges, Kind},
};
use serde_json::Value;
use std::sync::LazyLock;

pub(super) fn course(step: &Value) -> Option<&'static Challenge> {
    static COURSES: LazyLock<Challenges> =
        LazyLock::new(|| Challenges::load(&content_dir()).unwrap().unwrap());
    let id = step.get("minigame_id")?.as_u64()? as u32;
    COURSES.get(id).map(AsRef::as_ref)
}

#[test]
fn timed_courses_reach_their_own_end_screen_and_pay_once() {
    // Karl's course starts with a visit to Darklit Lagoon. Its exit needs the world.
    let fixture = Fixture::new();
    fixture.copy_content("quest_nodes.json");
    fixture.copy_content("world_challenges.json");
    check_routes(fixture, "timed challenge", |steps| {
        steps.iter().any(|o| o["kind"] == "finish_minigame")
            && steps.iter().all(|o| match o["kind"].as_str() {
                Some("finish_minigame") => course(o).is_some(),
                Some("talk_to_npc" | "collect_node" | "visit_position" | "interact_actor") => true,
                _ => false,
            })
    });
}

fn lifecycle(sub: u8, instance: &[u8]) -> Vec<u8> {
    let mut packet = vec![39, 0, sub];
    packet.extend(instance);
    packet.extend([255; 8]);
    packet
}

impl Client {
    fn contact(&mut self, position: [f32; 3]) -> Outcome {
        self.at.position = position;
        self.now += 100;
        self.game.pet_tick(&self.at, self.now).unwrap_or_default()
    }

    pub(super) fn play_course(&mut self, q: &RawQuest, index: usize, row: &Challenge) {
        let quest = q.id;
        let (start, actor) = shipped().giver(CHARACTER, row.giver).unwrap();
        let click = index.checked_sub(1).filter(|&i| q.objectives[i]["kind"] == "interact_actor");
        if let Some(i) = click {
            assert_eq!(q.objectives[i]["actor_guid"], actor, "quest {quest}: wrong starter");
            assert_eq!(counts(&self.game, quest)[i], 0);
        }
        self.at = start.clone();
        let menu = self.send(npc_interact(actor)).unwrap();
        if let Some(i) = click {
            assert_eq!(counts(&self.game, quest)[i], 1, "quest {quest}: prop interaction");
            assert_eq!(counts(&self.game, quest)[index], 0, "quest {quest}: credited on click");
        }
        let choice = find_menu_option(&menu, row.name_id)
            .unwrap_or_else(|| panic!("quest {quest}: {} missing at {actor}", row.title));
        let offer = self.send(npc_select(actor, choice)).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16]))
            .unwrap_or_else(|| panic!("quest {quest}: {} refused", row.title));
        let instance = &card[3..7];
        if row.id == 674 {
            assert_eq!(self.at.zone_id, 0);
            assert_eq!(&card[27..31], &0i32.to_le_bytes(), "unrated course");
            self.check_bait_failures(actor, instance);
        }
        let before = coins(&self.game);
        let mut step = self.send(lifecycle(5, instance)).unwrap();
        assert!(step.replies.iter().any(|p| p.starts_with(&[39, 0, 17])), "Go: {quest}");
        let progress = counts(&self.game, quest);
        assert_eq!(progress[index], 0, "quest {quest} credited on Go");
        if index > 0 && row.stages[0].bucket.is_some() {
            assert_eq!(progress[index - 1], 1, "quest {quest} did not credit bucket use");
        }
        // Both sides of Combo Challenge are laid out together, unlike sequential courses.
        let mut targets = Vec::new();
        for stage in &row.stages {
            match stage.kind {
                Kind::Catch if row.id == 236 => {
                    for catch in 1..=5 {
                        let mut actors = step.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                            .filter(|a| a.name_string_id == 21848 && a.actor_id != actor);
                        let target = actors.next().expect("Nenjai must reappear");
                        assert!(actors.next().is_none(), "one active Nenjai, not five at once");
                        self.at.position = target.position[..3].try_into().unwrap();
                        self.now += 500;
                        step = self.send(npc_interact(target.actor_id)).unwrap();
                        if catch < 5 {
                            assert_eq!(counts(&self.game, quest)[index], 0);
                            self.now += 8000;
                            step = self.game.pet_tick(&self.at, self.now).expect("next hiding spot");
                        }
                    }
                }
                Kind::Return => {
                    if let Some(&key) = stage.recipients.first() {
                        let (at, actor) = shipped().giver(CHARACTER, key).unwrap();
                        self.at = at;
                        step = self.send(npc_interact(actor)).unwrap();
                    } else {
                        step = self.contact(start.position);
                    }
                }
                Kind::Deliver => {
                    for &recipient in &stage.recipients {
                        let pos = shipped().npcs.location(recipient).map(|(_, p)| p)
                            .or_else(|| self.game.npc_table()?.actor_position(recipient)).unwrap();
                        step = self.contact(pos);
                    }
                }
                kind => {
                    if stage.bucket.is_none() || targets.is_empty() {
                        targets.clear();
                        targets.extend(step.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
                            .map(|p| parse_add_npc(p).unwrap()));
                    }
                    for object in &targets {
                        if stage.bucket.is_some() && object.model_id != stage.model_id {
                            continue;
                        }
                        let pos = object.position[..3].try_into().unwrap();
                        if kind == Kind::Race {
                            step = self.contact(pos);
                            continue;
                        }
                        self.at.position = pos;
                        let throws = if kind == Kind::Volley { stage.count } else { 1 };
                        for _ in 0..throws {
                            self.now += 500;
                            step = self.send(npc_interact(object.actor_id)).unwrap();
                        }
                        if let Some(bucket) = stage.bucket {
                            let (at, target) = shipped().giver(CHARACTER, bucket.key).unwrap();
                            if row.id == 674 {
                                assert_eq!(counts(&self.game, quest)[index], 0, "catch is not deposit");
                            }
                            self.at = at;
                            step = self.send(npc_interact(target)).unwrap();
                        } else if kind == Kind::Carry {
                            step = self.contact(start.position);
                        }
                    }
                }
            }
        }
        let verdict = step.replies.iter().find(|p| p.starts_with(&[39, 0, 18]));
        assert_eq!(verdict.map(|p| p[15]), Some(1), "quest {quest}: {}", row.title);
        let bundle = step.replies.iter().find(|p| p.starts_with(&[39, 0, 68])).unwrap();
        let pay = u32::from_le_bytes(bundle[41..45].try_into().unwrap());
        assert!(pay >= row.coins, "quest {quest}: missing base game reward");
        self.send(lifecycle(7, instance)).unwrap();
        assert_eq!(coins(&self.game), before + pay, "quest {quest}: game reward");
        assert_eq!(counts(&self.game, quest)[index], 1, "quest {quest}: no win credit");
        if row.id == 674 {
            assert_eq!(counts(&self.game, quest), [1, 1, 0], "return to Dooba");
            let menu = self.send(npc_interact(actor)).unwrap();
            assert!(!menu.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])
                || p.starts_with(&[39, 0, 16])), "no menu or replay after victory");
        }
    }

    fn check_bait_failures(&self, bucket: u64, instance: &[u8]) {
        const QUEST: u32 = 3_070_026;
        let mut trial = Client::new(self.game.clone(), self.at.clone());
        trial.now = self.now;
        let before = coins(&trial.game);
        let go = trial.send(lifecycle(5, instance)).unwrap();
        let fish: Vec<_> = go.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .filter(|a| a.name_string_id == 409188).collect();
        assert_eq!(fish.len(), 5);
        for (i, target) in fish.iter().take(2).enumerate() {
            trial.at.position = target.position[..3].try_into().unwrap();
            let take = trial.send(npc_interact(target.actor_id)).unwrap();
            assert_eq!(take.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])), i == 0,
                "cannot carry a second fish");
        }
        trial.at = self.at.clone();
        let mut abandoned = Client::new(trial.game.clone(), trial.at.clone());
        abandoned.now = trial.now;
        assert!(abandoned.send(npc_quest_chain::quest_abandon(QUEST)).unwrap().changed);
        let stale = abandoned.send(npc_interact(bucket)).unwrap();
        assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
        assert!(stale.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])), "stale run cleared");
        assert_eq!(coins(&abandoned.game), before);
        trial.now += 150_000;
        let loss = trial.send(npc_interact(bucket)).unwrap();
        assert!(loss.replies.iter().any(|p| p.starts_with(&[39, 0, 18]) && p[15] == 0));
        assert_eq!(coins(&trial.game), before);
        assert_eq!(counts(&trial.game, QUEST), [1, 0, 0]);
    }
}
