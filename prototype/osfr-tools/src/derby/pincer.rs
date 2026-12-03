//! Opportunistic Derby pincers (R). Rivals do not have teams or share hidden positions:
//! a second driver can take an open side while a visible car is already on a collision course.
use super::{DerbyService, MAX_DERBY_DRIVERS, NpcDriving, ParticipantKey};

impl DerbyService {
    pub(super) fn assign_flanks(&self, keys: &[ParticipantKey], positions: &[Option<[f32; 3]>],
        cooling: &[bool], now: u64, npc: NpcDriving, assignments: &mut [Option<usize>], claims: &mut [u8]) {
        let radius = self.rules.contact_radius_m;
        let horizon = f32::from(self.tactics.reaction_window_ms) / 1000.0;
        let mut covered = [false; MAX_DERBY_DRIVERS];
        let mut engaged = [false; MAX_DERBY_DRIVERS];
        for (i, &key) in keys.iter().enumerate() {
            let lead = &self.drivers[&key];
            if engaged[i] || cooling[i] || lead.state.human || !lead.motion.traction() { continue; }
            let Some(j) = assignments[i].or_else(|| keys.binary_search(&lead.npc_target?).ok()) else { continue };
            let victim = &self.drivers[&keys[j]];
            if covered[j] || !victim.state.connected || victim.recovery.is_some() || victim.state.health == 0
                || victim.state.shield_until_ms.max(victim.state.ultimate_until_ms).is_some_and(|t| t > now) { continue; }
            let (Some(a), Some(b)) = (positions[i], positions[j]) else { continue };
            let dv = victim.driving_velocity();
            let Some((first_lane, eta)) = approach(a, b, lead.driving_velocity(), dv, radius, horizon) else { continue };
            if !self.sees_car(i, j, keys, positions, now) { continue; }
            let mut lanes = [first_lane; MAX_DERBY_DRIVERS];
            let mut n = 1;
            while n < keys.len()-1 && usize::from(claims[j]) + usize::from(assignments[i].is_none()) < 1 + usize::from(self.tactics.flankers) {
                let mut best = None;
                for (k, &other) in keys.iter().enumerate() {
                    if k == i || k == j || engaged[k] || assignments[k].is_some() || cooling[k] { continue; }
                    let candidate = &self.drivers[&other];
                    if candidate.state.human || candidate.state.health == 0 || !candidate.motion.traction() { continue; }
                    let Some(p) = positions[k] else { continue };
                    // Pursue a real side opening, not another car's wake. A helper may turn
                    // toward the interception; leave a lane it cannot reach to a nearer car.
                    let dx = b[0] + dv[0] * eta - p[0];
                    let dz = b[2] + dv[2] * eta - p[2];
                    let gap = dx.hypot(dz);
                    if gap <= radius || (p[1] - b[1]).abs() > radius { continue; }
                    let lane = [dx / gap, dz / gap];
                    if lanes[..n].iter().any(|v| v[0]*lane[0] + v[1]*lane[1] > 0.5) { continue; }
                    let [fx, fz] = candidate.facing_xz();
                    let turn = (fx * lane[0] + fz * lane[1]).clamp(-1.0, 1.0).acos();
                    let travel = (gap - radius) / candidate.sim_speed.max(npc.speed_mps).max(0.1);
                    let arrival = travel + turn / npc.turn_rate_deg_s.to_radians();
                    let error = (arrival - eta).abs();
                    if error <= horizon && best.is_none_or(|(s, _, _)| error < s)
                        && self.sees_car(k, j, keys, positions, now) && self.sees_car(k, i, keys, positions, now) { best = Some((error, k, lane)); }
                }
                let Some((_, k, lane)) = best else { break };
                if assignments[i].replace(j).is_none() { claims[j] += 1; }
                assignments[k] = Some(j); claims[j] += 1;
                engaged[i] = true; engaged[k] = true; covered[j] = true;
                lanes[n] = lane; n += 1;
            }
        }
    }
}

/// Time to first bumper contact under the same swept volume as an actual hit.
fn approach(from: [f32; 3], to: [f32; 3], v: [f32; 3], w: [f32; 3], radius: f32, horizon: f32)
    -> Option<([f32; 2], f32)> {
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let gap = dx.hypot(dz);
    if gap <= radius || dx*v[0] + dz*v[2] <= 0.0 { return None; }
    let advance = |p: [f32;3], v: [f32;3]| std::array::from_fn(|i| p[i] + horizon * v[i]);
    let t = super::pair_contact::entry(from, to, advance(from,v), advance(to,w), radius)?;
    Some(([dx/gap, dz/gap], t * horizon))
}

#[cfg(test)]
mod tests {
    use super::super::*;

    fn car(x: f32, z: f32, fx: f32, fz: f32) -> DerbyVehicleTemplate {
        DerbyVehicleTemplate { name: vec![], definition: vec![1], unknown_flag: false, unknown_value_bits: 0,
            start_transform_bits: [fz,0.0,-fx,0.0, 0.0,1.0,0.0,0.0, fx,0.0,fz,0.0, x,0.0,z,1.0].map(f32::to_bits) }
    }

