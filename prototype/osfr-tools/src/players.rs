//! Live player sessions and deterministic area-of-interest message fanout.
//!
//! The 35/1 AddPc dispatch and field sequence use native client bytes plus a
//! pinned peer-schema crosswalk. The 35/3 remove and standalone 125 movement
//! layouts follow mapped client readers. Interest limits and fallback AddPc
//! presentation values are reconstructed policy (R).

use crate::{
    abilities::effect_packets::encode_add_composite_effect,
    consumable_effects::encode_update_scale, mounts::MountTail,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const MAX_ADD_PC_MESSAGE_BYTES: usize = 64 * 1024; // (R) local snapshot/output bound.
const ADD_PC_FIXED_INNER_BYTES: usize = 195;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct SessionId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ZoneInstance {
    pub zone_id: u32,
    pub instance_id: u64,
}

impl ZoneInstance {
    /// (R) Registry ids are a checked view of World's allocator, never a second allocator.
    pub fn from_world(
        zone_id: u32,
        instance_id: crate::world::InstanceId,
    ) -> Result<Self, crate::world::WorldError> {
        Ok(Self {
            zone_id,
            instance_id: u64::try_from(instance_id)
                .map_err(|_| crate::world::WorldError::NumericRange("instance id"))?,
        })
    }

    pub fn world_instance_id(self) -> Result<crate::world::InstanceId, crate::world::WorldError> {
        i32::try_from(self.instance_id)
            .map_err(|_| crate::world::WorldError::NumericRange("instance id"))
    }
}

/// Public AddPc presentation built from authenticated character and account
/// state. `attachments_wire` is the existing inventory helper's count plus
/// encoded attachment rows; the registry validates it before storing it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerPresentation {
    /// (R) Binds this snapshot to the authenticated character at registry join.
    pub character_guid: u64,
    pub name_ids: [i32; 3],
    pub first_name: String,
    pub last_name: String,
    pub model: i32,
    pub head: String,
    pub hair: String,
    pub hair_color: i32,
    pub eye_color: i32,
    pub skin_tone: String,
    pub face_paint: String,
    pub model_customization: String,
    /// The 156/3 portrait record's four mapping ids (head, hair, skin tone, face paint), from
    /// `style_cards::Look::portrait_ids`, which owns their order. AddPc does not carry them.
    /// `fotomat` refuses a negative id; no other consumer reads them.
    pub customization_ids: [i32; 4],
    pub max_movement_speed: f32,
    pub underage: bool,
    pub member: bool,
    pub referee: bool,
    pub active_profile: i32,
    /// AddPc +0x170..+0x17c: selected title id, type, name id and icon id.
    pub active_title: [u32; 4],
    pub attachments_wire: Vec<u8>,
    /// The active job's slot-7 weapon definition's wield type (`Inventory::equipped_wield_type`),
    /// 0 without a weapon; `validate` refuses negatives. Late joiners get it through
    /// `set_presentation`; current viewers get the live 35/6.
    pub wield_type: i32,
    /// Public visual state, fed by `consumable_effects::Visual` (`Gateway::player_presentation`):
    /// the temporary model a live consumable transform shows, 0 when none. Written at the AddPc
    /// temporary-model slot (client reader `0091aa10` stores it at +324); `validate` refuses a
    /// negative value. A live boombox transform is a separate layer
    /// (`PlayerRegistry::temporary_models`) and overrides this value in AddPc while it is applied.
    pub temporary_model: i32,
    /// Public visual state, fed by `consumable_effects::Visual`: the model scale, 1.0 when normal.
    /// A late viewer needs the 35/13 follow-up only when this is not 1.0; `validate` refuses a
    /// non-finite or non-positive value.
    pub scale: f32,
    /// Public visual state, fed by `consumable_effects::Visual`: one (world tag, composite effect
    /// id) pair per started aura, each followed by its own 35/41. `validate` refuses a
    /// non-positive pair and bounds the list.
    pub auras: Vec<(i32, i32)>,
}

