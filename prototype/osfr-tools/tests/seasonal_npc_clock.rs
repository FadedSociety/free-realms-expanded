//! T775: seasonal event NPCs follow their `client_areas.json` season instead of spawning all
//! year. The shipped `npc_spawns_extra.json` tags the Legacy event block: the Super Spooktacular
//! Pumpkin Prince and its ghosts (Halloween), the Snow Days presents and Snowman Invaders, and
//! the Festival of Hearts critters. Cakenstein follows Birthday Bash. Every view judges the
//! tag at the wall clock with the same `ClientAreas::is_season_active` predicate the world-event
//! scheduler uses for the Halloween dance-off (`world_events/schedule.rs`), so a season boundary
//! adds/removes the actors through the ordinary 35/2 AddNpc and 35/3 removal diff.
//!
//! Wire: AddNpc body [35,0,2,0], reader `0x00921a10`; removal [35,0,3,0], submode 1, guid at
//! offset 6, readers `0x008d69f0` / `0x008d6a60` (`restoration/piece_056.rs`). The client has no
//! season field, so the gate is server content only.
//!
//! No test reads today's date: every clock below is fixed.
#[path = "support/json.rs"]
mod json;
#[path = "support/npc_visibility.rs"]
mod npc_visibility;

use npc_visibility::{content_dir, seen_from};
use osfr_tools::{client_areas::ClientAreas, startup_world::parse_add_npc, world::NpcVisibility};
use serde_json::json;
use std::collections::BTreeSet;

/// 2026-10-31 12:00 UTC: inside Halloween (9/20 to 11/11) and no other shipped season.
const HALLOWEEN_MS: u64 = 1_793_448_000_000;
/// 2026-11-13 00:00 UTC: the first minute after Halloween's last day.
const HALLOWEEN_OVER_MS: u64 = 1_794_528_000_000;
/// 2026-12-20 12:00 UTC: inside Snow Days (12/1 to 1/14).
const SNOW_DAYS_MS: u64 = 1_797_768_000_000;
/// 2026-02-14 12:00 UTC: inside the Festival of Hearts (2/1 to 3/31).
const FESTIVAL_MS: u64 = 1_771_070_400_000;
/// 2026-05-01 12:00 UTC: inside the Birthday Bash (4/28 to 5/24).
const BIRTHDAY_MS: u64 = 1_777_636_800_000;
/// 2026-01-15 12:00 UTC: after Snow Days ends and before the Festival of Hearts.
const NO_SEASON_MS: u64 = 1_768_478_400_000;
/// 2026-02-28 12:00 and 2026-03-01 12:00 UTC: the synthetic area-less Quiet season (3/1-3/2).
const QUIET_OFF_MS: u64 = 1_772_280_000_000;
const QUIET_ON_MS: u64 = 1_772_366_400_000;
const QUIET_GUID: u64 = 900_000_000_001;
const QUIET_KEY: u64 = 775_001;

/// The Pumpkin Prince (Blackspore, Super Spooktacular) and its two ghosts.
const PUMPKINS: [u64; 3] = [100_000_031_334, 100_000_031_480, 100_000_031_482];
const PUMPKINS_AT: [f32; 3] = [-2393.0, -33.08, 1155.0];
/// The winter-holiday tree presents and the two Snowman Invaders in Snowhill.
const SNOW: [u64; 5] = [
    100_000_031_425,
    100_000_031_427,
    100_000_031_428,
    100_000_031_443,
    100_000_031_445,
];
const SNOW_AT: [f32; 3] = [190.0, 23.0, 385.0];
/// The five Festival of Hearts critters in Merry Vale.
const HEARTS: [u64; 5] = [
    100_000_031_455,
    100_000_031_456,
    100_000_031_457,
    100_000_031_459,
    100_000_031_460,
];
const HEARTS_AT: [f32; 3] = [-1122.0, -39.93, -407.5];

