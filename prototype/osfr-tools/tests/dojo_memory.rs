//! 1ps4QFcmi0Q: the pool confrontation, the ambush behind the player and the return.
//! Positions are engine samples, not a client traversal or a proof of combat balance.
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "common/melee_pose.rs"]
#[allow(dead_code)] // Only the movement decoder is shared here.
mod melee_pose;

use fight_kit::{BRAWLER, content, home, spawned};
use osfr_tools::encounter::{
    EncounterEngine, EncounterOutcome, EncounterPhase, FightFact,
    director::{
        Life, Run,
        fight::GoalState::{self, Active, Done, Waiting},
    },
};
use std::collections::BTreeMap;

const MEMORY: u32 = 13135;

// 45/1 opens one unnumbered goal, 45/3 checks off that same card entry.
fn goal_update(out: &EncounterOutcome, sub: u8, text: i32) {
    assert!(out.replies.iter().any(|p| {
        p.starts_with(&[45, 0, sub]) && p[3..7] == text.to_le_bytes()
            && (sub != 1 || p[7..11] == 1_i32.to_le_bytes())
    }), "missing 45/{sub} for {text}");
}

struct Memory {
    engine: EncounterEngine,
    now: u64,
    lines: Vec<(u64, i32)>,
    movement: BTreeMap<u64, [f32; 3]>,
}

impl Memory {
    fn run(&self) -> &Run {
        self.engine.fight_run().unwrap()
    }

    fn check(&self, expected: [GoalState; 4]) {
        let goals = ["learn", "shadow_talon", "more_shadow_talon", "escape"];
        assert_eq!(goals.map(|id| self.run().goal(id).unwrap().0), expected);
        assert_eq!(self.run().exit_is_open(), expected[0] == Done);
        assert_eq!(self.engine.run_phase(), Some(EncounterPhase::Fighting));
    }

    fn tick(&mut self, at: [f32; 3]) -> EncounterOutcome {
        self.now += 250;
        let out = self.engine.tick(at, BRAWLER, self.now).unwrap();
        assert_eq!(out.win_completed, None, "premature win at {at:?}");
        assert!(out.kills.is_empty(), "companions must not clear a group for the player");
        for p in &out.replies {
            if let Some((guid, pos, _)) = melee_pose::pose(p) {
                self.movement.insert(guid, pos);
            } else if p.starts_with(&[15, 0, 4, 0]) {
                let speaker = u64::from_le_bytes(p[4..12].try_into().unwrap());
                let line = i32::from_le_bytes(p[12..16].try_into().unwrap());
                self.lines.push((speaker, line));
            }
        }
        out
    }

    fn until(&mut self, at: [f32; 3], ready: impl Fn(&Self) -> bool) -> EncounterOutcome {
        for _ in 0..240 {
            let out = self.tick(at);
            if ready(self) {
                return out;
            }
        }
        panic!("stalled at {at:?} after {:?}", self.lines);
    }

