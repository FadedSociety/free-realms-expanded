//! Private packet-driven integration; this is not an actual-client playthrough.
use osfr_tools::{
    encounter::director::{self, entrances::Table},
    gameplay::Gameplay,
    gateway::Gateway,
    opening::{JOB_CENTER, JobCenterDialogue, OpeningEngine, OpeningTrigger},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};
#[path = "common/adventurer.rs"]
mod adventurer;
#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/cooking_movie.rs"]
mod cooking_movie;
#[path = "common/field_battle_fixture.rs"]
mod battle;
#[path = "common/forging_movie.rs"]
mod forging_movie;
#[path = "common/smelting_movie.rs"]
mod smelting_movie;

fn wrap(inner: &[u8]) -> Vec<u8> {
    let mut p = vec![5, 0, 1];
    p.extend((inner.len() as u32).to_le_bytes());
    p.extend(inner);
    p
}
fn login(gateway: &mut Gateway, now: &mut u64) {
    let mut p = 1u16.to_le_bytes().to_vec();
    for (i, s) in ["local-private-test", "1.910.1.530630", ""]
        .iter()
        .enumerate()
    {
        p.extend((s.len() as u32).to_le_bytes());
        p.extend(s.as_bytes());
        if i == 0 {
            p.extend(1u64.to_le_bytes());
        }
    }
    gateway.handle_at(&p, *now).unwrap();
    ready(gateway, now);
}
fn ready(gateway: &mut Gateway, now: &mut u64) {
    gateway
        .handle_at(&wrap(&13u16.to_le_bytes()), *now)
        .unwrap();
    gateway
        .handle_at(&wrap(&10u16.to_le_bytes()), *now)
        .unwrap();
}
fn move_to(g: &mut Gateway, p: [f32; 3], now: &mut u64) {
    battle::walk(g, 1, p, now);
}
fn select(g: &mut Gateway, id: i32, now: &mut u64) {
    let mut p = vec![26, 0, 13, 0];
    p.extend(id.to_le_bytes());
    *now += 800;
    let selected = g.handle_at(&wrap(&p), *now).unwrap();
    assert_eq!(g.gameplay().unwrap().active_profile(), Some(id), "{}", battle::chat_text(&selected));
}
fn interact(g: &mut Gateway, guid: u64, choice: i32, now: &mut u64) {
    let mut p = vec![26, 0, 10, 0];
    p.extend(guid.to_le_bytes());
    p.extend(choice.to_le_bytes());
    *now += 800;
    g.handle_at(&wrap(&p), *now).unwrap();
}
fn story_talk(g: &mut Gateway, opening: &OpeningEngine, guid: u64, now: &mut u64) {
    battle::send(g, &battle::interact(guid), *now);
    interact(g, guid, 1, now);
    let mut reply = |packet: Vec<u8>| {
        *now += 800;
        battle::send(g, &packet, *now);
    };
    match opening.job_center_dialogue(guid) {
        Some(JobCenterDialogue::Offer) => reply(battle::quest_reply(JOB_CENTER, true)),
        Some(JobCenterDialogue::Talk(lines)) => {
            for _ in lines {
                reply(battle::dialogue_choice(1));
            }
        }
        Some(JobCenterDialogue::TurnIn) => reply(battle::quest_end_reply(JOB_CENTER)),
        None => {}
    }
}

fn engine(g: &Gateway, content: &Path) -> OpeningEngine {
    let game = g.gameplay().unwrap();
    let mut engine = OpeningEngine::load(content, game.state().opening).unwrap();
    // Saved progress has no GUIDs. Target the same bodies the gateway spawned.
    if let Some(world) = game.npc_table() {
        osfr_tools::opening_world::share_world_npcs(&mut engine, world);
    }
    engine
}
fn restart(g: Gateway, reference: &Path, content: &Path, now: &mut u64) -> Gateway {
    let snapshot = g.snapshot();
    let saved = serde_json::to_vec(&snapshot).unwrap();
    let snapshot: osfr_tools::game_store::Snapshot = serde_json::from_slice(&saved).unwrap();
    let mut fresh =
        Gateway::load_gameplay(reference, snapshot.character, content, snapshot.gameplay).unwrap();
    assert!(!fresh.set_identity(adventurer::identity(content)).unwrap());
    login(&mut fresh, now);
    fresh
}
fn kill(g: &mut Gateway, guid: u64, pos: [f32; 3], now: &mut u64) {
    move_to(g, pos, now);
    battle::send(g, &battle::interact(guid), *now);
    for _ in 0..100 {
        let state = g.snapshot().gameplay.unwrap().encounter.unwrap();
        let active = state.active.expect("opening combat takes place in an instance");
        if active.enemies.iter().find(|e| e.guid == guid).unwrap().health == 0 {
            return;
        }
        // Actual native key1 request: bar category1, slot0, entity target self.
        let attack = [
            vec![36, 0, 10, 0],
            1_i32.to_le_bytes().to_vec(),
            0_i32.to_le_bytes().to_vec(),
            0_i32.to_le_bytes().to_vec(),
            1_u64.to_le_bytes().to_vec(),
        ]
        .concat();
        *now += 800;
        g.handle_at(&wrap(&attack), *now).unwrap();
    }
    panic!("enemy did not die");
}

