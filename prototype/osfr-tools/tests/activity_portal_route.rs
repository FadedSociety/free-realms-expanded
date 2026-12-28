//! W150 patch proof: the `gameplay.rs` wiring of `activity_portal`. Drop this file in as
//! `tests/activity_portal_route.rs` AFTER `apply_gameplay_patch.py` is applied; before the patch
//! the Refresh/Play/world-entry assertions fail (family 167 is ignored).
//!
//! It drives the real `Gameplay` as an ordinary player (no dev tools, role Player) with raw inner
//! packets. Needs the private opening content like `tests/warpstone_gameplay.rs`
//! (`OSFR_ACTIVITY_CONTENT` overrides the default directory).
use osfr_tools::{
    account_store::AccountRole,
    card_game,
    character_store::CharacterState,
    chat,
    gameplay::{Gameplay, Outcome},
};
use std::{fs, path::PathBuf};

#[path = "common/content_copy.rs"]
#[allow(dead_code)] // this suite copies, links and overlays; not every helper is used
mod content_copy;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/fishing_packets.rs"]
mod fishing_packets;
#[path = "support/scratch.rs"]
mod scratch;
use field_battle_fixture::{battles, decode_list};

const LAKESHORE: [f32; 3] = [-733.952, 9.09, 945.973];
const BATTLE: u32 = 96;
/// Brawler, the combat job the opening gives every player.
const COMBAT_JOB: i32 = 43;

/// The opening reference, with the release item table beside it as a release ships one: the
/// reference's own `inventory.json` lacks one of the Brawler's battle-96 prizes, and the card and
/// the prize preflight read the player's job's wheel (rc-0137).
fn content() -> PathBuf {
    if let Some(dir) = std::env::var_os("OSFR_ACTIVITY_CONTENT") {
        return PathBuf::from(dir);
    }
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    (DIR.get_or_init(|| content_copy::opening_with_release_items("activity-portal-route-content")))
        .clone()
}

fn character() -> CharacterState {
    CharacterState {
        guid: 1,
        zone_id: 0,
        position: LAKESHORE,
        rotation: [0.0, 0.0, 1.0],
    }
}

/// An ordinary player: no dev tools, default role.
fn game() -> Gameplay {
    Gameplay::load(&content(), None).unwrap()
}

fn play(activity: u32) -> Vec<u8> {
    let mut inner = vec![167, 0, 1, 2];
    inner.extend(activity.to_le_bytes());
    inner.extend(0u32.to_le_bytes());
    inner
}

const REFRESH: [u8; 4] = [167, 0, 1, 4];

/// The class window's ordinary request (26/13), as an ordinary player sends it.
fn switch_to_combat(game: &mut Gameplay) {
    let mut inner = vec![26, 0, 13, 0];
    inner.extend(COMBAT_JOB.to_le_bytes());
    let out = game.handle_in_world(&inner, &character(), 600).unwrap();
    assert!(out.changed, "class switch accepted");
}

fn lists(out: &Outcome) -> Vec<&Vec<u8>> {
    out.replies
        .iter()
        .filter(|reply| reply.starts_with(&[167, 0, 1, 1]))
        .collect()
}

/// Every row of every 167/1/1 (L095: the world list, then the minigame list).
fn all_rows(out: &Outcome) -> Vec<field_battle_fixture::PortalRow> {
    lists(out)
        .into_iter()
        .flat_map(|list| decode_list(list))
        .collect()
}

/// CanPlayerJoin of the field battle's own row in the world list.
fn battle_can_join(list: &[u8]) -> bool {
    let rows = decode_list(list);
    rows.iter().find(|row| row.id == BATTLE).unwrap().can_join
}