impl Default for PlayerPresentation {
    fn default() -> Self {
        Self {
            character_guid: 0,
            name_ids: [0; 3], // (R) literal-name mode until identity metadata is supplied.
            first_name: String::new(),
            last_name: String::new(),
            model: 0, // (R) compatibility value when no presentation was supplied.
            head: String::new(),
            hair: String::new(),
            hair_color: 0, // (R) compatibility value when no presentation was supplied.
            eye_color: 0,  // (R) compatibility value when no presentation was supplied.
            skin_tone: String::new(),
            face_paint: String::new(),
            model_customization: String::new(),
            customization_ids: [0; 4], // (R) no mapping ids until the gateway supplies a look.
            max_movement_speed: 10.0,  // (R) matches the gateway's reconstructed base speed.
            underage: false,           // (R) display default only.
            member: false,             // (R) display default only.
            referee: false,            // (R) display default; never grants a server role.
            active_profile: 0, // (R) compatibility profile until gateway supplies the active one.
            active_title: [0; 4],
            attachments_wire: vec![0; 4], // (R) no active-profile attachments.
            wield_type: 0,     // (R) no equipped-weapon value supplied.
            temporary_model: 0, // (R) no transform.
            scale: 1.0,        // normal size; only a live Scale effect changes it.
            auras: Vec::new(), // no started aura.
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// Reconstructed area-of-interest policy (R): inclusive 3D radius and a
/// per-viewer cap ordered by distance, then session id.
pub struct InterestPolicy {
    radius: f32,
    max_visible_count: usize,
}

impl InterestPolicy {
    pub fn new(radius: f32, max_visible_count: usize) -> Result<Self, RegistryError> {
        if !radius.is_finite() || radius < 0.0 {
            return Err(RegistryError::InvalidPolicy);
        }
        Ok(Self {
            radius,
            max_visible_count,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSession {
    pub session_id: SessionId,
    pub account_guid: u64,
    pub character_guid: u64,
    pub zone: ZoneInstance,
    pub position: [f32; 3],
    pub heading: f32,
    pub presentation: PlayerPresentation,
    pub movement_state: u8,
    pub movement_unknown: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MessageKind {
    Spawn,
    Position,
    Despawn,
    /// T512: the 35/13 scale or 35/41 aura a viewer gets right after a subject's `Spawn`.
    Visual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboundMessage {
    pub recipient: SessionId,
    pub kind: MessageKind,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegistryError {
    InvalidPolicy,
    InvalidPose,
    InvalidPresentation,
    InvalidGuid,
    SessionAlreadyActive,
    GuidAlreadyBound,
    UnknownSession,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPolicy => f.write_str("invalid player interest policy"),
            Self::InvalidPose => f.write_str("player pose contains a non-finite value"),
            Self::InvalidPresentation => f.write_str("invalid player presentation snapshot"),
            Self::InvalidGuid => f.write_str("account and character GUIDs must be nonzero"),
            Self::SessionAlreadyActive => f.write_str("session is already active"),
            Self::GuidAlreadyBound => f.write_str("GUID is already bound to another session"),
            Self::UnknownSession => f.write_str("session is not active"),
        }
    }
}

impl std::error::Error for RegistryError {}

#[derive(Clone, Debug, Default)]
struct VisibleView {
    members: BTreeSet<SessionId>,
    // Exact worst selected (distance squared, session id), including ties (R).
    cutoff: Option<(f64, SessionId)>,
}

#[derive(Clone, Debug)]
pub struct PlayerRegistry {
    policy: InterestPolicy,
    sessions: BTreeMap<SessionId, PlayerSession>,
    // (R) At most one live session may own its account or its character. Account
    // ids and character GUIDs are separate counters that both start at 1, so they
    // need separate maps (W103: one map let account 2 block character 2).
    account_owners: BTreeMap<u64, SessionId>,
    character_owners: BTreeMap<u64, SessionId>,
    // (R) Uniform 3D broad phase; exact distance and directed caps are unchanged.
    cells: BTreeMap<(ZoneInstance, [i64; 3]), BTreeSet<SessionId>>,
    // Cached directed nearest sets; bounded by the existing per-viewer cap (R).
    views: BTreeMap<SessionId, VisibleView>,
    // W167: the ride a seated player shows in later AddPc frames (the native pending-mount
    // block). Absent means `MountTail::NONE`.
    mounts: BTreeMap<SessionId, MountTail>,
    // T492: the temporary appearance (+0x144) a live boombox transform put on a session, for
    // later AddPc frames. Session-only: never saved, dropped with the session, 0 means none.
    // Separate from `PlayerSession::presentation.temporary_model` (a consumable transform);
    // `build_add_pc` prefers this layer while it is applied and falls back to the consumable.
    temporary_models: BTreeMap<SessionId, i32>,
    // Guilds: the guild guid later AddPc frames carry for this session (the counted key/pair
    // list the client reader `0091aa10` drains into +328; the name tag asks 129/14 for the
    // name). Session-only: the guild store owns membership, the gateway mirrors it here.
    guilds: BTreeMap<SessionId, u64>,
    // Transient hand and overhead overrides, dropped on leave or instance change.
    farm_visuals: BTreeMap<SessionId, crate::farming::FarmVisuals>,
    // G5: staff characters no other viewer may select (`gm_powers` invisible and spectate).
    // Keyed by character, not session, so it survives zoning (leave then join); the host
    // clears it when the session ends.
    hidden: BTreeSet<u64>,
}

impl PlayerRegistry {
    pub fn new(policy: InterestPolicy) -> Self {
        Self {
            policy,
            sessions: BTreeMap::new(),
            account_owners: BTreeMap::new(),
            character_owners: BTreeMap::new(),
            cells: BTreeMap::new(),
            views: BTreeMap::new(),
            mounts: BTreeMap::new(),
            temporary_models: BTreeMap::new(),
            guilds: BTreeMap::new(),
            farm_visuals: BTreeMap::new(),
            hidden: BTreeSet::new(),
        }
    }

    /// G5: hide `character_guid` from every other viewer, or show it again. A viewer that saw
    /// it gets the 35/3 removal now (a hidden subject never ranks); one in range gets the AddPc
    /// when it is shown. The character keeps its own view of everyone else.
    pub fn set_hidden(&mut self, character_guid: u64, hidden: bool) -> Vec<OutboundMessage> {
        let changed = if hidden {
            self.hidden.insert(character_guid)
        } else {
            self.hidden.remove(&character_guid)
        };
        let Some(subject) = self.character_owners.get(&character_guid).copied() else {
            return Vec::new();
        };
        let Some(player) = self.sessions.get(&subject).filter(|_| changed) else {
            return Vec::new();
        };
        let affected = self.nearby(player.zone, player.position);
        self.refresh_views(subject, &affected, None, false)
    }

    /// G5: drop the flag without telling anyone, for a session about to `leave`: nobody holds
    /// the hidden character in view, so the leave has nothing to remove either.
    pub fn forget_hidden(&mut self, character_guid: u64) {
        self.hidden.remove(&character_guid);
    }

    pub fn is_hidden(&self, character_guid: u64) -> bool {
        self.hidden.contains(&character_guid)
    }

    fn hidden_session(&self, id: SessionId) -> bool {
        self.sessions
            .get(&id)
            .is_some_and(|player| self.hidden.contains(&player.character_guid))
    }

    pub fn get(&self, session_id: SessionId) -> Option<&PlayerSession> {
        self.sessions.get(&session_id)
    }

    /// Whether `session_id` is in the live registry; false immediately after `leave`.
    pub fn contains(&self, session_id: SessionId) -> bool {
        self.sessions.contains_key(&session_id)
    }

    /// (R) Read-only grid query, independent of directed PC visibility caps.
    pub fn nearby_sessions(&self, zone: ZoneInstance, position: [f32; 3]) -> BTreeSet<SessionId> {
        if !position.iter().all(|v| v.is_finite()) {
            return BTreeSet::new();
        }
        self.nearby(zone, position)
    }

    /// Every session in `zone`, whatever its distance (a zone-wide announcement; a scan, so for
    /// rare events only).
    pub fn sessions_in(&self, zone: ZoneInstance) -> impl Iterator<Item = &PlayerSession> {
        self.sessions
            .values()
            .filter(move |session| session.zone == zone)
    }

    /// (T552) The nearest session within `radius` m of `position` (3D, like the directed
    /// view cutoff) that `accept` allows, ties broken by character GUID then session id, so
    /// every caller resolves the same one. The grid supplies candidates; the result says
    /// nothing about what any viewer may know (see [`Self::knows_character`]).
    pub fn nearest_session(
        &self,
        zone: ZoneInstance,
        position: [f32; 3],
        radius: f32,
        mut accept: impl FnMut(&PlayerSession) -> bool,
    ) -> Option<&PlayerSession> {
        let limit = f64::from(radius).powi(2);
        self.nearby_sessions(zone, position)
            .into_iter()
            .filter_map(|id| self.sessions.get(&id))
            .filter(|player| !self.hidden.contains(&player.character_guid) && accept(player))
            .map(|player| (distance_squared(position, player.position), player))
            .filter(|(distance, _)| *distance <= limit)
            .min_by(|(left, a), (right, b)| {
                left.total_cmp(right)
                    .then(a.character_guid.cmp(&b.character_guid))
                    .then(a.session_id.0.cmp(&b.session_id.0))
            })
            .map(|(_, player)| player)
    }

    /// A PC reference is safe only after this viewer's directed AddPc.
    pub fn knows_character(&self, viewer: SessionId, character: u64) -> bool {
        self.character_owners.get(&character).is_some_and(|owner| {
            self.views
                .get(&viewer)
                .is_some_and(|view| view.members.contains(owner))
        })
    }

    /// The presentation `viewer` may see for `character`: its own record, or a character the
    /// viewer already knows (its directed AddPc). `None` must send no reply and store nothing;
    /// this is the Fotomat 156/2 visibility rule.
    pub fn presentation_of(
        &self,
        viewer: SessionId,
        character: u64,
    ) -> Option<&PlayerPresentation> {
        let owner = *self.character_owners.get(&character)?;
        if owner != viewer && !self.knows_character(viewer, character) {
            return None;
        }
        self.sessions
            .get(&owner)
            .map(|session| &session.presentation)
    }

    pub fn join(
        &mut self,
        session_id: SessionId,
        account_guid: u64,
        character_guid: u64,
        zone: ZoneInstance,
        position: [f32; 3],
        heading: f32,
    ) -> Result<Vec<OutboundMessage>, RegistryError> {
        let mut presentation = PlayerPresentation::default();
        presentation.character_guid = character_guid;
        self.join_with_presentation(
            session_id,
            account_guid,
            character_guid,
            zone,
            position,
            heading,
            presentation,
        )
    }

    /// Join with the authenticated snapshot used to build the subject's 35/1
    /// AddPc. The legacy `join` wrapper remains for callers awaiting gateway
    /// wiring and supplies only the explicit reconstructed fallback (R).
    pub fn join_with_presentation(
        &mut self,
        session_id: SessionId,
        account_guid: u64,
        character_guid: u64,
        zone: ZoneInstance,
        position: [f32; 3],
        heading: f32,
        presentation: PlayerPresentation,
    ) -> Result<Vec<OutboundMessage>, RegistryError> {
        validate_identity(account_guid, character_guid)?;
        validate_pose(position, heading)?;
        presentation.validate(character_guid)?;
        if self.sessions.contains_key(&session_id) {
            return Err(RegistryError::SessionAlreadyActive);
        }
        for (owners, guid) in [
            (&self.account_owners, account_guid),
            (&self.character_owners, character_guid),
        ] {
            if owners.get(&guid).is_some_and(|owner| *owner != session_id) {
                return Err(RegistryError::GuidAlreadyBound);
            }
        }

        let mut affected = self.nearby(zone, position);
        affected.insert(session_id);
        self.insert_cell(session_id, zone, position);
        self.sessions.insert(
            session_id,
            PlayerSession {
                session_id,
                account_guid,
                character_guid,
                zone,
                position,
                heading,
                presentation,
                movement_state: 0,   // (R) no accepted movement report yet.
                movement_unknown: 0, // (R) no accepted movement report yet.
            },
        );
        self.account_owners.insert(account_guid, session_id);
        self.character_owners.insert(character_guid, session_id);
        Ok(self.refresh_views(session_id, &affected, None, false))
    }

    pub fn leave(&mut self, session_id: SessionId) -> Vec<OutboundMessage> {
        // (R) Repeated disconnect notifications are idempotent.
        let Some(removed) = self.sessions.get(&session_id).cloned() else {
            return Vec::new();
        };
        let affected = self.nearby(removed.zone, removed.position);
        self.remove_cell(session_id, removed.zone, removed.position);
        self.sessions.remove(&session_id);
        self.views.remove(&session_id);
        self.mounts.remove(&session_id);
        self.temporary_models.remove(&session_id);
        self.guilds.remove(&session_id);
        self.farm_visuals.remove(&session_id);
        for (owners, guid) in [
            (&mut self.account_owners, removed.account_guid),
            (&mut self.character_owners, removed.character_guid),
        ] {
            if owners.get(&guid) == Some(&session_id) {
                owners.remove(&guid);
            }
        }
        self.refresh_views(session_id, &affected, Some(&removed), false)
    }

    /// W167: set or clear the ride shown in this player's future AddPc frames. Nobody is messaged:
    /// players who already see the rider got the ride actor and 168/2 when it was boarded.
    pub fn set_mount(&mut self, session_id: SessionId, mount: MountTail) {
        if !self.sessions.contains_key(&session_id) {
            return;
        }
        if mount == MountTail::NONE {
            self.mounts.remove(&session_id);
        } else {
            self.mounts.insert(session_id, mount);
        }
    }

    /// Whether this player is seated on a ride right now (a summoned ride they have not boarded
    /// carries no seat, so it does not count).
    pub fn is_mounted(&self, session_id: SessionId) -> bool {
        self.mounts.contains_key(&session_id)
    }

    pub fn has_temporary_model(&self, session_id: SessionId) -> bool {
        self.temporary_models.contains_key(&session_id)
    }

    /// Update the timed appearance for viewers arriving after this cast.
    pub fn set_consumable_visual(&mut self, session_id: SessionId, visual: crate::consumable_effects::Visual) {
        if let Some(player) = self.sessions.get_mut(&session_id) {
            player.presentation.set_visual(visual);
        }
    }
    /// T492: set the temporary model later AddPc frames carry for this session (client writer
    /// `0091adcf` writes it at +0x144). `0` (or less) clears it. Session-only and idempotent; an
    /// unknown session is ignored. Current viewers are sent 35/14 or 35/15 by the caller instead.
    /// This is the boombox layer: while non-zero it overrides the consumable visual in AddPc.
    pub fn set_temporary_model(&mut self, session_id: SessionId, model: i32) {
        if !self.sessions.contains_key(&session_id) {
            return;
        }
        if model <= 0 {
            self.temporary_models.remove(&session_id);
        } else {
            self.temporary_models.insert(session_id, model);
        }
    }

    /// Later viewers need the current hand and icon after the farmer's AddPc.
    pub fn set_farm_visuals(&mut self, session: SessionId, visuals: crate::farming::FarmVisuals) {
        if visuals == crate::farming::FarmVisuals::default() {
            self.farm_visuals.remove(&session);
        } else if self.sessions.contains_key(&session) {
            self.farm_visuals.insert(session, visuals);
        }
    }

    /// Guilds: set or clear (0) the guild guid later AddPc frames carry for this session. Nobody
    /// is messaged; current viewers get 129/31 from the caller. An unknown session is ignored.
    pub fn set_guild(&mut self, session_id: SessionId, guild_guid: u64) {
        if !self.sessions.contains_key(&session_id) {
            return;
        }
        if guild_guid == 0 {
            self.guilds.remove(&session_id);
        } else {
            self.guilds.insert(session_id, guild_guid);
        }
    }

    /// The guild guid this session's AddPc frames carry, 0 when none.
    pub fn guild_of(&self, session_id: SessionId) -> u64 {
        self.guilds.get(&session_id).copied().unwrap_or(0)
    }

    /// Drop every temporary model (T492). The boombox tick panicked after changing some, and its
    /// boxes are gone, so no stale model may survive into a later AddPc frame.
    pub fn clear_temporary_models(&mut self) {
        self.temporary_models.clear();
    }

    /// T027: replace a joined player's public snapshot after a live outfit or job change, so a
    /// viewer who meets them later gets the current look in AddPc. Current viewers are told by
    /// the gameplay 35/6 or 35/7 packet instead.
    pub fn set_presentation(
        &mut self,
        session_id: SessionId,
        presentation: PlayerPresentation,
    ) -> Result<(), RegistryError> {
        let Some(player) = self.sessions.get(&session_id) else {
            return Err(RegistryError::UnknownSession);
        };
        presentation.validate(player.character_guid)?;
        self.sessions.get_mut(&session_id).unwrap().presentation = presentation;
        Ok(())
    }

    /// Change pose and/or zone while preserving accepted relay bytes. Interest
    /// radius and visible-count rules are reconstructed policy (R).
    pub fn update_pose(
        &mut self,
        session_id: SessionId,
        zone: ZoneInstance,
        position: [f32; 3],
        heading: f32,
    ) -> Result<Vec<OutboundMessage>, RegistryError> {
        let (state, unknown) = self
            .sessions
            .get(&session_id)
            .map(|player| (player.movement_state, player.movement_unknown))
            .unwrap_or((0, 0));
        self.update_pose_with_state(session_id, zone, position, heading, state, unknown)
    }

    /// Store bytes accepted for this session after GUID and pose validation.
    /// They are opaque protocol state; every u8 value is preserved as-is (R).
    pub fn update_pose_with_state(
        &mut self,
        session_id: SessionId,
        zone: ZoneInstance,
        position: [f32; 3],
        heading: f32,
        state: u8,
        unknown: u8,
    ) -> Result<Vec<OutboundMessage>, RegistryError> {
        validate_pose(position, heading)?;
        let Some(current) = self.sessions.get(&session_id) else {
            return Err(RegistryError::UnknownSession);
        };
        if current.zone == zone
            && current.position == position
            && current.heading == heading
            && current.movement_state == state
            && current.movement_unknown == unknown
        {
            return Ok(Vec::new());
        }

        let mut affected = self.nearby(current.zone, current.position);
        affected.extend(self.nearby(zone, position));
        affected.insert(session_id);
        let old_cell = (current.zone, self.cell(current.position));
        let new_cell = (zone, self.cell(position));
        let zone_changed = current.zone != zone;
        if old_cell != new_cell {
            let (old_zone, old_position) = (current.zone, current.position);
            self.remove_cell(session_id, old_zone, old_position);
            self.insert_cell(session_id, zone, position);
        }
        if zone_changed {
            // A boombox transform ends with its scene. Clear the AddPc layer now: a viewer in
            // the new zone must not see the old model before the next box tick notices.
            self.temporary_models.remove(&session_id);
            self.farm_visuals.remove(&session_id);
        }
        let changed = self.sessions.get_mut(&session_id).unwrap();
        changed.zone = zone;
        changed.position = position;
        changed.heading = heading;
        changed.movement_state = state;
        changed.movement_unknown = unknown;
        Ok(self.refresh_views(session_id, &affected, None, true))
    }

    fn cell(&self, position: [f32; 3]) -> [i64; 3] {
        // Zero-radius policy only sees coincident positions. Unit cells avoid
        // division by zero. Saturating casts keep every finite pose valid.
        let width = if self.policy.radius == 0.0 {
            1.0
        } else {
            f64::from(self.policy.radius)
        };
        position.map(|value| (f64::from(value) / width).floor() as i64)
    }

    fn insert_cell(&mut self, id: SessionId, zone: ZoneInstance, position: [f32; 3]) {
        self.cells
            .entry((zone, self.cell(position)))
            .or_default()
            .insert(id);
    }

    fn remove_cell(&mut self, id: SessionId, zone: ZoneInstance, position: [f32; 3]) {
        let key = (zone, self.cell(position));
        if let Some(occupants) = self.cells.get_mut(&key) {
            occupants.remove(&id);
            if occupants.is_empty() {
                self.cells.remove(&key);
            }
        }
    }

    fn nearby(&self, zone: ZoneInstance, position: [f32; 3]) -> BTreeSet<SessionId> {
        let cell = self.cell(position);
        let mut nearby = BTreeSet::new();
        // One guard cell beyond the usual adjacent cells preserves the old
        // inclusive f64 radius when subtraction rounds at a cell boundary:
        // e.g. -f32::from_bits(1) and radius=100 are distance 100 in f64.
        // checked_add handles saturated coordinates without overflow/panics.
        for dx in -2..=2 {
            for dy in -2..=2 {
                for dz in -2..=2 {
                    let (Some(x), Some(y), Some(z)) = (
                        cell[0].checked_add(dx),
                        cell[1].checked_add(dy),
                        cell[2].checked_add(dz),
                    ) else {
                        continue;
                    };
                    if let Some(occupants) = self.cells.get(&(zone, [x, y, z])) {
                        nearby.extend(occupants);
                    }
                }
            }
        }
        // Only viewers within the old/new radius can change their directed
        // selection. Broad-phase false positives need no visibility rebuild.
        let radius_squared = f64::from(self.policy.radius).powi(2);
        nearby
            .retain(|id| distance_squared(position, self.sessions[id].position) <= radius_squared);
        nearby
    }

    fn visible_set(&self, viewer: &PlayerSession) -> VisibleView {
        // (R) Visibility is directed under a per-viewer cap. Distance ties use
        // session id, and the radius boundary is included.
        let cap = self.policy.max_visible_count;
        if cap == 0 {
            return VisibleView::default();
        }
        let mut candidates: Vec<_> = self
            .nearby(viewer.zone, viewer.position)
            .into_iter()
            .filter(|id| *id != viewer.session_id && !self.hidden_session(*id))
            .map(|id| {
                (
                    distance_squared(viewer.position, self.sessions[&id].position),
                    id,
                )
            })
            .collect();
        if candidates.len() > cap {
            candidates.select_nth_unstable_by(cap, rank_cmp);
            candidates.truncate(cap);
        }
        VisibleView {
            cutoff: candidates.iter().copied().max_by(rank_cmp),
            members: candidates.into_iter().map(|(_, id)| id).collect(),
        }
    }

    fn refresh_views(
        &mut self,
        subject: SessionId,
        affected: &BTreeSet<SessionId>,
        removed: Option<&PlayerSession>,
        updated: bool,
    ) -> Vec<OutboundMessage> {
        let mut messages = Vec::new();
        let cap = self.policy.max_visible_count;
        for &id in affected {
            let Some(viewer) = self.sessions.get(&id) else {
                continue;
            };
            let mut old = self.views.remove(&id).unwrap_or_default();
            let selected = old.members.contains(&subject);
            let rank = self
                .sessions
                .get(&subject)
                .filter(|p| p.zone == viewer.zone && p.session_id != id)
                .filter(|p| !self.hidden.contains(&p.character_guid))
                .map(|p| (distance_squared(viewer.position, p.position), subject))
                .filter(|(distance, _)| *distance <= f64::from(self.policy.radius).powi(2));
            // Only this subject changed. Invisible subjects outside the cutoff,
            // and selected subjects staying inside it, cannot change membership.
            // ponytail: an outward selected move rebuilds local candidates; no
            // quadratic all-neighbour rank cache. Cost depends on cap crossings.
            let rerank = id == subject
                || if selected {
                    rank.is_none_or(|rank| {
                        old.members.len() >= cap
                            && old
                                .cutoff
                                .is_some_and(|cutoff| rank_cmp(&rank, &cutoff).is_gt())
                    })
                } else {
                    cap > 0
                        && rank.is_some_and(|rank| {
                            old.members.len() < cap
                                || old
                                    .cutoff
                                    .is_some_and(|cutoff| rank_cmp(&rank, &cutoff).is_lt())
                        })
                };
            if rerank {
                let current = self.visible_set(viewer);
                self.diff_messages(
                    &mut messages,
                    id,
                    removed,
                    &old.members,
                    &current.members,
                    updated.then_some(subject),
                );
                self.views.insert(id, current);
            } else {
                // A retained cutoff subject can move inward. Refresh its exact
                // cutoff, or a later entrant could displace the wrong subject.
                if selected
                    && old.cutoff.is_some_and(|cutoff| {
                        cutoff.1 == subject
                            || rank.is_some_and(|rank| rank_cmp(&rank, &cutoff).is_gt())
                    })
                {
                    old.cutoff = old
                        .members
                        .iter()
                        .map(|&id| {
                            (
                                distance_squared(viewer.position, self.sessions[&id].position),
                                id,
                            )
                        })
                        .max_by(rank_cmp);
                }
                if updated && selected {
                    messages.push(OutboundMessage {
                        recipient: id,
                        kind: MessageKind::Position,
                        bytes: build_position_update(&self.sessions[&subject]),
                    });
                }
                self.views.insert(id, old);
            }
        }
        messages
    }

    fn diff_messages(
        &self,
        messages: &mut Vec<OutboundMessage>,
        viewer: SessionId,
        removed: Option<&PlayerSession>,
        old_view: &BTreeSet<SessionId>,
        current_view: &BTreeSet<SessionId>,
        updated_session: Option<SessionId>,
    ) {
        for subject in old_view.difference(current_view) {
            if let Some(player) = self
                .sessions
                .get(subject)
                .or_else(|| removed.filter(|player| player.session_id == *subject))
            {
                messages.push(OutboundMessage {
                    recipient: viewer,
                    kind: MessageKind::Despawn,
                    bytes: build_remove_player(player.character_guid),
                });
            }
        }
        for subject in current_view.difference(old_view) {
            if let Some(player) = self.sessions.get(subject) {
                let mount = self.mounts.get(subject).copied().unwrap_or(MountTail::NONE);
                let temporary = self.temporary_models.get(subject).copied().unwrap_or(0);
                let guild = self.guilds.get(subject).copied().unwrap_or(0);
                messages.push(OutboundMessage {
                    recipient: viewer,
                    kind: MessageKind::Spawn,
                    bytes: build_add_pc(player, mount, temporary, guild),
                });
                if let Some(visuals) = self.farm_visuals.get(subject) {
                    let actor = player.character_guid;
                    let profile = player.presentation.active_profile;
                    for bytes in [
                        visuals.hand.and_then(|tool| crate::farming::tool_packet(actor, profile, tool)),
                        visuals.icon.and_then(|icon| crate::npc_notifications::encode_add(&[(actor, icon)])),
                    ].into_iter().flatten() {
                        messages.push(OutboundMessage {
                            recipient: viewer,
                            kind: MessageKind::Visual,
                            bytes: tunnel(&bytes),
                        });
                    }
                }
                messages.extend(build_visual_followups(player).into_iter().map(|bytes| {
                    OutboundMessage {
                        recipient: viewer,
                        kind: MessageKind::Visual,
                        bytes,
                    }
                }));
            }
        }
        if let Some(updated) = updated_session {
            if current_view.contains(&updated) && old_view.contains(&updated) {
                if let Some(player) = self.sessions.get(&updated) {
                    messages.push(OutboundMessage {
                        recipient: viewer,
                        kind: MessageKind::Position,
                        bytes: build_position_update(player),
                    });
                }
            }
        }
    }
}

fn rank_cmp(left: &(f64, SessionId), right: &(f64, SessionId)) -> std::cmp::Ordering {
    left.0
        .total_cmp(&right.0)
        .then_with(|| left.1.cmp(&right.1))
}

fn validate_identity(account_guid: u64, character_guid: u64) -> Result<(), RegistryError> {
    // (R) Zero is reserved as an invalid account or character identity.
    if account_guid == 0 || character_guid == 0 {
        return Err(RegistryError::InvalidGuid);
    }
    Ok(())
}

fn validate_pose(position: [f32; 3], heading: f32) -> Result<(), RegistryError> {
    if position.into_iter().any(|value| !value.is_finite()) || !heading.is_finite() {
        return Err(RegistryError::InvalidPose);
    }
    Ok(())
}

impl PlayerPresentation {
    fn validate(&self, character_guid: u64) -> Result<(), RegistryError> {
        if self.character_guid != character_guid
            || !self.max_movement_speed.is_finite()
            || self.max_movement_speed < 0.0
            || self.wield_type < 0
            || self.temporary_model < 0
            || !self.scale.is_finite()
            || self.scale <= 0.0
            || self.auras.len() > 32 // (R) local sanity bound; the stack has one aura slot.
            || self
                .auras
                .iter()
                .any(|(tag, composite)| *tag <= 0 || *composite <= 0)
        {
            return Err(RegistryError::InvalidPresentation);
        }

        let mut message_bytes = ADD_PC_FIXED_INNER_BYTES + 7;
        for value in [
            &self.first_name,
            &self.last_name,
            &self.head,
            &self.hair,
            &self.skin_tone,
            &self.face_paint,
            &self.model_customization,
        ] {
            i32::try_from(value.len()).map_err(|_| RegistryError::InvalidPresentation)?;
            message_bytes = message_bytes
                .checked_add(value.len())
                .ok_or(RegistryError::InvalidPresentation)?;
        }

        let attachment_rows_bytes = validate_attachment_wire(&self.attachments_wire)?;
        message_bytes = message_bytes
            .checked_add(attachment_rows_bytes)
            .ok_or(RegistryError::InvalidPresentation)?;
        if message_bytes > MAX_ADD_PC_MESSAGE_BYTES {
            return Err(RegistryError::InvalidPresentation);
        }
        Ok(())
    }

    /// The public visual state of `consumable_effects::Visual`: the temporary model, the scale
    /// and the started auras. `Gateway::player_presentation` fills it whenever it rebuilds the
    /// AddPc snapshot; a late viewer then gets the follow-ups in `build_visual_followups`.
    pub fn set_visual(&mut self, visual: crate::consumable_effects::Visual) {
        self.temporary_model = visual.temporary_model;
        self.scale = visual.scale;
        self.auras = visual.auras;
    }

    /// The model the client shows the character as: a live transform's temporary model when one
    /// is set, else the character's own model. The transform replaces the actor rather than its
    /// base model: the 35/14 case (`00930283`) applies it through `0096bd90`
    /// (`ProxiedCharacter::SwitchToTemporaryAppearance`), and a late viewer gets the same model in
    /// the AddPc temporary-appearance slot (reader `0091aa10`). Any rule keyed by the model an
    /// actor plays, such as a boombox dance table, must use this, not `model`.
    pub fn display_model(&self) -> i32 {
        if self.temporary_model != 0 {
            self.temporary_model
        } else {
            self.model
        }
    }
}

fn validate_attachment_wire(bytes: &[u8]) -> Result<usize, RegistryError> {
    if bytes.len() > MAX_ADD_PC_MESSAGE_BYTES {
        return Err(RegistryError::InvalidPresentation);
    }
    let mut offset = 0;
    let count = usize::try_from(read_attachment_i32(bytes, &mut offset)?)
        .map_err(|_| RegistryError::InvalidPresentation)?;
    let available_rows = bytes.len().saturating_sub(4) / 24;
    if count > available_rows {
        return Err(RegistryError::InvalidPresentation);
    }

    for _ in 0..count {
        for _ in 0..3 {
            let length = usize::try_from(read_attachment_i32(bytes, &mut offset)?)
                .map_err(|_| RegistryError::InvalidPresentation)?;
            let start = offset;
            let end = offset
                .checked_add(length)
                .filter(|end| *end <= bytes.len())
                .ok_or(RegistryError::InvalidPresentation)?;
            std::str::from_utf8(&bytes[start..end])
                .map_err(|_| RegistryError::InvalidPresentation)?;
            offset = end;
        }
        offset = offset
            .checked_add(12)
            .filter(|end| *end <= bytes.len())
            .ok_or(RegistryError::InvalidPresentation)?;
    }
    if offset != bytes.len() {
        return Err(RegistryError::InvalidPresentation);
    }
    Ok(bytes.len() - 4)
}

fn read_attachment_i32(bytes: &[u8], offset: &mut usize) -> Result<i32, RegistryError> {
    let end = offset
        .checked_add(4)
        .filter(|end| *end <= bytes.len())
        .ok_or(RegistryError::InvalidPresentation)?;
    let value = i32::from_le_bytes(
        bytes[*offset..end]
            .try_into()
            .map_err(|_| RegistryError::InvalidPresentation)?,
    );
    *offset = end;
    Ok(value)
}

fn distance_squared(left: [f32; 3], right: [f32; 3]) -> f64 {
    let dx = f64::from(left[0]) - f64::from(right[0]);
    let dy = f64::from(left[1]) - f64::from(right[1]);
    let dz = f64::from(left[2]) - f64::from(right[2]);
    dx * dx + dy * dy + dz * dz
}

/// `boombox_model` is the live boombox transform layer (`PlayerRegistry::temporary_models`), 0
/// when none. It wins over the presentation's consumable visual because it is the later
/// temporary-appearance write while the player stands in the box.
fn build_add_pc(
    player: &PlayerSession,
    mount: MountTail,
    boombox_model: i32,
    guild_guid: u64,
) -> Vec<u8> {
    let mut inner = Vec::with_capacity(195);
    put_u16(&mut inner, 35);
    put_u16(&mut inner, 1);
    put_u64(&mut inner, player.character_guid);

    let presentation = &player.presentation;
    for value in presentation.name_ids {
        put_i32(&mut inner, value);
    }
    put_string(&mut inner, &presentation.first_name);
    put_string(&mut inner, &presentation.last_name);
    put_i32(&mut inner, presentation.model);
    for _ in 0..3 {
        put_i32(&mut inner, 0); // chat bubble fields
    }
    for value in [
        player.position[0],
        player.position[1],
        player.position[2],
        1.0,
    ] {
        put_f32(&mut inner, value);
    }
    // Native 0092ff2c-0092ff44 derives yaw as atan2(X, Z); heading is radians (R).
    for value in [player.heading.sin(), 0.0, player.heading.cos(), 0.0] {
        put_f32(&mut inner, value);
    }
    inner.extend_from_slice(&presentation.attachments_wire);
    put_string(&mut inner, &presentation.head);
    put_string(&mut inner, &presentation.hair);
    put_i32(&mut inner, presentation.hair_color);
    put_i32(&mut inner, presentation.eye_color);
    put_i32(&mut inner, 0); // (R) Unknown3 has no authoritative source.
    put_string(&mut inner, &presentation.skin_tone);
    put_string(&mut inner, &presentation.face_paint);
    put_string(&mut inner, &presentation.model_customization);
    put_f32(&mut inner, presentation.max_movement_speed);
    inner.extend_from_slice(&[
        u8::from(presentation.underage),
        u8::from(presentation.member),
        u8::from(presentation.referee),
    ]);
    // +0x144 (client reader `0091aa10` stores it at +324; client writer `0091add1`). Two
    // session-only layers write it: a consumable transform (`presentation.temporary_model`) and a
    // live boombox transform (`boombox_model`). While a box has the player, its model is the
    // appearance current viewers were last sent, so AddPc carries it; otherwise the consumable.
    let temporary_model = if boombox_model != 0 {
        boombox_model
    } else {
        presentation.temporary_model
    };
    put_i32(&mut inner, temporary_model);
    // +328: a counted list of (dword key, guid pair) the client reader `0091aa10` drains
    // through `maybe_ListDrainReadCountedKeyPairs`; the name tag resolves the guid with 129/14.
    // One entry under key 0 when the player is in a guild (the reference server writes the
    // same single entry), none otherwise.
    if guild_guid == 0 {
        put_i32(&mut inner, 0);
    } else {
        put_i32(&mut inner, 1);
        put_i32(&mut inner, 0);
        put_u64(&mut inner, guild_guid);
    }
    put_i32(&mut inner, presentation.active_profile);
    for field in presentation.active_title {
        inner.extend_from_slice(&field.to_le_bytes());
    }
    put_i32(&mut inner, 0); // (R) no public persistent-effect snapshot.
    // Native 0092f460 case 1 feeds these five values to SetPendingMountInfo (0095ad80); the client
    // calls Mount (00972d30) once the ride actor exists. NONE is the unmounted sentinel.
    put_u64(&mut inner, mount.ride_guid);
    put_i32(&mut inner, mount.seat);
    put_i32(&mut inner, mount.queue);
    put_f32(&mut inner, mount.lift);
    put_i32(&mut inner, presentation.wield_type);
    put_f32(&mut inner, 0.0); // (R) no VIP progression source.
    for _ in 0..3 {
        put_i32(&mut inner, 0); // (R) VIP icon/title and Unknown17.
    }
    tunnel(&inner)
}

/// T512: what a viewer must receive right after the subject's AddPc so a client that arrives
/// late shows the live transform's size and auras; the temporary model is already inside AddPc.
/// A plain player produces an empty list, so the spawn path allocates nothing extra.
fn build_visual_followups(player: &PlayerSession) -> Vec<Vec<u8>> {
    let presentation = &player.presentation;
    let mut packets = Vec::new();
    if presentation.scale != 1.0 {
        packets.push(tunnel(&encode_update_scale(
            player.character_guid,
            presentation.scale,
        )));
    }
    for &(tag, composite) in &presentation.auras {
        packets.push(tunnel(&encode_add_composite_effect(
            player.character_guid,
            tag,
            composite,
            player.character_guid,
        )));
    }
    packets
}

fn build_position_update(player: &PlayerSession) -> Vec<u8> {
    let mut inner = Vec::with_capacity(36);
    put_u16(&mut inner, 125);
    put_u64(&mut inner, player.character_guid);
    for value in player.position {
        put_f32(&mut inner, value);
    }
    // Native 0095dae0 derives yaw as atan2(X, Z); heading is radians (R).
    for value in [player.heading.sin(), 0.0, player.heading.cos()] {
        put_f32(&mut inner, value);
    }
    inner.extend_from_slice(&[player.movement_state, player.movement_unknown]);
    tunnel(&inner)
}

fn build_remove_player(character_guid: u64) -> Vec<u8> {
    let mut inner = Vec::with_capacity(14);
    put_u16(&mut inner, 35);
    put_u16(&mut inner, 3);
    put_u16(&mut inner, 0); // (R) immediate removal submode
    put_u64(&mut inner, character_guid);
    tunnel(&inner)
}

fn tunnel(inner: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(7 + inner.len());
    out.extend_from_slice(&[5, 0, 1]);
    out.extend_from_slice(&(inner.len() as u32).to_le_bytes());
    out.extend_from_slice(inner);
    out
}

fn put_string(out: &mut Vec<u8>, value: &str) {
    put_i32(
        out,
        i32::try_from(value.len()).expect("string length exceeds i32"),
    );
    out.extend_from_slice(value.as_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_bits().to_le_bytes());
}
