use super::*;
use npc_quest_chain::removed;
use osfr_tools::housing_native::FixtureUpdate;

fn timer(run: &mut FarmRun, crop: &NpcSpawn) -> f32 {
    let mut hover = vec![188, 0, 5, 0];
    hover.extend(crop.actor_id.to_le_bytes());
    let tip = run.send(hover);
    f32::from_bits(word(response(&tip, 188, 21), 24))
}

fn cast(run: &mut FarmRun, actor: &NpcSpawn, slot: u32) {
    let start = run.use_actor(actor);
    assert_eq!(word(response(&start, 36, 3), 24), 3_900_000 + slot);
}

// Resume ordinary growing crops, not Chug's private lesson actors. The
// definition and clock stay fixed so no new random attack affects the test.
fn infest(housing: &mut HousingServiceState, property: i32, attacks: &[(&str, u8)]) {
    let lot = housing.lots.iter_mut().find(|l| l.property_id == property).unwrap();
    let mut saved = serde_json::to_value(&lot.farm).unwrap();
    for (obj, &(trouble, damage)) in saved["objects"].as_object_mut().unwrap().values_mut()
        .filter(|o| o["kind"] == "Weed").zip(attacks) {
        obj["kind"] = serde_json::json!({"Growing": {
            "seed": BERRY, "planted": 100, "watered": 101, "damage": damage,
            "next_check": 201, "fertilized": false, "trouble": trouble
        }});
    }
    lot.farm = serde_json::from_value(saved).unwrap();
}

fn statuses(run: &mut FarmRun, actor: &NpcSpawn) -> Vec<(u32, u32)> {
    let mut hover = vec![188, 0, 5, 0];
    hover.extend(actor.actor_id.to_le_bytes());
    let out = run.send(hover);
    let tip = response(&out, 188, 21);
    (0..word(tip, 28) as usize).map(|n| (word(tip, 32 + n * 8), word(tip, 36 + n * 8))).collect()
}

pub(super) fn assert_exit(out: &Outcome, actor: &NpcSpawn) {
    let delay = match actor.model_id {
        3692 | 3693 => 3000,
        3694 | 3695 => 2634,
        3821 => 2667,
        1962 | 271 => 0, // housing toad and swarm have no farming despawn
        id => panic!("unexpected pest model {id}"),
    };
    let mut exits = out.replies.iter().filter(|p| p.starts_with(&[35, 0, 3, 0])
        && p[6..14] == actor.actor_id.to_le_bytes());
    let exit = exits.next().expect("missing farm animal removal");
    assert!(exits.next().is_none());
    if delay == 0 {
        assert_eq!(&exit[4..6], &[0, 0], "no animation or fade for an instant exit");
        return;
    }
    assert_eq!(&exit[4..6], &[1, 0]);
    assert_eq!(exit[14], 1);
    assert_eq!(word(exit, 15), delay);
    assert_eq!(&exit[19..27], &[0; 8], "no combat burst");
    assert!(word(exit, 27) > 0, "an animated exit needs a positive fade");
}

fn join_farm(r: &FarmRun) -> (Gameplay, CharacterState, Outcome) {
    let owner = &r.client.game;
    let lot = owner.own_house_lot(owner.visiting_house().unwrap()).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(lot.lot_guid.to_le_bytes());
    enter.extend([0; 5]);
    let mut at = character_at_for(CHARACTER + 1, 0, [0.; 3]);
    let mut guest = r._fixture.game_as(at.guid, None);
    guest.set_event_clock(Some(102_000));
    guest.initialize_world(&at, 0).unwrap();
    assert!(guest.admit_foreign_lot(lot, at.guid));
    let entry = guest.handle_in_world(&enter, &at, 1000).unwrap();
    at.zone_id = entry.scene_zoning.unwrap().id as u32;
    let loaded = guest.initialize_world(&at, 2000).unwrap();
    (guest, at, loaded)
}

#[test]
fn animal_pests_are_shared_but_only_wilds_birds_count_toward_the_flock() {
    let mut r = FarmRun::from_save(3_960_011, &[], |housing| {
        infest(housing, 34, &[("Rabbit", 0), ("Groundhog", 0), ("Pigeon", 0), ("Bird", 0)]);
        infest(housing, 33, &[("Toad", 0), ("Snake", 0), ("Pigeon", 0)]);
    });
    let (mut guest, mut at, loaded) = join_farm(&r);
    assert!(!spawns(&loaded).any(|s| s.name_string_id == 434502));
    for (model, name, icon, credit) in [
        (3694, 435830, 35594, 0), (3695, 435829, 35594, 0),
        (3692, 435831, 35591, 1), (3693, 435832, 35591, 2),
    ] {
        let animal = r.fixture(model);
        assert_eq!(animal.name_string_id, name);
        assert_eq!(statuses(&mut r, &animal), [(icon, name as u32)]);
        assert!(spawns(&loaded).any(|s| s.actor_id == animal.actor_id && s.model_id == model));
        at.position = animal.position[..3].try_into().unwrap();
        let refused = guest.handle_in_world(&npc_interact(animal.actor_id), &at, 3000).unwrap();
        assert!(!refused.changed && !removed(&refused, animal.actor_id));
        cast(&mut r, &animal, 8);
        let done = r.tick(2_000);
        assert_exit(&done, &animal);
        assert!(!spawns(&done).any(|s| s.model_id == 3416), "don't replace healthy soil");
        let mut update = Outcome::default();
        update.replies = guest.visit_update(done.house_broadcast.as_ref().unwrap(), at.guid).unwrap();
        assert_exit(&update, &animal);
        assert_eq!(r.progress(), [credit, 0]);
    }
    r.loaded = r.visit(REGINALD);
    for (model, name, icon) in [(1962, 435779, 35594), (3821, 435780, 35594), (3692, 435831, 35591)] {
        let animal = r.fixture(model);
        assert_eq!(animal.name_string_id, name);
        assert_eq!(statuses(&mut r, &animal), [(icon, name as u32)]);
        cast(&mut r, &animal, 8);
        assert_exit(&r.tick(2000), &animal);
        assert_eq!(r.progress(), [2, 0]);
    }
}

#[test]
fn crop_disease_has_its_own_tier_independent_of_damage_and_yield() {
    let mut r = FarmRun::from_save(3_960_002, &[(15963, 2), (15964, 2), (15967, 1)], |housing| {
        infest(housing, 34, &[("Bugs", 1), ("Locusts", 0), ("Mold", 3), ("Fungus", 2), ("Mold", 4)]);
    });
    let mut crops = Vec::new();
    for (fx, status, icon, damage, tool, charge, slot) in [
        (16752, 16334, 35597, 1, 7, 15963, 7), (16753, 16336, 35597, 0, 7, 15963, 7),
        (16750, 16338, 35350, 3, 9, 15964, 4), (16751, 16340, 35350, 2, 9, 15964, 4),
    ] {
        let actor = spawns(&r.loaded).find(|s| s.composite_effect_id == fx).unwrap();
        let mut expected = vec![];
        if damage > 0 { expected.push((35344, 434883 + 2 * damage)); }
        expected.push((icon, status));
        assert_eq!(statuses(&mut r, &actor), expected);
        let before = r.held(charge);
        r.equip(tool);
        cast(&mut r, &actor, slot);
        r.tick(2_000);
        assert_eq!(r.held(charge), before - 1);
        expected.pop();
        assert_eq!(statuses(&mut r, &actor), expected);
        crops.push((actor, 5 - damage));
    }
    let wilted = spawns(&r.loaded).find(|s| s.composite_effect_id == 16731).unwrap();
    assert_eq!(statuses(&mut r, &wilted), [(35344, 435235), (35344, 434891)]);
    r.equip(3);
    cast(&mut r, &wilted, 17);
    r.tick(2000);
    assert!(statuses(&mut r, &wilted).is_empty());
    crops.push((wilted, 5));
    r.equip(0);
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.game.set_event_clock(Some(401_000));
    r.client.at.zone_id = 0;
    r.loaded = r.visit(CHUG);
    for (actor, yield_count) in crops {
        let before = r.held(38753);
        cast(&mut r, &actor, 1);
        r.tick(2000);
        assert_eq!(r.held(38753), before + yield_count);
    }
}

