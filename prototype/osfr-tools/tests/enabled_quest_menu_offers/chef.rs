//! Exercise the recipe window and the dish's movie reports, not a direct craft credit.
use super::*;
use gateway_vendor::{coin_buy_packet, count_definition};
use npc_quest_chain::{coins, counts};
use osfr_tools::{cooking, npc_interaction::decode_coin_merchant_list_165_10};
use serde_json::Value;

const BORDON: u64 = 9_000_000_028;
const ELDEN: u64 = 9_500_000_425;
const YUMTUMLOT: u64 = 9_000_000_061;
const FOOD_REVIEWER: u32 = 3_050_026;
const DOUBLE_DOG_DARE: u32 = 3_050_027;
const REACH_FIFTEEN: u32 = 3_050_028;
const LUCCA: u64 = 9_000_000_133;
const STILLWATER: u32 = 3_050_015;
const ROAST: u32 = 3_050_022;
const COOK_OFF: u32 = 3_955_364;
const BROTH: i32 = 2899;

pub(super) fn order(q: &RawQuest) -> bool {
    matches!(q.id, STILLWATER | 3050019 | ROAST | 3050025 | 3050027 | 3050030 | 3050032 | 3050033
        | 3951809 | 3951987 | 3953323 | COOK_OFF | 3957935)
}

pub(super) fn gumbo_choices() -> [[u32; 5]; 3] {
    [quest_dialogue_choice(389675), osfr_tools::npc_interaction::dialogue_choice_row(302, 389680), goodbye_dialogue_choice()]
}

#[test]
fn either_queensfields_referral_unlocks_honey_after_the_correct_hand_in() {
    let fixture = gathering::fixture().with_bulk_quests();
    let book = shipped();
    let (farm, honey) = book.giver(CHARACTER, 9_000_000_107).unwrap();
    for (id, reply) in [(3_050_009, 100545), (3_050_018, 116503)] {
        let q = &book.records[&id];
        let (state, _) = book.eligible(&fixture.game(None).state(), &[id]);
        let (at, giver) = book.giver(CHARACTER, q.giver_npc_id).unwrap();
        let mut client = Client::new(fixture.game(Some(state)), farm.clone());
        assert!(matches!(client.step(honey).unwrap(), Step::Nothing));
        client.approach(at);
        assert_eq!(q.end_text_string_id, reply);
        play_route(&mut client, q, giver, &std::cell::OnceCell::new(), 1);
        client.approach(farm.clone());
        let Step::Offer((_, card)) = client.step(honey).unwrap() else {
            panic!("Honey did not offer Crazy Craving after {id}");
        };
        assert_eq!(card.quest_id, 3_050_010);
    }
}

#[test]
fn snack_harvest_exchanges_three_crops_then_feeds_aedon() {
    check_records(gathering::fixture(), "Cella harvest", |q| q.id == 3953324);
}

#[test]
fn snack_direct_dialogue_offers_one_route_and_rejects_stale_responses() {
    let fixture = gathering::fixture().with_bulk_quests();
    let s = shipped();
    let (at, actor) = s.giver(CHARACTER, 9_500_000_659).unwrap();
    let (state, _) = s.eligible(&fixture.game(None).state(), &[3953323]);
    let mut game = fixture.game(Some(state));
    game.open_quests_directly();
    for (response, quest) in [(301, 3953323), (302, 3953324)] {
        let mut c = Client::new(game.clone(), at.clone());
        let (rows, reply) = c.talk(actor, response).unwrap();
        assert_eq!(rows, gumbo_choices());
        assert!(reply.changed);
        assert_eq!(pending_offer(&c.game), Some(quest));
        assert!(!c.send(dialogue_choice(302)).unwrap().changed);
        assert!(c.send(quest_reply(quest, true)).unwrap().changed);
        npc_quest_chain::talk(&mut c.game, &c.at, actor, c.now + 10);
        assert_eq!(pending_offer(&c.game), None, "cannot take both alternatives");
    }
}

#[test]
fn snack_missing_ingredients_or_a_missing_dish_cannot_advance() {
    let fixture = gathering::fixture().with_bulk_quests();
    let s = shipped();
    let base = fixture.game(None).state();
    for (step, npc, supplies) in [
        (3, 9_500_000_659, [6, 6, 5]),
        (3, 9_500_000_659, [7, 7, 7]), // no stack frees a slot for the bowl
        (4, 9_500_002_037, [0, 0, 0]),
    ] {
        let (mut state, _) = s.eligible(&base, &[3953324]);
        let mut progress = [6, 6, 6, 0, 0, 0];
        if step == 4 { progress[3] = 1; }
        npc_quest_chain::seed_quest(&mut state, 3953324, QuestStatus::Active, &progress);
        for (item, amount) in [2875, 2881, 2890].into_iter().zip(supplies) {
            if amount > 0 { quest_loadout::give_item(&mut state, item, amount); }
        }
        if supplies == [7, 7, 7] {
            let bag = &mut state.inventory;
            let filler = bag.items.last().unwrap().clone();
            let spare = osfr_tools::inventory::MAX_ITEMS - bag.items.len();
            bag.items.extend((1..=spare as i32).map(|n| {
                let mut item = filler.clone();
                item.id += n;
                item
            }));
        }
        state.inventory.next_instance_id = state.inventory.items.iter().map(|i| i64::from(i.id) + 1).max();
        let mut game = fixture.game(Some(state));
        let (at, actor) = s.giver(CHARACTER, npc).unwrap();
        let before = game.inventory_state().clone();
        npc_quest_chain::talk(&mut game, &at, actor, 1000);
        assert_eq!(game.inventory_state(), &before);
        assert_eq!(counts(&game, 3953324), progress);
    }
}

pub(super) fn recipe_id(step: &Value) -> Option<u32> {
    if step["kind"] == "finish_minigame" {
        return match step["minigame_id"].as_u64()? {
            198 => Some(58), // Briarmelon Surprise
            180 => Some(40), // Mystery Pot Roast
            188 => Some(48), // Rainleaf Wrapped Dumplings
            185 => Some(45), // Fried Starnut Stick
            _ => None,
        };
    }
    step["recipe_id"].as_u64().map(|id| id as u32)
}

fn grade(step: &Value) -> bool {
    step.get("min_movie_score").is_some() || step["perfect_smash"] == true
}

fn servings(step: &Value) -> u32 {
    // Exercise one below-threshold roast followed by a qualifying one.
    if step["minigame_id"] == 180 { 2 } else { step["quantity"].as_u64().unwrap_or(1) as u32 }
}

pub(super) fn prepare<'a>(
    state: &mut GameplayState,
    quests: impl Iterator<Item = &'a RawQuest>,
    fixture: &Fixture,
) {
    let mut supply = BTreeMap::<i32, u32>::new();
    let mut rank = 0;
    for q in quests.filter(|q| order(q)) {
        let days = if shipped().engine.repeat_hours(q.id).is_some() { 2 } else { 1 };
        rank = rank.max(q.min_level.unwrap_or(1));
        for step in q.objectives.iter().filter(|step| !grade(step)) {
            let Some(id) = recipe_id(step) else { continue };
            let r = forge::recipe(id);
            rank = rank.max(u32::from(r.required_job_rank.unwrap_or(1)));
            // Helena supplies the whole lesson. Jarvie teaches the roast; only the
            // fruit from Cloo's preceding harvest should be in the bag.
            if q.id == STILLWATER {
                continue;
            }
            if let Some(card) = r.recipe_item_definition_id
                && q.id != ROAST && !matches!(card, 844 | 845 | 848 | 852)
            {
                supply.insert(card, 1);
            }
            for part in &r.ingredients {
                if !matches!((q.id, part.definition_id), (3050019, BROTH) | (ROAST, 2859 | 2900)) {
                    *supply.entry(part.definition_id).or_default() += days * servings(step) * part.count;
                }
            }
        }
    }
    if rank == 0 {
        return;
    }
    seed_active_profile(state, 45, &[]);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    let xp = state.profiles.as_mut().unwrap().experience.entry(45).or_default();
    *xp = (*xp).max(curves[&45].xp_for(rank));
    state.inventory.coins = 2_000;
    for (item, amount) in supply {
        let instance = quest_loadout::give_item(state, item, amount);
        state.inventory.next_instance_id = Some(i64::from(instance) + 1);
    }
}

