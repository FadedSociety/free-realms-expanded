//! Quest journal requests from the client: select a tracked quest (47/12), lock
//! the selection (47/13) and start a breadcrumb quest (49/15).
//!
//! Recovered from the client (FreeRealms.exe, tunneled application packets):
//! - 47/12 `SelectQuestPacket` (ctor `00c79e40`, writer `00c7bc50`, sender
//!   `00c7c250`, caller `00c7c540`): `u16 47`, `u8 12`, `i32 quest id` = 7 bytes.
//!   The client selects locally first and only sends when the id changed.
//! - 47/13 `SelectedQuestLockedPacket` (ctor `00c79f00`, writer `00c7bcb0`,
//!   sender `00c7c360`, caller `00c7c5d0`): `u16 47`, `u8 13`, `u8` = 4 bytes.
//!   The caller stores the client's auto-switch flag (`manager+0x10f8`) and
//!   sends its inversion (`sete`): the wire byte is "locked", so 1 means the
//!   auto-switch flag is clear.
//! - 49/15 `QuestStartBreadcrumbPacket` (ctor `00a86580`, writer `00a91730`,
//!   sender `00a97f90`, Lua `Ui.StartBreadcrumbQuest` `00c18aa0`): the family 49
//!   header (`u16 49`, `u32 15`) then `i32 quest id` = 10 bytes.
//!
//! Every server rule below is reconstructed policy (R): the original server's
//! reply to these requests is unrecovered. The client has already applied the
//! selection and lock locally, so success sends nothing back and refusal is
//! silent. The 47/14 `ObjectiveTargetUpdate` pin ("Take Me There") is built by `Pin`,
//! `tracked_pin` and `Tracker` below.
//!
//! Nothing here awards or completes a quest. Selection only reads QuestEngine
//! state, and a breadcrumb only makes the regular 49/1 offer; the player still
//! has to accept it and earn its objectives from server events.
//!
//! The client's 49/15 carries an ORIGINAL quest id (the POI `BreadcrumbQuestId`), which the
//! regional catalogue does not use. `data/content/breadcrumb_quests.json` is the crosswalk
//! from those ids to regional quests (W175); an id it does not list is refused (R).

use crate::content::{SCHEMA_VERSION, SourceTag, VersionedFile};
use crate::quest_engine::{
    ObjectiveKind, QuestDenial, QuestEngine, QuestObjective, QuestOutcome, QuestStatus,
};
use crate::world::OPEN_WORLD_ZONE;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalRequest {
    Select {
        quest_id: u32,
    },
    /// Wire byte of 47/13: 1 = selection locked (client auto-switch off).
    Lock {
        locked: bool,
    },
    /// 0 is the id of a request whose wire id was 0 or negative: never in a crosswalk, so
    /// always refused.
    Breadcrumb {
        quest_id: u32,
    },
}

/// The packet is one of ours but its length or a field is out of range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

/// `Ok(None)`: not a journal request, let the caller keep dispatching.
pub fn decode(inner: &[u8]) -> Result<Option<JournalRequest>, Malformed> {
    Ok(Some(match inner {
        [47, 0, 12, rest @ ..] => JournalRequest::Select {
            quest_id: quest_id(rest)?,
        },
        [47, 0, 13, rest @ ..] => JournalRequest::Lock {
            locked: match rest {
                [0] => false,
                [1] => true,
                _ => return Err(Malformed),
            },
        },
        [49, 0, 15, 0, 0, 0, rest @ ..] => JournalRequest::Breadcrumb {
            // 0 or negative is an id the client never means; it stays a request so the
            // caller answers it with the refusal line instead of ending the session (R).
            quest_id: u32::try_from(signed_id(rest)?).unwrap_or(0),
        },
        _ => return Ok(None),
    }))
}

/// Exactly one `i32`.
fn signed_id(body: &[u8]) -> Result<i32, Malformed> {
    Ok(i32::from_le_bytes(body.try_into().map_err(|_| Malformed)?))
}

