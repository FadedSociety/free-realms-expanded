//! Kept in its own test process: the gateway sets the realm directory exactly once.
use osfr_tools::{
    character_store::CharacterState,
    coin_shop::{CoinShop, StoreCatalogue},
    game_store::{self, Snapshot},
    gameplay::Gameplay,
    inventory::Inventory,
    redeem_codes,
    station_cash::Wallet,
};
use std::path::Path;

#[path = "common/gateway_packets.rs"]
mod gateway_packets;
#[path = "support/marketplace_groups.rs"]
mod marketplace_groups;
#[path = "support/scratch.rs"]
mod scratch;

fn popular(shop: &CoinShop) -> Vec<u32> {
    marketplace_groups::group(&shop.marketplace_packets(), 6)
}

fn snapshot(shop: &CoinShop, saved: &mut Snapshot) {
    let gameplay = saved.gameplay.as_mut().unwrap();
    gameplay.inventory = shop.inventory().state().clone();
    gameplay.sc_wallet = shop.saved_wallet();
}

#[test]
fn realm_top_sellers_count_only_committed_orders_across_buyers_and_reconnects() {
    let realm = scratch::Scratch::new("marketplace-sales");
    redeem_codes::set_store(realm.path().join("redeem-codes.json"));
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let release = data.join("release");
    let store = StoreCatalogue::load(&data.join("content/stores.json")).unwrap();
    let mut saved = Snapshot {
        character: CharacterState {
            guid: 7,
            zone_id: 0,
            position: [0.0; 3],
            rotation: [0.0, 0.0, 1.0],
        },
        gameplay: Some(Gameplay::load(&release, None).unwrap().state()),
        pets: None,
    };
    let first = realm.path().join("7.json");
    let second = realm.path().join("8.json");
    let observer = CoinShop::new(
        &release,
        Inventory::load(&release, None).unwrap(),
        store,
        usize::MAX,
        None,
        Wallet { balance: 500, welcomed: true, ..Wallet::default() },
    ).unwrap();
    let mut buyer = observer.clone();
    snapshot(&buyer, &mut saved);
    game_store::save(&first, &saved).unwrap();
    let campaign = popular(&observer);
    let buy = |tracking, item| gateway_packets::marketplace_order(tracking, item, 1, "0");
    let mut preview = buy(1, 78);
    preview[2] = 1;
    assert!(!buyer.handle(&preview).unwrap().changed);
    assert!(!buyer.handle(&gateway_packets::marketplace_order(1, 78, 2, "0")).unwrap().changed);
    assert!(buyer.handle(&buy(1, 81)).unwrap().changed);
    snapshot(&buyer, &mut saved);
    saved.pets = Some(serde_json::Value::String("x".repeat(game_store::MAX_SNAPSHOT_BYTES)));
    assert!(game_store::save(&first, &saved).is_err());
    assert_eq!(popular(&observer), campaign, "failed snapshot is not a sale");
    saved.pets = None;
    game_store::save(&first, &saved).unwrap();
    assert_eq!(popular(&observer), [81], "no unsold, previewed or refused rows");

    let restored = game_store::load_or_create(&first, saved.character.clone()).unwrap();
    let state = restored.gameplay.unwrap();
    buyer.set_sc_wallet(state.sc_wallet.unwrap());
    assert!(!buyer.handle(&buy(1, 81)).unwrap().changed);
    saved.character.position[0] = 1.0;
    game_store::save(&first, &saved).unwrap();
    assert!(buyer.handle(&buy(1, 78)).unwrap().changed);
    snapshot(&buyer, &mut saved);
    game_store::save(&first, &saved).unwrap();
    assert_eq!(popular(&observer), [78, 81], "one each, including a reused tracking id");
    assert!(buyer.handle(&buy(2, 81)).unwrap().changed);
    snapshot(&buyer, &mut saved);
    game_store::save(&first, &saved).unwrap();
    assert_eq!(popular(&observer), [81, 78], "a second paid order changes the rank");

    // A different character may legitimately have the exact same order key. A display buy
    // grants the same product and contributes one sale, not one per delivered stack.
    let mut other = observer.clone();
    saved.character.guid = 8;
    snapshot(&other, &mut saved);
    game_store::save(&second, &saved).unwrap();
    let request = osfr_tools::npc_interaction::MerchantBuyRequestV2 {
        initial_dwords: [78, 1],
        context_dwords: [8, 0, 1],
        context_bytes: Vec::new(),
        trailing_dwords: [0, 0, 1],
    };
    other.open_sc_merchant(request.context_dwords, vec![78]);
    assert!(other.buy_open_bundle(&request, false, &mut |_, _| None).unwrap().changed);
    snapshot(&other, &mut saved);
    game_store::save(&second, &saved).unwrap();
    assert_eq!(popular(&observer), [78, 81], "two each across the realm");

    // Seven four-seed Vaultberry packets outrank two single purchases.
    assert!(other.handle(&gateway_packets::marketplace_order(3, 910_248, 7, "0")).unwrap().changed);
    snapshot(&other, &mut saved);
    game_store::save(&second, &saved).unwrap();
    assert_eq!(popular(&observer), [910_248, 78, 81]);

    // A broken projection cannot make a committed debit appear retryable or hide all stock.
    std::fs::write(realm.path().join("marketplace-sales.json"), b"bad").unwrap();
    assert!(other.handle(&buy(2, 78)).unwrap().changed);
    snapshot(&other, &mut saved);
    game_store::save(&second, &saved).unwrap();
    let durable = game_store::load_or_create(&second, saved.character.clone()).unwrap();
    let paid = durable.gameplay.unwrap();
    assert_eq!(paid.sc_wallet, other.saved_wallet());
    assert_eq!(&paid.inventory, other.inventory().state());
    assert_eq!(popular(&observer), campaign);
}
