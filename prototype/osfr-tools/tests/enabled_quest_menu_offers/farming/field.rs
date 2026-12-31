use super::*;
use mining_quest_chain::word;
use osfr_tools::housing_native::FixtureItemList;

#[path = "tools.rs"]
mod tools;
#[path = "membership.rs"]
mod membership;

const SOIL: i32 = 77_745;
const BERRY: i32 = 38_715;
const WATER: i32 = 15_962;
const BED: [f32; 3] = [1398., 0.07196, 751.];
const SOWING: u64 = 1_900_000_000_000;

fn played(packets: &[Vec<u8>], actor: u64, slot: u32) -> usize {
    packets.iter().filter(|p| p.starts_with(&[35, 0, 8, 0])
        && p[4..12] == actor.to_le_bytes() && word(p, 12) == slot).count()
}

fn assert_cast(out: &Outcome, slot: u32) {
    let progress = response(out, 36, 3);
    assert_eq!(word(progress, 24), 0, "the progress bar must not queue a second clip");
    assert_eq!(progress[36], 1);
    for packets in [&out.replies, &out.nearby] {
        let mut plays = packets.iter().filter(|p| p.starts_with(&[35, 0, 8, 0])
            && p[4..12] == CHARACTER.to_le_bytes());
        let play = plays.next().expect("missing farm animation");
        assert_eq!((word(play, 12), word(play, 16), play[20]), (3_900_000 + slot, 1, 0));
        assert!(plays.next().is_none());
    }
}

fn assert_release(out: &Outcome, slot: u32) {
    for packets in [&out.replies, &out.nearby] {
        let mut stops = packets.iter().filter(|p| p.starts_with(&[36, 0, 18, 0]));
        let stop = stops.next().expect("missing farm animation release");
        assert_eq!(&stop[4..12], &CHARACTER.to_le_bytes());
        assert_eq!(word(stop, 12), 3_900_000 + slot);
        assert!(stops.next().is_none());
    }
}

fn response(out: &Outcome, family: u8, sub: u8) -> &[u8] {
    out.replies.iter().find(|p| p.starts_with(&[family, 0, sub, 0]))
        .unwrap_or_else(|| panic!("missing {family}/{sub}"))
}

impl FarmRun {
    fn use_actor(&mut self, actor: &NpcSpawn) -> Outcome {
        self.pose(actor.position[..3].try_into().unwrap());
        self.click(actor.actor_id)
    }

    fn equip(&mut self, tool: u8) {
        if tool != 0 {
            self.use_actor(&self.fixture(if self.client.at.zone_id == 34 { 3415 } else { 3799 }));
            self.send(vec![188, 0, 6, 0]);
        }
        let out = self.send(vec![188, 0, 7, 0, tool, 0, 0, 0]);
        assert_eq!(&response(&out, 188, 23)[4..], &[1, tool, 0, 0, 0]);
    }

    fn place(&mut self, item: i32, at: [f32; 3]) -> Outcome {
        self.pose(at);
        let opened = self.send(vec![127, 0, 6, 0, 1]);
        let list = FixtureItemList::decode(&response(&opened, 127, 43)[2..]).unwrap();
        let selected = list.items.iter().find(|i| i.item_definition_id == item).unwrap();
        let mut p = vec![127, 0, 2, 0];
        p.extend((selected.fixture_guid as u32).to_le_bytes());
        for n in at.into_iter().chain([1., 0., 0., 0., 0., 1.]) {
            p.extend(n.to_le_bytes());
        }
        let placed = self.send(p);
        self.send(vec![127, 0, 6, 0, 0]);
        placed
    }

    fn open_bed(&mut self, now: u64, bed: [f32; 3]) -> Outcome {
        self.client.game.set_event_clock(Some(now));
        let placed = self.place(SOIL, bed);
        let mound = spawns(&placed).find(|s| s.model_id == 3416).unwrap();
        self.click(mound.actor_id)
    }

    fn select_seed(&mut self, menu: &Outcome, seed: i32) -> Outcome {
        let mut request = vec![188, 0, 2, 0];
        request.extend(seed.to_le_bytes());
        request.extend(&response(menu, 188, 24)[4..12]);
        self.send(request)
    }

    fn sow(&mut self, seed: i32, now: u64, bed: [f32; 3]) -> NpcSpawn {
        let menu = self.open_bed(now, bed);
        self.plant(&menu, seed)
    }

    fn plant(&mut self, menu: &Outcome, seed: i32) -> NpcSpawn {
        let before = self.held(seed);
        self.select_seed(menu, seed);
        let planted = self.tick(10_000);
        assert_eq!(self.held(seed) + 1, before, "planting {seed}");
        let crop = spawns(&planted).find(|s| s.model_id == 3417).unwrap();
        assert!(planted.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])
            && p[4..12] == crop.actor_id.to_le_bytes() && p[16..20] == 15743i32.to_le_bytes()));
        crop
    }

    fn water(&mut self, crop: &NpcSpawn) {
        self.equip(1);
        self.use_actor(&self.fixture(if self.client.at.zone_id == 34 { 3519 } else { 3800 }));
        self.tick(10_000);
        assert_eq!(self.held(WATER), 3);
        self.use_actor(crop);
        self.tick(10_000);
        assert_eq!(self.held(WATER), 2);
        self.equip(0);
    }

    fn harvest(&mut self, seed: i32, now: u64, seconds: u64, bed: [f32; 3]) -> NpcSpawn {
        let crop = self.sow(seed, now, bed);
        self.water(&crop);
        self.client.game.set_event_clock(Some(now + seconds * 1_000));
        let produce = if seed == 14_261 { 14_263 } else { seed + 38 };
        let before = self.held(produce);
        self.use_actor(&crop);
        let picked = self.tick(10_000);
        assert_eq!(self.held(produce), before + 5, "yield from seed {seed}");
        spawns(&picked).find(|s| s.model_id == 3453).unwrap()
    }

    fn clear(&mut self, bed: NpcSpawn) {
        let start = self.use_actor(&bed);
        if !start.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])) {
            response(&self.tick(3_000), 36, 3);
        }
        response(&self.tick(6_000), 127, 41);
    }
}

