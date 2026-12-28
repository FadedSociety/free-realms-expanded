#[path = "support/mining_quest_chain.rs"]
mod mining_quest_chain;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/scratch.rs"]
mod scratch;

use mining_quest_chain::{type8_frame, type8_payload, word};
use osfr_tools::{mail_sorting, mining::Type8Phase};
use serde_json::{Value, json};
use std::{fs, path::Path};

/// With four objectives met at 79,000 points and a best chain of nine, the client
/// showed Goals 1/3 and Bonus Goals 3/2. Its two totals come from the offer flags.
#[test]
fn wugachug_groups_secondary_and_elite_with_their_score_counters() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mut game = mail_sorting::load(&root, None).unwrap();
    let offer = game.begin_game(Some(378), mail_sorting::POSTMAN_PROFILE_ID).unwrap();
    let info = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
    let preview = 40 + 2 * 69;
    let goals = preview + 69 + 38 * word(info, preview + 61) as usize;
    assert_eq!(word(info, goals), 5);
    let mut tally = [(0, 0); 2];
    for (i, completed) in [true, true, false, true, true].into_iter().enumerate() {
        let row = goals + 4 + i * 103;
        let category = word(info, row + 99);
        assert_eq!(category, [1, 2, 4, 4, 5][i]);
        tally[usize::from(info[row + 12])].1 += 1;
        tally[usize::from(category >= 2)].0 += i32::from(completed);
    }
    assert_eq!(tally, [(1, 1), (3, 4)]);
}

/// Shrouded Glade's nine-tile bonus includes a lock. ServerGrid.doMatch3 scores and
/// times the full chain, but only the eight removed tiles go into the mailbag.
#[test]
fn glade_chain_at_the_deadline_earns_time_and_unlock_progress_but_not_a_win() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let bytes = fs::read(root.join(mail_sorting::CONTENT_FILE)).unwrap();
    let mut file: Value = serde_json::from_slice(&bytes).unwrap();
    let width = file["spec"]["width"].as_u64().unwrap() as usize;
    let glade = file["games"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| g["game_id"] == 380)
        .unwrap();
    let tile = glade["goals"][0]["value"].as_i64().unwrap();
    // Fix just one chain on the town's board, not the RNG or the rest of the game.
    for x in 2..=10 {
        glade["shape"][7 * width + x] = json!(-tile);
    }
    glade["shape"][7 * width + 3] = json!(-tile - 100);
    let scratch = scratch::Scratch::new("glade-mail");
    let path = scratch.path().join(mail_sorting::CONTENT_FILE);
    fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
    let mut game = mail_sorting::load(scratch.path(), None).unwrap();
    game.begin_game(Some(380), mail_sorting::POSTMAN_PROFILE_ID).unwrap();
    let id = game.state().active.as_ref().unwrap().instance_id;
    game.handle(&type8_frame(5, id)).unwrap();
    let movie = |msg| type8_payload(id, msg);
    for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
        game.handle(&movie(msg)).unwrap();
    }
    let duration = game.spec().duration_seconds;
    game.tick(duration * 1000 - 1).unwrap();
    let chain = movie("OnChainMsg\t2,7,3,7,4,7,5,7,6,7,7,7,8,7,9,7,10,7,");
    let action = game.handle(&chain).unwrap();
    let run = game.state().active.as_ref().unwrap();
    assert_eq!(run.collected[0], 8);
    assert_eq!((run.score, run.remaining_ms), (1_600, 18_001));
    for family in [47, 45] {
        assert!(
            action.replies.iter().any(|p| p.starts_with(&[family, 0, 3]) && word(p, 3) == 3),
            "chain bonus"
        );
        assert!(
            action.replies.iter().any(|p| {
                p.starts_with(&[family, 0, 2]) && word(p, 3) == 5 && word(p, 7) == 1
            }),
            "one unlock"
        );
    }
    game.tick(18_000).unwrap();
    assert_eq!(game.state().active.as_ref().unwrap().phase, Type8Phase::Playing);
    game.tick(1).unwrap();
    assert_eq!(game.state().active.as_ref().unwrap().phase, Type8Phase::Lost);
    game.handle(&movie("FRServer_ScoreSet\t999999")).unwrap();
    let result = game.handle(&movie("FRServer_GameOver")).unwrap();
    let over = result.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
    assert_eq!(over[15], 0);
    assert_eq!((word(over, 20), word(over, 24)), (duration + 18, 1_600));
    assert_eq!(game.state().completed, 0);
}

