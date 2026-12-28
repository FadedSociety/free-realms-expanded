//! Dig sites have one board. The public hunt has five, with different shapes and bins.
use super::*;
use osfr_tools::artifact_hunt::{self, ADVENTURER_PROFILE_ID as HUNT};

#[test]
fn dig_orders_count_levels_and_bowls_only_on_their_own_boards() {
    let fixture = fixture();
    fixture.copy_content(artifact_hunt::CONTENT_FILE);
    fixture.copy_content("minigame_rewards.json");
    check_records(fixture, "artifact", dig);
}

#[test]
fn card_duelist_unlocks_each_named_dig_on_the_same_save() {
    let fixture = fixture().with_bulk_quests();
    for file in [
        artifact_hunt::CONTENT_FILE,
        osfr_tools::card_game::CONTENT_FILE,
        "minigame_rewards.json",
        "quest_nodes.json",
    ] {
        fixture.copy_content(file);
    }
    let book = shipped();
    let nodes = std::cell::OnceCell::new();
    let game = npc_quest_chain::zone_player_unlocked(&fixture, CHARACTER, 120, &[1, 120]);
    let mut client = Client::new(game, book.giver(CHARACTER, 9_000_000_082).unwrap().0);
    // The last four duels and Tyrone's dig share a giver. Wellington must
    // unlock from the paid dig, not the earlier duel or an abandoned offer.
    for id in [3040031, 3952471, 3952472, 3040035, 3040037, 3040038, 3952686, 3952640, 3040041] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, id);
    }
    for id in [3040035, 3952640, 3040041] {
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
    }
}

#[test]
fn certified_treasure_hunter_pays_for_either_hunt_on_a_fresh_character() {
    const QUEST: u32 = 3_954_033;
    let fixture = fixture().with_bulk_quests();
    fixture.copy_content(artifact_hunt::CONTENT_FILE);
    fixture.copy_content("minigame_rewards.json");
    fixture.copy_content("world_challenges.json");
    let book = shipped();
    let quest = &book.records[&QUEST];
    let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
    book.visit_layers(&fixture, &[QUEST], true, |base, _| {
        for (index, hunt) in [57, 1038].into_iter().enumerate() {
            assert_eq!(quest.objectives[0]["alternatives"][index]["minigame_id"], hunt);
            let mut client = Client::new(base.clone(), at.clone());
            play_route(&mut client, quest, giver, &std::cell::OnceCell::new(), index as u32 + 1);
            let loaded = fixture.reload_serialized(&client.game);
            assert_eq!(quest_status(&loaded, QUEST), QuestStatus::Completed);
            assert_eq!(count_definition(loaded.inventory_state(), 9055), 1, "Camp Robbie Shorts");
            let wallet = npc_quest_chain::coins(&loaded);
            assert_eq!(wallet, npc_quest_chain::coins(&client.game));
            println!("saved quest {QUEST} run 1: 2 objectives, balance {wallet}, camp hunt {hunt}");
        }
    });
}

// Native 062309Z: the same Wild Tiles press failed after both normal falls and
// a Destruction refill. These targets are the visible stars, not engine picks.
#[test]
fn dig_powerups_draw_survivors_before_new_tiles() {
    let board = board_for(681, 1);
    for (id, moves, pressed, stars) in [
        (57_000_002, &[
            "OnChainMsg\t7,5,7,6,8,6,8,7,7,7,6,7,5,7,",
            "OnChainMsg\t12,5,12,6,12,7,12,8,12,9,12,10,12,11,11,11,",
            "OnChainMsg\t2,3,2,4,2,5,2,6,3,6,3,7,",
        ][..], (5, 5), [(12, 3), (2, 7), (3, 2)]),
        (57_000_005, &["OnActionMsg\t952\t1,3,9,7,8,6,1,5,5,5,11,9,"][..],
            (1, 2), [(11, 9), (1, 9), (10, 5)]),
    ] {
        let state = mining::Type8State { next_instance_id: id, ..Default::default() };
        let mut engine = artifact_hunt::load(&content_dir(), Some(state)).unwrap();
        engine.begin_game(Some(681), HUNT).unwrap();
        engine.handle(&type8_frame(5, id)).unwrap();
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"].into_iter().chain(moves.iter().copied()) {
            engine.handle(&type8_payload(id, msg)).unwrap();
            if let Some(idle) = board.idle(engine.state().active.as_ref().unwrap()) {
                engine.handle(&type8_payload(id, &idle)).unwrap();
            }
        }
        let press = |targets: [(usize, usize); 3]| {
            let mut msg = format!("OnActionMsg\t951\t{},{},", pressed.0, pressed.1);
            for (x, y) in targets {
                msg.push_str(&format!("{x},{y},"));
            }
            type8_payload(id, &msg)
        };
        let before = engine.state().clone();
        let mut forged = stars;
        forged.swap(0, 1);
        assert!(engine.handle(&press(forged)).is_err());
        assert_eq!(engine.state(), &before);
        engine.handle(&press(stars)).unwrap();
        let run = engine.state().active.as_ref().unwrap();
        for (x, y) in [pressed].into_iter().chain(stars) {
            assert_eq!(run.board[y * board.spec.width + x], mining::TILE_WILDCARD);
        }
        assert_eq!(run.random_queue, before.active.unwrap().random_queue[3..]);
    }
}

