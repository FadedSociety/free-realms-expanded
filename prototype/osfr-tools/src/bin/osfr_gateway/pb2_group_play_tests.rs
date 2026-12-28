//! PB2 group play through the shared gateway with three sessions and no sockets: the player
//! wheel's Invite to Group, the member job on the group rows, and who a shared credit reaches.
#[path = "../../../tests/common/gateway_packets.rs"]
#[allow(dead_code)]
mod packets;
#[path = "../../../tests/common/round70_content.rs"]
#[allow(dead_code)]
mod round70_content;
#[path = "../../../tests/support/quest_loadout.rs"]
mod quest_loadout;
use super::super::group_arena::group_play::eligible;
use super::super::t020_group_routing::{
    GUIDS, enter_member, inner, invite, invited_id, response, route_server, server_rig,
};
use super::*;
use osfr_tools::{
    group_play::GroupPlay,
    player_radial::{GROUP_ENTRY_ID, PublicLook},
    world::InstanceKind,
};

fn select(own: u64, target: u64) -> Vec<u8> {
    [
        &[26, 0, 19, 0][..],
        &own.to_le_bytes(),
        &target.to_le_bytes(),
    ]
    .concat()
}

fn choice(guid: u64, id: i32) -> Vec<u8> {
    [&[26, 0, 10, 0][..], &guid.to_le_bytes(), &id.to_le_bytes()].concat()
}

