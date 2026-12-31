//! Wilds Farm through the world router, using the shipped bag and housing tables.
//! Work uses session milliseconds; the crop uses the independently pinned UTC clock.
#[path = "common/content_copy.rs"]
mod content_copy;
#[allow(dead_code)]
#[path = "common/gateway_packets.rs"]
mod gateway_packets;
#[path = "common/gateway_vendor.rs"]
mod gateway_vendor;
#[path = "support/json.rs"]
mod json;
#[path = "support/scratch.rs"]
mod scratch;

use gateway_packets::{enter_house, interact};
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, GameplayState, Outcome},
    housing_native::{
        FixtureAsset, FixtureItemList, FixtureRemove, FixtureUpdate, InstanceData, InstanceList,
        PlacementDenied,
    },
    startup_world::{NpcSpawn, parse_add_npc},
};
use scratch::Scratch;
use serde::Deserialize;
use std::path::Path;

const SOIL: i32 = 77_745;
const SEED: i32 = 38_715;
const PRODUCE: i32 = 38_753;
const WATER: i32 = 15_962;
const START: u64 = 1_700_000_000_000;
// In the clear entry lane, inside the farm grid rather than just the housing box.
const BED: [f32; 4] = [1398.0, 0.07196, 751.0, 1.0];

fn content() -> Scratch {
    let dir = Scratch::new("farming-cycle");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    for file in [
        "release/inventory.json",
        "release/item-table.json",
        "release/item-table-supplement.json",
        "content/houses.json",
        "content/housing_fixtures.json",
    ] {
        let source = data.join(file);
        content_copy::hard_link_or_copy(&source, &dir.path().join(source.file_name().unwrap()));
    }
    dir
}

fn packet(out: &Outcome, family: u8, sub: u8) -> &[u8] {
    out.replies
        .iter()
        .find(|p| p.starts_with(&[family, 0, sub, 0]))
        .unwrap_or_else(|| panic!("missing {family}/{sub}"))
}

fn actor(out: &Outcome, model: i32) -> NpcSpawn {
    out.replies
        .iter()
        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap())
        .find(|npc| npc.model_id == model)
        .unwrap_or_else(|| panic!("missing farm actor model {model}"))
}

fn farm_fixtures(loaded: &Outcome) -> impl Iterator<Item = osfr_tools::housing_native::FixtureInstance> + '_ {
    loaded.replies.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
        .map(|p| FixtureUpdate::decode(&p[2..]).unwrap().instance)
}

fn check_planning_targets(stock: &Outcome, loaded: &Outcome) {
    let list = FixtureItemList::decode(&packet(stock, 127, 43)[2..]).unwrap();
    let data = InstanceData::decode(&packet(loaded, 127, 28)[2..]).unwrap();
    let mut ids = std::collections::HashSet::new();
    for fixture in farm_fixtures(loaded) {
        assert!(ids.insert(fixture.guid));
        assert!(!data.fixtures.iter().any(|(_, f)| f.guid == fixture.guid),
            "duplicate registration makes moves send the pre-drag position");
        let mut matches = list.definitions.iter().filter(|d| d.id == fixture.fixture_definition_id);
        matches.next().expect("planning cursor needs a definition for every hit");
        assert!(matches.next().is_none(), "duplicate planning definition");
        assert!(!list.items.iter().any(|item| item.fixture_guid == fixture.guid));
    }
    assert!(ids.len() >= 5, "missing permanent farm fixtures");
}

/// 127/2 (00abc9a0): selected item instance, position, Euler rotation and scale.
fn place(slot: u32, position: [f32; 4]) -> Vec<u8> {
    let mut bytes = vec![127, 0, 2, 0];
    bytes.extend(slot.to_le_bytes());
    for v in position.into_iter().chain([0.0; 4]).chain([1.0]) {
        bytes.extend(v.to_le_bytes());
    }
    bytes
}

struct Player {
    game: Gameplay,
    at: CharacterState,
    ms: u64,
    house: u64,
}

impl Player {
    fn enter(dir: &Path, save: Option<GameplayState>, clock: u64) -> (Self, Outcome) {
        let fresh = save.is_none();
        let mut game = Gameplay::load(dir, save).unwrap();
        game.set_event_clock(Some(clock));
        // The small overlay doesn't run the opening campaign. Supply its actual pose.
        let encounters =
            json::read(&osfr_tools::content::bundled_content().join("encounters.json"));
        let world = &encounters["world"];
        let mut at = Gameplay::initial_character(
            dir,
            CharacterState {
                guid: 82,
                zone_id: Deserialize::deserialize(&world["zone_id"]).unwrap(),
                position: Deserialize::deserialize(&world["position"]).unwrap(),
                rotation: Deserialize::deserialize(&world["rotation"]).unwrap(),
            },
        )
        .unwrap();
        game.initialize_world(&at, 0).unwrap();
        let grant = game.handle_in_world(&[127, 0, 23, 0], &at, 1_000).unwrap();
        assert_eq!(grant.changed, fresh, "relisting must not grant another kit");
        let list = InstanceList::decode(&packet(&grant, 127, 39)[2..]).unwrap();
        let mut farms = list.records.iter().filter(|lot| lot.name_id == 5409);
        let farm = farms.next().expect("free Wilds Farm");
        assert!(farms.next().is_none());
        assert_eq!((farm.owner_guid, farm.factory_plot_id), (at.guid, 58));
        let house = farm.instance_guid;
        let entered = game
            .handle_in_world(&enter_house(house), &at, 2_000)
            .unwrap();
        let scene = entered.scene_zoning.expect("farm scene");
        assert_eq!(scene.id, 34);
        at.zone_id = scene.id as u32;
        at.position = scene.position[..3].try_into().unwrap();
        at.rotation = scene.rotation[..3].try_into().unwrap();
        let loaded = game.initialize_world(&at, 3_000).unwrap();
        let data = InstanceData::decode(&packet(&loaded, 127, 28)[2..]).unwrap();
        assert_eq!((data.owner_guid, data.house_guid), (at.guid, house));
        check_planning_targets(&loaded, &loaded);
        let props = data.factory.expect("farm properties in the lot snapshot");
        let hud = packet(&loaded, 188, 1);
        assert_eq!(&hud[4..hud.len() - 8], props.as_slice());
        assert_eq!(&props[27..35], &house.to_le_bytes());
        assert_eq!(
            &props[39..43],
            &3u32.to_le_bytes(),
            "Wilds plot, not housing id"
        );
        let player = Self {
            game,
            at,
            ms: 3_000,
            house,
        };
        assert_eq!(&props[19..23], &player.xp().to_le_bytes());
        (player, loaded)
    }

    fn send(&mut self, inner: &[u8]) -> Outcome {
        self.ms += 100;
        self.game.handle_in_world(inner, &self.at, self.ms).unwrap()
    }

    fn finish(&mut self) -> Outcome {
        self.ms += 10_000;
        self.game.tick(&self.at, self.ms).unwrap()
    }

    fn walk_to(&mut self, [x, y, z, _]: [f32; 4]) {
        // Approach from the east and face the object, stopping three metres short.
        let [sx, _, sz] = self.at.position;
        let (dx, dz) = (x + 3.0 - sx, z - sz);
        let steps = (dx.hypot(dz) / 3.0).ceil() as u64;
        self.at.rotation = [-1.0, 0.0, 0.0];
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            self.at.position = [sx + dx * t, y, sz + dz * t];
            self.ms += 1_000;
            self.game.on_location(&self.at, self.ms).unwrap();
        }
    }

    fn click(&mut self, npc: &NpcSpawn) -> Outcome {
        self.walk_to(npc.position);
        self.send(&interact(npc.actor_id))
    }

    fn held(&self, item: i32) -> u32 {
        self.game
            .inventory_state()
            .items
            .iter()
            .filter(|row| row.definition_id == item)
            .map(|row| row.spendable() - row.consumed_count)
            .sum()
    }

    fn xp(&self) -> u32 {
        self.game
            .own_house_lot(self.house)
            .unwrap()
            .farm
            .unwrap()
            .xp
    }

    fn planning(&mut self) -> u32 {
        assert_eq!((self.held(SOIL), self.held(SEED)), (1, 1));
        let edit = self.send(&[127, 0, 6, 0, 1]);
        let list = FixtureItemList::decode(&packet(&edit, 127, 43)[2..]).unwrap();
        let soil = list
            .items
            .iter()
            .find(|i| i.item_definition_id == SOIL)
            .unwrap();
        let slot = u32::try_from(soil.fixture_guid).unwrap();
        assert!(
            self.game
                .inventory_state()
                .items
                .iter()
                .any(|i| { i.definition_id == SOIL && i.id as u32 == slot })
        );
        slot
    }

    fn rejected(&mut self, request: &[u8]) -> Outcome {
        let before = self.game.state();
        let out = self.send(request);
        assert!(!packet(&out, 15, 3)[8..].is_empty());
        assert!(!out.changed);
        assert_eq!(
            self.game.state(),
            before,
            "denial spent stock or edited the farm"
        );
        out
    }

    fn denied(&mut self, request: &[u8]) -> Outcome {
        let out = self.rejected(request);
        assert!(!out.replies.iter().any(|p| p.starts_with(&[127, 0, 53, 0])));
        out
    }
}

fn gateway(dir: &Path) -> (osfr_tools::gateway::Gateway, u64) {
    gateway_with_save(dir, Gameplay::load(dir, None).unwrap().state())
}