// Each input is the name on a world actor (PC locale) and its farming
// sample, not its Chef bundle. Get enough for one single and every hybrid
// it participates in. Use real pickups so a missing plant breaks the route.
#[test]
fn thirteen_wild_plants_supply_every_mixer_crop_and_the_rank_twenty_unlock() {

    let mut r = FarmRun::from_save(3_960_002, &[(SOIL, 20)], |housing| {
        // Start rank 19 exactly 18 distinct harvests below rank 20.
        let lot = housing.lots.iter_mut().find(|l| l.property_id == 34).unwrap();
        lot.farm.as_mut().unwrap().xp = 88_515;
    });
    let samples = [
        (434044, 38734, 2, 3), (434025, 38735, 2, 3), (434545, 38736, 1, 3),
        (434141, 38737, 3, 1), (434158, 38738, 3, 1), (434163, 38739, 3, 2),
        (434503, 38741, 2, 1), (434504, 38743, 2, 3), (434506, 38745, 2, 1),
        (434507, 38747, 2, 2), (434541, 38749, 2, 2), (434542, 38751, 2, 1),
        (435448, 14262, 1, 2),
    ];
    r.visit(9_500_000_475);
    for (plant, sample, needed, _) in samples {
        let mut got = 0;
        while got < needed {
            got += collection::wild_pick(&mut r, plant, sample).1;
        }
    }
    r.loaded = r.visit(CHUG);
    market::open_machine(&mut r);
    for (_, sample, _, units) in samples {
        let seed = if sample == 14262 { 14261 } else { sample - 19 };
        let before = r.held(seed);
        market::mix(&mut r, &[(sample, 1)], true);
        assert_eq!(r.held(seed), before + units, "sample {sample}");
    }
    for (first, second, seed, units) in [
        (38738, 38739, 38721, 2), (38741, 38735, 38723, 1), (38734, 38743, 38725, 3),
        (38745, 38737, 38727, 1), (38739, 38747, 38729, 2), (38749, 38737, 38731, 2),
        (38738, 38751, 38733, 2),
    ] {
        let counts = |r: &FarmRun| [first, second, seed].map(|id| r.held(id));
        let [a, b, before] = counts(&r);
        market::mix(&mut r, &[(first, 1), (second, 1)], true);
        let [x, y, after] = counts(&r);
        assert_eq!((x, y), (a - 1, b - 1));
        assert_eq!(after, before + units, "hybrid {seed}");
    }
    // FactoryBlueprintRanks final rows and PC growth/Stars tooltip triples
    // 434679–681 and 434800–853. Observe the world actor before picking it.
    let crops = [
        (300, 3445, 30), (900, 3420, 34), (3600, 3490, 50), (86400, 3447, 122),
        (28800, 3461, 80), (7200, 3505, 56), (2700, 3481, 66), (172800, 3496, 136),
        (57600, 3484, 149), (1800, 3487, 39), (900, 3494, 51), (57600, 3454, 99),
        (72000, 3449, 165), (14400, 3502, 63), (7200, 3499, 84), (2700, 3469, 44),
        (21600, 3508, 107), (72000, 3465, 110), (14400, 3458, 95),
    ];
    let mut now = SOWING;
    let mut stars = 88_515;
    for (seed, (seconds, model, xp)) in (38_715..).zip(crops) {
        let menu = r.open_bed(now, BED);
        let preview = response(&menu, 188, 24);
        let allowed = &preview[16..16 + word(preview, 12) as usize * 8];
        let offered = |item| allowed.chunks_exact(8).any(|row| word(row, 4) == item);
        assert!(!offered(14_261));
        assert_eq!(offered(38_733), stars == 90_000);
        if seed == BERRY {
            // The seeds are in the bag but one is lot-specific and the other
            // is locked until the final harvest at rank 19.
            for locked in [14_261, 38_733] {
                let before = r.held(locked);
                let denied = r.select_seed(&menu, locked);
                response(&denied, 188, 20);
                assert_eq!(r.held(locked), before);
            }
        }
        let crop = r.plant(&menu, seed);
        r.water(&crop);
        let mut hover = vec![188, 0, 5, 0];
        hover.extend(crop.actor_id.to_le_bytes());
        let tip = r.send(hover);
        let details = response(&tip, 188, 21);
        assert_eq!(word(details, 20), 148_492 + (seed - BERRY) as u32);
        assert_eq!(f32::from_bits(word(details, 24)), seconds as f32);
        now += seconds * 1000;
        r.client.game.set_event_clock(Some(now));
        let mature = r.tick(10_000);
        let grown = spawns(&mature).find(|s| s.actor_id == crop.actor_id)
            .unwrap_or_else(|| panic!("missing grown actor for seed {seed}"));
        assert_eq!(grown.model_id, model, "seed {seed}");
        let before = r.held(seed + 38);
        r.use_actor(&grown);
        let harvest = r.tick(10_000);
        assert_eq!(r.held(seed + 38), before + 5);
        stars = (stars + xp).min(90_000);
        let lot = r.client.game.own_house_lot(r.client.game.visiting_house().unwrap()).unwrap();
        assert_eq!(lot.farm.unwrap().xp, stars, "seed {seed}");
        if seed == 38_732 {
            assert_eq!(word(response(&harvest, 188, 29), 15), 20);
        }
        r.clear(spawns(&harvest).find(|s| s.model_id == 3453).unwrap());
        now += 1_000;
    }
    r.loaded = r.visit(REGINALD);
    let last = r.harvest(14_261, now, 21_600, BED);
    r.clear(last);
}
// Transfer directly between two copies of the same scene. The stable guide
// GUID and even the player's coordinates can be identical across this move.
fn visit_neighbor(r: &mut FarmRun, farmer: u64) -> Outcome {
    let other = CHARACTER + 1;
    let mut host = r._fixture.game_as(other, None);
    if farmer == REGINALD {
        let mut service = HousingService::with_content(
            FixtureConfig::capture_defaults(), HousingContent::bundled().unwrap(),
        ).unwrap();
        service.grant_deed(other, 11_524).unwrap();
        let mut save = host.state();
        save.housing = Some(service.state());
        host = r._fixture.game_as(other, Some(save));
    } else {
        let outside = character_at_for(other, 0, [0.; 3]);
        host.handle_in_world(&[127, 0, 23, 0], &outside, 1000).unwrap();
    }
    let (at, _) = shipped().giver(CHARACTER, farmer).unwrap();
    let house = host.own_house_lots().into_iter()
        .find(|l| l.property_id == at.zone_id as i32).unwrap().lot_guid;
    assert!(r.client.game.admit_foreign_lot(host.own_house_lot(house).unwrap(), CHARACTER));
    let transfer = r.send(gateway_packets::enter_house(house));
    assert_eq!(transfer.scene_zoning.unwrap().id, at.zone_id as i32);
    r.client.at = at;
    r.client.now += 1_000;
    let mut load = r.client.game.initialize_world(&r.client.at, r.client.now).unwrap();
    load.replies.extend(r.client.game.update_npc_visibility(&r.client.at).unwrap());
    assert!(spawns(&load).any(|a| a.actor_id == farmer));
    assert!(!load.replies.iter().any(|p| p.starts_with(&[35, 0, 10, 0])
        && p.windows(8).any(|w| w == farmer.to_le_bytes())), "home marker at neighbor's");
    assert!(!load.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])));
    load
}