#[test]
fn a_scare_crossing_maturity_cannot_harvest_or_credit_chug() {
    let mut r = FarmRun::from_save(3_960_006, &[], |h| infest(h, 34, &[("Rabbit", 0)]));
    let rabbit = r.fixture(3694);
    r.client.game.set_event_clock(Some(400_000)); // one second before maturity
    cast(&mut r, &rabbit, 8);
    r.client.game.set_event_clock(Some(401_000));
    let end = r.tick(2_000);
    response(&end, 36, 18);
    assert!(end.granted_items.is_empty() && end.house_broadcast.is_none());
    assert_eq!((r.held(38_753), r.progress()), (0, vec![0, 0, 0]));
    let ripened = r.tick(100);
    assert_exit(&ripened, &rabbit);
    let ripe = spawns(&ripened).find(|s| s.model_id == 3445).unwrap();
    cast(&mut r, &ripe, 1);
    r.tick(2_000);
    assert_eq!((r.held(38_753), r.progress()), (5, vec![1, 0, 0]));
}

fn assert_redrawn(out: &Outcome, actor: u64) {
    let guid = actor.to_le_bytes();
    let mut packets = out.replies.iter();
    let remove = packets.find(|p| p.starts_with(&[35, 0, 3, 0]) && p[6..14] == guid).unwrap();
    assert_eq!(&remove[4..6], &[0, 0], "delayed removal blocks reuse of {actor}");
    assert_eq!(remove.len(), 14);
    assert!(packets.any(|p| p.starts_with(&[35, 0, 2, 0]) && p[4..12] == guid));
}