#[test]
fn chef_orders_require_the_dishes_and_pay_once() {
    assert!(shipped().engine.is_enabled(COOK_OFF));
    let fixture = gathering::fixture();
    fixture.copy_content("recipes.json");
    check_records(fixture, "Chef", order);
}

#[test]
fn snowy_treats_earns_perrys_bordon_offer_from_a_fresh_chef() {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    const FIREWORKS: u32 = 3_050_012;
    const SNOWY: u32 = 3_050_014;
    const MEET: u32 = 3_050_019;

    // Keep the opening abilities for Merigold's Brawler offer and the full farm item table.
    let fixture = gathering::fixture().with_bulk_quests();
    for file in ["quest_nodes.json", "world_challenges.json", "recipes.json", "minigame_rewards.json"] {
        fixture.copy_content(file);
    }
    let s = shipped();
    let (at, simone) = s.giver(CHARACTER, 9_000_000_467).unwrap();
    let mut c = Client::new(fixture.game(None), at);
    let menu = c.send(npc_interact(simone)).unwrap();
    let learn = menu_option(&menu, 413_021);
    assert!(c.send(npc_select(simone, learn)).unwrap().changed);

    // Reach Level 5 is a parallel offer, not gated by the Perry referral or soup.
    let mut novice = Client::new(fixture.reload_serialized(&c.game), c.at.clone());
    novice.now = c.now;
    let (at, cook) = s.giver(CHARACTER, YUMTUMLOT).unwrap();
    novice.at = at;
    let menu = novice.send(npc_interact(cook)).unwrap();
    let talk = menu_option(&menu, TALK_LABEL);
    let reply = novice.send(npc_select(cook, talk)).unwrap();
    assert!(!reply.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0])));
    let blocked = novice.game.npc_offer_blocks(YUMTUMLOT);
    let rank = blocked.as_array().unwrap().iter().find(|q| q["quest_id"] == FOOD_REVIEWER).unwrap();
    assert_eq!(rank["reason"], "job");
    assert_eq!(rank["job"], "chef");
    assert_eq!(rank["learned"], true);
    assert_eq!(rank["need"], 10);
    assert!(rank["have"].as_u64().unwrap() < 10);
    assert_eq!(pending_offer(&novice.game), None);
    assert!(!novice.send(quest_reply(FOOD_REVIEWER, true)).unwrap().changed);
    println!("The Food Reviewer refused: {rank}");
    reach_five(&fixture, &mut novice, false);

    let nodes = std::cell::OnceCell::new();
    let supplies = |game: &Gameplay| {
        [2875, 2889, 2877, 75588, 75921].map(|item| count_definition(game.inventory_state(), item))
    };
    let (perry_at, perry) = s.giver(CHARACTER, 9_000_000_422).unwrap();
    for (id, giver, stars, item) in [
        (3_050_011, 9_000_000_402, 100, 75665),
        (FIREWORKS, 9_000_000_178, 125, 75919),
        (3_050_013, 9_000_000_178, 100, 75656),
    ] {
        let q = &s.records[&id];
        let (at, actor) = s.giver(CHARACTER, giver).unwrap();
        c.at = at.clone();
        let old = count_definition(c.game.inventory_state(), item);
        if id == FIREWORKS {
            // The crate starts the game. Its wheel pays before Ricardo's quest.
            c.walk(actor, Some(id)).unwrap();
            assert!(c.send(quest_reply(id, true)).unwrap().changed);
            let course = challenges::course(&q.objectives[1]).unwrap();
            assert_eq!(course.id, 539);
            let before = coins(&c.game);
            c.play_course(q, 1, course);
            println!("Fireworks 539 coins: {before} -> {}", coins(&c.game));
            assert_eq!(counts(&c.game, id), [1, 1, 0]);
            assert_eq!(count_definition(c.game.inventory_state(), item), old);
            c.at = at;
            npc_quest_chain::talk(&mut c.game, &c.at, actor, c.now + 10);
            assert_eq!(pending_turnin(&c.game), Some(id));
            release_end_screen(&mut c.game, &c.at, id, actor, 104140, c.now + 12);
            finish_quest(&mut c.game, &c.at, id, 45, 0, stars, c.now + 20);
            c.now += 20;
        } else {
            let xp = profile_xp(&c.game, 45);
            play_route(&mut c, q, actor, &nodes, 1);
            assert_eq!(profile_xp(&c.game, 45), xp + stars);
        }
        assert_eq!(count_definition(c.game.inventory_state(), item), old + 1);
    }

    c.at = perry_at;
    assert!(!c.send(quest_reply(MEET, true)).unwrap().changed);
    let [fruit, berries, mint, eggbeaters, shirts] = supplies(&c.game);
    let wallet = coins(&c.game);
    let xp = profile_xp(&c.game, 45);
    play_route(&mut c, &s.records[&SNOWY], perry, &nodes, 1);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(quest_status(&c.game, SNOWY), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(SNOWY), c.now + 10, "reloaded Snowy Treats",
    );
    assert_eq!(coins(&c.game), wallet);
    assert_eq!(profile_xp(&c.game, 45), xp + 75);
    assert_eq!(supplies(&c.game), [fruit + 3, berries + 3, mint + 3, eggbeaters + 1, shirts + 1]);

    // Perry's Problem can share this menu. Follow the real offers to Meet.
    let offers = c.walk(perry, Some(MEET)).unwrap();
    let card = &offers.last().unwrap().1;
    assert_eq!((card.quest_id, card.intro_text_string_id, card.description_string_id),
               (MEET, 139270, 139272));
    assert_eq!(pending_offer(&c.game), Some(MEET));
    assert!(c.send(quest_reply(MEET, true)).unwrap().changed);
    let mut merchant = 0;
    for npc in [9_500_000_778, BORDON] {
        (c.at, merchant) = s.giver(CHARACTER, npc).unwrap();
        c.now += 10;
        npc_quest_chain::talk(&mut c.game, &c.at, merchant, c.now);
    }
    let awaiting_broth = |game: &Gameplay| {
        assert_eq!(counts(game, MEET), [1, 1, 0, 0, 0]);
        assert_eq!(pending_turnin(game), None);
        for item in [BROTH, 844] {
            assert_eq!(count_definition(game.inventory_state(), item), 0);
        }
        assert!(!game.state().learned_recipes.contains(&34));
    };
    awaiting_broth(&c.game);
    let opening = coins(&c.game);
    let menu = c.send(npc_interact(merchant)).unwrap();
    let shop = menu_option(&menu, 30_139);
    let opened = c.send(npc_select(merchant, shop)).unwrap();
    let packet = opened.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let window = decode_coin_merchant_list_165_10(packet).unwrap();
    for item in [BROTH, 844] {
        assert!(window.entries.iter().any(|e| e.item_id as i32 == item && e.can_buy));
    }
    assert!(opening < 12, "first broth already affordable: {opening}");
    let refused = c.send(coin_buy_packet(merchant, window.fields[0], BROTH, 1)).unwrap();
    let receipts = gateway_vendor::completions(&refused.replies);
    let [receipt] = receipts.as_slice() else { panic!("unexpected broth receipts: {receipts:?}") };
    assert_eq!((receipt.result, receipt.kind, receipt.definition, receipt.quantity, receipt.price),
               (7, 1, BROTH, 1, 12));
    assert_eq!(coins(&c.game), opening);
    awaiting_broth(&c.game);

    // Three broth plus the recipe card. Budget only the primary goal, never a wheel landing.
    const PRICE: u32 = 3 * 12 + 540;
    let mut wins = 0;
    while coins(&c.game) < PRICE {
        assert!(wins < PRICE.div_ceil(18), "not enough primary goal receipts");
        let before = coins(&c.game);
        let stars = profile_xp(&c.game, 45);
        c.play_board(109, 0, None);
        wins += 1;
        assert!(coins(&c.game) >= before + 18);
        assert!(profile_xp(&c.game, 45) >= stars + 230);
        assert!(c.game.inventory_state().bag_stacks() + 2 <= osfr_tools::inventory::BAG_STACKS);
        assert_eq!(counts(&c.game, MEET), [1, 1, 0, 0, 0]);
    }
    let earned = supplies(&c.game);
    let funded = coins(&c.game);
    let stars = profile_xp(&c.game, 45);
    println!("Bordon coins: {opening} -> {funded} after {wins} Queensfields 109 wins");
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(coins(&c.game), funded);
    assert_eq!(profile_xp(&c.game, 45), stars);
    assert_eq!(supplies(&c.game), earned);
    awaiting_broth(&c.game);

    let meet = &s.records[&MEET];
    c.buy_broth(meet, 2);
    assert_eq!(coins(&c.game), funded - 36);
    assert_eq!(counts(&c.game, MEET), [1, 1, 3, 0, 0]);
    c.buy_chef_supply(BORDON, 844, 1, 540);
    let units = |game: &Gameplay, item| count_definition(game.inventory_state(), item);
    assert_eq!(coins(&c.game), funded - PRICE);
    assert_eq!(units(&c.game, 844), 1);
    assert!(!c.game.state().learned_recipes.contains(&34));

    // Buying the card is not learning the dish. The first table visit teaches it.
    let table = 100_000_002_417;
    let pos = c.game.npc_table().unwrap().actor_position(table).unwrap();
    c.at = character_at_for(CHARACTER, 0, pos);
    let opened = c.send(npc_interact(table)).unwrap();
    assert!(opened.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0, 10])));
    assert!(opened.replies.iter().any(|p| p.starts_with(&[0x3f, 0, 1, 34, 0, 0, 0])));
    assert!(c.game.state().learned_recipes.contains(&34));
    assert_eq!(units(&c.game, 844), 1);
    assert_eq!(coins(&c.game), funded - PRICE);
    assert_eq!(counts(&c.game, MEET), [1, 1, 3, 0, 0]);

    let soup = units(&c.game, 21834);
    c.cook_order(meet, 3, 34);
    assert_eq!(counts(&c.game, MEET), [1, 1, 3, 1, 0]);
    let cooked = coins(&c.game);
    let craft_pay = cooked - (funded - PRICE);
    assert!(matches!(craft_pay, 4 | 22), "soup plus optional coin wheel: {craft_pay}");
    let chef_xp = profile_xp(&c.game, 45);
    let (at, bordon) = s.giver(CHARACTER, BORDON).unwrap();
    npc_quest_chain::talk(&mut c.game, &at, bordon, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(MEET));
    release_end_screen(&mut c.game, &at, MEET, bordon, 139273, c.now + 12);
    finish_quest(&mut c.game, &at, MEET, 45, 24, 175, c.now + 20);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(quest_status(&c.game, MEET), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &at, &quest_end_reply(MEET), c.now + 30, "reloaded Bordon payment",
    );
    assert_eq!(coins(&c.game), cooked + 24);
    assert_eq!(profile_xp(&c.game, 45), chef_xp + 175);
    assert_eq!(units(&c.game, 21834), soup + 1);
    assert_eq!(units(&c.game, BROTH), 0);
    assert_eq!(units(&c.game, 844), 1);
    assert!(c.game.state().learned_recipes.contains(&34));
    println!("Bordon spent {PRICE}, soup paid {craft_pay}, quest paid 24, balance {}", coins(&c.game));
    c.now += 30;
    reach_five(&fixture, &mut c, true);
    crave_the_flave(&fixture, &mut c);
    roasted_mysteries(&fixture, &mut c);
    chugawhat(&fixture, &mut c);
    surprise_me(&fixture, &mut c);
    food_reviewer(&fixture, &mut c);
    double_dog_dare(&fixture, &mut c);
    reach_fifteen(&fixture, &mut c);
}