/// The Legacy event block and its event (EV: `live_event` keys replaced the season names); the
/// content gate below pins it. The other tagged rows are `tests/event_assets.rs`'s.
const SEASONAL: &[(u64, &str)] = &[
    // QF: Going Batty's bat stands only while its quest's event runs, as its giver Vladimir does.
    (9_500_001_077, "halloween"),
    (100_000_031_334, "halloween"),
    (100_000_031_425, "snow_days"),
    (100_000_031_427, "snow_days"),
    (100_000_031_428, "snow_days"),
    (100_000_031_443, "snow_days"),
    (100_000_031_445, "snow_days"),
    (100_000_031_455, "festival_of_hearts"),
    (100_000_031_456, "festival_of_hearts"),
    (100_000_031_457, "festival_of_hearts"),
    (100_000_031_459, "festival_of_hearts"),
    (100_000_031_460, "festival_of_hearts"),
    (100_000_031_480, "halloween"),
    (100_000_031_482, "halloween"),
];

/// EV: every drawn actor id (extra spawn guid or regional NPC id) that names `key`.
fn event_rows(key: &str) -> BTreeSet<u64> {
    let mut rows = Vec::new();
    rows.extend(json::read(&content_dir().join("npc_spawns_extra.json"))["records"].as_array().unwrap().clone());
    for entry in std::fs::read_dir(content_dir().join("npcs")).unwrap() {
        let path = entry.unwrap().path();
        rows.extend(json::read(&path)["records"].as_array().unwrap().clone());
    }
    (rows.iter())
        .filter(|row| row["live_event"].as_str() == Some(key))
        .filter_map(|row| row["spawn_guid"].as_u64().or_else(|| row["npc_id"].as_u64()))
        .collect()
}

/// The 35/2 AddNpc bodies in `packets`, as actor ids (reader 0x00921a10).
fn adds(packets: &[Vec<u8>]) -> BTreeSet<u64> {
    packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 2, 0]))
        .filter_map(|packet| parse_add_npc(packet).ok())
        .map(|npc| npc.actor_id)
        .collect()
}

/// The 35/3 removal bodies in `packets`, as actor ids (guid at offset 6).
fn removals(packets: &[Vec<u8>]) -> BTreeSet<u64> {
    packets
        .iter()
        .filter(|packet| packet.starts_with(&[35, 0, 3, 0]))
        .filter_map(|packet| Some(u64::from_le_bytes(packet.get(6..14)?.try_into().ok()?)))
        .collect()
}

/// The actors a fresh per-session view sends from `position`.
fn seen(visibility: &NpcVisibility, position: [f32; 3]) -> BTreeSet<u64> {
    seen_from(visibility, position)
        .into_iter()
        .map(|npc| npc.actor_id)
        .collect()
}

fn load(unix_ms: u64) -> NpcVisibility {
    NpcVisibility::load_in_season_at(&content_dir(), unix_ms).unwrap()
}

