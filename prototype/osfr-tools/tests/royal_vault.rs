//! The March 2014 Games list omits the Royal Vault. Gulsh's late greeting describes
//! the overgrown entrance; the nearby quest prop is not a paid round's chest.
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use field_battle_fixture::{decode_list, portal_play};
use npc_quest_chain::{
    CHARACTER, character_at, content_dir, content_position, dialogue_body, interact, said, saved,
    send, talk,
};
use osfr_tools::gameplay::{Gameplay, Outcome};
use std::path::Path;

const GULSH: u64 = 9_500_000_492;
const CHEST: u64 = 9_500_001_012;

fn no_entry(out: &Outcome) {
    assert!(out.zoning.is_none() && out.scene_zoning.is_none());
    assert!(out.granted_items.is_empty());
    assert!(!out.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
}

#[test]
fn retired_vault_cannot_be_started_or_looted_by_replaying_cave_actions() {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let gulsh = character_at(0, content_position("sanctuary.json", GULSH));
    let chest = character_at(0, content_position("sanctuary.json", CHEST));
    let mut game = Gameplay::load(&release, None).unwrap();
    game.bind_npc_quest_catalogue(&content_dir(), CHARACTER).unwrap();
    let before = game.state().inventory;

    let refresh = send(&mut game, &gulsh, &[167, 0, 1, 4], 1_000);
    let games = refresh.replies.iter()
        .find(|p| p.starts_with(&[167, 0, 1, 1, 2, 0, 0, 0]))
        .expect("the Games window received its minigame list");
    let rows = decode_list(games);
    assert!(rows.iter().any(|r| r.category == 18));
    assert!(!rows.iter().any(|r| matches!(r.name, 116_419 | 116_738)));

    let greeting = talk(&mut game, &gulsh, GULSH, 2_000);
    assert_eq!(dialogue_body(&greeting), 435_364);
    no_entry(&greeting);

    for now in [3_000, 70_000] {
        // Probe both raw game numbers and the comparison server's synthetic Play IDs.
        // Neither is evidence for a live 2014 activity ID.
        for id in [1027, 1028, 2_000_001_027, 2_000_001_028] {
            let out = send(&mut game, &gulsh, &portal_play(id), now);
            assert!(said(&out, "not available"), "unexpected admission for {id}");
            no_entry(&out);
        }
        for time in [now + 1_000, now + 1_001] {
            let out = interact(&mut game, &chest, CHEST, time);
            assert!(out.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
            no_entry(&out);
            assert_eq!(game.state().inventory, before);
        }
        if now == 3_000 {
            let restored = serde_json::from_slice(&saved(&game)).unwrap();
            game = Gameplay::load(&release, Some(restored)).unwrap();
            game.bind_npc_quest_catalogue(&content_dir(), CHARACTER).unwrap();
            assert_eq!(game.state().inventory, before);
        }
    }
}