fn i32_at(bytes: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Party A (leader) with B, through the family-40 path the client uses.
fn party(server: &mut Server, keys: &[SessionKey; 3], member: usize) {
    let sent = route_server(server, keys[0], &invite(0, member, 0));
    let id = invited_id(&sent, member);
    route_server(server, keys[member], &response(0, member, id, true));
}

fn queued(server: &mut Server, key: SessionKey) -> Vec<Vec<u8>> {
    let session = server.sessions.get_mut(&key).unwrap();
    super::f120_fishing_hour_reconnect::drain_replies(session, 5_000)
        .into_iter()
        .filter(|message| message.starts_with(&[5, 0, 1]))
        .map(|message| message[7..].to_vec())
        .collect()
}

#[test]
fn pb2_invite_to_group_from_the_player_wheel_forms_a_party() {
    if !super::test_support::bin_test_target("pb2") {
        return;
    }
    let (mut server, keys, scratch) = server_rig("pb2-wheel");
    let [a, b, _] = GUIDS;
    let menu = route_server(&mut server, keys[0], &select(a, b));
    assert_eq!(menu.len(), 1, "one wheel for the clicker");
    let wheel = inner(&menu[0]);
    assert_eq!(&wheel[..4], &[26, 0, 9, 0]);
    assert_eq!(
        i32_at(wheel, 13),
        1,
        "Invite to Group is the only entry that works here"
    );
    // The row: id, icon 136 (`icon_UI_context_group_add01_64.dds`), label 3372.
    assert_eq!(
        [i32_at(wheel, 17), i32_at(wheel, 21), i32_at(wheel, 25)],
        [GROUP_ENTRY_ID, 136, 3372]
    );

    let sent = route_server(&mut server, keys[0], &choice(b, GROUP_ENTRY_ID));
    let invite_id = invited_id(&sent, 1);
    assert!(
        sent.iter()
            .any(|d| d.recipient == server.sessions[&keys[0]].id
                && inner(d)[..4] == [40, 0, 2, 0]
                && i32_at(inner(d), 4) == 0),
        "the leader is told the invite went out"
    );
    route_server(&mut server, keys[1], &response(0, 1, invite_id, true));
    let group = server.world.social.group_of(a);
    assert!(
        group.is_some() && group == server.world.social.group_of(b),
        "one party"
    );

    // B is grouped now: the wheel offers nothing, and a replayed choice is refused silently.
    assert!(route_server(&mut server, keys[0], &select(a, b)).is_empty());
    assert!(route_server(&mut server, keys[0], &choice(b, GROUP_ENTRY_ID)).is_empty());
    drop(server);
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn pb2_a_members_job_shows_on_the_group_rows() {
    if !super::test_support::bin_test_target("pb2") {
        return;
    }
    let (mut server, keys, scratch) = server_rig("pb2-jobs");
    party(&mut server, &keys, 1);
    queued(&mut server, keys[0]);
    let b = GUIDS[1];
    let look = PublicLook {
        profiles: vec![(11, 7)],
        active_profile: 11,
        active_title: 0,
        items: Vec::new(),
    };
    server.world.public_looks.insert(b, look);
    group_arena::tick(&mut server, 5_000);
    let rows: Vec<_> = (queued(&mut server, keys[0]).into_iter())
        .filter(|m| m.starts_with(&[40, 0, 9, 0]))
        .collect();
    assert_eq!(rows.len(), 1, "the leader gets B's new row once");
    // Header, two i16, guid, three name ints, "P302" and "", then +0x90..+0xa8.
    let at = 4 + 4 + 8 + 12 + 4 + 4 + 4;
    assert_eq!(&rows[0][8..16], &b.to_le_bytes());
    let fields: Vec<i32> = (0..7).map(|n| i32_at(&rows[0], at + n * 4)).collect();
    assert_eq!(
        fields,
        [0, 11, 0, 1340, 13, 7, 0],
        "Medic: id, icon, badge, rank"
    );
    // Nothing changed: the next tick sends nothing.
    group_arena::tick(&mut server, 5_050);
    assert!(
        !queued(&mut server, keys[0])
            .iter()
            .any(|m| m.starts_with(&[40, 0, 9, 0]))
    );
    drop(server);
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn pb2_a_credit_reaches_members_in_reach_or_in_the_same_battle_only() {
    if !super::test_support::bin_test_target("pb2") {
        return;
    }
    let (mut server, keys, scratch) = server_rig("pb2-reach");
    party(&mut server, &keys, 1);
    party(&mut server, &keys, 2);
    let [a, b, c] = GUIDS;
    let rules = GroupPlay::shipped();
    let content = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../lab/references/rust-opening-cooking-original-assets");
    let place = |server: &mut Server, index: usize, x: f32| {
        let mut character = server.sessions[&keys[index]].gateway.state().clone();
        character.position = [x, 0.0, 0.0];
        let state = Gameplay::load(&content, None).unwrap().state();
        let reference = &server.options.reference;
        let gateway = Gateway::load_gameplay(reference, character, &content, Some(state)).unwrap();
        server.sessions.get_mut(&keys[index]).unwrap().gateway = Box::new(gateway);
    };
    // Open world: B stands 30 m away, C 90 m away.
    for (guid, index, x) in [(a, 0, 0.0), (b, 1, 30.0), (c, 2, 90.0)] {
        enter_member(&mut server.membership, guid, None);
        place(&mut server, index, x);
    }
    let from = server.sessions[&keys[0]].gateway.state().clone();
    assert_eq!(
        eligible(&server, &rules, a, &from),
        [keys[1]],
        "only B is in reach"
    );

    // A battle instance: the whole instance counts, whoever stands where; C outside gets none.
    let run = server
        .membership
        .create_child_instance(0, 0, InstanceKind::Encounter { encounter_id: 96 }, 0)
        .unwrap();
    enter_member(&mut server.membership, a, Some(run));
    enter_member(&mut server.membership, b, Some(run));
    place(&mut server, 1, 500.0);
    assert_eq!(
        eligible(&server, &rules, a, &from),
        [keys[1]],
        "B is in the run"
    );
    enter_member(&mut server.membership, c, Some(run));
    let reached = eligible(&server, &rules, a, &from);
    assert_eq!(
        reached.len(),
        2,
        "C joined the run: both members, each once"
    );

    // A player who is not in the party is never reached.
    server.world.social.leave_group(c).unwrap();
    assert_eq!(eligible(&server, &rules, a, &from), [keys[1]]);
    drop(server);
    let _ = fs::remove_dir_all(scratch);
}

#[test]
fn pb2_cook_off_shares_servants_once_only_in_the_guests_prince_run() {
    use super::test_support::{self, Scratch, Table};
    use osfr_tools::{
        encounter::director,
        encounter_invite::{Reply, encode_reply},
        quest_engine::{QuestProgress, QuestStatus},
    };
    if !test_support::bin_test_target("pb2") {
        return;
    }
    const QUEST: u32 = 3_957_934;
    const FIGHT: u32 = 14_086;
    let scratch = Scratch::new("pb2-cook-off");
    let content = test_support::repo_and_runtime_content(&scratch, &round70_content::source());
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/release");
    for name in ["item-table.json", "item-table-supplement.json", "job_xp_curve.json"] {
        fs::copy(release.join(name), content.join(name)).unwrap();
    }
    let calendar = content.join("event_calendar.json");
    let mut events: serde_json::Value = serde_json::from_slice(&fs::read(&calendar).unwrap()).unwrap();
    let splash = events["events"].as_array_mut().unwrap().iter_mut()
        .find(|row| row["key"] == "seaside_summer_splash").unwrap();
    splash["mode"] = "on".into();
    fs::write(calendar, serde_json::to_vec(&events).unwrap()).unwrap();

    let doors = director::entrances::Table::load(&content).unwrap().unwrap();
    let door = doors.entrances.iter().find(|d| d.fight == Some(FIGHT)).unwrap();
    let fight = director::load_dir(&content).unwrap().into_iter().find(|f| f.id == FIGHT).unwrap();
    let prince = fight.guid(Some(fight.roster.iter().position(|actor| actor.boss).unwrap()));
    let reference = round70_content::reference();
    let mut at = Gateway::reference_state(&reference).unwrap();
    at.zone_id = 0;
    at.position = door.at;
    let mut game = Gameplay::load(&content, None).unwrap();
    game.bind_npc_quest_catalogue(&content, at.guid).unwrap();
    game.initialize_world(&at, 0).unwrap();
    let mut seed = game.state();
    let profiles = seed.profiles.as_mut().unwrap();
    profiles.active = 43;
    profiles.unlocked.insert(43);
    profiles.experience.insert(43, osfr_tools::profiles::load_curves(&content).unwrap()[&43].xp_for(20));
    quest_loadout::equip_weapon(&mut seed, 43);
    let players: Vec<_> = (1..=4).map(|guid| {
        let mut state = seed.clone();
        let journal = state.npc_quests.as_mut().unwrap();
        journal.character_id = guid;
        // Both quest holders already defeated one servant on an earlier visit.
        // This run has one more eligible death than they need.
        if matches!(guid, 2 | 4) {
            journal.quests.insert(QUEST, QuestProgress { status: QuestStatus::Active, counts: vec![1, 0] });
        }
        (CharacterState { guid, ..at.clone() }, state)
    }).collect();
    let mut table = Table::new(scratch, &content, &reference, &players).unwrap();
    super::b1_event_effects::group_online_players(&mut table);
    table.tick(1_000);

    // 1 starts, 2 and 3 accept, 4 starts the very same battle independently.
    for seat in 0..4 {
        let now = 2_000 + seat as u64 * 500;
        if matches!(seat, 0 | 3) {
            let card = table.exchange_complete(seat, &packets::interact(door.guid), now);
            let details = card.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
            // 41/108 Go, client 008b6e70: the card's encounter/run pair, then a zero session.
            let go = [&[41, 0, 108, 0][..], &details[4..12], &[0; 8]].concat();
            table.send(seat, &go, now + 100);
        } else {
            let accept = Reply { encounter: 0, run: 0, character: seat as u64 + 1, accept: true };
            table.send(seat, &encode_reply(&accept), now + 100);
        }
        table.send(seat, &[13, 0], now + 200);
        table.send(seat, &[10, 0], now + 300);
    }
    let (run, arena) = table.server.membership.arena_of(2).unwrap();
    assert_eq!(arena.members, BTreeSet::from([1, 2, 3]));
    let (battle, other, _) = table.server.test_joinable_run(4).unwrap();
    assert_eq!(battle, FIGHT);
    assert_ne!(other, run);
    let progress = |table: &Table, guid| {
        let state = table.server.test_gateway(guid).unwrap().snapshot().gameplay.unwrap();
        state.npc_quests.unwrap().quests.remove(&QUEST)
    };
    let mut now = 4_000;
    for dead in 1..=8 {
        let enemy = loop {
            let arena = table.server.membership.arena(run).unwrap();
            if let Some(e) = arena.enemies().iter().find(|e| e.guid != prince && !e.dormant && e.health > 0) {
                break e.clone();
            }
            now += 1_000;
            assert!(now < 180_000, "waiting for servant {dead}");
            group_arena::tick(&mut table.server, now);
        };
        // Neither killer has the quest. Drain the first two kills together.
        let seat = if dead <= 2 || dead % 2 == 0 { 0 } else { 2 };
        now += 1_000;
        let attacker = seat as u64 + 1;
        table.send(seat, &packets::move_to(attacker, enemy.position), now);
        assert_eq!(table.server.test_gateway(attacker).unwrap().state().position, enemy.position,
            "attacker {attacker} did not reach servant {dead}");
        let strike = packets::melee(enemy.guid);
        for _ in 0..10 {
            now += 800;
            table.send(seat, &strike, now);
            if table.server.test_enemy(2, enemy.guid).unwrap().1 == 0 {
                break;
            }
        }
        assert_eq!(table.server.test_enemy(2, enemy.guid).unwrap().1, 0, "servant {dead}");
        let before = if dead <= 2 { 1 } else { dead };
        assert_eq!(progress(&table, 2).unwrap().counts, [before, 0], "pending until tick");
        if dead == 1 {
            continue;
        }
        group_arena::tick(&mut table.server, now);
        let replies = table.drain(1, now);
        let returns = replies.iter().filter(|p| p.starts_with(&[49, 0, 8, 0, 0, 0])
            && p[6..10] == QUEST.to_le_bytes() && p[10..14] == 2_u32.to_le_bytes()).count();
        assert_eq!(returns, usize::from(dead == 7), "Return activates once at eight");
        group_arena::tick(&mut table.server, now + 50);
        assert_eq!(progress(&table, 2).unwrap().counts, [(dead + 1).min(8), 0]);
    }
    assert!(table.server.test_enemy(2, prince).unwrap().1 > 0);
    assert!(!table.server.membership.arena(run).unwrap().won());
    assert_eq!(progress(&table, 1), None);
    assert_eq!(progress(&table, 3), None);
    assert_eq!(progress(&table, 4).unwrap().counts, [1, 0]);
    let path = &table.server.sessions[&table.keys[1]].state_path;
    let saved = osfr_tools::game_store::load_or_create(path, players[1].0.clone()).unwrap();
    let journal = saved.gameplay.unwrap().npc_quests.unwrap();
    assert_eq!(journal.character_id, 2);
    assert_eq!(journal.quests[&QUEST].counts, [8, 0]);
    assert_eq!(journal.quests[&QUEST].status, QuestStatus::Active);
    assert_eq!(journal.pending_turnin, None);
}

/// The social window's Invite to Group: Lua `Ui.InviteToGroup(name)` -> `SendGroupInvite`
/// (`00c24d20`) fills only the invitee's name, so the inviter pair arrives empty.
#[test]
fn pb2_the_social_windows_invite_by_name_reaches_the_target() {
    if !super::test_support::bin_test_target("pb2") {
        return;
    }
    let (mut server, keys, scratch) = server_rig("pb2-social");
    let name_data = |first: &str| {
        let mut out = vec![0; 12];
        out.extend((first.len() as i32).to_le_bytes());
        out.extend(first.as_bytes());
        out.extend(0_i32.to_le_bytes());
        out
    };
    let request = [
        &[40, 0, 1, 0][..],
        &0_u64.to_le_bytes(),
        &name_data(""),
        &0_u64.to_le_bytes(),
        &name_data("p302"),
        &[0; 24],
    ]
    .concat();
    let sent = route_server(&mut server, keys[0], &request);
    let invite_id = invited_id(&sent, 1);
    assert_ne!(invite_id, 0, "B is invited by the typed name, any case");
    route_server(&mut server, keys[1], &response(0, 1, invite_id, true));
    assert_eq!(
        server.world.social.group_of(GUIDS[0]),
        server.world.social.group_of(GUIDS[1])
    );
    drop(server);
    let _ = fs::remove_dir_all(scratch);
}
