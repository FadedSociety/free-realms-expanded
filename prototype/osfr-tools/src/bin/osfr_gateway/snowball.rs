//! The pond's temporary throw is cosmetic. Neither the aimed GUID nor a
//! client hit report can damage a player, score a match or pay invasion loot.
use super::*;

use osfr_tools::snowfight::SPEED;

pub(super) struct Shot {
    peer: SessionKey,
    target: u64,
    impact_ms: u64,
    packets: [Vec<u8>; 2],
}

impl Shot {
    pub(super) fn stage(
        owner: &Session, world: &SharedWorld, sessions: &SessionMap,
        target: u64, range: u16, now: u64,
    ) -> Option<Self> {
        let me = world.players.get(owner.id)?;
        let other = *world.active_sessions.get(&target)?;
        let peer = *world.session_keys.get(&other)?;
        let to = world.players.get(other)?;
        if me.zone.zone_id != 0 || to.zone != me.zone || !owner.gateway.is_world_loaded()
            || !sessions.get(&peer)?.gateway.is_world_loaded()
            || !world.players.knows_character(owner.id, target)
            || !world.players.knows_character(other, owner.character_guid)
        {
            return None;
        }
        let distance = me.position.iter().zip(to.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        if !distance.is_finite() || distance > f32::from(range).powi(2) { return None; }
        let caster = owner.character_guid;
        let cast = osfr_tools::encounter::wire::cast(caster, caster, 4656);
        let launch = osfr_tools::snowfight::pond_launch(caster, target, now, range);
        Some(Self {
            peer, target, impact_ms: now.saturating_add((distance.sqrt() * 1000. / SPEED) as u64),
            packets: [wrap_application(&cast), wrap_application(&launch)],
        })
    }

    pub(super) fn include_owner(&self, outcome: &mut GatewayOutcome) {
        outcome.replies.extend(self.packets.iter().cloned());
    }

    pub(super) fn publish(self, owner: &Session, world: &SharedWorld, sessions: &mut SessionMap) {
        if let Some(game) = sessions.get_mut(&self.peer).and_then(|s| s.gateway.gameplay_mut()) {
            game.receive_snowball(self.target, self.impact_ms);
        }
        // Directed AddPc caps differ. An observer must know *both* ends.
        let Some(me) = world.players.get(owner.id) else { return };
        for id in world.players.nearby_sessions(me.zone, me.position) {
            if !world.players.knows_character(id, owner.character_guid)
                || world.players.presentation_of(id, self.target).is_none() { continue; }
            let Some(viewer) = world.session_keys.get(&id).and_then(|k| sessions.get_mut(k)) else { continue };
            for packet in &self.packets {
                if let Err(error) = viewer.queue_shared_message(packet) {
                    Server::refuse_field_delivery(viewer, error);
                    break;
                }
            }
        }
    }
}