fn chat_text(out: &Outcome) -> String {
    out.replies
        .iter()
        .filter(|reply| reply.starts_with(&[15, 0, 3, 0]))
        .map(|reply| {
            let length = u32::from_le_bytes(reply[4..8].try_into().unwrap()) as usize;
            String::from_utf8_lossy(&reply[8..8 + length]).into_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn world_entry_and_refresh_publish_the_same_populated_list() {
    let mut game = game();
    let entry = game.initialize_world(&character(), 500).unwrap();
    let published = lists(&entry);
    assert_eq!(
        published.len(),
        2,
        "L095: the world list and the minigame list"
    );
    assert!(
        !battle_can_join(published[0]),
        "a non-combat job cannot join"
    );

    let refreshed = game.handle_in_world(&REFRESH, &character(), 1_000).unwrap();
    assert_eq!(lists(&refreshed), published, "refresh re-sends the list");
    assert!(!refreshed.changed && refreshed.zoning.is_none());

    // The client asks again after a class change (009392c0); the answer now says Join.
    switch_to_combat(&mut game);
    let after = game.handle_in_world(&REFRESH, &character(), 1_500).unwrap();
    assert!(battle_can_join(lists(&after)[0]));
}

/// T399/L095: Games > Battles opens the finder on `Activities.Category10` (client
/// `ActivityCategories.txt` row 10, "Battles"), and the client files each row under its
/// Category dword (`00cea720`). Every shipped battle is listed once: as the live Battles row with
/// its name when there is one, otherwise by its own id under the hidden category 99 the live
/// server gave its field battles. A combat job gets PLAY! for every battle without a level floor.
#[test]
fn world_entry_lists_every_battle_once() {
    const BATTLES_CATEGORY: u32 = 10;
    const HIDDEN: u32 = 99;
    let mut game = game();
    let entry = game.initialize_world(&character(), 500).unwrap();
    let rows = decode_list(lists(&entry)[0]);
    switch_to_combat(&mut game);
    let refreshed =
        decode_list(lists(&game.handle_in_world(&REFRESH, &character(), 1_000).unwrap())[0]);
    let file = battles();
    let shipped = file["battles"].as_array().unwrap();
    assert!(!shipped.is_empty());
    for battle in shipped {
        let id = battle["id"].as_u64().unwrap() as u32;
        let field = |name: &str| battle[name].as_i64().unwrap_or(0);
        let named = |row: &&field_battle_fixture::PortalRow| {
            row.category == BATTLES_CATEGORY && i64::from(row.name) == field("title_id")
        };
        let live: Vec<_> = rows.iter().filter(named).collect();
        let own: Vec<_> = rows.iter().filter(|row| row.id == id).collect();
        let row = match (live.as_slice(), own.as_slice()) {
            ([row], []) => row,
            ([], [row]) => {
                assert_eq!(row.category, HIDDEN, "battle {id} is hidden");
                assert_eq!(i64::from(row.name), field("title_id"), "battle {id} name");
                assert_eq!(
                    i64::from(row.icon),
                    field("icon_id").max(0),
                    "battle {id} icon"
                );
                row
            }
            _ => panic!("battle {id} is listed once"),
        };
        assert!(!row.can_join, "battle {id}: no PLAY! before a combat job");
        let after = refreshed.iter().find(|r| r.id == row.id).unwrap();
        if field("required_combat_level") == 0 {
            assert!(after.can_join, "battle {id}: PLAY! for a combat job");
        }
    }
}

#[test]
fn play_needs_a_combat_job_then_starts_the_battle_once() {
    let mut game = game();
    game.initialize_world(&character(), 500).unwrap();
    let wrong_job = game
        .handle_in_world(&play(BATTLE), &character(), 1_000)
        .unwrap();
    assert!(wrong_job.zoning.is_none());
    assert!(chat_text(&wrong_job).contains("combat job"));
    switch_to_combat(&mut game);

    let started = game
        .handle_in_world(&play(BATTLE), &character(), 2_000)
        .unwrap();
    assert!(started.zoning.is_some(), "Play zones into the arena");
    assert!(started.changed);

    let again = game
        .handle_in_world(&play(BATTLE), &character(), 3_000)
        .unwrap();
    assert!(again.zoning.is_none(), "a second Play cannot restart");
    assert!(chat_text(&again).contains("Finish what you are doing"));
}

fn preview_game() -> Gameplay {
    static ROOT: std::sync::LazyLock<PathBuf> = std::sync::LazyLock::new(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("battle-preview-{}", std::process::id()));
        content_copy::copy_release(&dir);
        dir
    });
    Gameplay::load(ROOT.as_path(), None).unwrap()
}

fn battle_preview() -> (Gameplay, CharacterState, Vec<u8>) {
    let mut game = preview_game();
    let file = battles();
    let marker = &field_battle_fixture::battle(&file, BATTLE)["spawner"];
    let mut player = character();
    player.position = field_battle_fixture::position(&marker["position"]);
    game.initialize_world(&player, 500).unwrap();
    let switch = field_battle_fixture::switch_job(COMBAT_JOB);
    game.handle_in_world(&switch, &player, 600).unwrap();
    let click = field_battle_fixture::interact(marker["guid"].as_u64().unwrap());
    (game, player, click)
}

fn preview_go(game: &mut Gameplay, player: &CharacterState, click: &[u8], now: u64) -> Vec<u8> {
    let before = game.state();
    let opened = game.handle_in_world(click, player, now).unwrap();
    assert!(!opened.changed && opened.zoning.is_none());
    assert_eq!(game.state(), before, "a preview grants no progress");
    let card = opened.replies.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
    field_battle_fixture::go(card)
}

#[test]
fn battle_preview_rejects_unrelated_controls_and_reenters_after_quit() {
    let (mut game, player, click) = battle_preview();
    let go = preview_go(&mut game, &player, &click, 700);
    let mut wrong = go.clone();
    wrong[4] ^= 1;
    let mut stale = go.clone();
    stale[8] ^= 1;
    let mut extra = go.clone();
    extra.push(0);
    for packet in [&go[..4], &go[..11], &go[..19], &extra, &wrong, &stale] {
        let refused = game.handle_in_world(packet, &player, 800).unwrap();
        assert!(refused.zoning.is_none() && !refused.changed);
    }
    let mut wrong_leave = wrong[..12].to_vec();
    wrong_leave[2] = 109;
    game.handle_in_world(&wrong_leave, &player, 900).unwrap();

    let zone = game.handle_in_world(&go, &player, 1_000).unwrap().zoning.unwrap();
    let arena = CharacterState { zone_id: zone.zone_id, position: zone.position, ..player.clone() };
    game.initialize_world(&arena, 1_100).unwrap();
    let active = game.state();
    let duplicate = game.handle_in_world(&go, &arena, 1_200).unwrap();
    assert!(duplicate.zoning.is_none() && !duplicate.changed);
    assert_eq!(game.state(), active);

    let mut leave = vec![41, 0, 109, 0, 0, 0, 0, 0];
    leave.extend(&go[8..12]);
    let quit = game.handle_in_world(&leave, &arena, 1_300).unwrap();
    let origin = quit.zoning.unwrap();
    assert_eq!((origin.zone_id, origin.position), (player.zone_id, player.position));
    // Leaving an unfinished run closes the hub and reports a loss, not a win.
    let end = quit.replies.iter().find(|p| p.starts_with(&[41, 0, 121, 0])).unwrap();
    assert_eq!(end[4..12], go[4..12]);
    let result = quit.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
    assert_eq!(result[15], 0);
    assert!(quit.replies.iter().any(|p| p.starts_with(&[39, 0, 19])));
    assert!(quit.granted_items.is_empty());
    game.initialize_world(&player, 1_400).unwrap();
    let fresh = preview_go(&mut game, &player, &click, 1_500);
    assert_ne!(fresh[8..12], go[8..12]);
    for packet in [&leave, &go] {
        let ignored = game.handle_in_world(packet, &player, 1_600).unwrap();
        assert!(ignored.zoning.is_none() && !ignored.changed);
    }
    assert!(game.handle_in_world(&fresh[..12], &player, 1_700).unwrap().zoning.is_some());
}

#[test]
fn battle_preview_cannot_outlive_a_session_or_start_over_another_offer() {
    let (mut game, player, click) = battle_preview();
    let go = preview_go(&mut game, &player, &click, 700);
    game.reset_session();
    assert!(game.handle_in_world(&go, &player, 800).unwrap().zoning.is_none());
    game.initialize_world(&player, 900).unwrap();
    let go = preview_go(&mut game, &player, &click, 920);
    game.initialize_world(&player, 940).unwrap();
    assert!(game.handle_in_world(&go, &player, 960).unwrap().zoning.is_none());
    let go = preview_go(&mut game, &player, &click, 1_000);
    let chess = game.handle_in_world(&play(515), &player, 1_100).unwrap();
    assert!(chess.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    let busy = game.handle_in_world(&go, &player, 1_200).unwrap();
    assert!(busy.zoning.is_none() && chat_text(&busy).contains("Finish what you are doing"));
    game.handle_in_world(&[26, 0, 42, 0], &player, 1_300).unwrap();
    assert!(game.handle_in_world(&go, &player, 1_400).unwrap().zoning.is_none());
    assert!(game.handle_in_world(&play(BATTLE), &player, 1_500).unwrap().zoning.is_some());
}

#[test]
fn busy_entrance_go_leaves_chess_playable_and_requires_a_new_card() {
    // An entrance and a roaming Hooligan both offer to switch a non-combat job on Go.
    for (guid, position) in [
        (100_003_000_070, [428.47, 71.53, 1840.53]),
        (131_000_102_004, [-1779.455, -28.88, 562.833]),
    ] {
        let mut game = preview_game();
        let player = CharacterState { position, ..character() };
        game.initialize_world(&player, 500).unwrap();
        let click = field_battle_fixture::interact(guid);
        let old = preview_go(&mut game, &player, &click, 600);
        let chess = game.handle_in_world(&play(515), &player, 700).unwrap();
        let offer = chess.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        let instance = i32::from_le_bytes(offer[3..7].try_into().unwrap());
        let control = |sub| [&[39, 0, sub][..], &offer[3..7], &[255; 8]].concat();
        let movie = |text| osfr_tools::chess::payload_packet(instance, text).unwrap();
        game.handle_in_world(&control(5), &player, 800).unwrap();
        game.handle_in_world(&movie("OnConnectMsg"), &player, 900).unwrap();
        game.handle_in_world(&movie("OnStartGameMsg\t0"), &player, 1_000).unwrap();

        let before = game.state();
        let busy = game.handle_in_world(&old, &player, 1_100).unwrap();
        assert!(!busy.changed && busy.zoning.is_none() && busy.scene_zoning.is_none());
        assert!(busy.granted_items.is_empty());
        assert!(!chat_text(&busy).is_empty());
        assert!(busy.replies.iter().all(|p| p.starts_with(&[15, 0, 3, 0])),
            "no hub termination, HUD unlock, result, removal or replacement card");
        assert_eq!(game.state(), before);
        let moved = game.handle_in_world(&movie("OnMoveMsg\t52\t36"), &player, 1_200).unwrap();
        assert!(moved.replies.iter().any(|p| p.starts_with(&[39, 0, 14])
            && p[19..].starts_with(b"OnChessEventMsg\t31\t")), "the same table accepted e2-e4");
        let quit = game.handle_in_world(&control(6), &player, 1_300).unwrap();
        assert!(quit.replies.iter().any(|p| p.starts_with(&[39, 0, 19]) && p[3..7] == offer[3..7]));

        assert!(game.handle_in_world(&old, &player, 1_400).unwrap().zoning.is_none());
        let fresh = preview_go(&mut game, &player, &click, 1_500);
        assert_ne!(fresh[8..12], old[8..12]);
        let stale_leave = [&[41, 0, 109, 0, 0, 0, 0, 0][..], &old[8..12]].concat();
        for stale in [&old, &stale_leave] {
            let ignored = game.handle_in_world(stale, &player, 1_600).unwrap();
            assert!(!ignored.changed && ignored.zoning.is_none());
        }
        let entered = game.handle_in_world(&fresh, &player, 1_700).unwrap();
        assert!(entered.zoning.is_some(), "{}", chat_text(&entered));
        let (_, run, _) = game.joinable_run().unwrap();
        assert_eq!(run.to_le_bytes(), fresh[8..12]);
    }
}

#[test]
fn forged_and_unlisted_ids_neither_zone_nor_change_anything() {
    let mut game = game();
    game.initialize_world(&character(), 500).unwrap();
    switch_to_combat(&mut game);
    // Canary: the listed id works on a fresh game, so the refusals below are the id's fault.
    let mut control = self::game();
    control.initialize_world(&character(), 500).unwrap();
    switch_to_combat(&mut control);
    assert!(
        control
            .handle_in_world(&play(BATTLE), &character(), 2_000)
            .unwrap()
            .zoning
            .is_some()
    );

    for id in [0, 1, BATTLE + 1, 9_999, 0x8000_0000, u32::MAX] {
        let out = game
            .handle_in_world(&play(id), &character(), 2_000)
            .unwrap();
        assert!(
            out.zoning.is_none() && out.scene_zoning.is_none(),
            "id {id}"
        );
        assert!(!out.changed, "id {id}");
        assert!(chat_text(&out).contains("not available"), "id {id}");
    }
    // L095: a listed live row nothing here runs (a harvesting row) is refused and changes nothing.
    let closed = game
        .handle_in_world(&play(411), &character(), 2_000)
        .unwrap();
    assert!(closed.zoning.is_none() && closed.scene_zoning.is_none() && !closed.changed);
    assert!(chat_text(&closed).contains("not open yet"));
    // Malformed Play is an error, not a start.
    assert!(
        game.handle_in_world(&[167, 0, 1, 2, 96, 0, 0, 0], &character(), 2_500)
            .is_err()
    );
    // And the real one still works afterwards: nothing above consumed or poisoned state.
    assert!(
        game.handle_in_world(&play(BATTLE), &character(), 3_000)
            .unwrap()
            .zoning
            .is_some()
    );
}

#[test]
fn play_is_refused_away_from_the_open_world() {
    let mut game = game();
    game.initialize_world(&character(), 500).unwrap();
    switch_to_combat(&mut game);
    let mut elsewhere = character();
    elsewhere.zone_id = 411;
    let out = game
        .handle_in_world(&play(BATTLE), &elsewhere, 2_000)
        .unwrap();
    assert!(out.zoning.is_none());
    assert!(chat_text(&out).contains("cannot start that activity here"));
}

#[test]
fn a_finished_battle_closes_and_play_works_again() {
    let mut game = game();
    game.initialize_world(&character(), 500).unwrap();
    switch_to_combat(&mut game);
    game.handle_in_world(&play(BATTLE), &character(), 2_000)
        .unwrap();
    // The fight itself is outside this proof: a developer win stands in for it, then the
    // ordinary end-screen Close (26/42) returns the player exactly like a real player's.
    game.initialize_world(&character(), 3_000).unwrap();
    game.set_dev_tools(true);
    game.set_role(AccountRole::Admin);
    game.handle_in_world(&chat::local_request("realm win"), &character(), 4_000)
        .unwrap();
    game.set_dev_tools(false);
    game.set_role(AccountRole::Player);
    let closed = game
        .handle_in_world(&[26, 0, 42, 0], &character(), 5_000)
        .unwrap();
    assert!(closed.zoning.is_some(), "Close returns to the open world");
    game.initialize_world(&character(), 6_000).unwrap();
    let again = game
        .handle_in_world(&play(BATTLE), &character(), 7_000)
        .unwrap();
    assert!(
        again.zoning.is_some(),
        "the portal works again after returning"
    );
}

/// T504: the card-game rows ride the same 167/1/1 as everything else: the lobby, the 14 decks and
/// the tutorial under Trading Card Game (category 11, client `ActivityCategories.txt` row 11)
/// and Treasure War under category 26 (row 26).
#[test]
fn world_entry_lists_the_card_game_rows() {
    const TRADING_CARD: u32 = 11;
    const TREASURE_WAR: u32 = 26;
    let mut game = game();
    let entry = game.initialize_world(&character(), 500).unwrap();
    let rows = all_rows(&entry);
    let mut expected: Vec<u32> = vec![7];
    expected.extend([
        490, 491, 492, 494, 495, 496, 497, 498, 499, 500, 502, 503, 504, 505,
    ]);
    expected.extend([1049, 1078]);
    for id in expected {
        let mut listed = rows.iter().filter(|row| row.id == id);
        let row = listed
            .next()
            .unwrap_or_else(|| panic!("card row {id} is listed"));
        assert!(listed.next().is_none(), "card row {id} is listed once");
        let category = if id == 1078 {
            TREASURE_WAR
        } else {
            TRADING_CARD
        };
        assert_eq!(row.category, category, "card row {id} category");
        // B4: PLAY! is Play's own gate: the duels are open, Treasure War is not.
        assert_eq!(row.can_join, id != 1078, "card row {id}");
    }
    // The field battle keeps its own (hidden) row beside them.
    assert_eq!(
        rows.iter().find(|row| row.id == BATTLE).unwrap().category,
        99
    );
}

fn card_ids() -> Vec<u32> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let cards = card_game::Content::load_optional(&dir).unwrap().unwrap();
    cards.rows().iter().map(|row| row.id).collect()
}

/// An ordinary player in the production-shaped gateway session.
fn player(fixture: &field_battle_fixture::Fixture, guid: u64) -> osfr_tools::gateway::Gateway {
    let mut gateway = fixture.gateway(LAKESHORE, guid);
    gateway.set_dev_tools(false);
    gateway.set_role(AccountRole::Player);
    gateway
}

fn only_chat(outcome: &osfr_tools::gateway::GatewayOutcome) -> String {
    assert_eq!(outcome.replies.len(), 1, "exactly one reply");
    assert!(!outcome.state_changed && !outcome.gameplay_changed && !outcome.began_zoning);
    field_battle_fixture::chat_text(outcome)
}

/// L935: the production-shaped fixture with the shipped card rows but no launch block. The shipped
/// file opens the card service since L935; this suite pins the closed answer, so the file is
/// overlaid in a private content copy.
fn closed_card_fixture() -> field_battle_fixture::Fixture {
    let mut fixture = field_battle_fixture::Fixture::new();
    let root = fixture.root.join("content");
    fs::create_dir_all(&root).unwrap();
    let mut cards: serde_json::Value = serde_json::from_slice(
        &fs::read(field_battle_fixture::content_dir().join("card_game.json")).unwrap(),
    )
    .unwrap();
    cards.as_object_mut().unwrap().remove("launch");
    fs::write(
        root.join("card_game.json"),
        serde_json::to_vec(&cards).unwrap(),
    )
    .unwrap();
    for entry in fs::read_dir(&fixture.content).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            content_copy::hard_link_or_copy(&entry.path(), &root.join(entry.file_name()));
        }
    }
    content_copy::copy_missing(&field_battle_fixture::content_dir(), &root);
    fixture.content = root;
    fixture
}