/// Exactly one positive `i32`. The client's "no quest" value is -1 and never a
/// valid request here (R).
fn quest_id(body: &[u8]) -> Result<u32, Malformed> {
    u32::try_from(signed_id(body)?)
        .ok()
        .filter(|id| *id != 0)
        .ok_or(Malformed)
}

/// Apply a decoded request. `breadcrumbs` maps each quest the server lets a
/// player start remotely to the NPC that gives it (R); a quest outside it can
/// only be offered by talking to its giver. The caller persists the state when
/// the outcome says `changed` and renders `outbound` as it does for NPC offers.
pub fn handle(
    engine: &mut QuestEngine,
    request: JournalRequest,
    breadcrumbs: &BTreeMap<u32, u64>,
) -> QuestOutcome {
    match request {
        JournalRequest::Select { quest_id } => engine.select_quest(quest_id),
        // The stored flag is the client's auto-switch flag, the inverse of the wire byte.
        JournalRequest::Lock { locked } => engine.set_auto_switch_selected(!locked),
        JournalRequest::Breadcrumb { quest_id } => breadcrumb(engine, quest_id, breadcrumbs),
    }
}

fn breadcrumb(
    engine: &mut QuestEngine,
    quest_id: u32,
    breadcrumbs: &BTreeMap<u32, u64>,
) -> QuestOutcome {
    let status = engine
        .progress(quest_id)
        .map(|progress| progress.status.clone());
    // An owned active quest: the breadcrumb just tracks it.
    if status == Some(QuestStatus::Active) {
        return engine.select_quest(quest_id);
    }
    let Some(&giver) = breadcrumbs.get(&quest_id) else {
        return QuestOutcome {
            denial: Some(QuestDenial::Unavailable),
            ..QuestOutcome::default()
        };
    };
    // Each 49/1 also prints the offer in chat. A repeated Start while the same
    // window is pending is not a new offer; declining or reconnecting clears it.
    if status == Some(QuestStatus::Offered) && engine.state().pending_offer == Some(quest_id) {
        return QuestOutcome::default();
    }
    // Prerequisites, level, job, membership, limit and hollow content are all
    // checked by the engine's regular offer path.
    engine.offer(quest_id, giver)
}

/// Original breadcrumb quest id -> the regional quest that stands in for it (R).
pub type Crosswalk = BTreeMap<u32, u32>;

/// What the player reads when a 49/15 start is refused and nothing else is answered (R).
pub const BREADCRUMB_REFUSED: &str = "That quest can't be started from here right now.";

const CROSSWALK_FILE: &str = "breadcrumb_quests.json";
const MAX_CROSSWALK_BYTES: u64 = 1 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CrosswalkRecord {
    original_quest_id: u32,
    poi_ids: Vec<u32>,
    poi_name: String,
    /// `None`: no regional quest stands in for the original one.
    regional_quest_id: Option<u32>,
    source: Vec<SourceTag>,
}

/// Read `breadcrumb_quests.json` from a content folder. A missing file is an empty
/// crosswalk; a malformed one is an error so a bad edit cannot silently list nothing.
pub fn load_crosswalk(dir: &Path) -> io::Result<Crosswalk> {
    Ok(read_crosswalk(dir)?.0)
}