fn gateway_with_save(dir: &Path, save: GameplayState) -> (osfr_tools::gateway::Gateway, u64) {
    use gateway_packets::{login, wrap};
    use osfr_tools::gateway::Gateway;
    let reference = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../lab/references/rust-gateway-reference");
    let character = Gateway::reference_state(&reference).unwrap();
    let guid = character.guid;
    let mut gw = Gateway::load_gameplay(&reference, character, dir, Some(save)).unwrap();
    gw.gameplay_mut().unwrap().set_event_clock(Some(START));
    gw.handle_at(&login(guid), 1000).unwrap();
    gw.handle_at(&wrap(&[13, 0]), 1100).unwrap();
    gw.handle_at(&wrap(&[10, 0]), 1200).unwrap();
    (gw, guid)
}

#[test]
fn farm_power_hour_counts_idle_world_ticks_without_forcing_saves_or_charging_offline_time() {
    use gateway_packets::{login, wrap};
    let dir = content();
    let (mut gw, guid) = gateway(dir.path());
    gw.handle_at(&wrap(&[127, 0, 23, 0]), 1300).unwrap();
    gw.gameplay_mut().unwrap().set_event_clock(Some(START + 1_800_000));
    let elapsed = gw.tick_at(1_801_200).unwrap();
    assert!(!elapsed.gameplay_changed && !elapsed.state_changed);
    gw.reset_session();
    gw.gameplay_mut().unwrap().set_event_clock(Some(START + 3_600_000));
    gw.handle_at(&login(guid), 3_601_000).unwrap();
    gw.handle_at(&wrap(&[13, 0]), 3_601_100).unwrap();
    gw.handle_at(&wrap(&[10, 0]), 3_601_200).unwrap();
    let farm = gw.gameplay().unwrap().own_house_lots().into_iter().find(|l| l.property_id == 34).unwrap();
    gw.handle_at(&wrap(&enter_house(farm.lot_guid)), 3_602_200).unwrap();
    gw.handle_at(&wrap(&[13, 0]), 3_603_200).unwrap();
    let load = gw.handle_at(&wrap(&[10, 0]), 3_604_200).unwrap();
    let row = load.replies.iter().map(|p| gateway_packets::body(p))
        .find(|p| p.starts_with(&[38, 0, 16, 0, 2, 0, 0, 0])).unwrap();
    assert_eq!(&row[36..40], &1797i32.to_le_bytes(), "half hour online plus three seconds entering");
}

#[test]
fn farm_to_farm_gateway_transfers_draw_chug_once_per_loaded_lot() {
    use gateway_packets::{body, wrap};
    let dir = content();
    let (host, _) = Player::enter(dir.path(), None, START);
    let (mut gw, guid) = gateway(dir.path());
    let houses = gw.handle_at(&wrap(&[127, 0, 23, 0]), 1300).unwrap();
    let list = houses.replies.iter().map(|p| body(p))
        .find(|p| p.starts_with(&[127, 0, 39, 0])).unwrap();
    let home = InstanceList::decode(&list[2..]).unwrap().records.into_iter()
        .find(|r| r.factory_plot_id == 58).unwrap().instance_guid;
    assert_ne!(home, host.house);
    let chugs = |packets: &[Vec<u8>]| packets.iter().map(|p| body(p))
        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).filter(|a| a.name_string_id == 434254).count();
    let welcome = osfr_tools::chat::string_say(9_500_004_355, 436232);
    let greetings = |packets: &[Vec<u8>]| packets.iter().filter(|p| body(p) == welcome).count();
    let mut now = 2000;
    for (index, lot) in [home, host.house, home, home].into_iter().enumerate() {
        let previous = gw.state().position;
        if lot == host.house {
            let snapshot = host.game.own_house_lot(lot).unwrap();
            assert!(gw.gameplay_mut().unwrap().admit_foreign_lot(snapshot, guid));
        }
        let change = gw.handle_at(&wrap(&enter_house(lot)), now).unwrap();
        assert!(change.began_zoning);
        assert_eq!(chugs(&change.replies), 0);
        gw.handle_at(&wrap(&[13, 0]), now + 100).unwrap();
        let load = gw.handle_at(&wrap(&[10, 0]), now + 200).unwrap();
        assert_eq!(gw.visiting_house(), Some(lot));
        let landed = gw.state().position;
        if index != 0 {
            let displacement = (previous[0] - landed[0]).hypot(previous[2] - landed[2]);
            assert!(displacement > 0.0 && displacement < 0.05, "refresh the map, not a walking step");
        }
        assert_eq!(chugs(&load.replies), 1, "lot {lot}");
        let duplicate = gw.handle_at(&wrap(&[10, 0]), now + 300).unwrap();
        assert_eq!(chugs(&duplicate.replies), 0);
        let wilbur = load.replies.iter().filter_map(|p| parse_add_npc(body(p)).ok())
            .find(|a| a.name_string_id == 42017).unwrap();
        assert_eq!((wilbur.model_id, wilbur.interact_range), (3286, 0));
        assert_eq!(greetings(&load.replies) + greetings(&duplicate.replies), 0);
        let pose = gateway_packets::move_to(guid, gw.state().position);
        let camera = gw.handle_at(&wrap(&pose), now + 400).unwrap();
        assert_eq!(chugs(&camera.replies), 0, "automatic spawn pose must not duplicate the guide");
        let early = gw.tick_at(now + 4_199).unwrap();
        assert_eq!(chugs(&early.replies) + greetings(&early.replies), 0);
        let due = gw.tick_at(now + 4_200).unwrap();
        assert_eq!(chugs(&due.replies), 0);
        assert_eq!(greetings(&due.replies), usize::from(lot == home));
        assert!(!due.gameplay_changed && due.nearby.is_empty() && due.house_broadcast.is_none());
        assert_eq!(greetings(&gw.tick_at(now + 4_700).unwrap().replies), 0);
        now += 5_000;
    }
}

#[test]
fn guests_see_maturity_after_owner_disconnect_without_writing_or_rerolling_the_farm() {
    use gateway_packets::{body, wrap};
    let dir = content();
    let (mut owner, loaded) = Player::enter(dir.path(), None, START);
    let (mut guest, guid) = gateway(dir.path());
    let lot = owner.game.own_house_lot(owner.house).unwrap();
    let game = guest.gameplay_mut().unwrap();
    game.set_event_clock(Some(START));
    assert!(game.admit_foreign_lot(lot, guid));
    guest.handle_at(&wrap(&enter_house(owner.house)), 1400).unwrap();
    // Same admission, but this client will not signal ready until the plant
    // has passed its first stage and the owner has disconnected.
    let mut slow = guest.clone();
    guest.handle_at(&wrap(&[13, 0]), 1500).unwrap();
    guest.handle_at(&wrap(&[10, 0]), 1600).unwrap();
    assert_eq!(guest.visiting_house(), Some(owner.house));
    let inventory = guest.gameplay().unwrap().inventory_state().clone();

    // The guest arrived on empty land; the edit must arm its first local deadline.
    let slot = owner.planning();
    owner.walk_to(BED);
    let placed = owner.send(&place(slot, BED));
    owner.send(&[127, 0, 6, 0, 0]);
    let browser = owner.click(&actor(&placed, 3416));
    let mut select = vec![188, 0, 2, 0];
    select.extend(SEED.to_le_bytes());
    select.extend(&packet(&browser, 188, 24)[4..12]);
    owner.send(&select);
    let planted = owner.finish();
    let crop = actor(&planted, 3417);
    owner.click(&actor(&loaded, 3415));
    owner.send(&[188, 0, 6, 0]);
    owner.send(&[188, 0, 7, 0, 1, 0, 0, 0]);
    owner.click(&actor(&loaded, 3519));
    owner.finish();
    owner.click(&crop);
    let watered = owner.finish();
    let burst = |p: &[u8]| p.starts_with(&[35, 0, 41, 0])
        && p[4..12] == crop.actor_id.to_le_bytes() && p[16..20] == 15743i32.to_le_bytes();
    for edit in [placed, planted, watered] {
        let broadcast = edit.house_broadcast.as_ref().unwrap();
        assert!(slow.gameplay_mut().unwrap().visit_update(broadcast, guid).unwrap().is_empty());
        let changes = guest.gameplay_mut().unwrap().visit_update(broadcast, guid).unwrap();
        assert_eq!(changes.iter().filter(|p| burst(p)).count(),
                   usize::from(edit.replies.iter().any(|p| burst(p))));
        assert!(changes.iter().any(|p| p.starts_with(&[188, 0, 16, 0])));
    }
    let save = owner.game.state();
    drop(owner);
    slow.gameplay_mut().unwrap().set_event_clock(Some(START + 75_000));
    slow.handle_at(&wrap(&[13, 0]), 76_000).unwrap();
    let ready = slow.handle_at(&wrap(&[10, 0]), 77_000).unwrap();
    let loaded = Outcome {
        replies: ready.replies.iter().map(|p| body(p).to_vec()).collect(),
        ..Outcome::default()
    };
    let zone = osfr_tools::housing_native::ZoneData::decode(&packet(&loaded, 127, 45)[2..]).unwrap();
    let data = InstanceData::decode(&packet(&loaded, 127, 28)[2..]).unwrap();
    let info = osfr_tools::housing_native::HouseInfo::decode(&packet(&loaded, 127, 44)[2..]).unwrap();
    assert_eq!((zone.instance.fixture_count, data.cur_fixture_count, info.cur_fixture_count), (1, 1, 1));
    let hud = packet(&loaded, 188, 1);
    assert_eq!(data.factory.as_deref().unwrap(), &hud[4..hud.len() - 8]);
    let crops: Vec<_> = loaded.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).filter(|s| s.actor_id == crop.actor_id)
        .map(|s| s.model_id).collect();
    assert_eq!(crops, [3562], "no stale mound or replay of the initial watering");
    assert_eq!(actor(&loaded, 3416).name_string_id, 148492, "late visitor sees Bumbleberry on X");
    assert!(!loaded.replies.iter().any(|p| burst(p) || p.starts_with(&[188, 0, 16, 0])));
    let follow = slow.tick_at(77_100).unwrap();
    assert!(!follow.replies.iter().any(|p| burst(body(p))));
    assert_eq!(slow.gameplay().unwrap().inventory_state(), &inventory);
    for (seconds, model) in [
        (3, None), (4, None), (5, None), (9, None), (10, Some(3417)),
        (74, None), (75, Some(3562)), (76, None),
        (150, Some(3451)), (225, Some(3446)), (299, None), (300, Some(3445)), (600, None),
    ] {
        let elapsed = seconds * 1000;
        guest.gameplay_mut().unwrap().set_event_clock(Some(START + elapsed));
        let tick = guest.tick_at(2000 + elapsed).unwrap();
        assert!(!tick.gameplay_changed && tick.house_broadcast.is_none());
        let actors: Vec<_> = tick.replies.iter().map(|p| body(p))
            .filter(|p| p.starts_with(&[35, 0, 2, 0]))
            .map(|p| parse_add_npc(p).unwrap()).collect();
        assert_eq!(actors.len(), usize::from(model.is_some()), "at {seconds}s");
        assert_eq!(tick.replies.iter().filter(|p| burst(body(p))).count(),
                   usize::from(matches!(seconds, 4 | 75 | 150 | 225 | 300)), "burst at {seconds}s");
        if let Some(model) = model {
            assert_eq!((actors[0].actor_id, actors[0].model_id), (crop.actor_id, model));
            let update = tick.replies.iter().map(|p| body(p)).find(|p| p.starts_with(&[188, 0, 16, 0])).unwrap();
            assert_eq!(update[20..24], (seconds as u32).to_le_bytes());
        }
    }
    assert_eq!(guest.gameplay().unwrap().inventory_state(), &inventory);
    let (mut owner, restored) = Player::enter(dir.path(), Some(save), START + 600_000);
    assert!(!restored.replies.iter().any(|p| burst(p)));
    let ripe = actor(&restored, 3445);
    assert_eq!(ripe.actor_id, crop.actor_id);
    owner.click(&ripe);
    owner.finish();
    assert_eq!(owner.held(PRODUCE), 5);
}

