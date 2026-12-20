//! Bordon Cloo's handoff to Chef Jarvie. The active journal at ukTXIyG6EKI
//! 338 s shows two harvest goals, not the six Cooking with Cloo dishes.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;
#[path = "support/quest_records.rs"]
mod quest_records;

use quest_records::shipped_quest;

#[test]
fn cloo_offers_the_six_dish_cooking_quest_once() {
    assert!(shipped_quest(3_050_020).enabled);
    let harvest = shipped_quest(3_050_021);
    assert!(harvest.enabled);
    for (step, resource) in harvest.objectives.iter().zip([2875, 2887]) {
        assert_eq!(step["kind"], "gather_resource");
        assert_eq!(step["resource_id"], resource);
        assert_eq!(step["quantity"], 9);
    }
    assert_eq!(harvest.objectives[2]["npc_id"], 9_000_000_044_u64);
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
    let gated = [
        (
            3_000_031,
            3_000_030,
            "Find Guard Glibbin, Forbi and Nibbs have no NPC row; Verbi is an unplaced anchor",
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
    // The Medic entry chain now exercises Operation: Revival between the exam and House Call.
}