#[test]
fn withered_beds_offer_the_same_recovery_after_drought_or_a_pest_attack() {
    let mut r = FarmRun::from_save(3_960_006, &[(15967, 1)], |h| {
        infest(h, 33, &[("Toad", 4)]);
    });
    let dry = r.sow(BERRY, 102_000, BED);
    r.equip(0);
    r.client.game.set_event_clock(Some(222_000));
    assert_redrawn(&r.tick(1_000), dry.actor_id);
    let advice = r.use_actor(&dry);
    let tip = response(&advice, 188, 21);
    assert_eq!((word(tip, 28), word(tip, 36)), (1, 435235));
    assert!(!advice.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
    r.loaded = r.visit(REGINALD);
    let damaged = r.fixture(3563);
    assert!(!spawns(&r.loaded).any(|s| s.model_id == 1962));
    let inspect = r.use_actor(&damaged);
    let tip = response(&inspect, 188, 21);
    assert_eq!((word(tip, 28), word(tip, 36), word(tip, 44)), (2, 435235, 434891));
    assert!(!inspect.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
    let help = response(&advice, 15, 3);
    assert_eq!(response(&inspect, 15, 3), help);
    let message = std::str::from_utf8(&help[8..help.len() - 1]).unwrap();
    assert!(message.contains("Miracle Grow") && message.contains("Scythe"));
    r.equip(3);
    cast(&mut r, &damaged, 17);
    let healed = r.tick(2_000);
    assert_redrawn(&healed, damaged.actor_id);
    assert!(spawns(&healed).any(|s| s.actor_id == damaged.actor_id && s.model_id == 3562));
    assert!(statuses(&mut r, &damaged).is_empty());
    assert_eq!(r.held(15967), 0);
    assert!(healed.granted_items.is_empty());
}

#[test]
fn scything_does_not_harvest_or_open_a_vault_and_the_same_bed_can_be_tilled() {
    for (seed, seconds, model) in [(BERRY, 120, 3563), (78_035, 86_400, 3765)] {
        let mut r = FarmRun::from_save(3_960_006, &[(78_035, 1)], |h| {
            for lot in &mut h.lots {
                if let Some(farm) = &mut lot.farm { farm.xp = 70_000; }
            }
        });
        let crop = r.sow(seed, 102_000, BED);
        if seed != BERRY { r.water(&crop); }
        let now = 102_000 + seconds * 1_000;
        r.client.game.set_event_clock(Some(now));
        let ready = r.tick(1_000);
        assert!(spawns(&ready).any(|s| s.actor_id == crop.actor_id && s.model_id == model));
        let (mut guest, mut at, _) = join_farm(&r);
        guest.set_event_clock(Some(now));
        at.position = BED;
        guest.tick(&at, 3000).unwrap();
        let refused = guest.handle_in_world(&npc_interact(crop.actor_id), &at, 3100).unwrap();
        assert!(!removed(&refused, crop.actor_id) && refused.house_broadcast.is_none());
        r.equip(15);
        let visuals = r.client.game.farm_visuals(&r.client.at);
        assert_eq!(visuals.icon.unwrap().image_id, 341);
        assert_eq!(visuals.hand, None, "selection alone does not clear a weapon");
        let before = r.client.game.inventory_state().clone();
        cast(&mut r, &crop, 14);
        r.equip(0);
        assert!(!removed(&r.tick(2_000), crop.actor_id));
        r.equip(15);
        cast(&mut r, &crop, 14);
        let cut = r.tick(2_000);
        let edit = cut.house_broadcast.as_ref().unwrap();
        let seen = Outcome { replies: guest.visit_update(edit, at.guid).unwrap(), ..Outcome::default() };
        let spent = spawns(&cut).find(|s| s.model_id == 3453).unwrap();
        for out in [&cut, &seen] {
            assert!(removed(out, crop.actor_id));
            assert_redrawn(out, spent.actor_id);
            assert_eq!(played(&out.replies, crop.actor_id, 2001), 0);
            assert!(spawns(out).any(|s| s.actor_id == spent.actor_id && s.model_id == 3453));
        }
        assert!(cut.granted_items.is_empty());
        assert_eq!(r.client.game.inventory_state(), &before);
        assert_eq!((farm_xp(&r), r.progress()), (70_000, vec![0, 0, 0]));
        r.client.game = r._fixture.reload_serialized(&r.client.game);
        r.client.at.zone_id = 0;
        r.client.game.set_event_clock(Some(now));
        r.loaded = r.visit(CHUG);
        assert_eq!(r.fixture(3453).actor_id, spent.actor_id);
        assert!(!spawns(&r.loaded).any(|s| s.actor_id == crop.actor_id));
        assert_eq!(r.client.game.inventory_state(), &before);
        r.equip(11);
        let soil = r.held(SOIL);
        let till = r.use_actor(&spent);
        assert_eq!(word(response(&till, 36, 3), 24), 3_900_002);
        let shovel = b"tool_ar_ag_weapon_shovel.adr";
        assert!(!till.replies.iter().any(|p| p.windows(shovel.len()).any(|w| w == shovel)));
        let tilled = r.tick(2_000);
        assert_eq!(r.held(SOIL), soil - 1);
        assert_redrawn(&tilled, spent.actor_id);
        assert!(spawns(&tilled).any(|s| s.actor_id == spent.actor_id && s.model_id == 3416));
    }
}
#[test]
fn watering_that_crosses_the_wither_deadline_keeps_the_charge() {
    let mut r = FarmRun::begin(3_960_004, &[]);
    let crop = r.sow(BERRY, SOWING, BED);
    r.equip(1);
    r.use_actor(&r.fixture(3519));
    r.tick(2_000);
    r.client.game.set_event_clock(Some(SOWING + 119_000));
    cast(&mut r, &crop, 4);
    r.client.game.set_event_clock(Some(SOWING + 120_000));
    let end = r.tick(3_000);
    response(&end, 36, 18);
    assert_eq!(r.held(WATER), 3);
    assert_eq!(r.progress(), [1, 1, 0, 0]);
    let wilted = r.tick(100);
    assert!(spawns(&wilted).any(|s| s.actor_id == crop.actor_id && s.model_id == 3563));
}

#[test]
fn full_bags_leave_ripe_crops_and_vaultberries_for_one_retry_after_reentry() {
    use osfr_tools::inventory::BAG_STACKS;
    for (seed, model, seconds, xp) in [(BERRY, 3445, 300, 30), (78_035, 3765, 86_400, 122)] {
        let mut r = FarmRun::from_save(3_960_006, &[(78_035, 1)], |h| {
            for lot in &mut h.lots {
                if let Some(farm) = &mut lot.farm { farm.xp = 0; }
            }
        });
        let crop = r.sow(seed, SOWING, BED);
        r.water(&crop);
        let mut save = r.client.game.state();
        let mut bag = Inventory::load(r._fixture.path(), Some(save.inventory)).unwrap();
        for _ in bag.state().bag_stacks()..BAG_STACKS {
            bag.grant(0, 60920, 1).unwrap();
        }
        save.inventory = bag.state().clone();
        let now = SOWING + seconds * 1_000;
        r.client.game = r._fixture.game(Some(save));
        r.client.at.zone_id = 0;
        r.client.game.set_event_clock(Some(now));
        r.loaded = r.visit(CHUG);
        let ripe = r.fixture(model);
        assert_eq!(ripe.actor_id, crop.actor_id);
        assert_eq!(r.client.game.inventory_state().bag_stacks(), BAG_STACKS);
        cast(&mut r, &ripe, 1);
        let refused = r.tick(2_000);
        assert!(refused.granted_items.is_empty() && refused.house_broadcast.is_none());
        assert!(!removed(&refused, ripe.actor_id));
        assert_eq!(played(&refused.replies, ripe.actor_id, 2001), 0);
        assert_eq!(r.client.game.inventory_state(), bag.state());
        assert_eq!((farm_xp(&r), r.progress()), (0, vec![0, 0, 0]));

        r.client.game = r._fixture.reload_serialized(&r.client.game);
        r.client.game.set_event_clock(Some(now));
        r.client.at.zone_id = 0;
        r.loaded = r.visit(CHUG);
        assert_eq!(r.fixture(model).actor_id, ripe.actor_id);
        r.place(SOIL, [1395., BED[1], 751.]);
        assert_eq!(r.client.game.inventory_state().bag_stacks(), BAG_STACKS - 1);
        cast(&mut r, &ripe, 1);
        let received = r.tick(2_000);
        assert_eq!(received.granted_items.len(), 1);
        assert_eq!(received.granted_items[0].1, if seed == BERRY { 5 } else { 1 });
        assert_eq!(played(&received.replies, ripe.actor_id, 2001), usize::from(seed == 78_035));
        assert_eq!(farm_xp(&r), xp);
        assert_eq!(r.progress(), [u32::from(seed == BERRY), 0, 0]);
        let paid = r.client.game.inventory_state().clone();
        r.use_actor(&ripe);
        assert!(r.tick(2_000).granted_items.is_empty());
        assert_eq!(r.client.game.inventory_state(), &paid);
        assert_eq!(farm_xp(&r), xp);
    }
}
#[test]
fn a_retired_animal_cannot_harvest_the_ripe_crop_on_a_stale_click() {
    let mut r = FarmRun::from_save(3_960_002, &[], |h| infest(h, 34, &[("Rabbit", 0)]));
    let rabbit = r.fixture(3694);
    r.client.game.set_event_clock(Some(176_000));
    let sprouted = r.tick(1_000);
    assert!(spawns(&sprouted).any(|s| s.model_id == 3562));
    assert!(!removed(&sprouted, rabbit.actor_id));
    assert!(!spawns(&sprouted).any(|s| s.actor_id == rabbit.actor_id));
    r.client.game.set_event_clock(Some(401_000));
    let ripe = r.tick(1_000);
    assert_exit(&ripe, &rabbit);
    assert!(!spawns(&ripe).any(|s| s.actor_id == rabbit.actor_id));
    let crop = spawns(&ripe).find(|s| s.model_id == 3445).unwrap();
    assert!(statuses(&mut r, &crop).is_empty());
    let before = r.held(38753);
    r.use_actor(&rabbit);
    r.tick(2_000);
    assert_eq!(r.held(38753), before);
    cast(&mut r, &crop, 1);
    let harvested = r.tick(2_000);
    assert!(!removed(&harvested, rabbit.actor_id));
    assert_eq!(r.held(38753), before + 5);
}
fn remnant(out: &Outcome, original: &NpcSpawn, model: i32, ms: u32) -> NpcSpawn {
    let mut rows = out.replies.iter();
    let id = original.actor_id.to_le_bytes();
    let clip = rows.find(|p| p.starts_with(&[35, 0, 8, 0]) && p[4..12] == id).unwrap();
    assert_eq!(word(clip, 12), 2801);
    let end = rows.find(|p| p.starts_with(&[35, 0, 3, 0, 1, 0]) && p[6..14] == id).unwrap();
    assert_eq!((end[14], word(end, 15)), (0, ms));
    assert_eq!(&end[19..27], &[0; 8]);
    assert!(word(end, 27) > 0);
    let left = spawns(out).find(|s| s.model_id == model).unwrap();
    assert_eq!(left.position, original.position);
    assert_ne!(left.actor_id, original.actor_id);
    left
}

#[test]
fn both_saws_spend_fuel_only_when_the_cut_finishes_and_leave_matching_stumps() {
    let mut r = FarmRun::begin(3_960_002, &[(15966, 4)]);
    for (npc, trees) in [
        (CHUG, [(3575, 3576, 6), (3573, 3574, 10)]),
        (REGINALD, [(3516, 3517, 6), (3514, 3515, 10)]),
    ] {
        r.loaded = r.visit(npc);
        r.equip(6);
        let large = r.fixture(trees[1].0);
        let denied = r.use_actor(&large);
        assert_eq!(word(response(&denied, 188, 20), 4), 434907);
        for (model, stump, slot) in trees {
            let tree = r.fixture(model);
            let name = match (npc, slot) {
                (CHUG, 6) => 148517,
                (CHUG, 10) => 148518,
                (REGINALD, 6) => 148519,
                (REGINALD, 10) => 148520,
                _ => unreachable!(),
            };
            assert_eq!(tree.name_string_id, name);
            r.equip(10);
            let fuel = r.held(15966);
            let balance = coins(&r.client.game);
            cast(&mut r, &tree, slot);
            r.equip(0);
            let stopped = r.tick(10_000);
            assert!(stopped.house_broadcast.is_none() && !removed(&stopped, tree.actor_id));
            assert_eq!((r.held(15966), coins(&r.client.game)), (fuel, balance));
            r.equip(10);
            cast(&mut r, &tree, slot);
            let cut = r.tick(10_000);
            assert_eq!((r.held(15966), coins(&r.client.game)), (fuel - 1, balance));
            let drop = spawns(&cut).find(|a| matches!(a.model_id, 841 | 151)).unwrap();
            let pickup = r.tick(500);
            if drop.model_id == 841 {
                let receipt = pickup.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
                assert_eq!(coins(&r.client.game), balance + word(receipt, 4));
                assert_eq!(&receipt[40..48], &drop.actor_id.to_le_bytes());
                assert!(removed(&pickup, drop.actor_id));
            } else {
                assert_eq!(coins(&r.client.game), balance);
                assert_eq!(pickup.granted_items.len(), 1);
            }
            let stump = remnant(&cut, &tree, stump, 4000);
            r.equip(4);
            cast(&mut r, &stump, 3);
            assert!(removed(&r.tick(10_000), stump.actor_id));
        }
    }
    let other = spawns(&r.loaded).filter(|a| a.model_id == 3516).nth(1).unwrap();
    r.equip(10);
    let dry = r.use_actor(&other);
    assert_eq!(word(response(&dry, 188, 20), 4), 434898);
}

#[test]
fn selected_mixer_follows_the_move_but_not_a_visit_to_another_farm() {
    let mut r = FarmRun::begin(3_960_007, &[]);
    let mixer = r.fixture(3412);
    let selected = r.track();
    r.check_pin(&selected, 1, &mixer);
    let id = r.loaded.replies.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
        .map(|p| FixtureUpdate::decode(&p[2..]).unwrap().instance)
        .find(|f| f.npc_guid == mixer.actor_id).unwrap().guid;
    let planning = r.send(vec![127, 0, 6, 0, 1]);
    assert!(planning.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    let mut movement = vec![127, 0, 5, 0];
    movement.extend(id.to_le_bytes());
    for n in [1396., BED[1], 751., 1.] { movement.extend(n.to_le_bytes()); }
    movement.extend([0; 40]);
    let moved = r.send(movement);
    let next = spawns(&moved).find(|s| s.model_id == 3412).unwrap();
    assert_ne!(next.position, mixer.position);
    let ready = r.send(vec![127, 0, 6, 0, 0]);
    r.check_pin(&ready, 1, &next);
    let no_pin = |out: &Outcome| !out.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1]));
    assert!(no_pin(&r.tick(500)), "idle tick restarted navigation");

    // Another owner tracking the very same lesson cannot use our mixer.
    let lot = r.client.game.own_house_lot(r.client.game.visiting_house().unwrap()).unwrap();
    let mut at = character_at_for(CHARACTER + 1, 0, [0.; 3]);
    let mut save = r._fixture.game_as(at.guid, None).state();
    npc_quest_chain::seed_quest(&mut save, r.id, QuestStatus::Active, &[0; 4]);
    save.npc_quests.as_mut().unwrap().selected_quest_id = Some(r.id);
    let mut guest = r._fixture.game_as(at.guid, Some(save));
    guest.initialize_world(&at, 0).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(lot.lot_guid.to_le_bytes());
    assert!(guest.admit_foreign_lot(lot, at.guid));
    enter.extend([0; 5]);
    at.zone_id = guest.handle_in_world(&enter, &at, 1000).unwrap().scene_zoning.unwrap().id as u32;
    let arrival = guest.initialize_world(&at, 2000).unwrap();
    assert!(spawns(&arrival).any(|s| s.actor_id == next.actor_id));
    assert!(no_pin(&arrival));
    assert!(no_pin(&r.visit(REGINALD)), "Wilds mixer objective on Briarwood");
    let back = r.visit(CHUG);
    r.check_pin(&back, 1, &next);
    let opened = r.use_actor(&next);
    r.check_pin(&opened, 2, &next);
}
#[test]
fn moving_a_live_sprinkler_waters_only_the_new_square_without_restarting_growth() {
    let mut r = FarmRun::begin(3_960_002, &[(15972, 1), (BERRY, 1)]);
    let left = r.sow(BERRY, SOWING, [1395., BED[1], 751.]);
    let right = r.sow(BERRY, SOWING, [1401., BED[1], 751.]);
    let placed = r.place(15972, [1397., BED[1], 751.]);
    let device = spawns(&placed).find(|s| s.model_id == 3777).unwrap();
    let id = FixtureUpdate::decode(&response(&placed, 127, 40)[2..]).unwrap().instance.guid;
    assert_eq!(device.composite_effect_id, 0);
    assert_eq!(played(&placed.replies, device.actor_id, 2902), 1);
    let (_, _, loaded) = join_farm(&r);
    assert_eq!(played(&loaded.replies, device.actor_id, 2902), 1);
    let off = r.use_actor(&device);
    assert!(spawns(&off).any(|s| s.actor_id == device.actor_id && s.composite_effect_id == 0));
    assert_eq!(played(&off.replies, device.actor_id, 2902), 0);
    assert_eq!(played(&r.use_actor(&device).replies, device.actor_id, 2902), 1);
    assert_eq!((timer(&mut r, &left), timer(&mut r, &right)), (300., -1.));
    r.client.game.set_event_clock(Some(SOWING + 30_000));
    r.send(vec![127, 0, 6, 0, 1]);
    let mut request = vec![127, 0, 5, 0];
    request.extend(id.to_le_bytes());
    for n in [1398., BED[1], 751., 1.] { request.extend(n.to_le_bytes()); }
    request.extend([0; 40]);
    let moved = r.send(request);
    assert!(moved.house_broadcast.is_some());
    r.send(vec![127, 0, 6, 0, 0]);
    assert_eq!((timer(&mut r, &left), timer(&mut r, &right)), (270., 300.));
    assert_eq!((r.held(WATER), r.held(15972)), (0, 0));
}