fn guest_greeting(r: &mut FarmRun, farmer: u64, line: u32) {
    let menu = r.click(farmer);
    assert_eq!(npc_quest_chain::find_menu_option(&menu, shipped().title(r.id)), None);
    let talk = r.send(npc_select(farmer, menu_option(&menu, TALK_LABEL)));
    assert_eq!(npc_quest_chain::dialogue_line(&talk.replies), (line, vec![goodbye_dialogue_choice()]));
    assert!(!talk.replies.iter().any(|p| p.starts_with(&[49, 0])));
    let choice = r.send(dialogue_choice(QUEST_CHOICE));
    assert!(npc_quest_chain::dialogue_closed(&choice.replies));
    assert!(!choice.replies.iter().any(|p| p.starts_with(&[49, 0])));
}

#[test]
fn guest_chug_greets_but_only_home_can_reopen_and_pay_a_pending_lesson() {
    use npc_quest_chain::pending_turnin;
    let mut r = FarmRun::begin(3_960_002, &[]);
    pull_weeds(&mut r);
    let (at, _) = shipped().giver(CHARACTER, CHUG).unwrap();
    r.pose(at.position);
    let before = (r.held(SOIL), r.held(BERRY), coins(&r.client.game));
    let menu = r.click(CHUG);
    r.send(npc_select(CHUG, menu_option(&menu, TALK_LABEL)));
    assert_eq!(pending_turnin(&r.client.game), Some(r.id));
    visit_neighbor(&mut r, CHUG);
    let late = r.send(dialogue_choice(QUEST_CHOICE));
    assert!(!late.replies.iter().any(|p| p.starts_with(&[49, 0, 13, 0])));
    guest_greeting(&mut r, CHUG, 435974);
    assert!(!r.send(quest_end_reply(r.id)).changed);
    assert_eq!(pending_turnin(&r.client.game), Some(r.id));
    assert_eq!((r.held(SOIL), r.held(BERRY), coins(&r.client.game)), before);
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.at.zone_id = 0;
    let home = r.visit(CHUG);
    assert_eq!(home.replies.iter().filter(|p| p.starts_with(&[49, 0, 13, 0])).count(), 1);
    assert!(r.send(quest_end_reply(r.id)).changed);
    assert_eq!((r.held(SOIL), r.held(BERRY)), (before.0 + 2, before.1 + 2));
    assert!(!r.send(quest_end_reply(r.id)).changed);

    // A real direct-mode offer has no dialogue choice to intercept.
    r.client.game.open_quests_directly();
    let menu = r.click(CHUG);
    let card = r.send(npc_select(CHUG, menu_option(&menu, TALK_LABEL)));
    assert!(card.replies.iter().any(|p| p.starts_with(&[49, 0, 1, 0])));
    assert_eq!(pending_offer(&r.client.game), Some(3_960_003));
    visit_neighbor(&mut r, CHUG);
    assert_eq!(pending_offer(&r.client.game), None);
    assert!(!r.send(quest_reply(3_960_003, true)).changed);
    guest_greeting(&mut r, CHUG, 435974);
}

