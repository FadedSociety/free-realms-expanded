//! Guest of Honor (587), private replies only. 6LcwfMc16UY at 14, 74 and
//! 114 s shows the stun, flying fish and two buttons. No retail 587 packets.
use crate::{
    encounter::wire,
    npc_notifications::{self, Notification},
    opening_abilities::{ability_entry, bar_header, definition},
    power_ups::DEFINITION_BASE,
    snowfight::{Projectile, projectile},
    startup_world, world,
    world_events::piece_052 as patrol,
};

// (R) Reach and pursuit speed; Fish's sweep at 42–46 s suggests about 3 s.
pub(super) const FISH_RANGE: f32 = 18.0;
pub(super) const LIGHT_RANGE: f32 = 6.0;
pub(super) const FISH_MS: u64 = 3000;
pub(super) const SPEED: f32 = 4.5;

// 6LcwfMc16UY 0:08: six green dots, one selected. (R) NotificationImages
// key 6 resolves to minimap icon 19. No overhead badge or combat symbol.
const ROCKET_DOT: Notification = Notification {
    kind: 2, image_id: 6, state: 0, name_id: 7616, subtext_id: 0,
    hide_overhead: true, enabled: true,
};

pub(super) fn mark_rockets<const N: usize>(actors: [u64; N]) -> Vec<u8> {
    npc_notifications::encode_add(&actors.map(|id| (id, ROCKET_DOT)))
        .expect("at most six rocket markers")
}

pub(super) fn unmark_rocket(actor: u64) -> Vec<u8> {
    crate::quest_markers::encode_remove_notifications(&[(actor, ROCKET_DOT.image_id)])
        .expect("one rocket marker")
}

// (R) Local definition keys, not server IDs. 2011 locale 399493 Fish Toss
// is gone; 73503 supplies just the matching label. Reuse the game and setup
// text for descriptions. Images are type 5 of sets 1244 and 661, not set IDs.
const FISH: i32 = DEFINITION_BASE + 399493;
const LIGHT: i32 = DEFINITION_BASE + 399503;

pub(super) fn bar(profile: i32) -> Vec<Vec<u8>> {
    let mut toolbar = bar_header(profile);
    let mut packets = Vec::with_capacity(3);
    for (key, name, description, icon, range) in [
        (FISH, 73503, 398273, 4941, FISH_RANGE),
        (LIGHT, 399503, 399474, 292, LIGHT_RANGE),
    ] {
        packets.push(definition(key, name, description, icon, 0));
        ability_entry(&mut toolbar, key, 0, icon, name, range);
    }
    toolbar.extend([0; 6 * 4]); // clear the rest of the job bar
    packets.push(toolbar);
    packets
}

pub(super) fn spawn(id: u64, pos: [f32; 3], dir: [f32; 3], packets: &mut Vec<Vec<u8>>) {
    // (R) Blue cap, red suit and dark gauntlet at 22–34 s match the
    // LongJohns variant of robgoblin_m_basic, not the default Hula skin.
    let (walk_animation_id, run_animation_id, stand_animation_id) = patrol::locomotion_animation_ids();
    let npc = startup_world::NpcSpawn {
        actor_id: id,
        name_string_id: 70381,
        model_id: 4,
        texture_alias: "longjohns".into(),
        position: [pos[0], pos[1], pos[2], 1.0],
        rotation: [dir[0], dir[1], dir[2], 0.0],
        speed: SPEED,
        walk_animation_id,
        run_animation_id,
        stand_animation_id,
        ..world::content_spawn_template()
    };
    packets.push(world::unframe_tunnel(&startup_world::build_add_npc(&npc))
        .expect("build_add_npc always emits a tunnel"));
}

pub(super) fn movement(
    id: u64, pos: [f32; 3], dir: [f32; 3], speed: f32, packets: &mut Vec<Vec<u8>>,
) {
    let moving = speed > 0.0;
    let mut pose = patrol::movement_packet(id, pos, dir);
    // 0090de90: bit 0 forces zero speed; clear it to use the preceding
    // 35/23. Base 35/8 sets the gait without restarting a one-shot.
    pose[34] = u8::from(!moving);
    let gait = if moving { patrol::ANIM_ID_RUN } else { patrol::ANIM_ID_STAND };
    packets.extend([wire::speed(id, speed), pose, wire::animation(id, gait, true)]);
}