#[test]
fn placing_a_scarecrow_drives_off_nearby_birds_not_distant_ones() {
    let mut r = FarmRun::from_save(3_960_011, &[(15971, 1)], |housing| {
        let lot = housing.lots.iter_mut().find(|l| l.property_id == 34).unwrap();
        let mut saved = serde_json::to_value(&lot.farm).unwrap();
        for (obj, x) in saved["objects"].as_object_mut().unwrap().values_mut()
            .filter(|o| o["kind"] == "Weed").zip([1395, 1401]) {
            obj["x"] = x.into();
            obj["z"] = 751.into();
            obj["kind"] = serde_json::json!({"Growing": {
                "seed": BERRY, "planted": 100, "watered": 101, "damage": 0,
                "next_check": 201, "fertilized": false, "trouble": "Bird"
            }});
        }
        lot.farm = serde_json::from_value(saved).unwrap();
    });
    let birds = spawns(&r.loaded).filter(|s| s.model_id == 3693).collect::<Vec<_>>();
    assert_eq!(birds.len(), 2);
    let (mut guest, at, _) = join_farm(&r);
    let placed = r.place(15971, [1395., BED[1], 753.]);
    let scarecrow = spawns(&placed).find(|s| s.model_id == 3779).unwrap();
    let seen = guest.visit_update(placed.house_broadcast.as_ref().unwrap(), at.guid).unwrap();
    assert_eq!(played(&placed.replies, scarecrow.actor_id, 3900008), 1);
    assert_eq!(played(&seen, scarecrow.actor_id, 3900008), 1);
    let (_, _, loaded) = join_farm(&r);
    assert_eq!(played(&loaded.replies, scarecrow.actor_id, 3900008), 0);
    for bird in birds {
        assert_eq!(removed(&placed, bird.actor_id), bird.position[0] < 1399.);
    }
    assert_eq!(r.progress(), [1, 0]);
}

fn confirm(r: &mut FarmRun, runway: &NpcSpawn, label: u32) -> Vec<u8> {
    let menu = r.use_actor(runway);
    let row = menu_option(&menu, label);
    let prompt = r.send(npc_select(runway.actor_id, row));
    let (body, rows) = npc_quest_chain::dialogue_line(&prompt.replies);
    assert_eq!(body, label + 1);
    assert_eq!((rows[0][2], rows[1][2]), (8073, 8072));
    dialogue_choice(rows[0][0] as i32)
}

#[test]
fn a_growth_boundary_during_a_farm_edit_is_shown_once_per_viewer_and_bed() {
    let mut r = FarmRun::begin(3_960_002, &[(15968, 1)]);
    let left = r.sow(BERRY, 102_000, [1395., BED[1], 751.]);
    let right = r.sow(BERRY, 102_000, [1401., BED[1], 751.]);
    r.water(&left);
    r.water(&right);
    r.equip(2);
    let (mut early, at, _) = join_farm(&r);
    let mut late = early.clone();
    let check = |out: &Outcome, beds: &[u64]| {
        for actor in [left.actor_id, right.actor_id] {
            let bursts = out.replies.iter().filter(|p| p.starts_with(&[35, 0, 41, 0])
                && p[4..12] == actor.to_le_bytes() && word(p, 16) == 15743).count();
            assert_eq!(bursts, usize::from(beds.contains(&actor)), "growth for {actor}");
        }
    };
    let both = [left.actor_id, right.actor_id];
    cast(&mut r, &left, 7);
    r.client.game.set_event_clock(Some(177_000));
    early.set_event_clock(Some(177_000));
    late.set_event_clock(Some(177_000));
    check(&early.tick(&at, 3000).unwrap(), &both);
    let done = r.tick(10_000);
    check(&done, &both);
    let edit = done.house_broadcast.as_ref().unwrap();
    for (guest, due) in [(&mut early, &[][..]), (&mut late, &both[..])] {
        let seen = Outcome { replies: guest.visit_update(edit, at.guid).unwrap(), ..Outcome::default() };
        check(&seen, due);
        let models = |out: &Outcome, id| spawns(out).filter(|s| s.actor_id == id && s.model_id == 3562).count();
        assert_eq!(models(&seen, left.actor_id), 1);
        assert_eq!(models(&seen, right.actor_id), usize::from(!due.is_empty()));
        let follow = guest.tick(&at, 3100).unwrap();
        check(&follow, &[]);
        assert!(!follow.replies.iter().any(|p| p.starts_with(&[188, 0, 16, 0])));
        // The fertilized bed now grows twice as fast; the other keeps its deadline.
        guest.set_event_clock(Some(215_000));
        check(&guest.tick(&at, 4100).unwrap(), &[left.actor_id]);
        guest.set_event_clock(Some(252_000));
        check(&guest.tick(&at, 5100).unwrap(), &both);
    }
}