    // The overlapping bodies in the film do not establish quotas. Fight every member of
    // the authored group, requiring its own spawn, wake effect, death and kill credit.
    fn clear(&mut self, wave: &str, goal: &str, arrival: &EncounterOutcome) -> EncounterOutcome {
        let fight = self.run().definition();
        let talon = u32::try_from(fight.resolved["shadow_talon"].definition_id).unwrap();
        let group: Vec<_> = fight.roster.iter().enumerate()
            .filter(|(_, slot)| slot.wave.is_some_and(|(i, _)| fight.waves[i].id == wave))
            .map(|(i, slot)| {
                assert_eq!(slot.definition_id, talon);
                fight.guid(Some(i))
            }).collect();
        assert!(!group.is_empty(), "missing {wave}");
        let adds = spawned(&arrival.replies);
        let standing = self.engine.standing_enemies();
        assert_eq!(standing.len(), group.len(), "{wave} must fight alone");
        for &guid in &group {
            assert!(standing.iter().any(|e| e.0 == guid && !e.2) && adds.contains(&guid));
            assert!(arrival.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])
                && p[4..12] == guid.to_le_bytes() && p[16..20] != [0; 4]), "{wave} wake: {guid}");
        }
        for (index, &guid) in group.iter().enumerate() {
            let position = |e: &EncounterEngine| {
                e.state().active.as_ref().unwrap().enemies.iter()
                    .find(|enemy| enemy.guid == guid).unwrap().position
            };
            let deadline = self.now + 30_000;
            loop {
                assert!(self.now < deadline, "{wave}: could not defeat {guid}");
                let at = position(&self.engine);
                for _ in 0..4 {
                    self.tick(at);
                }
                assert_eq!(self.run().goal(goal).unwrap(), (Active, 0, 1), "{wave}: {index} down");
                assert!(!self.run().exit_is_open());
                let target = position(&self.engine);
                let hit = self.engine.attack(guid, target, BRAWLER, 0, self.now).unwrap();
                assert_eq!(hit.win_completed, None);
                if hit.kills.is_empty() {
                    continue;
                }
                let [kill] = hit.kills.as_slice() else { panic!("unexpected kills: {:?}", hit.kills) };
                assert_eq!((kill.guid, kill.kind, kill.fight), (guid, talon, Some(MEMORY)));
                assert_eq!(self.run().life(guid), Some(Life::Dead));
                assert!(hit.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
                    && p[4..12] == guid.to_le_bytes() && p[20..24] != [0; 4]), "{wave} impact: {guid}");
                if index + 1 == group.len() {
                    assert!(self.engine.standing_enemies().is_empty());
                    assert_eq!(self.run().goal(goal).unwrap(), (Done, 1, 1));
                    return hit;
                }
                break;
            }
        }
        unreachable!()
    }
}