/// [`load_crosswalk`] plus every original id the file lists, mapped or not.
pub fn read_crosswalk(dir: &Path) -> io::Result<(Crosswalk, BTreeSet<u32>)> {
    let invalid = |message: &'static str| io::Error::new(io::ErrorKind::InvalidData, message);
    let path = dir.join(CROSSWALK_FILE);
    if !path.is_file() {
        return Ok(Default::default());
    }
    if fs::metadata(&path)?.len() > MAX_CROSSWALK_BYTES {
        return Err(invalid("breadcrumb crosswalk over 1 MiB"));
    }
    let file: VersionedFile<CrosswalkRecord> = serde_json::from_slice(&fs::read(&path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if file.schema_version != SCHEMA_VERSION {
        return Err(invalid("unsupported breadcrumb crosswalk schema"));
    }
    let (mut crosswalk, mut seen) = (Crosswalk::new(), BTreeSet::new());
    for record in file.records {
        let positive = |id: u32| (1..=i32::MAX as u32).contains(&id);
        if !positive(record.original_quest_id)
            || !seen.insert(record.original_quest_id)
            || record.poi_ids.is_empty()
            || record.poi_ids.contains(&0)
            || record
                .poi_ids
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                != record.poi_ids.len()
            || record.poi_name.is_empty()
            || record.poi_name.len() > 256
            || record.source.is_empty()
            || record.source.iter().any(
                |tag| matches!(tag, SourceTag::Reconstructed(text) if !text.starts_with("(R)")),
            )
            || record.regional_quest_id.is_some_and(|id| !positive(id))
        {
            return Err(invalid("invalid breadcrumb crosswalk record"));
        }
        if let Some(regional) = record.regional_quest_id {
            crosswalk.insert(record.original_quest_id, regional);
        }
    }
    Ok((crosswalk, seen))
}

/// A 49/15 start names an ORIGINAL id: rewrite it to the regional quest, or `None` when the
/// crosswalk does not list it. Other requests carry ids the server sent and pass through.
pub fn translate(request: JournalRequest, crosswalk: &Crosswalk) -> Option<JournalRequest> {
    match request {
        JournalRequest::Breadcrumb { quest_id } => crosswalk
            .get(&quest_id)
            .map(|&quest_id| JournalRequest::Breadcrumb { quest_id }),
        other => Some(other),
    }
}

/// What the client's "Take Me There" pin needs (47/14 `ObjectiveTargetUpdate`).
///
/// Recovered from the client (FreeRealms.exe). Dispatch `00a91bf0` case 14 reads the body
/// with `00a8db30` -> `00a8b440` and requires it to end exactly, then calls the handler
/// `00a8fab0`. Wire after `u16 47`, `u8 14`: `u8 active`; only when active:
/// `u32 a`, `u32 b`, `u32 c` (handler cache `+0x10/+0x14/+0x18`), `u64 guid`
/// (`+0x20/+0x24`), `u32 name string id` (`+0x28`), `f32 x4` (`+0x30`), `u32 zone id`
/// (`+0x40`). Inactive is just the zero byte (4 bytes in all); active is 48.
/// - `a`, `b`, `c` only identify the tracked task: the handler compares them with its
///   cache to decide whether to restart the path (`009cd6c0` flag), and `c` is the argument
///   of Lua `ObjectiveWindow:SelectTask` (the goals-window row key). The client's 47/6
///   `SelectTaskRequest` (`00a86b30`, sent by `00a976a0`) appears to carry the cached `a`
///   and `b` plus the chosen row id back. The meaning of `a` and `b` is not recovered; this
///   server sends the quest id in `a`, 0 in `b`, and the objective id in `c` (R).
/// - guid: key of the minimap indicator (`00a8e660` -> `MiniMap:SelectIndicator`; a key
///   with no indicator just clears the selection) and `BaseClient.ObjectiveTarget` column 1.
/// - name string id: looked up by `00cb85b0` into column 2; 0 gives an empty name and Lua
///   `MiniMap:SetObjectiveTarget` shows locale 139655 "Objective Destination".
/// - vec4: `x, y, z, w`. Column 3 is `x` and column 4 is `z` (`00cb8810`); the whole vec4
///   is also stored by `009ce260` as the vector `Ui.TakeMeToObjective` (`00c17c70` ->
///   `008a8e50` -> `009cef10` -> `009ce560`) walks the player to, and `009cd6c0` asks for
///   a path to it. The client's own constant for `w` is 1.0 (`0175b420`).
/// - zone id: column 5 ("Zone ID"); no Lua reads it. Sent as the zone of the position.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub quest_id: u32,
    pub objective_id: u32,
    pub guid: u64,
    pub zone_id: u32,
    pub position: [f32; 3],
}

impl Pin {
    /// `None` is the "no pin" message, which clears the client's pin.
    pub fn encode(pin: Option<&Pin>) -> Vec<u8> {
        pin.map_or_else(|| vec![47, 0, 14, 0], |pin| pin.encode_named(0))
    }

    /// Encode an active pin with its locale id, or zero for the client's fallback.
    pub fn encode_named(&self, name_id: u32) -> Vec<u8> {
        let mut packet = Vec::with_capacity(48);
        packet.extend([47, 0, 14, 1]);
        for dword in [self.quest_id, 0, self.objective_id] {
            packet.extend(dword.to_le_bytes());
        }
        packet.extend(self.guid.to_le_bytes());
        packet.extend(name_id.to_le_bytes());
        for float in [self.position[0], self.position[1], self.position[2], 1.0] {
            packet.extend(float.to_le_bytes());
        }
        packet.extend(self.zone_id.to_le_bytes());
        packet
    }
}

/// Where the server knows things are. Each lookup answers "unknown" with `None`.
pub struct Places<'a> {
    /// NPC id -> (visible destination, scene, position). An instance may route via its guide.
    pub npc: &'a dyn Fn(u64) -> Option<(u64, u32, [f32; 3])>,
    /// Actor kind and optional required starter -> (guid, home position) of a field enemy.
    pub enemy: &'a dyn Fn(u32, Option<u64>) -> Option<(u64, [f32; 3])>,
    /// Reach-POI id -> (zone, position).
    pub poi: &'a dyn Fn(u32) -> Option<(u32, [f32; 3])>,
    /// Field battle id -> (spawner guid, position): the battle's zone-0 marker.
    pub battle: &'a dyn Fn(u32) -> Option<(u64, [f32; 3])>,
    /// Actor kind -> the marker of the lowest-id battle that fields that kind (R).
    pub battle_enemy: &'a dyn Fn(u32) -> Option<(u64, [f32; 3])>,
}

