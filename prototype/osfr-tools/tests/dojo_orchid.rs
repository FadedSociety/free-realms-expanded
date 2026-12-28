//! Unwanted Guests: QJEHVYJWq1Y 0–56 s (goals and groups), oqBVt0Z_bqs 60–86 s
//! (Orchid's reply and the return to the door). Sampled positions exercise the
//! encounter, not native collision or the overworld quest gate.
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "common/gateway_packets.rs"]
#[allow(dead_code)]
mod packets;

use osfr_tools::{
    character_store::CharacterState,
    encounter::{
        EncounterEngine, EncounterOutcome, EncounterPhase, FightFact,
        director::{Life, fight::GoalState},
        kits::WeaponFacts,
    },
};

const FIGHT: u32 = 13136;
const PLAYER: u64 = 77;
const ARCHER: i32 = 35;
const REACH: i32 = 5101800;
const NEKARK: i32 = 5101531;
const PEARLS: i32 = 5101802;
const JUNCTION: [f32; 3] = [234., 14.25, 232.];
const RAMP: [[f32; 3]; 5] = [
    [235., 14.61, 253.], [230., 13.8, 261.], [221., 12.49, 263.],
    [210., 9.6, 263.], [201., 7.53, 254.],
];

// 45/1 opens a goal with its total; 45/2 updates the count by the same key.
fn goals(out: &EncounterOutcome, sub: u8) -> Vec<(i32, i32)> {
    out.replies.iter().map(|p| packets::body(p))
        .filter(|p| p.starts_with(&[45, 0, sub]))
        .map(|p| (i32::from_le_bytes(p[3..7].try_into().unwrap()),
                  i32::from_le_bytes(p[7..11].try_into().unwrap())))
        .collect()
}

fn lines(out: &EncounterOutcome, speaker: u64) -> impl Iterator<Item = i32> + '_ {
    out.replies.iter().map(|p| packets::body(p))
        .filter(move |p| p.starts_with(&[15, 0, 4, 0]) && p[4..12] == speaker.to_le_bytes())
        .map(|p| i32::from_le_bytes(p[12..16].try_into().unwrap()))
}

struct Cave {
    engine: EncounterEngine,
    now: u64,
    at: [f32; 3],
}

impl Cave {
    fn actor(&self, key: &str) -> u64 {
        let fight = self.engine.fight_run().unwrap().definition();
        let i = fight.roster.iter().position(|s| s.key == key).unwrap_or_else(|| panic!("{key}"));
        fight.guid(Some(i))
    }

    fn step(&mut self, at: [f32; 3]) -> EncounterOutcome {
        self.now += 800;
        self.at = at;
        let out = self.engine.tick(at, ARCHER, self.now).unwrap();
        assert_eq!(out.win_completed, None, "walking must not claim the win");
        assert!(self.engine.player_health().0 > 0, "knocked out at {at:?}");
        out
    }

    fn send(&mut self, request: &[u8]) -> EncounterOutcome {
        self.now += 10;
        self.engine.handle(request, PLAYER, self.at, ARCHER, self.now).unwrap()
    }

    // The click selects the actor; the basic itself names the player.
    fn shoot(&mut self, guid: u64) -> EncounterOutcome {
        self.step(self.at);
        self.send(&packets::interact(guid));
        let shot = self.send(&packets::melee(PLAYER));
        assert!(shot.changed, "shot refused on {guid} from {:?}", self.at);
        assert_eq!(shot.win_completed, None);
        shot
    }

    fn defeat(&mut self, guid: u64) -> EncounterOutcome {
        for _ in 0..50 {
            let shot = self.shoot(guid);
            if shot.kills.iter().any(|k| k.guid == guid) {
                return shot;
            }
        }
        panic!("target {guid} never fell");
    }

    fn warded(&mut self, guid: u64) {
        let health = |c: &Self| c.engine.state().active.as_ref().unwrap().enemies.iter()
            .find(|e| e.guid == guid && !e.dormant).unwrap().health;
        let before = health(self);
        assert!(before > 0);
        let shot = self.shoot(guid);
        assert!(shot.kills.is_empty() && goals(&shot, 2).is_empty());
        assert_eq!(health(self), before, "ward failed for {guid}");
        assert!(!self.engine.fight_run().unwrap().exit_is_open());
    }

    fn basin(&mut self) -> EncounterOutcome {
        self.step([245., 13.41, 232.]);
        self.step([252., 14., 232.]);
        self.step([264., 14.5, 233.])
    }
}