#[test]
fn guest_reginald_cannot_advance_landons_errand_or_start_the_chase() {
    let mut r = FarmRun::begin(3_960_109, &[]);
    r.loaded = r.visit(REGINALD);
    let menu = r.click(REGINALD);
    let late = npc_select(REGINALD, menu_option(&menu, TALK_LABEL));
    visit_neighbor(&mut r, REGINALD);
    assert!(!r.send(late).replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
    guest_greeting(&mut r, REGINALD, 435685);
    assert_eq!(r.progress(), [0, 0, 0, 0]);
    r.loaded = r.visit(REGINALD);
    let menu = r.click(REGINALD);
    let home = r.send(npc_select(REGINALD, menu_option(&menu, TALK_LABEL)));
    assert!(spawns(&home).any(|a| a.name_string_id == 435838));
    assert_eq!(r.progress(), [1, 0, 0, 0]);
}
#[test]
fn ten_different_weeds_pay_two_beds_and_two_seeds() {
    let mut r = FarmRun::begin(3_960_002, &[]);
    let bag = (r.held(SOIL), r.held(BERRY));
    pull_weeds(&mut r);
    r.finish();
    assert_eq!((r.held(SOIL), r.held(BERRY)), (bag.0 + 2, bag.1 + 2));
}

fn pull_weeds(r: &mut FarmRun) {
    let weeds: Vec<_> = spawns(&r.loaded).filter(|s| s.model_id == 3424).take(10).collect();
    for (i, weed) in weeds.iter().enumerate() {
        assert_cast(&r.use_actor(weed), 0);
        assert_eq!(r.progress(), [i as u32, 0]);
        assert_release(&r.tick(10_000), 0);
        assert_eq!(r.progress(), [i as u32 + 1, 0]);
    }
}

/// No prerequisite edits, purchased seeds, injected produce or farm XP. Chug's
/// own harvest must pay for his first shopping list in the very same save.
#[test]
fn fresh_wilds_farm_supplies_all_eighteen_lessons_through_the_tiller() {
    let fixture = gathering::fixture().with_bulk_quests();
    fixture.copy_content("travel.json");
    let (game, at, giver) = wilds_farm(&fixture, None);
    let mut r = FarmRun {
        _fixture: fixture,
        client: Client::new(game, at),
        id: 3_960_001,
        accepted: Outcome::default(),
        loaded: Outcome::default(),
    };
    r.client.now = 4_000;
    r.client.game.set_event_clock(Some(SOWING));
    // Leave and re-enter with the referral still in the journal.
    r.loaded = r.visit(CHUG);
    assert_eq!((r.held(BERRY), r.held(SOIL)), (1, 1));
    r.finish();
    r.accept(3_960_002);
    pull_weeds(&mut r);
    r.finish();
    r.accept(3_960_003);
    let crop = r.sow(BERRY, SOWING, BED);
    r.finish();
    r.accept(3_960_004);
    r.water(&crop);
    r.finish();
    r.accept(3_960_005);
    collection::wug_and_samples(&mut r);
    r.client.game.set_event_clock(Some(SOWING + 300_000));
    r.finish();
    r.accept(3_960_006);
    let ripe = r.fixture(3445);
    assert_eq!(ripe.actor_id, crop.actor_id);
    r.use_actor(&ripe);
    let picked = r.tick(10_000);
    let spent = spawns(&picked).find(|s| s.model_id == 3453).unwrap();
    r.clear(spent);
    r.finish();
    r.accept(3_960_007);
    market::open_machine(&mut r);
    for sample in [38_734, 38_735] {
        market::mix(&mut r, &[(sample, 2)], true);
    }
    r.finish();
    r.accept(3_960_008);
    assert_eq!(r.held(78_660), 1);
    let soil = r.held(SOIL);
    let mut now = SOWING + 301_000;
    for (seed, seconds) in [(BERRY, 300), (38_716, 900)] {
        for _ in 0..5 {
            let spent = r.harvest(seed, now, seconds, BED);
            r.clear(spent);
            now += 1000 * (seconds + 1);
        }
    }
    assert_eq!((r.held(78_660), r.held(SOIL)), (0, soil + 100 - 10));
    assert_eq!((r.held(38_753), r.held(38_754), r.held(38_755)), (30, 25, 0));
    r.finish();
    r.accept(3_960_009);
    market::sell(&mut r, 3410, [435_191, 435_208], 750, &[1, 0, 0]);
    assert_eq!((r.held(38_753), r.held(38_754)), (5, 0));
    r.finish();
    let house = r.client.game.visiting_house().unwrap();
    let lot = r.client.game.own_house_lot(house).unwrap();
    assert_eq!(lot.farm.unwrap().xp, 10 + 6 * 30 + 5 * 34);
    // 360 farm XP unlocks rank two, below the Snowberry lesson (rank three).
    let offers = r.client.walk(giver, None).unwrap();
    assert!(!offers.iter().any(|(_, card)| card.quest_id == 3_960_010));
    assert!(offers.iter().any(|(_, card)| card.quest_id == 3_960_017));
    assert!(offers.iter().any(|(_, card)| card.quest_id == 3_960_018));
    // A single crop can be saved, watered and fertilized. Each sample is
    // Chug's one-time acceptance grant; neither costs a shop purchase.
    r.id = 3_960_018;
    let crop = r.sow(BERRY, now, BED);
    now += 120_000;
    r.client.game.set_event_clock(Some(now));
    r.equip(3);
    r.use_actor(&crop);
    r.tick(10_000);
    assert_eq!((r.held(15_967), r.progress()), (0, vec![1, 0]));
    r.equip(0);
    r.finish();
    r.id = 3_960_017;
    r.water(&crop);
    r.equip(2);
    r.use_actor(&crop);
    r.tick(10_000);
    assert_eq!((r.held(15_968), r.progress()), (0, vec![1, 0]));
    r.equip(0);
    r.finish();
    now += 150_000;
    r.client.game.set_event_clock(Some(now));
    r.use_actor(&crop);
    let picked = r.tick(10_000);
    r.clear(spawns(&picked).find(|s| s.model_id == 3453).unwrap());
    now += 1_000;

    buy_soil(&mut r);
    gather_stock(&mut r, &[(434545, 38736, 2), (434044, 38734, 2)]);
    r.loaded = r.visit(CHUG);
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_736, 1)], true);
    market::mix(&mut r, &[(38_734, 1)], true);
    grow(&mut r, &mut now, 38_717, 3_600, 3);
    open_lesson(&mut r, 3, 3_960_010);
    r.visit(collection::WUG);
    gather_stock(&mut r, &[
        (434141, 38737, 97), (434158, 38738, 2), (434163, 38739, 2),
        (434025, 38735, 5), (434503, 38741, 5),
    ]);
    assert_eq!(r.progress(), [8, 0]);
    r.finish();
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_737, 97)], true);
    grow(&mut r, &mut now, 38_718, 86_400, 4);
    open_lesson(&mut r, 4, 3_960_011);
    hunt(&mut r, false, now);
    grow(&mut r, &mut now, 38_718, 86_400, 5);
    open_lesson(&mut r, 5, 3_960_012);
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_736, 1), (38_734, 1)], true);
    r.finish();
    grow(&mut r, &mut now, 38_718, 86_400, 14);
    open_lesson(&mut r, 7, 3_960_013);
    hunt(&mut r, true, now);
    grow(&mut r, &mut now, 38_718, 86_400, 9);
    open_lesson(&mut r, 8, 3_960_014);
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_738, 2), (38_739, 2)], true);
    assert_eq!(r.progress(), [3, 0]);
    r.finish();
    grow(&mut r, &mut now, 38_718, 86_400, 27);
    open_lesson(&mut r, 10, 3_960_015);
    market::open_machine(&mut r);
    market::mix(&mut r, &[(38_735, 5), (38_741, 5)], true);
    grow(&mut r, &mut now, 38_723, 57_600, 5);
    assert_eq!(r.progress(), [25, 0]);
    r.finish();
    grow(&mut r, &mut now, 38_718, 86_400, 38);
    open_lesson(&mut r, 12, 3_960_016);
    till_three(&mut r, now);
    let saved = r._fixture.reload_serialized(&r.client.game);
    for id in 3_960_001..=3_960_018 {
        assert_eq!(quest_status(&saved, id), QuestStatus::Completed, "lost {id}");
    }
}

fn farm_xp(r: &FarmRun) -> u32 {
    let game = &r.client.game;
    game.own_house_lot(game.visiting_house().unwrap()).unwrap().farm.unwrap().xp
}

fn rank(r: &FarmRun) -> u32 {
    let game = &r.client.game;
    game.own_house_lot(game.visiting_house().unwrap()).unwrap().farm.unwrap().rank()
}

fn open_lesson(r: &mut FarmRun, level: u32, id: u32) {
    assert_eq!(rank(r), level);
    r.pose(shipped().giver(CHARACTER, CHUG).unwrap().0.position);
    r.client.game.update_npc_visibility(&r.client.at).unwrap();
    r.accept(id);
}

fn hunt(r: &mut FarmRun, bugs: bool, now: u64) {
    use npc_quest_chain::removed;
    let name = if bugs { 434505 } else { 434502 };
    let wave = |out: &Outcome| spawns(out).filter(|s| s.name_string_id == name).collect::<Vec<_>>();
    let targets = wave(&r.accepted);
    assert_eq!(targets.len(), 8);
    assert!(targets.iter().all(|s| s.is_interactable == 1 && if bugs {
        s.composite_effect_id == 16752
    } else { s.model_id == 3693 }));
    for actor in &targets {
        let arrives = r.accepted.replies.iter().any(|p| p.starts_with(&[35, 0, 8, 0])
            && p[4..12] == actor.actor_id.to_le_bytes() && mining_quest_chain::word(p, 12) == 1404);
        assert_eq!(arrives, !bugs);
    }
    if bugs {
        r.use_actor(&targets[0]);
        r.tick(10_000);
        assert_eq!((r.progress(), r.held(15963)), (vec![0, 0], 8));
        r.equip(7);
    }
    let start = r.use_actor(&targets[0]);
    let slot = if bugs { 7 } else { 8 };
    assert_cast(&start, slot);
    r.pose([1404., BED[1], 755.]);
    assert_release(&r.tick(10_000), slot);
    assert_eq!(r.progress(), [0, 0]);
    for (index, actor) in targets.iter().take(3).enumerate() {
        assert_cast(&r.use_actor(actor), slot);
        assert!(!removed(&r.tick(1_000), actor.actor_id));
        let done = r.tick(1_000);
        assert_release(&done, slot);
        tools::assert_exit(&done, actor);
        r.click(actor.actor_id);
        r.tick(10_000);
        assert_eq!(r.progress(), [index as u32 + 1, 0]);
    }
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.game.set_event_clock(Some(now));
    r.client.at.zone_id = 0;
    r.loaded = r.visit(CHUG);
    let remaining = wave(&r.loaded);
    assert_eq!(remaining.len(), 5);
    if bugs {
        assert_eq!(r.held(15963), 5);
        r.equip(7);
    }
    r.use_actor(&targets[3]);
    r.tick(10_000);
    assert_eq!(r.progress(), [3, 0], "stale actor after reload");
    for actor in remaining.into_iter().rev() {
        r.use_actor(&actor);
        tools::assert_exit(&r.tick(2_000), &actor);
    }
    assert_eq!((r.progress(), r.held(15963)), (vec![8, 0], 0));
    if bugs { r.equip(0); }
    r.finish();
}