    fn approach_grid() -> (DerbyService, Vec<ParticipantKey>, NpcDriving) {
        let host = ParticipantKey(1);
        let mut s = DerbyService::new(1,39,host,car(0.,0.,0.,1.), DerbyRules::default(), vec![]).unwrap();
        let roster = [car(0.,-12.,0.,1.), car(-12.,0.,1.,0.), car(12.,0.,-1.,0.)];
        s.set_field(4,None);
        s.set_npc_vehicles(roster.to_vec()).unwrap();
        assert!(s.go());
        s.handle_client(host, &encode_inner(&DerbyMessage::RegisterPlayer {key:host,unknown_key:0}).unwrap(), 100).unwrap();
        let keys: Vec<_> = s.drivers.keys().copied().collect();
        // Same physical approach on every tier. The lead is already committed; assistants
        // arrive from the two open sides and neither can see through an intervening car.
        let npc = NpcDriving { speed_mps:20.,pose_interval_ms:50,spawn_radius_m:0.,turn_rate_deg_s:90.,
            bump_impact:5.,bump_interval_ms:1000,human_chasers:1 };
        for (i, k) in keys.iter().enumerate() {
            let d = s.drivers.get_mut(k).unwrap();
            let template = if i == 0 { car(0.,0.,0.,1.) } else { roster[i-1].clone() };
            let a = template.start_transform_bits.map(f32::from_bits);
            d.pose = Some(VehiclePose { key:*k, transform_bits:template.start_transform_bits,
                vector_a_bits:[a[8]*20.,0.,a[10]*20.,0.].map(f32::to_bits),vector_b_bits:[0;4],
                controls_bits:[0;3],flags:[0;4],sequence:100 });
            d.pose_at_ms=Some(100); d.sim_speed=20.;
            d.motion.place([a[12],0.,a[14]], None, d.pose, a[8].atan2(a[10]));
        }
        (s, keys, npc)
    }

    #[test]
    fn only_visible_converging_lanes_can_join_a_live_ram() {
        let (mut s, keys, npc) = approach_grid();
        let plan = |s:&DerbyService, now| {
            let at:Vec<_> = keys.iter().map(|k| s.drivers[k].pose.as_ref().and_then(pose_position)).collect();
            let mut assignments=[None,Some(0),None,None];
            s.assign_flanks(&keys,&at,&[false;4], now,npc,&mut assignments,&mut [1,0,0,0]);
            assignments
        };
        s.tactics.reaction_window_ms=900;
        assert_eq!(plan(&s,100),[None,Some(0),None,None]);
        s.tactics.flankers=1;
        assert_eq!(plan(&s,100),[None,Some(0),Some(0),None]);
        s.tactics.flankers=2;
        assert_eq!(plan(&s,100),[None,Some(0),Some(0),Some(0)]);
        assert_eq!(plan(&s,100+NPC_CONTACT_WINDOW_MS+1),[None,Some(0),None,None]);
        let flank=s.drivers.get_mut(&keys[2]).unwrap().pose.as_mut().unwrap();
        flank.transform_bits=car(-12.,0.,-1.,0.).start_transform_bits;
        assert_eq!(plan(&s,100),[None,Some(0),None,Some(0)],"no coordination behind the driver's back");
        s.drivers.get_mut(&keys[1]).unwrap().pose.as_mut().unwrap().vector_a_bits=[0.,0.,-20.,0.].map(f32::to_bits);
        assert_eq!(plan(&s,100),[None,Some(0),None,None],"no leader if its relative course is departing");
    }

    #[test]
    fn one_driver_commits_to_a_finishable_crown_not_a_tie_or_a_shield() {
        let (mut s,keys,npc)=approach_grid();
        s.tactics.reaction_window_ms=900;
        s.tactics.podium_pressure_pct=90;
        assert!(s.podium(&keys).is_none(), "no default king at the starting grid");
        for (k,score) in keys.iter().zip([8,5,3,1]) { s.drivers.get_mut(k).unwrap().state.score=score; }
        let board=s.podium(&keys).unwrap();
        assert_eq!(&board.weight[..4], &[3,2,1,0]);
        let plan=|s:&DerbyService,now| {
            let at:Vec<_>=keys.iter().map(|k|s.drivers[k].pose.as_ref().and_then(pose_position)).collect();
            let mut selected=[None;4];
            s.assign_finisher(&s.podium(&keys).unwrap(), &keys,&at,&[false;4],now,npc,&mut selected,&mut [0;4]);
            selected
        };
        assert_eq!(plan(&s,100),[None;4],"a healthy high scorer is not an automatic target");
        s.drivers.get_mut(&keys[0]).unwrap().state.health=1;
        assert_eq!(plan(&s,100),[None,Some(0),None,None],"a visible one-hit crown gets one committed attacker, not the field");
        assert_eq!(plan(&s,100+NPC_CONTACT_WINDOW_MS+1),[None;4],"scoreboard cannot reveal the car");
        s.drivers.get_mut(&keys[0]).unwrap().state.shield_until_ms=Some(1000);
        assert_eq!(plan(&s,100),[None;4]);
        s.drivers.get_mut(&keys[0]).unwrap().state.shield_until_ms=None;
        s.drivers.get_mut(&keys[1]).unwrap().state.score=8;
        assert_eq!(plan(&s,100),[None;4],"tied first has no unique crown");
        s.drivers.get_mut(&keys[1]).unwrap().state.score=9;
        s.drivers.get_mut(&keys[1]).unwrap().state.health=1;
        assert!(plan(&s,100).contains(&Some(1)),"a crowned AI is hunted under the same rules as a human");
    }
}
