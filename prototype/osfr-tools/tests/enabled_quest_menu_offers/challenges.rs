//! Quest-linked timed courses. Use the actors the server actually sends on Go
//! and at each stage change. Position reports test contacts, not walkability.
use super::*;
use npc_quest_chain::{coins, counts, find_menu_option};
use osfr_tools::{
    item_bar::use_wire::{Target, encode_client_request_start_ability},
    startup_world::parse_add_npc,
    world_challenge::{Challenge, Challenges, Kind},
};
use serde_json::Value;
use std::sync::LazyLock;

const GUEST_QUEST: u32 = 3_080_013;
const SQUEE: u64 = 9_500_000_949;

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

#[test]
fn shooshbooming_gates_and_tads_shortcut_require_the_earned_state() {
    use npc_quest_chain::{dialogue_body, pending_turnin, quest_abandon, talk};
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    const QUEST: u32 = 3_958_677;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("world_challenges.json");
    let book = shipped();
    let (village, tad) = book.giver(CHARACTER, 9_500_000_773).unwrap();
    let (summit, barrel) = book.giver(CHARACTER, 9_600_000_127).unwrap();
    let mut c = Client::new(fixture.game(None), village.clone());
    c.game.open_quests_directly();
    let free = GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default());
    let mut guest = c.game.clone();
    guest.set_game_rules(free.clone());
    talk(&mut guest, &village, tad, 100);
    assert_eq!(pending_offer(&guest), None);
    let locked = |c: &mut Client| {
        c.at = summit.clone();
        let out = c.send(npc_interact(barrel)).unwrap();
        assert!(!out.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
        assert!(!out.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    };
    locked(&mut c);
    let card = talk(&mut c.game, &village, tad, c.now);
    assert!(card.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap().members_only);
    c.at = village.clone();
    c.send(quest_reply(QUEST, true)).unwrap();
    let reminder = talk(&mut c.game, &village, tad, c.now);
    assert_eq!(dialogue_body(&reminder), 117264);
    assert!(reminder.relocation.is_none());
    let start = |c: &mut Client| {
        c.at = summit.clone();
        let menu = c.send(npc_interact(barrel)).unwrap();
        let offer = c.send(npc_select(barrel, menu_option(&menu, 36770))).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(&card[35..40], &[1, 0, 0, 0, 1], "timed game board, members only");
        assert!(!offer.replies.iter().any(|p| p.starts_with(&[47, 0, 10])));
        <[u8; 4]>::try_from(&card[3..7]).unwrap()
    };
    let instance = start(&mut c);
    let mut far = Client::new(c.game.clone(), village.clone());
    let refused = far.send(lifecycle(5, &instance)).unwrap();
    assert!(!refused.replies.iter().any(|p| p.starts_with(&[47, 0, 10])), "no course timer");
    assert!(refused.replies.iter().any(|p| p.starts_with(&[39, 0, 19])), "close the launch");
    let before = coins(&c.game);
    let go = c.send(lifecycle(5, &instance)).unwrap();
    assert!(go.replies.contains(&vec![47, 0, 10, 90, 0, 0, 0]));
    let flags: Vec<_> = go.replies.iter().filter_map(|p| parse_add_npc(p).ok())
        .filter(|p| matches!(p.model_id, 371 | 374)).collect();
    assert_eq!(flags.len(), 12);
    let mut centers = Vec::new();
    for (i, pair) in flags.chunks_exact(2).enumerate() {
        let [a, b] = pair else { unreachable!() };
        assert_eq!((a.model_id, b.model_id), if i == 0 { (371, 371) } else { (374, 374) });
        assert_ne!(a.actor_id, b.actor_id);
        assert_eq!((a.is_interactable, b.is_interactable), (0, 0));
        assert!(a.rotation[0] * b.rotation[0] + a.rotation[2] * b.rotation[2] < -0.99);
        centers.push(std::array::from_fn(|i| (a.position[i] + b.position[i]) * 0.5));
    }
    let mut high = centers[0];
    high[1] += 30.;
    let mut wide = centers[0];
    wide[2] += 6.;
    for miss in [centers[5], high, wide] {
        assert!(!c.contact(miss).replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    }
    c.at.position = centers[0];
    let clicked = c.send(npc_interact(flags[0].actor_id)).unwrap();
    assert!(!clicked.replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    let green = c.contact(centers[0]);
    assert!(green.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])));
    assert!(!c.contact(centers[0]).replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    for mode in ["quit", "timeout", "abandon", "expire"] {
        let mut trial = Client::new(c.game.clone(), c.at.clone());
        trial.now = c.now;
        let loss = if mode == "quit" {
            trial.send(lifecycle(6, &instance)).unwrap()
        } else {
            match mode {
                "timeout" => trial.now += 90_000,
                "expire" => trial.game.set_game_rules(free.clone()),
                _ => assert!(trial.send(quest_abandon(QUEST)).unwrap().changed),
            }
            trial.contact(centers[1])
        };
        assert!(loss.replies.iter().any(|p| p.starts_with(&[39, 0, 18]) && p[15] == 0), "{mode}");
        assert!(loss.replies.iter().any(|p| p.starts_with(&[35, 0, 42, 0])), "{mode}");
        assert_eq!(coins(&trial.game), before);
        trial.send(lifecycle(7, &instance)).unwrap();
        if matches!(mode, "quit" | "timeout") {
            assert_ne!(start(&mut trial), instance, "a fresh run after {mode}");
        } else {
            locked(&mut trial);
        }
    }
    for i in 1..5 {
        let mut through = centers[i];
        if i == 2 { through[1] += 5.; }
        let step = c.contact(through);
        assert!(step.replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
        assert_eq!(counts(&c.game, QUEST), [0, 0]);
    }
    let finish = c.contact(centers[5]);
    assert!(finish.replies.iter().any(|p| p.starts_with(&[45, 0, 3, 8, 0, 0, 0])), "fast bonus");
    assert!(finish.replies.iter().any(|p| p.starts_with(&[35, 0, 42, 0])));
    c.contact(centers[5]);
    c.send(lifecycle(7, &instance)).unwrap();
    assert_eq!(coins(&c.game), before + 5);
    assert_eq!(counts(&c.game, QUEST), [1, 0]);
    locked(&mut c);
    c.at = village.clone();
    talk(&mut c.game, &village, tad, c.now);
    assert_eq!(pending_turnin(&c.game), Some(QUEST));
    c.send(quest_end_reply(QUEST)).unwrap();
    c.send(quest_end_reply(QUEST)).unwrap();
    assert_eq!(coins(&c.game), before + 14);
    c.game = fixture.reload_serialized(&c.game);
    let ask = |c: &mut Client| {
        c.at = village.clone();
        let prompt = talk(&mut c.game, &village, tad, c.now);
        assert_eq!(dialogue_body(&prompt), 140801);
        let rows = prompt.replies.iter().find_map(|p| decode_dialogue_26_3(p).ok()).unwrap().choices;
        assert_eq!(rows.iter().map(|row| row[2]).collect::<Vec<_>>(), [8073, 477]);
        (rows[0][0] as i32, rows[1][0] as i32)
    };
    let (yes, no) = ask(&mut c);
    assert!(c.send(dialogue_choice(no)).unwrap().relocation.is_none());
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    ask(&mut c);
    c.at = summit.clone();
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    ask(&mut c);
    let ride = c.send(dialogue_choice(yes)).unwrap();
    assert_eq!(ride.relocation.unwrap().position, [329., 113.56, 117.]);
    assert!(!ride.replies.iter().any(|p| p.starts_with(&[47, 0, 10])));
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    let replay = start(&mut c);
    c.send(lifecycle(5, &replay)).unwrap();
    c.now += 31_000;
    for &center in &centers[..5] { c.contact(center); }
    let slow = c.contact(centers[5]);
    assert!(slow.replies.iter().any(|p| p.starts_with(&[45, 0, 4, 8, 0, 0, 0])));
    assert_eq!(coins(&c.game), before + 19, "only the course pays again");
}

#[test]
fn old_barrel_talk_never_invents_a_win_or_loses_an_open_reward() {
    use npc_quest_chain::{pending_turnin, seed_quest};
    const QUEST: u32 = 3_140_017;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let base = fixture.game(None).state();
    for (status, pending, old, expected) in [
        (QuestStatus::Active, false, 0, [0, 0]),
        (QuestStatus::Active, false, 1, [0, 0]),
        (QuestStatus::Active, true, 1, [1, 1]),
        (QuestStatus::Completed, false, 1, [1, 1]),
    ] {
        let mut save = base.clone();
        seed_quest(&mut save, QUEST, status.clone(), &[old]);
        let journal = save.npc_quests.as_mut().unwrap();
        journal.pending_turnin = pending.then_some(QUEST);
        journal.pending_turnin_actor = pending.then_some(9_500_003_335);
        let mut game = fixture.game(Some(save));
        assert_eq!(counts(&game, QUEST), expected);
        assert_eq!(pending_turnin(&game), pending.then_some(QUEST));
        assert_eq!(game.state().npc_quests.unwrap().pending_turnin_actor, pending.then_some(9_000_000_053));
        let (at, _) = shipped().giver(CHARACTER, 9_000_000_053).unwrap();
        let before = coins(&game);
        for now in [1000, 2000] {
            npc_quest_chain::send(&mut game, &at, &quest_end_reply(QUEST), now);
        }
        assert_eq!(coins(&game), before + if pending { 5 } else { 0 });
        assert_eq!(quest_status(&game, QUEST), if pending { QuestStatus::Completed } else { status });
    }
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
        if quest == GUEST_QUEST {
            assert_eq!((row.id, actor), (587, 100_000_004_059));
            assert_eq!(counts(&self.game, quest), [1, 0, 0, 0, 0], "Squee sent us to the cart");
            self.game.update_npc_visibility(&self.at).unwrap();
            assert!(self.game.npc_table().unwrap().visible().contains(&actor));
        }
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
        if quest == GUEST_QUEST {
            assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0]);
            assert_eq!(&card[35..39], &1_i32.to_le_bytes(), "in-world timed game");
        }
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
            if let Some([a, b]) = stage.gate {
                step = self.contact(std::array::from_fn(|i| (a[i] + b[i]) * 0.5));
                continue;
            }
            match stage.kind {
                Kind::Return if quest == GUEST_QUEST => {
                    let (at, squee) = shipped().giver(CHARACTER, SQUEE).unwrap();
                    self.at = at;
                    step = self.send(npc_interact(squee)).unwrap();
                    assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0], "not the post-game Talk");
                }
                Kind::Use if quest == GUEST_QUEST => {
                    let target = step.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                        .find(|a| a.model_id == 946).expect("Squee sets up the fireworks crate");
                    self.at.position = target.position[..3].try_into().unwrap();
                    let clicked = self.send(npc_interact(target.actor_id)).unwrap();
                    assert!(!clicked.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
                    assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0], "a click cannot light it");
                    assert_eq!(coins(&self.game), before);

                    let light = encode_client_request_start_ability(1, 1, Target::Guid(target.actor_id));
                    let mut abandoned = Client::new(self.game.clone(), self.at.clone());
                    abandoned.now = self.now;
                    assert!(abandoned.send(npc_quest_chain::quest_abandon(quest)).unwrap().changed);
                    let stale = abandoned.send(light.clone()).unwrap();
                    assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
                    assert_eq!(coins(&abandoned.game), before);
                    step = self.send(light).unwrap();
                }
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
                    if quest == GUEST_QUEST {
                        // Leave the two competing thieves alone. Six contacts at 510 ms
                        // each beat their four-second head start timer.
                        targets.retain(|a| a.model_id == 1291 && a.name_string_id == 7616);
                        assert_eq!(targets.len(), 6);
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
                        self.now += 500;
                        step = self.send(npc_interact(object.actor_id)).unwrap();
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
        if quest == GUEST_QUEST {
            assert_eq!(counts(&self.game, quest), [1, 1, 1, 0, 0], "go back to Squee");
            assert_eq!(&bundle[45..49], &0_u32.to_le_bytes(), "no stars for the game");
            self.at = start;
            let replay = self.send(npc_interact(actor)).unwrap();
            assert!(!replay.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])
                || p.starts_with(&[39, 0, 16])), "the cart is closed after a win");
            let stale = self.send(npc_select(actor, choice)).unwrap();
            assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
            assert_eq!(coins(&self.game), before + pay);
        }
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
