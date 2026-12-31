//! rc-0136 F4: world dressing answers a click, through the socket path (`test_support::Table`,
//! the shipped `data/content` with `data/release` laid over it, as a release runs). A wild
//! Bumbleberry Plant (an extra spawn with no content NPC row, `unknown_runtime_guid` before)
//! gives its harvest once per regrow time; the Halloween Pumpkin Prince figure says its line.
#[path = "../../../tests/common/content_copy.rs"]
mod content_copy;
#[path = "fishing_fixtures.rs"]
#[allow(dead_code)] // the shared fixtures module also ships builders this test does not use
mod fixtures;
#[path = "../../../tests/support/pickup_packets.rs"]
mod pickup_packets;
#[path = "../../../tests/common/round70_content.rs"]
#[allow(dead_code)] // this test uses the reference path, not the fixture builder
mod round70_content;
use super::test_support::{self, Scratch, Table};
use super::*;
use fixtures::npc;
use osfr_tools::{
    character_store::CharacterState,
    gameplay::{Gameplay, GameplayState},
};
use pickup_packets::said;

const BUMBLEBERRY: u64 = 100_000_033_110;
const BUMBLEBERRY_AT: [f32; 3] = [-1383.2769, -29.53867, 214.16885];
/// Bundle of Bumbleberry, the plant's `npc_presentation.json` harvest.
const BUNDLE: i32 = 2889;
const SAMPLE: i32 = 38_734;
const PUMPKIN_PRINCE: u64 = 100_000_031_334;
const PUMPKIN_PRINCE_AT: [f32; 3] = [-2392.853, -33.08391, 1155.678];
/// "Foolish mortals! I can't be beaten; I am the Pumpkin Prince!"
const PRINCE_LINE: i32 = 432_082;
/// 2026-10-31 12:00 UTC, inside Halloween.
const HALLOWEEN_MS: u64 = 1_793_448_000_000;

/// A fresh character (guid 1) standing `at` in the open world.
fn player(content: &Path, at: [f32; 3]) -> (CharacterState, GameplayState) {
    let mut character = Gateway::reference_state(&round70_content::reference()).unwrap();
    character.guid = 1;
    character.zone_id = 0;
    character.position = at;
    let mut game = Gameplay::load(content, None).unwrap();
    game.initialize_world(&character, 0).unwrap();
    (character, game.state())
}

fn table(tag: &str, at: [f32; 3]) -> Option<Table> {
    if !test_support::bin_test_target("f4") {
        return None;
    }
    let reference = round70_content::reference();
    if !reference.join("manifest.json").is_file() {
        return None;
    }
    let scratch = Scratch::new(tag);
    let content = scratch.path().join("content");
    content_copy::copy_release(&content);
    let players = [player(&content, at)];
    let mut table = Table::new(scratch, &content, &reference, &players)?;
    table.tick(1_000);
    Some(table)
}

fn held(table: &Table, item: i32) -> u32 {
    let session = &table.server.sessions[&table.keys[0]];
    let state = session.gateway.snapshot().gameplay.unwrap();
    (state.inventory.items.iter())
        .filter(|row| row.definition_id == item)
        .map(|row| row.count)
        .sum()
}

#[test]
fn a_wild_plant_gives_its_harvest_once_per_regrow() {
    let near = [BUMBLEBERRY_AT[0] + 1.0, BUMBLEBERRY_AT[1], BUMBLEBERRY_AT[2]];
    let Some(mut table) = table("f4-plant", near) else {
        return;
    };
    let before = held(&table, BUNDLE);
    let samples = held(&table, SAMPLE);
    let visible = |table: &Table| {
        table.server.sessions[&table.keys[0]].known_npcs.contains(&BUMBLEBERRY)
    };
    assert!(visible(&table));
    let click = npc(8, BUMBLEBERRY, None);
    let picked = table.send(0, &click, 2_000);
    assert!(
        said(&picked, "You gathered from the Bumbleberry Plant."),
        "the click is answered with the harvest"
    );
    assert_eq!(held(&table, BUNDLE), before + 1, "a Bundle of Bumbleberry is in the bag");
    assert_eq!(held(&table, SAMPLE), samples + 3, "a field plant gives three samples");
    let kneel = osfr_tools::farming::action_animation(1, 3_900_000);
    assert!(picked.contains(&kneel));
    table.tick(2_001);
    assert!(!visible(&table), "the plant and its prompt leave shared interest");
    let spent = table.send(0, &click, 3_000);
    assert!(said(&spent, "grow back soon"), "a picked plant waits for its regrow");
    assert!(!spent.contains(&kneel));
    assert_eq!(held(&table, BUNDLE), before + 1, "and pays nothing meanwhile");
    assert_eq!(held(&table, SAMPLE), samples + 3);
    // Session timers change the passive table; the shared writer then diffs it.
    super::t889_shared_gateway::tick_client(&mut table, 0, 301_999);
    table.tick(301_999);
    assert!(!visible(&table));
    super::t889_shared_gateway::tick_client(&mut table, 0, 302_000);
    table.tick(302_000);
    assert!(visible(&table), "regrowth redraws the plant without movement");
    let regrown = table.send(0, &click, 2_000 + 300_000);
    assert!(said(&regrown, "You gathered"), "after 300 s it gives again");
    assert!(regrown.contains(&kneel));
    assert_eq!(held(&table, BUNDLE), before + 2);
    assert_eq!(held(&table, SAMPLE), samples + 6);
}