#[test]
#[ignore = "requires private opening/reference content; packet simulation is not native playthrough proof"]
fn private_all_opening_actions_dungeon_return_and_restarts() {
    let reference = PathBuf::from(std::env::var_os("OSFR_GATEWAY_REFERENCE").unwrap());
    let original = PathBuf::from(std::env::var_os("OSFR_OPENING_REFERENCE").unwrap());
    let scratch = battle::Fixture::new();
    let content = scratch.root.join("story");
    content_copy::copy_with_fights(&original, &content);
    content_copy::hard_link_or_copy(
        &battle::content_dir().with_file_name("release").join("item-table.json"),
        &content.join("item-table.json"),
    );
    let encounters: Value =
        serde_json::from_slice(&fs::read(content.join("encounters.json")).unwrap()).unwrap();
    let doors = Table::load(&battle::content_dir()).unwrap().unwrap();
    let initial =
        Gameplay::initial_character(&content, Gateway::reference_state(&reference).unwrap())
            .unwrap();
    let mut g = Gateway::load_gameplay(&reference, initial, &content, None).unwrap();
    // The private kit is Brawler-only. Creation equips Adventurer before login.
    assert_eq!(g.snapshot().gameplay.unwrap().inventory.items.len(), 7);
    assert!(g.set_identity(adventurer::identity(&content)).unwrap());
    let mut now = 0;
    login(&mut g, &mut now);
    assert_eq!(
        g.snapshot()
            .gameplay
            .as_ref()
            .unwrap()
            .inventory
            .items
            .len(),
        10
    );
    // A valid-looking remote entrance cannot accept a quest or zone the player.
    let guide = engine(&g, &content).actors()[0].clone();
    let mut remote = guide.position;
    remote[0] += 40.0;
    move_to(&mut g, remote, &mut now);
    let before = g.snapshot();
    interact(&mut g, guide.guid, 1, &mut now);
    assert_eq!(g.snapshot(), before);
    for _ in 0..engine(&g, &content).stages().len() {
        let e = engine(&g, &content);
        let stage = e.active_stage().unwrap().clone();
        let giver = e
            .actors()
            .iter()
            .find(|a| a.guid == stage.giver_guid)
            .unwrap()
            .clone();
        move_to(&mut g, giver.position, &mut now);
        story_talk(&mut g, &e, giver.guid, &mut now);
        // The restart discarded Bartle's chained offer. A new Talk must reopen it.
        if stage.id == 910012 {
            assert!(!engine(&g, &content).state().stages[&stage.id].accepted);
            now += 800;
            battle::send(&mut g, &battle::quest_reply(stage.id, true), now);
        }
        for _ in 0..200 {
            let e = engine(&g, &content);
            let progress = &e.state().stages[&stage.id];
            if progress.completed {
                break;
            }
            if g.snapshot()
                .gameplay
                .as_ref()
                .unwrap()
                .encounter
                .as_ref()
                .unwrap()
                .active
                .is_some()
            {
                ready(&mut g, &mut now);
                select(&mut g, 43, &mut now);
                let dungeon = &encounters["dungeons"][0];
                for enemy in dungeon["enemies"].as_array().unwrap() {
                    let pos: [f32; 3] = serde_json::from_value(enemy["position"].clone()).unwrap();
                    kill(&mut g, enemy["guid"].as_u64().unwrap(), pos, &mut now);
                }
                assert_eq!(
                    serde_json::to_value(
                        &g.snapshot()
                            .gameplay
                            .as_ref()
                            .unwrap()
                            .encounter
                            .as_ref()
                            .unwrap()
                            .active
                            .as_ref()
                            .unwrap()
                            .phase
                    )
                    .unwrap(),
                    "won"
                );
                let coins = g.snapshot().gameplay.as_ref().unwrap().inventory.coins;
                g = restart(g, &reference, &content, &mut now);
                assert_eq!(
                    g.snapshot().gameplay.as_ref().unwrap().inventory.coins,
                    coins
                );
                g.handle_at(&wrap(&[26, 0, 42, 0]), now).unwrap();
                assert_eq!(g.state().zone_id, 0);
                ready(&mut g, &mut now);
                let farm = e
                    .actors()
                    .iter()
                    .find(|a| a.guid == stage.turnin_guid)
                    .unwrap();
                let mut arrival = farm.position;
                arrival[0] += 3.0;
                assert_eq!(g.state().position, arrival);
                let coins = g.snapshot().gameplay.as_ref().unwrap().inventory.coins;
                // A saved old return point can use the same nearby story guide;
                // remote interaction cannot invoke the magic door.
                move_to(&mut g, [0.0; 3], &mut now);
                let before = g.snapshot();
                interact(&mut g, giver.guid, 1, &mut now);
                assert_eq!(g.snapshot(), before);
                move_to(&mut g, giver.position, &mut now);
                interact(&mut g, giver.guid, 1, &mut now);
                assert_eq!(g.state().position, arrival);
                assert_eq!(
                    g.snapshot().gameplay.as_ref().unwrap().inventory.coins,
                    coins
                );
                ready(&mut g, &mut now);
                continue;
            }
            let pending = stage
                .objectives
                .iter()
                .zip(&progress.counts)
                .find(|(goal, count)| **count < goal.required);
            let Some((goal, _)) = pending else {
                let actor = e
                    .actors()
                    .iter()
                    .find(|a| a.guid == stage.turnin_guid)
                    .unwrap();
                move_to(&mut g, actor.position, &mut now);
                story_talk(&mut g, &e, actor.guid, &mut now);
                if stage.id == 910011 {
                    assert!(!engine(&g, &content).state().stages[&stage.id].rewarded);
                    now += 800;
                    battle::send(&mut g, &battle::quest_end_reply(stage.id), now);
                }
                continue;
            };
            match goal.trigger {
                OpeningTrigger::Talk { actor_guid } | OpeningTrigger::Interact { actor_guid } => {
                    let actor = e.actors().iter().find(|a| a.guid == actor_guid).unwrap();
                    if let Some(id) = actor.required_profile {
                        select(&mut g, id, &mut now);
                    }
                    move_to(&mut g, actor.position, &mut now);
                    story_talk(&mut g, &e, actor.guid, &mut now);
                    if stage.id == 910012 {
                        assert_eq!(engine(&g, &content).state().stages[&stage.id].counts, [1, 0]);
                        now += 800;
                        battle::send(&mut g, &battle::quest_end_reply(stage.id), now);
                    }
                }
                OpeningTrigger::Gather { .. } | OpeningTrigger::Craft { .. } => {
                    let target = serde_json::to_value(&goal.trigger).unwrap();
                    let actor = e
                        .actors()
                        .iter()
                        .find(|a| {
                            a.action
                                .as_ref()
                                .is_some_and(|t| serde_json::to_value(t).unwrap() == target)
                        })
                        .unwrap();
                    if let Some(id) = actor.required_profile {
                        select(&mut g, id, &mut now);
                    }
                    move_to(&mut g, actor.position, &mut now);
                    // The second stew uses the same plants. Their cooldown survives a restart.
                    if let Some((_, _, _, until)) = g.gameplay().unwrap().npc_table()
                        .and_then(|world| world.dressing(actor.guid))
                        && until != 0
                    {
                        now = now.max(until);
                        g.tick_at(now).unwrap();
                    }
                    interact(&mut g, actor.guid, 1, &mut now);
                    if matches!(goal.trigger, OpeningTrigger::Craft { recipe_id: 2001 })
                        && g.snapshot()
                            .gameplay
                            .as_ref()
                            .unwrap()
                            .cooking
                            .as_ref()
                            .is_some_and(|s| s.active.is_some())
                    {
                        cooking_movie::play(&mut g, now);
                    }
                    if matches!(goal.trigger, OpeningTrigger::Craft { recipe_id: 2002 })
                        && g.snapshot()
                            .gameplay
                            .as_ref()
                            .unwrap()
                            .smelting
                            .as_ref()
                            .is_some_and(|s| s.active.is_some())
                    {
                        smelting_movie::play(&mut g, now);
                    }
                    if matches!(goal.trigger, OpeningTrigger::Craft { recipe_id: 2003 })
                        && g.snapshot()
                            .gameplay
                            .as_ref()
                            .unwrap()
                            .forging
                            .as_ref()
                            .is_some_and(|s| s.active.is_some())
                    {
                        forging_movie::play(&mut g, now);
                    }
                }
                OpeningTrigger::Visit { position, .. } => move_to(&mut g, position, &mut now),
                OpeningTrigger::ClassSelected { profile_id } => {
                    select(&mut g, profile_id, &mut now)
                }
                OpeningTrigger::CosmeticEquipped { definition_id } => {
                    let state = g.snapshot().gameplay.unwrap();
                    let item = state
                        .inventory
                        .items
                        .iter()
                        .find(|i| i.definition_id == definition_id)
                        .unwrap();
                    let inventory: Value =
                        serde_json::from_slice(&fs::read(content.join("inventory.json")).unwrap())
                            .unwrap();
                    let def = inventory["definitions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|d| d["id"] == definition_id)
                        .unwrap();
                    let mut p = vec![42, 0, 3, 0];
                    p.extend(item.id.to_le_bytes());
                    p.extend(state.profiles.unwrap().active.to_le_bytes());
                    p.extend((def["slot"].as_i64().unwrap() as i32).to_le_bytes());
                    g.handle_at(&wrap(&p), now).unwrap();
                }
                OpeningTrigger::Defeat { definition_id } => {
                    let state = g.snapshot().gameplay.unwrap().encounter.unwrap();
                    let target = encounters["world_enemies"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|a| {
                            a["definition_id"] == definition_id
                                && state
                                    .world_enemies
                                    .iter()
                                    .any(|s| s.guid == a["guid"].as_u64().unwrap() && s.health > 0)
                        })
                        .expect("uncredited quest enemy exhausted");
                    // Authored doors replace legacy outdoor targets for saved story stages.
                    let door = doors.entrances.iter().find(|row| row.replaces_stage == Some(stage.id));
                    let (guid, position) = if let Some(row) = door {
                        assert_eq!(state.world_stage, 0, "no duplicate outdoor enemy");
                        (row.guid, row.at)
                    } else {
                        (target["guid"].as_u64().unwrap(), serde_json::from_value(target["position"].clone()).unwrap())
                    };
                    move_to(&mut g, position, &mut now);
                    let card = battle::send(&mut g, &battle::interact(guid), now);
                    let details = battle::details(&card).expect("the opening actor offers a battle");
                    assert_eq!(
                        engine(&g, &content).state().stages[&stage.id].counts,
                        progress.counts
                    );
                    now += 100;
                    assert!(battle::send(&mut g, &battle::go(details), now).began_zoning);
                    ready(&mut g, &mut now);
                    if let Some(door) = door {
                        let fight = director::load_dir(&battle::content_dir()).unwrap().into_iter()
                            .find(|f| Some(f.id) == door.fight).unwrap();
                        let boss = fight.roster.iter().position(|slot| slot.boss).unwrap();
                        kill(&mut g, fight.guid(Some(boss)), fight.roster[boss].spot, &mut now);
                        let after = engine(&g, &content);
                        let saved = &after.state().stages[&stage.id];
                        assert_eq!(saved.counts, [1]);
                        assert!(!saved.rewarded, "only the turn-in pays");
                        // The exit arms after a tick away from the door.
                        now += 100;
                        g.tick_at(now).unwrap();
                        move_to(&mut g, fight.exit_spot(), &mut now);
                        now += 100;
                        let arrived = g.tick_at(now).unwrap();
                        if fight.place.exit_requires_use {
                            assert_eq!(battle::won_flag(&arrived.replies), None);
                            now += 500;
                            let used = battle::send(&mut g, &battle::interact(fight.guid(None)), now);
                            assert_eq!(battle::won_flag(&used.replies), Some(1));
                        }
                    } else {
                        while let Some((enemy, at, _)) = battle::active_enemy(&g) {
                            kill(&mut g, enemy, at, &mut now);
                        }
                    }
                    now += 100;
                    assert!(battle::send(&mut g, &[26, 0, 42, 0], now).began_zoning);
                    ready(&mut g, &mut now);
                    assert_eq!(g.state().zone_id, 0);
                }
                OpeningTrigger::DungeonCompleted { .. } => {
                    move_to(&mut g, giver.position, &mut now);
                    interact(&mut g, giver.guid, 1, &mut now);
                }
                OpeningTrigger::AbilityUsed { ability_id } => {
                    assert_eq!(ability_id, 442283);
                    now += 800;
                    battle::send(&mut g, &battle::melee(1), now);
                    assert_eq!(engine(&g, &content).state().stages[&JOB_CENTER].counts[5], 1);
                }
            }
        }
        assert!(
            engine(&g, &content).state().stages[&stage.id].completed,
            "stage {} did not finish",
            stage.id
        );
        g = restart(g, &reference, &content, &mut now);
    }
    // Close the loop before comparing saves. The last-to-first leg also crosses
    // a warpstone and collection pickup that the walk from Sunspark misses.
    let discoveries = engine(&g, &content).discoveries().to_vec();
    let circuit = |g: &mut Gateway, now: &mut u64| {
        for d in discoveries.iter().chain(discoveries.first()) {
            move_to(g, d.position, now);
        }
    };
    circuit(&mut g, &mut now);
    assert!(engine(&g, &content).complete());
    let before = g.snapshot();
    circuit(&mut g, &mut now);
    assert_eq!(before.gameplay, g.snapshot().gameplay);
}