#[test]
fn playing_a_card_row_says_unavailable_and_changes_nothing() {
    use field_battle_fixture::{portal_play, send};
    let fixture = closed_card_fixture();
    let mut gateway = player(&fixture, 5_041);
    let before = gateway.snapshot();
    let before_json = serde_json::to_vec(&before.gameplay).unwrap();
    for (n, id) in [1049, 490, 7, 1078, 490].into_iter().enumerate() {
        let out = send(&mut gateway, &portal_play(id), 1_000 + 10_000 * n as u64);
        let text = only_chat(&out);
        if id == 1078 {
            assert_eq!(text, "Treasure War is not open yet.");
        } else {
            assert!(
                text.contains("Trading Card Game is currently unavailable"),
                "{text}"
            );
        }
        assert_eq!(gateway.snapshot(), before, "row {id} left the save alone");
        assert_eq!(
            serde_json::to_vec(&gateway.snapshot().gameplay).unwrap(),
            before_json
        );
    }

    // An unlisted id is refused first, whatever the player is doing.
    let unknown = send(&mut gateway, &portal_play(9_999), 90_000);
    assert!(only_chat(&unknown).contains("not available"));

    // A busy player gets the Busy refusal before the card one (the gateway drops packets while
    // the arena loads, so this phase drives `Gameplay` directly); the unlisted id still wins.
    let mut game = self::game();
    game.initialize_world(&character(), 500).unwrap();
    switch_to_combat(&mut game);
    let started = game
        .handle_in_world(&play(BATTLE), &character(), 2_000)
        .unwrap();
    assert!(
        started.zoning.is_some(),
        "the battle row works on this content"
    );
    for id in card_ids() {
        let busy = game
            .handle_in_world(&play(id), &character(), 3_000)
            .unwrap();
        assert!(
            chat_text(&busy).contains("Finish what you are doing"),
            "row {id}"
        );
        assert!(busy.zoning.is_none() && !busy.changed, "row {id}");
    }
    let still_unknown = game
        .handle_in_world(&play(9_999), &character(), 4_000)
        .unwrap();
    assert!(chat_text(&still_unknown).contains("not available"));
}

