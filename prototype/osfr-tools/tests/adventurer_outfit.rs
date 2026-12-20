//! The Adventurer has no starter kit in `profiles.json`: it wears the creation clothes
//! `apply_identity` gives it once. A save whose Adventurer lost them could never switch back,
//! since the client's `ProcessProfileSwap` (`00bfb620`) needs Chest and Legs on every job (native
//! run 2026-11-07: the HUD job arrow stuck on "missing a required Chest or Legs item").
use osfr_tools::gameplay::Gameplay;
use std::path::PathBuf;

fn release() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release")
}

#[path = "common/adventurer.rs"]
mod adventurer;

fn select(game: &mut Gameplay, job: i32) -> Vec<Vec<u8>> {
    let mut request = vec![26, 0, 13, 0];
    request.extend(job.to_le_bytes());
    game.handle(&request, 1, [0.0; 3], 0).unwrap().replies
}

fn says(replies: &[Vec<u8>], text: &str) -> bool {
    replies.iter().any(|reply| String::from_utf8_lossy(reply).contains(text))
}

#[test]
fn a_bare_adventurer_is_dressed_in_its_creation_clothes_on_the_way_back() {
    let identity = adventurer::identity(&release());
    let mut game = Gameplay::load(&release(), None).unwrap();
    assert!(game.apply_identity(&identity).unwrap());
    assert_eq!(game.active_profile(), Some(1));
    select(&mut game, 43);
    assert_eq!(game.active_profile(), Some(43), "the first switch away");

    // An older save: the Adventurer's outfit is empty.
    let mut state = game.state();
    for row in state.inventory.equipment.iter_mut().filter(|row| row.profile_id == 1) {
        row.item_id = 0;
    }
    let mut game = Gameplay::load(&release(), Some(state)).unwrap();
    assert!(!game.apply_identity(&identity).unwrap(), "the identity is already applied");

    let replies = select(&mut game, 1);
    assert!(
        !says(&replies, "missing a required Chest or Legs"),
        "the switch back was refused"
    );
    assert_eq!(game.active_profile(), Some(1), "back in the Adventurer");
    let state = game.state();
    for slot in [3, 4] {
        let row = state
            .inventory
            .equipment
            .iter()
            .find(|row| row.profile_id == 1 && row.slot == slot && row.item_id != 0)
            .unwrap_or_else(|| panic!("the Adventurer wears nothing in slot {slot}"));
        let item = state.inventory.items.iter().find(|item| item.id == row.item_id).unwrap();
        assert_eq!(item.definition_id, [199, 76504][slot as usize - 3]);
    }
    // The owned creation clothes are worn again, not granted twice.
    assert_eq!(
        state.inventory.items.iter().filter(|item| item.definition_id == 199).count(),
        1
    );
}
