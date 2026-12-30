//! The HUD and actor packets of an in-world challenge.
//!
//! Layouts follow the Sanctuary community server fork (BubbaJoeX), `Sanctuary.Packet`
//! (`BaseUiPacket/*`, `BaseObjectivePacket/*`, `BaseMiniGamePacket.cs`; AGPL-3.0, credited in
//! NOTICE). The client side is partly recovered: 47/10 is `FlashTimerSetTimer` `00a8eff0` (seconds),
//! the 47/14 pin is `quest_journal::Pin`, and the 39/21 handler is `009b8880` (id, new star count,
//! flag). No capture shows any of these in a retail type-1 run, so every body below is (R).

use crate::{minigame::family39_header, npc_presentation::{Cursor, encode_cursors}, startup_world, world};

const FAMILY_OBJECTIVE: u16 = 45;
const FAMILY_UI: u16 = 47;

fn ui(sub: u8, ints: &[i32]) -> Vec<u8> {
    let mut bytes = FAMILY_UI.to_le_bytes().to_vec();
    bytes.push(sub);
    for value in ints {
        bytes.extend(value.to_le_bytes());
    }
    bytes
}

fn objective(sub: u8, ints: &[i32]) -> Vec<u8> {
    let mut bytes = FAMILY_OBJECTIVE.to_le_bytes().to_vec();
    bytes.push(sub);
    for value in ints {
        bytes.extend(value.to_le_bytes());
    }
    bytes
}

/// 47/2 count, 47/3 complete, 47/4 fail.
pub(super) fn task_update(task: i32, count: i32) -> Vec<u8> {
    ui(2, &[task, count])
}

pub(super) fn task_complete(task: i32) -> Vec<u8> {
    ui(3, &[task])
}

pub(super) fn task_fail(task: i32) -> Vec<u8> {
    ui(4, &[task])
}

/// 47/10: the HUD countdown. The client sends nothing when it runs out, so the server keeps time.
pub(super) fn start_timer(seconds: i32) -> Vec<u8> {
    ui(10, &[seconds])
}

pub(super) fn stop_timer() -> Vec<u8> {
    ui(11, &[])
}

pub(super) fn objective_update(id: i32, count: i32) -> Vec<u8> {
    objective(2, &[id, count])
}

pub(crate) fn objective_complete(id: i32, points: i32) -> Vec<u8> {
    objective(3, &[id, 0, points])
}

pub(crate) fn objective_fail(id: i32) -> Vec<u8> {
    objective(4, &[id])
}

/// 39/21: the star counter's new total. The header's middle dword carries the total (it is -1 in
/// every other minigame packet); the last byte is "no animation".
pub(crate) fn stars_earned(instance_id: i32, game_id: i32, stars: i32) -> Vec<u8> {
    let mut bytes = family39_header(21, instance_id, game_id);
    bytes[7..11].copy_from_slice(&stars.to_le_bytes());
    bytes.push(0);
    bytes
}

/// One 69-byte reward bundle body (the client's `RewardBundleBase`) with `coins` and `stars`.
pub(crate) fn bundle(success: bool, coins: u32, stars: u32) -> Vec<u8> {
    let mut bytes = vec![u8::from(success)];
    for value in [coins, stars, 0, 0, 0, 0] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(1.0f32.to_le_bytes());
    // Two unknown dwords, the source and player guids, icon, name, entry count, description.
    bytes.extend([0; 8 + 16 + 16]);
    bytes
}

