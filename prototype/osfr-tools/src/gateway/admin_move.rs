//! L043: the moved character's side of an admin `realm move`. The host stages it on a clone
//! of the target session's gateway and commits it through that session's own
//! `commit_outcome` (pose fanout, membership, save), as it does an instance transfer.

use super::{Gateway, GatewayOutcome, invalid, wrapped};
use crate::{
    character_store::CharacterState,
    dev_teleport,
    movement::{ExpectedDiscontinuity, MovementState, StaffMotion},
};
use std::io;

impl Gateway {
    /// Move this character to an open-world `position`; `rotation` `None` keeps its facing.
    /// An error refuses and stages nothing: still loading, no gameplay, a pose out of bounds,
    /// or anything `Gameplay::admin_relocation` refuses as a 122 rescue would.
    pub fn stage_admin_relocation(
        &mut self,
        position: [f32; 3],
        rotation: Option<[f32; 3]>,
        now_ms: u64,
    ) -> io::Result<GatewayOutcome> {
        if !self.loaded {
            return Err(invalid("it is still loading"));
        }
        let state = CharacterState {
            position,
            rotation: rotation.unwrap_or(self.state.rotation),
            ..self.state.clone()
        };
        state.validate()?;
        let relocation = dev_teleport::Relocation {
            position: state.position,
            rotation: state.rotation,
        };
        let result = self
            .gameplay
            .as_deref_mut()
            .ok_or_else(|| invalid("it has no gameplay session"))?
            .admin_relocation(relocation, &self.state)?;
        // Staged exactly like a relocation in `handle_at`: pose, movement baseline and the
        // expected jump, then the 38/12 location packet (client reader 0x008e66e0).
        self.state = state;
        self.movement_state =
            MovementState::new(self.state.zone_id, self.state.position, self.state.rotation);
        self.expected_discontinuity = Some(ExpectedDiscontinuity::developer_teleport(
            self.state.zone_id,
            self.state.position,
        ));
        self.last_movement_ms = Some(now_ms);
        let mut replies = vec![wrapped(&dev_teleport::location_packet(
            self.state.position,
            self.state.rotation,
        ))];
        replies.extend(result.replies.iter().map(|reply| wrapped(reply)));
        Ok(GatewayOutcome {
            replies,
            state_changed: true,
            // Saved inside the commit, never deferred like a walked pose: a failed save then
            // commits nothing.
            gameplay_changed: true,
            ..GatewayOutcome::default()
        })
    }

    /// G5: put this character where a staff power drives it (spectate, follow, the way back),
    /// in its current zone. Unlike `stage_admin_relocation` nothing refuses a busy or
    /// non-open-world character: the power has checked who may be moved. `motion` is the
    /// standing exemption left in force; `None` leaves the one-use developer-teleport token,
    /// so ordinary movement resumes from here. A pose-only change: the commit defers its save.
    pub fn stage_staff_pose(
        &mut self,
        position: [f32; 3],
        rotation: [f32; 3],
        motion: Option<StaffMotion>,
        now_ms: u64,
    ) -> io::Result<GatewayOutcome> {
        if !self.loaded {
            return Err(invalid("it is still loading"));
        }
        let state = CharacterState {
            position,
            rotation,
            ..self.state.clone()
        };
        state.validate()?;
        let mut replies = vec![wrapped(&dev_teleport::location_packet(position, rotation))];
        if let Some(game) = self.gameplay.as_deref_mut() {
            let seen = game.update_npc_visibility(&state)?;
            replies.extend(seen.iter().map(|reply| wrapped(reply)));
        }
        self.state = state;
        self.movement_state = MovementState::new(self.state.zone_id, position, rotation);
        self.expected_discontinuity = Some(match motion {
            Some(motion) => ExpectedDiscontinuity::staff(motion, self.state.zone_id, position),
            None => ExpectedDiscontinuity::developer_teleport(self.state.zone_id, position),
        });
        self.last_movement_ms = Some(now_ms);
        Ok(GatewayOutcome {
            replies,
            state_changed: true,
            ..GatewayOutcome::default()
        })
    }

    /// G5: put back the pose a spectating session left from, before its logout save, so it
    /// is not saved wherever its target was. Nothing is sent: the session is ending.
    pub fn restore_saved_pose(
        &mut self,
        zone_id: u32,
        position: [f32; 3],
        rotation: [f32; 3],
    ) -> io::Result<()> {
        let state = CharacterState {
            zone_id,
            position,
            rotation,
            ..self.state.clone()
        };
        state.validate()?;
        self.transfer_origin = None;
        self.state = state;
        Ok(())
    }

    /// G5: the standing movement exemption in force, if any.
    pub fn staff_motion(&self) -> Option<StaffMotion> {
        self.expected_discontinuity.as_ref()?.staff_motion()
    }

    /// G5: set the standing exemption at this character's pose, or clear it (`None`). A
    /// pending arrival normally takes priority. A hold in a loaded scene supersedes it
    /// immediately, at the server's committed destination, not the client's next report.
    pub fn set_staff_motion(&mut self, motion: Option<StaffMotion>) -> bool {
        let pending = self.expected_discontinuity.as_ref();
        if pending.is_some_and(|token| token.staff_motion().is_none())
            && !(self.loaded && motion == Some(StaffMotion::Held))
        {
            return motion.is_none();
        }
        self.movement_state.position = self.state.position;
        self.expected_discontinuity = motion.map(|motion| {
            ExpectedDiscontinuity::staff(motion, self.state.zone_id, self.state.position)
        });
        true
    }

    /// L081: an admin GM wheel gift of coins or Station Cash to this character, staged like a
    /// move and committed through this character's own session. An error stages nothing.
    pub fn stage_admin_grant(&mut self, coins: u32, sc: u32) -> io::Result<GatewayOutcome> {
        if !self.loaded {
            return Err(invalid("it is still loading"));
        }
        self.stage_admin_edit(|game| game.admin_grant(coins, sc))
    }

    /// An admin write to this character's gameplay (the L081 gift, G3's character edits),
    /// staged like a move: `edit`'s replies to this client, its 35/6 equip changes to the
    /// players near it, and a save at the commit. An error stages nothing. A session that is
    /// still loading is the caller's to refuse; an offline save has no client to load.
    pub fn stage_admin_edit<E: From<io::Error>>(
        &mut self,
        edit: impl FnOnce(&mut crate::gameplay::Gameplay) -> Result<crate::gameplay::Outcome, E>,
    ) -> Result<GatewayOutcome, E> {
        let game = self
            .gameplay
            .as_deref_mut()
            .ok_or_else(|| invalid("it has no gameplay session"))?;
        let result = edit(game)?;
        Ok(GatewayOutcome {
            replies: result.replies.iter().map(|reply| wrapped(reply)).collect(),
            nearby: result.nearby,
            state_changed: true,
            gameplay_changed: true,
            ..GatewayOutcome::default()
        })
    }
}