fn grow(r: &mut FarmRun, now: &mut u64, seed: i32, seconds: u64, count: u32) {
    for _ in 0..count {
        let spent = r.harvest(seed, *now, seconds, BED);
        r.clear(spent);
        *now += (seconds + 1) * 1000;
    }
}

fn gather_stock(r: &mut FarmRun, supplies: &[(i32, i32, u32)]) {
    for &(plant, sample, count) in supplies {
        while r.held(sample) < count {
            r.tick(600_000);
            collection::wild_pick(r, plant, sample);
        }
    }
}

fn buy_soil(r: &mut FarmRun) {
    use osfr_tools::npc_interaction::decode_coin_merchant_list_165_10;
    r.visit(collection::WUG);
    let wug = shipped().giver(CHARACTER, collection::WUG).unwrap().1;
    let menu = r.click(wug);
    let open = r.send(npc_select(wug, menu_option(&menu, 30139)));
    let list = open.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
    let shop = decode_coin_merchant_list_165_10(list).unwrap();
    r.send(vec![165, 0, 8, 0]);
    r.send(gateway_vendor::coin_buy_packet(wug, shop.fields[0], 78_662, 1));
    assert_eq!(r.held(78_662), 1);
}

#[test]
fn one_bumbleberry_harvest_cannot_advance_both_chug_and_reginald() {
    let mut r = FarmRun::begin(3_960_006, &[(BERRY, 2), (SOIL, 2)]);
    r.loaded = r.visit(REGINALD);
    r.accept(3_960_101);
    collection::ingredients(&mut r);
    r.accept(3_960_102);
    let crop = r.harvest(BERRY, SOWING, 300, BED);
    r.clear(crop);
    assert_eq!(counts(&r.client.game, 3_960_006), [0, 0, 0]);
    assert_eq!(r.progress(), [1, 0, 0, 0]);
    r.loaded = r.visit(CHUG);
    let crop = r.harvest(BERRY, SOWING + 301_000, 300, BED);
    r.clear(crop);
    assert_eq!(counts(&r.client.game, 3_960_006), [1, 1, 0]);
    assert_eq!(r.progress(), [1, 0, 0, 0]);
}

#[test]
fn moving_the_shed_onto_a_quest_pad_keeps_both_farms_playable() {
    use osfr_tools::housing_native::FixtureUpdate;
    for (id, property, shed, name) in [(3_960_011, 34, 3415, 434502), (3_960_107, 33, 3799, 435833)] {
        let mut r = FarmRun::from_save(id, &[], |housing| {
            let lot = housing.lots.iter_mut().find(|l| l.property_id == property).unwrap();
            let mut saved = serde_json::to_value(&lot.farm).unwrap();
            saved["objects"].as_object_mut().unwrap().retain(|_, o| o["kind"] != "Weed");
            lot.farm = serde_json::from_value(saved).unwrap();
        });
        let first = spawns(&r.accepted).find(|a| a.name_string_id == name).unwrap();
        assert_eq!([first.position[0], first.position[2]], [1396., 740.]);
        let actor = r.fixture(shed).actor_id;
        let guid = r.loaded.replies.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
            .map(|p| FixtureUpdate::decode(&p[2..]).unwrap().instance)
            .find(|f| f.npc_guid == actor).unwrap().guid;
        let edit = r.send(vec![127, 0, 6, 0, 1]);
        assert!(npc_quest_chain::removed(&edit, first.actor_id));
        let mut request = vec![127, 0, 5, 0];
        request.extend(guid.to_le_bytes());
        for n in first.position { request.extend(n.to_le_bytes()); }
        request.extend([0; 40]);
        let moved = r.send(request);
        assert!(spawns(&moved).any(|a| a.model_id == shed && a.position == first.position));
        r.accepted = r.send(vec![127, 0, 6, 0, 0]);
        for target in spawns(&r.accepted).filter(|a| a.name_string_id == name) {
            let [x, _, z, _] = target.position;
            assert!((x - 1396.).abs() >= 3. || (z - 740.).abs() >= 3.);
        }
        assert_eq!(r.progress(), [0, 0]);
        if property == 34 {
            hunt(&mut r, false, 102_000);
            assert_eq!(r.fixture(shed).position, first.position);
        } else {
            shamblers::cold_shower(&mut r);
        }
    }
}
#[test]
fn planning_and_abandon_retire_only_the_owners_hunt_targets() {
    use npc_quest_chain::{quest_abandon, removed};
    let mut r = FarmRun::begin(3_960_013, &[]);
    let swarm = spawns(&r.accepted).find(|s| s.name_string_id == 434505).unwrap();
    r.equip(7);
    r.use_actor(&swarm);
    let planning = r.send(vec![127, 0, 6, 0, 1]);
    assert!(removed(&planning, swarm.actor_id));
    r.tick(10_000);
    let resume = r.send(vec![127, 0, 6, 0, 0]);
    let swarms = spawns(&resume).filter(|s| s.name_string_id == 434505).collect::<Vec<_>>();
    assert_eq!(swarms.len(), 8);
    r.equip(7);
    r.use_actor(&swarms[0]);
    let exit = r.send(quest_abandon(r.id));
    assert!(swarms.iter().all(|s| removed(&exit, s.actor_id)));
    r.tick(10_000);
    assert_eq!(r.held(15963), 8);
    assert_eq!(quest_status(&r.client.game, r.id), QuestStatus::Abandoned);
    r.loaded = r.visit(CHUG);
    assert!(!spawns(&r.loaded).any(|s| s.name_string_id == 434505));
}

