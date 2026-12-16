//! Sanctuary round 2. The six dishes in the older Learning to Crave the Flave entry
//! already run as Cooking with Cloo. Exercise their purchased patterns at the station
//! (`crafting_stations_route`) rather than offering the same six objectives twice.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;

use quest_records::shipped_quest;

#[test]
fn cloo_offers_the_six_dish_cooking_quest_once() {
    assert!(shipped_quest(3_050_020).enabled);
    assert!(!shipped_quest(3_050_021).enabled, "older six-dish entry");
    let cloo = shipped_quest(3_050_033);
    assert!(cloo.enabled, "Cooking with Cloo");
    let dishes: Vec<_> = cloo.objectives.iter()
        .filter_map(|objective| objective["recipe_id"].as_u64())
        .collect();
    assert_eq!(dishes, [43, 46, 50, 51, 56, 59]);
}

/// Rows the matched list calls wireable that stay disabled, each with the blocker named.
/// A disabled prerequisite is checked from the shipped records, so the row is looked at
/// again the day its prerequisite is enabled.
#[test]
fn the_other_rows_stay_off_behind_their_blocker() {
    // (quest, prerequisite that is itself disabled, why the row is not wired)
    let gated: [(u32, u32, &str); 2] = [
        (
            3_000_031,
            3_000_030,
            "Find Guard Glibbin, Forbi and Nibbs have no NPC row; Verbi is an unplaced anchor",
        ),
        (
            3_090_025,
            3_090_024,
            "Darvon's Descent is an unplaced anchor and the shock-paddle box has no item",
        ),
    ];
    for (id, prerequisite, why) in gated {
        assert!(
            !shipped_quest(id).enabled,
            "{id} ({why}) is enabled: re-check the row"
        );
        assert!(
            !shipped_quest(prerequisite).enabled,
            "{id}: prerequisite {prerequisite} is now enabled, so the row can be reached; {why}"
        );
    }
    // Combat quests wave 2: Warrior: Knocking Some Sense In (3150012) went live over the combat
    // engine (open-world Thugawugs and the Thugamug battle 12340), and Take Care of That Ankle
    // (3150013, one talk) with it.
    for id in [3_150_012, 3_150_013] {
        assert!(shipped_quest(id).enabled, "{id} went live in combat quests wave 2");
    }
    // L1209: Failure is Not an Option is reachable (Bearer of Bad News 3000045 went live) but its
    // second step is "Enter Briarheart Palace and speak with Darkthorne" (90930). The wiki puts her
    // on the throne inside the palace (FR_Place:Briarheart_Palace, "who rules from within"); our
    // Darkthorne 9000000067 stands at ground level outside it, 10 m from Captain Chugug.
    assert!(shipped_quest(3_000_045).enabled, "Bearer of Bad News went live in L1209");
    assert!(!shipped_quest(3_000_046).enabled, "Darkthorne in Briarheart Palace: re-check the row");
    // Medic: Operation: Revival is reachable (prerequisite 3090001 is on) but has no mechanic:
    // reviving twelve wounded bixies is a counted ability use the server cannot count yet.
    let revival = shipped_quest(3_090_002);
    assert!(!revival.enabled, "revive the bixies: re-check the row");
    assert!(shipped_quest(3_090_001).enabled);
}