/// The pin for one objective, or `None` when the content gives it no single known place
/// (items, jobs, crafting, minigames, a whole zone). An `any_of` pins its first alternative,
/// as the journal text does. Never a guess (R).
pub fn locate(quest_id: u32, objective: &QuestObjective, places: &Places) -> Option<Pin> {
    // Finding Vicki: the mushroom conceals the pair. Only the nearby direction
    // indicator reveals Vicki; Take Me There must not give away her hiding spot.
    if quest_id == 3_010_027 && objective.id == 1 {
        return None;
    }
    let (guid, zone_id, position) = match &objective.kind {
        ObjectiveKind::TalkToNpc { npc_id }
        | ObjectiveKind::InteractNpc { npc_id }
        | ObjectiveKind::DeliverItem { npc_id, .. } => {
            (places.npc)(*npc_id)?
        }
        ObjectiveKind::UseAbility { ability_id: crate::opening_abilities::SPRAY,
            target_actor_kind_id: Some(actor_kind_id) } => {
            let (guid, position) = (places.enemy)(*actor_kind_id, None)?;
            (guid, OPEN_WORLD_ZONE, position)
        }
        ObjectiveKind::KillActorKind { actor_kind_id } => {
            // Lugabow sends the Archer to the Greenwood clearing, Hilforn to the lake
            // (D2kwVKfYErU 494, 1034, 1198). The same kinds have remote field spawns;
            // this is a direction, not a restriction on which kills count.
            let (guid, position) = match (quest_id, *actor_kind_id) {
                (3_010_005, 1_638) => (places.battle)(14_076),
                (3_010_007 | 3_010_008, 1_294) => (places.battle)(14_010),
                _ => (places.enemy)(*actor_kind_id, None)
                    .or_else(|| (places.battle_enemy)(*actor_kind_id)),
            }?;
            (guid, OPEN_WORLD_ZONE, position)
        }
        ObjectiveKind::Kill { rule } => {
            // A visible mob can open this exact fight. Do not point at a same-kind
            // mob from a different encounter or at a multi-species hunt's first kind.
            let marker = (places.battle)(rule.fight?)?;
            let (guid, position) = match rule.kinds.as_slice() {
                [kind] => (places.enemy)(*kind, Some(marker.0)).unwrap_or(marker),
                _ => marker,
            };
            (guid, OPEN_WORLD_ZONE, position)
        }
        // Both the apprentice and the specimens are inside Mushroom Cavern.
        ObjectiveKind::CollectNode { .. } if quest_id == 3_958_194 => {
            let (guid, position) = (places.battle)(13032)?;
            (guid, OPEN_WORLD_ZONE, position)
        }
        ObjectiveKind::FightGoal { fight_id: encounter_id, .. }
        | ObjectiveKind::EnterFight { fight_id: encounter_id }
        | ObjectiveKind::CompleteDungeon { encounter_id } => {
            let (guid, position) = (places.battle)(*encounter_id)?;
            (guid, OPEN_WORLD_ZONE, position)
        }
        ObjectiveKind::ReachPoi { poi_id } => {
            let (zone, position) = (places.poi)(*poi_id)?;
            (0, zone, position)
        }
        ObjectiveKind::VisitPosition { zone_id, position, .. }
        | ObjectiveKind::EmoteAt { zone_id, position, .. } => (0, *zone_id, *position),
        // T790: an any-of has no place of its own; a talk any-of pins its first
        // alternative, the same rule as the journal text. Collect and gather alternatives
        // pin nothing.
        ObjectiveKind::AnyOf { .. } => {
            let npc_id = objective.kind.talk_targets().next()?;
            (places.npc)(npc_id)?
        }
        _ => return None,
    };
    position.iter().all(|v| v.is_finite()).then_some(Pin {
        quest_id,
        // Han and Hannah share the journal's first row even after Han dies.
        objective_id: if quest_id == 3_010_028 && objective.id == 2 { 1 } else { objective.id },
        guid,
        zone_id,
        position,
    })
}

