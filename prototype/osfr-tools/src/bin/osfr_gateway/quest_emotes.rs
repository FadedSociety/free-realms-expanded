//! A 67/3 animation must advance only its sender and persist in the same dispatch.
#[path = "../../../tests/common/round70_content.rs"]
#[allow(dead_code)]
mod round70_content;
use super::test_support::{self, Scratch, Table};
use osfr_tools::{
    gameplay::Gameplay,
    gateway::Gateway,
    quest_engine::{QuestProgress, QuestStatus},
    social_chat::{ChatChannel, NameData, encode_quick_chat_channel},
};
use std::fs;

#[test]
fn scare_then_click_credits_only_the_sender_and_persists_before_the_next_tick() {
    if !test_support::bin_test_target("quest_emotes") {
        return;
    }
    const QUEST: u32 = 3_957_217;
    let reference = round70_content::reference();
    let scratch = Scratch::new("quest-emotes");
    let content = test_support::repo_and_runtime_content(&scratch, &round70_content::source());
    let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    for name in ["item-table.json", "item-table-supplement.json"] {
        fs::copy(release.join(name), content.join(name)).unwrap();
    }
    let calendar = content.join("event_calendar.json");
    let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&calendar).unwrap()).unwrap();
    let season = data["events"].as_array_mut().unwrap().iter_mut()
        .find(|row| row["key"] == "halloween").unwrap();
    season["mode"] = "on".into();
    fs::write(calendar, serde_json::to_vec(&data).unwrap()).unwrap();
    let mut players = Vec::new();
    let mut target = None;
    for guid in [1, 2] {
        let mut at = Gateway::reference_state(&reference).unwrap();
        at.guid = guid;
        at.zone_id = 0;
        let mut game = Gameplay::load(&content, None).unwrap();
        game.bind_npc_quest_catalogue(&content, guid).unwrap();

        game.initialize_world(&at, 0).unwrap();
        let mut state = game.state();
        state.npc_quests.as_mut().unwrap().quests.insert(QUEST, QuestProgress {
            status: QuestStatus::Active, counts: vec![0, 0],
        });
        let mut assigned = Gameplay::load(&content, Some(state)).unwrap();
        assigned.bind_npc_quest_catalogue(&content, guid).unwrap();
        let state = assigned.state();
        let route = state.npc_quests.as_ref().unwrap().treats.as_ref().unwrap();
        let actor = *target.get_or_insert_with(|| route.targets().next().unwrap());
        at.position = assigned.npc_table().unwrap().actor_position(actor).unwrap();
        players.push((at, state));
    }
    let actor = target.unwrap();
    let mut click = vec![26, 0, 8, 0];
    click.extend(actor.to_le_bytes());
    click.push(0);
    assert_ne!(players[0].1.npc_quests.as_ref().unwrap().treats, players[1].1.npc_quests.as_ref().unwrap().treats);
    let mut table = Table::new(scratch, &content, &reference, &players).unwrap();
    let session = &table.server.sessions[&table.keys[0]];
    let path = session.state_path.clone();
    let packet = |id, channel| encode_quick_chat_channel(
        &session.quick_chat, id, channel, 2,
        &NameData { fields: [0; 3], first: "Other".into(), last: "Player".into() }, 0,
    ).unwrap();
    let scare = packet(219, ChatChannel::Say);
    let cheer = packet(145, ChatChannel::Say);
    let remote = packet(219, ChatChannel::Guild);
    let counts = |t: &Table, index: usize| {
        t.server.sessions[&t.keys[index]].gateway.snapshot().gameplay.unwrap()
            .npc_quests.unwrap().quests[&QUEST].counts.clone()
    };
    table.send(0, &click, 900);
    table.send(0, &cheer, 1_000);
    table.send(0, &remote, 1_500);
    table.send(0, &scare[..scare.len() - 1], 2_000);
    assert_eq!(counts(&table, 0), [0, 0]);
    let reaction = table.send(0, &scare, 2_500);
    assert!(reaction.contains(&osfr_tools::encounter::animation(actor, 3368, false)));
    assert_eq!(counts(&table, 0), [0, 0]);
    let saved = osfr_tools::game_store::load_or_create(&path, players[0].0.clone()).unwrap();
    assert_ne!(saved.gameplay.unwrap().npc_quests.unwrap().treats, players[0].1.npc_quests.as_ref().unwrap().treats);
    let replies = table.send(0, &click, 2_750);
    assert!(replies.iter().any(|p| p.starts_with(&[49, 0, 9, 0])));
    assert_eq!(counts(&table, 0), [1, 0]);
    assert_eq!(counts(&table, 1), [0, 0]);
    let saved = osfr_tools::game_store::load_or_create(&path, players[0].0.clone()).unwrap();
    let saved = saved.gameplay.unwrap();
    assert_eq!(saved.npc_quests.unwrap().quests[&QUEST].counts, [1, 0]);
    let candy = |bag: &osfr_tools::inventory::InventoryState| -> u32 {
        bag.items.iter().filter(|it| (69_845..=69_848).contains(&it.definition_id)).map(|it| it.count).sum()
    };
    assert_eq!(candy(&saved.inventory), candy(&players[0].1.inventory) + 1);
    let replay = table.send(0, &click, 3_000);
    assert!(!replay.iter().any(|p| p.starts_with(&[49, 0, 9, 0])));
}