fn farm_prize(out: &Outcome) -> Option<NpcSpawn> {
    out.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap())
        .find(|n| matches!(n.model_id, 841 | 151))
}

fn uncovered(dir: &Path) -> (Player, NpcSpawn) {
    let (mut owner, loaded) = Player::enter(dir, None, START);
    let weed = actor(&loaded, 3424);
    let before = owner.game.inventory_state().clone();
    owner.click(&weed);
    let cleared = owner.finish();
    let find = farm_prize(&cleared).expect("an actual pile or chest at the cleared weed");
    assert_eq!(find.position, weed.position);
    assert_eq!(find.is_interactable, 1);
    assert_eq!(owner.xp(), 1);
    assert_eq!(owner.game.inventory_state(), &before);
    let shared = cleared.house_broadcast.as_ref().unwrap();
    assert!(shared.packets.iter().all(|p| !p.starts_with(&[35, 0, 2, 0])
        || p[4..12] != find.actor_id.to_le_bytes()));
    let early = owner.send(&interact(find.actor_id));
    assert!(!early.changed);
    owner.ms += 400;
    let landed = owner.game.tick(&owner.at, owner.ms).unwrap();
    if find.model_id == 841 {
        let burst = packet(&cleared, 35, 41);
        assert_eq!(&burst[16..20], &15093i32.to_le_bytes());
        assert_eq!(&packet(&landed, 35, 42)[4..16], &burst[4..16]);
    }
    assert_eq!(owner.game.inventory_state(), &before, "outside walk-over range");
    (owner, find)
}

// Replay both kinds deterministically, independently of the live random roll.
fn with_prize(owner: &Player, find: &NpcSpawn, prize: serde_json::Value) -> GameplayState {
    let mut saved = serde_json::to_value(owner.game.state()).unwrap();
    let lots = saved["housing"]["lots"].as_array_mut().unwrap();
    let lot = lots.iter_mut().find(|l| l["property_id"] == 34).unwrap();
    lot["farm"]["drops"][find.actor_id.to_string()]["prize"] = prize;
    serde_json::from_value(saved).unwrap()
}

#[test]
fn a_farm_find_is_private_and_a_full_wallet_leaves_the_same_coins_for_later() {
    let dir = content();
    let (owner, find) = uncovered(dir.path());
    let mut guest = Gameplay::load(dir.path(), None).unwrap();
    let mut at = owner.game.house_return().unwrap();
    at.guid += 1;
    guest.initialize_world(&at, 0).unwrap();
    let stock = guest.inventory_state().clone();
    assert!(guest.admit_foreign_lot(owner.game.own_house_lot(owner.house).unwrap(), at.guid));
    let enter = guest.handle_in_world(&enter_house(owner.house), &at, 1000).unwrap();
    at.zone_id = enter.scene_zoning.unwrap().id as u32;
    at.position = find.position[..3].try_into().unwrap();
    let loaded = guest.initialize_world(&at, 2000).unwrap();
    assert!(farm_prize(&loaded).is_none());
    guest.on_location(&at, 2100).unwrap();
    guest.handle_in_world(&interact(find.actor_id), &at, 2200).unwrap();
    assert_eq!(guest.inventory_state(), &stock);

    let saved = serde_json::from_slice(&serde_json::to_vec(&owner.game.state()).unwrap()).unwrap();
    let (again, loaded) = Player::enter(dir.path(), Some(saved), START + 10_000);
    let restored = farm_prize(&loaded).unwrap();
    assert_eq!((restored.actor_id, restored.model_id), (find.actor_id, find.model_id));
    let mut save = with_prize(&again, &find, serde_json::json!({"Coins": 7}));
    save.inventory.coins = i32::MAX as u32 - 13;
    let (mut full, load) = Player::enter(dir.path(), Some(save), START + 20_000);
    let pile = actor(&load, 841);
    assert_eq!((pile.name_string_id, pile.actor_id), (435933, find.actor_id));
    assert!(!full.click(&pile).changed);
    assert_eq!(full.game.inventory_state().coins, i32::MAX as u32 - 13);
    let mut save = full.game.state();
    let travel = full.send(&enter_house(full.house));
    assert!(travel.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0, 0, 0])
        && p[6..14] == pile.actor_id.to_le_bytes()), "travel must retire the old pile immediately");
    save.inventory.coins -= 1;
    let (mut ready, load) = Player::enter(dir.path(), Some(save), START + 30_000);
    let pile = actor(&load, 841);
    ready.at.position = pile.position[..3].try_into().unwrap();
    let paid = ready.game.on_location(&ready.at, 4000).unwrap();
    assert!(paid.changed && paid.house_broadcast.is_none());
    let toast = paid.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(&toast[4..8], &14i32.to_le_bytes());
    assert_eq!(&toast[40..48], &pile.actor_id.to_le_bytes());
    let pickup = packet(&paid, 35, 3);
    assert_eq!(&pickup[23..27], &15094i32.to_le_bytes());
    assert!(i32::from_le_bytes(pickup[27..31].try_into().unwrap()) > 0);
    assert_eq!(ready.game.inventory_state().coins, i32::MAX as u32);
    let mut saved = ready.game.state();
    saved.inventory.coins = 100;
    let (mut after, loaded) = Player::enter(dir.path(), Some(saved), START + 40_000);
    assert!(farm_prize(&loaded).is_none());
    after.click(&pile);
    assert_eq!(after.game.inventory_state().coins, 100);
}