#[test]
fn fertilizing_a_new_sprout_never_rewinds_the_owners_or_visitors_crop() {
    for npc in [CHUG, REGINALD] {
        let mut r = FarmRun::begin(3_960_002, &[(11494, 1), (15968, 1)]);
        r.loaded = r.visit(npc);
        let crop = r.sow(BERRY, 102_000, [1400., BED[1], 751.]);
        assert_eq!(statuses(&mut r, &crop), [(35353, 434756)]);
        assert_eq!(timer(&mut r, &crop), -1.);
        r.water(&crop);
        let runway = if npc == CHUG {
            let placed = r.place(11494, [1396., BED[1], 751.]);
            Some(spawns(&placed).find(|a| a.model_id == 3795).unwrap())
        } else {
            r.equip(2);
            None
        };
        let (mut guest, at, _) = join_farm(&r);
        let check = |out: &Outcome, points, model| {
            assert_eq!(word(response(out, 188, 16), 20), points);
            assert!(spawns(out).any(|a| a.actor_id == crop.actor_id && a.model_id == model));
        };
        r.client.game.set_event_clock(Some(177_000));
        guest.set_event_clock(Some(177_000));
        check(&r.tick(1_000), 75, 3562);
        check(&guest.tick(&at, 3000).unwrap(), 75, 3562);
        assert_eq!(timer(&mut r, &crop), 225.);
        let applied = if let Some(runway) = runway {
            let before = coins(&r.client.game);
            let buy = confirm(&mut r, &runway, 435917);
            let flight = r.send(buy);
            assert_eq!(coins(&r.client.game), before - 250);
            flight
        } else {
            let before = r.held(15968);
            cast(&mut r, &crop, 7);
            let done = r.tick(10_000);
            assert_eq!(r.held(15968), before - 1);
            done
        };
        let mut seen = Outcome::default();
        seen.replies = guest.visit_update(applied.house_broadcast.as_ref().unwrap(), at.guid).unwrap();
        for out in [&applied, &seen] {
            check(out, 75, 3562);
            assert!(!out.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0]) && word(p, 16) == 15743));
        }
        assert_eq!(statuses(&mut r, &crop), [(35347, 435230)]);
        assert_eq!(timer(&mut r, &crop), 113.);
        r.client.game = r._fixture.reload_serialized(&r.client.game);
        r.client.at.zone_id = 0;
        r.client.game.set_event_clock(Some(214_000));
        r.loaded = r.visit(npc);
        assert_eq!(r.fixture(3562).actor_id, crop.actor_id);
        assert_eq!(timer(&mut r, &crop), 76.);
        // Odd production totals jump from 149 to 151, not 148 to 150.
        for (time, points, model) in [(215_000, 151, 3451), (252_000, 225, 3446), (290_000, 300, 3445)] {
            r.client.game.set_event_clock(Some(time));
            guest.set_event_clock(Some(time));
            check(&r.tick(1_000), points, model);
            check(&guest.tick(&at, time).unwrap(), points, model);
        }
        assert_eq!(timer(&mut r, &crop), 0.);
    }
}
#[test]
fn fertilizer_one_coin_short_cannot_credit_chug_or_change_the_crop() {
    let mut r = FarmRun::begin(3_960_017, &[(11494, 1)]);
    let mut save = r.client.game.state();
    save.inventory.coins = 249;
    r.client.game = r._fixture.game(Some(save));
    r.client.at.zone_id = 0;
    r.client.game.set_event_clock(Some(SOWING));
    r.loaded = r.visit(CHUG);
    let crop = r.sow(BERRY, SOWING, [1400., BED[1], 751.]);
    r.water(&crop);
    let placed = r.place(11494, [1396., BED[1], 751.]);
    let runway = spawns(&placed).find(|s| s.model_id == 3795).unwrap();
    let buy = confirm(&mut r, &runway, 435917);
    let refused = r.send(buy);
    assert!(spawns(&refused).all(|a| a.model_id != 3780));
    assert_eq!(played(&refused.replies, runway.actor_id, 2801), 0);
    assert_eq!((coins(&r.client.game), timer(&mut r, &crop)), (249, 300.));
    assert_eq!(r.progress(), [0, 0]);
    r.equip(2);
    r.use_actor(&crop);
    r.tick(10_000);
    assert_eq!(r.progress(), [1, 0]);
    assert_eq!(timer(&mut r, &crop), 150.);
}

#[test]
fn a_live_sprinkler_waters_revived_crops_but_cannot_revive_them_itself() {
    let mut r = FarmRun::begin(3_960_018, &[(15972, 1), (11494, 1)]);
    // Keep the entire runway footprint in the clear entry lane, z=748..754.
    let left = r.sow(BERRY, SOWING, [1395., BED[1], 749.]);
    let right = r.sow(BERRY, SOWING, [1401., BED[1], 749.]);
    r.client.game.set_event_clock(Some(SOWING + 120_000));
    r.place(15972, [1398., BED[1], 749.]);
    assert_eq!((timer(&mut r, &left), timer(&mut r, &right)), (-1., -1.));
    r.equip(3);
    cast(&mut r, &left, 17);
    r.tick(10_000);
    assert_eq!((timer(&mut r, &left), timer(&mut r, &right)), (300., -1.));
    let placed = r.place(11494, [1398., BED[1], 752.]);
    let runway = spawns(&placed).find(|s| s.model_id == 3795).unwrap();
    let buy = confirm(&mut r, &runway, 435915);
    r.send(buy);
    assert_eq!(timer(&mut r, &right), 300.);
    assert_eq!(r.held(WATER), 0);
}

fn tool_transition(actor: u64, out: &Outcome, old: u32, new: u32) {
    for packets in [&out.replies, &out.nearby] {
        let mut icons = packets.iter().filter(|p| (p.starts_with(&[35, 0, 10, 0])
            || p.starts_with(&[35, 0, 11, 0])) && p[8..16] == actor.to_le_bytes());
        if old != 0 {
            let clear = icons.next().unwrap();
            assert_eq!((clear[2], word(clear, 16)), (11, old));
        }
        if new != 0 {
            let add = icons.next().unwrap();
            assert_eq!(add[2], 10);
            assert_eq!(word(add, 25), new);
        }
        assert!(icons.next().is_none());
    }
    assert!(!out.nearby.iter().any(|p| matches!(p.as_slice(),
        [38 | 50 | 66 | 165 | 188, 0, ..] | [35, 0, 37, 0, ..]
    )), "inventory, balance and tool counts are private");
}

