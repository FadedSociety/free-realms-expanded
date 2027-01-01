//! Fight the shipped waves to their exit, even after the quest counter fills.
//! The position is supplied at each target; this does not certify pathfinding.
use super::*;
use npc_quest_chain::{counts, enemy_hp, send};
use osfr_tools::encounter::{EncounterPhase, director::{self, entrances::Table, fight::Fight}};
use std::sync::LazyLock;

#[path = "claw.rs"]
mod claw;
#[path = "world_hunts.rs"]
mod world_hunts;

static DOORS: LazyLock<Table> = LazyLock::new(|| Table::load(&content_dir()).unwrap().unwrap());
static FIGHTS: LazyLock<Vec<Fight>> = LazyLock::new(|| director::load_dir(&content_dir()).unwrap());

pub(super) fn activated_entrance(actor: u64, id: u32, accepted: &Outcome) -> bool {
    DOORS.entrances.iter().any(|door| {
        door.guid == actor && door.fight.is_some() && matches!(
            &door.quest_gate,
            Some(osfr_tools::world::QuestGate::During { quest, objectives })
                if *quest == id && objectives.iter().any(|&goal| npc_quest_chain::objective_activated(accepted, id, goal))
        )
    })
}

// Each defeat objective has a reachable world entrance, in journal order.
const ROUTES: &[(u32, &[u32])] = &[
    (3958673, &[14028]), (3958676, &[14028]),
    (3030007, &[14017]), (3030017, &[14010]),
    (3030028, &[14022]), (3030031, &[13035, 14033]), (3030032, &[14016]),
    (3110008, &[14055, 12365, 13035]), (3160003, &[14061]), (3160007, &[14010]),
    (3957300, &[14021]), (3957337, &[14069]), (3957357, &[14052]),
    (3957391, &[14061]), (3957410, &[13035]), (3957511, &[14069]),
    (3957562, &[14073]), (3957565, &[14074]), (3957586, &[14055]),
    (3957612, &[14061]), (3957750, &[14059]),
];

const FORKPATH: &[(u32, &[u32])] = &[
    (3958678, &[14096]), (3958679, &[14013]), (3958680, &[14033]), (3958681, &[14016]),
];

const BOSS_ROUTES: &[(u32, &[u32])] = &[
    (3000074, &[13002]), (3000079, &[14001]),
    (3030015, &[14018]), (3150012, &[14076, 14077, 14030]),
    (3957607, &[13002]), (3957335, &[14057]), (3160029, &[14057]), (3957765, &[14034]),
    (3110003, &[14013, 14013, 14013]), (3958492, &[14013, 14013, 14013]),
    (3958523, &[14006]), (CONSUMED, &[14105]),
    (3160028, &[14067]), (3958564, &[14067]), (3958629, &[13077]),
];

const CLEARS: &[(u32, &[u32])] = &[
    (3000024, &[14080]), (3000032, &[12340]), (3000041, &[13007]),
    (3030005, &[12400]), (HEWEYS_ESCAPE, &[13074]),
    (3110015, &[14045]), (3110017, &[14037]),
    (3958513, &[14028]), (3958520, &[14013]), (3160027, &[14075]),
    (3958644, &[13076]),
];

const CATASTROPHE: u32 = 3_957_934;
// The late Ninja chapter spans both dungeon doors and single-room starters.
const NINJA_BOUNTIES: &[(u32, &[u32])] = &[
    (3958601, &[14057]), (3958602, &[13052]), (3958603, &[14012]),
    (3958604, &[13032]), (3958606, &[14024]), (3958607, &[13050]),
    (3958608, &[14008]), (3958611, &[14011]), (3958612, &[14100]),
    (3958613, &[14090]), (3958614, &[14050]), (3958615, &[14067]),
    (3958616, &[13007]), (3958617, &[14075]), (3958618, &[14104]),
];

const CAMP_BATTLES: &[(u32, &[u32])] = &[
    (3957927, &[14116]), (3958510, &[14115]), (3958536, &[14115]), (3958537, &[14116]),
];

#[test]
fn ninja_bounties_require_the_named_enemy_and_return_to_the_giver() {
    check_battles(NINJA_BOUNTIES, "Ninja bounties");
}

#[test]
fn camp_bigfoot_defense_and_lair_pay_the_story_and_daily_clears() {
    check_battles(CAMP_BATTLES, "camp Bigfoot");
}

const SECRET_INGREDIENT: u32 = 3_958_158;
const EYE: u32 = 3_958_528;
const EGGS: u32 = 3_958_529;
const RUMOR: u32 = 3_958_530;
const THEORY: u32 = 3_958_531;
const EXPERTISE: u32 = 3_958_532;
const BOG_LOG: u32 = 3_958_533;
const CONSUMED: u32 = 3_958_534;
const DEAD_ENDS: u32 = 3_958_535;
const RISKY_RESEARCH: u32 = 3_090_030;
const MAC_ARTIFACT: u32 = 3_958_645;
const TOMMY_RESEARCH: u32 = 3_958_654;
const SAMPLES: &[(u32, &[u32])] = &[
    (3010013, &[13041]), (3010014, &[13075, 13075]),
    (3957980, &[14013]),
    (3958194, &[13032, 13032]),
    (3957859, &[14001]), (3090020, &[13007]), (3090025, &[14079]), (3150024, &[14072, 14008]),
    (3090012, &[14041]), (RISKY_RESEARCH, &[14064]), (3090031, &[14034]),
    (3958566, &[14029]), (3958539, &[14034]), (3958540, &[14034]),
    (3950218, &[14057]), (3958027, &[14057]), (3958550, &[14050]),
    (3958551, &[14050, 14050]), (3958560, &[14067]), (3958561, &[14067]),
    (3090032, &[13050, 13050]),
    (3090024, &[13052; 7]), (3958590, &[13052]), (3958591, &[13052]),
    (3958570, &[14023]), (3958571, &[14023]), (3958572, &[14023; 3]),
    (3958600, &[14039]), (3958605, &[14039]),
    (3958621, &[13077; 2]), (3958624, &[13077]), (3958625, &[13077]),
    (3958632, &[13077]), (3958652, &[13077]),
    (MAC_ARTIFACT, &[13076]), (3958649, &[13076]), (TOMMY_RESEARCH, &[13076]),
    (SECRET_INGREDIENT, &[14029]), (EYE, &[14072]), (EGGS, &[14072]), (THEORY, &[14072]),
];
const CRYSTALS: u32 = 3_957_936;
const COMBATING_THE_CRAY: u32 = 3_958_525;
const CAVE: &[(u32, &[u32])] = &[
    (3010016, &[14007]), (3030020, &[14007]), (3110005, &[14007; 3]),
    (3957622, &[14007]), (3957912, &[14007]), (CRYSTALS, &[14007]), (COMBATING_THE_CRAY, &[14007]),
];

const HUNTS: &[(u32, &[u32])] = &[
    (3110009, &[13003]), (3110010, &[14025]), (3160025, &[14106, 14047]),
    (3000061, &[13041]),
    (3090014, &[13041, 14029]),
    (3110021, &[14047]),
    (3150006, &[14043, 14022]),
    (3150023, &[14034, 14034, 14096]),
    (3030025, &[14099]), (3030026, &[14057]), (3090019, &[14057]),
    (3957924, &[14057]), (3958541, &[14057]), (3958562, &[13050]),
    (3958592, &[13052]), (3958593, &[13052]),
    (3160018, &[14044, 14044, 14045]), (3160020, &[13019]), (3160022, &[14025]),
    (3958573, &[14023, 14024, 14016]), (3160031, &[14023, 14023, 13072]),
    (3958563, &[14003, 14003, 14003, 14003]),
    (3958565, &[14029]), (3958538, &[14029]),
    (3110025, &[14049, 14050, 14050]),
    (3957299, &[14003, 14016]),
    (3957319, &[14003]),
    (3957451, &[14066]),
    (3957514, &[14070, 14070]),
    (3958139, &[14042]),
    (3958100, &[14029]),
    (3958491, &[14029]),
];

const FIELD_RUNS: &[(u32, &[u32])] = &[
    (3090008, &[12301]),
    (3090015, &[14017]),
    (3110002, &[96]),
    (3957951, &[12302]),
    (3160011, &[14091, 96, 12302]),
    (3150014, &[14003]),
    (3150011, &[14087, 14087, 14085]), (3010020, &[14006]),
];

// Visit a second fight with the same enemy before the actual destination.
const DROPS: &[(u32, &[u32])] = &[
    (3090009, &[14043]), (3090010, &[14029]), (3957502, &[14043]), (3957507, &[13003]),
    (3957541, &[13072]), (3958504, &[14027]), (3958506, &[14075]), (3958507, &[14006]),
];

fn drop_kinds(id: u32) -> &'static [u32] {
    match id {
        3090009 => &[1404301, 1404313],
        3090010 => &[1402901, 1402902, 1402903, 1402919],
        3957502 => &[1404301, 930012],
        3957507 => &[1300319],
        3957541 => &[930072],
        3958504 => &[950061],
        3958506 => &[1407501],
        3958507 => &[930038, 930008, 950015],
        _ => &[],
    }
}

#[test]
fn dungeon_drops_credit_their_own_fight_and_pay_once() {
    check_battles(DROPS, "encounter drops");
}

pub(super) fn route(id: u32) -> Option<&'static [u32]> {
    match id {
        CATASTROPHE => return Some(&[14086]),
        3030012 => return Some(&[12365]),
        3030023 => return Some(&[14025]),
        3030022 => return Some(&[14010, 14038, 14038]),
        3030036 => return Some(&[14040, 14041]),
        3030038 => return Some(&[14112]),
        3030040 => return Some(&[14008]),
        3030042 => return Some(&[14008, 14008, 14008, 14052]),
        3010005 => return Some(&[14076]),
        3010007 | 3010008 | 3010011 => return Some(&[14010]),
        3030043 => return Some(&[14045, 13052]),
        3010010 => return Some(&[14017, 13003, 13003, 13003]),
        3010026 => return Some(&[14050]),
        3010027 => return Some(&[14011]),
        3010028 => return Some(&[14012, 14012]),
        3010031 => return Some(&[14011, 14012]),
        3010032 => return Some(&[14003]),
        3010033 => return Some(&[14119]),
        3010034 => return Some(&[14008]),
        3150002 => return Some(&[14055]),
        3150003 => return Some(&[14013]),
        3090002 => return Some(&[13003]),
        3110011 => return Some(&[14044]),
        3110014 => return Some(&[14006, 14083]),
        3110019 => return Some(&[14082, 14037, 14037, 14037]),
        3110023 => return Some(&[14016]),
        3160012 => return Some(&[14013]),
        3160014 => return Some(&[14118]),
        3160015 => return Some(&[14037]),
        3160032 => return Some(&[14072]),
        3160033 => return Some(&[14003]),
        _ => {}
    }
    [ROUTES, BOSS_ROUTES, CLEARS, CAVE, SAMPLES, HUNTS, FIELD_RUNS, DROPS,
        NINJA_BOUNTIES, CAMP_BATTLES, FORKPATH, world_hunts::ROUTES]
        .into_iter().flatten().find(|r| r.0 == id).map(|r| r.1)
}

#[test]
fn field_hunts_reach_their_own_end_screen_and_pay_once() {
    check_battles(FIELD_RUNS, "field hunt");
}

#[test]
fn dungeon_hunts_reach_their_own_end_screen_and_pay_once() {
    check_battles(HUNTS, "dungeon hunt");
}

#[test]
fn cracked_claw_dailies_reach_their_own_end_screen_and_pay_once() {
    check_battles(CAVE, "Cracked Claw");
}

#[test]
fn dungeon_samples_survive_leaving_before_the_boss_and_pay_once() {
    check_battles(SAMPLES, "dungeon visits and pickups");
}

#[test]
fn chicory_asks_for_four_samples_in_one_cavern_visit() {
    use npc_quest_chain::{pickups, seed_quest};
    const QUEST: u32 = 3_958_194;
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let (mut state, _) = shipped().eligible(&fixture.game(None).state(), &[QUEST]);
    seed_quest(&mut state, QUEST, QuestStatus::Active, &[0, 0, 0]);
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    let door = DOORS.entrances.iter().find(|d| d.fight == Some(13032)).unwrap();
    let at = character_at_for(CHARACTER, 0, door.at);
    let mut game = fixture.game(Some(state));
    let mut now = 1000;
    game.initialize_world(&at, now).unwrap();
    assert_eq!(game.npc_model(9_500_000_101), None);
    let mut select = vec![47, 0, 12];
    select.extend(QUEST.to_le_bytes());
    let selected = send(&mut game, &at, &select, now + 1);
    assert!(selected.replies.iter().any(|p| p.starts_with(&[47, 0, 14, 1])
        && p.get(16..24) == Some(door.guid.to_le_bytes().as_slice())));
    let mut arena = quest_battle::enter(&mut game, &at, door.guid, QUEST, &mut now);
    let chicory = pickups("quest-chicory-q3958194").remove(0);
    let samples = pickups("quest-spotted-mushrooms-q3958194");
    arena.position = samples[0].position;
    game.update_npc_visibility(&arena).unwrap();
    assert!(!game.npc_table().unwrap().visible().contains(&samples[0].guid));
    assert!(!send(&mut game, &arena, &npc_interact(samples[0].guid), now + 1).changed);
    arena.position = chicory.position;
    game.update_npc_visibility(&arena).unwrap();
    let request = send(&mut game, &arena, &npc_interact(chicory.guid), now + 2);
    assert!(request.replies.contains(&osfr_tools::chat::string_say(chicory.guid, 5484)));
    assert_eq!(counts(&game, QUEST), [1, 0, 0]);
    for sample in samples.iter().skip(1) {
        arena.position = sample.position;
        game.update_npc_visibility(&arena).unwrap();
        now += 100;
        assert!(send(&mut game, &arena, &npc_interact(sample.guid), now).changed);
    }
    arena.position = samples[0].position;
    game.update_npc_visibility(&arena).unwrap();
    assert!(!game.npc_table().unwrap().visible().contains(&samples[0].guid));
    quest_battle::leave(&mut game, &arena, &mut now);
    assert_eq!(counts(&game, QUEST), [1, 4, 0]);
}
#[test]
fn mac_and_tommy_inspect_one_dais_in_separate_clicks() {
    use npc_quest_chain::{added, pickups, quest_abandon, removed, seed_quest};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let (mut state, _) = shipped().eligible(&fixture.game(None).state(), &[MAC_ARTIFACT, TOMMY_RESEARCH]);
    seed_quest(&mut state, MAC_ARTIFACT, QuestStatus::Active, &[0, 0]);
    seed_quest(&mut state, TOMMY_RESEARCH, QuestStatus::Active, &[0, 0, 0]);
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));

    let door = DOORS.entrances.iter().find(|d| d.fight == Some(13076)).unwrap();
    let fight = FIGHTS.iter().find(|f| f.id == 13076).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), character_at_for(CHARACTER, 0, door.at));
    client.game.initialize_world(&client.at, client.now).unwrap();
    let mut arena = quest_battle::enter(&mut client.game, &client.at, door.guid, MAC_ARTIFACT, &mut client.now);
    let mac = pickups("quest-temple-precursor-artifact").remove(0);
    let tommy = pickups("quest-temple-tommy-research").remove(0);
    assert_eq!(mac.position, tommy.position);
    arena.position = mac.position;
    client.game.update_npc_visibility(&arena).unwrap();
    let visible = client.game.npc_table().unwrap().visible();
    assert!(visible.contains(&mac.guid) && !visible.contains(&tommy.guid));

    // (R) Abandoning the first inspection exposes the second without a reload,
    // but it does not bypass Venoxa or spend the second click.
    {
        let mut abandoned = client.game.clone();
        let drop = send(&mut abandoned, &arena, &quest_abandon(MAC_ARTIFACT), client.now);
        assert!(removed(&drop, mac.guid) && added(&drop, tommy.guid));
        let early = send(&mut abandoned, &arena, &npc_interact(tommy.guid), client.now + 1);
        assert!(npc_quest_chain::said(&early, "Venoxa"));
        assert_eq!(counts(&abandoned, TOMMY_RESEARCH), [0, 0, 0]);
    }

    client.kill_named(&mut arena, fight, "garros");
    client.kill_named(&mut arena, fight, "venoxa");
    arena.position = mac.position;
    client.game.update_npc_visibility(&arena).unwrap();
    client.game.take_group_credits();
    let hidden = send(&mut client.game, &arena, &npc_interact(tommy.guid), client.now + 1);
    assert!(!hidden.changed);
    assert_eq!(counts(&client.game, MAC_ARTIFACT), [0, 0]);
    assert_eq!(counts(&client.game, TOMMY_RESEARCH), [0, 0, 0]);
    let first = send(&mut client.game, &arena, &npc_interact(mac.guid), client.now + 2);
    assert!(removed(&first, mac.guid) && added(&first, tommy.guid));
    assert_eq!(counts(&client.game, MAC_ARTIFACT), [1, 0]);
    assert_eq!(counts(&client.game, TOMMY_RESEARCH), [0, 0, 0]);
    assert!(!send(&mut client.game, &arena, &npc_interact(mac.guid), client.now + 3).changed);
    let second = send(&mut client.game, &arena, &npc_interact(tommy.guid), client.now + 4);
    assert!(removed(&second, tommy.guid) && !added(&second, mac.guid));
    assert_eq!(counts(&client.game, MAC_ARTIFACT), [1, 0]);
    assert_eq!(counts(&client.game, TOMMY_RESEARCH), [1, 0, 0]);
    assert!(client.game.take_group_credits().is_empty());
}