#[test]
fn a_farm_pile_checks_the_boosted_wallet_limit_without_rewriting_its_saved_value() {
    use osfr_tools::item_bar::use_wire::{ImmediateActivation, encode_immediate_activation};
    let dir = content();
    let (owner, find) = uncovered(dir.path());
    let items = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content/consumables.json");
    std::fs::copy(items, dir.path().join("consumables.json")).unwrap();
    let mut saved = with_prize(&owner, &find, serde_json::json!({"Coins": 7}));
    let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(saved.inventory)).unwrap();
    let scroll = bag.grant(0, 81, 1).unwrap().granted[0].0;
    saved.inventory = bag.state().clone();
    for room in [17, 18] {
        saved.inventory.coins = i32::MAX as u32 - room;
        let (mut p, _) = Player::enter(dir.path(), Some(saved.clone()), START + 10_000);
        p.send(&encode_immediate_activation(ImmediateActivation::Check, scroll));
        assert!(p.send(&encode_immediate_activation(ImmediateActivation::Use, scroll)).changed);
        p.at.position = find.position[..3].try_into().unwrap();
        let paid = p.send(&interact(find.actor_id));
        if room == 17 {
            assert!(!paid.changed);
            assert_eq!(p.game.inventory_state().coins, saved.inventory.coins);
            // The scroll ends at logout, and only the original pile was saved.
            let (mut p, loaded) = Player::enter(dir.path(), Some(p.game.state()), START + 20_000);
            assert_eq!(actor(&loaded, 841).actor_id, find.actor_id);
            p.at.position = find.position[..3].try_into().unwrap();
            assert!(p.send(&interact(find.actor_id)).changed);
            assert_eq!(p.game.inventory_state().coins, saved.inventory.coins + 14);
        } else {
            let toast = paid.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
            assert_eq!(&toast[4..8], &18i32.to_le_bytes());
            assert_eq!(p.game.inventory_state().coins, i32::MAX as u32);
            assert!(!p.send(&interact(find.actor_id)).changed);
        }
    }
}
#[test]
fn overlapping_tree_and_stump_finds_do_not_block_each_other_or_redirect_a_click() {
    let dir = content();
    let (owner, find) = uncovered(dir.path());
    let coins = serde_json::json!({"Coins": 10});
    let chest = serde_json::json!({"Chest": 51542});
    for wallet_full in [true, false] {
        let mut saved = serde_json::to_value(owner.game.state()).unwrap();
        let lots = saved["housing"]["lots"].as_array_mut().unwrap();
        let farm = &mut lots.iter_mut().find(|l| l["property_id"] == 34).unwrap()["farm"];
        let next = farm["next"].as_u64().unwrap();
        farm["next"] = (next + 1).into();
        let drops = &mut farm["drops"];
        let old = find.actor_id.to_string();
        drops[next.to_string()] = drops[&old].clone();
        let (blocked, available) = if wallet_full { (&coins, &chest) } else { (&chest, &coins) };
        drops[old]["prize"] = blocked.clone();
        drops[next.to_string()]["prize"] = available.clone();
        let mut saved: GameplayState = serde_json::from_value(saved).unwrap();
        if wallet_full {
            saved.inventory.coins = i32::MAX as u32;
        } else {
            let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(saved.inventory)).unwrap();
            for _ in bag.state().bag_stacks()..osfr_tools::inventory::BAG_STACKS {
                bag.grant(0, 60920, 1).unwrap();
            }
            saved.inventory = bag.state().clone();
        }
        let (mut p, _) = Player::enter(dir.path(), Some(saved), START + 10_000);
        p.at.position = find.position[..3].try_into().unwrap();
        let before = p.game.inventory_state().clone();
        let items = p.held(51542);
        assert!(!p.send(&interact(find.actor_id)).changed);
        assert_eq!(p.game.inventory_state(), &before);
        let paid = p.game.on_location(&p.at, 4000).unwrap();
        assert!(paid.changed && paid.house_broadcast.is_none());
        assert_eq!(p.held(51542), items + u32::from(wallet_full));
        assert_eq!(p.game.inventory_state().coins, before.coins + if wallet_full { 0 } else { 20 });
        assert!(!p.game.on_location(&p.at, 4100).unwrap().changed);
        let (_, loaded) = Player::enter(dir.path(), Some(p.game.state()), START + 20_000);
        let remaining: Vec<_> = loaded.replies.iter().filter(|b| b.starts_with(&[35, 0, 2, 0]))
            .map(|b| parse_add_npc(b).unwrap()).filter(|n| matches!(n.model_id, 841 | 151))
            .map(|n| n.actor_id).collect();
        assert_eq!(remaining, [find.actor_id]);
    }
}
#[test]
fn farm_chest_sparkles_opens_and_closes_without_an_extra_coin_grant_or_replay() {
    let dir = content();
    let (owner, find) = uncovered(dir.path());
    let mut saved = with_prize(&owner, &find, serde_json::json!({"Chest": 51542}));
    let before = saved.inventory.clone();
    let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(saved.inventory)).unwrap();
    for _ in bag.state().bag_stacks()..osfr_tools::inventory::BAG_STACKS {
        bag.grant(0, 60920, 1).unwrap();
    }
    assert_eq!(bag.state().bag_stacks(), osfr_tools::inventory::BAG_STACKS);
    saved.inventory = bag.state().clone();
    let (mut full, loaded) = Player::enter(dir.path(), Some(saved), START);
    let chest = actor(&loaded, 151);
    assert!(!full.click(&chest).changed);
    assert_eq!(full.game.inventory_state(), bag.state());
    let mut saved = full.game.state();
    saved.inventory = before.clone();
    let (mut p, loaded) = Player::enter(dir.path(), Some(saved), START + 5000);
    let chest = actor(&loaded, 151);
    assert_eq!((chest.name_string_id, chest.composite_effect_id), (435861, 5595));
    p.at.position = [chest.position[0] + 9., chest.position[1], chest.position[2]];
    assert!(!p.send(&interact(chest.actor_id)).changed);
    let opened = p.click(&chest);
    assert_eq!(&packet(&opened, 35, 8)[12..16], &1111i32.to_le_bytes());
    assert_eq!(&packet(&opened, 35, 16)[20..24], &5596i32.to_le_bytes());
    let toast = opened.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(&toast[4..8], &[0; 4]);
    assert_eq!(&toast[16..20], &[0; 4]);
    assert_eq!(&toast[56..60], &3680i32.to_le_bytes());
    let instance = i32::from_le_bytes(toast[106..110].try_into().unwrap());
    assert_eq!(opened.granted_items, [(instance, 1)]);
    assert!(p.game.inventory_state().items.iter().any(|i| i.id == instance && i.definition_id == 51542));
    assert_eq!(p.game.inventory_state().coins, before.coins);
    let received = p.game.inventory_state().clone();
    p.send(&interact(chest.actor_id));
    p.ms += 1800;
    let closed = p.game.tick(&p.at, p.ms).unwrap();
    assert_eq!(&packet(&closed, 35, 8)[12..16], &1112i32.to_le_bytes());
    let gone = p.finish();
    assert_eq!(&packet(&gone, 35, 3)[4..6], &[0, 0]);
    assert_eq!(&packet(&gone, 35, 3)[6..14], &chest.actor_id.to_le_bytes());
    assert_eq!(p.game.inventory_state(), &received);
    let (mut after, loaded) = Player::enter(dir.path(), Some(p.game.state()), START + 20_000);
    assert!(farm_prize(&loaded).is_none());
    after.click(&chest);
    assert_eq!(after.game.inventory_state(), &received);
}

#[test]
fn farm_cast_commits_and_broadcasts_through_gateway_without_an_opening_campaign() {
    use gateway_packets::{body, wrap};
    let dir = content();
    let (mut gw, _) = gateway(dir.path());
    let houses = gw.handle_at(&wrap(&[127, 0, 23, 0]), 1300).unwrap();
    let list = houses
        .replies
        .iter()
        .map(|p| body(p))
        .find(|p| p.starts_with(&[127, 0, 39, 0]))
        .unwrap();
    let farm = InstanceList::decode(&list[2..])
        .unwrap()
        .records
        .into_iter()
        .find(|r| r.factory_plot_id == 58)
        .unwrap();
    gw.handle_at(&wrap(&enter_house(farm.instance_guid)), 1400)
        .unwrap();
    gw.handle_at(&wrap(&[13, 0]), 1500).unwrap();
    gw.handle_at(&wrap(&[10, 0]), 1600).unwrap();
    gw.handle_at(&wrap(&[127, 0, 6, 0, 1]), 1700).unwrap();
    let game = gw.gameplay().unwrap();
    assert!(!game.is_opening());
    let slot = game
        .inventory_state()
        .items
        .iter()
        .find(|i| i.definition_id == SOIL)
        .unwrap()
        .id;
    let placed = gw
        .handle_at(&wrap(&place(slot as u32, [1400., BED[1], 751., 1.])), 1800)
        .unwrap();
    let standing = placed.house_broadcast.unwrap();
    let soil = standing
        .packets
        .iter()
        .find(|p| p.starts_with(&[127, 0, 40, 0]))
        .unwrap();
    let fixture = FixtureUpdate::decode(&soil[2..]).unwrap().instance;
    gw.handle_at(&wrap(&[127, 0, 6, 0, 0]), 1900).unwrap();
    gw.handle_at(&wrap(&interact(fixture.npc_guid)), 2000)
        .unwrap();
    let mut select = vec![188, 0, 2, 0];
    select.extend(SEED.to_le_bytes());
    select.extend(fixture.guid.to_le_bytes());
    gw.handle_at(&wrap(&select), 2100).unwrap();
    assert!(gw.tick_at(2500).unwrap().house_broadcast.is_none());
    let planted = gw.tick_at(8000).unwrap();
    assert!(planted.gameplay_changed);
    let shown = planted.house_broadcast.unwrap();
    assert_eq!(shown.house_guid, farm.instance_guid);
    assert!(
        shown
            .packets
            .iter()
            .any(|p| p.starts_with(&[188, 0, 16, 0]))
    );
    assert!(!shown.packets.iter().any(|p| p.starts_with(&[38, 0])));
}

