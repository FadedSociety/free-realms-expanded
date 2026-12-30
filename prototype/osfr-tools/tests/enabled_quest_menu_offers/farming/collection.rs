use super::*;
use npc_quest_chain::{
    dialogue_body, dialogue_closed, dialogue_line, objective_activated, objective_complete,
    objective_update, removed, shipped_nodes,
};
use osfr_tools::npc_interaction::decode_coin_merchant_list_165_10;

pub(super) const WUG: u64 = 9_500_000_475;
const LANDON: u64 = 9_500_000_037;

fn talk(run: &mut FarmRun, actor: u64) -> Outcome {
    let menu = run.click(actor);
    run.send(npc_select(actor, menu_option(&menu, TALK_LABEL)))
}

fn quantity(run: &FarmRun, index: usize) -> u32 {
    let goal = &shipped().records[&run.id].objectives[index];
    goal["quantity"].as_u64().unwrap().try_into().unwrap()
}

fn pick_once(run: &mut FarmRun, guid: u64, position: [f32; 3]) -> Outcome {
    run.pose(position);
    run.client.game.update_npc_visibility(&run.client.at).unwrap();
    let taken = run.click(guid);
    assert!(removed(&taken, guid), "{}: pick did not hide {guid}", run.id);
    let stale = run.click(guid);
    assert!(!stale.changed && !removed(&stale, guid), "reused {guid}");
    taken
}

// Identify the live plant by its client name, independently of the item it drops.
// Patches and full-size plants can yield different amounts on a single click.
pub(super) fn wild_pick(run: &mut FarmRun, plant: i32, sample: i32) -> (Outcome, u32) {
    let world = run.client.game.npc_table().unwrap();
    let (guid, position) = world
        .drawn_spawns()
        .filter(|(zone, spawn)| *zone == 0 && spawn.name_string_id == plant)
        .find_map(|(_, spawn)| Some((spawn.actor_id, world.actor_position(spawn.actor_id)?)))
        .unwrap_or_else(|| panic!("{}: no fresh plant for sample {sample}", run.id));
    pick_sample(run, guid, position, sample)
}

fn pick_sample(run: &mut FarmRun, guid: u64, position: [f32; 3], sample: i32) -> (Outcome, u32) {
    let before = run.held(sample);
    let taken = pick_once(run, guid, position);
    let amount = run.held(sample) - before;
    assert!(matches!(amount, 1 | 3), "{guid} yielded {amount} of {sample}");
    let mut receipts = taken.replies.iter().filter(|p| {
        p.starts_with(&[50, 0, 1, 1]) && p.len() == 114 && p[40..48] == guid.to_le_bytes()
    });
    let receipt = receipts.next().expect("wild plant sample receipt");
    assert!(receipts.next().is_none(), "extra pickup for {guid}");
    assert_eq!(receipt[48..56], run.client.at.guid.to_le_bytes());
    assert_eq!(receipt[85..89], amount.to_le_bytes());
    assert_eq!(receipt[89..93], sample.to_le_bytes());
    assert!(run.client.game.inventory_state().items.iter().any(|item| {
        item.definition_id == sample && receipt[106..110] == item.id.to_le_bytes()
    }));
    assert!(!taken.nearby.contains(receipt));
    (taken, amount)
}



fn gather(run: &mut FarmRun, objective: u32, plant: i32, sample: i32, pin: Option<&Outcome>) -> Outcome {
    // Only collect from actors actually sent at the Atlas landing. Other
    // species have no dedicated patch; their full-size plants pay three.
    let patch = match sample {
        38_734 => Some(135_i32), 38_735 => Some(134), 38_736 => Some(136), _ => None,
    };
    let arrival = patch.map(|point| {
        run.client.now += 6_000;
        let mut out = run.send([&[90, 0][..], &point.to_le_bytes()].concat());
        let to = out.relocation.take().expect("patch accessible without stone discovery");
        if let Some(tracked) = pin {
            use osfr_tools::quest_journal::Pin;
            let expected = Pin::encode(Some(&Pin {
                quest_id: run.id, objective_id: objective, guid: 0, zone_id: 0, position: to.position,
            }));
            assert!(tracked.replies.contains(&expected), "missing patch pin {point}");
        }
        run.client.at.position = to.position;
        run.client.at.rotation = to.rotation;
        out
    });
    let mut plants = arrival.as_ref().into_iter().flat_map(spawns).filter(|s| s.name_string_id == plant);
    let index = objective as usize - 1;
    let required = quantity(run, index);
    let mut expected = run.progress();
    assert_eq!(expected[index], 0, "{sample} credited before gathering");
    loop {
        let (taken, amount) = if arrival.is_some() {
            let actor = plants.next().expect("not enough plants at the indicated patch");
            let [x, y, z, _] = actor.position;
            let result = pick_sample(run, actor.actor_id, [x, y, z], sample);
            assert_eq!(result.1, 1);
            result
        } else {
            wild_pick(run, plant, sample)
        };
        expected[index] = (expected[index] + amount).min(required);
        assert!(objective_update(&taken, run.id, objective, expected[index]));
        assert_eq!(objective_complete(&taken, run.id, objective), expected[index] == required);
        assert_eq!(run.progress(), expected, "wrong counter for sample {sample}");
        if expected[index] == required { return taken; }
    }
}