// One account from deed purchase through Reginald's last hand-in. No synthetic
// prerequisite, farm XP, seed, produce, objective or minigame result.
#[test]
fn a_new_briarwood_owner_finishes_reginalds_chapter_with_earned_crops_and_ranks() {
    let fixture = gathering::fixture().with_bulk_quests();
    fixture.copy_content("houses.json");
    fixture.copy_content("travel.json");
    let supplement = "item-table-supplement.json";
    std::fs::copy(content_dir().with_file_name("release").join(supplement), fixture.path().join(supplement)).unwrap();
    let mut state = fixture.game(None).state();
    state.profiles.as_mut().unwrap().unlocked.insert(ADVENTURER);
    state.inventory.coins = 50;
    state.sc_wallet = Some(osfr_tools::station_cash::Wallet { balance: 500, ..Default::default() });
    let mut game = fixture.game(Some(state));
    game.set_event_clock(Some(SOWING));
    let at = character_at_for(CHARACTER, 0, [0.; 3]);
    game.initialize_world(&at, 0).unwrap();
    let reginald = shipped().giver(CHARACTER, REGINALD).unwrap().1;
    let mut r = FarmRun {
        _fixture: fixture, client: Client::new(game, at), id: 3_960_101,
        accepted: Outcome::default(), loaded: Outcome::default(),
    };
    assert!(r.send(gateway_packets::marketplace_order(1, 11524, 1, "0")).changed);
    assert!(r.client.game.state().sc_wallet.unwrap().balance < 500);
    r.loaded = r.visit(REGINALD);

    assert_eq!(rank(&r), 1);
    r.accept(3_960_101);
    collection::ingredients(&mut r);
    assert!(!r.client.walk(reginald, None).unwrap().iter().any(|(_, c)| c.quest_id == 3_960_102));

    // Buy one large soil bag. Gather enough for successive crops in the
    // field, waiting for regrowth between picks rather than reusing a node.
    buy_soil(&mut r);
    let supplies = [
        (434044, 38734, 1), (434545, 38736, 2), (434507, 38747, 1),
        (435448, 14262, 4), (434141, 38737, 43), (434503, 38741, 493),
        (434541, 38749, 1), (434542, 38751, 1),
    ];
    gather_stock(&mut r, &supplies);
    r.loaded = r.visit(REGINALD);
    market::open_machine(&mut r);
    for (_, sample, count) in supplies {
        market::mix(&mut r, &[(sample, count)], true);
    }
    let mut now = SOWING;

    // Rank 1 -> 3 -> 9 -> 15. The first two crops also stock Simone's cart.
    grow(&mut r, &mut now, 14_261, 21_600, 6);
    grow(&mut r, &mut now, 38_717, 3_600, 5);
    grow(&mut r, &mut now, 38_718, 86_400, 43);
    grow(&mut r, &mut now, 38_722, 172_800, 168);
    assert_eq!(rank(&r), 15);
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.game.set_event_clock(Some(now));
    r.client.at.zone_id = 0;
    r.loaded = r.visit(REGINALD);
    r.accept(3_960_102);
    assert_eq!(r.progress(), [0, 0, 0, 0], "earlier harvests aren't new quest actions");
    for (seed, seconds) in [(BERRY, 300), (38_717, 3_600), (38_728, 14_400)] {
        grow(&mut r, &mut now, seed, seconds, 1);
    }
    r.finish();
    r.accept(3_960_103);
    shamblers::madness(&mut r);
    r.accept(3_960_104);
    market::sell(&mut r, 3796, [435_204, 435_199], 770, &[0, 0]);
    assert_eq!((r.held(14_263), r.held(38_755)), (5, 5));
    r.finish();
    r.accept(3_960_105);
    r.finish();
    r.accept(3_960_106);
    r.track();
    r.loaded = r.visit(REGINALD);
    let farmer = spawns(&r.loaded).find(|s| s.actor_id == REGINALD).unwrap();
    r.check_pin(&r.loaded, 1, &farmer);
    r.finish();
    r.accept(3_960_107);
    shamblers::cold_shower(&mut r);
    r.accept(3_960_108);
    collection::herbs(&mut r);
    r.accept(3_960_109);
    shamblers::florens(&mut r);
    assert!(!r.client.walk(reginald, None).unwrap().iter().any(|(_, c)| c.quest_id == 3_960_110));
    r.loaded = r.visit(REGINALD);
    grow(&mut r, &mut now, 38_722, 172_800, 325);
    assert_eq!(rank(&r), 19);
    r.loaded = r.visit(REGINALD);
    r.accept(3_960_110);
    for (seed, seconds) in [(38_732, 72_000), (14_261, 21_600), (38_730, 2_700)] {
        grow(&mut r, &mut now, seed, seconds, 1);
    }
    r.finish();
    let saved = r._fixture.reload_serialized(&r.client.game);
    for id in 3_960_101..=3_960_110 {
        assert_eq!(quest_status(&saved, id), QuestStatus::Completed, "lost {id}");
    }
}
#[test]
fn overlapping_harvests_survive_reconnect_and_only_level_their_own_farm() {
    // Two actual plots, identical grid square. The owner leaves the Wilds
    // before its 5-minute crop is ripe, then disconnects on Briarwood.
    let mut r = FarmRun::from_save(3_960_002, &[(14_261, 1), (78_035, 1), (SOIL, 1)], |housing| {
        for lot in &mut housing.lots {
            if let Some(farm) = &mut lot.farm { farm.xp = 0; }
        }
    });

    let wild = r.sow(BERRY, SOWING, BED);
    r.water(&wild);
    r.loaded = r.visit(REGINALD);
    let briar = r.sow(14_261, SOWING + 10_000, BED);
    r.water(&briar);
    let left = r.held(SOIL);
    r.client.game = r._fixture.reload_serialized(&r.client.game);
    r.client.at.zone_id = 0;
    r.client.game.set_event_clock(Some(SOWING + 300_000));
    r.loaded = r.visit(CHUG);
    assert_eq!(r.held(SOIL), left);
    let ripe = r.fixture(3445);
    assert_eq!(ripe.actor_id, wild.actor_id);
    r.use_actor(&ripe);
    let harvest = r.tick(10_000);
    assert_eq!((r.held(38_753), r.held(14_263), farm_xp(&r)), (5, 0, 30));
    r.clear(spawns(&harvest).find(|s| s.model_id == 3453).unwrap());
    let vault = r.sow(78_035, SOWING + 301_000, BED);
    r.water(&vault);
    r.client.game.set_event_clock(Some(SOWING + 21_610_000));
    r.loaded = r.visit(REGINALD);
    assert_eq!(farm_xp(&r), 0);
    let ripe = r.fixture(3623);
    assert_eq!(ripe.actor_id, briar.actor_id);
    r.use_actor(&ripe);
    r.tick(10_000);
    assert_eq!((r.held(38_753), r.held(14_263), farm_xp(&r)), (5, 5, 85));
    r.client.game.set_event_clock(Some(SOWING + 86_701_000));
    r.loaded = r.visit(CHUG);
    let ripe = r.fixture(3765);
    assert_eq!(ripe.actor_id, vault.actor_id);
    let before = r.client.game.inventory_state().clone();
    assert_eq!(played(&r.loaded.replies, ripe.actor_id, 2001), 0);
    assert_eq!(played(&r.use_actor(&ripe).replies, ripe.actor_id, 2001), 0);
    let harvest = r.tick(10_000);
    assert_eq!(played(&harvest.replies, ripe.actor_id, 2001), 1);
    let exit = harvest.replies.iter().find(|p| p.starts_with(&[35, 0, 3, 0, 1, 0])
        && p[6..14] == ripe.actor_id.to_le_bytes()).unwrap();
    assert_eq!((exit[14], word(exit, 15)), (0, 3334));
    assert!(word(exit, 27) > 0);
    assert_eq!(farm_xp(&r), 30 + 122);
    let mut prizes = r.client.game.inventory_state().items.iter().filter(|i| {
        !before.items.iter().any(|prior| prior == *i)
    });
    let prize = prizes.next().expect("Vaultberry wardrobe item").definition_id;
    assert!(prizes.next().is_none());
    let toast = harvest.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(&toast[40..48], &ripe.actor_id.to_le_bytes());
    assert_eq!(&toast[85..89], &1i32.to_le_bytes());
    assert_eq!(&toast[89..93], &prize.to_le_bytes());
    assert!(harvest.replies.iter().any(|p| p.starts_with(&[38, 0, 2, 0]) || p.starts_with(&[38, 0, 3, 0])));
    assert_eq!(r.held(prize), gateway_vendor::count_definition(&before, prize) + 1);
    r.use_actor(&ripe);
    assert_eq!(played(&r.tick(10_000).replies, ripe.actor_id, 2001), 0);
    assert_eq!(farm_xp(&r), 152);
    assert_eq!(r.held(prize), gateway_vendor::count_definition(&before, prize) + 1);
    r.loaded = r.visit(REGINALD);
    assert_eq!((farm_xp(&r), r.held(14_263)), (85, 5));
}