#[test]
fn single_topsoil_is_a_coin_shop_purchase_even_after_visiting_the_vending_machine() {
    use gateway_vendor::{coin_buy_packet, sell_completion};
    use osfr_tools::{
        coin_shop::{RESULT_INSUFFICIENT_COINS, RESULT_SERVICE_UNAVAILABLE, RESULT_SUCCESS},
        game_rules::{GameRuleSet, MembershipState},
        inventory::{BAG_STACKS, Inventory},
        startup_snapshot::StartupSnapshot,
    };
    let dir = content();
    let (owner, _) = Player::enter(dir.path(), None, START);
    let mut save = owner.game.state();
    let mut bag = Inventory::load(dir.path(), Some(save.inventory)).unwrap();
    bag.consume_definition(SOIL, 1).unwrap(); // no starter tile to mask a failed delivery
    save.inventory = bag.state().clone();
    save.inventory.coins = 190;
    let mut snapshot = StartupSnapshot::load(
        &osfr_tools::content::bundled_content().join("startup/snapshot.json"),
    ).unwrap();
    let (mut p, loaded) = Player::enter(dir.path(), Some(save.clone()), START);
    p.game.adopt_coin_store_lists(&mut snapshot.catalogues.coin_store);
    p.game.adopt_coin_store_lists(&mut snapshot.catalogues.coin_store);
    let login = snapshot.build_packet(40, p.at.guid).unwrap();
    let list = gateway_packets::body(&login);
    assert_eq!(&list[..4], &[165, 0, 1, 0]);
    let n = u32::from_le_bytes(list[4..8].try_into().unwrap()) as usize;
    let mut soil = list[8..8 + n * 19].chunks_exact(19).filter(|r| r[..4] == SOIL.to_le_bytes());
    let row = soil.next().expect("Coin Shop > Farming > Soil");
    assert_eq!(&row[4..16], [SOIL, 301, 0].map(i32::to_le_bytes).as_flattened());
    assert_eq!(&row[16..], &[0; 3]);
    assert!(soil.next().is_none());
    let machine = actor(&loaded, 3924);
    packet(&p.click(&machine), 165, 10);
    let window = p.send(&[165, 0, 8, 0]);
    assert!(!packet(&window, 165, 9)[8..].chunks_exact(19).any(|r| r[..4] == SOIL.to_le_bytes()));
    let buy = coin_buy_packet(0, u32::MAX, SOIL, 1);
    let locked = p.send(&coin_buy_packet(0, u32::MAX, 910_370, 1));
    assert_ne!(sell_completion(packet(&locked, 165, 6)).result, RESULT_SUCCESS);
    for (member, price) in [(false, 100), (true, 90)] {
        p.game.set_game_rules(GameRuleSet::new(MembershipState::new(member, None), Default::default()));
        let before = p.game.inventory_state().coins;
        let paid = p.send(&buy);
        let receipt = sell_completion(packet(&paid, 165, 6));
        assert_eq!((receipt.result, receipt.merchant, receipt.quantity, receipt.price),
            (RESULT_SUCCESS, 0, 1, price));
        assert_eq!(p.game.inventory_state().coins, before - price);
        assert!(paid.house_broadcast.is_none());
    }
    let declined = p.send(&buy);
    assert_eq!(sell_completion(packet(&declined, 165, 6)).result, RESULT_INSUFFICIENT_COINS);
    assert_eq!((p.held(SOIL), p.game.inventory_state().coins), (2, 0));
    let (mut p, _) = Player::enter(dir.path(), Some(p.game.state()), START + 1000);
    assert_eq!((p.held(SOIL), p.game.inventory_state().coins), (2, 0));
    let slot = slot_for(&p.send(&[127, 0, 6, 0, 1]), SOIL);
    p.walk_to(BED);
    actor(&p.send(&place(slot, BED)), 3416);
    assert_eq!(p.held(SOIL), 1);

    for _ in bag.state().bag_stacks()..BAG_STACKS { bag.grant(0, 60920, 1).unwrap(); }
    save.inventory = bag.state().clone();
    save.inventory.coins = 190;
    let (mut full, _) = Player::enter(dir.path(), Some(save), START);
    full.game.adopt_coin_store_lists(&mut snapshot.catalogues.coin_store);
    let before = full.game.inventory_state().clone();
    let refused = full.send(&buy);
    assert_eq!(sell_completion(packet(&refused, 165, 6)).result, RESULT_SERVICE_UNAVAILABLE);
    assert_eq!(full.game.inventory_state(), &before);
}

#[test]
fn guest_coin_shop_charges_only_the_visitors_bag_and_never_places_their_purchase() {
    use gateway_packets::{body, wrap};
    use gateway_vendor::{coin_buy_packet, count_definition, sell_completion};
    use osfr_tools::game_rules::{GameRuleSet, MembershipState};
    let dir = content();
    let (owner, _) = Player::enter(dir.path(), None, START);
    let mut save = Gameplay::load(dir.path(), None).unwrap().state();
    save.inventory.coins = 100;
    let (mut gw, guid) = gateway_with_save(dir.path(), save);
    gw.set_game_rules(GameRuleSet::new(MembershipState::new(false, None), Default::default()));
    let lot = owner.game.own_house_lot(owner.house).unwrap();
    assert!(gw.gameplay_mut().unwrap().admit_foreign_lot(lot, guid));
    gw.handle_at(&wrap(&enter_house(owner.house)), 1400).unwrap();
    gw.handle_at(&wrap(&[13, 0]), 1500).unwrap();
    gw.handle_at(&wrap(&[10, 0]), 1600).unwrap();
    let before = count_definition(gw.gameplay().unwrap().inventory_state(), SOIL);
    let paid = gw.handle_at(&wrap(&coin_buy_packet(0, u32::MAX, SOIL, 1)), 1700).unwrap();
    assert!(paid.gameplay_changed && paid.house_broadcast.is_none());
    let row = paid.replies.iter().map(|p| body(p)).find(|p| p.starts_with(&[165, 0, 6, 0])).unwrap();
    assert_eq!(sell_completion(row).result, osfr_tools::coin_shop::RESULT_SUCCESS);
    let after = gw.gameplay().unwrap().inventory_state();
    assert_eq!((after.coins, count_definition(after, SOIL)), (0, before + 1));
    let slot = after.items.iter().find(|i| i.definition_id == SOIL).unwrap().id as u32;
    let denied = gw.handle_at(&wrap(&place(slot, BED)), 1800).unwrap();
    assert!(!denied.gameplay_changed && denied.house_broadcast.is_none());
    assert_eq!(count_definition(gw.gameplay().unwrap().inventory_state(), SOIL), before + 1);
}

#[test]
fn a_condo_furnishing_pack_keeps_its_quantity_and_replay_protection_across_reentry() {
    use osfr_tools::station_cash::{ORDER_FAILURE, ORDER_SUCCESS, Wallet};
    let dir = content();
    let (owner, _) = Player::enter(dir.path(), None, START);
    let mut save = owner.game.state();
    save.sc_wallet = Some(Wallet { balance: 100, welcomed: true, ..Wallet::default() });
    let buy = gateway_packets::marketplace_order(7, 10_358, 1, "0");
    let initial = owner.held(10_358);
    for first in [true, false] {
        let (mut p, _) = Player::enter(dir.path(), Some(save), START);
        let condo = p.game.own_house_lots().into_iter().find(|l| l.property_id == 25).unwrap();
        let scene = p.send(&enter_house(condo.lot_guid)).scene_zoning.unwrap();
        p.at.zone_id = scene.id as u32;
        p.at.position = scene.position[..3].try_into().unwrap();
        let loaded = p.game.initialize_world(&p.at, p.ms).unwrap();
        if !first {
            assert!(slot_for(&loaded, 10_358) > 0);
        }
        let out = p.send(&buy);
        assert_eq!(gateway_packets::order_result(&out.replies),
            if first { ORDER_SUCCESS } else { ORDER_FAILURE });
        save = p.game.state();
        let wallet = save.sc_wallet.as_ref().unwrap();
        assert_eq!((wallet.balance, wallet.orders.len(), p.held(10_358)), (55, 1, initial + 2));
    }
}

#[test]
fn only_an_idle_home_owner_can_order_the_stereo_from_inside_a_lot() {
    use osfr_tools::station_cash::{ORDER_FAILURE, ORDER_SUCCESS, Wallet};
    let dir = content();
    let (owner, _) = Player::enter(dir.path(), None, START);
    let condo = owner.game.own_house_lots().into_iter().find(|lot| lot.property_id == 25).unwrap();
    let mut save = owner.game.state();
    let wallet = Wallet { balance: 50, welcomed: true, ..Wallet::default() };
    save.sc_wallet = Some(wallet.clone());
    let buy = gateway_packets::marketplace_order(1, 77_423, 1, "0");
    let refused = |player: &mut Player, request: &[u8]| {
        let before = player.game.state();
        let out = player.send(request);
        assert_eq!(gateway_packets::order_result(&out.replies), ORDER_FAILURE);
        assert_eq!(player.game.state(), before);
    };
    let (mut player, _) = Player::enter(dir.path(), Some(save), START);
    refused(&mut player, &buy); // The farm browser is not the Housing shelf.
    let scene = player.send(&enter_house(condo.lot_guid)).scene_zoning.unwrap();
    player.at.zone_id = scene.id as u32;
    player.at.position = scene.position[..3].try_into().unwrap();
    refused(&mut player, &buy); // Still loading.
    player.game.initialize_world(&player.at, player.ms).unwrap();
    player.send(&[127, 0, 6, 0, 1]);
    refused(&mut player, &buy);
    player.send(&[127, 0, 6, 0, 0]);
    for id in [41, 910_248, 11_524] {
        refused(&mut player, &gateway_packets::marketplace_order(2, id, 1, "0"));
    }
    let before = player.held(77_423);
    let paid = player.send(&buy);
    assert_eq!(gateway_packets::order_result(&paid.replies), ORDER_SUCCESS);
    assert_eq!(gateway_packets::wallet_balance(&paid.replies), 0);
    assert_eq!(player.held(77_423), before + 1);
    let saved = player.game.state();
    assert_eq!(saved.sc_wallet.as_ref().unwrap().orders[0].total, 50);
    refused(&mut player, &buy);
    // A condo sends 127/43 on entry, not on switching to edit mode.
    // Use the new backpack instance in the current visit, without reloading.
    packet(&paid, 38, 2);
    let stereo = saved.inventory.items.iter().find(|i| i.definition_id == 77_423).unwrap();
    let slot = u32::try_from(stereo.id).unwrap();
    player.send(&[127, 0, 6, 0, 1]);
    let mut preview = vec![127, 0, 1, 0];
    preview.extend(slot.to_le_bytes());
    preview.extend([0xff; 8]);
    preview.push(0);
    let out = player.send(&preview);
    let asset = FixtureAsset::decode(&packet(&out, 127, 42)[2..]).unwrap();
    assert_eq!((asset.selection_id, asset.model_id), (slot, 1885));
    assert_eq!(asset.texture_alias, "human-stereo-L1");
    let placed = player.send(&place(slot, [100.0, 0.0, -30.0, 1.0]));
    assert_eq!(actor(&placed, 1885).actor_id,
        FixtureUpdate::decode(&packet(&placed, 127, 40)[2..]).unwrap().instance.npc_guid);
    assert_eq!(player.held(77_423), before);

    let mut at = owner.game.house_return().unwrap();
    at.guid += 1;
    let mut guest = Gameplay::load(dir.path(), None).unwrap().state();
    guest.sc_wallet = Some(wallet);
    let mut game = Gameplay::load(dir.path(), Some(guest)).unwrap();
    game.initialize_world(&at, 0).unwrap();
    let house = condo.lot_guid;
    assert!(game.admit_foreign_lot(condo, at.guid));
    let entry = game.handle_in_world(&enter_house(house), &at, 1000).unwrap();
    at.zone_id = entry.scene_zoning.unwrap().id as u32;
    game.initialize_world(&at, 2000).unwrap();
    refused(&mut Player { game, at, house, ms: 2000 }, &buy);
}