#[test]
fn only_the_spare_seed_is_planted_and_the_last_usable_unit_puts_away_the_stamp() {
    use osfr_tools::inventory::RentalState;
    let mut r = FarmRun::begin(3_960_003, &[]);
    let mut save = r.client.game.state();
    let first = save.inventory.items.iter_mut().find(|i| i.definition_id == BERRY).unwrap();
    first.count = 2;
    first.consumed_count = 1;
    first.stored_count = 1;
    let hidden = first.clone();
    let mut bag = Inventory::load(r._fixture.path(), Some(save.inventory)).unwrap();
    let rented = bag.grant_with_tint(0, BERRY, 1, 1).unwrap().granted[0].0;
    let usable = bag.grant_with_tint(0, BERRY, 1, 2).unwrap().granted[0].0;
    save.inventory = bag.state().clone();
    let row = save.inventory.items.iter_mut().find(|i| i.id == rented).unwrap();
    row.rental = Some(RentalState { expiration: i64::MAX, upsells: 0, bundle_id: 0 });
    let rental = row.clone();
    r.client.game = r._fixture.game(Some(save));
    r.client.at.zone_id = 0;
    r.client.game.set_event_clock(Some(SOWING));
    r.loaded = r.visit(CHUG);
    // The fixture predates SOWING. Resolve any overdue weed regrowth before
    // measuring whether the rejected second planting changes the lot.
    r.tick(1_000);
    let menu = r.open_bed(SOWING, BED);
    let start = r.select_seed(&menu, BERRY);
    let actor = r.client.at.guid;
    tool_transition(actor, &start, 0, 297);
    let done = r.tick(2_000);
    tool_transition(actor, &done, 297, 0);
    assert_eq!(&response(&done, 188, 23)[4..], &[1, 0, 0, 0, 0]);
    assert_eq!(r.progress(), [1, 1, 0]);
    let mut before_unequip = done.replies.iter().take_while(|p| !p.starts_with(&[188, 0, 23, 0]));
    assert!(before_unequip.any(|p| p.starts_with(&[38, 0, 4, 0]) && p[4..8] == usable.to_le_bytes()));
    let menu = r.open_bed(SOWING, [1395., BED[1], 751.]);
    let mut before = r.client.game.state();
    let denied = r.select_seed(&menu, BERRY);
    assert_eq!(word(response(&denied, 188, 20), 4), 434900);
    assert!(!denied.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
    let pending = r.tick(2_000);
    assert!(pending.house_broadcast.is_none() && pending.granted_items.is_empty());
    // A world tick advances online playtime even when the bed stays empty.
    let after_tick = r.client.game.state();
    before.power_hour = after_tick.power_hour;
    assert_eq!(after_tick, before);
    let browser = response(&menu, 188, 24);
    let bed = u64::from_le_bytes(browser[4..12].try_into().unwrap());
    let reopened = r.click(osfr_tools::housing_service::fixture_actor_guid(bed));
    assert_eq!(response(&reopened, 188, 24), browser);
    let after = r._fixture.reload_serialized(&r.client.game);
    let stock = &after.inventory_state().items;
    assert!(stock.contains(&hidden) && stock.contains(&rental));
    assert!(!stock.iter().any(|i| i.id == usable));
}

#[test]
fn selling_and_buying_back_the_last_repellent_refreshes_only_one_public_icon() {
    use gateway_vendor::{buy_back_packet, buy_back_result, sell_completion, sell_packet};
    use osfr_tools::coin_shop::RESULT_SUCCESS;
    let mut r = FarmRun::begin(3_960_002, &[(15963, 1)]);
    r.equip(7);
    let actor = r.client.at.guid;
    let machine = r.fixture(3924);
    r.use_actor(&machine);
    let instance = |item| r.client.game.inventory_state().items.iter()
        .find(|i| i.definition_id == item).unwrap().id;
    let (seed, spray) = (instance(BERRY), instance(15963));
    let denied = r.send(sell_packet(0, seed, 1));
    assert_ne!(sell_completion(response(&denied, 165, 6)).result, RESULT_SUCCESS);
    tool_transition(actor, &denied, 0, 0);
    let sold = r.send(sell_packet(0, spray, 1));
    let sale = sell_completion(response(&sold, 165, 6));
    assert_eq!((sale.result, r.held(15963)), (RESULT_SUCCESS, 0));
    tool_transition(actor, &sold, 264, 335);
    let buy = buy_back_packet(sale.transaction, 1);
    let bought = r.send(buy.clone());
    assert_eq!((buy_back_result(&bought.replies), r.held(15963)), (RESULT_SUCCESS, 1));
    tool_transition(actor, &bought, 335, 264);
    tool_transition(actor, &r.send(buy), 0, 0);
    assert_eq!(r.held(15963), 1);
}

#[test]
fn filling_and_releasing_a_can_never_deletes_banked_or_applied_units() {
    let mut r = FarmRun::begin(3_960_002, &[(WATER, 2)]);
    let mut save = r.client.game.state();
    let row = save.inventory.items.iter_mut().find(|i| i.definition_id == WATER).unwrap();
    row.stored_count = 1;
    row.consumed_count = 1;
    let original = row.clone();
    r.client.game = r._fixture.game(Some(save));
    r.client.at.zone_id = 0;
    r.client.game.set_event_clock(Some(SOWING));
    r.loaded = r.visit(CHUG);
    r.equip(1);
    r.use_actor(&r.fixture(3519));
    r.tick(2_000);
    assert_eq!(r.held(WATER), 3);
    assert!(r.client.game.state().inventory.items.contains(&original));
    r.equip(0);
    assert!(r.client.game.inventory_state().items.contains(&original));
    assert_eq!(r.held(WATER), 0);
}
#[test]
fn buying_fuel_changes_only_the_equipped_tools_empty_indicator_once() {
    use osfr_tools::startup_snapshot::StartupSnapshot;
    let mut r = FarmRun::begin(3_960_017, &[(38_734, 1)]);
    let actor = r.client.at.guid;
    let mut save = r.client.game.state();
    save.sc_wallet = Some(osfr_tools::station_cash::Wallet { balance: 23, ..Default::default() });
    r.client.game = r._fixture.game(Some(save));
    r.client.at.zone_id = 0;
    r.client.game.set_event_clock(Some(SOWING));
    r.loaded = r.visit(CHUG);
    let mut lists = StartupSnapshot::load(&content_dir().join("startup/snapshot.json"))
        .unwrap().catalogues.coin_store;
    r.client.game.adopt_coin_store_lists(&mut lists);
    let crop = r.sow(BERRY, SOWING, BED);
    r.equip(2);
    r.use_actor(&crop);
    tool_transition(actor, &r.tick(10_000), 259, 332);
    assert_eq!(r.held(15_968), 0);

    // No shed re-selection, and no client charge counter in a 188/23 replay.
    let pack = gateway_packets::marketplace_order(9, 910_247, 1, "0");
    let paid = r.send(pack.clone());
    assert_eq!(r.held(15_968), 10);
    assert!(!paid.replies.iter().any(|p| p.starts_with(&[188, 0, 23, 0])));
    tool_transition(actor, &paid, 332, 259);
    tool_transition(actor, &r.send(pack), 0, 0);
    assert_eq!(r.held(15_968), 10);

    r.equip(3);
    assert_eq!(r.held(15_967), 0);
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_734, 1)], true);
    let coin = gateway_vendor::coin_buy_packet(0, u32::MAX, 15_967, 1);
    let paid = r.send(coin.clone());
    tool_transition(actor, &paid, 333, 260);
    assert_eq!(r.held(15_967), 1);
    tool_transition(actor, &r.send(coin), 0, 0);
    assert_eq!(r.held(15_967), 2);
}

#[test]
fn the_starter_can_waters_three_beds_then_needs_a_refill() {
    let mut r = FarmRun::begin(3_960_002, &[(BERRY, 5), (SOIL, 4)]);
    let crops = [(1395., 749.), (1401., 749.), (1395., 752.), (1401., 752.)]
        .map(|(x, z)| r.sow(BERRY, SOWING, [x, BED[1], z]));
    let well = r.fixture(3519);
    let actor = r.client.at.guid;
    let transition = |out: &Outcome, old, new| tool_transition(actor, out, old, new);
    r.use_actor(&r.fixture(3415));
    r.send(vec![188, 0, 6, 0]);
    // With seeds left the stamp stays active until the empty can replaces it.
    let before = r.client.game.inventory_state().equipment.clone();
    let selection = r.send(vec![188, 0, 7, 0, 1, 0, 0, 0]);
    transition(&selection, 297, 331);
    let empty = response(&selection, 35, 6);
    let model = b"tool_ar_ag_weapon_wateringcan.adr";
    assert!(!empty.windows(model.len()).any(|v| v == model));
    assert!(selection.nearby.iter().any(|p| p.as_slice() == empty));
    assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(0));
    for (crop, remaining) in crops.iter().zip([2, 1, 0, 2]) {
        if remaining == 2 {
            let dry = r.use_actor(crop);
            assert_eq!(word(response(&dry, 188, 20), 4), 434893);
            assert_eq!(timer(&mut r, crop), -1.);
            let reach = r.use_actor(&well);
            assert_eq!(word(response(&reach, 36, 3), 24), 3_900_001);
            let prop = response(&reach, 35, 6);
            assert!(prop.windows(model.len()).any(|v| v == model));
            assert!(reach.nearby.iter().any(|p| p.as_slice() == prop));
            assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
            transition(&r.tick(2_000), 331, 258);
            assert_eq!(r.held(WATER), 3);
        }
        let start = r.use_actor(crop);
        assert_eq!(word(response(&start, 36, 3), 24), 3_900_004);
        assert_eq!(f32::from_bits(word(response(&start, 36, 3), 32)), 3.);
        let mid = r.tick(2_999);
        assert_eq!(r.held(WATER), remaining + 1);
        assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
        assert!(!start.replies.iter().chain(&mid.replies).any(|p| p.starts_with(&[35, 0, 6, 0])));
        let pour = r.tick(1);
        assert_eq!(r.client.game.inventory_state().equipment, before);
        if remaining == 0 {
            transition(&pour, 258, 331);
            assert_eq!(response(&pour, 35, 6), empty);
            assert!(pour.nearby.iter().any(|p| p.as_slice() == empty));
            assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(0));
        } else {
            transition(&pour, 0, 0);
            assert!(!pour.replies.iter().any(|p| p.starts_with(&[35, 0, 6, 0])));
            assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
        }
        assert_eq!(r.held(WATER), remaining);
        let later = r.tick(1_000);
        transition(&later, 0, 0);
        assert!(!later.nearby.iter().any(|p| p.starts_with(&[35, 0, 6, 0])));
        assert_eq!(r.held(WATER), remaining);
        assert_eq!(timer(&mut r, crop), 300.);
    }
    let clear = r.send(vec![188, 0, 7, 0, 0, 0, 0, 0]);
    transition(&clear, 258, 0);
    let restored = response(&clear, 35, 6);
    assert!(!restored.windows(model.len()).any(|v| v == model));
    assert!(clear.nearby.iter().any(|p| p.as_slice() == restored));
    assert_eq!(r.held(WATER), 0);
}

