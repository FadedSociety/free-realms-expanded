//! Start at the live speedway gate, register and drive the track's checkpoint
//! sequence. This measures server placement, time and credit, not road rendering.
use super::*;
use npc_quest_chain::counts;
use osfr_tools::{
    kart_gateway::{DEFAULT_MENU_STRING_ID, KartGatewayContent},
    kart_service::{GateRule, KartServiceContent, RacePhase, ScheduledFrame},
    kart_tracks,
};
use std::sync::LazyLock;

pub(super) fn route(q: &RawQuest) -> bool {
    q.objectives.iter().any(|o| o["kind"] == "finish_minigame"
        && matches!(o["minigame_id"].as_u64(), Some(28 | 37 | 277 | 628..=655)))
}

fn racing_fixture() -> Fixture {
    let fixture = Fixture::new();
    for file in ["kart_entry.json", "kart_gates.json", "kart_rows.json", "kart_ai.json", "kart_banks.json"] {
        fixture.copy_content(file);
    }
    npc_quest_chain::copy_tree(&content_dir().join("kart_tracks"), &fixture.path().join("kart_tracks"));
    for file in ["profiles.json", "item-table.json", "job_xp_curve.json"] {
        std::fs::copy(content_dir().with_file_name("release").join(file), fixture.path().join(file)).unwrap();
    }
    fixture
}

#[test]
fn kart_orders_finish_on_their_own_track_and_pay_once() {
    check_records(racing_fixture(), "Kart Driver", route);
}

#[test]
fn sg_tour_hands_off_at_the_winning_track_even_after_decline_reload_and_abandon() {
    let fixture = racing_fixture().with_bulk_quests();
    let book = shipped();
    let (state, _) = book.eligible(&fixture.game(None).state(), &[3_080_046]);
    let (at, wildwood) = book.giver(CHARACTER, 9_500_000_912).unwrap();
    let (_, frost) = book.giver(CHARACTER, 9_600_000_503).unwrap();
    let (_, thunder) = book.giver(CHARACTER, 9_600_000_504).unwrap();
    let mut client = Client::new(fixture.game(Some(state)), at);
    let nodes = std::cell::OnceCell::new();
    assert!(client.game.npc_model(frost).is_some());
    assert!(client.game.npc_model(thunder).is_none());
    play_route(&mut client, &book.records[&3_080_046], wildwood, &nodes, 1);

    // Stay where the previous leg paid. The next card must come from that same Kade.
    for (id, actor) in [(3_080_047, frost), (3_080_048, thunder)] {
        let Step::Offer((_, offer)) = client.step(actor).unwrap() else {
            panic!("missing local offer for {id}");
        };
        assert_eq!(offer.quest_id, id);
        assert!(client.send(quest_reply(id, false)).unwrap().changed);
        client.game = fixture.reload_serialized(&client.game);
        assert!(client.game.npc_model(actor).is_some());
        client.walk(actor, Some(id)).unwrap();
        assert!(client.send(quest_reply(id, true)).unwrap().changed);
        assert!(client.game.npc_model(actor).is_none());
        assert!(client.send(npc_quest_chain::quest_abandon(id)).unwrap().changed);
        assert!(client.game.npc_model(actor).is_some());
        play_route(&mut client, &book.records[&id], actor, &nodes, 1);
        assert!(client.game.npc_model(actor).is_none());
    }
    let (tangletrack, _) = book.giver(CHARACTER, 9_500_000_153).unwrap();
    assert_eq!(client.at.position, tangletrack.position);
}

#[test]
fn unpaid_tour_reports_move_to_the_won_track_without_another_race() {
    let fixture = racing_fixture().with_bulk_quests();
    let base = fixture.game(None).state();
    for (id, recipient) in [(3_080_046, 9_600_000_503), (3_080_047, 9_600_000_504)] {
        let (mut save, _) = shipped().eligible(&base, &[id]);
        npc_quest_chain::seed_quest(&mut save, id, QuestStatus::Active, &[1, 1]);
        let journal = save.npc_quests.as_mut().unwrap();
        journal.pending_turnin = Some(id);
        journal.pending_turnin_actor = Some(9_500_000_912);
        let mut game = fixture.game(Some(save));
        assert_eq!(game.state().npc_quests.unwrap().pending_turnin_actor, Some(recipient));
        assert_eq!(quest_status(&game, id), QuestStatus::Active);
        let (at, actor) = shipped().giver(CHARACTER, recipient).unwrap();
        assert!(game.npc_model(actor).is_some());
        npc_quest_chain::send(&mut game, &at, &quest_end_reply(id), 1_000);
        assert_eq!(quest_status(&game, id), QuestStatus::Completed);
        assert_eq!(npc_quest_chain::pending_turnin(&game), None);
    }
}

struct Course {
    race: KartServiceContent,
    path: Vec<[f32; 3]>,
    green: u64,
}

static COURSES: LazyLock<BTreeMap<String, Course>> = LazyLock::new(|| {
    let root = content_dir();
    let base: KartGatewayContent = serde_json::from_value(read_json(&root.join("kart_entry.json"))).unwrap();
    let ai = read_json(&root.join("kart_ai.json"));
    let mut tracks: BTreeMap<_, _> = kart_tracks::load(&root).unwrap().into_iter()
        .map(|(scene, package)| (scene, package.race)).collect();
    tracks.insert(base.context.scene.scene, base.race.unwrap());
    tracks.into_iter().map(|(scene, race)| {
        let green = race.schedule.iter().find(|s| s.frame == ScheduledFrame::Countdown(0)).unwrap().at_ms;
        let mut path = Vec::new();
        if let Some(GateRule::Coverage { finish_gate, .. }) = race.gate_rule {
            for n in ai["tracks"][&scene]["drive_gates"].as_array().unwrap() {
                let gate = n.as_u64().unwrap() as u32;
                path.push(race.gates[gate as usize - 1].position);
                if gate == finish_gate { break; }
            }
        } else {
            path.extend(race.gates.iter().map(|g| g.position));
        }
        (scene, Course { race, path, green })
    }).collect()
});