const FLAVE: u32 = 3_050_021;

fn reach_five(fixture: &Fixture, c: &mut Client, already_earned: bool) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    const LEVEL: u32 = 3_050_020;
    let (at, bordon) = shipped().giver(CHARACTER, BORDON).unwrap();
    c.at = at.clone();
    let required = osfr_tools::profiles::load_curves(fixture.path()).unwrap()[&45].xp_for(5);
    assert_eq!(profile_xp(&c.game, 45) >= required, already_earned);
    let Step::Offer((_, card)) = c.step(bordon).unwrap() else { panic!("missing Reach Level 5") };
    assert_eq!((card.quest_id, card.intro_text_string_id, card.description_string_id),
               (LEVEL, 387246, 387248));
    assert!(c.send(quest_reply(LEVEL, true)).unwrap().changed);
    assert_eq!(counts(&c.game, LEVEL), [u32::from(already_earned), 0]);
    while profile_xp(&c.game, 45) < required {
        assert_packet_changes_nothing(
            &mut c.game, &at, &quest_end_reply(LEVEL), c.now + 1, "below Chef level 5",
        );
        let before = profile_xp(&c.game, 45);
        c.play_board(109, 0, None);
        let xp = profile_xp(&c.game, 45);
        assert!(xp > before);
        assert_eq!(counts(&c.game, LEVEL), [u32::from(xp >= required), 0]);
    }
    println!("Reach Level 5: pre-earned={already_earned}, Chef XP {} / {required}", profile_xp(&c.game, 45));
    assert_eq!(pending_turnin(&c.game), None);
    npc_quest_chain::talk(&mut c.game, &at, bordon, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(LEVEL));
    release_end_screen(&mut c.game, &at, LEVEL, bordon, 387249, c.now + 12);
    c.now += 20;
    assert!(!c.send(quest_reply(FLAVE, true)).unwrap().changed);
    finish_quest(&mut c.game, &at, LEVEL, 45, 5, 0, c.now + 10);
    c.game = fixture.reload_serialized(&c.game);
    c.now += 20;
    assert_eq!(quest_status(&c.game, LEVEL), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &at, &quest_end_reply(LEVEL), c.now, "reloaded Reach Level 5",
    );
    let Step::Offer((_, card)) = c.step(bordon).unwrap() else { panic!("missing Flave offer") };
    assert_eq!((card.quest_id, card.intro_text_string_id, card.description_string_id),
               (FLAVE, 24888, 24035));
}

fn crave_the_flave(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    let stock = |game: &Gameplay| {
        [2875, 2887].map(|item| count_definition(game.inventory_state(), item))
    };
    let old = stock(&c.game);
    assert!(old.iter().all(|&n| n > 0));
    assert!(c.send(quest_reply(FLAVE, true)).unwrap().changed);
    assert_eq!(counts(&c.game, FLAVE), [0, 0, 0]);

    // Both plots also award the other crop as a bonus. Count only new receipts.
    for round in 0..10 {
        let game = if round % 2 == 0 { 109 } else { 111 };
        let before = stock(&c.game);
        c.play_plot(game);
        let now = stock(&c.game);
        let delta = [now[0] - before[0], now[1] - before[1]];
        assert_eq!(delta[if game == 109 { 1 } else { 0 }], 2);
        let expected = [(now[0] - old[0]).min(9), (now[1] - old[1]).min(9), 0];
        assert_eq!(counts(&c.game, FLAVE), expected);
        println!("Flave plot {game}: gained {delta:?}, progress {expected:?}");
        if round == 0 {
            c.game = fixture.reload_serialized(&c.game);
            assert_eq!(stock(&c.game), now);
            assert_eq!(counts(&c.game, FLAVE), expected);
            assert_packet_changes_nothing(
                &mut c.game, &c.at, &quest_end_reply(FLAVE), c.now + 1, "partial harvest",
            );
        }
        if expected == [9, 9, 0] {
            break;
        }
    }
    assert_eq!(counts(&c.game, FLAVE), [9, 9, 0]);
    let gathered = stock(&c.game);
    let wallet = coins(&c.game);
    let xp = profile_xp(&c.game, 45);
    let (at, jarvie) = shipped().giver(CHARACTER, 9_000_000_044).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, jarvie, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(FLAVE));
    release_end_screen(&mut c.game, &c.at, FLAVE, jarvie, 416261, c.now + 12);
    finish_quest(&mut c.game, &c.at, FLAVE, 45, 26, 113, c.now + 20);
    c.game = fixture.reload_serialized(&c.game);
    c.now += 30;
    assert_eq!(quest_status(&c.game, FLAVE), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(FLAVE), c.now, "reloaded Flave",
    );
    assert_eq!(stock(&c.game), gathered);
    assert_eq!(coins(&c.game), wallet + 26);
    assert_eq!(profile_xp(&c.game, 45), xp + 113);
    let Step::Offer((_, card)) = c.step(jarvie).unwrap() else { panic!("missing Roasted Mysteries") };
    assert_eq!((card.quest_id, card.intro_text_string_id, card.description_string_id),
               (ROAST, 71783, 71785));
}

const REACH_TEN: u32 = 3_050_023;
const CHUGAWHAT: u32 = 3_050_024;