/// The catalogue is assembled by one function: after `realm reload battles` the lists still hold the
/// chess, soccer and card rows (the old reload dropped soccer); L095: chess and soccer under their
/// live ids (chess 515, soccer 72/73/18).
#[test]
fn reload_battles_keeps_chess_soccer_and_card_rows() {
    use field_battle_fixture::{chat_text, send};
    let fixture = field_battle_fixture::Fixture::new();
    let (mut gateway, loaded) = fixture.session(LAKESHORE, 5_042);
    let listed = |out: &osfr_tools::gateway::GatewayOutcome| {
        let packets: Vec<&[u8]> = out
            .replies
            .iter()
            .map(|r| field_battle_fixture::unframe(r))
            .filter(|r| r.starts_with(&[167, 0, 1, 1]))
            .collect();
        assert_eq!(packets.len(), 2);
        (packets.into_iter().flat_map(decode_list))
            .map(|row| (row.id, row.category))
            .collect::<Vec<_>>()
    };
    let at_startup = listed(&loaded);
    for id in card_ids().into_iter().chain([515, 72, 73, 18, 511, 195]) {
        assert!(at_startup.iter().any(|row| row.0 == id), "{id} at startup");
    }
    let reloaded = send(
        &mut gateway,
        &chat::local_request("realm reload battles"),
        1_000,
    );
    assert!(
        chat_text(&reloaded).contains("battles"),
        "{}",
        chat_text(&reloaded)
    );
    let refreshed = send(&mut gateway, &REFRESH, 20_000);
    assert_eq!(
        listed(&refreshed),
        at_startup,
        "reload publishes the startup list"
    );
}