#[test]
fn the_gloam_camp_is_not_a_yearly_event_or_a_second_sunstone_party() {
    use osfr_tools::event_calendar::Mode;
    let mut table = load(1_783_036_800_000); // July, within the recorded 2012 date span.
    let camp = [100_000_090_031, 9_500_000_647, 100_000_090_065, 9_600_000_423, 9_600_000_424];
    let agents = [100_000_090_059, 100_000_090_060, 100_000_090_061];
    let sunstone = [485., 65., 1751.];
    let road = [-81., 13.5, 1128.];
    let hill = [-67., 41., 1116.];
    let merk = 9_500_000_690;
    let ordinary = seen(&table, sunstone);
    assert!(ordinary.contains(&merk));
    assert!(agents.iter().all(|id| !ordinary.contains(id)));
    assert!(camp.iter().all(|&id| table.model_of(id).is_none()));
    table.set_event_modes([("shrouded_gloam".into(), Mode::On)].into());
    let lower = seen(&table, road);
    let upper = seen(&table, hill);
    assert!(lower.contains(&camp[0]) && lower.contains(&camp[1]));
    assert!(camp[2..].iter().all(|id| upper.contains(id)));
    assert_eq!(table.content_key(camp[0]), Some(9_500_000_722));
    assert!(!lower.contains(&9_500_000_722), "Venomlord is Brienne’s title");
    let riders = seen(&table, sunstone);
    assert!(riders.contains(&merk));
    assert!(agents.iter().all(|id| riders.contains(id)));
    assert!(camp.iter().all(|id| !riders.contains(id)));
    assert!(table.model_of(100_000_090_066).is_none(), "no permanent potion prisoner");
    table.set_event_modes(Default::default());
    assert!(camp.iter().all(|&id| table.actor_position(id).is_none()));
    assert_eq!(table.content_key(camp[0]), None);
    let restored = seen(&table, sunstone);
    assert!(restored.contains(&merk));
    assert!(agents.iter().all(|id| !restored.contains(id)));
}
#[test]
fn sanctuary_event_hosts_follow_their_own_windows_and_leave_the_vault_intact() {
    const DAY: u64 = 86_400_000;
    const JAN_14: u64 = 1_768_392_000_000;
    const NOV_1: u64 = 1_793_534_400_000;
    const DEC_10: u64 = 1_796_904_000_000;
    let mut table = load(NOV_1);
    let vault = [-1305.71, -34.89, 308.66];
    let kara = table.actor_position(9_500_000_501).unwrap();
    assert!((kara[0] - vault[0]).hypot(kara[2] - vault[2]) < 6.0 && kara[1] < -34.0);
    for (when, treasure, heroes) in [
        (NOV_1 - DAY, false, false), (NOV_1, true, false), (DEC_10, true, false),
        (DEC_10 + DAY, false, false), (JAN_14 - DAY, false, false), (JAN_14, false, true),
    ] {
        table.set_season_clock(Some(when));
        let room = seen(&table, vault);
        assert!(room.contains(&9_500_000_492), "Gulsh stays in the vault");
        assert_eq!(room.contains(&9_500_000_501), treasure, "Kara at {when}");
        assert_eq!(seen(&table, [-1231.45, 5.42, 327.47]).contains(&9_500_000_537), treasure, "Jones at {when}");
        let junction = [-1286.0, -15.0, 312.0];
        let street = seen_from(&table, junction);
        let host = street.iter().find(|npc| npc.actor_id == 9_500_000_539);
        assert_eq!(host.is_some(), heroes, "Scrutinizer at {when}");
        if let Some(host) = host {
            let [x, y, z, _] = host.position;
            assert!((x - junction[0]).hypot(z - junction[2]) < 5.0 && (y - junction[1]).abs() < 0.5);
            assert_eq!(host.model_id, 4750);
        }
        let stone = [-1418.32, -27.0, 347.82];
        assert!(!seen_from(&table, stone).iter().any(|npc| {
            npc.model_id == 4750
                && (npc.position[0] - stone[0]).hypot(npc.position[2] - stone[2]) < 12.0
        }), "duplicate Scrutinizer beside the Sanctuary warpstone at {when}");
    }
}