#[test]
fn vaultberry_packs_from_the_farm_browser_buy_once_and_plant_after_reconnect() {
    use osfr_tools::station_cash::{ORDER_FAILURE, ORDER_SUCCESS, Wallet, wallet_packet};
    let dir = content();
    let (owner, _) = Player::enter(dir.path(), None, START);
    let mut save = owner.game.state();
    save.sc_wallet = Some(Wallet { balance: 500, welcomed: true, ..Wallet::default() });
    let (mut player, _) = Player::enter(dir.path(), Some(save), START);
    let before = player.held(78_035);
    let buy = gateway_packets::marketplace_order(12, 910_248, 7, "0");
    let slot = player.planning();
    player.walk_to(BED);
    assert!(!player.send(&buy).changed, "not while editing");
    let placed = player.send(&place(slot, BED));
    player.send(&[127, 0, 6, 0, 0]);
    let soil = actor(&placed, 3416);
    let browser = player.click(&soil);
    packet(&browser, 188, 24);
    let unrelated = gateway_packets::marketplace_order(11, 41, 1, "0");
    let blocked = player.send(&unrelated);
    assert_eq!(&packet(&blocked, 66, 4)[8..12], &ORDER_FAILURE.to_le_bytes());
    let mut preview = buy.clone();
    preview[2] = 1;
    preview.extend(0u32.to_le_bytes());
    let quote = player.send(&preview);
    assert!(!quote.changed);
    assert_eq!(&packet(&quote, 66, 2)[16..], &161u32.to_le_bytes());
    let paid = player.send(&buy);
    let receipt = packet(&paid, 66, 4);
    assert_eq!(&receipt[4..8], &12u32.to_le_bytes());
    assert_eq!(&receipt[8..12], &ORDER_SUCCESS.to_le_bytes());
    assert_eq!(&receipt[receipt.len() - 4..], &161u32.to_le_bytes());
    assert_eq!(packet(&paid, 66, 11), wallet_packet(339));
    assert!(paid.replies.iter().any(|p| p.starts_with(&[38, 0, 2, 0]) || p.starts_with(&[38, 0, 3, 0])));
    assert_eq!((player.held(78_035), player.held(910_248)), (before + 28, 0));
    let save = player.game.state();
    let order = &save.sc_wallet.as_ref().unwrap().orders[0];
    assert_eq!((order.quantity, order.total), (7, 161));
    let (mut player, loaded) = Player::enter(dir.path(), Some(save), START + 60_000);
    let replay = player.send(&buy);
    assert!(!replay.changed);
    assert_eq!(&packet(&replay, 66, 4)[8..12], &ORDER_FAILURE.to_le_bytes());
    assert_eq!(player.game.state().sc_wallet.unwrap().balance, 339);
    let browser = player.click(&actor(&loaded, 3416));
    let mut select = vec![188, 0, 2, 0];
    select.extend(78_035i32.to_le_bytes());
    select.extend(&packet(&browser, 188, 24)[4..12]);
    player.send(&select);
    assert_eq!(player.held(78_035), before + 28);
    assert!(!player.send(&gateway_packets::marketplace_order(13, 910_248, 1, "0")).changed);
    let planted = player.finish();
    assert_eq!(actor(&planted, 3417).name_string_id, 435_382);
    assert_eq!(player.held(78_035), before + 27);
    assert_eq!(player.game.state().sc_wallet.unwrap().balance, 339);
}
#[test]
fn paid_briarwood_loads_its_own_plot_and_does_not_duplicate_the_deed_or_wilds_kit() {
    let dir = content();
    let mut save = Gameplay::load(dir.path(), None).unwrap().state();
    save.sc_wallet = Some(osfr_tools::station_cash::Wallet {
        balance: 500,
        ..Default::default()
    });
    let mut game = Gameplay::load(dir.path(), Some(save)).unwrap();
    let mut at = CharacterState {
        guid: 82,
        zone_id: 1,
        position: [0.; 3],
        rotation: [0., 0., 1.],
    };
    game.initialize_world(&at, 0).unwrap();
    let request = gateway_packets::marketplace_order(1, 11524, 1, "0");
    let order = game.handle_in_world(&request, &at, 1000).unwrap();
    let list = InstanceList::decode(&packet(&order, 127, 39)[2..]).unwrap();
    let paid = list
        .records
        .iter()
        .find(|lot| lot.name_id == 435461)
        .unwrap();
    assert_eq!(paid.factory_plot_id, 63);
    assert_eq!(game.state().sc_wallet.unwrap().balance, 362);
    let again = game.handle_in_world(&request, &at, 2000).unwrap();
    assert!(!again.changed);
    let entered = game
        .handle_in_world(&enter_house(paid.instance_guid), &at, 3000)
        .unwrap();
    let scene = entered.scene_zoning.unwrap();
    assert_eq!(scene.id, 33);
    at.zone_id = 33;
    at.position = scene.position[..3].try_into().unwrap();
    let loaded = game.initialize_world(&at, 4000).unwrap();
    let data = InstanceData::decode(&packet(&loaded, 127, 28)[2..]).unwrap();
    check_planning_targets(&loaded, &loaded);
    let props = data.factory.as_deref().unwrap();
    assert_eq!(&props[39..43], &5u32.to_le_bytes());
    assert!(!loaded.replies.iter().filter_map(|p| parse_add_npc(p).ok())
        .any(|a| a.name_string_id == 42017), "Wilbur belongs on Wilds only");
    let mut player = Player {
        game,
        at,
        ms: 4000,
        house: paid.instance_guid,
    };
    let shed = actor(&loaded, 3799);
    assert_eq!(&packet(&player.click(&shed), 188, 26)[8..], b"FARMING");
    let edit = player.send(&[127, 0, 6, 0, 1]);
    check_planning_targets(&edit, &loaded);
    let placed = player.send(&place(slot_for(&edit, SOIL), BED));
    assert!(placed.changed);
    check_planning_targets(&placed, &loaded);
    let remaining = FixtureItemList::decode(&packet(&placed, 127, 43)[2..]).unwrap();
    assert!(remaining.items.iter().all(|item| item.item_definition_id != SOIL));
    assert!(remaining.definitions.iter().any(|d| d.item_definition_id == SOIL));
    assert_eq!(player.held(SOIL), 0);
    assert_eq!(player.game.state().sc_wallet.unwrap().balance, 362);
}
#[test]
fn planning_requires_a_live_instance_and_clear_ground() {
    let dir = content();
    let (mut player, loaded) = Player::enter(dir.path(), None, START);
    let slot = player.planning();
    let shed = actor(&loaded, 3415);
    player.walk_to(shed.position);
    let blocked = player.denied(&place(slot, shed.position));
    assert_eq!(&packet(&blocked, 188, 20)[4..], &419635u32.to_le_bytes());
    player.walk_to(BED);
    player.denied(&place(SOIL as u32, BED));

    // 00c0b710 asks for the selected stack's preview before committing its transform.
    let mut preview = vec![127, 0, 1, 0];
    preview.extend(slot.to_le_bytes());
    preview.extend([0xff; 8]);
    preview.push(0);
    let out = player.send(&preview);
    let asset = FixtureAsset::decode(&packet(&out, 127, 42)[2..]).unwrap();
    assert_eq!((asset.selection_id, asset.model_id), (slot, 3416));
    assert_eq!(player.held(SOIL), 1);
    let request = place(slot, BED);
    let placed = player.send(&request);
    assert!(placed.changed);
    let fixture = FixtureUpdate::decode(&packet(&placed, 127, 40)[2..]).unwrap();
    assert_eq!(fixture.instance.house_guid, player.house);
    assert_eq!(fixture.instance.npc_guid, actor(&placed, 3416).actor_id);
    assert_eq!(player.held(SOIL), 0);
    player.denied(&request);
    // Also replay on an empty square, where overlap alone cannot stop a spent instance.
    player.denied(&place(slot, [1400.0, BED[1], BED[2], 1.0]));
}

fn slot_for(out: &Outcome, item: i32) -> u32 {
    let list = FixtureItemList::decode(&packet(out, 127, 43)[2..]).unwrap();
    let row = list.items.iter().find(|r| r.item_definition_id == item).unwrap();
    u32::try_from(row.fixture_guid).unwrap()
}