fn board_for(game: i32, level: usize) -> Board {
    static HUNT_DATA: LazyLock<Value> = LazyLock::new(|| {
        read_json(&content_dir().join(artifact_hunt::CONTENT_FILE))
    });
    static BOARDS: LazyLock<BTreeMap<i32, Type8BoardSpec>> = LazyLock::new(|| {
        let engine = artifact_hunt::load(&content_dir(), None).unwrap();
        engine.games().map(|(i, spec)| (i, spec.clone())).collect()
    });
    let mut spec = BOARDS[&game].clone();
    if level > 1 {
        let levels = HUNT_DATA["levels"].as_array().unwrap();
        let current = &levels[level - 2];
        spec.selectable = serde_json::from_value(current["selectable"].clone()).unwrap();
        spec.goals = serde_json::from_value(current["goals"].clone()).unwrap();
        if let Some(shape) = levels[..level - 1].iter().rev().find_map(|l| l.get("shape")) {
            spec.shape = serde_json::from_value(shape.clone()).unwrap();
        }
    }
    let powers = HUNT_DATA["powerup_definitions"].as_array().unwrap().iter()
        .map(|p| (p["value"].as_u64().unwrap() as u16, p["power"].as_u64().unwrap() as usize))
        .collect();
    Board { row: None, job: HUNT, spec, powers }
}