/// 38/25 updates the minigame bar (3), not the job or item bar. ScriptsBase.lua
/// PopulateAltActionBar reads zero-based rows; key 1 activates slot 0.
pub(super) fn mail_toss_slot(active: bool) -> Vec<u8> {
    use crate::item_bar::bar_wire::{self, ActionBarSlot};

    let mut slot = ActionBarSlot::empty();
    if active {
        slot.is_empty = false;
        slot.enabled = true;
        slot.name_id = 103_920; // Mail Toss
        // (R) DeliverLetter's stamped envelope (image 1237) is image SET 724.
        // The original ability art and targeting selectors are not captured.
        slot.icon_id = 724;
        // (R) Use the known self trigger; the earlier 26/8 owns mailbox selection.
        slot.selector_a = 1;
        slot.target_selector = 2;
        slot.cast_age = bar_wire::NEVER_CAST_AGE;
    }
    let mut packet = Vec::with_capacity(bar_wire::SLOT_UPDATE_BYTES);
    packet.extend(bar_wire::SLOT_UPDATE_MAIN.to_le_bytes());
    packet.extend(bar_wire::SLOT_UPDATE_SUB.to_le_bytes());
    packet.extend(3_i32.to_le_bytes());
    packet.extend(0_i32.to_le_bytes());
    packet.extend(slot.to_bytes());
    packet
}

/// A private challenge prop needs both AddNpc and its native Use cursor. Without
/// 35/12 a nameplate can render but the client never sends the 26/8 pickup.
pub(super) fn spawn(
    guid: u64,
    model_id: i32,
    label_id: i32,
    position: [f32; 3],
    yaw: f32,
    range: f32,
    composite_effect_id: i32,
) -> impl Iterator<Item = Vec<u8>> {
    let npc = startup_world::NpcSpawn {
        actor_id: guid,
        model_id,
        position: [position[0], position[1], position[2], 1.0],
        rotation: [yaw.sin(), 0.0, yaw.cos(), 0.0],
        name_string_id: label_id,
        hide_nameplate: u8::from(label_id == 0),
        composite_effect_id,
        is_interactable: u8::from(range > 0.0),
        interact_range: range.round() as i32,
        unknown_float_51: range,
        ..world::content_spawn_template()
    };
    world::unframe_tunnel(&startup_world::build_add_npc(&npc))
        .into_iter()
        .flat_map(move |add| {
            let cursor = (range > 0.0).then(|| encode_cursors(&[(guid, Cursor { id: 17, flag: false })]));
            std::iter::once(add).chain(cursor)
        })
}

/// Offsets in the 35/3 RemovePlayerGracefully body: bool animate, i32 delay, i32 effect delay,
/// i32 composite effect, i32 duration (the Sanctuary fork's `PlayerUpdatePacketRemovePlayerGracefully`).
const REMOVE_DELAY_AT: usize = 15;
const REMOVE_FADE_AT: usize = 27;
/// Reconstructed short fade, independent of a target's pre-removal effect delay.
const FADE_MS: i32 = 200;
/// `PFX_sparkles-swirl_gold_treasure-reward`: the fork's pickup effect.
const SPARKLE_EFFECT: i32 = 5386;

/// 35/3: the client rejects a nonpositive fade even when the actor has no
/// despawn animation (008d6a60 +28h → 00930834 → 0096b520, fourth argument).
pub(super) fn remove_with_effect(guid: u64, effect_id: i32) -> Vec<u8> {
    let mut packet = crate::abilities::effect_packets::encode_remove_gracefully(guid, effect_id);
    packet[REMOVE_FADE_AT..REMOVE_FADE_AT + 4].copy_from_slice(&FADE_MS.to_le_bytes());
    packet
}

/// 35/3: take a thing away after `delay_ms`.
pub(super) fn remove_after(guid: u64, delay_ms: i32) -> Vec<u8> {
    let mut packet = remove_with_effect(guid, 0);
    packet[REMOVE_DELAY_AT..REMOVE_DELAY_AT + 4].copy_from_slice(&delay_ms.to_le_bytes());
    packet
}

/// 35/3: a thing picked up goes with a sparkle.
pub(super) fn remove_with_sparkle(guid: u64) -> Vec<u8> {
    remove_with_effect(guid, SPARKLE_EFFECT)
}

/// A composite effect on a thing (a crate of fireworks going off).
pub(super) fn play_effect(guid: u64, effect_id: i32, position: [f32; 3]) -> Vec<u8> {
    crate::abilities::effect_packets::encode_play_composite_effect(guid, effect_id, position)
}
