//! Shared derby wire builders for the suites that drive a real derby match
//! (`derby_chapter`, `derby_route`, `derby_rows`, `derby_shipped_package`). Test-only.
//!
//! Each builds one client-to-server packet: the family-39 native Go and the 34/x derby
//! inner messages (register, phase, countdown, vehicle hit), exactly as the client sends them.
#![allow(dead_code)]

use osfr_tools::derby::{DerbyMessage, ParticipantKey, VehicleHitReport, encode_inner};

pub fn start_request(instance: i32) -> Vec<u8> {
    let mut bytes = vec![39, 0, 5];
    bytes.extend(instance.to_le_bytes());
    bytes.extend((-1_i32).to_le_bytes());
    bytes.extend((-1_i32).to_le_bytes());
    bytes
}

pub fn register_for(key: ParticipantKey) -> Vec<u8> {
    encode_inner(&DerbyMessage::RegisterPlayer {
        key,
        unknown_key: 0,
    })
    .unwrap()
}

pub fn phase_for(key: ParticipantKey, phase: i32) -> Vec<u8> {
    encode_inner(&DerbyMessage::PlayerPhase { key, phase }).unwrap()
}

pub fn countdown_for(key: ParticipantKey, count: u32) -> Vec<u8> {
    encode_inner(&DerbyMessage::CountdownStatus { key, count }).unwrap()
}

pub fn hit_for(reporter: ParticipantKey, other: ParticipantKey, impact: f32) -> Vec<u8> {
    encode_inner(&DerbyMessage::VehicleHit(VehicleHitReport {
        reporter,
        other,
        impact_bits: impact.to_bits(),
    }))
    .unwrap()
}

/// Score with separated, moving approaches to the actual car, not a stationary
/// overlap and a claimed impact. Use each tick's orientation to approach its rear.
pub fn ram_to_ko<T>(key: ParticipantKey, npc: ParticipantKey, grid: [f32; 3], now: &mut u64,
    frame: usize, mut exchange: impl FnMut(Option<&[u8]>, u64) -> T,
    replies: impl Fn(&T) -> &[Vec<u8>]) -> T {
    use osfr_tools::derby::{decode_inner, VehiclePose};
    for _ in 0..16 {
        *now += 650;
        let tick = exchange(None, *now);
        let pose = replies(&tick).iter().filter_map(|p| p.get(frame..))
            .find_map(|p| match decode_inner(p) {
                Ok(DerbyMessage::VehiclePose(p)) if p.key == npc => Some(p), _ => None,
            });
        let (at, direction) = pose.map_or((grid, [0.0,1.0]), |p| {
            let m = p.transform_bits.map(f32::from_bits);
            let n = m[8].hypot(m[10]);
            ([m[12],m[13],m[14]], if n > 0.001 { [m[8]/n,m[10]/n] } else { [0.0,1.0] })
        });
        let [x,z] = direction;
        for (delay, distance) in [(1,8.0),(121,2.0)] {
            let time = *now + delay;
            let p = VehiclePose { key, transform_bits: [z,0.0,-x,0.0, 0.0,1.0,0.0,0.0, x,0.0,z,0.0,
                at[0]-distance*x,at[1],at[2]-distance*z,1.0].map(f32::to_bits),
                vector_a_bits: [50.0*x,0.0,50.0*z,1.0].map(f32::to_bits),
                vector_b_bits: [0;4],controls_bits:[1_f32.to_bits(),0,0],flags:[0;4],sequence:time };
            exchange(Some(&encode_inner(&DerbyMessage::VehiclePose(p)).unwrap()), time);
        }
        *now += 122;
        let out = exchange(Some(&hit_for(key, npc, 10_000.0)), *now);
        if replies(&out).iter().filter_map(|p| p.get(frame..)).any(|p| matches!(decode_inner(p),
            Ok(DerbyMessage::VehicleState(s)) if s.key == npc && s.health == 0)) { return out; }
    }
    panic!("driver {key:?} did not earn a KO against {npc:?} with fresh rear approaches");
}
