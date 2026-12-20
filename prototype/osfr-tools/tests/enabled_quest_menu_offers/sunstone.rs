//! Owner-only mission steps cannot be completed by the ordinary journal-pin walker.
use super::*;
use npc_quest_chain::{counts, dialogue_body, talk};

pub(super) const MITCH: u32 = 3_958_628;
pub(super) const HARLEY: u32 = 3_958_631;

#[test]
fn sunstone_personal_routes_and_airship_parts_reach_their_own_end_screen() {
    let fixture = Fixture::minimal(CHARACTER);
    fixture.copy_content("quest_nodes.json");
    check_records(fixture, "Sunstone", |q| matches!(q.id, MITCH | HARLEY | 3_958_653));
}

pub(super) fn visit(c: &mut Client, id: u32, index: usize, at: [f32; 3], giver: u64) {
    if id == HARLEY {
        return escort(c, index, at);
    }
    let walk = |c: &mut Client, to: [f32; 3]| {
        let from = c.at.position;
        let steps = ((to[0] - from[0]).hypot(to[2] - from[2]) / 2.).ceil() as u32;
        let mut heard = Vec::new();
        for step in 1..=steps {
            c.at.position = std::array::from_fn(|i| from[i] + (to[i] - from[i]) * step as f32 / steps as f32);
            c.now += 250;
            let out = c.game.on_location(&c.at, c.now).unwrap();
            for i in 0..4 {
                if out.replies.contains(&osfr_tools::chat::string_say(9_600_000_070 + i, 412538 + i as i32)) {
                    heard.push(i as usize);
                }
            }
        }
        heard
    };
    if index == 1 {
        // Cross the guard's patrol and try to hear the second line without cover.
        assert!(walk(c, at).is_empty());
        assert_eq!(counts(&c.game, id), [1, 0, 0, 0, 0]);
        c.at.position = shipped().giver(CHARACTER, 9_500_000_836).unwrap().0.position;
        c.now += 10;
        let prompt = talk(&mut c.game, &c.at, giver, c.now);
        assert_eq!(dialogue_body(&prompt), 412535);
        let restored = c.send(dialogue_choice(303)).unwrap();
        assert!(restored.replies.iter().any(|p| p.starts_with(&[35, 0, 14, 0, 82, 15, 0, 0])));
        // Our already-heard first speaker cannot pay another step.
        assert!(walk(c, [655., 76.1, 1691.]).is_empty());
        assert!(walk(c, [646., 77., 1691.]).is_empty());
        assert!(walk(c, [646., 77., 1713.]).is_empty());
    } else if index == 3 {
        assert!(walk(c, [646., 78., 1705.]).is_empty());
        assert!(walk(c, [646., 78., 1727.]).is_empty());
    }
    assert_eq!(walk(c, at), [index]);
    if index == 3 {
        c.now += 5_000;
        assert!(npc_quest_chain::removed(&c.game.tick(&c.at, c.now).unwrap(), 9_600_000_073));
    }
}

fn escort(c: &mut Client, index: usize, at: [f32; 3]) {
    c.at.position = at;
    c.now += 250;
    c.game.on_location(&c.at, c.now).unwrap();
    if index == 0 {
        assert_eq!(counts(&c.game, HARLEY), [0, 0, 0]);
        c.game.tick(&c.at, c.now).unwrap();
        return;
    }
    // The owner arriving alone does not satisfy the protection step.
    c.game.tick(&c.at, c.now).unwrap();
    assert_eq!(counts(&c.game, HARLEY), [1, 0, 0]);
    c.at.position = [683., -2.05, 2012.];
    for _ in 0..400 {
        c.now += 250;
        let tick = c.game.tick(&c.at, c.now).unwrap();
        if let Some(packet) = tick.replies.iter().find(|p| p.starts_with(&[125, 0])
            && p.get(2..10) == Some(&9_500_000_823u64.to_le_bytes()[..]))
        {
            c.at.position = [10, 14, 18].map(|i| f32::from_le_bytes(packet[i..i+4].try_into().unwrap()));
        }
        if npc_quest_chain::removed(&tick, 9_500_000_823) {
            assert!((at[0] - c.at.position[0]).hypot(at[2] - c.at.position[2]) < 1.);
            return;
        }
    }
    panic!("Harley did not reach safety; last position {:?}", c.at.position);
}

pub(super) fn mac_refuses_and_reopens(c: &mut Client, actor: u64, first: &Outcome) {
    assert_eq!(dialogue_body(first), 409446);
    assert_eq!(dialogue_body(&c.send(dialogue_choice(2)).unwrap()), 409456);
    assert_eq!(dialogue_body(&c.send(dialogue_choice(1)).unwrap()), 409446);
    c.send(dialogue_choice(-1)).unwrap();
    assert_eq!(counts(&c.game, 3_958_651), [0; 4]);
    c.now += 10;
    assert_eq!(dialogue_body(&talk(&mut c.game, &c.at, actor, c.now)), 409446);
}

pub(super) fn prizes(game: &Gameplay) -> u32 {
    [38863, 910229, 910230].into_iter().map(|item|
        gateway_vendor::count_definition(game.inventory_state(), item)).sum()
}