fn roasted_mysteries(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    let stock = |game: &Gameplay| {
        [2875, 2887, 2859, 2900, 21814, 75667, 850]
            .map(|item| count_definition(game.inventory_state(), item))
    };
    let original = stock(&c.game);
    let wallet = coins(&c.game);
    assert_eq!(original[6], 0);
    assert!(!c.game.state().learned_recipes.contains(&40));
    let accepted = c.send(quest_reply(ROAST, true)).unwrap();
    assert!(accepted.replies.iter().any(|p| p.starts_with(&[0x3f, 0, 1, 40, 0, 0, 0])));
    c.game = fixture.reload_serialized(&c.game);
    assert!(c.game.state().learned_recipes.contains(&40));
    assert_eq!(counts(&c.game, ROAST), [0, 0]);
    assert_eq!(stock(&c.game), original);
    assert_eq!(coins(&c.game), wallet);

    // The previous harvest wheel can leave enough for Elden, but its coin slot is optional.
    const COST: u32 = (9 + 12) * 12;
    while coins(&c.game) < COST {
        let before = coins(&c.game);
        c.play_board(109, 0, None);
        assert!(coins(&c.game) >= before + 18);
    }
    let funded = coins(&c.game);
    let [fruit, berries, meat, spice, roasts, shards, card] = stock(&c.game);
    assert!(fruit >= 9 && berries >= 9);
    c.cook_order(&shipped().records[&ROAST], 0, 40);
    assert_eq!(counts(&c.game, ROAST), [3, 0]);
    assert_eq!(stock(&c.game), [fruit - 9, berries - 9, meat, spice, roasts + 3, shards, card]);
    let cooked = coins(&c.game);
    let craft_pay = cooked - (funded - COST);
    assert!(matches!(craft_pay, 12 | 30 | 48 | 66), "three roast payouts: {craft_pay}");
    let xp = profile_xp(&c.game, 45);
    let (at, jarvie) = shipped().giver(CHARACTER, 9_000_000_044).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, jarvie, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(ROAST));
    release_end_screen(&mut c.game, &c.at, ROAST, jarvie, 71786, c.now + 12);
    c.now += 20;
    assert!(!c.send(quest_reply(REACH_TEN, true)).unwrap().changed);
    finish_quest(&mut c.game, &c.at, ROAST, 45, 0, 113, c.now + 10);
    let paid = stock(&c.game);
    assert_eq!(paid[5], shards + 1);
    println!("Roast coins: {wallet} -> {funded}, Elden {COST}, cooking {craft_pay}, final {cooked}; dishes {roasts} -> {} -> {}", roasts + 3, paid[4]);
    c.game = fixture.reload_serialized(&c.game);
    c.now += 30;
    assert_eq!(quest_status(&c.game, ROAST), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(ROAST), c.now, "reloaded Roasted Mysteries",
    );
    assert_eq!(stock(&c.game), paid);
    assert_eq!(coins(&c.game), cooked);
    assert_eq!(profile_xp(&c.game, 45), xp + 113);
    assert!(c.game.state().learned_recipes.contains(&40));
    let Step::Offer((_, next)) = c.step(jarvie).unwrap() else { panic!("missing Reach Level 10") };
    assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
               (REACH_TEN, 387254, 387256));
}

fn chugawhat(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    let threshold = osfr_tools::profiles::load_curves(fixture.path()).unwrap()[&45].xp_for(10);
    let mut xp = profile_xp(&c.game, 45);
    assert!(c.send(quest_reply(REACH_TEN, true)).unwrap().changed);
    assert_eq!(counts(&c.game, REACH_TEN), [u32::from(xp >= threshold), 0]);
    println!("Reach Level 10: Chef XP {xp} / {threshold} at acceptance");
    while xp < threshold {
        assert_packet_changes_nothing(
            &mut c.game, &c.at, &quest_end_reply(REACH_TEN), c.now + 1, "below Chef level 10",
        );
        c.play_board(109, 0, None);
        let after = profile_xp(&c.game, 45);
        assert!(after > xp);
        xp = after;
        assert_eq!(counts(&c.game, REACH_TEN), [u32::from(xp >= threshold), 0]);
    }

    for (quest, npc, end, pay, stars) in [
        (REACH_TEN, 9_000_000_044, 387257, 15, 0),
        (CHUGAWHAT, YUMTUMLOT, 72108, 31, 1250),
    ] {
        let (at, actor) = shipped().giver(CHARACTER, npc).unwrap();
        c.at = at;
        let wallet = coins(&c.game);
        let before = profile_xp(&c.game, 45);
        npc_quest_chain::talk(&mut c.game, &c.at, actor, c.now + 10);
        assert_eq!(pending_turnin(&c.game), Some(quest));
        release_end_screen(&mut c.game, &c.at, quest, actor, end, c.now + 12);
        c.now += 20;
        if quest == REACH_TEN {
            assert!(!c.send(quest_reply(CHUGAWHAT, true)).unwrap().changed);
        }
        finish_quest(&mut c.game, &c.at, quest, 45, pay, stars, c.now + 10);
        c.game = fixture.reload_serialized(&c.game);
        c.now += 20;
        assert_eq!(quest_status(&c.game, quest), QuestStatus::Completed);
        assert_packet_changes_nothing(
            &mut c.game, &c.at, &quest_end_reply(quest), c.now, "reloaded Chef referral",
        );
        assert_eq!(coins(&c.game), wallet + pay);
        assert_eq!(profile_xp(&c.game, 45), before + stars);

        let Step::Offer((_, next)) = c.step(actor).unwrap() else { panic!("missing offer after {quest}") };
        if quest == REACH_TEN {
            assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
                       (CHUGAWHAT, 72105, 72107));
            assert!(c.send(quest_reply(CHUGAWHAT, true)).unwrap().changed);
            assert_eq!(counts(&c.game, CHUGAWHAT), [0]);
        } else {
            // Both are eligible; the ordinary Talk choice offered Surprise Me! first.
            assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
                       (SURPRISE, 72240, 72242));
            assert_eq!(pending_offer(&c.game), Some(SURPRISE));
        }
    }
}

const SURPRISE: u32 = 3_050_025;

fn surprise_me(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    const COST: u32 = 540 + (9 + 18) * 12;
    let units = |game: &Gameplay, item| count_definition(game.inventory_state(), item);
    let rewards = |game: &Gameplay| [14522, 10854].map(|item| units(game, item));
    let original = rewards(&c.game);
    let start = coins(&c.game);
    assert!(c.send(quest_reply(SURPRISE, true)).unwrap().changed);
    assert_eq!(counts(&c.game, SURPRISE), [0, 0, 0]);
    assert_eq!(units(&c.game, 858), 0);
    assert!(!c.game.state().learned_recipes.contains(&48));

    while coins(&c.game) < COST {
        let before = coins(&c.game);
        c.play_board(109, 0, None);
        assert!(coins(&c.game) >= before + 18);
    }
    let funded = coins(&c.game);
    for item in [2884, 2877] {
        assert!(units(&c.game, item) >= 9, "missing harvested ingredient {item}");
    }
    c.buy_chef_supply(BORDON, 2861, 9, 12);
    c.buy_chef_supply(BORDON, 2897, 18, 12);
    c.buy_chef_supply(9_000_000_016, 858, 1, 540);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(coins(&c.game), funded - COST);
    assert_eq!(units(&c.game, 858), 1);
    assert!(!c.game.state().learned_recipes.contains(&48));
    assert_eq!(counts(&c.game, SURPRISE), [0, 0, 0]);

    // The reviewer requires Chef rank ten, not a paid Surprise Me!
    let offers = c.game.npc_offer_blocks(YUMTUMLOT);
    assert!(offers.as_array().unwrap().iter().any(|q| {
        q["quest_id"] == FOOD_REVIEWER && q["reason"] == "offerable"
    }));

    let dishes = units(&c.game, 21822);
    c.cook_at(&shipped().records[&SURPRISE], 1, 48, 100_000_095_460);
    assert_eq!(counts(&c.game, SURPRISE), [1, 3, 0]);
    assert_eq!(units(&c.game, 21822), dishes + 3);
    assert_eq!(rewards(&c.game), original);
    let cooked = coins(&c.game);
    let income = cooked - (funded - COST);
    assert!(matches!(income, 9 | 27 | 45 | 63), "three dumplings plus coin wheels: {income}");
    let xp = profile_xp(&c.game, 45);
    let (at, cook) = shipped().giver(CHARACTER, YUMTUMLOT).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, cook, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(SURPRISE));
    release_end_screen(&mut c.game, &c.at, SURPRISE, cook, 72243, c.now + 12);
    finish_quest(&mut c.game, &c.at, SURPRISE, 45, 0, 1250, c.now + 20);
    let paid = units(&c.game, 21822);
    assert_eq!(rewards(&c.game), original.map(|n| n + 1));
    c.game = fixture.reload_serialized(&c.game);
    c.now += 30;
    assert_eq!(quest_status(&c.game, SURPRISE), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(SURPRISE), c.now, "reloaded Surprise Me!",
    );
    assert_eq!(rewards(&c.game), original.map(|n| n + 1));
    assert_eq!(profile_xp(&c.game, 45), xp + 1250);
    assert_eq!(coins(&c.game), cooked);
    assert_eq!(units(&c.game, 21822), paid);
    assert_eq!(units(&c.game, 858), 1);
    assert!(c.game.state().learned_recipes.contains(&48));
    println!("Dumpling coins: {start} -> {funded}, supplies {COST}, cooking {income}, final {cooked}; dishes {dishes} -> {} -> {paid}", dishes + 3);
    let Step::Offer((_, next)) = c.step(cook).unwrap() else { panic!("missing The Food Reviewer") };
    assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
               (FOOD_REVIEWER, 72536, 72538));
    assert_eq!(pending_offer(&c.game), Some(next.quest_id));
}

