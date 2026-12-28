//! Two rivals have *different human targets*. Only their real, simultaneous crossing is a ram.
#[path = "support/derby_play.rs"]
mod derby_play;
use osfr_tools::derby::{decode_inner, encode_inner, DerbyMessage, DerbyPickup, DerbyRules, DerbyService,
    DerbyVehicleTemplate, NpcDriving, ParticipantKey, PickupKind, VehiclePose};

const HUMANS: [ParticipantKey; 2] = [ParticipantKey(11), ParticipantKey(12)];

fn grid(at: [f32; 3], [x, z]: [f32; 2]) -> DerbyVehicleTemplate {
    DerbyVehicleTemplate { name: vec![], definition: vec![1], unknown_flag: false, unknown_value_bits: 0,
        start_transform_bits: [z, 0.0, -x, 0.0, 0.0, 1.0, 0.0, 0.0, x, 0.0, z, 0.0,
            at[0], at[1], at[2], 1.0].map(f32::to_bits) }
}

fn start(derby: &mut DerbyService) {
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
}

fn crossing(height: f32, health: u32, shielded: bool, stagger: f32)
    -> (f32, Vec<(ParticipantKey, ParticipantKey)>, DerbyService, bool) {
    let rules = DerbyRules { max_drivers: 4, start_health: health, shield_duration_ms: 20_000, ..Default::default() };
    let north = [0.0, 1.0];
    let east = [1.0, 0.0];
    let mut positions = [[0.0, 0.0, -43.25_f32], [-43.25 - stagger, height, 0.0]];
    let pickups = if shielded {
        positions.iter().enumerate().map(|(i, &[x, y, z])| DerbyPickup {
            id: i as u32 + 1, definition_id: 900, kind: PickupKind::Shield,
            position_bits: [x, y, z, 1.0].map(f32::to_bits), unknown_floats_bits: [0; 2],
            response_parameters_bits: [0; 3],
        }).collect()
    } else { vec![] };
    let mut derby = DerbyService::new(1, 39, HUMANS[0], grid([0.0; 3], north), rules, pickups).unwrap();
    derby.add_human(HUMANS[1], grid([0.0; 3], east)).unwrap();
    derby.set_npc_driving(Some(NpcDriving { pose_interval_ms: 250, speed_mps: 12.0,
        turn_rate_deg_s: 90.0, spawn_radius_m: 0.0, bump_impact: 5.0, bump_interval_ms: 100,
        human_chasers: 2 })).unwrap();
    // At cruise under boost a 250 ms relay step travels 10.8 m. Put the crossing in its
    // middle: the start and end bumpers are clear, but the simultaneous paths intersect.
    derby.set_npc_vehicles(vec![grid(positions[0], north), grid(positions[1], east)]).unwrap();
    start(&mut derby);
    let mut hits = Vec::new();
    let mut closest = f32::INFINITY;
    let mut tipped_after_hit = false;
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
        let actions = derby.tick(now).unwrap();
        for (index, action) in actions.iter().enumerate() {
            match decode_inner(&action.packet).unwrap() {
                DerbyMessage::VehiclePose(p) => {
                    positions[(p.key.0 as u8 - 1) as usize] = [12, 13, 14].map(|k| f32::from_bits(p.transform_bits[k]));
                    if !hits.is_empty() {
                        let [up_x, up_z] = [4, 6].map(|k| f32::from_bits(p.transform_bits[k]));
                        let [wx, wz] = [0, 2].map(|k| f32::from_bits(p.vector_b_bits[k]));
                        tipped_after_hit |= up_x.hypot(up_z) > 0.001 && wx.hypot(wz) > 0.001;
                    }
                }
                DerbyMessage::VehicleHit(h) => {
                    assert!(!HUMANS.contains(&h.reporter) && !HUMANS.contains(&h.other));
                    assert_eq!(action.recipients.as_slice(), &HUMANS);
                    if shielded {
                        assert!(derby.driver(h.other).unwrap().shield_until_ms.is_some_and(|until| until > now));
                    } else {
                        // The native observer receives the impact and both keyed HUD states
                        // in this reply, not just the scoreboard at the end of the match.
                        for key in [h.reporter, h.other] {
                            let expected = derby.driver(key).unwrap();
                            assert!(actions[index + 1..].iter().any(|a| a.recipients.as_slice() == HUMANS
                                && matches!(decode_inner(&a.packet).unwrap(), DerbyMessage::VehicleState(s)
                                    if s.key == key && s.health == expected.health
                                    && s.damage_received == expected.damage_received)));
                        }
                    }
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
    (closest, hits, derby, tipped_after_hit)
}

#[test]
fn crossing_rivals_damage_one_panel_once_even_when_neither_is_the_pursuit_target() {
    let (closest, hits, derby, _) = crossing(0.0, 100, false, 0.0);
    assert!(closest < 4.0, "crossing missed the actual bumpers by {} m", closest - 4.0);
    let (rammer, victim) = hits[0];
    assert_eq!(hits, [(rammer, victim), (victim, rammer)], "one impulse per chassis");
    let damage = derby.driver(rammer).unwrap().damage_dealt;
    assert!(damage > 0);
    assert_eq!(derby.driver(victim).unwrap().health, 100 - damage);
    assert_eq!(derby.driver(rammer).unwrap().health, 100);
}

#[test]
fn crossing_on_different_levels_is_a_near_miss() {
    let (closest, hits, _, _) = crossing(4.1, 100, false, 0.0);
    assert!((4.0..5.0).contains(&closest), "the cars must actually cross, separation {closest}");
    assert!(hits.is_empty());
}

#[test]
fn an_incidental_knockout_cannot_be_hit_again_while_awaiting_reset() {
    let (_, hits, mut derby, _) = crossing(0.0, 1, false, 0.0);
    let (rammer, victim) = hits[0];
    assert_eq!(hits, [(rammer, victim), (victim, rammer)]);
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

#[test]
fn shielded_rivals_broadcast_the_impact_without_losing_health() {
    let (_, hits, derby, _) = crossing(0.0, 100, true, 0.0);
    let (a, b) = hits[0];
    assert_eq!(hits, [(a, b), (b, a)], "one protected contact, both impulses");
    for key in [hits[0].0, hits[0].1] {
        let driver = derby.driver(key).unwrap();
        assert_eq!((driver.health, driver.damage_dealt, driver.damage_received), (100, 0, 0));
    }
}

#[test]
fn an_off_center_crossing_tips_a_moving_rival_in_the_broadcast_pose() {
    let (closest, hits, _, tipped) = crossing(0.0, 100, false, 2.0);
    assert!(closest < 4.0 && !hits.is_empty(), "the staggered rivals must actually collide");
    assert!(tipped, "on flat ground an offset ram must produce pitch/roll, not only a health change");
}

fn reported_bout() -> DerbyService {
    let rules = DerbyRules { max_drivers: 2, contact_damage_per_unit: 0.01,
        max_damage_per_contact: 200, ..DerbyRules::default() };
    let [human, rival] = HUMANS;
    let car = grid([0.0; 3], [0.0, 1.0]);
    let mut derby = DerbyService::new(1, 39, human, car.clone(), rules, vec![]).unwrap();
    derby.add_human(rival, car).unwrap();
    start(&mut derby);
    derby
}

fn reported_pose(key: ParticipantKey, x: f32, facing: [f32; 2], time: u64) -> Vec<u8> {
    encode_inner(&DerbyMessage::VehiclePose(VehiclePose {
        key, transform_bits: grid([x, 0.0, 0.0], facing).start_transform_bits,
        vector_a_bits: [900.0_f32.to_bits(), 0, 0, 0], vector_b_bits: [0; 4],
        controls_bits: [0; 3], flags: [0; 4], sequence: time,
    })).unwrap()
}

#[test]
fn reported_force_is_bounded_by_observed_closing_speed_not_the_native_impulse_or_velocity_field() {
    let derby = reported_bout();
    let [human, rival] = HUMANS;
    let pose = |key, x, t| reported_pose(key, x, [0.0, 1.0], t);
    let claim = derby_play::hit_for(human, rival, 7_387.0);
    for (start_x, loss) in [(-2.0, 0), (-2.4, 1), (-4.0, 12), (-5.0, 20), (-52.0, 0)] {
        let mut bout = derby.clone();
        bout.handle_client(human, &pose(human, start_x, 4_900), 4_900).unwrap();
        bout.handle_client(rival, &pose(rival, 0.0, 5_000), 5_000).unwrap();
        bout.handle_client(human, &pose(human, -2.0, 5_000), 5_000).unwrap();
        bout.handle_client(human, &claim, 5_001).unwrap();
        bout.handle_client(human, &claim, 5_002).unwrap();
        assert_eq!(bout.driver(rival).unwrap().health, 100 - loss, "approached from {start_x}");
        assert_eq!(bout.driver(human).unwrap().damage_dealt, loss);
        // Stay in the same bumper. Even a new moving pose after cooldown expiry
        // cannot charge the overlap again. A separated second approach can.
        if loss > 0 {
            for (t, x) in [(5_600, -3.5), (5_700, -2.0)] {
                bout.handle_client(human, &pose(human, x, t), t).unwrap();
            }
            bout.handle_client(rival, &pose(rival, 0.0, 5_700), 5_700).unwrap();
            bout.handle_client(human, &claim, 5_701).unwrap();
            assert_eq!(bout.driver(rival).unwrap().health, 100 - loss);
            for (t, x) in [(6_200, -8.0), (6_300, -2.0)] {
                bout.handle_client(human, &pose(human, x, t), t).unwrap();
            }
            bout.handle_client(rival, &pose(rival, 0.0, 6_300), 6_300).unwrap();
            bout.handle_client(human, &claim, 6_301).unwrap();
            assert_eq!(bout.driver(rival).unwrap().health, 80 - loss);
        }
    }
}

#[test]
fn two_authenticated_head_on_reports_settle_both_front_panels_only_once() {
    let mut derby = reported_bout();
    let [a, b] = HUMANS;
    for (key, facing, start, end) in [(a, [1.0, 0.0], -2.5, -1.5), (b, [-1.0, 0.0], 4.0, 1.5)] {
        derby.handle_client(key, &reported_pose(key, start, facing, 4_900), 4_900).unwrap();
        derby.handle_client(key, &reported_pose(key, end, facing, 5_000), 5_000).unwrap();
    }
    // The slower driver reports first. The second driver cannot duplicate the exchange.
    for (a, b) in [(a, b), (b, a)] {
        derby.handle_client(a, &derby_play::hit_for(a, b, 7_387.0), 5_001).unwrap();
    }
    for key in HUMANS {
        let d = derby.driver(key).unwrap();
        assert_eq!((d.health, d.damage_received, d.damage_dealt), (90, 10, 10));
    }
}