#[test]
fn unwanted_guests_requires_the_limbs_then_three_pearls_and_an_explicit_exit() {
    let mut engine = EncounterEngine::load(fight_kit::content(), None).unwrap();
    engine.set_player_guid(PLAYER);
    engine.set_player_job(ARCHER, 20);
    // Charged Shot is single-target: a kill cannot be a nearby actor's splash.
    engine.equip_weapon(ARCHER, WeaponFacts { item_id: 75022, power: 5, ..Default::default() });
    let outside = CharacterState {
        guid: PLAYER, position: [-1115., -14.77, -1210.9], ..fight_kit::home()
    };
    let mut c = Cave { engine, now: 1000, at: outside.position };
    for early in [false, true] {
        let zone = c.engine.begin(FIGHT, outside.clone(), ARCHER).unwrap().zoning.unwrap();
        assert_eq!(zone.name, "ss_nekark_cave");
        let ready = c.engine.on_zone_ready(ARCHER, c.now).unwrap();
        assert_eq!(goals(&ready, 1), [(REACH, 1), (NEKARK, 2)]);
        let orchid = c.actor("orchid");
        let restored = c.actor("restored");
        let door = c.engine.fight_run().unwrap().definition().guid(None);
        let pearls = ["west_pearl", "north_pearl", "east_pearl"].map(|key| c.actor(key));
        let rim = [[269., 14.3, 229.], [276., 14.3, 224.], [284., 14.6, 236.]];
        let spawns = fight_kit::spawned(&ready.replies);
        assert!(pearls.iter().all(|p| spawns.contains(p)) && spawns.contains(&orchid));
        assert!(!spawns.contains(&restored) && !spawns.contains(&door));

        c.step(zone.position);
        assert_eq!(c.send(&packets::interact(door)).win_completed, None);
        for at in [[233., 10.9, 190.], [233., 11.54, 208.], [234., 13.87, 222.]] {
            c.step(at);
        }
        let ledge = c.defeat(c.actor("ledge_1"));
        assert!(goals(&ledge, 2).is_empty());
        c.step(JUNCTION);
        if early {
            // A real detour, not a separate run: these same targets must still
            // be defeatable when we return from the flooded chamber.
            let rushed = c.basin();
            assert!(!goals(&rushed, 1).contains(&(PEARLS, 3)));
            for (p, at) in pearls.into_iter().zip(rim) {
                c.step(at);
                c.warded(p);
            }
            c.step([269., 14.69, 240.]);
            c.step([252., 14., 232.]);
            c.step(JUNCTION);
        }
        c.step([234., 14.25, 245.]);
        c.defeat(c.actor("bend_1"));
        for at in RAMP { c.step(at); }
        c.defeat(c.actor("ramp_foot_1"));
        c.step([204., 7., 247.]);
        c.defeat(c.actor("pool_1"));
        let run = c.engine.fight_run().unwrap();
        assert_eq!(run.goal("nekark"), Some((GoalState::Active, 0, 2)));
        assert_eq!(run.goal("pearls"), Some((GoalState::Waiting, 0, 3)));
        assert!(!run.exit_is_open());

        let first = c.defeat(c.actor("tentacle_sw"));
        assert_eq!(goals(&first, 2), [(NEKARK, 1)]);
        let enemies = c.engine.standing_enemies();
        assert!(pearls.iter().all(|p| enemies.iter().any(|e| e.0 == *p && e.2)));
        let second = c.defeat(c.actor("tentacle_ne"));
        assert!(goals(&second, 2).contains(&(NEKARK, 2)));
        if !early {
            assert_eq!(c.engine.fight_run().unwrap().goal("reach_orchid"), Some((GoalState::Active, 0, 1)));
            assert!(goals(&second, 1).is_empty());
        }
        for at in RAMP.into_iter().rev() { c.step(at); }
        c.step(JUNCTION);
        let entry = c.basin();
        if !early {
            assert_eq!(goals(&entry, 1), [(PEARLS, 3)]);
            assert_eq!(goals(&entry, 2), [(REACH, 1), (PEARLS, 0)]);
            assert!(lines(&entry, orchid).eq([5101850]));
        }
        c.step(rim[0]);
        c.warded(orchid);
        c.defeat(c.actor("west_guard_1"));
        assert_eq!(c.engine.fight_run().unwrap().goal("pearls"), Some((GoalState::Active, 0, 3)));
        for (i, (p, at)) in pearls.into_iter().zip(rim).enumerate() {
            c.step(at);
            let run = c.engine.fight_run().unwrap();
            assert!(!run.exit_is_open() && run.alive("kind:gloamling") > 0);
            assert_eq!(run.life(restored), Some(Life::Waiting));
            let hit = c.defeat(p);
            assert_eq!(goals(&hit, 2), [(PEARLS, i as i32 + 1)]);
            let last = i == 2;
            assert_eq!(hit.facts.contains(&FightFact::Cleared { fight: FIGHT }), last);
            assert_eq!(hit.facts.contains(&FightFact::Goal {
                fight: FIGHT, goal: "orchid_freed".into(), done: 1, of: 1,
            }), last);
            assert_eq!(c.engine.fight_run().unwrap().exit_is_open(), last);
            if last {
                let spawned = fight_kit::spawned(&hit.replies);
                assert!(spawned.contains(&restored) && spawned.contains(&door));
            }
        }
        let run = c.engine.fight_run().unwrap();
        assert_eq!(run.life(orchid), Some(Life::Gone));
        assert_eq!(run.life(restored), Some(Life::Alive));
        let mut speech = Vec::new();
        for _ in 0..12 {
            let tick = c.step(c.at);
            speech.extend(lines(&tick, restored));
        }
        assert_eq!(speech, [5101851, 5101852, 5101892]);
        assert_eq!(c.send(&packets::interact(door)).win_completed, None, "too far");
        for at in [[269., 14.69, 240.], [252., 14., 232.], JUNCTION, [233., 11.54, 208.], zone.position] {
            c.step(at);
        }
        assert_eq!(c.engine.run_phase(), Some(EncounterPhase::Fighting));
        let win = c.send(&packets::interact(door));
        assert_eq!(win.win_completed, Some(FIGHT));
        assert_eq!(c.engine.run_phase(), Some(EncounterPhase::Won));
        let close = c.send(&[26, 0, 42, 0]);
        let back = close.zoning.unwrap();
        assert_eq!((back.zone_id, back.position), (outside.zone_id, outside.position));
        assert!(close.rewards.is_empty() && !c.engine.active());
    }
}