pub(super) fn fight_step(goal: &serde_json::Value) -> bool {
    matches!(goal["kind"].as_str(), Some("defeat" | "complete_dungeon"))
        || goal["node_type"] == "quest-fragments-of-crystal-q3957936"
        || goal["node_type"].as_str().is_some_and(|key| key.starts_with("quest-vale-private-"))
        || matches!(goal["node_type"].as_str(), Some("quest-flower-sample-q3958158" | "quest-eye-of-necrosis"
            | "quest-small-spider-egg" | "quest-mysterious-rock" | "quest-clovers-gear-q3090012"
            | "quest-cray-eggs-q3090030"
            | "quest-chicory-q3958194" | "quest-spotted-mushrooms-q3958194"
            | "quest-morgan-q3950218" | "quest-bowl-of-curds-q3958027" | "quest-spider-cage-q3958550"
            | "quest-sleepy-spider-q3958551" | "quest-joey-q3958560" | "quest-dirt-pile-q3958561"
            | "quest-injured-bixie-q3090002"
            | "quest-wounded-chugawug-q3090032" | "quest-weapon-crate-q3090032"
            | "quest-vale-strange-artifact" | "quest-vale-thirty-point-buck"
            | "quest-druid-stone-q3958570" | "quest-rare-flower-q3958571"
            | "quest-eggs-q3957859" | "quest-spirit-container-q3150024"
            | "quest-mineral-water-q3957980"
            | "quest-shadow-clue-q3110011"
            | "quest-yaren-ice-q3160012"
            | "quest-morgulg-wand-q3160015"
            | "quest-dewpetal-leaves-q3090020" | "quest-stolen-paddles-q3090025"
            | "quest-vicki-arrows-q3010013" | "quest-vicki-bow-q3010014"
            | "quest-ruthenium-q3010032"
            | "quest-tanglewood-axes"
            | "quest-oasis-razorthorn-cactus" | "quest-oasis-wrecked-bike"
            | "quest-oasis-water" | "quest-oasis-scrap-wood"
            | "quest-temple-precursor-artifact" | "quest-temple-tommy-research" | "quest-temple-boril-greybeard"
            | "quest-ice-lotus-q3090031" | "quest-bixie-plans-q3958537" | "quest-snow-turnips-q3958539"))
        || (goal["kind"] == "interact_actor" && goal["actor_kind_id"] == 1403410)
        || (goal["kind"] == "visit_position" && matches!(goal["zone_id"].as_u64(), Some(1222 | 256671)))
        || (goal["kind"] == "use_ability" && goal["ability_id"] == 62006)
        || (goal["kind"] == "any_of" && goal["alternatives"][0]["kind"] == "complete_dungeon")
}

#[test]
fn dungeon_clears_reach_their_own_end_screen_and_pay_once() {
    check_battles(CLEARS, "dungeon completion");
}

#[test]
fn battle_quests_reach_their_own_end_screen_and_pay_once() {
    check_battles(ROUTES, "wave battle");
}

#[test]
fn forkpath_six_battles_pay_each_medal_once_and_finish_snowhill_protector() {
    use npc_quest_chain::{end_screen_reward, finish_quest, pending_turnin, release_end_screen, talk};
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};

    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    let book = shipped();
    let (at, giver) = book.giver(CHARACTER, 9_500_000_753).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at.clone());
    let owned = |game: &Gameplay, item| gateway_vendor::count_definition(game.inventory_state(), item);

    // One character earns the chain, including both pre-existing medals.
    for (id, intro, summary, closing, item, kills) in [
        (3957586, 392134, 93359, 93360, 1842, 5),
        (3957410, 389426, 389428, 389429, 1843, 12),
        (3958678, 389430, 389432, 389433, 1844, 14),
        (3958679, 389434, 389436, 389437, 1845, 25),
        (3958680, 389438, 389440, 389441, 1846, 1),
        (3958681, 389442, 389444, 389445, 1847, 30),
    ] {
        client.game.initialize_world(&at, client.now).unwrap();
        client.approach(at.clone());
        let member = item >= 1844;
        if member {
            let mut visitor = client.game.clone();
            visitor.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default()));
            npc_quest_chain::assert_no_offer(&mut visitor, &at, giver, &mut client.now, "member chapter");
        }
        let Step::Offer(offer) = client.step(giver).unwrap() else { panic!("missing Forkpath quest {id}") };
        book.check_offer(9_500_000_753, &offer).unwrap();
        let card = offer.1;
        assert_eq!((card.quest_id, card.members_only), (id, member));
        assert_eq!((card.intro_text_string_id, card.description_string_id), (intro, summary));
        assert!(client.send(quest_reply(id, true)).unwrap().changed);
        let quest = &book.records[&id];
        let step = usize::from(id == 3958678);
        if id == 3957410 {
            // A separate player can start Petty Yetis on the Snowy Canyon road.
            // Opening that card must not itself award a kill or start the level 13 dungeon.
            let mut road = client.game.clone();
            let mut now = client.now;
            let canyon = DOORS.entrances.iter().find(|d| d.id == "snowy_canyon").unwrap();
            let mut view = osfr_tools::world::NpcVisibility::load(&content_dir()).unwrap();
            let yeti = view.update(0, canyon.at).unwrap().iter()
                .filter_map(|packet| osfr_tools::startup_world::parse_add_npc(packet).ok())
                .find(|npc| npc.name_string_id == 116212 && npc.is_interactable == 1)
                .expect("clickable Frosty Yeti outside Snowy Canyon");
            let [x, y, z, _] = yeti.position;
            assert!(z < canyon.at[2] - 3.0 && (x - canyon.at[0]).hypot(z - canyon.at[2]) < 15.0);
            let mut spot = at.clone();
            spot.position = [x, y, z + 2.0];
            road.initialize_world(&spot, now).unwrap();
            let mut arena = quest_battle::enter(&mut road, &spot, yeti.actor_id, id, &mut now);
            assert_eq!(arena.zone_id, 1240);
            quest_battle::kill(&mut road, &mut arena, &mut now);
            assert!(counts(&road, id)[0] > 0);
        }
        if id == 3958680 {
            let mut hut = Client::new(client.game.clone(), at.clone());
            hut.now = client.now;
            hut.fight_waves(quest, step, 14111);
            assert_eq!(counts(&hut.game, id), [1, 0], "the alternate Scout hut also counts");
        }
        client.fight_waves(quest, step, route(id).unwrap()[0]);
        let progress = counts(&client.game, id);
        assert_eq!(&progress[step..], &[kills, 0], "no turn-in at the exit");
        if step == 1 {
            assert_eq!(progress[0], 1, "investigated the toppled snowman");
        }
        client.approach(at.clone());
        client.now += 100;
        talk(&mut client.game, &at, giver, client.now);
        assert_eq!(pending_turnin(&client.game), Some(id));
        let end = release_end_screen(&mut client.game, &at, id, giver, closing, client.now + 2);
        let coins = if member { 49 } else { 15 };
        assert_eq!(end_screen_reward(&end), (coins, 0));
        assert_eq!(owned(&client.game, item), 0);
        assert_eq!(owned(&client.game, 68849), 0);
        client.now += 10;
        finish_quest(&mut client.game, &at, id, 43, coins, 0, client.now);
        client.reload_paid(&fixture, id);
        assert_packet_changes_nothing(&mut client.game, &at, &quest_end_reply(id), client.now + 1, "paid medal");
        let album = client.game.state().progression_extras.unwrap().collections;
        for medal in 1842..=1847 {
            assert_eq!(owned(&client.game, medal), u32::from(medal <= item));
            assert_eq!(album.is_collected(medal + 164), medal <= item);
        }
        assert_eq!(album.is_completed(283), item == 1847);
        assert_eq!(owned(&client.game, 68849), u32::from(item == 1847));
    }
}

#[test]
fn cook_off_catastrophe_returns_before_the_prince_falls_and_pays_only_at_tarisa() {
    use npc_quest_chain::{end_screen_reward, finish_quest, pending_turnin, release_end_screen, talk};
    use osfr_tools::event_calendar::{Mode, write_override};
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};

    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let live = fixture.open_live_events([]);
    write_override(&live, "seaside_summer_splash", Some(Mode::On)).unwrap();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(5));

    let book = shipped();
    let quest = &book.records[&CATASTROPHE];
    let (at, tarisa) = book.giver(CHARACTER, 9_000_000_213).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at.clone());
    client.game.set_event_clock(Some(gates::OPEN_MS));
    client.game.set_world_dir(Some(live)).unwrap();
    client.game.initialize_world(&at, client.now).unwrap();
    client.game.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default()));
    npc_quest_chain::assert_no_offer(&mut client.game, &at, tarisa, &mut client.now, "member errand");
    client.game.set_game_rules(GameRuleSet::default());
    let Step::Offer(offer) = client.step(tarisa).unwrap() else { panic!("Tarisa did not offer the hunt") };
    book.check_offer(quest.giver_npc_id, &offer).unwrap();
    assert_eq!(offer.1.quest_id, CATASTROPHE);
    assert!(offer.1.members_only);
    let prizes = |game: &Gameplay| {
        [57020, 60255, 15921].map(|item| gateway_vendor::count_definition(game.inventory_state(), item))
    };
    let [candles, stickers, shop_candles] = prizes(&client.game);
    client.now += 10;
    accept(&mut client.game, &at, CATASTROPHE, client.now);
    assert_eq!(counts(&client.game, CATASTROPHE), [0, 0]);
    client.fight_waves(quest, 0, route(CATASTROPHE).unwrap()[0]);
    assert_eq!(counts(&client.game, CATASTROPHE), [8, 0]);
    assert_eq!(pending_turnin(&client.game), None);

    client.now += 10;
    talk(&mut client.game, &at, tarisa, client.now);
    assert_eq!(pending_turnin(&client.game), Some(CATASTROPHE));
    let end = release_end_screen(&mut client.game, &at, CATASTROPHE, tarisa, 400104, client.now + 2);
    assert_eq!(end_screen_reward(&end), (0, 0));
    assert_eq!(prizes(&client.game), [candles, stickers, shop_candles]);
    finish_quest(&mut client.game, &at, CATASTROPHE, 43, 0, 0, client.now + 10);
    let paid = [candles + 1, stickers + 1, shop_candles];
    assert_eq!(prizes(&client.game), paid);
    assert_packet_changes_nothing(&mut client.game, &at, &quest_end_reply(CATASTROPHE),
        client.now + 20, "repeat claim");

    // Check both sides of the cooldown without another full battle.
    let due = gates::OPEN_MS + u64::from(book.engine.repeat_hours(CATASTROPHE).unwrap()) * 3_600_000;
    let mut next = gates::replay(&fixture, client.game.state(), quest, due, at);
    assert_eq!(prizes(&next.game), paid);
    assert_eq!(next.game.state().npc_quests.unwrap().completions(CATASTROPHE), 1);
    next.walk(tarisa, Some(CATASTROPHE)).unwrap();
    accept(&mut next.game, &next.at, CATASTROPHE, next.now + 10);
    assert_eq!(counts(&next.game, CATASTROPHE), [0, 0]);
    assert_eq!(prizes(&next.game), paid);
}

#[test]
fn cook_off_tarisa_reward_wells_on_preaccepted_and_offer_reload_paths() {
    use npc_quest_chain::{end_screen_from, has_family, pending_turnin, talk};
    use osfr_tools::inventory::Inventory;

    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let book = shipped();
    let quest = &book.records[&CATASTROPHE];
    let (at, tarisa) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
    let catalogue = Inventory::load(&content_dir().with_file_name("release"), None).unwrap();
    let prizes = |game: &Gameplay| {
        [57020, 60255, 15921].map(|id| gateway_vendor::count_definition(game.inventory_state(), id))
    };
    // ClientRewardBundle 008e7930 (startup_selfdata::parse_reward_bundle and
    // mystery_chest): type 1 has a counted description, then color, member flag
    // and, on success, the instance word. Don't assume a fixed packet or row size.
    let check_items = |stage: &str, body: &[u8]| {
        let word = |bytes: &[u8], at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!(body[0], 1, "{stage}: unsuccessful bundle");
        assert_eq!(word(body, 61), 2, "{stage}: candle and sticker");
        let mut row = &body[65..];
        for id in [57020, 60255] {
            let item = catalogue.presentation(id).unwrap();
            assert_eq!(catalogue.definition_gender(id), Some(0), "unisex prize {id}");
            assert_eq!((word(row, 0), row[4]), (1, 0), "{stage}: visible item {id}");
            assert_eq!((word(row, 5), word(row, 9), word(row, 13)),
                (item.icon_id, item.icon_tint, item.name_id), "{stage}: presentation of {id}");
            assert_eq!((word(row, 17), word(row, 21)), (1, id), "{stage}: stack and definition");
            let instance = 29 + 4 + usize::try_from(word(row, 29)).unwrap() + 5;
            assert_eq!(word(row, instance), 0, "{stage}: no owned instance yet");
            row = &row[instance + 4..];
        }
    };

    book.visit_layers(&fixture, &[CATASTROPHE], true, |base, _| {
        for (identity, preaccepted) in [(style_card_fixture::boy(), true), (style_card_fixture::girl(), false)] {
            let mut client = Client::new(base.clone(), at.clone());
            let login = |client: &mut Client| {
                client.game.apply_identity(&identity).unwrap();
                client.game.open_quests_directly();
                client.now += 10;
                client.game.initialize_world(&at, client.now).unwrap()
            };
            let reconnect = |client: &mut Client| {
                client.game = fixture.reload_serialized(&client.game);
                client.game.set_event_clock(Some(gates::OPEN_MS));
                client.game.set_world_dir(Some(fixture.path().join("live"))).unwrap();
                let loaded = login(client);
                assert!(!loaded.replies.iter().any(|p| has_family(p, 49, 3, Some(CATASTROPHE))),
                    "a restored quest must not restart");
                assert!(!loaded.replies.iter().any(|p| has_family(p, 49, 13, Some(CATASTROPHE))));
            };
            login(&mut client);
            let before = prizes(&client.game);
            let offered = talk(&mut client.game, &at, tarisa, client.now + 10);
            let card = offered.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok())
                .expect("Tarisa's direct 49/1");
            assert_eq!(card.quest_id, CATASTROPHE);
            check_items("49/1", &card.reward_bundle_body);
            client.now += 20;
            accept(&mut client.game, &at, CATASTROPHE, client.now);
            if preaccepted {
                reconnect(&mut client);
            }
            assert_eq!(counts(&client.game, CATASTROPHE), [0, 0]);
            client.play_waves(quest, 0, route(CATASTROPHE).unwrap()[0], false);
            if !preaccepted {
                reconnect(&mut client);
            }
            assert_eq!(counts(&client.game, CATASTROPHE), [8, 0]);
            assert_eq!(pending_turnin(&client.game), None);
            let check_end = |out: Outcome, stage: &str| {
                assert_eq!(out.replies.iter().filter(|p| has_family(p, 49, 13, None)).count(), 1, "{stage}");
                let end = end_screen_from(out, CATASTROPHE, tarisa, quest.end_text_string_id);
                // QuestEndPacket 00c7b990: bundle after the animation, before the final float.
                println!("Tarisa gender={} preaccepted={preaccepted} {stage}: {} bytes", identity.gender, end.len());
                check_items(stage, &end[26..end.len() - 4]);
            };
            client.now += 10;
            check_end(talk(&mut client.game, &at, tarisa, client.now), "direct 49/13");
            assert_eq!(pending_turnin(&client.game), Some(CATASTROPHE));
            assert_eq!(prizes(&client.game), before);
            if !preaccepted {
                reconnect(&mut client);
                let replies = client.game.update_npc_visibility(&at).unwrap();
                let spawn = replies.iter().position(|p| p.starts_with(&[35, 0, 2, 0])
                    && p[4..12] == tarisa.to_le_bytes()).expect("Tarisa's 35/2");
                assert!(replies[spawn + 1..].iter().any(|p| has_family(p, 49, 13, Some(CATASTROPHE))));
                check_end(Outcome { replies, ..Outcome::default() }, "pending 49/13");
                assert_eq!(prizes(&client.game), before);
            }

            // Direct Thanks can immediately offer Cook-off Contest; only count this claim.
            let claim = quest_end_reply(CATASTROPHE);
            let paid = send(&mut client.game, &at, &claim, client.now + 10);
            assert!(paid.replies.iter().any(|p| has_family(p, 49, 4, Some(CATASTROPHE))));
            assert_eq!(pending_turnin(&client.game), None);
            assert_eq!(client.game.state().npc_quests.unwrap().completions(CATASTROPHE), 1);
            assert_eq!(prizes(&client.game), [before[0] + 1, before[1] + 1, before[2]]);
            assert_packet_changes_nothing(&mut client.game, &at, &claim, client.now + 20, "duplicate Thanks");
        }
    });
}