fn food_reviewer(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    let xp = profile_xp(&c.game, 45);
    let threshold = osfr_tools::profiles::load_curves(fixture.path()).unwrap()[&45].xp_for(10);
    assert!(xp >= threshold);
    let wallet = coins(&c.game);
    assert!(c.send(quest_reply(FOOD_REVIEWER, true)).unwrap().changed);
    assert_eq!(counts(&c.game, FOOD_REVIEWER), [0]);
    let (at, lucca) = shipped().giver(CHARACTER, LUCCA).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, lucca, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(FOOD_REVIEWER));
    release_end_screen(&mut c.game, &c.at, FOOD_REVIEWER, lucca, 72539, c.now + 12);
    c.now += 20;
    assert!(!c.send(quest_reply(DOUBLE_DOG_DARE, true)).unwrap().changed);
    finish_quest(&mut c.game, &c.at, FOOD_REVIEWER, 45, 61, 1250, c.now + 10);
    c.game = fixture.reload_serialized(&c.game);
    c.now += 20;
    assert_eq!(quest_status(&c.game, FOOD_REVIEWER), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(FOOD_REVIEWER), c.now, "reloaded Food Reviewer",
    );
    assert_eq!(profile_xp(&c.game, 45), xp + 1250);
    assert_eq!(coins(&c.game), wallet + 61);
    let Step::Offer((_, next)) = c.step(lucca).unwrap() else { panic!("missing Lucca offer") };
    println!("Food Reviewer: Chef XP {xp}/{threshold}, coins {wallet} -> {}, next {}",
             coins(&c.game), next.quest_id);
    assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
               (DOUBLE_DOG_DARE, 25003, 24314));
    assert_eq!(pending_offer(&c.game), Some(DOUBLE_DOG_DARE));
}

fn double_dog_dare(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    const COST: u32 = 2 * 540 + 2 * 21 * 12;
    const EDWARD: u64 = 9_000_000_016;
    const TABLE: u64 = 100_000_033_636;
    let q = &shipped().records[&DOUBLE_DOG_DARE];
    let units = |game: &Gameplay, item| count_definition(game.inventory_state(), item);
    let cards = |game: &Gameplay| [855, 862].map(|item| units(game, item));
    let dishes = |game: &Gameplay| [21819, 21826].map(|item| units(game, item));
    let gear = |game: &Gameplay| [6418, 1827].map(|item| units(game, item));
    let learned = |game: &Gameplay| [45, 52].map(|id| game.state().learned_recipes.contains(&id));
    let start = coins(&c.game);
    assert!(c.send(quest_reply(q.id, true)).unwrap().changed);
    assert_eq!(counts(&c.game, q.id), [0, 0, 0]);
    assert_eq!(cards(&c.game), [0, 0]);
    assert_eq!(learned(&c.game), [false, false]);

    // Each win fills at least three baskets of the first crop and five of the second.
    for (board, base, first, second) in [(115, 9, 2876, 2886), (117, 13, 2882, 2880)] {
        for _ in 0..3 {
            let wallet = coins(&c.game);
            let before = [first, second].map(|item| units(&c.game, item));
            c.play_board(board, 0, None);
            assert!(coins(&c.game) >= wallet + base);
            assert!(units(&c.game, first) >= before[0] + 3);
            assert!(units(&c.game, second) >= before[1] + 5);
        }
        println!("Dare board {board}: coins {}, stacks {first}={} {second}={}",
                 coins(&c.game), units(&c.game, first), units(&c.game, second));
    }
    // Bound the shortfall by base pay. Stop early on real coin-wheel wins.
    let mut wins = 0;
    for _ in 0..COST.saturating_sub(coins(&c.game)).div_ceil(18) {
        let wallet = coins(&c.game);
        if wallet >= COST {
            break;
        }
        c.play_board(109, 0, None);
        assert!(coins(&c.game) >= wallet + 18);
        wins += 1;
    }
    let funded = coins(&c.game);
    assert!(funded >= COST);
    for item in [2876, 2877, 2880, 2882, 2884, 2886] {
        assert!(units(&c.game, item) >= 9, "missing harvested ingredient {item}");
    }
    for item in [2900, 2902] {
        c.buy_chef_supply(BORDON, item, 21, 12);
    }
    for card in [855, 862] {
        c.buy_chef_supply(EDWARD, card, 1, 540);
    }
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(coins(&c.game), funded - COST);
    assert_eq!(cards(&c.game), [1, 1]);
    assert_eq!(learned(&c.game), [false, false]);
    assert_eq!(counts(&c.game, q.id), [0, 0, 0]);
    let [sticks, stirfry] = dishes(&c.game);
    let original = gear(&c.game);
    c.cook_at(q, 1, 45, TABLE);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(learned(&c.game), [true, true]);
    assert_eq!(cards(&c.game), [1, 1]);
    assert_eq!(counts(&c.game, q.id), [1, 3, 0]);
    assert_eq!(dishes(&c.game), [sticks + 3, stirfry]);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(q.id), c.now + 1, "missing stirfry",
    );
    c.cook_at(q, 2, 52, TABLE);
    assert_eq!(counts(&c.game, q.id), [1, 3, 3]);
    assert_eq!(dishes(&c.game), [sticks + 3, stirfry + 3]);
    assert_eq!(gear(&c.game), original);
    assert_eq!(pending_turnin(&c.game), None);
    let cooked = coins(&c.game);
    let income = cooked - (funded - COST);
    assert!((15..=123).contains(&income) && (income - 15) % 18 == 0);
    let xp = profile_xp(&c.game, 45);
    let (at, lucca) = shipped().giver(CHARACTER, LUCCA).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, lucca, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(q.id));
    release_end_screen(&mut c.game, &c.at, q.id, lucca, 416261, c.now + 12);
    c.now += 15;
    assert!(!c.send(quest_reply(REACH_FIFTEEN, true)).unwrap().changed);
    finish_quest(&mut c.game, &c.at, q.id, 45, 0, 1250, c.now + 20);
    let paid = dishes(&c.game);
    assert_eq!(gear(&c.game), original.map(|n| n + 1));
    c.game = fixture.reload_serialized(&c.game);
    c.now += 30;
    assert_eq!(quest_status(&c.game, q.id), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(q.id), c.now, "reloaded Double Dog Dare",
    );
    assert_eq!(gear(&c.game), original.map(|n| n + 1));
    assert_eq!(coins(&c.game), cooked);
    assert_eq!(profile_xp(&c.game, 45), xp + 1250);
    assert_eq!(dishes(&c.game), paid);
    assert_eq!(cards(&c.game), [1, 1]);
    assert_eq!(learned(&c.game), [true, true]);
    println!("Dare coins: {start} -> {funded} with {wins} extra 109 wins, supplies {COST}, cooking {income}, final {cooked}; dishes {sticks}/{stirfry} -> {paid:?}");
    let Step::Offer((_, next)) = c.step(lucca).unwrap() else { panic!("missing Reach Level 15") };
    assert_eq!((next.quest_id, next.intro_text_string_id, next.description_string_id),
               (REACH_FIFTEEN, 387258, 387260));
    assert_eq!(pending_offer(&c.game), Some(next.quest_id));
}

