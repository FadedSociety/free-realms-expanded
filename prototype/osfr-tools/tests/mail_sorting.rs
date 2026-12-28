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