impl Client {
    pub(super) fn race_order(&mut self, quest: &RawQuest, index: usize) {
        let goal = &quest.objectives[index];
        let row = goal["minigame_id"].as_u64().unwrap() as u32;
        let (scene, gate) = match row {
            277 => ("sg_kt_track", 9_500_000_759), // Mustang teaches on Wildwood, not her home track.
            28 | 628..=634 => ("sg_kt_track", 9_500_001_020),
            37 | 635..=641 => ("sh_kt_track", 9_500_000_759),
            642..=648 => ("sg_kt_track2", 9_000_000_273),
            649..=655 => ("bw_kt_track", 9_000_000_039),
            _ => unreachable!(),
        };
        let course = &COURSES[scene];
        // Last qualifying millisecond, from the row descriptions, not the quest predicates.
        let deadline = match row {
            631 => Some(59_999), 632 => Some(166_999), 638 => Some(28_000), 639 => Some(134_999),
            645 => Some(48_000), 646 => Some(165_000), 652 => Some(70_000), 653 => Some(135_000),
            _ => None,
        };
        let wins = if matches!(row, 633 | 640 | 647 | 654) { 3 } else { 1 };
        assert_eq!(goal["count"], wins);
        let (start, actor) = shipped().giver(CHARACTER, gate).unwrap();
        self.at = start;
        // First miss by one millisecond, or come last. A paid race isn't necessarily a win.
        if quest.id == 3957715 { assert_eq!(row, 37); }
        for n in u32::from(matches!(row, 28 | 37 | 277))..=wins {
            let menu = self.send(npc_interact(actor)).unwrap();
            let option = menu_option(&menu, DEFAULT_MENU_STRING_ID);
            let opened = self.send(npc_select(actor, option)).unwrap();
            assert_eq!(opened.scene_zoning.unwrap().scene, scene, "row {row}");
            let active = self.game.state().kart_entry.unwrap().active.unwrap();
            assert_eq!(active.row, Some(row), "quest {} at gate {gate}", quest.id);
            let ctx = active.context;
            let mut register = vec![33, 0, 9, 0];
            register.extend(CHARACTER.to_le_bytes());
            register.extend([0; 8]);
            let grid = self.send(register).unwrap();
            let cars = grid.replies.iter().filter(|p| p.starts_with(&[33, 0, 11, 0])).count();
            let expected = if deadline.is_some() { 1 } else if row == 277 { 6 } else { 8 };
            assert_eq!(cars, expected, "row {row} grid");
            let mut go = vec![41, 0, 108, 0];
            go.extend(ctx.encounter_id.to_le_bytes());
            go.extend(ctx.instance_id.to_le_bytes());
            go.extend(CHARACTER.to_le_bytes());
            self.send(go).unwrap();
            let countdown = self.game.state().kart_entry.unwrap().race.unwrap();
            let green = countdown.countdown_started_ms + course.green - countdown.countdown_offset_ms;
            self.now = green;
            self.game.tick(&self.at, self.now).unwrap();
            let laps = if matches!(row, 277 | 631 | 638 | 645 | 652) { 1 } else { course.race.laps };
            let mut last = course.race.start_position;
            // Trina asks for a finish, not a victory: come last on purpose.
            let target = deadline.map(|t| t + u64::from(n == 0))
                .or_else(|| (n == 0 || row == 37).then_some(350_000));
            for lap in 1..=laps {
                for (i, &point) in course.path.iter().enumerate() {
                    let meters = point.iter().zip(last).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt();
                    let mut arrival = self.now + (meters * 1_000.0 / 54.0).ceil() as u64 + 10;
                    if lap == laps && i + 1 == course.path.len() && let Some(t) = target {
                        assert!(arrival <= green + t, "row {row} cannot reach its deadline");
                        arrival = green + t;
                    }
                    self.now = arrival - 10;
                    self.game.tick(&self.at, self.now).unwrap();
                    let mut hit = vec![33, 0, 7, 0];
                    hit.extend(CHARACTER.to_le_bytes());
                    for value in point.into_iter().chain([1.0]) { hit.extend(value.to_le_bytes()); }
                    self.send(hit).unwrap();
                    last = point;
                }
            }
            let finish = self.game.state().kart_entry.unwrap().race.unwrap();
            assert_eq!(finish.phase, RacePhase::Finished, "row {row}: {:?}", finish.session);
            assert_eq!(finish.session.laps_completed, laps);
            assert!(finish.reward_taken);
            let elapsed = finish.session.lap_started_ms - finish.session.started_ms;
            if let Some(t) = target { assert_eq!(elapsed, t); }
            println!("quest {} row {row} {scene} {cars} karts, {laps} laps, {elapsed} ms: {n}/{wins}", quest.id);
            assert_eq!(counts(&self.game, quest.id)[index], n, "row {row}, {elapsed}ms");
            let mut close = vec![39, 0, 7];
            close.extend(ctx.encounter_id.to_le_bytes());
            close.extend([255; 8]);
            assert!(self.send(close).unwrap().scene_zoning.is_some());
            assert_eq!(counts(&self.game, quest.id)[index], n);
        }
    }
}