#[test]
fn winter_party_band_arrives_on_the_stage_with_its_own_raised_kit() {
    let noon = 1_798_200_000_000;
    let at = [318.0, 29.82, 484.0];
    let mut stage = load(noon - 86_400_000);
    let band = BTreeSet::from([100_000_033_800, 100_000_033_801, 100_000_033_802]);
    let (ordinary, _) = stage.shared_view(0, at, &[], &BTreeSet::new()).unwrap();
    assert!(band.is_disjoint(&ordinary));
    for id in [100_000_031_513, 100_000_031_514, 100_000_032_246] {
        assert!(!ordinary.contains(&id), "concert dressing left on the everyday stage");
    }
    stage.set_season_clock(Some(noon));
    let (party, packets) = stage.shared_view(0, at, &[], &ordinary).unwrap();
    let actors: Vec<_> = packets.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap()).filter(|npc| band.contains(&npc.actor_id)).collect();
    assert_eq!(actors.len(), 3);
    assert_eq!(actors.iter().filter(|a| a.model_id == 1953).count(), 2);
    let drum = actors.iter().find(|a| a.model_id == 1952).unwrap();
    // Bottom vertex ring of the 4.008 m riser is 1.1082 m below its actor pivot.
    assert!((drum.position[1] - 1.1082 - 29.82).abs() < 0.02);
    for actor in &actors {
        assert_eq!((actor.animation_id, actor.is_interactable, actor.interact_range, actor.hide_nameplate),
            (2100, 0, 0, 1));
        let [x, y, z, _] = actor.position;
        assert!((x - 316.768).hypot(z - 483.093) > 2.0, "keep the microphone clear");
        if actor.model_id == 1953 {
            assert!((y - 29.82).abs() < 0.02);
            assert!((x - drum.position[0]).hypot(z - drum.position[2]) > 2.8);
        }
    }
    stage.set_season_clock(Some(noon + 86_400_000));
    let (after, packets) = stage.shared_view(0, at, &[], &party).unwrap();
    assert!(band.is_disjoint(&after));
    assert!(band.is_subset(&removals(&packets)));
}
#[test]
fn winter_party_cast_and_prompts_leave_together_while_snow_days_stays() {
    let noon = 1_798_200_000_000;
    let mut visibility = load(noon - 86_400_000);
    let at = [309.25, 27.30, 464.98];
    let cast = BTreeSet::from([9_500_000_774, 100_000_033_791, 100_000_033_792, 100_000_033_793,
        100_000_033_797, 100_000_033_798, 100_000_033_799]);
    let (before, _) = visibility.shared_view(0, at, &[], &BTreeSet::new()).unwrap();
    assert!(cast.is_disjoint(&before));
    assert!(before.contains(&100_000_033_778)); // seasonal lights
    visibility.set_season_clock(Some(noon));
    let (during, packets) = visibility.shared_view(0, at, &[], &before).unwrap();
    assert!(cast.is_subset(&adds(&packets)));
    for (guid, model) in cast.iter().zip([1963, 1954, 1955, 1956, 1957, 1958, 1959]) {
        assert_eq!(visibility.model_of(*guid), Some(model));
    }
    visibility.set_season_clock(Some(noon + 86_400_000));
    let (after, packets) = visibility.shared_view(0, at, &[], &during).unwrap();
    assert!(cast.is_subset(&removals(&packets)));
    assert!(cast.is_disjoint(&after));
    assert!(after.contains(&100_000_033_778));
    for id in cast { assert!(visibility.actor_name_at(id).is_none()); }
}
#[test]
fn the_shipped_rows_tag_every_event_npc_with_a_defined_season() {
    let doc = json::read(&content_dir().join("npc_spawns_extra.json"));
    let shipped: std::collections::BTreeMap<u64, String> = doc["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| {
            Some((
                row["spawn_guid"].as_u64()?,
                row["live_event"].as_str()?.to_owned(),
            ))
        })
        .collect();
    for &(guid, key) in SEASONAL {
        assert_eq!(
            shipped.get(&guid).map(String::as_str),
            Some(key),
            "the Legacy event block keeps its event; an untagged row spawns all year"
        );
    }
    assert!(doc["records"].as_array().unwrap().iter().all(|row| row.get("season").is_none()),
        "EV: no row reads the old season field");
    let areas = ClientAreas::load(&content_dir()).unwrap();
    for key in shipped.values() {
        assert!(areas.calendar().has_event(key), "{key} is not an event_calendar.json event");
    }
}

