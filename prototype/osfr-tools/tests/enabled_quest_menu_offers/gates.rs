use super::*;
use npc_quest_chain::coins;
use osfr_tools::event_calendar::{EventCalendar, Mode, write_override};

// December 25 at noon UTC: Trina's catch-up day, including in a dated season.
pub(super) const OPEN_MS: u64 = 1_798_200_000_000;

fn assert_gate(game: &Gameplay, quest: &RawQuest, reason: &str) {
    let rows = game.npc_offer_blocks(quest.giver_npc_id);
    let row = rows.as_array().unwrap().iter().find(|row| row["quest_id"] == quest.id)
        .unwrap_or_else(|| panic!("quest {} missing from giver's candidates", quest.id));
    assert_eq!(row["reason"], reason, "quest {}: {row}", quest.id);
}

/// Reconnect through the normal catalogue bind with the first paid save. The
/// next trip must be offered by the giver, not by resetting the old journal.
pub(super) fn replay(
    fixture: &Fixture,
    state: GameplayState,
    quest: &RawQuest,
    due: u64,
    at: CharacterState,
) -> Client {
    let mut game = fixture.game(Some(state));
    game.set_event_clock(Some(due - 1));
    game.set_world_dir(Some(fixture.path().join("live"))).unwrap();
    assert_gate(&game, quest, "resting");
    assert_packet_changes_nothing(&mut game, &at, &quest_end_reply(quest.id), 100,
        "stale turn-in after reconnect");
    game.set_event_clock(Some(due));
    game.tick(&at, 2_000).unwrap();
    assert_gate(&game, quest, "offerable");
    let mut client = Client::new(game, at);
    client.now = 2_000;
    client
}

#[test]
fn closing_each_event_blocks_the_open_card_and_cleans_up_calendar_quests() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let shipped = shipped();
    let calendar = EventCalendar::load(&content_dir()).unwrap();
    let closed = fixture.path().join("closed");
    std::fs::create_dir(&closed).unwrap();
    for key in calendar.keys() {
        write_override(&closed, key, Some(Mode::Off)).unwrap();
    }
    let mut seasonal = calendar.gated_quests();
    seasonal.extend(shipped.engine.event_quests().map(|(id, _)| id));
    let manual = shipped.engine.live_events();
    let ids: Vec<_> = shipped.enabled().into_iter()
        .filter(|id| seasonal.contains(id) || manual.contains_key(id)).collect();
    assert!(!ids.is_empty());
    shipped.visit_layers(&fixture, &ids, false, |base, layer| {
        for &id in layer {
            let quest = &shipped.records[&id];
            let (at, actor) = shipped.giver(CHARACTER, quest.giver_npc_id).unwrap();
            let mut offered = Client::new(base.clone(), at);
            offered.walk(actor, Some(id)).unwrap_or_else(|e| panic!("quest {id}: {e}"));
            assert_eq!(pending_offer(&offered.game), Some(id));
            let mut active = offered.game.clone();
            let before = coins(&offered.game);
            offered.game.set_world_dir(Some(closed.clone())).unwrap();
            assert_gate(&offered.game, quest, "live_event_off");
            offered.send(quest_reply(id, true)).unwrap();
            let journal = offered.game.state().npc_quests.unwrap();
            assert_eq!(journal.pending_offer, None, "quest {id}: stale offer still blocks Talk");
            assert!(!journal.quests.get(&id).is_some_and(|p| p.status == QuestStatus::Active),
                "quest {id}: stale accept");
            assert_eq!(coins(&offered.game), before);

            // The admin-only flag gates entry; only the calendar has an on-end policy.
            if seasonal.contains(&id) {
                accept(&mut active, &offered.at, id, offered.now + 10);
                assert_eq!(quest_status(&active, id), QuestStatus::Active);
                active.set_world_dir(Some(closed.clone())).unwrap();
                let ended = active.tick(&offered.at, offered.now + 2_000).unwrap();
                assert!(ended.changed, "quest {id}: cleanup must be saved");
                assert_eq!(quest_status(&active, id), QuestStatus::Abandoned, "quest {id}");
                assert_eq!(coins(&active), before, "quest {id}: paid at event close");
            }
        }
    });
    println!("{} live quest offers closed before acceptance; {} calendar cleanups",
        ids.len(), ids.iter().filter(|id| seasonal.contains(id)).count());
}