#[test]
fn boss_quests_reach_their_own_end_screen_and_pay_once() {
    check_battles(BOSS_ROUTES, "boss battle");
}

use quest_battle::add_battles;

#[test]
fn jeni_and_sampson_keep_the_investigation_in_snowhill() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3030032]);
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(11));
    let nodes = std::cell::OnceCell::new();
    let mut client = Client::new(fixture.game(Some(state)), book.giver(CHARACTER, 9_000_000_143).unwrap().0);
    let ring = |c: &Client| gateway_vendor::count_definition(c.game.inventory_state(), 75262);
    let before = ring(&client);
    for id in [3030032, 3030033, 3030034] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
    }
    assert_eq!(ring(&client), before + 1);
}

fn add_combat_kits(fixture: &Fixture) {
    for name in ["weapon_kits.json", "status_effects.json", "combat_wire.json", "power_ups.json"] {
        fixture.copy_content(name);
    }
}

#[test]
fn sampson_opens_after_his_reply_and_the_mayor_sends_us_back_to_jeni() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3030038]);
    seed_active_profile(&mut state, 43, &[11]);
    quest_loadout::equip_weapon_id(&mut state, 43, 75042);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(15));
    let (at, _) = book.giver(CHARACTER, 9_000_000_143).unwrap();
    let mut other = state.clone();
    let mut client = Client::new(fixture.game(Some(state)), at);
    let nodes = std::cell::OnceCell::new();
    assert!(!client.game.can_join_group_battle(14112));
    for id in [3030038, 3030039, 3030040] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert!(!client.game.can_join_group_battle(14112));
    }
    // Re-enter the same interaction on a different job at the duel step.
    npc_quest_chain::seed_quest(&mut other, 3030038, QuestStatus::Active, &[1, 0, 0]);
    // A reconnect on the second step restores the swords instead of the talk icon.
    let mut resumed = fixture.game(Some(other.clone()));
    let (mut point, guid) = book.giver(CHARACTER, 9_500_000_767).unwrap();
    point.zone_id = 0; // Snowhill's region is not a separate instance.
    let ready = resumed.update_npc_visibility(&point).unwrap();
    assert!(quest_marker_packets::spawn_index(&ready, guid).is_some(), "Sampson in view");
    let (icons, _) = quest_marker_packets::markers(&ready);
    assert!(icons.iter().any(|m| m.guid == guid && m.image == 24));
    other.profiles.as_mut().unwrap().active = 11;
    let (at, actor) = book.giver(CHARACTER, 9_500_000_767).unwrap();
    let mut medic = Client::new(fixture.game(Some(other)), at);
    medic.game.initialize_world(&medic.at, medic.now).unwrap();
    let refusal = medic.send(npc_interact(actor)).unwrap();
    assert!(npc_quest_chain::said(&refusal, "Put on your brawler gear"));
    assert!(!medic.game.can_join_group_battle(14112));
    assert_eq!(counts(&medic.game, 3030038), [1, 0, 0]);
}

#[test]
fn warrior_warm_up_and_four_haven_visits_lead_to_steele() {
    let fixture = battle_fixture().with_bulk_quests();
    fixture.copy_content(osfr_tools::sword_game::CONTENT_FILE);
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3150002]);
    seed_active_profile(&mut state, 32, &[]);
    quest_loadout::equip_weapon(&mut state, 32);
    let (at, _) = book.giver(CHARACTER, 9_000_000_076).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    let nodes = std::cell::OnceCell::new();
    for id in [3150002, 3150003, 3150004] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
    }
}
#[test]
fn hive_first_aid_needs_ten_separate_patients_before_naia_sends_us_to_gordon() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3090002]);
    seed_active_profile(&mut state, 11, &[]);
    quest_loadout::equip_weapon(&mut state, 11);
    let (at, naia) = book.giver(CHARACTER, 9_000_000_161).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at.clone());
    let nodes = std::cell::OnceCell::new();
    for id in [3090002, 3090003] {
        client.at = at.clone();
        play_route(&mut client, &book.records[&id], naia, &nodes, 1);
        client.reload_paid(&fixture, id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert!(client.game.state().npc_quests.unwrap().rescues.is_empty());
    }
}

#[test]
fn hive_treatment_is_personal_and_cannot_be_farmed_by_reentering() {
    use npc_quest_chain::{pickups, quest_abandon, seed_quest};
    use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let id = 3090002;
    let (mut state, _) = shipped().eligible(&fixture.game(None).state(), &[id]);
    seed_quest(&mut state, id, QuestStatus::Active, &[0, 0]);
    let door = DOORS.entrances.iter().find(|d| d.fight == Some(13003)).unwrap();
    let at = character_at_for(CHARACTER, 0, door.at);
    let patient = pickups("quest-injured-bixie-q3090002").remove(0);
    for job in [43, 11] {
        let mut save = state.clone();
        seed_active_profile(&mut save, job, &[]);
        quest_loadout::equip_weapon(&mut save, job);
        let mut game = fixture.game(Some(save));
        let mut now = 1000;
        game.initialize_world(&at, now).unwrap();
        let mut arena = quest_battle::enter(&mut game, &at, door.guid, id, &mut now);
        arena.position = patient.position;
        game.update_npc_visibility(&arena).unwrap();
        let cast = encode_client_request_start_ability(1, 3, Target::Guid(patient.guid));
        now += 100;
        send(&mut game, &arena, &cast, now);
        if job != 11 {
            assert_eq!(counts(&game, id), [0, 0]);
            continue;
        }
        assert_eq!(counts(&game, id), [1, 0]);
        quest_battle::leave(&mut game, &arena, &mut now);
        game = fixture.reload_serialized(&game);
        game.initialize_world(&at, now).unwrap();
        arena = quest_battle::enter(&mut game, &at, door.guid, id, &mut now);
        arena.position = patient.position;
        game.update_npc_visibility(&arena).unwrap();
        assert!(!game.npc_table().unwrap().visible().contains(&patient.guid));
        send(&mut game, &arena, &cast, now + 16_000);
        assert_eq!(counts(&game, id), [1, 0]);
        send(&mut game, &arena, &quest_abandon(id), now + 16_100);
        assert_eq!(quest_status(&game, id), QuestStatus::Abandoned);
        assert!(game.state().npc_quests.unwrap().rescues.is_empty());
    }
}

#[test]
fn bat_cave_rescue_leads_to_ty_without_requiring_a_clear_or_a_bounty() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3110011]);
    seed_active_profile(&mut state, 2, &[]);
    quest_loadout::equip_weapon_id(&mut state, 2, 75097);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(2, curves[&2].xp_for(9));
    let (at, _) = book.giver(CHARACTER, 9_000_000_047).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    let boots = |c: &Client| gateway_vendor::count_definition(c.game.inventory_state(), 76221);
    let before = boots(&client);
    let nodes = std::cell::OnceCell::new();
    for id in [3110011, 3110012] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert_eq!(boots(&client), before + 1);
        assert!(client.game.state().npc_quests.unwrap().rescues.is_empty());
    }
    let (at, ty) = book.giver(CHARACTER, 9_000_000_223).unwrap();
    client.at = at;
    client.walk(ty, Some(3110013)).unwrap();
    assert_eq!(quest_status(&client.game, 3110013), QuestStatus::Offered);
}

#[test]
fn bat_cave_distinct_rescues_survive_reload_and_abandonment_releases_them() {
    use npc_quest_chain::{pickups, quest_abandon, seed_quest};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let id = 3110011;
    let (mut state, _) = shipped().eligible(&fixture.game(None).state(), &[id]);
    seed_quest(&mut state, id, QuestStatus::Active, &[1, 0, 0, 0]);
    let door = DOORS.entrances.iter().find(|d| d.fight == Some(14044)).unwrap();
    let at = character_at_for(CHARACTER, 0, door.at);
    let first = pickups("quest-shadow-travelers-q3110011").remove(0);
    let clue = pickups("quest-shadow-clue-q3110011").remove(0);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    for job in [43, 2] {
        let mut save = state.clone();
        seed_active_profile(&mut save, job, &[]);
        quest_loadout::equip_weapon(&mut save, job);
        save.profiles.as_mut().unwrap().experience.insert(job, curves[&job].xp_for(20));
        let mut game = fixture.game(Some(save));
        let mut now = 1000;
        game.initialize_world(&at, now).unwrap();
        let mut arena = quest_battle::enter(&mut game, &at, door.guid, id, &mut now);
        for node in [&clue, &first] {
            arena.position = node.position;
            game.update_npc_visibility(&arena).unwrap();
            now += 100;
            send(&mut game, &arena, &npc_interact(node.guid), now);
        }
        if job != 2 {
            assert_eq!(counts(&game, id), [1, 0, 0, 0]);
            continue;
        }
        assert_eq!(counts(&game, id), [1, 1, 1, 0]);
        quest_battle::leave(&mut game, &arena, &mut now);
        game = fixture.reload_serialized(&game);
        game.initialize_world(&at, now).unwrap();
        arena = quest_battle::enter(&mut game, &at, door.guid, id, &mut now);
        arena.position = first.position;
        game.update_npc_visibility(&arena).unwrap();
        assert!(!game.npc_table().unwrap().visible().contains(&first.guid));
        send(&mut game, &arena, &npc_interact(first.guid), now + 10);
        assert_eq!(counts(&game, id), [1, 1, 1, 0]);
        send(&mut game, &arena, &quest_abandon(id), now + 20);
        assert_eq!(quest_status(&game, id), QuestStatus::Abandoned);
        assert!(game.state().npc_quests.unwrap().rescues.is_empty());
    }
}

fn complete_contract(
    client: &mut Client,
    fixture: &Fixture,
    quest: &RawQuest,
    giver: u64,
    nodes: &std::cell::OnceCell<osfr_tools::harvest_nodes::GatheringNodes>,
) {
    let at = client.at.clone();
    client.game.set_event_clock(Some(gates::OPEN_MS));
    play_route(client, quest, giver, nodes, 1);
    let paid = fixture.paid_save(&client.game, &client.at, quest.id, 1, "story");
    let hours = shipped().engine.repeat_hours(quest.id).expect("daily contract");
    let due = gates::OPEN_MS + u64::from(hours) * 3_600_000;
    *client = gates::replay(fixture, paid, quest, due, at);
    play_route(client, quest, giver, nodes, 2);
    let paid = fixture.paid_save(&client.game, &client.at, quest.id, 2, "story");
    assert_eq!(paid.npc_quests.as_ref().unwrap().repeats.get(quest.id).unwrap().last * 1000, due);
    client.game = fixture.game(Some(paid));
}

#[test]
fn ree_contracts_open_during_training_and_count_the_right_enemies_across_visits() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    let nodes = std::cell::OnceCell::new();
    for (milestone, contract, level, blade) in [(3110013, 3110014, 9, 75097), (3110018, 3110019, 14, 75103)] {
        let (mut state, _) = book.eligible(&fixture.game(None).state(), &[milestone]);
        seed_active_profile(&mut state, 2, &[]);
        quest_loadout::equip_weapon_id(&mut state, 2, blade);
        state.profiles.as_mut().unwrap().experience.insert(2, curves[&2].xp_for(level));
        let (at, trainer) = book.giver(CHARACTER, book.records[&milestone].giver_npc_id).unwrap();
        let mut client = Client::new(fixture.game(Some(state)), at);
        client.walk(trainer, Some(milestone)).unwrap();
        assert!(client.send(quest_reply(milestone, true)).unwrap().changed);
        assert_eq!(counts(&client.game, milestone), [0, 0]);
        let quest = &book.records[&contract];
        let (at, ree) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        complete_contract(&mut client, &fixture, quest, ree, &nodes);
        assert_eq!(quest_status(&client.game, contract), QuestStatus::Completed);
        assert_eq!(quest_status(&client.game, milestone), QuestStatus::Active);
        assert_eq!(counts(&client.game, milestone)[0], 1, "Ree is not the trainer turn-in");
    }
}

#[test]
fn greenwood_archer_hunts_count_live_defeats_across_clears_then_pay_at_the_trainer() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let base = fixture.game(None).state();
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    let nodes = std::cell::OnceCell::new();
    for id in [3010005, 3010007, 3010008, 3010011] {
        let (mut state, _) = book.eligible(&base, &[id]);
        // Single-target Charged Shot keeps each threshold observable without
        // hitting the whole pack. No super is needed for Payback.
        quest_loadout::equip_weapon_id(&mut state, 35, 75022);
        state.profiles.as_mut().unwrap().experience.insert(35, curves[&35].xp_for(20));
        let quest = &book.records[&id];
        let trainer = if id == 3010005 { 9_000_000_387 } else { 9_000_000_106 };
        assert_eq!(quest.giver_npc_id, trainer);
        assert_eq!(quest.objectives.last().unwrap()["npc_id"], trainer);
        let (at, giver) = book.giver(CHARACTER, trainer).unwrap();
        let mut client = Client::new(fixture.game(Some(state)), at);
        play_route(&mut client, quest, giver, &nodes, 1);
        client.game = fixture.reload_serialized(&client.game);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert_eq!(client.game.state().npc_quests.unwrap().completions(id), 1);
    }
}

#[test]
fn eddie_offers_the_club_and_smuggler_contracts_while_training() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    for (gate, contract, level) in [(3010009, 3010010, 4), (3010030, 3010031, 15)] {
        let (mut state, _) = book.eligible(&fixture.game(None).state(), &[gate]);
        seed_active_profile(&mut state, 35, &[]);
        quest_loadout::equip_weapon(&mut state, 35);
        state.profiles.as_mut().unwrap().experience.insert(35, curves[&35].xp_for(level));
        let quest = &book.records[&contract];
        let (town, eddie) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        let mut client = Client::new(fixture.game(Some(state)), town.clone());
        assert!(client.walk(eddie, None).unwrap().iter().all(|offer| offer.1.quest_id != contract));
        let (at, trainer) = book.giver(CHARACTER, book.records[&gate].giver_npc_id).unwrap();
        client.at = at;
        client.walk(trainer, Some(gate)).unwrap();
        assert!(client.send(quest_reply(gate, true)).unwrap().changed);
        assert_eq!(counts(&client.game, gate), [0; 3]);
        client.at = town;
        complete_contract(&mut client, &fixture, quest, eddie, &std::cell::OnceCell::new());
        assert_eq!(quest_status(&client.game, contract), QuestStatus::Completed);
        assert_eq!(counts(&client.game, gate)[1..], [1, 0], "the trainer still needs the report");
    }
}

#[test]
fn fernando_contracts_open_during_training_and_pay_for_each_distinct_hunt() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let book = shipped();
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    add_combat_kits(&fixture);
    let nodes = std::cell::OnceCell::new();
    for (milestone, contract, level) in [(3030021, 3030022, 4), (3030035, 3030036, 11), (3030041, 3030042, 15)] {
        let (mut state, _) = book.eligible(&fixture.game(None).state(), &[milestone]);
        seed_active_profile(&mut state, 43, &[]);
        if level == 4 {
            quest_loadout::equip_weapon(&mut state, 43);
        } else {
            // Use Sweeps at the current weapon tier, not the starter mallet in a level-13 fort.
            quest_loadout::equip_weapon_id(&mut state, 43, if level == 11 { 75036 } else { 75042 });
        }
        state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(level));
        let (at, trainer) = book.giver(CHARACTER, book.records[&milestone].giver_npc_id).unwrap();
        let mut client = Client::new(fixture.game(Some(state)), at);
        client.walk(trainer, Some(milestone)).unwrap();
        assert!(client.send(quest_reply(milestone, true)).unwrap().changed);
        assert_eq!(counts(&client.game, milestone), [0, 0, 0]);
        let quest = &book.records[&contract];
        let (at, fernando) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        complete_contract(&mut client, &fixture, quest, fernando, &nodes);
        assert_eq!(quest_status(&client.game, contract), QuestStatus::Completed);
        assert_eq!(counts(&client.game, milestone)[1..], [1, 0], "training report remains separate");
    }
}

#[test]
fn merigold_to_andrew_pays_the_highroad_branch_and_requires_petras_silver() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let book = shipped();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(7));
    let nodes = std::cell::OnceCell::new();
    let mut client = Client::new(fixture.game(Some(state)), book.giver(CHARACTER, 9_000_000_402).unwrap().0);
    for id in [HEWEYS_ESCAPE, 3030011, 3030012, 3030013, 3030014, 3030020, 3030021, 3030023, 3030024] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        if id == 3030011 {
            assert_eq!(giver, 9_000_000_402, "Merigold, not the older Harold offer");
        }
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
    }
}