#[test]
fn outside_every_season_its_npcs_are_absent() {
    let visibility = load(NO_SEASON_MS);
    let seasonal: BTreeSet<u64> = SEASONAL.iter().map(|(guid, _)| *guid).collect();
    for at in [PUMPKINS_AT, SNOW_AT, HEARTS_AT] {
        assert!(
            seen(&visibility, at).is_disjoint(&seasonal),
            "a seasonal NPC is drawn at {at:?} outside every season"
        );
    }
}

#[test]
fn squee_has_one_fireworks_cart_with_or_without_birthday_bash() {
    let mut visibility = load(NO_SEASON_MS);
    let squee = visibility.actor_position(9_500_000_949).unwrap();
    for clock in [NO_SEASON_MS, BIRTHDAY_MS] {
        visibility.set_season_clock(Some(clock));
        let nearby = npc_visibility::shared_seen_from(&visibility, squee);
        let mut carts = nearby.iter().filter(|npc| {
            (matches!(npc.model_id, 315 | 1086) || npc.name_string_id == 398_657)
                && (npc.position[0] - squee[0]).hypot(npc.position[2] - squee[2]) < 5.0
        });
        let cart = carts.next().expect("Fireworks Cart beside Squee");
        assert_eq!(
            (cart.actor_id, cart.model_id, cart.name_string_id),
            (100_000_004_059, 1086, 398_657)
        );
        assert_eq!(visibility.content_key(cart.actor_id), Some(9_600_000_587));
        assert!(carts.next().is_none(), "duplicate cart at {clock}");
    }
}

/// Each group is drawn only at its own season's clock, never at another's.
#[test]
fn inside_its_season_its_npcs_appear_and_other_seasons_stay_off() {
    let groups: [(&str, &[u64], [f32; 3]); 4] = [
        ("Halloween", &PUMPKINS, PUMPKINS_AT),
        ("Snow Days", &SNOW, SNOW_AT),
        ("Festival of Hearts", &HEARTS, HEARTS_AT),
        ("Birthday Bash", &[CAKENSTEIN.0], CAKENSTEIN.1),
    ];
    for (clock, season) in [
        (HALLOWEEN_MS, "Halloween"),
        (SNOW_DAYS_MS, "Snow Days"),
        (FESTIVAL_MS, "Festival of Hearts"),
        (BIRTHDAY_MS, "Birthday Bash"),
    ] {
        let visibility = load(clock);
        for (name, guids, at) in groups {
            let got = seen(&visibility, at);
            let drawn = guids.iter().all(|guid| got.contains(guid));
            assert_eq!(
                drawn,
                name == season,
                "{name} at the {season} clock {clock}: brought {got:?}"
            );
        }
    }
}

/// The live transition: the same table re-diffs when the season ends and starts again, so a
/// nearby shared viewer gets the 35/3 removals (and later the 35/2 additions) with no reload.
#[test]
fn a_season_ending_removes_them_for_a_nearby_shared_viewer() {
    let mut visibility = load(HALLOWEEN_MS);
    let (wanted, packets) = visibility
        .shared_view(0, PUMPKINS_AT, &[], &BTreeSet::new())
        .unwrap();
    // EV: the prince and his ghosts, and every other Halloween row in view (the Sinking
    // Graveyard's Halloween people).
    let pumpkins: BTreeSet<u64> = wanted.intersection(&event_rows("halloween")).copied().collect();
    assert!(PUMPKINS.iter().all(|guid| pumpkins.contains(guid)), "the pumpkin rows are nearby");
    assert!(
        pumpkins.is_subset(&adds(&packets)),
        "the first view adds them"
    );
    assert_eq!(visibility.model_of(PUMPKINS[0]), Some(1702));
    assert!(visibility.actor_position(PUMPKINS[0]).is_some());

    visibility.set_season_clock(Some(HALLOWEEN_OVER_MS));
    let (after, packets) = visibility
        .shared_view(0, PUMPKINS_AT, &[], &wanted)
        .unwrap();
    let expected: BTreeSet<u64> = wanted.difference(&pumpkins).copied().collect();
    assert_eq!(
        after, expected,
        "only the seasonal rows leave; every untagged neighbour stays"
    );
    assert_eq!(
        removals(&packets),
        pumpkins,
        "the nearby viewer is told to remove exactly the seasonal actors"
    );
    assert!(adds(&packets).is_empty(), "{packets:?}");
    assert_eq!(visibility.model_of(PUMPKINS[0]), None);
    assert_eq!(visibility.actor_position(PUMPKINS[0]), None);

    // A client that connects after the season sees the same absence without a reload.
    let reconnected = load(HALLOWEEN_OVER_MS);
    assert!(seen(&reconnected, PUMPKINS_AT).is_disjoint(&pumpkins));

    // The next Halloween brings them back through the same table and the same diff.
    visibility.set_season_clock(Some(HALLOWEEN_MS));
    let (again, packets) = visibility.shared_view(0, PUMPKINS_AT, &[], &after).unwrap();
    assert!(pumpkins.is_subset(&again));
    assert_eq!(
        adds(&packets),
        pumpkins,
        "the returning season re-adds exactly them"
    );
}