#[test]
fn leaving_tool_mode_or_entering_planning_stops_the_cast_without_a_receipt() {
    let mut r = FarmRun::begin(3_960_002, &[]);
    let well = r.fixture(3519);
    let before = r.client.game.inventory_state().equipment.clone();
    r.equip(1);
    cast(&mut r, &well, 1);
    r.client.at.position[0] += 20.;
    let interrupted = r.tick(1_000);
    response(&interrupted, 36, 18);
    assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(0));
    assert_eq!(r.held(WATER), 0);
    for cancel in [vec![188, 0, 7, 0, 0, 0, 0, 0], vec![127, 0, 6, 0, 1]] {
        r.equip(1);
        cast(&mut r, &well, 1);
        assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
        let stopped = r.send(cancel);
        assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, None);
        assert_eq!(r.client.game.inventory_state().equipment, before);
        let restored = response(&stopped, 35, 6);
        assert!(stopped.nearby.iter().any(|p| p.as_slice() == restored));
        assert_eq!(&response(&stopped, 36, 18)[4..12], &r.client.at.guid.to_le_bytes());
        assert_eq!(stopped.replies.iter().filter(|p| p.starts_with(&[36, 0, 18, 0])).count(), 1);
        let later = r.tick(10_000);
        assert_eq!(r.held(WATER), 0);
        assert!(!later.replies.iter().any(|p| p.starts_with(&[50, 0, 1])));
    }
}

#[test]
fn switching_tools_or_leaving_the_lot_mid_pour_cannot_water_the_crop() {
    let mut r = FarmRun::begin(3_960_002, &[(BERRY, 1), (SOIL, 1)]);
    let crop = r.sow(BERRY, SOWING, BED);
    let well = r.fixture(3519);
    let before = r.client.game.inventory_state().equipment.clone();
    for leave in [false, true] {
        r.equip(1);
        cast(&mut r, &well, 1);
        r.tick(2_000);
        cast(&mut r, &crop, 4);
        r.tick(2_500);
        assert_eq!(r.held(WATER), 3);
        assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
        if leave {
            let exit = r.send(vec![127, 0, 10, 0]);
            assert!(exit.scene_zoning.is_some());
            let visuals = r.client.game.farm_visuals(&r.client.at);
            assert!(visuals.hand.is_none() && visuals.icon.is_none());
            r.client.at.zone_id = 0;
            r.loaded = r.visit(CHUG);
            let dry = r.fixture(3417);
            assert_eq!(timer(&mut r, &dry), -1.);
        } else {
            // A busy cast only accepts deselection. A direct tool request
            // cannot skip the shed or silently interrupt the pour.
            let blocked = r.send(vec![188, 0, 7, 0, 3, 0, 0, 0]);
            assert!(!blocked.replies.iter().any(|p| p.starts_with(&[188, 0, 23, 0])));
            assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
            assert_eq!(r.held(WATER), 3);
            let stopped = r.send(vec![188, 0, 7, 0, 0, 0, 0, 0]);
            assert_eq!(&response(&stopped, 36, 18)[4..12], &r.client.at.guid.to_le_bytes());
            assert_eq!(r.held(WATER), 0);
            r.equip(3);
            r.tick(10_000);
            assert_ne!(r.client.game.farm_visuals(&r.client.at).hand, Some(1));
            assert_eq!(timer(&mut r, &crop), -1.);
        }
        assert_eq!(r.held(WATER), 0);
        assert_eq!(r.client.game.inventory_state().equipment, before);
    }
}

#[test]
fn upgraded_watering_tools_top_up_only_to_capacity_and_never_bank_charges() {
    let mut r = FarmRun::begin(3_960_002, &[]);
    let well = r.fixture(3519);
    for (tool, water, max, x) in [(5, 15969, 10, 1396.), (12, 15970, 20, 1400.)] {
        let crop = r.sow(BERRY, SOWING, [x, BED[1], 751.]);
        r.equip(tool);
        assert_eq!(word(response(&r.use_actor(&crop), 188, 20), 4), 434893);
        cast(&mut r, &well, 1);
        let filled = r.tick(10_000);
        let receipt = filled.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
        assert_eq!(word(receipt, 85), max);
        assert_eq!(r.held(water), max);
        assert_eq!(word(response(&r.use_actor(&well), 188, 20), 4), 434909);
        cast(&mut r, &crop, 4);
        r.tick(2_000);
        assert_eq!(r.held(water), max - 1);
        assert!(r.client.game.state().inventory.items.iter().all(|i| i.definition_id != water));
        cast(&mut r, &well, 1);
        let topped = r.tick(10_000);
        let receipt = topped.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
        assert_eq!(word(receipt, 85), 1);
        assert_eq!(r.held(water), max);
        r.equip(0);
        assert_eq!(r.held(water), 0);
    }
}