#[test]
fn late_viewer_sees_bare_hands_only_during_an_armed_wild_pick() {
    let Some(mut table) = table("f4-pick-hands", BUMBLEBERRY_AT) else { return };
    table.send(0, &[26, 0, 13, 0, 43, 0, 0, 0], 1_500); // Brawler
    let equipment = |table: &Table| {
        table.server.sessions[&table.keys[0]].gateway.gameplay().unwrap()
            .inventory_state().equipment.clone()
    };
    let equipped = equipment(&table);
    let clear = osfr_tools::inventory::equip_change_packet(1, 0, None, 7, 43);
    let picked = table.send(0, &npc(8, BUMBLEBERRY, None), 2_000);
    let motion = osfr_tools::farming::action_animation(1, 3_900_000);
    let index = |packet: &[u8]| picked.iter().position(|p| p == packet).unwrap();
    assert!(index(&clear) < index(&motion));

    let owner = table.server.sessions[&table.keys[0]].id;
    let viewer = SessionId(2);
    let players = &mut table.server.world.players;
    let farmer = players.get(owner).unwrap();
    let (zone, at) = (farmer.zone, farmer.position);
    let arrived = players.join(viewer, 10_002, 2, zone, at, 0.).unwrap();
    let mut packets = arrived.iter().filter(|m| m.recipient == viewer);
    assert_eq!(packets.next().unwrap().kind, osfr_tools::players::MessageKind::Spawn);
    assert_eq!(&packets.next().unwrap().bytes[7..], clear);
    assert!(!packets.any(|m| m.bytes[7..].starts_with(&[35, 0, 10, 0])));
    players.update_pose(viewer, zone, [at[0] + 900., at[1], at[2]], 0.).unwrap();
    super::t889_shared_gateway::tick_client(&mut table, 0, 4_000);
    let returned = table.server.world.players.update_pose(viewer, zone, at, 0.).unwrap();
    assert!(returned.iter().any(|m| m.recipient == viewer
        && m.kind == osfr_tools::players::MessageKind::Spawn));
    assert!(!returned.iter().any(|m| m.recipient == viewer && m.bytes.ends_with(&clear)));
    assert_eq!(equipment(&table), equipped);
}

#[test]
fn a_plant_out_of_reach_answers_without_paying() {
    let far = [BUMBLEBERRY_AT[0] + 30.0, BUMBLEBERRY_AT[1], BUMBLEBERRY_AT[2]];
    let Some(mut table) = table("f4-far", far) else {
        return;
    };
    let before = held(&table, BUNDLE);
    let samples = held(&table, SAMPLE);
    let refused = table.send(0, &npc(8, BUMBLEBERRY, None), 2_000);
    assert!(said(&refused, "Move closer"), "30 m is out of reach");
    assert_eq!(held(&table, BUNDLE), before);
    assert_eq!(held(&table, SAMPLE), samples);
}

/// The Pumpkin Prince figure (Halloween only, so the clock is pinned): its line, a 15/4 from
/// its own guid, and nothing else changes.
#[test]
fn the_pumpkin_prince_figure_says_its_line() {
    let near = [PUMPKIN_PRINCE_AT[0] + 1.0, PUMPKIN_PRINCE_AT[1], PUMPKIN_PRINCE_AT[2]];
    let Some(mut table) = table("f4-prince", near) else {
        return;
    };
    let key = table.keys[0];
    let session = table.server.sessions.get_mut(&key).unwrap();
    session.gateway.gameplay_mut().unwrap().set_event_clock(Some(HALLOWEEN_MS));
    let line = osfr_tools::chat::string_say(PUMPKIN_PRINCE, PRINCE_LINE);
    let replies = table.send(0, &npc(8, PUMPKIN_PRINCE, None), 3_000);
    assert!(replies.contains(&line), "the figure says its line: {replies:?}");
}

/// rc-0136 F4 with F3's display shop: the Striped and Armored T-Rex displays carry their rides'
/// own name ids (5570, 6403), so a click takes F3's Station Cash path and opens the window that
/// sells that ride (76853, 76859); the Legacy ids they had matched no Marketplace item.
#[test]
fn the_t_rex_displays_open_their_station_cash_shop() {
    for (display, at, ride) in [
        (100_000_004_661_u64, [-908.5041_f32, -34.22184, -380.331], 76_853_i32),
        (100_000_004_662, [-894.3927, -33.65656, -385.3986], 76_859),
    ] {
        let near = [at[0] + 2.0, at[1], at[2]];
        let Some(mut table) = table("f4-trex", near) else {
            return;
        };
        let replies = table.send(0, &npc(8, display, None), 2_000);
        let window = replies
            .iter()
            .find(|reply| reply.starts_with(&[66, 0, 42, 0]))
            .unwrap_or_else(|| panic!("{display} opens the Station Cash window: {replies:?}"));
        let list = osfr_tools::npc_interaction::decode_merchant_list_66_42(window).unwrap();
        assert!(
            (list.group.entries.iter()).any(|row| row.first_item_id as i32 == ride),
            "{display} sells ride {ride}"
        );
    }
}
