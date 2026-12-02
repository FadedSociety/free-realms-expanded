//! Two rivals have *different human targets*. Only their real, simultaneous crossing is a ram.
#[path = "support/derby_play.rs"]
mod derby_play;
use osfr_tools::derby::{decode_inner, encode_inner, DerbyMessage, DerbyRules, DerbyService,
    DerbyVehicleTemplate, NpcDriving, ParticipantKey, VehiclePose};

const HUMANS: [ParticipantKey; 2] = [ParticipantKey(11), ParticipantKey(12)];

fn grid(at: [f32; 3], [x, z]: [f32; 2]) -> DerbyVehicleTemplate {
    DerbyVehicleTemplate { name: vec![], definition: vec![1], unknown_flag: false, unknown_value_bits: 0,
        start_transform_bits: [z, 0.0, -x, 0.0, 0.0, 1.0, 0.0, 0.0, x, 0.0, z, 0.0,
            at[0], at[1], at[2], 1.0].map(f32::to_bits) }
}

fn crossing(height: f32, health: u32) -> (f32, Vec<(ParticipantKey, ParticipantKey)>, DerbyService) {
    let rules = DerbyRules { max_drivers: 4, start_health: health, ..Default::default() };
    let north = [0.0, 1.0];
    let east = [1.0, 0.0];
    let mut derby = DerbyService::new(1, 39, HUMANS[0], grid([0.0; 3], north), rules, vec![]).unwrap();
    derby.add_human(HUMANS[1], grid([0.0; 3], east)).unwrap();
    derby.set_npc_driving(Some(NpcDriving { pose_interval_ms: 250, speed_mps: 12.0,
        turn_rate_deg_s: 90.0, spawn_radius_m: 0.0, bump_impact: 5.0, bump_interval_ms: 100,
        human_chasers: 2 })).unwrap();
    // At cruise under boost a 250 ms relay step travels 10.8 m. Put the crossing in its
    // middle: the start and end bumpers are clear, but the simultaneous paths intersect.
    let mut positions = [[0.0, 0.0, -43.25], [-43.25, height, 0.0]];
    derby.set_npc_vehicles(vec![grid(positions[0], north), grid(positions[1], east)]).unwrap();
    derby.offer_packet().unwrap();
    derby.handle_minigame_packet(&derby_play::start_request(1)).unwrap();
    for key in HUMANS { derby.handle_client(key, &derby_play::register_for(key), 0).unwrap(); }
    for phase in 3..=8 {
        for key in HUMANS { derby.handle_client(key, &derby_play::phase_for(key, phase), phase as u64).unwrap(); }
    }
    for count in (0..=4).rev() {
        for key in HUMANS { derby.handle_client(key, &derby_play::countdown_for(key, count),
            100 + u64::from(4 - count) * 1000).unwrap(); }
    }
    let mut hits = Vec::new();
    let mut closest = f32::INFINITY;
    for now in (4_100..=10_100).step_by(250) {
        // Establish assignments in their own lanes first, then keep both humans beyond the intersection.
        let ahead = if now == 4_100 { -20.0 } else { 250.0 };
        for (key, car) in [(HUMANS[0], grid([0.0, 0.0, ahead], north)),
            (HUMANS[1], grid([ahead, height, 0.0], east))] {
            let pose = VehiclePose { key, transform_bits: car.start_transform_bits, vector_a_bits: [0; 4],
                vector_b_bits: [0; 4], controls_bits: [0; 3], flags: [0; 4], sequence: now };
            derby.handle_client(key, &encode_inner(&DerbyMessage::VehiclePose(pose)).unwrap(), now).unwrap();
        }
        let before = positions;
        for action in derby.tick(now).unwrap() {
            match decode_inner(&action.packet).unwrap() {
                DerbyMessage::VehiclePose(p) => {
                    positions[(p.key.0 as u8 - 1) as usize] = [12, 13, 14].map(|k| f32::from_bits(p.transform_bits[k]));
                }
                DerbyMessage::VehicleHit(h) => {
                    assert!(!HUMANS.contains(&h.reporter) && !HUMANS.contains(&h.other));
                    hits.push((h.reporter, h.other));
                }
                _ => {}
            }
        }
        // Independent oracle: minimum separation, not the damage code's entry time or the
        // distance between two segments travelled at *different* times.
        let d: [f32; 3] = std::array::from_fn(|k| before[0][k] - before[1][k]);
        let v: [f32; 3] = std::array::from_fn(|k| positions[0][k] - positions[1][k] - d[k]);
        let len: f32 = v.iter().map(|x| x*x).sum();
        let t = if len > 0.0 { (-d.iter().zip(v).map(|(x,y)| x*y).sum::<f32>() / len).clamp(0.0, 1.0) } else { 0.0 };
        closest = closest.min((0..3).map(|k| (d[k] + t*v[k]).powi(2)).sum::<f32>().sqrt());
    }
    (closest, hits, derby)
}

#[test]
fn crossing_rivals_damage_one_panel_once_even_when_neither_is_the_pursuit_target() {
    let (closest, hits, derby) = crossing(0.0, 100);
    assert!(closest < 4.0, "crossing missed the actual bumpers by {} m", closest - 4.0);
    assert_eq!(hits.len(), 1, "one entry, not reciprocal or repeated damage");
    let (rammer, victim) = hits[0];
    let damage = derby.driver(rammer).unwrap().damage_dealt;
    assert!(damage > 0);
    assert_eq!(derby.driver(victim).unwrap().health, 100 - damage);
    assert_eq!(derby.driver(rammer).unwrap().health, 100);
}

#[test]
fn crossing_on_different_levels_is_a_near_miss() {
    let (closest, hits, _) = crossing(4.1, 100);
    assert!((4.0..5.0).contains(&closest), "the cars must actually cross, separation {closest}");
    assert!(hits.is_empty());
}

#[test]
fn an_incidental_knockout_cannot_be_hit_again_while_awaiting_reset() {
    let (_, hits, mut derby) = crossing(0.0, 1);
    assert_eq!(hits.len(), 1);
    let (rammer, victim) = hits[0];
    let wreck = derby.driver(victim).unwrap();
    assert_eq!((wreck.health, wreck.knockouts_taken), (0, 1));
    assert_eq!(derby.driver(rammer).unwrap().knockouts_made, 1);
    let mut reset = false;
    for now in (10_350..=14_100).step_by(250) {
        for action in derby.tick(now).unwrap() {
            match decode_inner(&action.packet).unwrap() {
                DerbyMessage::ResetVehicle(key) if key == victim => reset = true,
                DerbyMessage::VehicleHit(h) => assert!(h.other != victim && h.reporter != victim,
                    "a resting wreck or its grid teleport cannot cause another contact"),
                _ => {}
            }
        }
        if derby.driver(victim).unwrap().health > 0 { break; }
    }
    assert!(reset);
    assert_eq!(derby.driver(victim).unwrap().health, 1);
}