#[test]
fn broken_boulders_leave_shared_rubble_until_shoveled_even_across_reload() {
    let mut r = FarmRun::begin(3_960_002, &[(15965, 2), (SOIL, 2)]);
    for (npc, sizes) in [
        (CHUG, [(3512, 3442, 8, 11), (3511, 3441, 13, 3)]),
        (REGINALD, [(3784, 3789, 8, 11), (3783, 3788, 13, 3)]),
    ] {
        r.loaded = r.visit(npc);
        for (model, patch, tool, slot) in sizes {
            let rock = r.fixture(model);
            let (mut guest, mut at, loaded) = join_farm(&r);
            assert!(spawns(&loaded).any(|s| s.actor_id == rock.actor_id));
            let charges = r.held(15965);
            r.equip(tool);
            cast(&mut r, &rock, slot);
            let broken = r.tick(5_000);
            let rubble = remnant(&broken, &rock, patch, 1000);
            assert_eq!(rubble.name_string_id, 148514);
            assert_eq!(spawns(&broken).filter(|s| matches!(s.model_id, 841 | 151)).count(), 1);
            let mut seen = Outcome::default();
            seen.replies = guest.visit_update(broken.house_broadcast.as_ref().unwrap(), at.guid).unwrap();
            assert_eq!(remnant(&seen, &rock, patch, 1000).actor_id, rubble.actor_id);
            assert!(!spawns(&seen).any(|s| matches!(s.model_id, 841 | 151)));
            at.position = rubble.position[..3].try_into().unwrap();
            let denied = guest.handle_in_world(&npc_interact(rubble.actor_id), &at, 3000).unwrap();
            assert!(!denied.changed && !removed(&denied, rubble.actor_id));
            assert_eq!(word(response(&r.use_actor(&rubble), 188, 20), 4), 434902);
            r.tick(500);
            r.client.game = r._fixture.reload_serialized(&r.client.game);
            r.client.game.set_event_clock(Some(102_000));
            r.client.at.zone_id = 0;
            r.loaded = r.visit(npc);
            assert!(!spawns(&r.loaded).any(|s| s.actor_id == rock.actor_id));
            assert!(spawns(&r.loaded).any(|s| s.actor_id == rubble.actor_id && s.model_id == patch));
            let denied = r.place(SOIL, at.position);
            assert_eq!(word(response(&denied, 188, 20), 4), 419635);
            r.equip(4);
            let stale = r.use_actor(&rock);
            assert!(!stale.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
            cast(&mut r, &rubble, 3);
            let cleared = r.tick(3000);
            assert!(removed(&cleared, rubble.actor_id));
            assert!(!spawns(&cleared).any(|s| s.model_id == patch));
            assert_eq!(r.held(15965), charges - u32::from(tool == 13));
            r.tick(500);
            if tool == 13 {
                assert!(spawns(&r.place(SOIL, at.position)).any(|s| s.model_id == 3416));
            }
        }
    }
}
#[test]
fn rock_sizes_require_their_own_tools_and_only_the_largest_spends_dynamite() {
    let mut r = FarmRun::begin(3_960_002, &[(15965, 1)]);
    for (model, tool, anim, wrong) in [(3442, 4, 3, 434902), (3512, 8, 11, 434905), (3511, 13, 3, 434908)] {
        let rock = r.fixture(model);
        assert_eq!(word(response(&r.use_actor(&rock), 188, 20), 4), wrong);
        r.equip(tool);
        cast(&mut r, &rock, anim);
        assert_eq!(r.held(15965), 1);
        let done = r.tick(10_000);
        assert!(removed(&done, rock.actor_id));
        assert_eq!(r.held(15965), u32::from(tool != 13));
    }
    r.loaded = r.visit(REGINALD);
    let rock = r.fixture(3783);
    r.equip(13);
    assert_eq!(word(response(&r.use_actor(&rock), 188, 20), 4), 434899);
}
#[test]
fn all_six_duster_quotes_apply_once_and_cancelled_or_unneeded_orders_cost_nothing() {
    let mut r = FarmRun::from_save(3_960_002, &[(11494, 1)], |housing| {
        let lot = housing.lots.iter_mut().find(|l| l.property_id == 34).unwrap();
        let mut saved = serde_json::to_value(&lot.farm).unwrap();
        for (obj, trouble) in saved["objects"].as_object_mut().unwrap().values_mut()
            .filter(|o| o["kind"] == "Weed").zip(["Bird", "Bugs", "Fungus"]) {
            obj["kind"] = serde_json::json!({"Growing": {
                "seed": BERRY, "planted": 100, "watered": 101, "damage": 1,
                "next_check": 301, "fertilized": false, "trouble": trouble
            }});
        }
        lot.farm = serde_json::from_value(saved).unwrap();
    });
    let crop = r.sow(BERRY, 102_000, [1400., BED[1], 751.]);
    let placed = r.place(11494, [1396., BED[1], 751.]);
    let runway = spawns(&placed).find(|s| s.model_id == 3795).unwrap();
    let menu = r.use_actor(&runway);
    let rows = response(&menu, 26, 9);
    let choices = (0..word(rows, 13) as usize).map(|i| {
        let offset = 17 + 28 * i;
        (word(rows, offset + 8), word(rows, offset + 4))
    }).collect::<Vec<_>>();
    assert_eq!(choices, [
        (435907, 35591), (435909, 35057), (435911, 34961),
        (435913, 35072), (435915, 35063), (435917, 35054),
    ]);
    let mut balance = coins(&r.client.game);
    for cancel in [dialogue_choice(300), vec![26, 0, 4, 0], dialogue_choice(435917)] {
        let stale = confirm(&mut r, &runway, 435911);
        r.send(cancel);
        assert_eq!(played(&r.send(stale).replies, runway.actor_id, 2801), 0);
        assert_eq!((coins(&r.client.game), timer(&mut r, &crop)), (balance, -1.));
    }
    for (label, slot, cost) in [
        (435907, 2005, 5), (435909, 2003, 5), (435911, 2001, 5),
        (435913, 2004, 5), (435915, 2007, 5), (435917, 2006, 250),
    ] {
        let buy = confirm(&mut r, &runway, label);
        let flight = r.send(buy);
        balance -= cost;
        let plane = spawns(&flight).find(|a| a.model_id == 3780).unwrap();
        assert_eq!((plane.composite_effect_id, coins(&r.client.game)), (0, balance));
        assert_eq!(played(&flight.replies, runway.actor_id, 2801), 1);
        assert_eq!(played(&flight.replies, plane.actor_id, slot), 1);
        assert!(removed(&r.tick(8000), plane.actor_id));
        let again = confirm(&mut r, &runway, label);
        let empty = r.send(again);
        assert!(spawns(&empty).all(|a| a.model_id != 3780));
        assert_eq!(played(&empty.replies, runway.actor_id, 2801), 0);
        assert_eq!(coins(&r.client.game), balance);
    }
    assert_eq!(timer(&mut r, &crop), 150.);
}

#[test]
fn duster_charges_once_and_visitors_see_the_plane_leave_even_if_its_owner_logs_out() {
    let mut r = FarmRun::begin(3_960_002, &[(11494, 1)]);
    let dry = r.sow(BERRY, SOWING, [1400., BED[1], 751.]);
    let placed = r.place(11494, [1396., BED[1], 751.]);
    let runway = spawns(&placed).find(|a| a.model_id == 3795).unwrap();
    let owner = &r.client.game;
    let lot = owner.own_house_lot(owner.visiting_house().unwrap()).unwrap();
    let mut enter = vec![127, 0, 19, 0];
    enter.extend(lot.lot_guid.to_le_bytes());
    enter.extend([0; 5]);
    let mut at = character_at_for(CHARACTER + 1, 0, [0.; 3]);
    let mut guest = r._fixture.game_as(at.guid, None);
    guest.initialize_world(&at, 0).unwrap();
    assert!(guest.admit_foreign_lot(lot, at.guid));
    let entry = guest.handle_in_world(&enter, &at, 1000).unwrap();
    at.zone_id = entry.scene_zoning.unwrap().id as u32;
    at.position = BED;
    let mut loading = guest.clone();
    guest.initialize_world(&at, 2000).unwrap();
    let inventory = guest.inventory_state().clone();
    let before = coins(&r.client.game);
    let buy = confirm(&mut r, &runway, 435911);
    let flight = r.send(buy);
    let plane = spawns(&flight).find(|a| a.model_id == 3780).unwrap();
    let broadcast = flight.house_broadcast.as_ref().unwrap();
    assert!(loading.visit_update(broadcast, at.guid).unwrap().is_empty());
    let packets = guest.visit_update(broadcast, at.guid).unwrap();
    assert_eq!(played(&packets, runway.actor_id, 2801), 1);
    assert_eq!(played(&packets, plane.actor_id, 2001), 1);
    assert!(packets.iter().any(|p| p.starts_with(&[35, 0, 2, 0])
        && parse_add_npc(p).unwrap().actor_id == plane.actor_id));
    assert!(!packets.iter().any(|p| p.starts_with(&[38, 0])));
    assert_eq!(timer(&mut r, &dry), 300.);
    r.send(dialogue_choice(435911));
    assert_eq!(coins(&r.client.game), before - 5);
    let start = r.client.now;
    drop(r.client);
    let fly = guest.tick(&at, start + 500).unwrap();
    assert!(fly.replies.iter().any(|p| p.starts_with(&[125, 0])
        && p[2..10] == plane.actor_id.to_le_bytes()));
    assert!(removed(&guest.tick(&at, start + 8000).unwrap(), plane.actor_id));
    assert!(!removed(&guest.tick(&at, start + 9000).unwrap(), plane.actor_id));
    let late = loading.initialize_world(&at, start + 9000).unwrap();
    assert!(spawns(&late).any(|s| s.actor_id == dry.actor_id));
    assert!(!spawns(&late).any(|s| s.actor_id == plane.actor_id));
    assert_eq!(played(&late.replies, runway.actor_id, 2801), 0);
    assert!(!removed(&loading.tick(&at, start + 9100).unwrap(), plane.actor_id));
    assert_eq!(loading.inventory_state(), &inventory);
    assert_eq!(guest.inventory_state(), &inventory);
}