#[test]
fn yaren_needs_one_fireball_a_rescue_conversation_and_both_snowhill_reports() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3160012]);
    seed_active_profile(&mut state, 12, &[]);
    quest_loadout::equip_weapon(&mut state, 12);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(12, curves[&12].xp_for(5));
    let nodes = std::cell::OnceCell::new();
    let (at, _) = book.giver(CHARACTER, 9_000_000_324).unwrap();
    for (identity, fits, other) in [(style_card_fixture::boy(), 1687, 1642), (style_card_fixture::girl(), 1642, 1687)] {
        let mut client = Client::new(fixture.game(Some(state.clone())), at.clone());
        client.game.apply_identity(&identity).unwrap();
        let shoes = |c: &Client| [fits, other].map(|item| gateway_vendor::count_definition(c.game.inventory_state(), item));
        let [wearable, wrong] = shoes(&client);
        for id in [3160012, 3160013] {
            let quest = &book.records[&id];
            let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
            client.at = at;
            play_route(&mut client, quest, giver, &nodes, 1);
            client.reload_paid(&fixture, quest.id);
            client.game.apply_identity(&identity).unwrap();
            assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
            assert_eq!(shoes(&client), [wearable + 1, wrong], "one wearable pair, paid once");
        }
    }
}

#[test]
fn jarvies_soup_and_the_lost_wand_lead_back_to_osgood() {
    let geomancer = DOORS.entrances.iter().find(|d| d.fight == Some(14118)).unwrap();
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3160014]);
    seed_active_profile(&mut state, 12, &[]);
    quest_loadout::equip_weapon(&mut state, 12);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(12, curves[&12].xp_for(7));
    let nodes = std::cell::OnceCell::new();
    let (at, _) = book.giver(CHARACTER, 9_500_000_427).unwrap();
    for (identity, fits, other) in [(style_card_fixture::boy(), 12735, 12442), (style_card_fixture::girl(), 12442, 12735)] {
        let mut c = Client::new(fixture.game(Some(state.clone())), at.clone());
        c.game.apply_identity(&identity).unwrap();
        let items = |c: &Client| [fits, other, 75152].map(|id| gateway_vendor::count_definition(c.game.inventory_state(), id));
        let [legs, wrong, wands] = items(&c);
        assert_eq!(c.game.npc_model(9_600_000_315), None);
        assert_eq!(c.game.npc_model(9_000_000_154), Some(221));
        assert_eq!(c.game.npc_model(geomancer.guid), None);
        for id in [3160014, 3160015, 3160016] {
            let quest = &book.records[&id];
            let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
            c.at = at;
            play_route(&mut c, quest, giver, &nodes, 1);
            c.reload_paid(&fixture, quest.id);
            c.game.apply_identity(&identity).unwrap();
            assert_eq!(quest_status(&c.game, id), QuestStatus::Completed);
            assert_eq!(items(&c), [legs + 1, wrong, wands + u32::from(id >= 3160015)]);
            assert_eq!(c.game.npc_model(9_600_000_315), None);
            assert_eq!(c.game.npc_model(9_000_000_154), Some(221));
            assert_eq!(c.game.npc_model(geomancer.guid), None);
        }
        let (at, osgood) = book.giver(CHARACTER, 9_000_000_164).unwrap();
        c.at = at;
        c.walk(osgood, Some(3160017)).unwrap();
        assert_eq!(quest_status(&c.game, 3160017), QuestStatus::Offered);
    }
}

#[test]
fn lost_student_abandon_restores_the_home_student_and_closes_the_search() {
    use npc_quest_chain::{quest_abandon, seed_quest};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let (mut state, _) = shipped().eligible(&fixture.game(None).state(), &[3160015]);
    seed_active_profile(&mut state, 43, &[12]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    let (mut soup, _) = shipped().eligible(&fixture.game(None).state(), &[3160014]);
    seed_active_profile(&mut soup, 43, &[12]);
    quest_loadout::equip_weapon(&mut soup, 43);
    soup.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    seed_quest(&mut soup, 3160014, QuestStatus::Active, &[1, 1, 0, 0, 0, 0, 0]);
    let mut other = fixture.game(Some(soup));
    let geomancer = DOORS.entrances.iter().find(|d| d.fight == Some(14118)).unwrap();
    let fork = character_at_for(CHARACTER, 0, geomancer.at);
    other.initialize_world(&fork, 1000).unwrap();
    assert_eq!(other.npc_model(geomancer.guid), Some(191));
    let card = send(&mut other, &fork, &npc_interact(geomancer.guid), 1100);
    // The quest card can be previewed; the authoritative job check is on Go.
    let details = card.replies.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
    let go = send(&mut other, &fork, &quest_battle::battle::go(details), 1200);
    assert!(go.zoning.is_none());
    assert!(npc_quest_chain::said(&go, "not available"));
    assert_eq!(counts(&other, 3160014), [1, 1, 0, 0, 0, 0, 0]);
    seed_quest(&mut state, 3160015, QuestStatus::Active, &[1, 0, 0, 0]);
    let mut game = fixture.game(Some(state));
    let door = DOORS.entrances.iter().find(|d| d.fight == Some(14037)).unwrap();
    let at = character_at_for(CHARACTER, 0, door.at);
    let mut now = 1000;
    game.initialize_world(&at, now).unwrap();
    assert_eq!(game.npc_model(9_600_000_315), Some(221));
    assert_eq!(game.npc_model(9_000_000_154), None);
    let mut arena = quest_battle::enter(&mut game, &at, door.guid, 3160015, &mut now);
    let chest = npc_quest_chain::pickups("quest-morgulg-wand-q3160015").remove(0);
    arena.position = chest.position;
    game.update_npc_visibility(&arena).unwrap();
    let refused = send(&mut game, &arena, &npc_interact(chest.guid), now + 10);
    assert!(npc_quest_chain::said(&refused, "mission and job"));
    assert_eq!(counts(&game, 3160015), [1, 0, 0, 0]);
    send(&mut game, &arena, &quest_abandon(3160015), now + 20);
    assert_eq!(game.npc_model(chest.guid), None);
    assert_eq!(game.npc_model(9_600_000_315), None);
    assert_eq!(game.npc_model(9_000_000_154), Some(221));
}

#[test]
fn bullseye_returns_to_talk_then_bilter_pays_for_twelve_fort_seesharps() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3010033]);
    seed_active_profile(&mut state, 35, &[43]);
    quest_loadout::equip_weapon(&mut state, 35);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(35, curves[&35].xp_for(20));
    let (at, bullseye) = book.giver(CHARACTER, 9_600_000_003).unwrap();
    let mut wrong = state.clone();
    npc_quest_chain::seed_quest(&mut wrong, 3010033, QuestStatus::Active, &[0, 0]);
    wrong.profiles.as_mut().unwrap().active = 43;
    wrong.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    let member = GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default());
    let mut other = fixture.game(Some(wrong));
    other.set_game_rules(member.clone());
    assert!(!other.can_join_group_battle(14119), "Brawler entered an Archer duel");
    let mut client = Client::new(fixture.game(Some(state)), at);
    let nodes = std::cell::OnceCell::new();
    for id in [3010033, 3010034] {
        client.game.set_game_rules(member.clone());
        assert!(!client.game.can_join_group_battle(14119));
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        if id == 3010034 {
            complete_contract(&mut client, &fixture, quest, giver, &nodes);
        } else {
            play_route(&mut client, quest, giver, &nodes, 1);
            client.reload_paid(&fixture, quest.id);
        }
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert_eq!(client.game.npc_model(bullseye), Some(425));
        assert_eq!(gateway_vendor::count_definition(client.game.inventory_state(), 11453), 1);
    }
}

#[test]
fn bullseye_exchanges_six_clusters_and_one_paid_string_for_his_bow() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3010032]);
    seed_active_profile(&mut state, 35, &[]);
    quest_loadout::equip_weapon(&mut state, 35);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(35, curves[&35].xp_for(20));
    state.inventory.coins = 24_000;
    let quest = &book.records[&3010032];
    let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    client.game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default()));
    assert_eq!(client.game.npc_model(giver), Some(425));
    play_route(&mut client, quest, giver, &std::cell::OnceCell::new(), 1);
    client.reload_paid(&fixture, quest.id);
    assert_eq!(quest_status(&client.game, quest.id), QuestStatus::Completed);
    let bag = client.game.inventory_state();
    assert_eq!(bag.coins, 12_000);
    assert_eq!(gateway_vendor::count_definition(bag, 45094), 0);
    assert_eq!(gateway_vendor::count_definition(bag, 48321), 1);
}

#[test]
fn paying_your_dues_requires_both_hunts_and_smittys_handle_before_the_rumbler() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let quest = &book.records[&3030043];
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[quest.id]);
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon_id(&mut state, 43, 75042);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    state.inventory.coins = 24_000;
    let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    client.game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default()));
    let owned = |c: &Client| gateway_vendor::count_definition(c.game.inventory_state(), 48320);
    let before = owned(&client);
    play_route(&mut client, quest, giver, &std::cell::OnceCell::new(), 1);
    let wallet = client.game.inventory_state().coins;
    client.reload_paid(&fixture, quest.id);
    assert_eq!(quest_status(&client.game, quest.id), QuestStatus::Completed);
    assert_eq!(counts(&client.game, quest.id), [10, 10, 1, 1, 1]);
    assert_eq!(client.game.inventory_state().coins, wallet);
    assert_eq!(owned(&client), before + 1);
}

#[test]
fn ironfist_to_hailstorm_keeps_sven_missing_until_karin_receives_the_report() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3160032]);
    seed_active_profile(&mut state, 12, &[]);
    quest_loadout::equip_weapon(&mut state, 12);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(12, curves[&12].xp_for(20));
    let nodes = std::cell::OnceCell::new();
    let (at, sven) = book.giver(CHARACTER, 9_000_000_209).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    assert_eq!(client.game.npc_model(sven), Some(312));
    for id in [3160032, 3160033] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        assert_eq!(client.game.npc_model(sven), (id == 3160033).then_some(312));
        // Fardreamer is an unmodeled reference, not a second outdoor actor.
        assert_eq!(client.game.npc_model(9_500_000_221), None);
    }
}

#[test]
fn michi_sends_us_to_howling_hills_only_after_catching_nenjai() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    fixture.copy_content("world_challenges.json");
    fixture.copy_content("quest_nodes.json");
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3110022]);
    seed_active_profile(&mut state, 2, &[]);
    quest_loadout::equip_weapon_id(&mut state, 2, 75103);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(2, curves[&2].xp_for(16));
    let nodes = std::cell::OnceCell::new();
    let (at, michi) = book.giver(CHARACTER, 9_000_000_151).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at.clone());
    let pieces = |c: &Client| [76250, 76254].map(|item| gateway_vendor::count_definition(c.game.inventory_state(), item));
    let before = pieces(&client);
    for id in [3110022, 3110023] {
        client.at = at.clone();
        play_route(&mut client, &book.records[&id], michi, &nodes, 1);
        client.reload_paid(&fixture, id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
    }
    assert_eq!(pieces(&client), before.map(|count| count + 1));
    client.at = at;
    client.walk(michi, Some(3110024)).unwrap();
}

#[test]
fn buyers_to_bullseye_tracks_the_hidden_pair_and_both_vale_bosses() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    add_combat_kits(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3010026]);
    seed_active_profile(&mut state, 35, &[]);
    quest_loadout::equip_weapon(&mut state, 35);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(35, curves[&35].xp_for(15));
    let nodes = std::cell::OnceCell::new();
    let mut client = Client::new(fixture.game(Some(state)), book.giver(CHARACTER, 9_000_000_029).unwrap().0);
    for (id, gear) in [(3010026, &[4300, 11898][..]), (3010027, &[11364, 10816]),
                       (3010028, &[1262]), (3010029, &[10813, 1345])] {
        let q = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, q.giver_npc_id).unwrap();
        client.at = at;
        let owned = |c: &Client, item| gateway_vendor::count_definition(c.game.inventory_state(), item);
        let before: Vec<_> = gear.iter().map(|&item| owned(&client, item)).collect();
        assert_eq!(client.game.npc_model(9_500_000_229), None);
        assert_eq!(client.game.npc_model(9_500_002_006), None);
        play_route(&mut client, q, giver, &nodes, 1);
        client.reload_paid(&fixture, q.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        for (&item, old) in gear.iter().zip(before) {
            assert_eq!(owned(&client, item), old + 1, "quest {id} item {item}");
        }
    }
    // CD2oXtJ60PA 16s: Eddie checked before the player reaches rank twenty.
    let (at, bullseye) = book.giver(CHARACTER, 9_600_000_003).unwrap();
    client.at = at;
    client.walk(bullseye, Some(3010030)).unwrap();
    client.send(quest_reply(3010030, true)).unwrap();
    let (town, eddie) = book.giver(CHARACTER, 9_500_000_245).unwrap();
    npc_quest_chain::talk(&mut client.game, &town, eddie, client.now + 10);
    assert_eq!(counts(&client.game, 3010030), [0, 1, 0]);
    client.cross_rank_gate(3010030, 0, &book.records[&3010030].objectives[0]);
    npc_quest_chain::talk(&mut client.game, &client.at, bullseye, client.now + 10);
    assert_eq!(npc_quest_chain::pending_turnin(&client.game), Some(3010030));
}

#[test]
fn wizard_from_level_ten_to_fifteen_requires_both_researchers_not_the_optional_contract() {
    let fixture = battle_fixture().with_bulk_quests();
    add_battles(&fixture);
    let book = shipped();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[3160017]);
    seed_active_profile(&mut state, 12, &[]);
    quest_loadout::equip_weapon(&mut state, 12);
    let nodes = std::cell::OnceCell::new();
    let mut client = Client::new(fixture.game(Some(state)), book.giver(CHARACTER, 9_000_000_164).unwrap().0);
    for id in [3160017, 3160019, 3160020, 3160021, 3160022, 3160023, 3160024] {
        let q = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, q.giver_npc_id).unwrap();
        client.at = at;
        let prize = match id {
            3160020 => Some(12120), 3160021 => Some(10842),
            3160022 => Some(11976), 3160023 => Some(10845),
            _ => None,
        };
        let count = |c: &Client, item| gateway_vendor::count_definition(c.game.inventory_state(), item);
        let expected = prize.map(|item| (item, count(&client, item) + 1));
        play_route(&mut client, q, giver, &nodes, 1);
        client.reload_paid(&fixture, q.id);
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        if let Some((item, amount)) = expected {
            assert_eq!(count(&client, item), amount, "quest {id} after reconnect");
        }
    }
}

#[test]
fn callie_to_iliya_uses_one_journal_and_checks_each_member_card() {
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};

    let fixture = gathering::fixture().with_bulk_quests();
    add_battles(&fixture);
    fixture.copy_content("quest_nodes.json");
    fixture.copy_content(osfr_tools::artifact_hunt::CONTENT_FILE);
    fixture.copy_content("minigame_rewards.json");
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, 43, &[]);
    quest_loadout::equip_weapon(&mut state, 43);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(43, curves[&43].xp_for(20));
    let book = shipped();
    let nodes = std::cell::OnceCell::new();
    let mut client = Client::new(fixture.game(Some(state)), book.giver(CHARACTER, 9_600_000_011).unwrap().0);
    let free = || GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default());
    for id in [3952076, 3958508, 3958523, 3958524, COMBATING_THE_CRAY, 3958526, 3958527,
               EYE, EGGS, RUMOR, THEORY, EXPERTISE, BOG_LOG, CONSUMED, DEAD_ENDS] {
        let quest = &book.records[&id];
        let (at, giver) = book.giver(CHARACTER, quest.giver_npc_id).unwrap();
        client.at = at;
        client.game.set_game_rules(free());
        if id == BOG_LOG {
            // Vrock also offers Ore Survey to free players. Finish it on this
            // journal before checking that he withholds the members-only log.
            let survey = &book.records[&3958053];
            play_route(&mut client, survey, giver, &nodes, 1);
            assert_eq!(quest_status(&client.game, survey.id), QuestStatus::Completed);
        }
        if id == CONSUMED {
            assert_eq!(client.game.npc_model(9_500_000_042), None, "Lukov has left camp");
            assert_eq!(client.game.npc_model(9_500_002_004), None, "not searching yet");
            assert_eq!(client.game.npc_model(100_003_100_032), None);
            assert!(!client.game.can_join_group_battle(14105));
        }
        if matches!(id, 3958524 | COMBATING_THE_CRAY | EYE | EGGS | RUMOR | EXPERTISE
            | BOG_LOG | CONSUMED | DEAD_ENDS) {
            npc_quest_chain::assert_no_offer(&mut client.game, &client.at, giver, &mut client.now, "membership required");
            client.game.set_game_rules(GameRuleSet::default());
            let offers = client.walk(giver, Some(id)).unwrap();
            assert!(offers.last().unwrap().1.members_only);
            client.game.set_game_rules(free());
            client.send(quest_reply(id, true)).unwrap();
            assert_eq!(pending_offer(&client.game), None);
            assert!(!client.game.state().npc_quests.unwrap().quests.contains_key(&id));
            client.game.set_game_rules(GameRuleSet::default());
        }
        let count = |c: &Client, item| gateway_vendor::count_definition(c.game.inventory_state(), item);
        let reward = match id {
            COMBATING_THE_CRAY | RUMOR | THEORY => Some((3021, 5)),
            EXPERTISE => Some((3023, 5)),
            BOG_LOG | CONSUMED | DEAD_ENDS => Some((3084, 5)),
            EYE | EGGS => Some((21823, 1)),
            _ => None,
        };
        let expected = reward.map(|(item, n)| (item, count(&client, item) + n));
        if id == 3958527 {
            let tools = npc_quest_chain::pickups("quest-quagmire-mining-tools");
            assert_eq!(tools.len(), 10);
            assert!(tools.iter().all(|tool| client.game.npc_model(tool.guid).is_none()));
        }
        play_route(&mut client, quest, giver, &nodes, 1);
        client.reload_paid(&fixture, quest.id);
        if id == CONSUMED {
            assert_eq!(client.game.npc_model(100_003_100_032), None);
            assert!(!client.game.can_join_group_battle(14105));
        }
        assert_eq!(quest_status(&client.game, id), QuestStatus::Completed);
        if let Some((item, n)) = expected {
            assert_eq!(count(&client, item), n, "quest {id} reward after reconnect");
        }
    }
}