/// A refused interaction: an out-of-season row keeps no reach and no content key, so the click
/// path cannot open its menu. The fixture has one season-tagged, content-keyed extra row.
#[test]
fn an_out_of_season_actor_has_no_position_model_or_content_key() {
    let dir = quiet_package("gate");
    let inside = NpcVisibility::load_in_season_at(&dir, QUIET_ON_MS).unwrap();
    assert_eq!(inside.model_of(QUIET_GUID), Some(7));
    assert_eq!(inside.content_key(QUIET_GUID), Some(QUIET_KEY));
    assert_eq!(inside.actor_position(QUIET_GUID), Some([1.0, 0.0, 1.0]));
    let wanted = BTreeSet::from([QUIET_GUID]);
    assert_eq!(
        inside.marker_targets(&wanted).collect::<Vec<_>>(),
        vec![(QUIET_GUID, QUIET_KEY, 0)],
        "a marker follows the same gate"
    );
    assert_eq!(inside.teleport_targets(0).len(), 1);
    assert_eq!(inside.model_actors().count(), 1);

    let outside = NpcVisibility::load_in_season_at(&dir, QUIET_OFF_MS).unwrap();
    assert_eq!(outside.model_of(QUIET_GUID), None);
    assert_eq!(
        outside.content_key(QUIET_GUID),
        None,
        "an out-of-season actor keeps no interaction"
    );
    assert_eq!(outside.actor_position(QUIET_GUID), None);
    assert!(outside.marker_targets(&wanted).next().is_none());
    assert!(outside.teleport_targets(0).is_empty());
    assert_eq!(outside.model_actors().count(), 0);
    // T552: ambient schedules are keyed by GUID and fixed at load, so the actor is
    // listed in season or not; each firing is gated by `model_of` above.
    for visibility in [&inside, &outside] {
        assert!(
            visibility
                .ambient_actors()
                .any(|actor| actor == (QUIET_GUID, 7, [1.0, 0.0, 1.0]))
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn quiet_package(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("osfr-t775-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("npcs")).unwrap();
    let write = |name: &str, value: serde_json::Value| {
        std::fs::write(dir.join(name), serde_json::to_vec(&value).unwrap()).unwrap();
    };
    write(
        "zones.json",
        json!({"records": [{"id": 1, "name": "open"}]}),
    );
    write(
        "npcs/anchor.json",
        json!({"records": [{"npc_id": 1, "position": [0.0, 0.0, 0.0]}]}),
    );
    write(
        "npc_spawns_extra.json",
        json!({"schema_version": 1, "records": [{
            "spawn_guid": QUIET_GUID, "model_id": 7, "position": [1.0, 0.0, 1.0],
            "live_event": "quiet", "content_key": QUIET_KEY,
        }]}),
    );
    write(
        "event_calendar.json",
        json!({"schema_version": 1, "source": "test", "events": [{"key": "quiet", "name": "Quiet",
            "season": "Quiet", "source": "test"}]}),
    );
    write(
        "client_areas.json",
        json!({
            "schema_version": 1,
            "switchable": {"area_ids": [], "source": "test"},
            "seasons": [{"name": "Quiet", "start_month": 3, "start_day": 1,
                "end_month": 3, "end_day": 2, "area_ids": [], "source": "test"}],
        }),
    );
    dir
}

/// rc-0136 F4: the event NPCs drawn from the regional tables follow their season too: the Snow
/// Days snowman by the Snowhill gifting tree (the owner's "random snowman mob npcs in the snow
/// hill city") and the Birthday Bash Cakenstein in Merry Vale. The event switch (`realm event`
/// and the panel's, `NpcVisibility::set_event_modes`) forces them either way.
const SNOWMAN: (u64, [f32; 3]) = (9_500_000_724, [234.6321, 24.93343, 399.1478]);
const CAKENSTEIN: (u64, [f32; 3]) = (9_500_000_373, [-1113.5, -40.0, -424.0]);

#[test]
fn regional_event_npcs_follow_their_season_and_the_event_switch() {
    let field = osfr_tools::world_events::snowfall::Snowfall::default();
    for (clock, snowman, cake) in [
        (HALLOWEEN_MS, false, false),
        (SNOW_DAYS_MS, false, false),
        (SNOW_DAYS_MS + 155_999, false, false),
        (SNOW_DAYS_MS + 156_000, true, false),
        (SNOW_DAYS_MS + 307_000, false, false),
        (BIRTHDAY_MS, false, true),
        (NO_SEASON_MS, false, false),
    ] {
        let mut visibility = load(clock);
        visibility.sample_snowfall(field.scene(0, clock));
        let shops = seen_from(&visibility, [-1262.0, -14.34, 383.0]);
        for guid in [100_000_033_375, 9_500_000_478, 9_500_000_456] {
            assert_eq!(
                shops.iter().filter(|npc| npc.actor_id == guid).count(),
                usize::from(clock == HALLOWEEN_MS),
                "Halloween shop actor {guid} at {clock}"
            );
        }
        if clock == HALLOWEEN_MS {
            let at = |guid| shops.iter().find(|npc| npc.actor_id == guid).unwrap().position;
            let witch = at(9_500_000_456);
            let yia = at(100_000_033_447);
            let ribbons = at(100_000_002_415);
            assert!(yia[2] < witch[2] && witch[2] < ribbons[2]);
            assert!(yia[0] < witch[0] && witch[0] < ribbons[0]);
        }
        let near_snowman = seen(&visibility, [196., 22.7, 368.36]);
        assert_eq!(near_snowman.contains(&SNOWMAN.0), snowman, "the snowman at {clock}");
        let near_cake = seen(&visibility, CAKENSTEIN.1);
        assert_eq!(near_cake.contains(&CAKENSTEIN.0), cake, "Cakenstein at {clock}");
    }
    use osfr_tools::event_calendar::Mode;
    let mut forced = load(HALLOWEEN_MS + 156_000);
    forced.sample_snowfall(field.scene(0, HALLOWEEN_MS + 156_000));
    forced.set_event_modes([("snow_days".to_owned(), Mode::On)].into());
    assert!(
        seen(&forced, [196., 22.7, 368.36]).contains(&SNOWMAN.0),
        "the event switch brings the snowman out of season"
    );
    let mut stopped = load(SNOW_DAYS_MS + 156_000);
    stopped.sample_snowfall(field.scene(0, SNOW_DAYS_MS + 156_000));
    stopped.set_event_modes([("snow_days".to_owned(), Mode::Off)].into());
    assert!(
        !seen(&stopped, [196., 22.7, 368.36]).contains(&SNOWMAN.0),
        "and takes it away in season"
    );
}