#[test]
fn my_cousin_wug_returns_to_chug_with_spiralmint_and_bumbleberry() {
    let mut run = FarmRun::begin(3_960_005, &[]);
    let lesson = wug_lesson(&mut run);
    let next = gather(&mut run, 4, 434_044, 38_734, Some(&lesson));
    let done = gather(&mut run, 5, 434_025, 38_735, Some(&next));
    assert!(done.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    run.finish();
}

pub(super) fn wug_and_samples(run: &mut FarmRun) {
    let lesson = wug_lesson(run);
    gather(run, 5, 434_025, 38_735, None); // reverse order still counts
    gather(run, 4, 434_044, 38_734, Some(&lesson));
}

fn wug_lesson(run: &mut FarmRun) -> Outcome {
    assert!(objective_activated(&run.accepted, run.id, 1));
    run.visit(WUG);
    let wug = shipped().giver(CHARACTER, WUG).unwrap().1;
    assert_eq!(dialogue_body(&talk(run, wug)), 436_188);
    assert_eq!(run.progress(), [1, 0, 0, 0, 0, 0]);
    let selected = run.track();
    assert!(selected.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1])
        && p[12..16] == 2_u32.to_le_bytes() && p[16..24] == wug.to_le_bytes()));

    let menu = run.click(wug);
    let open = run.send(npc_select(wug, menu_option(&menu, 30139)));
    let list = open.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let shop = decode_coin_merchant_list_165_10(list).unwrap();
    assert!(!shop.entries.iter().any(|entry| entry.item_id == 910_380 || entry.item_id == 910_350),
        "Wug must not stock vending-machine rewards");
    run.send(vec![165, 0, 8, 0]);
    let before = run.held(78_660);
    run.send(gateway_vendor::coin_buy_packet(wug, shop.fields[0], 78_660, 1));
    assert_eq!(run.held(78_660), before + 1);
    assert_eq!(run.progress(), [1, 1, 0, 0, 0, 0]);

    let lesson = talk(run, wug);
    assert!(objective_activated(&lesson, run.id, 4));
    assert!(objective_activated(&lesson, run.id, 5));
    let mut line = &lesson;
    let mut answer;
    for (text, choice) in [(436_189, 0), (434_651, 1), (434_656, 0), (434_655, 0)] {
        let (body, rows) = dialogue_line(&line.replies);
        assert_eq!(body, text);
        answer = run.send(dialogue_choice(rows[choice][0] as i32));
        line = &answer;
    }
    assert!(dialogue_closed(&line.replies));
    assert_eq!(run.progress(), [1, 1, 1, 0, 0, 0]);
    lesson
}

#[test]
fn chug_gives_the_shade_hint_only_when_snowberry_harvest_is_accepted() {
    let id = 3_960_010;
    let mut run = FarmRun::begin(id, &[]);
    let hint = osfr_tools::chat::string_say(CHUG, 434783);
    assert_eq!(run.accepted.replies.iter().filter(|p| **p == hint).count(), 1);
    assert!(!run.send(quest_reply(id, true)).replies.contains(&hint));

    assert!(run.send(npc_quest_chain::quest_abandon(id)).changed);
    run.client.walk(CHUG, Some(id)).unwrap();
    let decline = run.send(quest_reply(id, false));
    assert!(decline.changed);
    assert!(!decline.replies.contains(&hint));
    assert!(!run.send(quest_reply(id, true)).replies.contains(&hint));
}

#[test]
fn snowberry_harvest_counts_snowberry_samples_not_other_wild_plants() {
    let mut run = FarmRun::begin(3_960_010, &[]);
    assert!(objective_activated(&run.accepted, run.id, 1));
    run.visit(WUG);
    wild_pick(&mut run, 434_044, 38_734); // Bumbleberry is a valid pick, not a Snowberry.
    assert_eq!(run.progress(), [0, 0]);
    gather(&mut run, 1, 434_141, 38_737, None);
    run.finish();
}

#[test]
fn fresh_ingredients_returns_moonbean_wildroot_and_bumbleberry_to_reginald() {
    ingredients(&mut FarmRun::begin(3_960_101, &[]));
}

pub(super) fn ingredients(run: &mut FarmRun) {
    for objective in 1..=3 {
        assert!(objective_activated(&run.accepted, run.id, objective));
    }
    run.visit(WUG);
    let selected = run.track();
    gather(run, 3, 434_507, 38_747, None); // Moonbean
    let next = gather(run, 1, 434_044, 38_734, Some(&selected));
    let done = gather(run, 2, 434_545, 38_736, Some(&next));
    assert!(done.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    run.finish();
}

#[test]
fn he_told_you_so_collects_three_distinct_herbs_for_landon() {
    herbs(&mut FarmRun::begin(3_960_108, &[]));
}

pub(super) fn herbs(run: &mut FarmRun) {
    assert!(objective_activated(&run.accepted, run.id, 1));
    run.visit(LANDON);
    let landon = shipped().giver(CHARACTER, LANDON).unwrap().1;
    let instructions = talk(run, landon);
    assert_eq!(dialogue_body(&instructions), 435_834);
    let mut expected = [1, 0, 0, 0, 0];
    assert_eq!(run.progress(), expected);
    let nodes = shipped_nodes();
    for (objective, kind) in [
        (4, "quest-blossom-q3960108"),
        (2, "quest-strangleroot-q3960108"),
        (3, "quest-bogwart-q3960108"),
    ] {
        assert!(objective_activated(&instructions, run.id, objective));
        let index = objective as usize - 1;
        let required = quantity(run, index);
        let sites = nodes.actors().filter(|n| nodes.pickup_kind(n.guid) == Some(kind));
        for node in sites.take(required as usize) {
            let picked = pick_once(run, node.guid, node.position);
            expected[index] += 1;
            assert!(objective_update(&picked, run.id, objective, expected[index]));
            assert_eq!(run.progress(), expected, "wrong counter for {kind}");
            if expected[index] == required {
                assert!(objective_complete(&picked, run.id, objective));
            }
        }
        assert_eq!(expected[index], required, "not enough usable {kind} sites");
    }
    run.finish();
}
