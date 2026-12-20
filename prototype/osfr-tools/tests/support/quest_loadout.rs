//! Inventory prerequisites for quest routes that cast a trained ability.
use osfr_tools::{gameplay::GameplayState, inventory::InventoryItem};

pub fn give_item(state: &mut GameplayState, definition_id: i32, count: u32) -> i32 {
    let id = state
        .inventory
        .items
        .iter()
        .map(|item| item.id)
        .max()
        .unwrap_or(0)
        + 1;
    state.inventory.items.push(InventoryItem {
        definition_id,
        tint: 0,
        id,
        count,
        consumed_count: 0,
        stored_count: 0,
        last_cast_time: 0,
        rental: None,
        ability_count: 0,
        activate_enabled: false,
    });
    id
}

/// The fresh opening save has no outfit. Use real slot-7 items in its inventory
/// so both basic attacks and special casts pass the normal weapon class gate.
pub fn equip_weapon(state: &mut GameplayState, profile: i32) {
    let weapon = match profile {
        2 => 75091,  // Ninja
        11 => 75061, // Medic: Injure + Target Vitals
        12 => 75151, // Wizard wand
        32 => 75124, // Warrior: Power Slash + Quake
        35 => 4287,  // Archer bow
        43 => 75030, // Brawler
        _ => panic!("no quest loadout for job {profile}"),
    };
    equip_weapon_id(state, profile, weapon);
}

pub fn equip_weapon_id(state: &mut GameplayState, profile: i32, weapon: i32) {
    let instance = give_item(state, weapon, 1);
    let row = state
        .inventory
        .equipment
        .iter_mut()
        .find(|entry| entry.profile_id == profile && entry.slot == 7)
        .expect("the opening fixture has the job's weapon slot");
    row.item_id = instance;
}