impl Client {
    // Play the Games row with Howl of Hunger active. Branch at the same real chain to
    // distinguish a timer loss from each cancellation path and a failed verification.
    fn partial_hunt(&mut self, quest: u32) {
        let board = board_for(57, 1);
        let bowl = board.spec.goals.iter().position(|g| g.value == 407).unwrap();
        self.send([&[167, 0, 1, 2][..], &413u32.to_le_bytes(), &[0; 4]].concat()).unwrap();
        let id = self.run(HUNT).instance_id;
        let movie = |text: &str| type8_payload(id, text);
        self.send(type8_frame(5, id)).unwrap();
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
            self.send(movie(msg)).unwrap();
        }
        let mut run = self.run(HUNT);
        // Selectables at the lip still require a chain; a fall cannot collect them.
        let width = board.spec.width;
        let lip = run.board.iter().enumerate().position(|(i, v)| {
            board.spec.selectable.contains(v) && board.spec.shape.get(i + width) == Some(&4)
        }).unwrap();
        let fall = format!("OnLevelEventMsg\t50\t{}\t{}", lip % width, lip / width);
        assert!(self.send(movie(&fall)).is_err());
        assert_eq!(self.run(HUNT), run);
        for _ in 0..500 {
            if run.collected[bowl] != 0 {
                break;
            }
            if let Some(idle) = board.idle(&run) {
                self.send(movie(&idle)).unwrap();
            }
            self.send(movie(&board.action(&run, None, false))).unwrap();
            run = self.run(HUNT);
        }
        let earned = run.collected[bowl];
        assert!((1..10).contains(&earned));
        assert_eq!(counts(&self.game, quest)[0], 0);
        let profiles = self.game.state().profiles;
        let mismatch = format!("OnVerifyMsg\t{},{},999,", lip % width, lip / width);
        for packet in [
            type8_frame(6, id),
            movie("FRServer_GameClose"),
            vec![26, 0, 42, 0],
            movie(&mismatch),
        ]
        {
            let mut cancelled = self.game.clone();
            cancelled.handle_in_world(&packet, &self.at, self.now + 1).unwrap();
            assert!(cancelled.state().artifact_hunt.unwrap().active.is_none());
            cancelled.tick(&self.at, self.now + u64::from(run.remaining_ms)).unwrap();
            assert_eq!(counts(&cancelled, quest)[0], 0);
            assert_eq!(cancelled.state().profiles, profiles);
        }
        self.now += u64::from(run.remaining_ms);
        self.game.tick(&self.at, self.now).unwrap();
        assert_eq!(self.run(HUNT).phase, Type8Phase::Lost);
        assert_eq!(counts(&self.game, quest)[0], earned);
        for msg in ["FRServer_GameWon\t999999", "OnNextLevelMsg", "FRServer_GameOver", "FRServer_GameOver"] {
            self.send(movie(msg)).unwrap();
        }
        assert_eq!(counts(&self.game, quest)[0], earned);
        assert_eq!(self.game.state().profiles, profiles);
        assert_eq!(self.game.state().artifact_hunt.unwrap().completed, 0);
    }

    pub(in super::super) fn dig(&mut self, q: &RawQuest, index: usize) {
        let goal = &q.objectives[index];
        if goal["artifact_count"] == "best_level" {
            // The preceding Start and this counter belong to the very same run.
            assert_eq!(counts(&self.game, q.id)[index], 3);
            return;
        }
        let game = goal["alternatives"].get(0).unwrap_or(goal)["minigame_id"].as_i64().unwrap() as i32;
        if q.id == 3955846 {
            let mut games = Client::new(self.game.clone(), self.at.clone());
            games.now = self.now;
            games.partial_hunt(q.id);
        }
        let request = match q.id {
            3953274 | 3955846 | 3958524 => {
                let guid = 100_000_001_469;
                let world = NpcVisibility::load(&content_dir()).unwrap();
                self.at = character_at_for(CHARACTER, 0, world.actor_position(guid).unwrap());
                npc_interact(guid)
            }
            3953370 | 3954033 => [&[167, 0, 1, 2][..], &413u32.to_le_bytes(), &[0; 4]].concat(),
            _ => {
                let sites = artifact_hunt::load_dig_sites(&content_dir()).unwrap();
                let site = sites.iter().find(|s| s.game_id == game as u32
                    && q.objectives[index - 1]["npc_id"] == s.npc_id).unwrap();
                let (at, actor) = shipped().giver(CHARACTER, site.npc_id).unwrap();
                self.at = at;
                let menu = self.send(npc_interact(actor)).unwrap();
                assert!(menu.replies.iter().filter(|p| p.starts_with(&[26, 0, 9, 0]))
                    .all(|p| npc_quest_chain::menu_option_opt(p, TALK_LABEL).is_none()));
                let choice = npc_select(actor, menu_option(&menu, site.name_id));
                let mut abandoned = Client::new(self.game.clone(), self.at.clone());
                abandoned.now = self.now;
                assert!(abandoned.send(npc_quest_chain::quest_abandon(q.id)).unwrap().changed);
                let stale = abandoned.send(choice.clone()).unwrap();
                assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
                assert!(abandoned.game.state().artifact_hunt.unwrap().active.is_none());
                let public = abandoned.send(npc_interact(actor)).unwrap();
                assert!(public.replies.iter().any(|p| p.starts_with(&[39, 0, 16])
                    && p[11..15] == artifact_hunt::GAME_ID.to_le_bytes()));
                choice
            }
        };
        let job = npc_quest_chain::active_job(&self.game);
        let before_xp = npc_quest_chain::profile_xp(&self.game, job);
        let before_coins = npc_quest_chain::coins(&self.game);
        let offer = self.send(request).unwrap();
        if matches!(game, 681..=683) {
            assert_eq!(counts(&self.game, q.id)[index - 1], 1);
            assert!(!offer.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
        }
        assert!(offer.replies.iter().any(|p| p.starts_with(&[39, 0, 16]) && p[11..15] == game.to_le_bytes()),
            "quest {}: no game {game} offer", q.id);
        let id = self.run(HUNT).instance_id;
        self.send(type8_frame(5, id)).unwrap();
        let movie = |msg| type8_payload(id, msg);
        self.send(movie("OnConnectMsg")).unwrap();
        assert_eq!(counts(&self.game, q.id)[index], 0);
        self.send(movie("OnStartGameMsg")).unwrap();
        let levels = match q.id { 3953370 => 3, _ if game == 57 => 5, _ => 1 };
        for level in 1..=levels {
            let board = board_for(game, level);
            self.send(movie("OnStartLevelMsg")).unwrap();
            let mut run = self.run(HUNT);
            if q.id == 3955846 && level == 2 {
                // A timed-out bonus level settles only the earned primary and its bowls.
                let mut timeout = Client::new(self.game.clone(), self.at.clone());
                timeout.now = self.now + u64::from(run.remaining_ms);
                timeout.game.tick(&timeout.at, timeout.now).unwrap();
                assert_eq!(timeout.run(HUNT).phase, Type8Phase::LevelComplete);
                assert_eq!(counts(&timeout.game, q.id)[index], 0);
                timeout.send(movie("OnNextLevelMsg")).unwrap();
                assert_eq!(counts(&timeout.game, q.id)[index], 10);
                assert_eq!(timeout.run(HUNT).phase, Type8Phase::Won);
            }
            for _ in 0..500 {
                if run.phase == Type8Phase::LevelComplete { break; }
                assert_eq!(run.phase, Type8Phase::Playing);
                if let Some(idle) = board.idle(&run) {
                    self.send(type8_payload(id, &idle)).unwrap();
                }
                self.send(type8_payload(id, &board.action(&run, None, false))).unwrap();
                run = self.run(HUNT);
                let progress = counts(&self.game, q.id);
                let cleared = u32::from(run.phase == Type8Phase::LevelComplete);
                match q.id {
                    3955846 => assert_eq!(progress[index], 0, "bowls settle only on a normal end"),
                    3953274 | 3958524 => assert_eq!(progress[index], level as u32 - 1 + cleared),
                    3953370 => {
                        assert_eq!(progress[index], 1);
                        assert_eq!(progress[index + 1], level as u32 - 1 + cleared);
                    }
                    _ => assert_eq!(progress[index], 0, "the site needs a finished run"),
                }
            }
            assert_eq!(run.phase, Type8Phase::LevelComplete);
            println!("quest {}: dig {game} level {level}, bins {:?}", q.id, run.collected);
            let earned = counts(&self.game, q.id);
            self.send(movie("FRServer_ScoreSet\t999999")).unwrap();
            assert_eq!(counts(&self.game, q.id), earned);
            if q.id == 3955846 && level == 1 {
                let mut quit = self.game.clone();
                quit.handle_in_world(&type8_frame(6, id), &self.at, self.now + 1).unwrap();
                assert_eq!(counts(&quit, q.id)[index], 0, "cancel discards banked bowls");
            }
            if game == 57 && level == levels && level < 5 {
                self.send(type8_frame(6, id)).unwrap();
                assert_eq!(counts(&self.game, q.id), earned, "leaving cannot credit another level");
                return;
            }
            self.send(movie("OnNextLevelMsg")).unwrap();
        }
        let results = self.send(movie("FRServer_GameOver")).unwrap();
        let wheel = results.replies.iter().find(|p| p.starts_with(&[39, 0, 45])).expect("dig wheel");
        let wheel_coins = u32::from_le_bytes(wheel[16..20].try_into().unwrap());
        self.send(vec![26, 0, 42, 0]).unwrap();
        assert_eq!(npc_quest_chain::coins(&self.game), before_coins + 2 + wheel_coins);
        assert_eq!(npc_quest_chain::profile_xp(&self.game, job), before_xp + 303);
        assert_eq!(counts(&self.game, q.id)[index], goal["count"].as_u64().unwrap() as u32);
    }
}