#[test]
fn planning_keeps_the_selected_dye_through_preview_move_reload_and_atomic_pickup() {
    let dir = content();
    let (player, _) = Player::enter(dir.path(), None, START);
    let mut save = player.game.state();
    let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(save.inventory)).unwrap();
    bag.grant_with_tint(0, 15972, 1, 73).unwrap();
    bag.grant(0, 15971, 1).unwrap();
    save.inventory = bag.state().clone();
    let (mut p, _) = Player::enter(dir.path(), Some(save), START);
    let list = p.send(&[127, 0, 6, 0, 1]);
    let slot = slot_for(&list, 15972);
    let mut preview = vec![127, 0, 1, 0];
    preview.extend(slot.to_le_bytes());
    preview.extend([0xff; 8]);
    preview.push(0);
    let out = p.send(&preview);
    let asset = FixtureAsset::decode(&packet(&out, 127, 42)[2..]).unwrap();
    assert_eq!(asset.tint_id, 73);
    assert_eq!(asset.texture_alias, "farming_basic_sprinkler_01");
    assert_eq!(asset.tint_alias, "dyetint");
    let placed = p.send(&place(slot, BED));
    let fixture = FixtureUpdate::decode(&packet(&placed, 127, 40)[2..]).unwrap().instance;
    assert_eq!(fixture.tint_id, 73);
    assert_eq!(actor(&placed, 3777).tint_id, 73);
    let mut movement = vec![127, 0, 5, 0];
    movement.extend(fixture.guid.to_le_bytes());
    for v in [1401., BED[1], 751., 1.] { movement.extend(v.to_le_bytes()); }
    movement.extend([0; 40]);
    let moved = p.send(&movement);
    assert_eq!(actor(&moved, 3777).tint_id, 73);
    let mut outside = movement.clone();
    outside[12..16].copy_from_slice(&1500f32.to_le_bytes());
    let rejected = p.denied(&outside);
    let sprinkler = actor(&rejected, 3777);
    assert_eq!((sprinkler.position, sprinkler.tint_id), (actor(&moved, 3777).position, 73));
    let scarecrow = p.send(&place(slot_for(&list, 15971), BED));
    let npc = actor(&scarecrow, 3779);
    assert_eq!(npc.texture_alias, "scarecrow_m_basic");
    assert_eq!(npc.tint_alias, "dyetint");
    let saved = p.game.state();
    let mut full = saved.clone();
    let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(full.inventory)).unwrap();
    for _ in bag.state().bag_stacks()..osfr_tools::inventory::BAG_STACKS - 1 {
        bag.grant(0, 60920, 1).unwrap();
    }
    full.inventory = bag.state().clone();
    let (mut p, loaded) = Player::enter(dir.path(), Some(full), START + 5000);
    let sprinkler = actor(&loaded, 3777);
    assert_eq!((sprinkler.position[0], sprinkler.tint_id), (1401., 73));
    p.planning();
    p.denied(&[127, 0, 4, 0]);
    let mut pickup = vec![127, 0, 3, 0];
    pickup.extend(fixture.guid.to_le_bytes());
    assert!(p.send(&pickup).changed);
    assert!(p.game.inventory_state().items.iter().any(|r| r.definition_id == 15972 && r.tint == 73));
    p.denied(&[127, 0, 4, 0]);
    let (mut p, _) = Player::enter(dir.path(), Some(saved), START + 5000);
    p.planning();
    let removed = p.send(&[127, 0, 4, 0]);
    assert_eq!(removed.replies.iter().filter(|p| p.starts_with(&[127, 0, 41, 0])).count(), 2);
    assert_eq!((p.held(15971), p.held(15972)), (1, 1));
    assert!(p.game.inventory_state().items.iter().any(|r| r.definition_id == 15972 && r.tint == 73));
    p.denied(&[127, 0, 4, 0]);
}

#[test]
fn full_rank_one_and_twenty_plots_round_trip_every_bed_and_refund_exactly_once() {
    let dir = content();
    let (player, _) = Player::enter(dir.path(), None, START);
    for (xp, cap) in [(0, 3u32), (90_000, 50)] {
        let mut save = player.game.state();
        let mut bag = osfr_tools::inventory::Inventory::load(dir.path(), Some(save.inventory)).unwrap();
        bag.grant(0, SOIL, cap).unwrap();
        save.inventory = bag.state().clone();
        let mut save = serde_json::to_value(save).unwrap();
        let lots = save["housing"]["lots"].as_array_mut().unwrap();
        let lot = lots.iter_mut().find(|l| l["property_id"] == 34).unwrap();
        lot["farm"]["xp"] = xp.into();
        let (mut p, _) = Player::enter(dir.path(), Some(serde_json::from_value(save).unwrap()), START);
        let slot = slot_for(&p.send(&[127, 0, 6, 0, 1]), SOIL);
        p.denied(&place(slot, [1402., BED[1], 751., 1.]));
        let mut count = 0;
        // Reserve a known empty spot on the eastern edge for the cap refusal.
        'grid: for z in (729..774).step_by(2) {
            for x in (1361..1394).step_by(2) {
                let placed = p.send(&place(slot, [x as f32, BED[1], z as f32, 1.]));
                if !placed.changed { continue; } // randomized weeds and original structures
                count += 1;
                let info = osfr_tools::housing_native::HouseInfo::decode(&packet(&placed, 127, 44)[2..]).unwrap();
                assert_eq!(info.cur_fixture_count as u32, count);
                if count == cap { break 'grid; }
            }
        }
        assert_eq!((count, p.held(SOIL)), (cap, 1));
        let edge = [1401., BED[1], 751., 1.];
        let full = p.rejected(&place(slot, edge));
        PlacementDenied::decode(&packet(&full, 127, 53)[2..]).unwrap();
        let (mut p, loaded) = Player::enter(dir.path(), Some(p.game.state()), START + 5000);
        let data = InstanceData::decode(&packet(&loaded, 127, 28)[2..]).unwrap();
        assert_eq!(data.cur_fixture_count, cap);
        assert_eq!(farm_fixtures(&loaded).filter(|f| f.fixture_definition_id == 10226).count(), cap as usize);
        let slot = p.planning();
        let full = p.rejected(&place(slot, edge));
        PlacementDenied::decode(&packet(&full, 127, 53)[2..]).unwrap();
        let all = p.send(&[127, 0, 4, 0]);
        assert_eq!(p.held(SOIL), cap + 1);
        let slot = slot_for(&all, SOIL);
        p.denied(&[127, 0, 4, 0]);
        assert_eq!(actor(&p.send(&place(slot, edge)), 3416).position, edge);
    }
}

#[test]
fn a_new_weed_appears_after_four_minutes_is_broadcast_and_survives_reload() {
    let dir = content();
    let (mut p, loaded) = Player::enter(dir.path(), None, START);
    let obstacles = |out: &Outcome| out.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap())
        .filter(|s| matches!(s.model_id, 3424 | 3442 | 3512 | 3511 | 3575 | 3573 | 3576 | 3574)).count();
    let start = obstacles(&loaded);
    p.game.set_event_clock(Some(START + 239_000));
    assert_eq!(obstacles(&p.finish()), 0);
    p.game.set_event_clock(Some(START + 240_000));
    let tick = p.finish();
    let weed = actor(&tick, 3424);
    assert!(tick.house_broadcast.unwrap().packets.iter().any(|b| b.starts_with(&[35, 0, 2, 0])
        && parse_add_npc(b).unwrap().actor_id == weed.actor_id));
    let (_, loaded) = Player::enter(dir.path(), Some(p.game.state()), START + 240_000);
    assert_eq!(obstacles(&loaded), start + 1);
}
fn move_machine(loaded: &Outcome, destination: [f32; 4]) -> (u64, Vec<u8>) {
    let machine = actor(loaded, 3924);
    let guid = loaded.replies.iter().filter(|p| p.starts_with(&[127, 0, 40, 0]))
        .map(|p| FixtureUpdate::decode(&p[2..]).unwrap().instance)
        .find(|f| f.npc_guid == machine.actor_id).unwrap().guid;
    let mut packet = vec![127, 0, 5, 0];
    packet.extend(guid.to_le_bytes());
    for n in destination { packet.extend(n.to_le_bytes()); }
    packet.extend([0; 40]);
    (guid, packet)
}

#[test]
fn machine_moves_but_cannot_be_pocketed_and_upgrades_an_older_lot_once() {
    let dir = content();
    let (mut player, loaded) = Player::enter(dir.path(), None, START);
    let machine = actor(&loaded, 3924);
    let (guid, place) = move_machine(&loaded, BED);
    player.denied(&place);
    player.planning();
    let mut pickup = vec![127, 0, 3, 0];
    pickup.extend(guid.to_le_bytes());
    player.denied(&pickup);
    let blocked = player.denied(&move_machine(&loaded, actor(&loaded, 3412).position).1);
    assert!(blocked.house_broadcast.is_none() && blocked.nearby.is_empty());
    let restored = FixtureUpdate::decode(&packet(&blocked, 127, 40)[2..]).unwrap().instance;
    assert_eq!((restored.guid, restored.position), (guid, machine.position));
    let redrawn = actor(&blocked, 3924);
    assert_eq!((redrawn.actor_id, redrawn.position), (machine.actor_id, machine.position));
    let before = player.game.inventory_state().clone();
    let moved = player.send(&place);
    assert_eq!(player.game.inventory_state(), &before);
    assert_eq!(actor(&moved, 3924).position, BED);
    let saved = player.game.state();
    let (_, old_load) = Player::enter(dir.path(), Some(saved.clone()), START + 20_000);
    let restored = actor(&old_load, 3924);
    assert_eq!(restored.actor_id, machine.actor_id);
    assert_eq!(restored.position, BED);
    let mut pre_machine = serde_json::to_value(saved).unwrap();
    let lots = pre_machine["housing"]["lots"].as_array_mut().unwrap();
    let lot = lots.iter_mut().find(|l| l["property_id"] == 34).unwrap();
    lot["farm"]["objects"].as_object_mut().unwrap().remove(&guid.to_string()).unwrap();
    let (legacy, upgraded) = Player::enter(dir.path(),
        Some(serde_json::from_value(pre_machine).unwrap()), START + 40_000);
    assert_eq!(actor(&upgraded, 3924).position, machine.position);
    let (_, next) = Player::enter(dir.path(), Some(legacy.game.state()), START + 60_000);
    assert_eq!(next.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).filter(|s| s.model_id == 3924).count(), 1);
}

