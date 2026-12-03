//! Rank is public; a car's route and vulnerability are not. Only a visible target can earn
//! the podium preference. A crown is the same unique, positive score that pays the KO bonus.
use super::*;

pub(super) struct Podium {
    pub(super) weight: [u8; MAX_DERBY_DRIVERS], // 3, 2, 1 for competition ranks 1, 2, 3
    king: Option<usize>,
}

impl DerbyService {
    pub(super) fn podium(&self, keys: &[ParticipantKey]) -> Option<Podium> {
        if self.tactics.podium_pressure_pct == 0 || !self.drivers.values().any(|d| d.state.score > 0 && d.state.connected) { return None; }
        let mut weight = [0; MAX_DERBY_DRIVERS];
        for (i, k) in keys.iter().enumerate() {
            let s = &self.drivers[k].state;
            if s.connected && s.score > 0 {
                let ahead = self.drivers.values().filter(|d| d.state.connected && d.state.score > s.score).count();
                weight[i] = 3u8.saturating_sub(ahead as u8);
            }
        }
        Some(Podium { weight, king: self.unique_leader().and_then(|k| keys.binary_search(&k).ok()) })
    }

    pub(super) fn sees_car(&self, i:usize, j:usize, keys:&[ParticipantKey], at:&[Option<[f32;3]>], now:u64) -> bool {
        let (Some(from), Some(to)) = (at[i], at[j]) else { return false };
        let d = &self.drivers[&keys[j]];
        if d.state.human && !d.pose_at_ms.is_some_and(|t| now.saturating_sub(t) <= self.rules.max_pose_age_ms.min(NPC_CONTACT_WINDOW_MS)) { return false; }
        evasion::visible(from, self.drivers[&keys[i]].facing_xz(), to, self.driving_surface.as_deref(),
            at.iter().enumerate().filter_map(|(k,p)| if k!=i && k!=j { *p } else { None }), self.rules.contact_radius_m * 0.5)
    }

    pub(super) fn assign_finisher(&self, board:&Podium, keys:&[ParticipantKey], at:&[Option<[f32;3]>], cooling:&[bool],
        now:u64, npc:NpcDriving, assignments:&mut [Option<usize>], claims:&mut [u8]) -> Option<(usize, usize)> {
        let j = board.king?;
        let goal = at[j]?;
        let king = &self.drivers[&keys[j]];
        let active = |end:Option<u64>| end.is_some_and(|t| t>now);
        if king.state.health==0 || king.recovery.is_some() || active(king.state.shield_until_ms.max(king.state.ultimate_until_ms))
            || king.state.health > self.rules.max_damage_per_contact
            // Even the most aggressive profile reserves the forced finish for a wounded king.
            // At 100 pressure, at least half the health bar must already be missing.
            || u64::from(king.state.health) * 200 > u64::from(self.rules.start_health) * u64::from(self.tactics.podium_pressure_pct)
        { return None; }
        let speed = king.driving_velocity();
        let radius = self.rules.contact_radius_m;
        let horizon = f32::from(self.tactics.reaction_window_ms)/1000.0 * (1.0 + f32::from(self.tactics.podium_pressure_pct)/100.0);
        let mut best = None;
        for (i, &key) in keys.iter().enumerate() {
            let d = &self.drivers[&key];
            if i==j || cooling[i] || d.state.human || d.state.health==0 || !d.motion.traction() { continue; }
            let Some(from) = at[i] else { continue };
            let (dx,dz)=(goal[0]-from[0],goal[2]-from[2]); let gap=dx.hypot(dz);
            if gap <= radius || (goal[1]-from[1]).abs()>radius { continue; }
            // First t for which the expanding reachable disc touches the moving bumper:
            // |delta + velocity*t| = radius + drive_speed*t. A fast crossing can miss
            // even when the current distance divided by radial speed looks favourable.
            let run=d.sim_speed.max(npc.speed_mps);
            let c=gap*gap-radius*radius;
            let b=dx*speed[0]+dz*speed[2]-radius*run;
            let disc=b*b-c*(speed[0]*speed[0]+speed[2]*speed[2]-run*run);
            if disc<0.0 { continue; }
            let divisor=disc.sqrt()-b;
            if divisor<=0.0 { continue; }
            let t=c/divisor;
            if t>horizon || (goal[1]+speed[1]*t-from[1]).abs()>radius { continue; }
            let intercept=[goal[0]+speed[0]*t,goal[1]+speed[1]*t,goal[2]+speed[2]*t];
            let (nx,nz)=((intercept[0]-from[0])/(radius+run*t),(intercept[2]-from[2])/(radius+run*t));
            let [fx,fz]=d.facing_xz();
            let eta=t+(fx*nx+fz*nz).clamp(-1.0,1.0).acos()/npc.turn_rate_deg_s.to_radians();
            if eta>horizon || !self.sees_car(i,j,keys,at,now) { continue; }
            if self.driving_surface.as_ref().is_some_and(|s| barriers::separated(&s.barriers,from,intercept)) {continue;}
            let Some((impulse,_)) = self.measured_impact([key,keys[j]], [from,intercept], [[run*nx,0.0,run*nz],speed]) else { continue };
            let damage = self.contact_damage(d, king, [from,intercept], impulse, now);
            if damage >= king.state.health && best.is_none_or(|(t,_)| eta<t) { best=Some((eta,i)); }
        }
        let (_,i)=best?;
        if assignments[i]==Some(j) { return Some((i,j)); }
        if claims[j]>self.tactics.flankers && let Some(prev)=assignments.iter().position(|a| *a==Some(j)) {
            assignments[prev]=None; claims[j]-=1;
        }
        if let Some(old)=assignments[i].replace(j) {claims[old]-=1;}
        claims[j]+=1;
        Some((i,j))
    }
}