// (R) Keep the five head stars independent of the four-point gold trail:
// at 14–16 s the player recovers a firework while the thief is still stunned.
const STARS: i32 = 2; // PFX_magic-stars_yellow_head_stun_loop
const SHINE: i32 = 5192; // PFX_pixie_dust_small_interact_loop, gold sparkle near-match

pub(super) fn stun(id: u64, active: bool, packets: &mut Vec<Vec<u8>>) {
    if active {
        packets.push(wire::animation(id, 1401, false)); // robgoblin_com_stunned
        packets.push(wire::attach(id, STARS, STARS, id));
    } else {
        packets.push(wire::detach(id, STARS));
    }
}

pub(super) fn shine(id: u64, active: bool, packets: &mut Vec<Vec<u8>>) {
    packets.push(if active {
        wire::attach(id, SHINE, SHINE, id)
    } else {
        wire::detach(id, SHINE)
    });
}

pub(super) fn toss(player: u64, id: u64, now: u64, packets: &mut Vec<Vec<u8>>) {
    // (R) Use the pond throw's running upper-body motion and flight speed.
    // 36/4 plays it once and drives the slot timer. No ice trail, impact or
    // knockdown: the challenge applies stars separately on confirmed contact.
    let fish = Projectile {
        model: b"fish_projectile.adr",
        motion: 1101,
        reaction: 0,
        impact: 0,
        trail: 0,
        cooldown_ms: FISH_MS as i32,
    };
    packets.push(wire::cast(player, player, FISH));
    packets.push(projectile(player, id, now, 0, FISH_RANGE, fish));
}

pub(super) fn light(player: u64, id: u64, packets: &mut Vec<Vec<u8>>) {
    // (R) Upper-body cast only. The crate owns the fireworks composite.
    packets.push(wire::cast(player, id, LIGHT));
    packets.push(wire::animation(player, 1111, false));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::le;

    const THIEF: u64 = 0x5743_0001_0000_0007;

    #[test]
    fn stopping_then_resuming_reenables_native_speed_at_the_last_heading() {
        let mut packets = Vec::new();
        for (speed, state, gait) in [(0.0, 1, 1), (SPEED, 0, 3)] {
            packets.clear();
            movement(THIEF, [3., 0., 7.], [-1., 0., 0.], speed, &mut packets);
            assert!(packets[0].starts_with(&[35, 0, 23, 0]));
            assert_eq!(le::f32(&packets[0], 12), Some(speed));
            let pose = &packets[1];
            assert_eq!(le::u64(pose, 2), Some(THIEF));
            assert_eq!(le::f32(pose, 22), Some(-1.0));
            assert_eq!(pose[34], state);
            assert_eq!(le::i32(&packets[2], 12), Some(gait));
        }
    }

    #[test]
    fn fish_uses_the_first_key_timer_and_no_snowball_effects() {
        let mut packets = Vec::new();
        toss(73, THIEF, u64::MAX, &mut packets);
        let shot = &packets[1];
        assert!(shot.starts_with(&[36, 0, 4, 0]));
        assert_eq!(le::u64(shot, 4), Some(73));
        assert_eq!(le::u64(shot, 36), Some(THIEF));
        assert_eq!(le::i32(shot, 64), Some(FISH_MS as i32));
        assert_eq!((le::i32(shot, 110), le::i32(shot, 114)), (Some(1), Some(0)));
        let model = b"fish_projectile.adr";
        assert_eq!(le::u32(shot, 187), Some(model.len() as u32));
        assert_eq!(&shot[191..191 + model.len()], model);
        for offset in [70, 74, 118, 228 + model.len(), 232 + model.len()] {
            assert_eq!(le::i32(shot, offset), Some(0));
        }
    }

    #[test]
    fn recovering_a_firework_does_not_clear_the_head_stars() {
        let mut packets = Vec::new();
        shine(THIEF, true, &mut packets);
        stun(THIEF, true, &mut packets);
        shine(THIEF, false, &mut packets);
        stun(THIEF, false, &mut packets);
        let mut tags = packets.iter().filter(|p| p.starts_with(&[35, 0, 41, 0]));
        let shine = le::i32(tags.next().unwrap(), 12).unwrap();
        let stars = le::i32(tags.next().unwrap(), 12).unwrap();
        assert_ne!(shine, stars);
        let mut ends = packets.iter().filter(|p| p.starts_with(&[35, 0, 42, 0]));
        for tag in [shine, stars] {
            let end = ends.next().unwrap();
            assert_eq!(le::u64(end, 4), Some(THIEF));
            assert_eq!(le::i32(end, 12), Some(tag));
        }
    }
}