fn reach_fifteen(fixture: &Fixture, c: &mut Client) {
    use npc_quest_chain::{finish_quest, pending_turnin, profile_xp, release_end_screen};
    const GLERGA: u32 = 3_050_029;
    let threshold = osfr_tools::profiles::load_curves(fixture.path()).unwrap()[&45].xp_for(15);
    let start = profile_xp(&c.game, 45);
    assert!(c.send(quest_reply(REACH_FIFTEEN, true)).unwrap().changed);
    assert_eq!(counts(&c.game, REACH_FIFTEEN), [u32::from(start >= threshold), 0]);
    // Gold wheel rolls can shorten earlier shopping trips. Train only the missing rank.
    for _ in 0..threshold.saturating_sub(start).div_ceil(230) {
        let before = profile_xp(&c.game, 45);
        if before >= threshold {
            break;
        }
        c.play_board(109, 0, None);
        assert!(profile_xp(&c.game, 45) >= before + 230);
    }
    let xp = profile_xp(&c.game, 45);
    assert!(xp >= threshold);
    assert_eq!(counts(&c.game, REACH_FIFTEEN), [1, 0]);
    let wallet = coins(&c.game);
    let (at, lucca) = shipped().giver(CHARACTER, LUCCA).unwrap();
    c.at = at;
    npc_quest_chain::talk(&mut c.game, &c.at, lucca, c.now + 10);
    assert_eq!(pending_turnin(&c.game), Some(REACH_FIFTEEN));
    release_end_screen(&mut c.game, &c.at, REACH_FIFTEEN, lucca, 387261, c.now + 12);
    c.now += 20;
    assert!(!c.send(quest_reply(GLERGA, true)).unwrap().changed);
    finish_quest(&mut c.game, &c.at, REACH_FIFTEEN, 45, 6, 0, c.now + 10);
    c.game = fixture.reload_serialized(&c.game);
    c.now += 20;
    assert_eq!(quest_status(&c.game, REACH_FIFTEEN), QuestStatus::Completed);
    assert_packet_changes_nothing(
        &mut c.game, &c.at, &quest_end_reply(REACH_FIFTEEN), c.now, "reloaded Reach Level 15",
    );
    assert_eq!(profile_xp(&c.game, 45), xp);
    assert_eq!(coins(&c.game), wallet + 6);
    let Step::Offer((_, next)) = c.step(lucca).unwrap() else { panic!("missing Lucca offer") };
    let offer = (next.quest_id, next.intro_text_string_id, next.description_string_id);
    println!("Reach 15: Chef XP {start} -> {xp}/{threshold}, coins {wallet} -> {}, Lucca {offer:?}",
             coins(&c.game));
    assert!(matches!(offer, (3_950_260, 46130, 46129) | (GLERGA, 72614, 72676)));
    assert_eq!(pending_offer(&c.game), Some(next.quest_id));
}

#[test]
fn stillwater_requires_a_paid_steak_order_before_gavins_referral() {
    use npc_quest_chain::{assert_no_offer, finish_quest, offer, pending_turnin};
    const MISSING: u32 = 3_050_016;
    const HICCUP: u32 = 3_050_017;
    let fixture = gathering::fixture().with_bulk_quests();
    fixture.copy_content("recipes.json");
    fixture.copy_content("quest_nodes.json");
    fixture.copy_content("world_challenges.json");
    let s = shipped();
    let order = &s.records[&STILLWATER];
    let (inn, helena) = s.giver(CHARACTER, order.giver_npc_id).unwrap();
    let (road, gavin) = s.giver(CHARACTER, s.records[&HICCUP].giver_npc_id).unwrap();
    let mut c = Client::new(fixture.game(None), inn.clone());

    // Train at the inn; no level boost, preloaded recipe, stock or quest credit.
    let menu = c.send(npc_interact(helena)).unwrap();
    let learn = menu_option(&menu, 413_021);
    assert!(c.send(npc_select(helena, learn)).unwrap().changed);
    assert!(!c.send(quest_reply(MISSING, true)).unwrap().changed);
    offer(&mut c.game, &inn, helena, STILLWATER, c.now + 10);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(pending_offer(&c.game), Some(STILLWATER));
    c.now += 20;
    accept(&mut c.game, &inn, STILLWATER, c.now);
    assert_eq!(npc_quest_chain::active_job(&c.game), 45);
    assert_no_offer(&mut c.game, &inn, helena, &mut c.now, "order accepted");
    c.open_quest_kitchen(order, 0);
    c.cook_order(order, 1, 33);
    assert_eq!(counts(&c.game, STILLWATER), [1, 2, 0]);
    c.at = inn.clone();
    assert!(!c.send(quest_reply(MISSING, true)).unwrap().changed);
    assert!(matches!(c.step(helena).unwrap(), Step::TurnIn(STILLWATER)));
    assert_eq!(pending_turnin(&c.game), Some(STILLWATER));
    assert_eq!(pending_offer(&c.game), None);
    assert!(!c.send(quest_reply(MISSING, true)).unwrap().changed);
    c.now += 10;
    finish_quest(&mut c.game, &inn, STILLWATER, 45, 0, 250, c.now);

    offer(&mut c.game, &inn, helena, MISSING, c.now + 10);
    c.game = fixture.reload_serialized(&c.game);
    assert_eq!(pending_offer(&c.game), Some(MISSING));
    c.now += 20;
    accept(&mut c.game, &inn, MISSING, c.now);
    c.at = road.clone();
    assert!(matches!(c.step(gavin).unwrap(), Step::TurnIn(MISSING)));
    let shards = |c: &Client| count_definition(c.game.inventory_state(), 75665);
    let before = shards(&c);
    c.now += 10;
    finish_quest(&mut c.game, &road, MISSING, 45, 0, 100, c.now);
    assert_eq!(shards(&c), before + 1);
    assert!(!c.send(quest_end_reply(MISSING)).unwrap().changed);
    assert_eq!(shards(&c), before + 1);
    offer(&mut c.game, &road, gavin, HICCUP, c.now + 10);
    accept(&mut c.game, &road, HICCUP, c.now + 20);
    assert_eq!(counts(&c.game, HICCUP), [0, 0, 0]);
    c.now += 20;
    c.harvest_hiccup(&fixture, gavin);
    queensfields_handoffs(&fixture, c);
}