/// The pin and locale id for the selected quest's first locatable open objective (R),
/// as long as the place is in the character's current zone. A named field takes
/// precedence over the individual enemy or battle marker only for its own objective.
/// `objectives` are the quest's open objectives (`QuestEngine::current_objectives`).
pub fn tracked_pin(
    selected: Option<u32>,
    objectives: &[&QuestObjective],
    zone_id: u32,
    places: &Places,
    field_location: impl Fn(u32, u32) -> Option<crate::content::FieldLocation>,
) -> Option<(Pin, u32)> {
    let quest_id = selected?;
    objectives
        .iter()
        .find_map(|objective| {
            if let Some(field) = field_location(quest_id, objective.id) {
                let pin = Pin {
                    quest_id,
                    objective_id: objective.id,
                    guid: 0,
                    zone_id: OPEN_WORLD_ZONE,
                    position: field.position,
                };
                return Some((pin, field.name_id));
            }
            locate(quest_id, objective, places).map(|pin| (pin, 0))
        })
        .filter(|(pin, _)| pin.zone_id == zone_id)
}

/// What the client currently shows. `update` returns the 47/14 to send when the wanted pin
/// differs from it: a changed pin is sent, a vanished pin is cleared, and nothing is sent
/// while there is no pin and none was shown. Not saved: a new session starts empty and the
/// first call sends the pin again.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    sent: Option<(Pin, u32)>,
}

impl Tracker {
    pub fn update(&mut self, wanted: Option<Pin>) -> Option<Vec<u8>> {
        self.update_field(wanted, None)
    }

    pub(crate) fn update_field(&mut self, wanted: Option<Pin>, name: Option<u32>) -> Option<Vec<u8>> {
        // A visible actor override (e.g. a pickup) never inherits a field's label.
        let wanted = wanted.map(|pin| (pin, if pin.guid == 0 { name.unwrap_or(0) } else { 0 }));
        if wanted == self.sent {
            return None;
        }
        self.sent = wanted;
        Some(match wanted {
            Some((pin, name_id)) => pin.encode_named(name_id),
            None => Pin::encode(None),
        })
    }
}