#[test]
fn visitors_see_soil_without_getting_the_kit_or_a_refundable_fixture() {
    let dir = content();
    let (mut owner, _) = Player::enter(dir.path(), None, START);
    let mut guest = Gameplay::load(dir.path(), None).unwrap();
    let mut at = owner.game.house_return().unwrap();
    at.guid += 1;
    guest.initialize_world(&at, 0).unwrap();
    let stock = guest.inventory_state().clone();
    let lot = owner.game.own_house_lot(owner.house).unwrap();
    assert!(guest.admit_foreign_lot(lot, at.guid));
    let entry = guest
        .handle_in_world(&enter_house(owner.house), &at, 1000)
        .unwrap();
    at.zone_id = entry.scene_zoning.unwrap().id as u32;
    at.position = BED[..3].try_into().unwrap();
    let loaded = guest.initialize_world(&at, 2000).unwrap();
    let (_, move_request) = move_machine(&loaded, [1396., BED[1], BED[2], 1.]);
    let refused = guest.handle_in_world(&move_request, &at, 2100).unwrap();
    packet(&refused, 15, 3);
    assert!(!refused.replies.iter().any(|p| p.starts_with(&[127, 0, 53, 0])));
    assert!(!refused.changed);
    let slot = owner.planning();
    let moved = owner.send(&move_request);
    let updated = guest.visit_update(moved.house_broadcast.as_ref().unwrap(), at.guid).unwrap();
    let machine = updated.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).find(|s| s.model_id == 3924).unwrap();
    assert_eq!(machine.position[0], 1396.);
    let click = guest.handle_in_world(&interact(machine.actor_id), &at, 2300).unwrap();
    assert!(!click.replies.iter().any(|p| p.starts_with(&[165, 0, 10, 0])));
    owner.walk_to(BED);
    let placed = owner.send(&place(slot, BED));
    let broadcast = placed.house_broadcast.as_ref().unwrap();
    let replies = guest.visit_update(broadcast, at.guid).unwrap();
    assert!(replies.iter().any(|p| p.starts_with(&[188, 0, 16, 0])));
    assert!(!replies.iter().any(|p| p.starts_with(&[38, 0])));
    let fixture = FixtureUpdate::decode(&packet(&placed, 127, 40)[2..]).unwrap();
    let mut pick = vec![127, 0, 3, 0];
    pick.extend(fixture.instance.guid.to_le_bytes());
    let denied = guest.handle_in_world(&pick, &at, 3000).unwrap();
    assert!(!denied.changed);
    packet(&denied, 15, 3);
    assert!(!denied.replies.iter().any(|p| p.starts_with(&[127, 0, 53, 0])));
    assert_eq!(guest.inventory_state(), &stock);
    assert!(guest.own_house_lot(owner.house).is_none());
    let returned = owner.send(&pick);
    packet(&returned, 127, 41);
    assert_eq!(owner.held(SOIL), 1);
    owner.denied(&pick);
    assert_eq!(owner.held(SOIL), 1);
}

#[test]
fn bumbleberry_spends_on_completion_and_pays_once_across_a_relog() {
    let dir = content();
    let (mut player, loaded) = Player::enter(dir.path(), None, START);
    let slot = player.planning();
    player.walk_to(BED);
    let placed = player.send(&place(slot, BED));
    let soil = actor(&placed, 3416);
    player.send(&[127, 0, 6, 0, 0]);
    let browser = player.click(&soil);
    let foundation = &packet(&browser, 188, 24)[4..12];
    assert_eq!(foundation, &packet(&placed, 188, 16)[4..12]);
    // 009e8c20: seed definition first, then the browser's foundation (not the NPC).
    let mut select = vec![188, 0, 2, 0];
    select.extend(SEED.to_le_bytes());
    select.extend(foundation);
    player.send(&select);
    assert_eq!(
        player.held(SEED),
        1,
        "starting the cast must not spend a seed"
    );
    let planted = player.finish();
    assert!(planted.changed);
    assert_eq!(player.held(SEED), 0);
    let crop = actor(&planted, 3417);
    let occupied = actor(&planted, 3416);
    assert_eq!(soil.name_string_id, 8070);
    assert_eq!((occupied.actor_id, occupied.name_string_id), (soil.actor_id, 148492));
    assert_ne!(crop.actor_id, soil.actor_id);
    assert_eq!(
        &packet(&planted, 188, 16)[32..40],
        &crop.actor_id.to_le_bytes()
    );

    let opened = player.click(&actor(&loaded, 3415));
    assert_eq!(&packet(&opened, 188, 26)[8..], b"FARMING");
    let tools = player.send(&[188, 0, 6, 0]);
    assert!(packet(&tools, 188, 22)[8..].chunks_exact(64).any(|row| {
        row[4..8] == 1u32.to_le_bytes() && row[32..36] == WATER.to_le_bytes() && row[63] == 1
    }));
    let equip = player.send(&[188, 0, 7, 0, 1, 0, 0, 0]);
    assert_eq!(&packet(&equip, 188, 23)[4..], &[1, 1, 0, 0, 0]);
    let well = actor(&loaded, 3519);
    player.click(&well);
    assert_eq!(player.held(WATER), 0);
    let filled = player.finish();
    let toast = filled.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(&toast[16..20], &4i32.to_le_bytes());
    assert_eq!(&toast[40..48], &well.actor_id.to_le_bytes());
    assert_eq!(&toast[85..89], &3i32.to_le_bytes());
    assert_eq!(&toast[89..93], &WATER.to_le_bytes());
    assert!(!filled.nearby.iter().any(|p| p.starts_with(&[50, 0, 1])));
    let full = player.held(WATER);
    assert_eq!(full, 3);
    assert!(
        !player
            .game
            .state()
            .inventory
            .items
            .iter()
            .any(|item| item.definition_id == WATER),
        "temporary water cannot be banked by relogging"
    );
    player.click(&crop);
    assert_eq!(player.held(WATER), full);
    // Separate planting, watering start and completion: only the last starts growth.
    let watered_at = START + 40_000;
    player.game.set_event_clock(Some(watered_at));
    player.finish();
    assert_eq!(player.held(WATER), full - 1);
    // Put the can away here, not back at the shed. Leftover charges are temporary.
    let empty = player.send(&[188, 0, 7, 0, 0, 0, 0, 0]);
    assert_eq!(&packet(&empty, 188, 23)[4..], &[1, 0, 0, 0, 0]);
    assert_eq!(player.held(WATER), 0);

    let before = player.xp();
    player.game.set_event_clock(Some(watered_at + 299_000));
    let early = player.click(&crop);
    assert_eq!(&packet(&early, 188, 21)[24..28], &1f32.to_le_bytes());
    assert_eq!((player.held(PRODUCE), player.xp()), (0, before));
    let ripe_at = watered_at + 300_000;
    player.game.set_event_clock(Some(ripe_at));
    let mature = player.finish();
    let ripe = actor(&mature, 3445);
    assert_eq!(ripe.actor_id, crop.actor_id);
    assert_eq!(&packet(&mature, 188, 16)[32..40], &soil.actor_id.to_le_bytes());
    player.click(&ripe);
    player.click(&ripe); // duplicate input while harvesting
    assert_eq!((player.held(PRODUCE), player.xp()), (0, before));
    let harvested = player.finish();
    assert!(harvested.changed);
    let toast = harvested.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1])).unwrap();
    assert_eq!(&toast[40..48], &ripe.actor_id.to_le_bytes());
    assert_eq!(&toast[85..89], &5i32.to_le_bytes());
    assert_eq!(&toast[89..93], &PRODUCE.to_le_bytes());
    let fallow = actor(&harvested, 3453);
    assert_eq!(fallow.actor_id, soil.actor_id);
    assert_eq!((player.held(PRODUCE), player.xp()), (5, before + 30));
    player.finish();
    assert_eq!((player.held(PRODUCE), player.xp()), (5, before + 30));

    let bytes = serde_json::to_vec(&player.game.state()).unwrap();
    let saved = serde_json::from_slice(&bytes).unwrap();
    let (mut again, restored) = Player::enter(dir.path(), Some(saved), ripe_at);
    assert_eq!(again.house, player.house);
    assert_eq!(
        (again.held(SOIL), again.held(SEED)),
        (0, 0),
        "no second starter"
    );
    let spent = actor(&restored, 3453);
    assert_eq!(spent.actor_id, fallow.actor_id);
    again.click(&spent);
    let digging = again.finish();
    assert_eq!(&packet(&digging, 36, 3)[24..28], &0u32.to_le_bytes());
    assert_eq!(&packet(&digging, 35, 8)[12..16], &3_900_003u32.to_le_bytes());
    assert_eq!(again.held(SOIL), 0);
    let cleared = again.finish();
    let removed = FixtureRemove::decode(&packet(&cleared, 127, 41)[2..]).unwrap();
    assert_eq!(&removed.fixture_guid.to_le_bytes(), foundation);
    assert_eq!((again.held(PRODUCE), again.xp()), (5, before + 30));
    assert_eq!(again.held(SOIL), 0, "clearing is not a refund");
}
