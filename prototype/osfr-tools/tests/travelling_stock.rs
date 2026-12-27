//! The realm counter directory can only be set once, so use a separate test process.
use osfr_tools::{
    character_store::CharacterState,
    gameplay::Gameplay,
    npc_interaction::{MerchantBuyRequestV2, decode_merchant_list_66_42, encode_merchant_buy_66_43},
    redeem_codes,
    station_cash::Wallet,
};
use std::path::Path;

#[path = "common/gateway_packets.rs"]
mod gateway_packets;
#[path = "support/scratch.rs"]
mod scratch;

const SEASIDE: u64 = 9_500_000_569;
const CRATE: u32 = 50_051;

fn window(game: &mut Gameplay, player: &CharacterState, now: u64) -> (u32, u32) {
    let open = game.handle_in_world(&gateway_packets::interact(SEASIDE), player, now).unwrap();
    let packet = open.replies.iter().find(|p| p.starts_with(&[66, 0, 42, 0])).unwrap();
    let list = decode_merchant_list_66_42(packet).unwrap();
    let row = list.group.entries.iter().find(|entry| entry.item_id == CRATE).unwrap();
    assert_eq!(row.can_buy, row.quantity_available != 0);
    (list.group.fields[0], row.quantity_available)
}

fn buy(stamp: u32, tracking: u32) -> Vec<u8> {
    encode_merchant_buy_66_43(&MerchantBuyRequestV2 {
        initial_dwords: [CRATE, 1],
        context_dwords: [SEASIDE as u32, (SEASIDE >> 32) as u32, stamp],
        context_bytes: b"en_US".to_vec(),
        trailing_dwords: [0, 0, tracking],
    }).unwrap()
}

#[test]
fn a_stale_five_left_window_cannot_resell_the_realms_last_crate() {
    let realm = scratch::Scratch::new("travelling-stock");
    redeem_codes::set_store(realm.path().join("redeem-codes.json"));
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    let mut saved = Gameplay::load(&release, None).unwrap().state();
    saved.sc_wallet = Some(Wallet { balance: 2_000, welcomed: true, ..Wallet::default() });
    let mut first = Gameplay::load(&release, Some(saved.clone())).unwrap();
    let mut second = Gameplay::load(&release, Some(saved)).unwrap();
    let mut a = CharacterState { guid: 7, zone_id: 0, position: [0.; 3], rotation: [0., 0., 1.] };
    for session in [&mut first, &mut second] {
        session.set_event_clock(Some(1_000));
        session.tick(&a, 1_000).unwrap();
    }
    a.position = first.npc_table().unwrap().actor_position(SEASIDE).unwrap();
    let b = CharacterState { guid: 8, ..a.clone() };
    let (stamp, left) = window(&mut first, &a, 1_100);
    let (old, also_left) = window(&mut second, &b, 1_200);
    assert_eq!((left, also_left), (5, 5));
    for n in 1..=4 {
        assert!(first.handle_in_world(&buy(stamp, n), &a, 1_300 + n as u64).unwrap().changed);
    }
    assert!(second.handle_in_world(&buy(old, 1), &b, 1_400).unwrap().changed);
    let original = first.state();
    assert!(!first.handle_in_world(&buy(stamp, 5), &a, 1_500).unwrap().changed);
    assert_eq!(first.state().sc_wallet, original.sc_wallet);
    assert_eq!(first.inventory_state(), &original.inventory);
    drop(first);
    drop(second);
    let mut fresh = Gameplay::load(&release, Some(original)).unwrap();
    fresh.set_event_clock(Some(2_000));
    fresh.tick(&a, 1_000).unwrap();
    assert_eq!(window(&mut fresh, &a, 1_100).1, 0);
    // Seaside returns in the second circuit; the counter belongs to the old visit.
    fresh.set_event_clock(Some(9 * 10_800_000));
    fresh.tick(&a, 3_000).unwrap();
    let (next, available) = window(&mut fresh, &a, 3_100);
    assert_eq!(available, 5);
    assert!(!fresh.handle_in_world(&buy(next, 1), &a, 3_200).unwrap().changed);
    assert!(fresh.handle_in_world(&buy(next, 5), &a, 3_300).unwrap().changed);
    assert_eq!(window(&mut fresh, &a, 3_400).1, 4);
    assert_eq!(fresh.state().sc_wallet.unwrap().balance, 250);
}