mod release_matrix {
    use super::*;
    use field_battle_fixture::{go, i32_at, read_json, switch_job};
    use fishing_packets::lifecycle;
    use osfr_tools::{
        activity_portal::{LiveRow, load_live},
        inventory::Inventory,
        profiles::load_curves,
        recipes::RecipeCatalog,
    };
    use serde_json::Value;
    use std::{collections::BTreeMap, path::Path};

    // Client 00be63e0 / 00cea720: a replacement list per tunnel, then a strip per category.
    // The shared decoder checks the variable-length rows, including the hidden field battles.
    fn menu(out: &Outcome, live: &[LiveRow]) -> BTreeMap<u32, bool> {
        let packets = lists(out);
        assert_eq!(packets.len(), 2);
        let mut expected_rows: BTreeMap<_, _> = live.iter().map(|row| (row.id, row)).collect();
        let mut joins = BTreeMap::new();
        for (entry, packet) in [1, 2].into_iter().zip(packets) {
            assert_eq!(i32_at(packet, 4), entry);
            let mut offset = 12;
            for row in decode_list(packet) {
                if row.category == 99 {
                    continue; // The server-only field rows follow the live rows.
                }
                let id = row.id;
                let expected = expected_rows
                    .remove(&id)
                    .unwrap_or_else(|| panic!("unknown or repeated activity {id} in Games"));
                assert_eq!(expected.entry_type, entry as u32, "tunnel for {id}");
                assert_eq!(row.category, expected.category, "tile for {id}");
                assert_eq!(row.name, expected.name_id, "name for {id}");
                assert_eq!(row.title, expected.display_name_id, "title for {id}");
                assert_eq!(row.icon, expected.image_set_id, "icon for {id}");
                assert_eq!(
                    row.description, expected.display_description_id,
                    "detail for {id}"
                );
                assert_eq!(row.difficulty, expected.difficulty, "difficulty for {id}");
                // No featured windows. TutorialActivityId follows their count and ContentId
                // follows both length-prefixed art filenames and Difficulty.
                let end = offset + 78 + expected.detail_image.len() + expected.thumbnail_image.len();
                assert_eq!(i32_at(packet, offset + 36), entry, "entry for {id}");
                assert_eq!(
                    i32_at(packet, offset + 49) as u32,
                    expected.tutorial_activity_id,
                    "tutorial for {id}"
                );
                assert_eq!(
                    i32_at(packet, end - 12) as u32,
                    expected.content_id,
                    "content for {id}"
                );
                offset = end;
                joins.insert(id, row.can_join);
            }
        }
        assert!(expected_rows.is_empty(), "missing rows: {:?}", expected_rows.keys());
        for row in live.iter().filter(|r| r.tutorial_activity_id != 0) {
            assert!(joins.contains_key(&row.tutorial_activity_id), "missing tutorial for {}", row.id);
        }
        joins
    }