#[test]
fn planning_and_sowing_both_precede_the_soil_report() {
    let mut r = FarmRun::begin(3_960_003, &[]);
    r.sow(BERRY, SOWING, BED);
    assert_eq!(r.progress(), [1, 1, 0]);
    r.finish();
}

#[test]
fn empty_can_fill_and_water_arent_interchangeable() {
    let mut r = FarmRun::begin(3_960_004, &[]);
    let crop = r.sow(BERRY, SOWING, BED);
    let shed = r.fixture(3415);
    let selected = r.track();
    r.check_pin(&selected, 1, &shed);
    r.use_actor(&shed);
    r.send(vec![188, 0, 6, 0]);
    let equipped = r.send(vec![188, 0, 7, 0, 1, 0, 0, 0]);
    r.check_pin(&equipped, 2, &r.fixture(3519));
    r.use_actor(&crop);
    r.tick(10_000);
    assert_eq!(r.progress(), [1, 0, 0, 0]);
    r.use_actor(&r.fixture(3519));
    let filled = r.tick(10_000);
    assert!(filled.replies.iter().any(|p| p == &[47, 0, 14, 0]));
    assert_eq!(r.progress(), [1, 1, 0, 0]);
    r.use_actor(&crop);
    let watered = r.tick(10_000);
    let chug = spawns(&r.loaded).find(|s| s.actor_id == CHUG).unwrap();
    r.check_pin(&watered, 4, &chug);
    assert_eq!(r.progress(), [1, 1, 1, 0]);
    r.finish();
}

#[test]
fn first_harvest_also_requires_clearing_spent_soil() {
    let mut r = FarmRun::begin(3_960_006, &[]);
    let bed = r.harvest(BERRY, SOWING, 300, BED);
    assert_eq!(r.progress(), [1, 0, 0]);
    let before = r.client.game.inventory_state().equipment.clone();
    let stock = r.held(SOIL);
    let model = b"tool_ar_ag_weapon_shovel.adr";
    // Walk away during draw, then during the dig, then complete a cached dig.
    for attempt in 0..3 {
        let start = r.use_actor(&bed);
        let shovel = response(&start, 35, 6);
        assert!(shovel.windows(model.len()).any(|w| w == model));
        assert!(start.nearby.iter().any(|p| p.as_slice() == shovel));
        let visuals = r.client.game.farm_visuals(&r.client.at);
        assert_eq!(visuals.hand, Some(4), "late viewers see the borrowed shovel");
        assert!(visuals.icon.is_none(), "not a shed selection");
        if attempt < 2 {
            assert!(!start.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
            if attempt == 1 {
                let dig = r.tick(3_000);
                let action = response(&dig, 36, 3);
                assert_eq!(&action[12..20], &bed.actor_id.to_le_bytes());
                assert_cast(&dig, 3);
                assert_eq!(r.progress(), [1, 0, 0]);
            }
        } else {
            assert_cast(&start, 3);
        }
        if attempt < 2 {
            r.client.at.position[0] += 20.;
        }
        let end = if attempt == 2 {
            // The last shovel stroke is still playing at the old 5s cutoff.
            let during = r.tick(5_000);
            assert!(!during.replies.iter().chain(&during.nearby).any(|p| {
                p.starts_with(&[35, 0, 6, 0]) || p.starts_with(&[127, 0, 41, 0])
            }));
            assert_eq!(r.progress(), [1, 0, 0]);
            r.tick(1_000)
        } else {
            r.tick(3_000)
        };
        let hand = if attempt == 0 {
            let outfit = response(&end, 35, 7);
            let profile = r.client.game.active_profile().unwrap();
            assert_eq!(&outfit[12..outfit.len() - 4], r.client.game.profile_attachments(profile).unwrap());
            outfit
        } else {
            response(&end, 35, 6)
        };
        assert!(!hand.windows(model.len()).any(|w| w == model));
        assert!(end.nearby.iter().any(|p| p.as_slice() == hand));
        assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, None);
        if attempt == 0 {
            assert!(!end.replies.iter().any(|p| p.starts_with(&[36, 0, 18, 0])));
        } else {
            assert_release(&end, 3);
        }
        if attempt < 2 {
            assert_eq!(r.progress(), [1, 0, 0]);
        } else {
            response(&end, 127, 41);
        }
        if attempt == 0 {
            r.equip(1);
            let later = r.tick(10_000);
            assert_eq!(r.held(WATER), 0);
            assert_eq!(r.client.game.farm_visuals(&r.client.at).hand, Some(0));
            assert!(!later.replies.iter().any(|p| matches!(p.get(..4), Some([35, 0, 6 | 7, 0]))));
            r.equip(0);
        }
        assert_eq!(r.client.game.inventory_state().equipment, before);
        assert_eq!(r.held(SOIL), stock);
    }
    assert_eq!(r.progress(), [1, 1, 0]);
    r.finish();
}