fn queensfields_handoffs(fixture: &Fixture, mut c: Client) {
    use npc_quest_chain::{assert_no_offer, finish_quest, pending_turnin, profile_xp, release_end_screen};
    const JONELLE: u32 = 3_050_009;
    const GAVIN: u32 = 3_050_018;
    const CRAVING: u32 = 3_050_010;

    // This worktree predates the .54 Queensfields corrections. Overlay just
    // those five fields in this test's scratch catalogue, never in the release.
    fixture.patch_quest("chef.json", CRAVING, |row| {
        row["prerequisite_quest_ids"] = serde_json::json!([]);
        row["prerequisite_any_quest_ids"] = serde_json::json!([JONELLE, GAVIN]);
    });
    fixture.patch_quest("chef.json", GAVIN, |row| {
        row["intro_text_string_id"] = 116500.into();
        row["description_string_id"] = 116502.into();
        row["end_text_string_id"] = 116503.into();
    });
    c.game = fixture.reload_serialized(&c.game);
    let s = shipped();
    let giver = |id| s.giver(CHARACTER, s.records[&id].giver_npc_id).unwrap();
    let (farm, honey) = giver(CRAVING);
    // Earn the alternative through Simone and Jonelle's physical package
    // course too. Both referrals are now possible, but only one may pay.
    let nodes = std::cell::OnceCell::new();
    for id in [3_050_007, 3_050_008] {
        let (at, npc) = giver(id);
        c.at = at;
        play_route(&mut c, &s.records[&id], npc, &nodes, 1);
    }
    assert_no_offer(&mut c.game, &farm, honey, &mut c.now, "neither referral paid");
    for (id, other, intro, description, end) in [
        (GAVIN, JONELLE, 116500, 116502, 116503),
        (JONELLE, GAVIN, 100542, 100544, 100545),
    ] {
        let (at, actor) = giver(id);
        let mut branch = Client::new(fixture.reload_serialized(&c.game), at);
        branch.now = c.now;
        let Step::Offer((_, card)) = branch.step(actor).unwrap() else { panic!("missing {id}") };
        assert_eq!((card.quest_id, card.intro_text_string_id, card.description_string_id), (id, intro, description));
        assert!(branch.send(quest_reply(id, true)).unwrap().changed);
        let (other_at, alternate) = giver(other);
        assert_no_offer(&mut branch.game, &other_at, alternate, &mut branch.now, "alternate active");

        let ring = |game: &Gameplay| count_definition(game.inventory_state(), 75656);
        let before = (coins(&branch.game), profile_xp(&branch.game, 45), ring(&branch.game));
        branch.at = farm.clone();
        npc_quest_chain::talk(&mut branch.game, &farm, honey, branch.now + 10);
        assert_eq!(pending_turnin(&branch.game), Some(id));
        assert_eq!(pending_offer(&branch.game), None);
        release_end_screen(&mut branch.game, &farm, id, honey, end, branch.now + 12);
        branch.now += 20;
        assert!(!branch.send(quest_reply(CRAVING, true)).unwrap().changed);
        assert_eq!(ring(&branch.game), before.2);
        finish_quest(&mut branch.game, &farm, id, 45, 0, 100, branch.now + 10);
        branch.game = fixture.reload_serialized(&branch.game);
        branch.now += 10;
        assert_packet_changes_nothing(
            &mut branch.game, &farm, &quest_end_reply(id), branch.now + 1, "duplicate Honey pay",
        );
        assert_eq!(coins(&branch.game), before.0);
        assert_eq!(profile_xp(&branch.game, 45), before.1 + 100);
        assert_eq!(ring(&branch.game), before.2 + 1);
        assert_no_offer(&mut branch.game, &other_at, alternate, &mut branch.now, "alternate paid");
        npc_quest_chain::offer(&mut branch.game, &farm, honey, CRAVING, branch.now + 10);
        accept(&mut branch.game, &farm, CRAVING, branch.now + 20);
        branch.now += 20;
        let stock = |game: &Gameplay| {
            [2889, 2875, 2877, 13617, 6643].map(|item| count_definition(game.inventory_state(), item))
        };
        // Another farm can pay Gummyfruit, but cannot open the Queensfields list.
        branch.play_board(113, 0, Some(2875));
        assert_eq!(counts(&branch.game, CRAVING), [0, 0, 0]);
        let initial = stock(&branch.game);
        for _ in 0..6 {
            branch.play_board(109, 0, Some(2875));
            let earned = stock(&branch.game);
            let expected = [1, (earned[0] - initial[0]).min(3), (earned[1] - initial[1]).min(3)];
            assert_eq!(counts(&branch.game, CRAVING), expected);
            if expected == [1, 3, 3] {
                break;
            }
        }
        let [berries, fruit, mint, shirts, spatulas] = stock(&branch.game);
        branch.game = fixture.reload_serialized(&branch.game);
        assert_eq!(counts(&branch.game, CRAVING), [1, 3, 3]);
        assert_eq!(quest_status(&branch.game, CRAVING), QuestStatus::Active);
        let wallet = coins(&branch.game);
        let xp = profile_xp(&branch.game, 45);
        npc_quest_chain::talk(&mut branch.game, &farm, honey, branch.now + 10);
        assert_eq!(pending_turnin(&branch.game), Some(CRAVING));
        release_end_screen(&mut branch.game, &farm, CRAVING, honey, 71058, branch.now + 12);
        finish_quest(&mut branch.game, &farm, CRAVING, 45, 0, 250, branch.now + 20);
        branch.game = fixture.reload_serialized(&branch.game);
        assert_eq!(quest_status(&branch.game, CRAVING), QuestStatus::Completed);
        assert_packet_changes_nothing(
            &mut branch.game, &farm, &quest_end_reply(CRAVING), branch.now + 30, "duplicate craving",
        );
        assert_eq!(coins(&branch.game), wallet);
        assert_eq!(profile_xp(&branch.game, 45), xp + 250);
        assert_eq!(stock(&branch.game), [berries, fruit, mint + 3, shirts + 1, spatulas + 1]);
    }
}

impl Client {
    fn buy_chef_supply(&mut self, vendor: u64, item: i32, amount: u32, price: u32) {
        let actor;
        (self.at, actor) = shipped().giver(CHARACTER, vendor).unwrap();
        let menu = self.send(npc_interact(actor)).unwrap();
        let shop = menu_option(&menu, 30_139);
        let opened = self.send(npc_select(actor, shop)).unwrap();
        let packet = opened.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
        let window = decode_coin_merchant_list_165_10(packet).unwrap();
        assert!(window.entries.iter().any(|e| e.item_id as i32 == item));
        let old = count_definition(self.game.inventory_state(), item);
        let wallet = coins(&self.game);
        self.send(coin_buy_packet(actor, window.fields[0], item, amount)).unwrap();
        assert_eq!(count_definition(self.game.inventory_state(), item), old + amount);
        assert_eq!(coins(&self.game), wallet - amount * price);
    }

    pub(super) fn buy_broth(&mut self, q: &RawQuest, index: usize) {
        assert_eq!(q.objectives[index]["item_id"], BROTH);
        self.buy_chef_supply(BORDON, BROTH, 2, 12);
        assert_eq!(counts(&self.game, q.id)[index], 2);
        self.buy_chef_supply(BORDON, BROTH, 1, 12);
        assert_eq!(counts(&self.game, q.id)[index], 3);
    }