fn battle_fixture() -> Fixture {
    let fixture = Fixture::new();
    std::fs::copy(
        content_dir().with_file_name("release").join("job_xp_curve.json"),
        fixture.path().join("job_xp_curve.json"),
    ).unwrap();
    fixture
}

fn check_battles(routes: &[(u32, &[u32])], family: &str) {
    let fixture = battle_fixture();
    add_battles(&fixture);
    if routes == CAVE || routes == SAMPLES {
        fixture.copy_content("quest_nodes.json");
    }
    if routes == DROPS {
        fixture.copy_content("field_kill_rewards.json");
        fixture.copy_content("loot_tables.json");
    }
    if routes == FIELD_RUNS {
        add_combat_kits(&fixture);
    }
    for &(id, fights) in routes {
        assert!(shipped().engine.is_enabled(id), "missing battle quest {id}");
        let steps = &shipped().records[&id].objectives;
        assert_eq!(steps.iter().filter(|o| fight_step(o) || (routes == DROPS && o["kind"] == "collect_item")).count(), fights.len());
    }
    check_records(fixture, family, |q| routes.iter().any(|r| r.0 == q.id));
}

impl Client {
    // Only a preceding entry goal may advance on Go, never the kill or clear.
    fn enter_battle(&mut self, quest: &RawQuest, i: usize, selector: u64, credit: u32) -> (CharacterState, Vec<u32>) {
        let (arena, mut expected) = quest_battle::enter_with_progress(
            &mut self.game, &self.at, selector, quest.id, &mut self.now,
        );
        if i > 0 && quest.objectives[i - 1]["kind"] == "enter_fight" {
            assert_eq!(quest.objectives[i - 1]["fight_id"], credit);
            expected[i - 1] = 1;
        }
        assert_eq!(counts(&self.game, quest.id), expected, "quest {}: entering {credit}", quest.id);
        (arena, expected)
    }

    // The bridge and Brawling Ring are fixed field battles, not scripted
    // dungeons. Their last knockout, rather than an exit door, is the win.
    fn finish_field_battle(&mut self, record: &RawQuest, i: usize, battle: u32) {
        let quest = record.id;
        let file = read_json(&content_dir().join("field_battles.json"));
        let row = file["battles"].as_array().unwrap().iter().find(|b| b["id"] == battle).unwrap();
        let starter = &row["spawner"];
        self.at = character_at_for(CHARACTER, 0, serde_json::from_value(starter["position"].clone()).unwrap());
        let (mut arena, mut expected) = self.enter_battle(record, i, starter["guid"].as_u64().unwrap(), battle);
        assert_eq!(row["zone"]["zone_id"], arena.zone_id);
        assert_eq!(npc_quest_chain::active_job(&self.game), 43);
        let pacing = osfr_tools::encounter::pacing::PacingTable::load(&content_dir()).unwrap();
        let pace = pacing.get(battle).unwrap();
        for round in 0..pace.waves.max(1) {
            if round > 0 {
                self.now += pace.wave_gap_ms;
                self.game.tick(&arena, self.now).unwrap();
            }
            for _ in row["enemies"].as_array().unwrap() {
                assert_eq!(counts(&self.game, quest)[i], 0, "quest {quest}: not yet won");
                quest_battle::kill(&mut self.game, &mut arena, &mut self.now);
            }
        }
        let run = self.game.state().encounter.unwrap().active.unwrap();
        assert_eq!(run.encounter_id, battle);
        assert_eq!(run.phase, EncounterPhase::Won);
        expected[i] = 1;
        assert_eq!(counts(&self.game, quest), expected, "quest {quest}: battle {battle}");
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
        assert_eq!(counts(&self.game, quest), expected);
        println!("quest {quest}: won field battle {battle}");
    }

    // Count actual knockouts (including multi-target casts), never hits or a helper as its boss.
    fn hunt_field(&mut self, quest: &RawQuest, i: usize, battle: u32, needed: u32) {
        use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
        let id = quest.id;
        let goal = &quest.objectives[i];
        let file = read_json(&content_dir().join("field_battles.json"));
        let row = file["battles"].as_array().unwrap().iter().find(|b| b["id"] == battle).unwrap();
        let starter = &row["spawner"];
        let enemies = row["enemies"].as_array().unwrap();
        let fight = FIGHTS.iter().find(|f| f.id == battle && f.is_enabled());
        let matches = |kind: u32| goal["model_id"] == kind || goal["in_fight"] == battle ||
            goal["kinds"].as_array().is_some_and(|ks| ks.iter().any(|k| *k == kind));
        let targets: Vec<_> = if let Some(fight) = fight {
            fight.roster.iter().enumerate().filter(|(_, a)| matches(a.definition_id))
                .map(|(slot, _)| fight.guid(Some(slot))).collect()
        } else {
            enemies.iter().filter(|e| matches(e["definition_id"].as_u64().unwrap() as u32))
                .map(|e| e["guid"].as_u64().unwrap()).collect()
        };
        assert!(!targets.is_empty());
        self.at = character_at_for(CHARACTER, 0, serde_json::from_value(starter["position"].clone()).unwrap());
        let mut earned = counts(&self.game, id)[i];
        while earned < needed {
            let before = earned;
            let mut arena = quest_battle::enter(
                &mut self.game, &self.at, starter["guid"].as_u64().unwrap(), id, &mut self.now,
            );
            let zone = fight.map_or_else(|| row["zone"]["zone_id"].as_u64().unwrap() as u32, |f| f.place.zone);
            assert_eq!(zone, arena.zone_id);
            assert_eq!(npc_quest_chain::active_job(&self.game), quest.job.unwrap_or(43));
            let mut vitals = battle == 12301 && counts(&self.game, id)[i - 1] == 0;
            for _ in 0..500 {
                let run = self.game.state().encounter.unwrap().active.unwrap();
                assert_eq!(run.encounter_id, battle);
                if run.phase == EncounterPhase::Won {
                    break;
                }
                assert_eq!(run.phase, EncounterPhase::Fighting);
                self.now += 700;
                let enemy = run.enemies.iter().filter(|e| e.health > 0 && !e.dormant)
                    .min_by_key(|e| targets.contains(&e.guid));
                if let Some(e) = enemy {
                    arena.position = e.position;
                    arena.position[2] -= 1.5;
                    send(&mut self.game, &arena, &npc_interact(e.guid), self.now);
                    let attack = if vitals {
                        encode_client_request_start_ability(1, 1, Target::Guid(e.guid))
                    } else {
                        npc_select(e.guid, 103)
                    };
                    send(&mut self.game, &arena, &attack, self.now);
                }
                self.game.tick(&arena, self.now).unwrap();
                // A Ninja can counterattack during the tick. Compare all live
                // targets across the whole exchange, including the enemy turn.
                let after = self.game.state().encounter.unwrap().active.unwrap();
                if vitals && enemy.is_some() {
                    assert_eq!(counts(&self.game, id)[i - 1], 1, "Target Vitals on a real Bixie");
                    vitals = false;
                }
                // Lethal Target Vitals unlocks and credits the kill on the same cast.
                let kills = run.enemies.iter().filter(|a| {
                    targets.contains(&a.guid) && !a.dormant && a.health > 0
                        && after.enemies.iter().any(|b| b.guid == a.guid && b.health == 0)
                }).count();
                earned = (earned + kills as u32).min(needed);
                assert_eq!(counts(&self.game, id)[i], earned,
                    "quest {id}: battle {battle}, targets {targets:?}, before {:?}, after {:?}",
                    run.enemies, after.enemies);
                // Troll Magic needs two Summoners, one per trip through the door.
                if let Some(fight) = fight.filter(|_| kills > 0 && after.enemies.iter()
                    .all(|e| !targets.contains(&e.guid) || e.health == 0)) {
                    self.take_exit(&mut arena, fight);
                    break;
                }
            }
            assert_eq!(self.game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Won);
            assert!(earned > before, "quest {id}: no new kills from {battle}");
            quest_battle::leave(&mut self.game, &arena, &mut self.now);
            assert_eq!(counts(&self.game, id)[i], earned);
            println!("quest {id}: won {battle} at {earned}/{needed}");
        }
    }

    pub(super) fn fight_waves(&mut self, quest: &RawQuest, i: usize, battle: u32) {
        let id = quest.id;
        if world_hunts::ROUTES.iter().any(|r| r.0 == id) {
            return self.hunt_world(quest, i, battle);
        }
        let wrong = match id {
            3030032 | 3958681 => Some(14033), // Same Ice Troll definition, outside Howling Hills.
            3090009 => Some(14017), // Brawling Club's brawler
            3957502 => Some(13075), // Highroad's Archers share 930012 but must not drop Tavern mail.
            3958504 => Some(14103), // Call of the Wildest's wolf
            3958507 => Some(14086), // Prince of Low Tide's Cray Snappers, outside Cracked Claw
            CATASTROPHE => Some(14006), // A Snapper in the same scene, but not the Prince's servant.
            _ => None,
        };
        if let Some(other) = wrong {
            self.play_waves(quest, i, other, true);
        }
        self.play_waves(quest, i, battle, false);
    }

    fn recover_wand(&mut self, mut arena: CharacterState, door: u64, fight: &Fight) {
        use npc_quest_chain::{pickups, removed, said};
        let id = 3160015;
        let chest = pickups("quest-morgulg-wand-q3160015").remove(0);
        let before = [1, 0, 0, 0];
        for visit in 0..2 {
            arena.position = chest.position;
            self.game.update_npc_visibility(&arena).unwrap();
            self.now += 100;
            let denied = send(&mut self.game, &arena, &npc_interact(chest.guid), self.now);
            assert!(said(&denied, "Great White Snake"));
            assert_eq!(counts(&self.game, id), before);
            self.kill_named(&mut arena, fight, "great_white_snake");
            assert_eq!(counts(&self.game, id), before, "the wand is still in the chest");
            if visit == 0 {
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                arena = quest_battle::enter(&mut self.game, &self.at, door, id, &mut self.now);
            }
        }
        arena.position = chest.position;
        self.game.update_npc_visibility(&arena).unwrap();
        self.game.take_group_credits();
        self.now += 200;
        let opened = send(&mut self.game, &arena, &npc_interact(chest.guid), self.now);
        assert!(removed(&opened, chest.guid));
        assert!(self.game.take_group_credits().is_empty());
        send(&mut self.game, &arena, &npc_interact(chest.guid), self.now + 10);
        assert_eq!(counts(&self.game, id), [1, 1, 0, 0]);
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
    }

    fn rescue_travelers(&mut self, mut arena: CharacterState, door: u64) {
        use npc_quest_chain::{pickups, removed};
        let id = 3110011;
        let travelers = pickups("quest-shadow-travelers-q3110011");
        assert_eq!(travelers.len(), 3);
        let clue = pickups("quest-shadow-clue-q3110011").remove(0);
        self.game.take_group_credits();
        self.now += 100;
        send(&mut self.game, &arena, &npc_interact(clue.guid), self.now);
        assert_eq!(counts(&self.game, id), [1, 0, 0, 0], "too far");
        for (node, expected) in [
            (&travelers[2], [1, 0, 1, 0]), (&clue, [1, 1, 1, 0]),
            (&travelers[0], [1, 1, 2, 0]), (&travelers[1], [1, 1, 3, 0]),
        ] {
            arena.position = node.position;
            self.game.update_npc_visibility(&arena).unwrap();
            self.now += 100;
            let out = send(&mut self.game, &arena, &npc_interact(node.guid), self.now);
            assert!(removed(&out, node.guid));
            assert_eq!(counts(&self.game, id), expected);
            send(&mut self.game, &arena, &npc_interact(node.guid), self.now + 10);
            assert_eq!(counts(&self.game, id), expected, "stale click");
            assert!(self.game.take_group_credits().is_empty());
            if node.guid == travelers[2].guid {
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                arena = quest_battle::enter(&mut self.game, &self.at, door, id, &mut self.now);
                self.game.take_group_credits(); // Drain the fresh battle entry, not the next pickup.
                arena.position = node.position;
                self.game.update_npc_visibility(&arena).unwrap();
                assert!(!self.game.npc_table().unwrap().visible().contains(&node.guid));
            }
        }
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
    }

    fn treat_hive_patients(&mut self, mut arena: CharacterState) {
        use npc_quest_chain::{pickups, removed};
        use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
        let cast = encode_client_request_start_ability(1, 3, Target::Guid(arena.guid));
        let id = 3090002;
        let patients = pickups("quest-injured-bixie-q3090002");
        let mut bodies = BTreeSet::new();
        self.now += 100;
        send(&mut self.game, &arena, &cast, self.now);
        assert_eq!(counts(&self.game, id), [0, 0], "First Aid at entry");
        for (index, patient) in patients.iter().enumerate() {
            assert!(patient.presentation.prone);
            bodies.insert((patient.model_id, patient.presentation.name_id.unwrap()));
            arena.position = patient.position;
            self.game.update_npc_visibility(&arena).unwrap();
            self.now += 100;
            let hint = send(&mut self.game, &arena, &npc_interact(patient.guid), self.now);
            assert!(hint.replies.iter().any(|p| p.starts_with(&[103, 0])
                && p[2..6] == 387198_i32.to_le_bytes() && p[10..14] == 1_i32.to_le_bytes()));
            send(&mut self.game, &arena, &cast, self.now + 1);
            assert_eq!(counts(&self.game, id), [index as u32, 0], "click or cooldown");
            self.now += 15_000;
            let treated = send(&mut self.game, &arena, &cast, self.now);
            assert!(removed(&treated, patient.guid), "patient {index}");
            assert_eq!(counts(&self.game, id), [index as u32 + 1, 0]);
        }
        assert_eq!(bodies, BTreeSet::from([(211, 17051), (220, 17052), (218, 17053)]));
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
        assert_eq!(counts(&self.game, id), [10, 0], "no Queen or worker objective required");
    }

    fn rescue_yaren(&mut self, mut arena: CharacterState, door: u64) {
        use npc_quest_chain::{added, pickups, removed};
        use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
        let ice = pickups("quest-yaren-ice-q3160012").remove(0);
        let yaren = pickups("quest-yaren-rescued-q3160012").remove(0);
        let id = 3160012;
        let cast = |guid| encode_client_request_start_ability(1, 3, Target::Guid(guid));
        let launch = cast(arena.guid);
        let before = [1, 0, 0, 0, 0];
        self.now += 1000;
        send(&mut self.game, &arena, &cast(ice.guid), self.now);
        assert_eq!(counts(&self.game, id), before, "remote cast");
        arena.position = ice.position;
        self.game.update_npc_visibility(&arena).unwrap();
        for action in [npc_interact(ice.guid), npc_interact(yaren.guid), cast(yaren.guid)] {
            self.now += 100;
            send(&mut self.game, &arena, &action, self.now);
            assert_eq!(counts(&self.game, id), before, "click or stale target");
        }
        self.now += 100;
        let thawed = send(&mut self.game, &arena, &launch, self.now);
        assert_eq!(counts(&self.game, id), [1, 1, 0, 0, 0], "do not auto-talk");
        assert!(removed(&thawed, ice.guid));
        assert!(added(&thawed, yaren.guid));
        self.now += 500;
        send(&mut self.game, &arena, &cast(ice.guid), self.now);
        assert_eq!(counts(&self.game, id), [1, 1, 0, 0, 0]);
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
        arena = quest_battle::enter(&mut self.game, &self.at, door, id, &mut self.now);
        arena.position = yaren.position;
        self.game.update_npc_visibility(&arena).unwrap();
        self.now += 500;
        let talk = send(&mut self.game, &arena, &npc_interact(yaren.guid), self.now);
        assert!(removed(&talk, yaren.guid));
        assert_eq!(counts(&self.game, id), [1, 1, 1, 0, 0]);
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
    }