#[test]
fn both_shadow_talon_groups_then_escape_then_the_lesson_then_walk_out() {
    let mut engine = EncounterEngine::load(content(), None).unwrap();
    let mut origin = home();
    origin.guid = 77;
    origin.position = [-379.9, -6.58, -1168.87]; // The Great Koodini, not the cave portal.
    engine.set_player_guid(origin.guid);
    engine.set_player_job(BRAWLER, 20);
    let zone = engine.begin(MEMORY, origin.clone(), BRAWLER).unwrap().zoning.unwrap();
    assert_eq!(zone.name, "ss_nekark_cave");
    let now = 1_000;
    let ready = engine.on_zone_ready(BRAWLER, now).unwrap();
    assert!(ready.facts.contains(&FightFact::Entered { fight: MEMORY }));
    goal_update(&ready, 1, 5101551);
    let mut m = Memory { engine, now, lines: Vec::new(), movement: BTreeMap::new() };
    let fight = m.run().definition();
    let actor = |key: &str| fight.guid(Some(fight.roster.iter().position(|s| s.key == key).unwrap()));
    let [runner, ty, kai, jintaka, upper, ghost] =
        ["kai_approach", "ty", "kai", "jintaka", "jintaka_basin", "apparition"].map(actor);
    let (door, exit) = (fight.guid(None), fight.exit_spot());
    let pool = fight.points["lower_pool"][0];
    let mut ty_at = pool;
    let fork = [236., 14.25, 234.];
    let basin = [264., 15.54, 234.];
    let first = spawned(&ready.replies);
    assert!([runner, ty, jintaka].iter().all(|g| first.contains(g)));
    assert!([kai, upper, ghost, door].iter().all(|g| !first.contains(g)));

    // Neither the initial passage nor rushing the upper room can skip the pool.
    for at in [zone.position, exit, fork, basin, fork, pool] {
        m.tick(at);
        m.check([Active, Waiting, Waiting, Waiting]);
        assert!(m.engine.standing_enemies().is_empty());
    }
    let arrived = m.until(pool, |m| m.run().life(kai) == Some(Life::Alive));
    assert!(m.lines.is_empty() && spawned(&arrived.replies).contains(&kai));
    assert_eq!(m.run().life(runner), Some(Life::Gone));
    assert!(m.movement[&runner][1] < fork[1] && m.movement[&runner][2] > fork[2]);
    m.check([Active, Waiting, Waiting, Waiting]);
    let ring = m.until(pool, |m| m.run().alive("wave:ring") > 0);
    goal_update(&ring, 1, 5101556);
    assert_eq!(m.lines, [(ty, 5101791), (jintaka, 5101793), (kai, 5101792),
        (jintaka, 5101794), (jintaka, 5101795)]);
    m.check([Active, Active, Waiting, Waiting]);
    let reveal = m.clear("ring", "shadow_talon", &ring);
    goal_update(&reveal, 3, 5101556);
    m.check([Active, Done, Waiting, Waiting]);
    assert_eq!(m.run().life(jintaka), Some(Life::Gone));
    let revealed = spawned(&reveal.replies);
    assert!([upper, ghost].iter().all(|g| revealed.contains(g)));

    // Follow Ty's actual movement up the outer ramp. The apparition is already visible,
    // but only entering the upper basin again may start the next conversation.
    m.lines.clear();
    for _ in 0..240 {
        let step = m.tick(ty_at);
        if m.run().is_inside("upper_basin") {
            goal_update(&step, 1, 5101560);
            break;
        }
        m.check([Active, Done, Waiting, Waiting]);
        assert!(m.lines.is_empty() && m.engine.standing_enemies().is_empty());
        ty_at = m.movement[&ty];
    }
    m.check([Active, Done, Active, Waiting]);
    assert!(m.engine.standing_enemies().is_empty());
    let ambush = m.until(basin, |m| m.run().alive("wave:ambush") > 0);
    assert!(m.engine.standing_enemies().iter().all(|e| e.1[0] < basin[0]), "rear ambush");
    m.until(basin, |m| m.lines.len() >= 4);
    assert_eq!(m.lines, [(upper, 5101796), (upper, 5101797), (ty, 5101820), (kai, 5101819)]);
    assert_eq!(m.run().life(upper), Some(Life::Gone));
    for ally in [ty, kai] {
        assert!(m.movement[&ally][0] > fork[0], "companion {ally} still below the fork");
    }
    let retreat = m.clear("ambush", "more_shadow_talon", &ambush);
    goal_update(&retreat, 3, 5101560);
    goal_update(&retreat, 1, 5101821);
    m.check([Active, Done, Done, Active]);
    assert_eq!(m.run().life(ghost), Some(Life::Alive));
    for at in [fork, [231., 13.19, 220.], [231., 11.49, 206.]] {
        m.tick(at);
        m.check([Active, Done, Done, Active]);
    }
    let shallows = [235., 11.14, 200.];
    let escaped = m.tick(shallows);
    goal_update(&escaped, 3, 5101821);
    m.check([Active, Done, Done, Done]);
    let clear = m.until(shallows, |m| m.run().exit_is_open());
    goal_update(&clear, 3, 5101551);
    m.check([Done; 4]);
    assert!(clear.facts.contains(&FightFact::Cleared { fight: MEMORY }));
    assert!(spawned(&clear.replies).contains(&door));
    assert_eq!(m.run().alive("companions"), 0);

    m.tick([232., 10.94, 191.]);
    let won = m.engine.tick(exit, BRAWLER, m.now + 500).unwrap();
    assert_eq!(won.win_completed, Some(MEMORY));
    assert!(won.facts.contains(&FightFact::Won { fight: MEMORY }));
    assert_eq!(m.engine.run_phase(), Some(EncounterPhase::Won));
    let left = m.engine.exit().unwrap();
    assert_eq!(left.completed, Some(MEMORY));
    assert_eq!(left.zoning.unwrap().position, origin.position);
    assert!(m.engine.state().active.is_none());
}