fn grow_order(id: u32, crops: &[(i32, u64)], batches: u32) {
    let mut bag = vec![(SOIL, crops.len() as u32 * batches)];
    bag.extend(crops.iter().map(|&(seed, _)| (seed, batches)));
    let mut r = FarmRun::begin(id, &bag);
    let mut now = SOWING;
    for (i, &(seed, seconds)) in crops.iter().enumerate() {
        for n in 1..=batches {
            let spent = r.harvest(seed, now, seconds, BED);
            let expected = if batches == 1 { 1 } else { 5 * n };
            assert_eq!(r.progress()[i], expected, "quest {id} crop {seed}");
            r.clear(spent);
            now += 1000 * (seconds + 5);
        }
    }
    r.finish();
}

#[test]
fn big_harvest_counts_twenty_five_of_each_not_fifty_of_either() {
    grow_order(3_960_008, &[(BERRY, 300), (38_716, 900)], 5);
}

#[test]
fn five_starmint_harvests_complete_chugs_rank_ten_lesson() {
    grow_order(3_960_015, &[(38_723, 57_600)], 5);
}

#[test]
fn reginald_needs_berries_wildroot_and_moonbeans() {
    grow_order(3_960_102, &[(BERRY, 300), (38_717, 3_600), (38_728, 14_400)], 1);
}

#[test]
fn final_briarwood_order_grows_the_exclusive_briarapple_between_sunleaf_and_melon() {
    grow_order(3_960_110, &[(38_732, 72_000), (14_261, 21_600), (38_730, 2_700)], 1);
}

#[test]
fn tilling_replaces_three_spent_squares_instead_of_clearing_them() {
    let mut r = FarmRun::begin(3_960_016, &[(SOIL, 6), (BERRY, 3)]);
    till_three(&mut r, SOWING);
}

fn till_three(r: &mut FarmRun, now: u64) {
    for n in 1..=3 {
        let mut at = BED;
        at[0] += 2. * (n as f32 - 2.);
        let bed = r.harvest(BERRY, now + n * 310_000, 300, at);
        r.equip(11);
        let before = r.held(SOIL);
        r.use_actor(&bed);
        let tilled = r.tick(10_000);
        assert_eq!(r.held(SOIL), before - 1);
        assert_eq!(r.progress(), [n as u32, 0]);
        let soil = spawns(&tilled).find(|s| s.model_id == 3416).unwrap();
        assert_eq!(soil.actor_id, bed.actor_id);
        r.equip(0);
    }
    r.finish();
}

#[test]
fn chug_opens_the_selected_treatment_without_turning_in_the_other() {
    let mut r = FarmRun::begin(3_960_017, &[]);
    r.accept(3_960_018);
    let crop = r.sow(BERRY, SOWING, BED);
    r.client.game.set_event_clock(Some(SOWING + 120_000));
    for tool in [3, 2] {
        r.equip(tool);
        r.use_actor(&crop);
        r.tick(10_000);
    }
    r.equip(0);
    // Both titles are ready. Select the later one, not the first in the journal.
    assert_eq!(r.progress(), [1, 0]);
    assert_eq!(counts(&r.client.game, 3_960_017), [1, 0]);
    r.finish();
    r.id = 3_960_017;
    assert_eq!(r.progress(), [1, 0]);
    r.finish();
}
#[test]
fn fertilizing_consumes_chugs_sample_once() {
    let mut r = FarmRun::begin(3_960_017, &[]);
    let crop = r.sow(BERRY, SOWING, BED);
    assert_eq!(r.held(15_968), 1);
    r.equip(2);
    r.use_actor(&crop);
    r.tick(10_000);
    assert_eq!((r.held(15_968), r.progress()), (0, vec![1, 0]));
    r.finish();
}

#[test]
fn accelerated_growth_and_wilting_refresh_at_their_own_deadlines() {
    let mut r = FarmRun::begin(3_960_017, &[]);
    let dry = r.sow(BERRY, SOWING, BED);
    let fast = r.sow(BERRY, SOWING, [1395., BED[1], 751.]);
    r.water(&fast);
    r.equip(2);
    r.use_actor(&fast);
    r.tick(10_000);
    for (seconds, expected) in [
        (37, None), (38, Some((fast.actor_id, 3562))),
        (75, Some((fast.actor_id, 3451))), (113, Some((fast.actor_id, 3446))),
        (119, None), (120, Some((dry.actor_id, 3563))), (121, None),
        (150, Some((fast.actor_id, 3445))),
    ] {
        r.client.game.set_event_clock(Some(SOWING + seconds * 1000));
        let tick = r.tick(1000);
        let visible = spawns(&tick).filter(|s| s.actor_id == dry.actor_id || s.actor_id == fast.actor_id)
            .map(|s| (s.actor_id, s.model_id)).collect::<Vec<_>>();
        assert_eq!(visible, expected.as_slice(), "at {seconds}s");
    }
}
#[test]
fn miracle_grow_requires_two_minutes_without_water() {
    let mut r = FarmRun::begin(3_960_018, &[]);
    let crop = r.sow(BERRY, SOWING, BED);
    r.equip(3);
    for (ms, credit) in [(119_000, 0), (120_000, 1)] {
        r.client.game.set_event_clock(Some(SOWING + ms));
        r.use_actor(&crop);
        r.tick(10_000);
        assert_eq!(r.held(15_967), 1 - credit);
        assert_eq!(r.progress(), [credit, 0]);
    }
    r.finish();
}

// Resume an infested lot. The actual attack rolls are random; the saved
// infestation is the input, not a request to credit a journal objective.
fn pest_quest(id: u32, trouble: &str, target: i32) {
    let mut r = FarmRun::from_save(id, &[], |housing| {
        let lot = housing.lots.iter_mut().find(|l| l.property_id == 34).unwrap();
        let mut saved = serde_json::to_value(&lot.farm).unwrap();
        for obj in saved["objects"].as_object_mut().unwrap().values_mut()
            .filter(|o| o["kind"] == "Weed").take(8) {
            obj["kind"] = serde_json::json!({"Growing": {
                "seed": BERRY, "planted": 100, "watered": 101, "damage": 0,
                "next_check": 201, "fertilized": false, "trouble": trouble
            }});
        }
        lot.farm = serde_json::from_value(saved).unwrap();
    });
    let targets: Vec<_> = spawns(&r.loaded).filter(|s| s.model_id == target).collect();
    assert_eq!(targets.len(), 8);
    if trouble == "Bugs" { r.equip(7); }
    for (n, actor) in targets.iter().enumerate() {
        r.use_actor(actor);
        r.tick(10_000);
        assert_eq!(r.progress(), [n as u32 + 1, 0]);
    }
    if trouble == "Bugs" { assert_eq!(r.held(15_963), 0); }
    r.finish();
}

#[test]
fn scare_eight_visible_birds_from_the_crop() {
    pest_quest(3_960_011, "Bird", 3693);
}

#[test]
fn eight_pesticide_charges_clear_eight_infestations() {
    pest_quest(3_960_013, "Bugs", 3417);
}
