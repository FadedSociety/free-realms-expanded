//! Free Realms article 2146 and Fanbyte FR_Item:Spring_Chicken_Pack: one costume,
//! two Pet Pals, and twenty of each housing animal. The SC pack has no ride.

#[path = "common/gateway_packets.rs"]
#[allow(dead_code)]
mod gateway_packets;
#[path = "support/scratch.rs"]
mod scratch;

use gateway_packets::{enter_house, marketplace_order, order_result, wallet_balance};
use osfr_tools::{
    character_store::CharacterState,
    gameplay::Gameplay,
    housing_service::{FixtureActor, FixtureConfig, HousingContent, HousingReply, HousingService},
    inventory::Inventory,
    pets::{PetContent, PetService},
    station_cash::{ORDER_FAILURE, ORDER_SUCCESS, Wallet},
};
use scratch::Scratch;
use std::path::Path;

const PACK: u32 = 911_274;
const OWNER: CharacterState = CharacterState {
    guid: 7,
    zone_id: 0,
    position: [0.0; 3],
    rotation: [1.0, 0.0, 0.0],
};

fn spring_shop(world: &Scratch) -> Gameplay {
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut state = Gameplay::load(&release, None).unwrap().state();
    state.sc_wallet = Some(Wallet {
        balance: 500,
        welcomed: true,
        ..Wallet::default()
    });
    let mut game = Gameplay::load(&release, Some(state)).unwrap();
    game.set_event_clock(Some(1_777_593_600_000)); // May 1, 2026: Birthday Bash
    game.set_world_dir(Some(world.path().to_owned())).unwrap();
    game
}

#[test]
fn spring_order_adopts_both_pals_and_delivers_placeable_animals_not_a_mount() {
    let world = Scratch::new("spring-pack");
    let mut game = spring_shop(&world);
    // A past recipient's saved model must not be rewritten by a later adoption.
    let content = PetContent::bundled().unwrap();
    let mut legacy = content.definition_for_item(911_276).unwrap();
    legacy.model = "chicken.adr".into();
    let mut existing = PetService::new(content).unwrap();
    existing.adopt_vendor_grant(1, &legacy, 0).unwrap();
    game.adopt_pets(existing.document_value()).unwrap();

    let order = marketplace_order(1, PACK, 1, "0");
    let paid = game.handle_in_world(&order, &OWNER, 1_000).unwrap();
    assert_eq!(order_result(&paid.replies), ORDER_SUCCESS);
    assert_eq!(wallet_balance(&paid.replies), 375); // 500 SC at the local 0.25 scale
    assert!(paid.replies.iter().any(|row| row.starts_with(&[53, 0, 5])));
    let roster = game.pets_document().unwrap();
    let pets = roster["pets"].as_array().unwrap();
    assert_eq!(pets.len(), 3);
    assert_eq!(pets[0]["model"], "chicken.adr");
    for (id, model) in [(911_276, "tintchicken.adr"), (911_350, "tintchick.adr")] {
        assert!(pets[1..].iter().any(|pet| {
            pet["adoption_item_definition_id"] == id && pet["model"] == model
        }));
    }
    let state = game.state();
    let replay = game.handle_in_world(&order, &OWNER, 2_000).unwrap();
    assert_eq!(order_result(&replay.replies), ORDER_FAILURE);
    assert_eq!(game.pets_document().unwrap(), roster);
    assert_eq!(game.state(), state);

    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let mut bag = Inventory::load(&data.join("release"), Some(state.inventory)).unwrap();
    let units = |id| bag.state().items.iter().filter(|row| row.definition_id == id)
        .map(|row| row.count).sum::<u32>();
    assert_eq!(units(911_275), 1);
    for id in [911_274, 911_276, 911_350, 911_308] {
        assert_eq!(units(id), 0, "unexpected item {id}");
    }
    let config = FixtureConfig::load(&data.join("content/housing_fixtures.json")).unwrap();
    let mut house = HousingService::with_content(config, HousingContent::bundled().unwrap()).unwrap();
    let lot = house.grant_starter_lot(OWNER.guid).unwrap();
    house.handle(OWNER.guid, &enter_house(lot), &mut bag).unwrap();
    house.handle(OWNER.guid, &[127, 0, 6, 0, 1], &mut bag).unwrap();
    for (id, name, model) in [(911_351, 435_324, 3763), (911_352, 435_323, 3764)] {
        let stack = bag.state().items.iter().find(|row| row.definition_id == id).unwrap();
        assert_eq!(stack.count, 20);
        assert_eq!(bag.presentation(id).unwrap().name_id, name);
        let instance = stack.id;
        let mut preview = vec![127, 0, 1, 0];
        preview.extend(instance.to_le_bytes());
        preview.extend([0xff; 8]);
        preview.push(0);
        let shown = house.handle(OWNER.guid, &preview, &mut bag).unwrap();
        assert!(matches!(shown.replies.as_slice(), [HousingReply::FixtureAsset(asset)]
            if asset.definition.item_definition_id == id && asset.definition.model_id == model));
        let mut place = vec![127, 0, 2, 0];
        place.extend(instance.to_le_bytes());
        for value in [100.0_f32, 0.0, -30.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            place.extend(value.to_le_bytes());
        }
        let placed = house.handle(OWNER.guid, &place, &mut bag).unwrap();
        assert!(matches!(placed.actors.as_slice(), [FixtureActor::Spawn(npc)] if npc.model_id == model));
        assert!(bag.state().items.iter().any(|row| row.id == instance && row.count == 19));
    }
}

#[test]
fn one_free_roster_slot_cannot_buy_a_two_pet_pack() {
    let world = Scratch::new("spring-room");
    let mut game = spring_shop(&world);
    let content = PetContent::bundled().unwrap();
    let chick = content.definition_for_item(7884).unwrap();
    let mut pets = PetService::new(content).unwrap();
    for grant in 1..pets.room() {
        pets.adopt_vendor_grant(grant as u64, &chick, 0).unwrap();
    }
    assert_eq!(pets.room(), 1);
    game.adopt_pets(pets.document_value()).unwrap();
    let before = game.state();
    let order = marketplace_order(2, PACK, 1, "0");
    let refused = game.handle_in_world(&order, &OWNER, 1_000).unwrap();
    assert_eq!(order_result(&refused.replies), ORDER_FAILURE);
    assert_eq!(game.state(), before);
    assert_eq!(game.pets_document(), pets.document_value());
}