    fn escort_acade(&mut self, mut arena: CharacterState, door: u64) {
        use npc_quest_chain::{added, objective_update, pickups, quest_abandon, removed, said};
        const ACADE: u64 = 9_500_000_546;
        assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, 0, 0], "met Acade on the beach");
        let nests = pickups("quest-cray-eggs-q3090030");
        assert_eq!(nests.len(), 5);
        {
            let mut abandoned = self.game.clone();
            let drop = send(&mut abandoned, &arena, &quest_abandon(RISKY_RESEARCH), self.now);
            assert!(removed(&drop, ACADE));
            assert!(!added(&abandoned.tick(&arena, self.now + 250).unwrap(), ACADE));
        }
        let down = self.game.receive_arena_damage(u32::MAX, self.now).unwrap();
        assert!(removed(&down, ACADE));
        assert!(down.replies.iter().any(|p| p.starts_with(&[41, 0, 125, 0])));
        self.now += 250;
        assert!(!added(&self.game.tick(&arena, self.now).unwrap(), ACADE));
        // The free 41/122 stands the Medic up in place; the next tick redraws Acade.
        self.now += 100;
        let up = send(&mut self.game, &arena, &[41, 0, 122, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], self.now);
        assert!(up.zoning.is_none());
        assert!(up.replies.iter().any(|p| p.starts_with(&[41, 0, 126, 0])));
        self.now += 250;
        let revived = self.game.tick(&arena, self.now).unwrap();
        let acade = revived.replies.iter().filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
            .find(|s| s.actor_id == ACADE).expect("Acade returns after the Medic stands up");
        assert_eq!((acade.model_id, acade.name_string_id), (771, 74851));
        assert_eq!(acade.position[..3], arena.position);

        // Isolate the escort from combat balance; still defeat each real guard via its menu.
        self.game.set_dev_tools(true);
        self.game.set_role(osfr_tools::account_store::AccountRole::Admin);
        send(&mut self.game, &arena, &osfr_tools::chat::local_request("realm god"), self.now);
        let distance = |a: [f32; 3], b: [f32; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        for (index, nest) in nests.iter().enumerate() {
            let click = npc_interact(nest.guid);
            if index == 0 {
                let mut ahead = arena.clone();
                ahead.position = nest.position;
                let solo = send(&mut self.game, &ahead, &click, self.now);
                assert!(said(&solo, "closer"));
                assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, 0, 0]);
            }
            let start = arena.position;
            let steps = (distance(start, nest.position) / 1.3).ceil() as u32;
            let mut followed = false;
            for n in 1..=steps {
                arena.position = std::array::from_fn(|i| {
                    start[i] + (nest.position[i] - start[i]) * (n as f32 / steps as f32)
                });
                self.now += 250;
                self.game.on_location(&arena, self.now).unwrap();
                let step = self.game.tick(&arena, self.now).unwrap();
                followed |= step.replies.iter().any(|p| p.starts_with(&[125, 0]) && p[2..10] == ACADE.to_le_bytes());
            }
            assert!(followed, "Acade did not follow the Medic to nest {index}");
            self.game.update_npc_visibility(&arena).unwrap();
            let guarded = send(&mut self.game, &arena, &click, self.now);
            assert!(said(&guarded, "nearby crays"), "nest {index}");
            assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, index as u32, 0]);

            let run = self.game.state().encounter.unwrap().active.unwrap();
            let mut fighter = arena.clone();
            for guard in run.enemies.iter().filter(|e| {
                e.health > 0 && !e.dormant && distance(e.position, nest.position) <= 15.
            }) {
                quest_battle::kill_target(&mut self.game, &mut fighter, &mut self.now, guard);
            }
            self.game.take_group_credits();
            self.now += 100;
            let picked = send(&mut self.game, &arena, &click, self.now);
            let count = index as u32 + 1;
            assert!(removed(&picked, nest.guid));
            assert!(objective_update(&picked, RISKY_RESEARCH, 2, count));
            assert!(picked.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])
                && p[4..12] == ACADE.to_le_bytes() && p[12..16] == 3_900_000i32.to_le_bytes()));
            assert_eq!(picked.replies.iter().any(|p| p.starts_with(&[103, 0])
                && p[2..6] == 75974i32.to_le_bytes()), count == 5);
            assert!(self.game.take_group_credits().is_empty());
            self.now += 1_500;
            assert_eq!(removed(&self.game.tick(&arena, self.now).unwrap(), ACADE), count == 5);
            let stale = send(&mut self.game, &arena, &click, self.now);
            assert!(!stale.changed, "nest {index} was already sampled");
            assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, count, 0]);
            if count == 1 {
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                arena = quest_battle::enter(&mut self.game, &self.at, door, RISKY_RESEARCH, &mut self.now);
                assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, 1, 0]);
            }
        }
        quest_battle::leave(&mut self.game, &arena, &mut self.now);
        assert_eq!(counts(&self.game, RISKY_RESEARCH), [1, 5, 0], "ready to return to Doctor Callahan");
    }

    fn kill_named(&mut self, arena: &mut CharacterState, fight: &Fight, key: &str) -> Outcome {
        let slot = fight.roster.iter().position(|a| a.key == key).unwrap();
        let run = self.game.state().encounter.unwrap().active.unwrap();
        let enemy = run.enemies.iter().find(|e| e.guid == fight.guid(Some(slot)) && !e.dormant).unwrap();
        quest_battle::kill_target(&mut self.game, arena, &mut self.now, enemy)
    }

    fn escort_to_brutus(&mut self, arena: &mut CharacterState, fight: &Fight) {
        use osfr_tools::startup_world::parse_add_npc;
        let actor = |key: &str| {
            let slot = fight.roster.iter().position(|a| a.key == key).unwrap();
            (fight.guid(Some(slot)), fight.roster[slot].spot)
        };
        let (sentry, start) = actor("sentry");
        arena.position = start;
        self.now += 500;
        send(&mut self.game, arena, &npc_interact(sentry), self.now);
        for text in [15637, 15709] {
            self.now += 10;
            send(&mut self.game, arena, &npc_quest_chain::dialogue_choice(text), self.now);
            self.now += 10;
            send(&mut self.game, arena, &[26, 0, 4, 0], self.now);
        }
        let (leader, lead) = actor("captain_1");
        let (traitor, meeting) = actor("traitor");
        let towers = ["archer_1", "archer_2", "archer_3", "archer_4"].map(|key| actor(key).0);
        let mut captured = Vec::new();
        arena.position = lead;
        // Stay with the moving captain through all four legs. Each capture
        // activates its tower sentry; only the last one reveals Brutus.
        for _ in 0..2600 {
            self.now += 250;
            let tick = self.game.tick(arena, self.now).unwrap();
            for p in &tick.replies {
                if p.starts_with(&[125, 0]) && p[2..10] == leader.to_le_bytes() {
                    arena.position = [10, 14, 18].map(|i| f32::from_le_bytes(p[i..i+4].try_into().unwrap()));
                }
            }
            let mut revealed = false;
            for spawn in tick.replies.iter().filter_map(|p| parse_add_npc(p).ok()) {
                if towers.contains(&spawn.actor_id) {
                    captured.push(spawn.actor_id);
                }
                revealed |= spawn.actor_id == traitor;
            }
            if revealed {
                assert_eq!(captured, towers);
                self.now += 6000;
                self.game.tick(arena, self.now).unwrap();
                arena.position = meeting;
                self.now += 500;
                send(&mut self.game, arena, &npc_interact(traitor), self.now);
                for text in [90011, 90013] {
                    self.now += 10;
                    send(&mut self.game, arena, &npc_quest_chain::dialogue_choice(text), self.now);
                    self.now += 10;
                    send(&mut self.game, arena, &[26, 0, 4, 0], self.now);
                }
                self.now += 4500;
                self.game.tick(arena, self.now).unwrap();
                return;
            }
        }
        panic!("Brutus did not appear after captures {captured:?}");
    }

    fn play_waves(&mut self, quest: &RawQuest, i: usize, battle: u32, wrong_room: bool) {
        let id = quest.id;
        let goal = &quest.objectives[i];
        let quake = goal["kind"] == "use_ability";
        let drop = goal["kind"] == "collect_item";
        let pickup = goal["kind"] == "collect_node";
        let rescue = goal["kind"] == "interact_actor";
        let visit = goal["kind"] == "visit_position";
        let clear = !pickup && !drop && !quake && !rescue && !visit && goal["kind"] != "defeat";
        let needed = if clear || visit { 1 } else if drop || pickup { goal["quantity"].as_u64().unwrap() as u32 }
            else { goal["count"].as_u64().unwrap() as u32 };
        if matches!(battle, 96 | 12301 | 12302) {
            return self.hunt_field(quest, i, battle, needed);
        }
        if matches!(battle, 12340 | 12400) {
            assert_eq!(goal["encounter_id"], battle);
            return self.finish_field_battle(quest, i, battle);
        }
        let greenwood = matches!(id, 3010005 | 3010007 | 3010008 | 3010011);
        let prince = id == CATASTROPHE && !wrong_room;
        let door = DOORS.entrances.iter().find(|d| {
            d.fight == Some(battle) && (!greenwood || d.at[2] < 0.) // Greenwood shore, not Stillwater
        }).unwrap();
        let scene = DOORS.scene(door.scene.as_deref().unwrap()).unwrap();
        let fight = FIGHTS.iter().find(|f| f.id == battle).unwrap();
        let credit = door.counts_as.unwrap_or(battle);
        let bumbler = (id == 3010005).then(|| {
            fight.guid(Some(fight.roster.iter().position(|a| a.definition_id == 3491).unwrap()))
        });
        if clear {
            assert!(goal["encounter_id"] == credit || goal["alternatives"].as_array()
                .is_some_and(|rows| rows.iter().any(|r| r["encounter_id"] == credit)),
                "quest {id}: {} does not award this clear", door.title);
        }
        if let Some(required) = goal.get("in_fight") {
            assert_eq!(*required != credit, wrong_room, "quest {id} in {}", door.title);
        }
        let any_enemy = goal["in_fight"] == credit && goal.get("model_id").is_none() && goal.get("kinds").is_none();
        let targets: BTreeSet<_> = fight.roster.iter().enumerate().filter_map(|(slot, actor)| {
            let matches = goal["model_id"] == actor.definition_id || goal["target_actor_kind_id"] == actor.definition_id || goal["kinds"].as_array()
                .is_some_and(|kinds| kinds.iter().any(|k| *k == actor.definition_id));
            (any_enemy || matches || drop_kinds(id).contains(&actor.definition_id))
                .then(|| fight.guid(Some(slot)))
        }).collect();
        assert!(clear || pickup || rescue || visit || !targets.is_empty(), "quest {id}: no target in {battle}");
        if id == HEWEYS_ESCAPE {
            // The outdoor actors are already visible. Neither can skip the rescue.
            for npc in [9_000_000_102, 9_000_000_402] {
                let (at, actor) = shipped().giver(CHARACTER, npc).unwrap();
                self.now += 10;
                npc_quest_chain::talk(&mut self.game, &at, actor, self.now);
                assert_eq!(counts(&self.game, id), [1, 0, 0, 0]);
                assert_eq!(npc_quest_chain::pending_turnin(&self.game), None);
            }
        }
        self.at = character_at_for(CHARACTER, 0, door.at);
        let mut earned = counts(&self.game, id)[i];
        let mut wins = 0;
        if id == CONSUMED {
            assert_eq!(self.game.npc_model(9_500_002_004), None);
            assert_eq!(self.game.npc_model(door.guid), Some(404));
            assert!(self.game.can_join_group_battle(battle));
        }
        if id == 3030038 {
            assert_eq!(self.game.npc_model(door.guid), Some(398));
            assert_eq!(counts(&self.game, id), [1, 0, 0]);
            assert!(self.game.can_join_group_battle(battle));
        }
        if id == 3010033 {
            let (_, bullseye) = shipped().giver(CHARACTER, quest.giver_npc_id).unwrap();
            assert_eq!(door.guid, bullseye, "the quest giver himself opens the duel");
            assert!(self.game.npc_model(bullseye).is_some());
            assert_eq!(counts(&self.game, id), [0, 0]);
        }
        if id == 3010027 {
            // A failed hunt keeps the kills, not credit for the boss or the report.
            let (mut arena, _) = self.enter_battle(quest, i, door.guid, credit);
            self.now += 2000;
            self.game.tick(&arena, self.now).unwrap();
            let run = self.game.state().encounter.unwrap().active.unwrap();
            // The Archer's volley can hit the whole opening pack. Leave before wave two.
            let pack = run.enemies.iter().filter(|e| !e.dormant && targets.contains(&e.guid));
            assert_eq!(pack.clone().count(), 3);
            for enemy in pack {
                let active = self.game.state().encounter.unwrap().active.unwrap();
                if active.enemies.iter().any(|e| e.guid == enemy.guid && e.health > 0) {
                    quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, enemy);
                }
            }
            quest_battle::leave(&mut self.game, &arena, &mut self.now);
            assert_eq!(counts(&self.game, id), [1, 1, 3, 0]);
            earned = 3;
        }
        while earned < needed {
            let before = earned;
            let (mut arena, expected) = self.enter_battle(quest, i, door.guid, credit);
            assert_eq!(arena.zone_id, scene.zone_id, "quest {id}: {}", door.title);
            if id == 3090002 {
                return self.treat_hive_patients(arena);
            }
            if id == 3160015 {
                return self.recover_wand(arena, door.guid, fight);
            }
            if id == 3110011 {
                return self.rescue_travelers(arena, door.guid);
            }
            if id == 3160012 {
                return self.rescue_yaren(arena, door.guid);
            }
            if id == 3090015 && expected[i - 1] == 0 {
                use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
                assert_eq!(expected, [1, 0, 0, 0]);
                let vitamins = encode_client_request_start_ability(1, 1, Target::Guid(arena.guid));
                self.now += 700;
                send(&mut self.game, &arena, &vitamins, self.now);
                assert_eq!(counts(&self.game, id), [1, 1, 0, 0], "Vitamins must not defeat a Hooligan");
            }
            assert_eq!(npc_quest_chain::active_job(&self.game), quest.job.unwrap_or(43), "quest {id}");
            if id == 3160033 {
                let site = npc_quest_chain::pickups("quest-sven-q3160033").remove(0);
                arena.position = site.position;
                self.now += 100;
                self.game.on_location(&arena, self.now).unwrap();
                self.game.update_npc_visibility(&arena).unwrap();
                assert_eq!(counts(&self.game, id), [1, 0, 0, 0]);
                let early = send(&mut self.game, &arena, &npc_interact(site.guid), self.now + 1);
                assert!(!npc_quest_chain::removed(&early, site.guid));
                assert_eq!(counts(&self.game, id), [1, 0, 0, 0]);
            }
            if visit {
                assert_eq!(arena.zone_id, goal["zone_id"].as_u64().unwrap() as u32);
                arena.position = serde_json::from_value(goal["position"].clone()).unwrap();
                self.now += 500;
                self.game.on_location(&arena, self.now).unwrap();
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id)[i], 1, "quest {id} checkpoint {i}");
                return;
            }
            if rescue {
                let slot = |key: &str| fight.roster.iter().position(|a| a.key == key).unwrap();
                for key in ["bonfire", "bucket", "hoard_2", "hoard_1", "bonfire_ready", "bonfire_ready"] {
                    let guid = fight.guid(Some(slot(key)));
                    if key.starts_with("hoard_") {
                        let run = self.game.state().encounter.unwrap().active.unwrap();
                        let guard = run.enemies.iter().find(|e| e.guid == guid).unwrap();
                        quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, guard);
                    } else {
                        arena.position = fight.roster[slot(key)].spot;
                        self.now += 500;
                        send(&mut self.game, &arena, &npc_interact(guid), self.now);
                    }
                    assert_eq!(counts(&self.game, id)[i], u32::from(key == "bonfire_ready"), "rescue at {key}");
                }
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id), [1, 0]);
                return;
            }
            if battle == 14029 && matches!(id, 3090014 | 3958100 | 3958491 | 3958565) {
                let slot = fight.roster.iter().position(|a| a.key == "lower_1").unwrap();
                let run = self.game.state().encounter.unwrap().active.unwrap();
                let bear = run.enemies.iter().find(|e| e.guid == fight.guid(Some(slot))).unwrap();
                quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, bear);
                assert_eq!(counts(&self.game, id)[i], earned, "ordinary bears are neither rebels nor Big Hungry");
            }
            if id == 3958562 {
                // One shaman per instance. The patrol need not reach Brutus to keep the kill.
                let run = self.game.state().encounter.unwrap().active.unwrap();
                let shaman = run.enemies.iter().find(|e| targets.contains(&e.guid)).unwrap();
                quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, shaman);
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                earned += 1;
                assert_eq!(counts(&self.game, id)[i], earned);
                continue;
            }
            if id == RISKY_RESEARCH {
                return self.escort_acade(arena, door.guid);
            }
            if id == 3958607 {
                self.escort_to_brutus(&mut arena, fight);
                assert_eq!(counts(&self.game, id), expected, "the betrayal is not the kill");
            }
            if id == 3958605 {
                let stash = npc_quest_chain::pickups("quest-kluggenkrush-stash").remove(0);
                let click = npc_interact(stash.guid);
                arena.position = stash.position;
                self.game.update_npc_visibility(&arena).unwrap();
                send(&mut self.game, &arena, &click, self.now);
                assert_eq!(counts(&self.game, id), [0, 0, 0]);
                let slot = |key: &str| fight.roster.iter().position(|a| a.key == key).unwrap();
                for key in ["commander", "soldier_1", "soldier_2", "soldier_3", "soldier_4",
                    "soldier_5", "soldier_6", "archer_1", "return_commander", "chef", "boar_1",
                    "boar_2", "boar_3", "boar_4", "boar_5", "boar_6", "return_chef", "brix", "boss"] {
                    let index = slot(key);
                    arena.position = fight.roster[index].spot;
                    self.now += 500;
                    let guid = fight.guid(Some(index));
                    let line = match key {
                        "commander" => Some(91717),
                        "return_commander" => Some(91719),
                        "chef" => Some(91721),
                        "return_chef" => Some(91723),
                        _ => None,
                    };
                    if let Some(text) = line {
                        use osfr_tools::npc_interaction::{GOODBYE_CHOICE_RESPONSE, dialogue_choice_row, encode_dialogue_close_26_4};
                        let click = npc_interact(guid);
                        let opened = send(&mut self.game, &arena, &click, self.now);
                        let dialog = opened.replies.iter().find(|p| p.starts_with(&[26, 0, 3, 0])).unwrap();
                        assert_eq!(&dialog[12..20], &guid.to_le_bytes(), "{key} camera");
                        let decoded = decode_dialogue_26_3(dialog).unwrap();
                        assert_eq!(decoded.initial_dwords[0], text);
                        assert_eq!(decoded.choices, [dialogue_choice_row(GOODBYE_CHOICE_RESPONSE, 4826)]);
                        let exit = dialogue_choice(GOODBYE_CHOICE_RESPONSE);
                        let closed = send(&mut self.game, &arena, &exit, self.now + 10);
                        assert!(closed.replies.contains(&encode_dialogue_close_26_4()), "{key} Exit");
                        let again = send(&mut self.game, &arena, &click, self.now + 20);
                        assert!(!again.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
                        self.now += 4500;
                        self.game.tick(&arena, self.now).unwrap();
                    } else {
                        if matches!(key, "brix" | "boss") { self.game.tick(&arena, self.now).unwrap(); }
                        let run = self.game.state().encounter.unwrap().active.unwrap();
                        let enemy = run.enemies.iter().find(|e| e.guid == guid && !e.dormant)
                            .unwrap_or_else(|| panic!("{key} not released"));
                        quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, enemy);
                    }
                }
                assert_eq!(counts(&self.game, id), [1, 0, 0], "victory is not the shard");
                arena.position = stash.position;
                self.game.update_npc_visibility(&arena).unwrap();
                self.now += 500;
                let pickup = send(&mut self.game, &arena, &click, self.now);
                assert!(npc_quest_chain::removed(&pickup, stash.guid));
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id), [1, 1, 0]);
                return;
            }
            if id == 3958629 {
                self.kill_named(&mut arena, fight, "bandit_1");
                assert_eq!(counts(&self.game, id), [0, 0], "a bonus Bandit is not Jake");
                let hit = self.kill_named(&mut arena, fight, "boss");
                assert!(npc_quest_chain::added(&hit, fight.guid(None)));
                assert_eq!(counts(&self.game, id), [1, 0], "Jake counts before the exit");
                self.take_exit(&mut arena, fight);
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id), [1, 0]);
                return;
            }
            if battle == 13076 {
                // Garros unseals the queen. Neither a knockout nor an open
                // door substitutes for using the exit or the personal site.
                let guid = |key: &str| fight.guid(Some(fight.roster.iter().position(|s| s.key == key).unwrap()));
                let queen = guid("venoxa");
                if id == 3958644 {
                    // Rejoining with the rescue active must show one captive, not
                    // another copy from the journal signal or the missing miner.
                    self.now += 100;
                    let ready = self.game.initialize_world(&arena, self.now).unwrap();
                    let mut captives = ready.replies.iter()
                        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
                        .map(|p| osfr_tools::startup_world::parse_add_npc(p).unwrap())
                        .filter(|npc| npc.name_string_id == 440419);
                    let bogse = captives.next().expect("Bogse is visible after rejoining");
                    assert_eq!((bogse.actor_id, bogse.model_id), (guid("bogse"), 1639));
                    assert!(captives.next().is_none());
                    assert_eq!(counts(&self.game, id), expected);
                }
                for key in ["garros", "venoxa"] {
                    let run = self.game.state().encounter.unwrap().active.unwrap();
                    assert_eq!(run.enemies.iter().find(|e| e.guid == queen).unwrap().dormant, key == "garros");
                    if pickup && key == "venoxa" {
                        let site = npc_quest_chain::pickups(goal["node_type"].as_str().unwrap()).remove(0);
                        arena.position = site.position;
                        self.game.update_npc_visibility(&arena).unwrap();
                        self.now += 100;
                        let early = send(&mut self.game, &arena, &npc_interact(site.guid), self.now);
                        assert!(!npc_quest_chain::removed(&early, site.guid));
                        assert!(npc_quest_chain::said(&early, "Venoxa"));
                        assert_eq!(counts(&self.game, id), expected, "Garros alone cannot unlock the site");
                    }
                    let target = guid(key);
                    let enemy = run.enemies.iter().find(|e| e.guid == target).unwrap();
                    let hit = quest_battle::kill_target(&mut self.game, &mut arena, &mut self.now, enemy);
                    assert_eq!(npc_quest_chain::added(&hit, fight.guid(None)), key == "venoxa");
                    assert_eq!(counts(&self.game, id), expected, "quest {id}: after {key}");
                }
                if clear {
                    self.take_exit(&mut arena, fight);
                    assert_eq!(counts(&self.game, id), [1, 0], "rescue credited at the exit");
                    quest_battle::leave(&mut self.game, &arena, &mut self.now);
                    assert_eq!(counts(&self.game, id), [1, 0]);
                    return;
                }
            }
            if pickup && id != CRYSTALS {
                use npc_quest_chain::{pickups, removed};
                let (zone, model, name, total) = match id {
                    3010013 => (1238, 84, 103430, 6),
                    3010032 => (1215, 3082, 103450, 6),
                    3010014 => (1226, 322, 103436, 1),
                    EYE => (1214, 155, 71184, 1),
                    EGGS => (1214, 54, 71155, 10),
                    THEORY => (1214, 544, 71171, 1),
                    3090012 => (1208, 80, 130637, 6),
                    3090031 => (1231, 928, 130693, 7),
                    3957859 => (1235, 54, 384093, 5),
                    3957980 => (1206, 68, 14801, 3),
                    3958194 if i == 0 => (1210, 377, 5458, 1),
                    3958194 => (1210, 249, 5461, 5),
                    3090020 => (1221, 931, 130638, 6),
                    3090025 => (1234, 84, 130672, 5),
                    3150024 => (1214, 3832, 95007, 1),
                    3958566 => (1230, 584, 74336, 1),
                    3958539 => (1231, 513, 4213, 1),
                    3950218 => (1216, 12, 2291, 1),
                    3958027 => (1216, 349, 93978, 1),
                    3958550 => (1233, 253, 23119, 1),
                    3958551 => (1233, 52, 390655, 1),
                    3958560 => (1220, 8, 18071, 1),
                    3958561 => (1220, 693, 390450, 4),
                    3090032 if i == 1 => (1224, 65, 130695, 4),
                    3090032 => (1224, 84, 130697, 4),
                    3090024 => (1236, 65, [130646, 130648, 130667, 130650, 130651, 130653, 130655][i], 1),
                    3958590 => (1236, 584, 22393, 7),
                    3958591 => (1236, 132, 72015, 1),
                    3958570 => (1222, 683, 91611, 6),
                    3958571 => (1222, 928, 91607, 8),
                    3958600 => (1227, 691, 386280, 10),
                    3958624 => (256671, 1633, 408873, 1),
                    3958625 => (256671, 1628, 408872, 1),
                    3958632 => (256671, 1631, 440144, 4),
                    3958652 => (256671, 156, 408946, 2),
                    MAC_ARTIFACT | TOMMY_RESEARCH => (209974, 1678, 408914, 1),
                    3958649 => (209974, 1639, 407539, 1),
                    _ => (1230, 541, 10468, 1),
                };
                let node_type = goal["node_type"].as_str().unwrap();
                let sites = pickups(node_type);
                assert_eq!(sites.len(), total);
                let personal = matches!(id, 3010013 | 3010014 | 3010032 | 3957859 | 3957980 | 3090020 | 3090025 | 3150024
                    | 3958194 | 3958632 | 3958652 | MAC_ARTIFACT | TOMMY_RESEARCH);
                if personal {
                    let credit = osfr_tools::quest_engine::QuestEvent::CollectNode { node_type: node_type.to_owned() };
                    assert!(!self.game.receive_group_credit(credit, None).unwrap().changed);
                    assert_eq!(counts(&self.game, id), expected);
                    self.game.take_group_credits();
                }
                for (index, node) in sites.iter().take(needed as usize).enumerate() {
                    if id == 3957980 && index == 2 {
                        // kKwh4J_HLZU 338–344: Umari drops at 2/3. The last cube
                        // can be collected while the upper exit is open.
                        self.kill_named(&mut arena, fight, "boss");
                        self.now += 500;
                        self.game.tick(&arena, self.now).unwrap();
                        assert_eq!(counts(&self.game, id), [2, 0]);
                        let shared = self.game.take_group_credits();
                        assert!(shared.iter().any(|event| matches!(event,
                            osfr_tools::quest_engine::QuestEvent::Kill { fact } if fact.fight == Some(14013))));
                        assert!(!shared.iter().any(|event| matches!(event,
                            osfr_tools::quest_engine::QuestEvent::CollectNode { .. })));
                    }
                    assert_eq!((node.zone_id, node.model_id, node.presentation.name_id), (zone, model, Some(name)));
                    arena.position = node.position;
                    arena.position[0] += 1.5;
                    let request = npc_interact(node.guid);
                    let mut outside = arena.clone();
                    outside.zone_id = 0;
                    self.now += 100;
                    assert!(!send(&mut self.game, &outside, &request, self.now).changed);
                    self.game.update_npc_visibility(&arena).unwrap();
                    let picked = send(&mut self.game, &arena, &request, self.now + 1);
                    if id == 3958560 {
                        assert!(picked.replies.contains(&osfr_tools::chat::string_say(node.guid, 18073)));
                    }
                    assert!(removed(&picked, node.guid), "quest {id}, site {index}");
                    if personal {
                        assert!(self.game.take_group_credits().is_empty());
                        if index == 0 && total > 1 {
                            // (R) Even past the one-second cooldown, visit another site.
                            self.now += 1_100;
                            let tick = self.game.tick(&arena, self.now).unwrap();
                            assert!(!npc_quest_chain::added(&tick, node.guid));
                        }
                    }
                    assert!(!send(&mut self.game, &arena, &request, self.now + 2).changed);
                    assert_eq!(counts(&self.game, id)[i], index as u32 + 1);
                }
                assert_eq!(self.game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Fighting);
                if id == 3957980 {
                    self.take_exit(&mut arena, fight);
                }
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id)[i], needed, "quest {id}: kept sample after leaving");
                return;
            }
            if battle == 14007 {
                self.clear_cave(&mut arena, fight, id);
                quest_battle::leave(&mut self.game, &arena, &mut self.now);
                assert_eq!(counts(&self.game, id)[i], needed, "quest {id}: after cave return");
                return;
            }
            if battle == 14041 {
                // Approach Hildegarde before the first descent. Her challenge opens
                // the camp; going directly to the Bruisers skips that trigger.
                arena.position = fight.points["intro"][0];
                for _ in 0..15 {
                    self.now += 1000;
                    self.game.tick(&arena, self.now).unwrap();
                }
                assert_eq!(counts(&self.game, id), expected, "the host is not a kill");
            }
            if battle == 14115 {
                // The counselors sleep until the player reaches the guard post.
                arena.position = fight.points["guard"][0];
                self.now += 1000;
                self.game.tick(&arena, self.now).unwrap();
            }
            if battle == 14016 {
                self.reunite_cubs(&mut arena, fight);
                assert_eq!(counts(&self.game, id), expected, "cub rescues aren't defeats");
            }
            if id == 3110023 {
                let medicine = npc_quest_chain::pickups("quest-patterwings-medicine-q3110023").remove(0);
                let collect = |c: &mut Client, arena: &mut CharacterState| {
                    arena.position = medicine.position;
                    c.game.update_npc_visibility(arena).unwrap();
                    c.game.take_group_credits();
                    c.now += 500;
                    let click = npc_interact(medicine.guid);
                    let picked = send(&mut c.game, arena, &click, c.now);
                    assert!(npc_quest_chain::removed(&picked, medicine.guid));
                    assert!(c.game.take_group_credits().is_empty());
                    assert!(!send(&mut c.game, arena, &click, c.now + 1).changed);
                };
                // Compare both supported orders starting from the identical live instance.
                let mut late = Client::new(self.game.clone(), self.at.clone());
                late.now = self.now;
                let mut scene = arena.clone();
                late.kill_named(&mut scene, fight, "boss");
                late.now += 500;
                late.game.tick(&scene, late.now).unwrap();
                assert_eq!(counts(&late.game, id), [1, 0, 0]);
                collect(&mut late, &mut scene);
                assert_eq!(counts(&late.game, id), [1, 1, 0]);
                collect(self, &mut arena);
                assert_eq!(counts(&self.game, id), [0, 1, 0]);
            }
            // When the fighting pauses, follow the miner to the cave-in rather than
            // waiting forever where the last Robgoblin fell.
            let mut escort = fight.roster.iter().enumerate().find(|(_, a)| a.key == "miner")
                .map(|(i, a)| (fight.guid(Some(i)), a.spot));
            let nettalie = fight.roster.iter().position(|a| a.key == "nettalie").map(|i| fight.guid(Some(i)));
            let mut opened = false;
            let mut qualifying = 0;
            let mut member = greenwood.then(|| {
                self.game.take_group_credits();
                self.game.clone()
            });
            let mut target = None;
            let mut chest = (battle == 14091).then(|| fight.roster.iter().position(|a| a.key == "treasure").unwrap());
            // Pixie Hunters ends by releasing four dancers, not killing Macannis.
            let macannis = (battle == 14085).then(|| {
                fight.guid(Some(fight.roster.iter().position(|a| a.key == "boss").unwrap()))
            });
            let mut dancers = fight.roster.iter().enumerate()
                .filter(|(_, actor)| actor.tags.iter().any(|tag| tag == "fairy"));
            if quake {
                use osfr_tools::item_bar::use_wire::{Target, encode_client_request_start_ability};
                // A full bar per visit. The area hit still earns one use,
                // not one per nearby body. Basic attacks below earn none.
                let run = self.game.state().encounter.unwrap().active.unwrap();
                let e = run.enemies.iter().find(|e| targets.contains(&e.guid) && !e.dormant).unwrap();
                arena.position = e.position;
                self.now += 700;
                let cast = encode_client_request_start_ability(1, 1, Target::Guid(e.guid));
                send(&mut self.game, &arena, &cast, self.now);
                earned += 1;
                assert_eq!(counts(&self.game, id)[i], earned, "Quake on Marauder {}", e.guid);
            }
            for _ in 0..900 {
                let run = self.game.state().encounter.unwrap().active.unwrap();
                assert_eq!(run.encounter_id, battle);
                assert_eq!(run.phase, EncounterPhase::Fighting,
                    "quest {id}, battle {battle} at {:?}, target {target:?}", counts(&self.game, id));
                self.now += 700;
                let mut shot = None;
                // An open route can reach the boss before the required hunt or drop targets.
                // Clear guards before their protected leader even when the leader is the target.
                // The visible sentry behind the vortex is not a target until she crosses it.
                // The Prince is visible even during his opening orders and the gaps between packs.
                let live = run.enemies.iter().filter(|e| e.health > 0 && !e.dormant && Some(e.guid) != macannis
                    && (Some(e.guid) != nettalie || e.position[2] < 283.)
                    && (!prince || qualifying == 8 || targets.contains(&e.guid)));
                // Wait out Hildegarde's room handoffs rather than attacking her speaker.
                let speaking = battle == 14041 && live.clone().any(|e| {
                    fight.roster.iter().enumerate().any(|(slot, actor)| {
                        actor.kind == "speaker" && fight.guid(Some(slot)) == e.guid
                    })
                });
                let next = live.filter(|_| !speaking).min_by_key(|e| {
                    // Clear both of Verda's Seerdoctors and the Stranger's Greater
                    // Hound before their leaders. Roster order is alphabetical.
                    let protected = fight.roster.iter().enumerate().any(|(i, a)| {
                        (a.guarded_by.is_some() || a.boss && (matches!(battle, 13052 | 14008 | 14037 | 14076 | 14083)
                            || id == 3958681 && battle == 14016))
                            && fight.guid(Some(i)) == e.guid
                    });
                    let priority = if matches!(battle, 14008 | 14003 | 14037) {
                        // Advance pack by pack, not between distant bounty targets.
                        arena.position.iter().zip(e.position)
                            .map(|(a, b)| (a - b).powi(2)).sum::<f32>() as u32
                    } else {
                        u32::from(earned < needed && !targets.contains(&e.guid))
                    };
                    (protected, priority)
                });
                if let Some(e) = next {
                    arena.position = e.position;
                    if target != Some(e.guid) {
                        send(&mut self.game, &arena, &npc_interact(e.guid), self.now);
                        target = Some(e.guid);
                    }
                    let hit = send(&mut self.game, &arena, &npc_select(e.guid, 103), self.now);
                    if drop && enemy_hp(&hit.replies, e.guid) == Some(0) {
                        if targets.contains(&e.guid) {
                            qualifying += 1;
                            let max = (earned + 1).min(needed);
                            if !wrong_room {
                                if id == 3957502 {
                                    assert_eq!(counts(&self.game, id)[i], earned, "mail must be picked up");
                                    if let Some(pile) = hit.replies.iter()
                                        .filter_map(|p| osfr_tools::startup_world::parse_add_npc(p).ok())
                                        .find(|s| s.name_string_id == 46_768 && s.model_id == 27)
                                    {
                                        let click = npc_interact(pile.actor_id);
                                        self.now += 10;
                                        send(&mut self.game, &arena, &click, self.now);
                                        send(&mut self.game, &arena, &click, self.now + 1);
                                        earned = max;
                                    }
                                } else if !matches!(id, 3957507 | 3958507) {
                                    let next = counts(&self.game, id)[i];
                                    assert!((earned..=max).contains(&next), "quest {id}: invalid drop credit {next}");
                                    earned = next;
                                } else {
                                    earned = max;
                                }
                            }
                        }
                        assert_eq!(counts(&self.game, id)[i], earned, "quest {id}, battle {battle}, hit {}", e.guid);
                    }
                    shot = Some(hit);
                } else if macannis.is_some() && qualifying as usize == targets.len() {
                    // A quiet gap between rings is not the end of the fourth wave.
                    if let Some((slot, dancer)) = dancers.next() {
                        arena.position = dancer.spot;
                        let click = npc_interact(fight.guid(Some(slot)));
                        shot = Some(send(&mut self.game, &arena, &click, self.now));
                    }
                } else if let Some(slot) = chest.take() {
                    arena.position = fight.roster[slot].spot;
                    shot = Some(send(&mut self.game, &arena, &npc_interact(fight.guid(Some(slot))), self.now));
                } else if let Some((_, pos)) = escort {
                    arena.position = pos;
                } else if let Some(point) = match battle {
                    14018 => Some("tomb"),
                    14075 if run.enemies.iter().any(|e| Some(e.guid) == nettalie && e.health > 0) => {
                        arena.position = [176., -6.51, 281.]; // Approach the closed vortex from the basin.
                        None
                    }
                    14075 => Some("bridge"),
                    14027 => Some("child"),
                    14042 => Some("clearing"),
                    14047 => Some("shrine"),
                    14029 => Some("summit"),
                    14043 => Some("practice"),
                    // The Prince waits for the player at each post before releasing the next pack.
                    14086 if prince && qualifying == 2 => Some("north"),
                    14086 if prince && qualifying == 5 => Some("south"),
                    14096 => Some("yeti_spot"),
                    13003 => Some("speaker"),
                    _ => None,
                } {
                    arena.position = fight.points[point][0];
                }
                let tick = self.game.tick(&arena, self.now).unwrap();
                if goal["kind"] == "defeat" {
                    // A Warrior's Counterattack can finish a different Cultist during
                    // the enemy turn. Count each live target once across both packets.
                    let exchange = || shot.iter().chain([&tick]);
                    let mut deaths = run.enemies.iter().filter(|enemy| {
                        enemy.health > 0 && !enemy.dormant && targets.contains(&enemy.guid)
                            && exchange().any(|out| enemy_hp(&out.replies, enemy.guid) == Some(0))
                    }).count() as u32;
                    if let Some(boss) = bumbler {
                        // The two rock throwers are allies. They have no enemy HP row;
                        // the Bumbler's 32/7 knockout, not a player attack, kills each.
                        deaths += exchange().flat_map(|out| &out.replies).filter(|p| {
                            p.starts_with(&[32, 0, 7, 0]) && p[4..12] == boss.to_le_bytes()
                                && p[41] == 1 && targets.contains(&u64::from_le_bytes(p[20..28].try_into().unwrap()))
                        }).count() as u32;
                    }
                    qualifying += deaths;
                    let previous = earned;
                    if !wrong_room {
                        earned = (earned + deaths).min(needed);
                    }
                    assert_eq!(counts(&self.game, id)[i], earned, "quest {id}, battle {battle}, target {target:?}");
                    if matches!(id, 3958678 | 3958679 | 3958681) && previous < needed && earned == needed {
                        let goal = i as u32 + 1;
                        assert!(exchange().any(|out| npc_quest_chain::objective_activated(out, id, goal + 1)),
                            "quest {id}: the final kill opens the return before the exit");
                        assert_eq!(npc_quest_chain::pending_turnin(&self.game), None);
                    }
                    if id == CATASTROPHE && wrong_room && qualifying > 0 {
                        quest_battle::leave(&mut self.game, &arena, &mut self.now);
                        assert_eq!(counts(&self.game, id), [0, 0], "Marauders' Snapper must not count");
                        return;
                    }
                    if prince && deaths > 0 {
                        // 506rO_mhaSs at 70, 98 and 146 s: the three groups end at 2, 5 and 8.
                        let standing = run.enemies.iter().filter(|e| {
                            e.health > 0 && !e.dormant && targets.contains(&e.guid)
                        }).count() as u32;
                        let end = match previous { 0..=1 => 2, 2..=4 => 5, _ => 8 };
                        assert_eq!(previous + standing, end, "servants in the released pack");
                    }
                    if let Some(member) = &mut member {
                        for event in self.game.take_group_credits() {
                            member.receive_group_credit(event, None).unwrap();
                        }
                        assert_eq!(counts(member, id)[0], earned, "quest {id}: grouped Archer");
                        assert!(member.take_group_credits().is_empty(), "no echo");
                    }
                    if greenwood || prince {
                        use npc_quest_chain::{objective_activated, objective_complete, objective_update};
                        if previous < earned {
                            assert!(exchange().any(|out| objective_update(out, id, 1, earned)));
                        }
                        let finished = previous < needed && earned == needed;
                        assert_eq!(exchange().any(|out| objective_complete(out, id, 1)), finished);
                        assert_eq!(exchange().any(|out| objective_activated(out, id, 2)), finished);
                        if finished {
                            assert_eq!(qualifying, needed - before);
                            assert!(!exchange().any(|out| npc_quest_chain::added(out, fight.guid(None))));
                            let active = self.game.state().encounter.unwrap().active.unwrap();
                            assert_eq!(active.phase, EncounterPhase::Fighting);
                            if prince {
                                let boss = fight.guid(Some(fight.roster.iter().position(|a| a.boss).unwrap()));
                                assert_eq!(counts(&self.game, id), [8, 0]);
                                assert!(exchange().any(|out| objective_update(out, id, 1, 8)
                                    && objective_complete(out, id, 1) && objective_activated(out, id, 2)
                                    && targets.iter().any(|&guid| enemy_hp(&out.replies, guid) == Some(0))),
                                    "the eighth knockout itself activates Return to Tarisa");
                                assert!(active.enemies.iter().any(|e| e.guid == boss && e.health > 0 && !e.dormant),
                                    "Return to Tarisa must be active while the Prince is still alive");
                            }
                            if let Some(boss) = bumbler {
                                assert!(active.enemies.iter().any(|e| e.guid == boss && e.health > 0 && !e.dormant),
                                    "Return to Lugabow opens while the Bumbler is still fighting");
                            }
                        }
                    }
                }
                if let Some((guid, pos)) = &mut escort {
                    for p in &tick.replies {
                        if p.starts_with(&[125, 0]) && p[2..10] == guid.to_le_bytes() {
                            *pos = [10, 14, 18].map(|a| f32::from_le_bytes(p[a..a + 4].try_into().unwrap()));
                        }
                    }
                }
                if shot.iter().chain([&tick]).flat_map(|out| &out.replies).any(|p| {
                    p.starts_with(&[35, 0, 2, 0]) && p[4..12] == fight.guid(None).to_le_bytes()
                }) {
                    opened = true;
                    break;
                }
            }
            assert!(opened, "quest {id}, battle {battle} did not open the exit; {earned}/{needed}");
            assert_eq!(counts(&self.game, id)[i], earned, "quest {id}: exit only opened");
            if id == CONSUMED {
                assert_eq!(counts(&self.game, id), [1, 1, 1, 0, 0]);
                if wins == 0 {
                    // The walkthrough explicitly allows taking the prize and coming back.
                    self.take_exit(&mut arena, fight);
                    quest_battle::leave(&mut self.game, &arena, &mut self.now);
                    assert_eq!(counts(&self.game, id), [1, 1, 1, 0, 0]);
                    assert_eq!(self.game.npc_model(door.guid), Some(404));
                    wins += 1;
                    continue;
                }
                arena.position = fight.points["relic"][0];
                for _ in 0..=18 {
                    self.now += 1000;
                    self.game.tick(&arena, self.now).unwrap();
                }
                assert_eq!(counts(&self.game, id)[i], 0, "dialogue is not a defeat");
                assert!(targets.contains(&quest_battle::target(&self.game).guid));
                quest_battle::kill(&mut self.game, &mut arena, &mut self.now);
                assert_eq!(counts(&self.game, id), [1, 1, 1, 1, 0]);
                earned = 1;
                assert_eq!(self.game.npc_model(door.guid), None);
            }
            if id == 3030038 {
                assert_eq!(counts(&self.game, id), [1, 1, 0], "duel before the door, not a Mayor report");
                assert!(!self.game.can_join_group_battle(battle));
            }
            if id == 3010033 {
                assert_eq!(counts(&self.game, id), [1, 0]);
                assert!(!self.game.can_join_group_battle(battle));
            }
            match (id, battle) {
                (3150002, 14055) => assert_eq!(counts(&self.game, id), [3, 0]),
                (3150003, 14013) => assert_eq!(counts(&self.game, id), [1, before + 2, 0],
                    "only the two Bouncers count; the return to Morninglory is separate"),
                (3010005, 14076) => {
                    assert_eq!((before, qualifying, needed), (wins * 8, 8, 9));
                    assert_eq!(counts(&self.game, id), [if wins == 0 { 8 } else { 9 }, 0]);
                }
                (3010007, 14010) => assert_eq!(counts(&self.game, id), [20, 0]),
                (3010008, 14010) => {
                    assert_eq!((before, qualifying, needed), (wins * 28, 28, 30));
                    assert_eq!(counts(&self.game, id), [if wins == 0 { 28 } else { 30 }, 0, 0]);
                }
                (3010011, 14010) => assert_eq!(counts(&self.game, id), [5, 0]),
                (3010026, 14050) => assert_eq!(counts(&self.game, id), [12, 0]),
                (3010027, 14011) => assert_eq!(counts(&self.game, id), [1, 1, 10, 0]),
                (3010028, 14012) => assert_eq!(counts(&self.game, id), [1, 1, 0]),
                (3010034, 14008) => assert_eq!(counts(&self.game, id), [12, 0]),
                (3030022, 14010) => assert_eq!(earned, 20, "one creek clear has 28 Pondblasters; the counter caps at 20"),
                (3030022, 14038) => assert_eq!(counts(&self.game, id), [20, 10, 4, 0],
                    "both snake hunts finish on the same trip; the return is separate"),
                (3010031, 14011) => assert_eq!(earned - before, 14, "neither boss nor starter counts"),
                (3010031, 14012) => assert_eq!(counts(&self.game, id), [28, 10, 0]),
                (3110014, 14006) => assert_eq!(earned - before, 12, "no Captain or Snapper credit"),
                (3110014, 14083) => assert_eq!(earned - before, 3, "Niobe is not a fourth ninja"),
                (3110019, 14082) => assert_eq!(counts(&self.game, id), [before + 10, 0, 0, 0]),
                (3110019, 14037) => assert_eq!(counts(&self.game, id), [20, 20, 1, 30],
                    "the serpent, regular snakes and forest Floren count during the same visit"),
                _ => {}
            }
            if id == 3010010 {
                let expected = match battle {
                    14017 => [15, 0, 0, 0, 0],
                    13003 => [15, 18, 10, 2, 0],
                    _ => unreachable!(),
                };
                assert_eq!(counts(&self.game, id), expected, "one visit, no report on clear");
            }
            if id == 3110023 {
                assert_eq!(counts(&self.game, id), [1, 1, 0], "still owe Michi a report");
            }
            if id == 3030036 && battle == 14040 {
                assert_eq!(earned - before, 6, "six Operatives, no Tricksters or Mailbit");
            } else if id == 3030036 && battle == 14041 {
                assert_eq!(counts(&self.game, id), [12, 10, 0], "fixed Bruisers suffice in one visit");
            } else if id == 3030042 && battle == 14008 {
                assert_eq!(counts(&self.game, id), [20, 10, 2, 0, 0], "the Fort cannot supply Brugo");
            }
            if id == 3030031 && battle == 13035 {
                assert_eq!(earned, (before + 9).min(10), "Colder Weather counts Frosty, not Icy Yetis");
            } else if id == 3957410 {
                assert_eq!((earned, needed), (12, 12), "both Yeti variants must count in a single visit");
            } else if battle == 14066 {
                assert_eq!((earned, needed), (9, 9), "one clear must send the player back to Chaggis");
            } else if battle == 14070 {
                assert_eq!(counts(&self.game, id), [6, 3, 0], "both species in one clear, not the return talk");
            }
            if id == 3160033 {
                assert_eq!(counts(&self.game, id), [1, 1, 0, 0], "Hailstorm alone cannot free Sven");
                let site = npc_quest_chain::pickups("quest-sven-q3160033").remove(0);
                arena.position = site.position;
                self.game.update_npc_visibility(&arena).unwrap();
                self.game.take_group_credits();
                self.now += 300;
                let talk = send(&mut self.game, &arena, &npc_interact(site.guid), self.now);
                assert!(npc_quest_chain::removed(&talk, site.guid));
                assert!(talk.replies.iter().any(|p| p.starts_with(&[15, 0, 4, 0])
                    && p[4..12] == site.guid.to_le_bytes() && p[12..16] == 116354i32.to_le_bytes()));
                assert!(self.game.take_group_credits().is_empty());
                let stale = send(&mut self.game, &arena, &npc_interact(site.guid), self.now + 1);
                assert!(!npc_quest_chain::removed(&stale, site.guid));
                assert_eq!(counts(&self.game, id), [1, 1, 1, 0]);
            }
            self.take_exit(&mut arena, fight);
            if clear {
                earned = counts(&self.game, id)[i];
                assert_eq!(earned, 1, "quest {id}: taking the exit from {battle}");
            } else if wrong_room || drop {
                assert!(qualifying > 0, "quest {id}, battle {battle}: no matching enemies defeated");
            } else {
                assert!(earned > before, "quest {id}, battle {battle}: no qualifying kills");
            }
            quest_battle::leave(&mut self.game, &arena, &mut self.now);
            assert_eq!(counts(&self.game, id)[i], earned, "quest {id}: return from {battle}");
            wins += 1;
            if wrong_room {
                assert_eq!(earned, 0, "quest {id}: {battle} is not the requested encounter");
                println!("quest {id}: wrong fight {battle}, {qualifying} targets, zero credit");
                return;
            }
            assert!(!drop || wins < 20, "quest {id} stuck at {earned}/{needed} in {battle}");
        }
        println!("quest {id}: {earned}/{needed}, {wins} clears of {battle} in {}", scene.scene);
    }

    fn take_exit(&mut self, arena: &mut CharacterState, fight: &Fight) {
        arena.position = fight.exit_spot();
        self.now += 500;
        let clothing = |game: &Gameplay| {
            let pool = &fight.rewards.bonus_by_job[&npc_quest_chain::active_job(game)];
            game.state().inventory.items.iter().filter(|item| pool.contains(&item.definition_id))
                .map(|item| item.count).sum::<u32>()
        };
        let bonus = matches!(fight.id, 14016 | 14042).then(|| clothing(&self.game));
        send(&mut self.game, arena, &npc_interact(fight.guid(None)), self.now);
        assert_eq!(self.game.state().encounter.unwrap().active.unwrap().phase, EncounterPhase::Won);
        if let Some(before) = bonus {
            let gained = clothing(&self.game) - before;
            // Howling Hills also has Rubber Match gear on its Brawler wheel.
            if fight.id == 14016 {
                assert!((1..=2).contains(&gained), "rescuing three cubs awards clothing");
            } else {
                assert_eq!(gained, 1, "three Hedge Knights award one Brawler piece");
            }
        }
    }

    fn reunite_cubs(&mut self, arena: &mut CharacterState, fight: &Fight) {
        let mut following = BTreeSet::new();
        for (slot, actor) in fight.roster.iter().enumerate().filter(|(_, a)| a.key.starts_with("cub_")) {
            let guid = fight.guid(Some(slot));
            arena.position = actor.spot;
            self.now += 100;
            send(&mut self.game, arena, &npc_interact(guid), self.now);
            following.insert(guid);
        }
        assert_eq!(following.len(), 3);
        arena.position = fight.roster.iter().find(|s| s.key == "mother").unwrap().spot;
        for _ in 0..120 {
            self.now += 250;
            let tick = self.game.tick(arena, self.now).unwrap();
            for p in tick.replies {
                if p.starts_with(&[15, 0, 4, 0]) && p[12..16] == 140093_i32.to_le_bytes() {
                    let cub = u64::from_le_bytes(p[4..12].try_into().unwrap());
                    assert!(following.remove(&cub), "unexpected or duplicate reunion");
                }
            }
            if following.is_empty() {
                return;
            }
        }
        panic!("cubs not reunited: {following:?}");
    }
}