    pub(super) fn open_quest_kitchen(&mut self, q: &RawQuest, index: usize) {
        let target = q.objectives[index]["actor_guid"].as_u64().unwrap();
        let position = self.game.npc_table().unwrap().actor_position(target).unwrap();
        let distance = self.at.position.iter().zip(position).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        assert!(distance < 15.0_f32.powi(2), "quest {}: no table near the giver", q.id);
        // The giver fixture uses the regional label; station pins use the shared overworld.
        self.at.zone_id = 0;
        let select = [&[47, 0, 12][..], &q.id.to_le_bytes()].concat();
        let tracked = self.send(select).unwrap();
        let pin = osfr_tools::quest_journal::Pin::encode(Some(&osfr_tools::quest_journal::Pin {
            quest_id: q.id,
            objective_id: q.objectives[index]["id"].as_u64().unwrap() as u32,
            guid: target,
            zone_id: self.at.zone_id,
            position,
        }));
        assert!(tracked.replies.contains(&pin), "quest {}: station pin", q.id);
        // A different Chef station in reach cannot authorize a remote click.
        self.at = character_at_for(CHARACTER, 0, [-1244.241, -14.34194, 405.1309]);
        let remote = self.send(npc_interact(target)).unwrap();
        assert!(!remote.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0])));
        assert_eq!(counts(&self.game, q.id)[index], 0);
        self.at = character_at_for(CHARACTER, 0, position);
        let open = self.send(npc_interact(target)).unwrap();
        assert!(open.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0, 10])));
        assert_eq!(counts(&self.game, q.id)[index], 1);
        assert!(open.replies.iter().any(|p| p == &[47, 0, 14, 0]), "clear the table pin");
    }

    // Branch before ScoreSet so the same first movie tests both a straight win and a retry.
    fn check_first_roast(&self, text: impl Fn(&str) -> Vec<u8>, win: Vec<u8>) {
        use npc_quest_chain::{has_family, objective_activated, objective_complete};

        let mut first = Self::new(self.game.clone(), self.at.clone());
        first.now = self.now;
        let prizes = |game: &Gameplay| {
            [57111, 60255, 22921].map(|item| count_definition(game.inventory_state(), item))
        };
        let before = prizes(&first.game);
        let journal = self.game.state().npc_quests;
        assert_eq!(counts(&first.game, COOK_OFF), [1, 0, 0, 0]);
        for (score, cue) in [(17_999, false), (18_000, true), (18_000, false)] {
            let out = first.send(text(&format!("FRServer_ScoreSet\t{score}"))).unwrap();
            assert_eq!(objective_complete(&out, COOK_OFF, 2), cue, "score {score}");
            let cues = out.replies.iter().filter(|p| has_family(p, 49, 10, Some(COOK_OFF))).count();
            assert_eq!(cues, usize::from(cue), "only the score goal, once");
            assert!(!objective_activated(&out, COOK_OFF, 4));
            assert_eq!(first.game.state().npc_quests, journal);
            assert_eq!(first.game.inventory_state(), self.game.inventory_state());
        }
        let mut quit = Self::new(first.game.clone(), first.at.clone());
        quit.now = first.now;
        let closed = quit.send(text("FRServer_GameQuit\tundefined")).unwrap();
        assert!(objective_activated(&closed, COOK_OFF, 2));
        assert_eq!(counts(&quit.game, COOK_OFF), [1, 0, 0, 0]);
        assert_eq!(quit.game.inventory_state(), self.game.inventory_state());
        let settled = first.send(win).unwrap();
        assert!(!objective_complete(&settled, COOK_OFF, 2), "do not repeat the score cue");
        assert!(objective_complete(&settled, COOK_OFF, 3));
        assert!(objective_activated(&settled, COOK_OFF, 4));
        assert_eq!(counts(&first.game, COOK_OFF), [1, 1, 1, 0]);
        assert_eq!(npc_quest_chain::pending_turnin(&first.game), None);
        first.send(vec![26, 0, 42, 0]).unwrap();

        let (at, tarisa) = shipped().giver(CHARACTER, 9_000_000_213).unwrap();
        first.approach(at);
        let (_, reply) = first.talk(tarisa, QUEST_CHOICE).unwrap();
        let end = npc_quest_chain::end_screen_from(reply, COOK_OFF, tarisa, 400116);
        assert_eq!(npc_quest_chain::end_screen_reward(&end), (0, 0));
        assert_eq!(prizes(&first.game), before, "wait for Tarisa's reward claim");
        assert!(first.send(quest_end_reply(COOK_OFF)).unwrap().changed);
        assert_eq!(quest_status(&first.game, COOK_OFF), QuestStatus::Completed);
        let [hat, sticker, shop_hat] = before;
        assert_eq!(prizes(&first.game), [hat + 1, sticker + 1, shop_hat]);
    }

    pub(super) fn cook_order(&mut self, q: &RawQuest, index: usize, id: u32) {
        // The following serving step drives both counters on the same order.
        if grade(&q.objectives[index]) {
            assert_eq!(counts(&self.game, q.id)[index], 0);
            return;
        }
        if let Some(card @ (844 | 845 | 848 | 852)) = forge::recipe(id).recipe_item_definition_id
            && !self.game.state().learned_recipes.contains(&id)
        {
            self.buy_chef_supply(BORDON, card, 1, 540);
        }
        if matches!(q.id, STILLWATER | ROAST) {
            assert!(self.game.state().learned_recipes.contains(&id), "taught before opening the book");
        }
        let guid = if q.id == ROAST {
            self.buy_chef_supply(ELDEN, 2859, 9, 12);
            self.buy_chef_supply(ELDEN, 2900, 12, 12);
            100_000_002_216
        } else {
            q.objectives[0]["actor_guid"].as_u64().unwrap_or(100_000_002_417)
        };
        self.cook_at(q, index, id, guid);
    }

    fn cook_at(&mut self, q: &RawQuest, index: usize, id: u32, guid: u64) {
        let threshold = match id {
            40 if q.id == 3955364 => Some(18_000),
            48 => Some(20_000),
            _ => None,
        };
        let movie = match id {
            34 => Some("OnGameDataMsg\t174"),
            40 => Some("OnGameDataMsg\t180"),
            45 => Some("OnGameDataMsg\t185"),
            48 => Some("OnGameDataMsg\t188"),
            52 => Some("OnGameDataMsg\t192"),
            _ => None,
        };
        let r = forge::recipe(id);
        let units = |c: &Self, item| count_definition(c.game.inventory_state(), item);
        let position = self.game.npc_table().unwrap().actor_position(guid).unwrap();
        self.at = character_at_for(CHARACTER, 0, position);
        let table = self.send(npc_interact(guid)).unwrap();
        assert!(table.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0, 10])));
        assert!(self.game.state().learned_recipes.contains(&id), "quest {} recipe {id}", q.id);
        if guid == 100_000_095_460 && q.id == SURPRISE {
            assert!(table.replies.iter().any(|p| p.starts_with(&[0x3f, 0, 1, 48, 0, 0, 0])));
            assert_eq!(units(self, 858), 1);
        }
        if guid == 100_000_033_636 && q.id == DOUBLE_DOG_DARE && id == 45 {
            for recipe in [45, 52] {
                assert!(table.replies.iter().any(|p| p.starts_with(&[0x3f, 0, 1, recipe, 0, 0, 0])));
            }
        }
        let total = servings(&q.objectives[index]);
        if matches!(q.id, 3951809 | 3951987) {
            assert_eq!(total, 3);
        }
        for serving in 1..=total {
            let stock: Vec<_> = r.ingredients.iter().map(|p| units(self, p.definition_id)).collect();
            let old = units(self, r.output.definition_id);
            let offer = self.send([&[26, 0, 24, 0][..], &id.to_le_bytes()].concat()).unwrap();
            let instance = self.game.state().cooking.unwrap().active
                .unwrap_or_else(|| panic!("quest {} recipe {id}: {:?}", q.id, offer.replies)).instance_id;
            self.send(mining_quest_chain::type8_frame(5, instance)).unwrap();
            let text = |msg: &str| {
                let mut packet = cooking::payload_packet(instance, msg).unwrap();
                packet[11..15].copy_from_slice(&(-1i32).to_le_bytes());
                packet
            };
            let data = self.send(text("FRServer_ReadyForGameData")).unwrap();
            if let Some(expected) = movie {
                assert!(data.replies.iter().any(|p| osfr_tools::minigame::movie_text(p).unwrap() == expected));
            }
            // Good and weak fruit hits, plus perfect hits in every other round,
            // must not pass Lucca's goal. One perfect fruit hit suffices on #2.
            let miss = id == 45 && serving != 2;
            let mut rounds = 0u32;
            let mut missed = 0;
            for packet in &data.replies {
                let row = osfr_tools::minigame::movie_text(packet).unwrap();
                if !row.starts_with("OnPhaseDataMsg\t") {
                    continue;
                }
                let stage: i32 = row.split('^').nth(7).unwrap().parse().unwrap();
                rounds += 1;
                // Fried Starnut Stick prepares both Starnut and Snowberry.
                missed += u32::from(miss && stage == 3);
                for kind in 0..4 {
                    let n = u32::from(!(miss && stage == 3 && kind == 2));
                    self.send(text(&format!("FRServer_StatUpdate\t{stage}\t{kind}\t{n})"))).unwrap();
                }
            }
            for kind in 4..8 {
                let n = if kind == 7 { rounds - missed } else { rounds };
                self.send(text(&format!("FRServer_StatUpdate\t-1\t{kind}\t{n})"))).unwrap();
            }
            if id == 45 {
                assert_eq!(counts(&self.game, q.id)[index - 1], u32::from(serving > 2));
            }
            let victory = |score| text(&format!("FRServer_GameWon\t{score}\t0"));
            let score = if let Some(minimum) = threshold {
                if q.id == COOK_OFF && serving == 1 {
                    self.check_first_roast(&text, victory(minimum));
                }
                self.send(text("FRServer_ScoreSet\t99999")).unwrap();
                assert_eq!(counts(&self.game, q.id)[index - 1], u32::from(serving > 2));
                if serving == 2 { minimum } else { minimum - 1 }
            } else {
                16_653
            };
            let quantity = |n: u32| if q.id == COOK_OFF { n.min(1) } else { n };
            assert_eq!(counts(&self.game, q.id)[index], quantity(serving - 1));
            let win = victory(score);
            let settled = self.send(win.clone()).unwrap();
            if q.id == COOK_OFF && serving == 1 {
                assert!(npc_quest_chain::objective_activated(&settled, COOK_OFF, 2), "unearned score restored");
            }
            self.send(win).unwrap();
            self.send(vec![26, 0, 42, 0]).unwrap();
            let progress = counts(&self.game, q.id);
            assert_eq!(progress[index], quantity(serving), "quest {} recipe {id}", q.id);
            if threshold.is_some() || id == 45 {
                assert_eq!(progress[index - 1], u32::from(serving >= 2), "quest {} serving {serving}", q.id);
                assert_eq!(progress[index + 1], 0, "no advance into the next step");
            }
            assert_eq!(units(self, r.output.definition_id), old + 1);
            for (part, before) in r.ingredients.iter().zip(stock) {
                assert_eq!(units(self, part.definition_id) + part.count, before);
            }
            println!("quest {}: {} {serving}/{total}, score {score}, progress {progress:?}", q.id, r.name);
        }
    }
}