    // Build one eligible save. Each Play gets its own session clone, so a single craft's
    // ingredients suffice and no preceding match, job switch, or reward can affect another row.
    fn trained(root: &Path, fresh: &Gameplay, player: &CharacterState) -> Gameplay {
        let mut save = fresh.state();
        let jobs = save.profiles.as_mut().unwrap();
        let curves = load_curves(root).unwrap();
        for job in [COMBAT_JOB, 4, 14, 16, 45, 48] {
            jobs.unlocked.insert(job);
            jobs.experience.insert(job, curves[&job].xp_for(20));
        }
        let mut ingredients = BTreeMap::new();
        for recipe in RecipeCatalog::load_runtime(root).unwrap().records {
            if let (Some(id), Some(_)) = (recipe.recipe_id, recipe.minigame_id) {
                save.learned_recipes.insert(id);
                for item in recipe.ingredients {
                    let count = ingredients.entry(item.definition_id).or_insert(0);
                    *count = (*count).max(item.count);
                }
            }
        }
        let mut bag = Inventory::load(root, Some(save.inventory)).unwrap();
        bag.grant_bundle(0, &ingredients.into_iter().collect::<Vec<_>>()).unwrap();
        save.inventory = bag.state().clone();
        let mut game = Gameplay::load(root, Some(save)).unwrap();
        game.initialize_world(player, 500).unwrap();
        game.handle_in_world(&switch_job(COMBAT_JOB), player, 600).unwrap();
        assert_eq!(game.active_profile(), Some(COMBAT_JOB));
        game
    }