#[test]
fn later_mail_timeout_keeps_the_primary_but_only_a_full_replay_earns_all_levels() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let bytes = fs::read(root.join(mail_sorting::CONTENT_FILE)).unwrap();
    let mut file: Value = serde_json::from_slice(&bytes).unwrap();
    let width = file["spec"]["width"].as_u64().unwrap() as usize;
    let seaside = file["games"].as_array_mut().unwrap().iter_mut()
        .find(|g| g["game_id"] == 377).unwrap();
    let levels = seaside["objectives"][3]["target"].as_u64().unwrap();
    assert!(levels > 1, "the first and all-level goals must be distinct");
    // One chain clears each board. Keep the town's real two level goals.
    let tile = seaside["goals"][0]["value"].as_i64().unwrap();
    for goal in seaside["goals"].as_array_mut().unwrap() {
        goal["quota"] = json!(if goal["value"] == tile { 3 } else { 0 });
    }
    for x in 3..=5 {
        seaside["shape"][5 * width + x] = json!(-tile);
    }
    let scratch = scratch::Scratch::new("seaside-mail");
    let path = scratch.path().join(mail_sorting::CONTENT_FILE);
    fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
    let mut game = mail_sorting::load(scratch.path(), None).unwrap();
    game.begin_game(Some(377), mail_sorting::POSTMAN_PROFILE_ID).unwrap();
    let first_seconds = game.spec().duration_seconds;
    for timeout in [true, false] {
        if !timeout {
            game.begin(mail_sorting::POSTMAN_PROFILE_ID).unwrap();
        }
        let id = game.state().active.as_ref().unwrap().instance_id;
        let movie = |text: &str| type8_payload(id, text);
        game.handle(&type8_frame(5, id)).unwrap();
        for text in ["OnConnectMsg", "OnStartGameMsg\t0"] {
            game.handle(&movie(text)).unwrap();
        }
        let mut cleared = 0;
        for level in 1..=levels {
            game.handle(&movie("OnStartLevelMsg\t0")).unwrap();
            let run = game.state().active.as_ref().unwrap();
            assert!(run.collected.iter().all(|&n| n == 0));
            if level == 1 {
                assert_eq!(run.remaining_ms, first_seconds * 1000, "reset on replay");
            } else {
                assert!(run.remaining_ms > first_seconds * 1000, "later lock allowance");
            }
            let expired = timeout && level == 2;
            let stop = if expired {
                game.tick(run.remaining_ms).unwrap()
            } else {
                cleared += 1;
                game.handle(&movie("OnChainMsg\t3,5,4,5,5,5,")).unwrap()
            };
            let checked = |goal: u32| stop.replies.iter().any(|p| {
                p.starts_with(&[47, 0, 3]) && word(p, 3) == goal
            });
            assert_eq!(checked(1), level == 1);
            assert_eq!(checked(4), !expired && level == levels);
            let won = game.handle(&movie("OnNextLevelMsg")).unwrap();
            assert_eq!(won.completed, expired || level == levels);
            assert!(!game.handle(&movie("OnNextLevelMsg")).unwrap().completed);
            if won.completed {
                break;
            }
            // GameClient.BeginLevel waits for this reply before it sends StartLevel.
            let next = movie(&format!("OnNextLevelMsg\t{}\t0\t0", level + 1));
            assert!(won.replies.iter().any(|p| {
                p.starts_with(&[39, 0, 14]) && p[15..] == next[15..]
            }));
            assert_eq!(game.state().active.as_ref().unwrap().phase, Type8Phase::LevelOffered);
        }
        let result = game.handle(&movie("FRServer_GameOver")).unwrap();
        let over = result.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
        assert_eq!(over[15], 1);
        assert_eq!(word(over, 24), 400 * cleared);
        game.handle(&movie("FRServer_GameClose")).unwrap();
    }
    assert_eq!(game.state().completed, 2);
}
