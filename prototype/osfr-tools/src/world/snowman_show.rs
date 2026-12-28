use super::*;
use crate::world_events::snowfall::{Boss, BOSS, MAX_HP};

// Og-juPzCe08: red at 136, Edward's street at 148–162, past the lamps
// at 170–190, beside Candi at 206–214. (R) Follow FabledRealms.map road
// 98 → 10 → 9, skirt the pile and Candi, then pass the regional 1944
// placement toward the present ring. Zone 0 terrain Y, lane and pace inferred.
const SPAWN_MS: u64 = 4_000;
const TREE_MS: u64 = 92_000;
const TREE: [f32; 3] = [241., 26.1, 404.5];
const STREET: &[(u64, [f32; 3])] = &[
    (SPAWN_MS, [196.01, 22.7, 368.36]),
    (12_000, [199., 22.725, 375.]),
    (18_000, [201.5, 22.625, 380.5]),
    (24_000, [203.7, 22.7, 384.78]),
    (33_000, [209., 22.85, 388.]),
    (44_000, [215., 23., 391.5]),
    (54_000, [220., 23.1, 395.5]),
    (64_000, [226.02, 23.302, 396.56]),
    (71_000, [230., 23.65, 395.5]),
    (75_000, [232.5, 24.275, 397.]),
    (78_000, [234.63, 24.88, 399.15]),
    (84_000, [237.5, 25.5, 401.5]),
    (TREE_MS, TREE),
    (u64::MAX, TREE), // hold the last approach heading at the presents
];

fn phase(boss: Boss) -> u64 {
    boss.end_age_ms.unwrap_or(boss.age_ms).clamp(SPAWN_MS, TREE_MS)
}

pub(super) fn pose(boss: Boss) -> WalkPose {
    let mut walk = WalkPose::at(STREET, phase(boss));
    if boss.end_age_ms.is_some() {
        walk.speed = 0.;
    }
    walk
}

// snowmanboss.adr: com_death_01 sinks into snow (Zk_zh3FS1_s 188–192).
// On theft, amb_oneshot_03 eats the gift, _01 leaves victorious. (R) Allow
// four seconds for the grab and chewing before the outward snow burst.
fn clip(boss: Boss) -> i32 {
    match boss.end_age_ms {
        Some(_) if boss.hp == 0 => 1151,
        Some(end) if boss.age_ms.saturating_sub(end) < 4_000 => 2003,
        Some(_) => 2001,
        None if boss.age_ms < SPAWN_MS => 1404,
        None if boss.age_ms < TREE_MS => patrol::ANIM_ID_WALK,
        None => patrol::ANIM_ID_STAND,
    }
}

pub(super) fn packets(boss: Boss, previous: Option<Boss>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    // AddNpc already carries the sampled transform. Only the moving part
    // of the route changes it; even a late winning tick stops at the hit.
    let moved = previous.is_some_and(|old| phase(old) != phase(boss));
    let hit = previous.is_some_and(|old| boss.hp < old.hp);
    let walk = (moved || hit).then(|| pose(boss));
    if moved && let Some(walk) = walk {
        out.push(patrol::movement_packet(BOSS, walk.position, walk.heading));
    }
    if previous.is_none_or(|old| old.hp != boss.hp) {
        out.push(crate::encounter::wire::enemy_hp(BOSS, boss.hp, MAX_HP));
    }
    let id = clip(boss);
    if previous.map(clip) != Some(id) {
        let base = matches!(id, patrol::ANIM_ID_STAND | patrol::ANIM_ID_WALK);
        out.push(patrol::animation_packet(BOSS, id, base));
    }
    if hit && let Some(walk) = walk {
        // (R) Same COG landing as the ordinary snowball. Model 1944 binds
        // com_recoil_01 to knockback; the final hit plays death instead.
        out.push(crate::abilities::effect_packets::encode_play_composite_effect(
            BOSS, 5236, walk.position,
        ));
        if boss.end_age_ms.is_none() {
            out.push(patrol::animation_packet(BOSS, 1121, false));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_victory_freezes_at_impact_without_replaying_the_volley() {
        let alive = Boss { age_ms: 28_000, hp: 1, end_age_ms: None, last_hit_age_ms: None };
        let dead = Boss {
            age_ms: 29_500, hp: 0, end_age_ms: Some(29_000), last_hit_age_ms: Some(29_000),
        };
        let impact = pose(Boss { age_ms: 29_000, ..alive }).position;
        assert_ne!(impact, pose(alive).position);
        assert_eq!(pose(dead).position, impact);
        let update = packets(dead, Some(alive));
        assert!(update.iter().any(|p| p.starts_with(&[35, 0, 16, 0]) && crate::le::i32(p, 20) == Some(5236)));
        let mut clips = update.iter().filter(|p| p.starts_with(&[35, 0, 8, 0]));
        let death = clips.next().unwrap();
        assert_eq!(crate::le::i32(death, 12), Some(1151));
        assert_eq!(death[20], 0);
        assert!(clips.next().is_none());
        assert!(packets(Boss { age_ms: 31_000, ..dead }, Some(dead)).is_empty());
        let join = packets(dead, None);
        assert!(join.contains(death));
        assert!(!join.iter().any(|p| p.starts_with(&[125, 0]) || p.starts_with(&[35, 0, 16, 0])));
    }
}