    fn packet<'a>(out: &'a Outcome, head: &[u8], id: u32) -> &'a [u8] {
        let mut matches = out.replies.iter().filter(|p| p.starts_with(head));
        let reply = matches.next().unwrap_or_else(|| {
            panic!("activity {id}: missing {head:?}; {}", chat_text(out))
        });
        assert!(matches.next().is_none(), "activity {id}: repeated {head:?}");
        reply
    }

    fn refused(fresh: &Gameplay, player: &CharacterState, row: &LiveRow) {
        let id = row.id;
        let mut game = fresh.clone();
        let out = game.handle_in_world(&play(id), player, 1_000).unwrap();
        assert!(!out.changed && out.zoning.is_none() && out.scene_zoning.is_none(), "{id}");
        assert_eq!(game.state(), fresh.state(), "refused Play changed save for {id}");
        match row.category {
            10 => assert!(chat_text(&out).contains("Switch to a combat job"), "{id}"),
            16 => assert!(chat_text(&out).contains("without a car"), "{id}"),
            26 => assert!(chat_text(&out).contains("Treasure War is not open yet.")),
            // 147/2 JoinFailedYouAreMissingProfile (client CodeStringMappings.txt).
            _ => assert_eq!(&packet(&out, &[147, 0, 2], id)[3..], &116_214u32.to_le_bytes(), "{id}"),
        }
    }

    fn arrive(player: &CharacterState, game: &Gameplay) -> CharacterState {
        let zone = game.current_zone().unwrap();
        CharacterState {
            guid: player.guid,
            zone_id: zone.zone_id,
            position: zone.position,
            rotation: zone.rotation,
        }
    }

    // The client reads a count and bundle ids: inline on vehicle cards, in 39/44 otherwise.
    const BOTH_SCROLLS: [u8; 12] = [2, 0, 0, 0, 78, 0, 0, 0, 81, 0, 0, 0];

    // The garage waits for Go before zoning. Karts instead register on Ready, before Loaded;
    // their 41/108 carries the player GUID (not the battle card's trailing zero).
    fn drive(game: &mut Gameplay, player: &CharacterState, row: &LiveRow, mut out: Outcome, karts: &Value) {
        let id = row.id;
        game.dress_offers(&mut out.replies, 0, <[u8]>::to_vec, false);
        let details = packet(&out, &[41, 0, 114, 0], id);
        assert!(details.ends_with(&BOTH_SCROLLS), "vehicle Buy panel for {id}");
        let mut start = go(details);
        start[12..20].copy_from_slice(&player.guid.to_le_bytes());
        if row.entry_type == 1 {
            assert!(out.scene_zoning.is_none());
            assert_eq!(&packet(&out, &[41, 0, 107, 0], id)[4..12], &details[4..12]);
            let entered = game.handle_in_world(&start, player, 1_100).unwrap();
            assert_eq!(entered.scene_zoning.as_ref().unwrap().scene, "sg_racing_garage");
            assert_eq!(&packet(&entered, &[41, 0, 2, 0], id)[4..12], &details[4..12]);
            return;
        }
        let kart = karts["rows"].as_array().unwrap().iter()
            .find(|k| k["game_id"] == row.content_id).unwrap();
        assert_eq!(out.scene_zoning.as_ref().unwrap().scene, kart["track"].as_str().unwrap(), "{id}");
        let before_ads = details.len() - BOTH_SCROLLS.len();
        assert_eq!(i32_at(details, before_ads - 19) as u32, row.content_id, "{id}");
        let active = game.state().kart_entry.unwrap().active.unwrap();
        assert_eq!(active.row, Some(row.content_id), "{id}");
        let driver = arrive(player, game);
        let ready = game.kart_ready_stream().unwrap().unwrap();
        assert!(ready.iter().any(|p| p.starts_with(&[41, 0, 2, 0]) && p[4..12] == details[4..12]));
        let mut register = vec![33, 0, 9, 0];
        register.extend(player.guid.to_le_bytes());
        register.extend([0; 8]);
        let grid = game.handle_in_world(&register, &driver, 1_100).unwrap();
        packet(&grid, &[33, 0, 34, 0], id);
        assert!(grid.replies.iter().any(|p| p.starts_with(&[33, 0, 11, 0])), "{id}");
        let loaded = game.initialize_world(&driver, 1_200).unwrap();
        assert_eq!(&packet(&loaded, &[41, 0, 107, 0], id)[4..12], &details[4..12]);
        let started = game.handle_in_world(&start, &driver, 1_300).unwrap();
        assert_eq!(&packet(&started, &[39, 0, 17], id)[3..7], &details[4..8]);
        if let Some(script) = kart["client_script"].as_str() {
            assert!(!grid.replies.iter().any(|p| p.starts_with(&[47, 0, 7])));
            let launch = packet(&started, &[47, 0, 7], id);
            assert_eq!(&launch[7..7 + script.len()], script.as_bytes(), "{id}");
        }
    }

    fn start_offer(game: &mut Gameplay, player: &CharacterState, id: u32, expected: u32, mut out: Outcome, card: bool) {
        game.dress_offers(&mut out.replies, 0, <[u8]>::to_vec, false);
        let offer = packet(&out, &[39, 0, 16], id);
        let ad = packet(&out, &[39, 0, 44], id);
        assert_eq!(&ad[3..15], &offer[3..15], "Buy panel attached to wrong offer for {id}");
        assert_eq!(&ad[19..], &BOTH_SCROLLS, "Buy panel for {id}");
        let instance = i32_at(offer, 3);
        assert_eq!(i32_at(offer, 11) as u32, expected, "39/16 for {id}");
        if card {
            // The type-16 client's Start button is enabled by the ticket, not the offer.
            let ticket = game.handle_in_world(&lifecycle(37, instance), player, 1_300).unwrap();
            assert_eq!(&packet(&ticket, &[39, 0, 40], id)[3..15], &offer[3..15]);
        }
        let started = game.handle_in_world(&lifecycle(5, instance), player, 1_400).unwrap();
        assert_eq!(&packet(&started, &[39, 0, 17], id)[3..15], &offer[3..15], "Go for {id}");
    }

    #[test]
    fn release_games_window_routes_every_live_play() {
        let scratch = scratch::Scratch::new("games-matrix");
        let root = scratch.path();
        content_copy::copy_release(root);
        let player = Gameplay::initial_character(root, CharacterState { guid: 7_105, ..character() }).unwrap();
        let live = load_live(root).unwrap();
        let mut tiles: Vec<_> = live.iter().map(|r| r.category).collect();
        tiles.sort_unstable();
        tiles.dedup();
        assert_eq!(tiles, [10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 26]);
        let doors = read_json(&root.join("entrances.json"));
        let soccer = read_json(&root.join("soccer.json"));
        let ships = read_json(&root.join("ship_combat.json"));
        let karts = read_json(&root.join("kart_rows.json"));
        let mail = read_json(&root.join("mail_sorting.json"));
        let mut fresh = Gameplay::load(root, None).unwrap();
        let entry = fresh.initialize_world(&player, 500).unwrap();
        let initial = menu(&entry, &live);
        let mut eligible = trained(root, &fresh, &player);
        let refreshed = eligible.handle_in_world(&REFRESH, &player, 900).unwrap();
        let unlocked = menu(&refreshed, &live);
        let treasure = live.iter().find(|r| r.id == 1078).unwrap();
        assert_eq!((treasure.category, treasure.content_id), (26, 727));
        assert!(live.iter().any(|r| (r.id, r.category, r.content_id) == (1048, 16, 277)));

        for row in &live {
            let id = row.id;
            let postman = row.category == 18 && (mail["game_id"] == row.content_id
                || mail["games"].as_array().unwrap().iter().any(|g| g["game_id"] == row.content_id));
            let locked = matches!(row.category, 10 | 12 | 14 | 15 | 19 | 21 | 26)
                || postman || (row.category == 16 && row.entry_type == 1);
            assert_eq!(initial[&id], !locked, "new player: tile {} row {id}", row.category);
            assert_eq!(unlocked[&id], row.category != 26, "trained player: tile {} row {id}", row.category);
            if locked {
                refused(&fresh, &player, row);
            }
            if row.category == 26 {
                continue; // The shipping refusal above and the private open fixture below.
            }
            let mut game = if locked { eligible.clone() } else { fresh.clone() };
            let played = game.handle_in_world(&play(id), &player, 1_000)
                .unwrap_or_else(|err| panic!("Play {id}: {err}"));
            match row.category {
                10 => {
                    // Play goes straight to the fight behind the named door, not the field
                    // battle it might count as. There is no extra Go on this path.
                    let door = doors["entrances"].as_array().unwrap().iter()
                        .find(|d| d["kind"] == "door" && d["name_id"] == row.name_id).unwrap();
                    let zone = played.zoning.as_ref().unwrap_or_else(|| panic!("battle {id}: {}", chat_text(&played)));
                    assert_eq!(door["scene"], zone.name, "arena for {id}");
                    let active = game.state().encounter.unwrap().active.unwrap();
                    assert_eq!(door["fight"], active.encounter_id, "fight for {id}");
                    assert_eq!(active.return_location, player, "return for {id}");
                }
                16 if row.entry_type == 1 || karts["rows"].as_array().unwrap().iter()
                    .any(|k| k["game_id"] == row.content_id) =>
                {
                    drive(&mut game, &player, row, played, &karts);
                }
                13 | 16 | 20 | 22 => {
                    let scene = &played.scene_zoning.as_ref()
                        .unwrap_or_else(|| panic!("scene {id}: {}", chat_text(&played))).scene;
                    let expected = match row.category {
                        // Standalone Gameplay plays a solo map; the World owns the queue.
                        20 => ships["arenas"].as_array().unwrap().iter().find(|a| a["scene"] == *scene)
                            .unwrap()["minigame_id"].as_u64().unwrap() as u32,
                        // Live soccer ContentIds are not the service's match ids.
                        22 => soccer["games"].as_array().unwrap().iter().find(|s| s["name_id"] == row.name_id)
                            .unwrap()["id"].as_u64().unwrap() as u32,
                        _ => row.content_id,
                    };
                    let visitor = arrive(&player, &game);
                    let loaded = game.initialize_world(&visitor, 1_200).unwrap();
                    start_offer(&mut game, &visitor, id, expected, loaded, false);
                }
                11 | 12 | 14 | 15 | 17 | 18 | 19 | 21 | 23 | 24 => {
                    start_offer(&mut game, &player, id, row.content_id, played, row.category == 11);
                }
                other => panic!("unmapped Games tile {other}, activity {id}"),
            }
        }

        // Open only the disposable release copy, after both shipping menus and refusal.
        let path = root.join("treasure_war.json");
        let mut config = read_json(&path);
        config["open"] = Value::Bool(true);
        fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
        let mut qa = Gameplay::load(root, None).unwrap();
        let entry = qa.initialize_world(&player, 500).unwrap();
        assert!(menu(&entry, &live)[&treasure.id]);
        let offered = qa.handle_in_world(&play(treasure.id), &player, 1_000).unwrap();
        start_offer(&mut qa, &player, treasure.id, treasure.content_id, offered, false);
    }
}
