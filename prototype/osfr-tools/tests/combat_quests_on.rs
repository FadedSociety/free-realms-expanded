//! The combat quests switched on over the combat engine (piece `quests-dialog`).
//!
//! * Every fight file a quest stands on is played in the real engine: arrival, real attacks on
//!   whatever stands, every wave, the boss a rule wakes, the exit door at the last kill and
//!   the click on it. The kills the engine reports there are kept.
//! * Every enabled quest's fight steps are then counted in the production quest engine from
//!   exactly those kills: a `defeat` inside a fight only from a kind that fight reported, a
//!   `complete_dungeon` or `enter_fight` only for a fight that was played or a shipped battle.
//!
//! The giver, the turn-in and the reward of every enabled quest are the reachability gate's
//! (`tests/enabled_quest_reachability.rs`); the packets of a field kill, a fight kill and the
//! start screen are `tests/quest_combat_steps.rs` and `tests/shared_field_kill_quest_credit.rs`.
#[path = "support/fight_kit.rs"]
mod fight_kit;
#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use fight_kit::*;
use osfr_tools::{
    encounter::{
        EncounterEngine, EncounterPhase, FightFact, KillFact, Rank,
        brain::Act,
        director::{
            self, Life,
            fight::{Action, GoalKind, GoalState, Side},
        },
    },
    inventory::Inventory,
    opening_abilities::OpeningAbilities,
    profiles::ProfileState,
    quest_engine::{
        CharacterEligibility, QuestEngine, QuestEvent, QuestProgress, QuestStatus,
    },
    rewards::RewardState,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::OnceLock,
};

const CHARACTER: u64 = 7;
const CATASTROPHE: u32 = 3_957_934;
/// The Frostfang battle has its own suite (`tests/fight_frostfang.rs`); it is still played here.
const MOST_SWINGS: usize = 60_000;

fn read(path: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The enabled fight files, in id order.
fn fight_files() -> Vec<Value> {
    let mut fights: Vec<Value> = fs::read_dir(content().join("fights"))
        .unwrap()
        .map(|entry| read(&entry.unwrap().path()))
        .filter(|fight| fight["enabled"] != false)
        .collect();
    fights.sort_by_key(|fight| fight["id"].as_u64());
    fights
}

/// Play one fight to its exit door and through it; the kinds its kills reported.
fn play(base: &EncounterEngine, file: &Value) -> (u32, BTreeSet<u32>) {
    let id = file["id"].as_u64().unwrap() as u32;
    let mut engine = base.clone();
    let row = base
        .entrances()
        .unwrap()
        .entrances
        .iter()
        .find(|r| r.fight == Some(id));
    let credit = row.and_then(|r| r.counts_as).unwrap_or(id);
    let mut origin = home();
    const MEDIC: i32 = 11;
    const ARCHER: i32 = 35;
    let job = match id {
        14098 => MEDIC,
        14076 => ARCHER,
        _ => BRAWLER,
    };
    engine.set_player_job(job, 20);
    if let Some(row) = row {
        origin.position = row.at;
        engine.handle(&click(row.guid), 1, row.at, job, 500).unwrap();
        assert_eq!(engine.take_pending_battle(row.at), Some(id), "{}", row.id);
    }
    engine.begin(id, origin.clone(), job).unwrap();
    let mut ready = engine.on_zone_ready(job, 1_000).unwrap();
    // These actors are only released when a member arrives with the right journal step.
    let journal = match id {
        13016 => Some(engine_at(3_000_372, &[15, 1, 1, 1, 1, 1], 0)),
        13076 => Some(engine_at(3958644, &[1; 2], 0)),
        14003 => Some(engine_at(3958563, &[1; 5], 0)),
        14050 => Some(engine_at(3958551, &[1; 3], 0)),
        _ => None,
    };
    if let Some(quest) = &journal {
        engine.enter_quest_fight(quest, 1_000, &mut ready);
    }
    assert!(ready.facts.contains(&FightFact::Entered { fight: credit }), "fight {id}");
    // Contract: Colder Weather needs two Scouts. Neither entrance may pay that
    // objective from guards or grant both kills from a single clear.
    let mut contract = (credit == 14033).then(|| engine_at(3030031, &[10, 2, 1], 1));
    let mut burial = (id == 14007).then(|| engine_at(3957912, &[6, 1], 0));
    let mut vysha = (id == 14007).then(|| engine_at(3957622, &[20, 1], 0));
    let mut taking_aim = (id == 14076).then(|| engine_at(3010005, &[9, 1], 0));
    if let Some(quest) = &mut vysha {
        assert!(!quest.on_event(kill(930075, None, BRAWLER as u32)).unwrap().changed);
        // Frog Log summons must not pay even when fought inside the correct cave.
        assert!(!quest.on_event(kill(930059, Some(id), BRAWLER as u32)).unwrap().changed);
    }
    let mut seen = spawned(&ready.replies);
    let first = engine.state().active.as_ref().unwrap().instance_id;
    let fight = engine
        .fight_run()
        .unwrap_or_else(|| panic!("fight {id}: the file's own run"))
        .definition()
        .clone();
    // This is a roster and credit check, not a balance simulation.
    engine.toggle_god();
    let arrive = fight.place.arrive;
    // With nothing standing the player walks the fight's named points, so a wave that waits
    // for a player there (a dungeon's finale) is called in.
    let points: Vec<[f32; 3]> = fight.points.values().flatten().copied().collect();
    let (mut now, mut kinds, mut kills) = (1_000, BTreeSet::new(), 0);
    let slots: BTreeMap<_, _> = fight.roster.iter().enumerate()
        .map(|(i, slot)| (fight.guid(Some(i)), slot)).collect();
    let actor = |key: &str| *slots.iter().find(|(_, s)| s.key == key)
        .unwrap_or_else(|| panic!("fight {id}: missing {key}")).0;
    let mut counters = BTreeMap::new();
    for (&guid, slot) in &slots {
        if fight.actors.get(&slot.key).and_then(|a| a.assist.as_ref())
            .is_some_and(|a| a.countered_lob.is_some())
        {
            assert_eq!(slot.side, Side::Ally);
            assert!(slot.interact.is_none());
            counters.insert(guid, slot.definition_id);
        }
    }
    assert_eq!(counters.len(), if id == 14076 { 2 } else { 0 });
    // Sheep run to their own pen, not along the player's escort route.
    for (&guid, slot) in &slots {
        if slot.interact.as_ref().is_some_and(|a| a.gather_at.is_some()) {
            now += 100;
            let gather = engine.handle(&click(guid), 1, slot.spot, job, now).unwrap();
            seen.extend(spawned(&gather.replies));
        }
    }
    // Only the cubs are led by a click. On a scripted road the player follows the
    // moving actor instead, even if it has a destination prop (the mine cave-in).
    let mut following = fight.objectives.iter().find(|g| g.route.is_some()).map(|goal| {
        let i = fight.targets(&goal.target)[0];
        (fight.guid(Some(i)), fight.roster[i].spot)
    });
    if id == 14098 {
        // Docaloc's lesson rejects ordinary hits. All three volunteers must be
        // within the same learned Shock Paddles cast.
        let mut jobs = OpeningAbilities::load(&content()).unwrap();
        jobs.load_job_abilities(&content().join("job_abilities.json")).unwrap();
        let paddles = jobs.job_bar(MEDIC, 15)[0].unwrap();
        assert_eq!(paddles.definition_id, 62003);
        now += 1000;
        let hit = engine.job_ability(paddles, fight.guid(Some(0)), fight.roster[0].spot, job, now).unwrap();
        assert_eq!(hit.kills.len(), 3);
        for kill in hit.kills {
            assert_eq!(kill.fight, Some(credit));
            kinds.insert(kill.kind);
            kills += 1;
        }
    }
    // These clutches hatch on approach. Breaking the first egg instead can
    // cancel the entire release, leaving its young legitimately dormant.
    if matches!(id, 14057 | 14072) {
        for rule in file["script"].as_array().unwrap() {
            let name = rule["id"].as_str().unwrap();
            if !name.ends_with("_wiggle") && !name.ends_with("_stir") {
                continue;
            }
            let point = rule["when"]["player_within"]["point"].as_str().unwrap();
            for _ in 0..12 {
                now += 250;
                let step = engine.tick(fight.points[point][0], job, now).unwrap();
                seen.extend(spawned(&step.replies));
                assert!(step.kills.is_empty());
            }
        }
    }
    if id == 13076 {
        // Garros calls his relics 5 s and 17 s after engaging. A boss rush
        // cancels the second summon, so let both arrive before attacking.
        let at = fight.roster.iter().find(|slot| slot.key == "garros").unwrap().spot;
        for _ in 0..38 {
            now += 500;
            let step = engine.tick(at, job, now).unwrap();
            seen.extend(spawned(&step.replies));
            assert!(step.kills.is_empty());
        }
        assert_eq!(engine.fight_run().unwrap().alive("garros_relic"), 2);
    }
    // Hildegarde's presentation transfers the party into the camp. The
    // following room only opens when the last camp defender dies in phase 1.
    if id == 14041 {
        for _ in 0..28 {
            now += 500;
            let step = engine.tick(fight.points["intro"][0], job, now).unwrap();
            seen.extend(spawned(&step.replies));
        }
    }
    // Cubs follow the player home. On a scripted road the direction is reversed:
    // stay with the moving escort, even if the boss is dead and the exit is open.
    let mut escorts = BTreeMap::new();
    for goal in &fight.objectives {
        if goal.route.is_some() {
            for i in fight.targets(&goal.target) {
                escorts.insert(fight.guid(Some(i)), fight.roster[i].spot);
            }
            continue;
        }
        if goal.kind != GoalKind::Escort { continue; }
        let Some(to) = &goal.to else { continue };
        let home = fight.roster.iter().find(|s| &s.key == to).unwrap().spot;
        for i in fight.targets(&goal.target) {
            now += 100;
            engine.handle(&click(fight.guid(Some(i))), 1, fight.roster[i].spot, BRAWLER, now).unwrap();
        }
        for _ in 0..120 {
            now += 250;
            let walking = engine.tick(home, BRAWLER, now).unwrap();
            seen.extend(spawned(&walking.replies));
            if engine.fight_run().unwrap().goal(&goal.id).unwrap().0 == GoalState::Done {
                break;
            }
        }
        assert_eq!(engine.fight_run().unwrap().goal(&goal.id).unwrap().0, GoalState::Done);
    }
    // Visit timed pulls before a fast clear can destroy the source or skip a phase.
    // Use the engine clock and keep the actual AddNpc order, including on approach.
    let mut visit = |at, ms: u64| {
        for _ in 0..ms.div_ceil(500) {
            now += 500;
            let tick = engine.tick(at, job, now).unwrap();
            assert!(tick.kills.is_empty(), "fight {id}: unexpected kill on approach");
            seen.extend(spawned(&tick.replies));
        }
    };
    let route: &[(&str, u64)] = match id {
        13052 => &[("pool", 500)],
        14003 => &[("warning", 500), ("basin", 500)],
        14023 => &[("first_nest", 1500), ("second_nest", 1500), ("third_nest", 1500), ("first", 500)],
        14034 => &[("rock", 4000), ("pine", 4000), ("ice_cave", 4000), ("home", 4000)],
        14041 => &[("intro", 15000)],
        14047 => &[("hill", 500)],
        14064 => &[("pool", 500)],
        14116 => &[("start", 500), ("rescue", 500)],
        14117 => &[("campfire", 500)],
        14119 => &[("challenge", 6000)],
        _ => &[],
    };
    for &(point, ms) in route {
        visit(fight.points[point][0], ms);
    }
    match id {
        // Fight Jake's temporary guards while they are exposed.
        13077 => visit(arrive, 13500),
        // Each log releases a single frog on engagement.
        14012 => for slot in fight.roster.iter().filter(|s| s.kind == "frog_log") {
            visit(slot.spot, 1000);
        },
        // Unga's challenge opens the last three nests.
        14034 => visit(slots[&actor("boss")].spot, 3500),
        14044 => visit(slots[&actor("boss")].spot, 7500),
        // Let the clutches hatch. The separate heart-bearing shells still need attacks.
        14057 | 14072 => for (name, point) in &fight.points {
            if name.ends_with("_egg") || fight.script.iter().any(|r| r.id.strip_suffix("_stir") == Some(name.as_str())) {
                visit(point[0], 3000);
            }
        },
        // The second seedling wave is a delayed action of the living tree.
        14067 => for slot in fight.roster.iter().filter(|s| s.kind == "arboreant") {
            visit(slot.spot, 11000);
        },
        _ => {}
    }
    // These outlets have a finite pool of reusable slots at their own location.
    // Fill it first, then break the outlets before attacking their replacements.
    let mut outlets = BTreeSet::new();
    for (&guid, slot) in &slots {
        if !slot.tags.iter().any(|t| t == "replenishing") || slot.tags.iter().any(|t| t == "brood") {
            continue;
        }
        let source = slots.iter().find(|(_, s)| s.side == Side::Enemy && s.spot == slot.spot
            && !s.tags.iter().any(|t| t == "replenishing")).unwrap().0;
        outlets.insert(*source);
        let deadline = now + 30_000;
        while !seen.contains(&guid) {
            now += 500;
            assert!(now <= deadline, "fight {id}: {} never emerged", slot.key);
            let tick = engine.tick(slot.spot, job, now).unwrap();
            assert!(tick.kills.is_empty());
            seen.extend(spawned(&tick.replies));
        }
    }
    if id == 13076 {
        let deadline = now + 30_000;
        while !seen.contains(&actor("source_2")) {
            now += 500;
            assert!(now <= deadline, "Garros did not call both artifacts");
            let tick = engine.tick(slots[&actor("garros")].spot, job, now).unwrap();
            assert!(tick.kills.is_empty());
            seen.extend(spawned(&tick.replies));
        }
    }
    // Bone Bog's three flocks are independent proximity triggers. Follow the climb
    // before targeting the Banshee, who is already visible on arrival. Stay near
    // each caster and clear its bats so the next capped summon can actually fire.
    let cemetery = [
        ("ridge", "west_caster", "west_bats", "flock"),
        ("east_turn", "east_caster", "east_bats", "east_flock"),
        ("crest", "ascent_3", "crest_bats", "crest_flock"),
    ];
    if id == 13072 {
        for (point, caster, tag, _) in cemetery {
            now += 700;
            let arrival = engine.tick(fight.points[point][0], BRAWLER, now).unwrap();
            seen.extend(spawned(&arrival.replies));
            let home = fight.roster.iter().find(|s| s.key == caster).unwrap().spot;
            for (i, bat) in fight.roster.iter().enumerate() {
                if !bat.tags.iter().any(|t| t == tag) {
                    continue;
                }
                let guid = fight.guid(Some(i));
                let deadline = now + 30_000;
                while engine.fight_run().unwrap().life(guid) != Some(Life::Dead) {
                    now += 700;
                    assert!(now <= deadline, "{} did not spawn and die near {caster}", bat.key);
                    let tick = engine.tick(home, BRAWLER, now).unwrap();
                    seen.extend(spawned(&tick.replies));
                    assert!(tick.kills.is_empty());
                    if let Some((_, at, false)) = engine.standing_enemies().into_iter().find(|e| e.0 == guid) {
                        let hit = engine.attack(guid, at, BRAWLER, 0, now + 100).unwrap();
                        seen.extend(spawned(&hit.replies));
                        for kill in hit.kills {
                            assert_eq!(kill.fight, Some(credit));
                            kinds.insert(kill.kind);
                            kills += 1;
                        }
                    }
                }
            }
        }
    }
    // Treeleaf's Arboreants send two groups nine seconds apart while engaged.
    // Keep each one alive through the second call before clearing its brood.
    if id == 14067 {
        for tree in fight.roster.iter().filter(|slot| slot.kind == "arboreant") {
            for _ in 0..44 {
                now += 250;
                let tick = engine.tick(tree.spot, BRAWLER, now).unwrap();
                seen.extend(spawned(&tick.replies));
                assert!(tick.kills.is_empty());
            }
        }
    }
    // A regenerating nest has a finite pool of actors. Engage it until each
    // slot has spawned once, then destroy it before its children can recycle.
    let mut nests = BTreeMap::new();
    for (index, slot) in fight.roster.iter().enumerate() {
        let Some(rules) = fight.actors.get(&slot.key).and_then(|row| row.behaviour.as_ref())
            .and_then(|brain| brain.get("rules")).and_then(Value::as_array) else { continue };
        for rule in rules {
            let Some(tag) = rule["do"][0]["summon"]["kind"].as_str() else { continue };
            let pool: Vec<_> = fight.roster.iter().enumerate()
                .filter(|(_, child)| child.tags.iter().any(|t| t == tag)
                    && child.tags.iter().any(|t| t == "replenishing"))
                .map(|(i, _)| fight.guid(Some(i))).collect();
            if !pool.is_empty() {
                nests.insert(fight.guid(Some(index)), pool);
            }
        }
    }
    let mut wait_for_rear = id == 14003;
    let mut wait_for_royal_hatch = id == 14057;
    let mut camp_cleared = false;
    let mut smuggler = "boss";
    let mut wait_for_illusions = id == 13016;
    let last = (id == 13072 || wait_for_illusions).then(|| {
        fight.guid(Some(fight.roster.iter().position(|s| s.boss).unwrap()))
    });
    let abilities = matches!(id, 14098 | 14121).then(|| {
        let mut bar = OpeningAbilities::load(&content()).unwrap();
        bar.load_job_abilities(&content().join("job_abilities.json")).unwrap();
        bar
    });
    let mut rescued_tyra = false;
    let mut next_stun = 0;
    for step in 0..MOST_SWINGS {
        let run = engine.fight_run().unwrap();
        let enemies = engine.standing_enemies();
        if counters.keys().any(|guid| run.life(*guid) == Some(Life::Alive)) {
            assert_eq!(enemies.len(), 1, "only the boss is targetable during a counter");
            assert_eq!(enemies[0].0, actor("boss"));
            assert!(enemies[0].2, "the boss is shielded through the counter");
        }
        // Optional loot chests can stay locked for the whole fight under attack.
        // They are not objectives and must not starve a rescue or a combat turn.
        let captive = run.freeable().into_iter().find(|(guid, _)| {
            let Some(use_once) = &slots[guid].interact else { return true };
            // A blocked chest must not monopolize the driver while its attackers live.
            use_once.enabled && (use_once.chest.is_none() || enemies.is_empty())
                && use_once.goal.as_ref().is_none_or(|g| run.goal(g).unwrap().0 == GoalState::Active)
        });
        // Timed bonus targets can still appear after the primary objective (Nature's Essence).
        if run.exit_is_open() && enemies.is_empty() && captive.is_none()
            // The Wraiths open the exit before the optional quest confrontation.
            && (id != 14105 || kinds.contains(&1410502))
            && fight.objectives.iter().all(|g| run.goal(&g.id).unwrap().0 == GoalState::Done)
        {
            break;
        }
        let walking = following.filter(|_| fight.objectives.iter().any(|g| {
            g.route.is_some() && run.goal(&g.id).unwrap().0 == GoalState::Active
        }));
        let camp = id == 14041 && run.alive("camp") > 0;
        let both = id == 14012 && run.alive("smugglers") == 2;
        let target = enemies.iter().copied().filter(|(guid, _, shield)| {
            if *shield || (Some(*guid) == last && enemies.len() > 1) { return false; }
            let slot = slots[guid];
            if camp || both {
                return if camp { slot.tags.iter().any(|tag| tag == "camp") } else { slot.key == smuggler };
            }
            match id {
                // The last collection stop waits for Amoranth. Walk to the preceding
                // bend with Petulia before engaging him.
                13019 if slot.boss => {
                    let [x, _, z] = following.unwrap().1;
                    let bend = fight.points["samples"][28];
                    (x - bend[0]).hypot(z - bend[2]) < 0.1
                }
                // Garros retires both sources. The first guardian must actually fall
                // to release the second; let Venoxa dismiss the latter.
                13076 => match slot.key.as_str() {
                    "source_1" | "source_2" | "slave_2" => false,
                    "venoxa" => !seen.contains(&actor("slave_1")) || seen.contains(&actor("slave_2")),
                    _ => true,
                },
                // Trigger both smugglers' half-health rescues while their partner lives.
                14012 if slot.key == "boss" => !seen.contains(&actor("han_toad")) || seen.contains(&actor("hannah_toad")),
                14037 if slot.key == "evil_1" => false,
                14039 if slot.kind == "nest" => run.alive("actor:chef_done") > 0,
                14041 if slot.tags.iter().any(|t| t == "den") => run.life(actor("camp_host")) == Some(Life::Gone),
                14057 if slot.key == "royal_egg" => false,
                14085 if slot.key == "boss" => false, // Macannis leaves after the fairies.
                14116 if slot.key == "bigfoot" => rescued_tyra && enemies.len() == 1,
                _ => true,
            }
        }).min_by_key(|(guid, _, _)| {
            let slot = slots[guid];
            if outlets.contains(guid)
                || (id == 13077 && slot.tags.iter().any(|t| t == "jumping"))
                || (id == 14116 && slot.tags.iter().any(|t| t == "tyra_guards"))
            {
                0
            } else if fight.actors.get(&slot.key).and_then(|a| a.protection.as_ref())
                .is_some_and(|p| p.damage_percent < 100 && run.alive(&p.tag) > 0)
            {
                // Clear the source first: the Grave Lord heals faster than chip damage.
                3
            } else if slot.tags.iter().any(|t| t == "replenishing") {
                2
            } else {
                1
            }
        });
        now += if walking.is_some() && target.is_none() { 200 } else { 700 };
        let mut at_tick = arrive;
        if id == 14041 && !camp && !camp_cleared {
            camp_cleared = true;
            for _ in 0..10 {
                now += 500;
                let transfer = engine.tick(arrive, job, now).unwrap();
                seen.extend(spawned(&transfer.replies));
            }
            continue;
        }
        if let Some((guid, at)) = captive {
            let mut freed = engine.handle(&click(guid), 1, at, job, now).unwrap();
            if let Some(talk) = slots[&guid].interact.as_ref().filter(|a| !a.dialogue_pages.is_empty()) {
                let goal = talk.goal.as_ref().unwrap();
                for &text in &talk.dialogue_pages {
                    assert_eq!(freed.dialogue, Some((guid, text)));
                    assert_eq!(engine.fight_run().unwrap().goal(goal).unwrap().1, 0);
                    now += 500;
                    let more = npc_quest_chain::dialogue_choice(text.try_into().unwrap());
                    freed = engine.handle(&more, 1, at, job, now).unwrap();
                    assert_eq!(freed.replies[0], [26, 0, 4, 0]);
                    engine.handle(&[26, 0, 4, 0], 1, at, job, now + 1).unwrap();
                }
                assert_eq!(freed.dialogue, None);
                assert_eq!(engine.fight_run().unwrap().goal(goal).unwrap().0, GoalState::Done);
            }
            if let Some(quest) = &burial {
                assert!(!freed.facts.iter().any(|f| matches!(f, FightFact::Freed { .. })));
                let bonus = engine.fight_run().unwrap().goal("bonus").unwrap();
                assert_eq!((bonus.1, bonus.2), (quest.progress(3957912).unwrap().counts[0], 6));
            }
            seen.extend(spawned(&freed.replies));
            at_tick = at;
        } else if let Some((guid, at, _)) = target {
            assert_eq!(slots[&guid].side, Side::Enemy, "fight {id}: non-enemy target");
            if both {
                // Both must be alive when the other drops below half health.
                smuggler = if smuggler == "boss" { "han" } else { "boss" };
            }
            if let Some(pool) = nests.remove(&guid) {
                let deadline = now + 45_000;
                while !pool.iter().all(|child| seen.contains(child)) {
                    let tick = engine.tick(at, job, now).unwrap();
                    seen.extend(spawned(&tick.replies));
                    assert!(tick.kills.is_empty());
                    now += 500;
                    assert!(now <= deadline, "fight {id}: nest {guid} did not release its brood");
                }
            }
            let hit = if let Some(bar) = abilities.as_ref().filter(|_| now >= next_stun) {
                // Docaloc requires a single three-target Shock Paddles cast. In
                // Mushroom Mania the Brawler's area stun interrupts clustered splits.
                let skill = bar.job_bar(job, 20)[0].unwrap();
                next_stun = now + skill.cooldown_ms;
                let cast = engine.job_ability(skill, guid, at, job, now).unwrap();
                if id == 14098 {
                    assert_eq!(cast.kills.len(), 3, "Shock Paddles must hit the entire lesson");
                }
                cast
            } else {
                engine.attack(guid, at, job, 0, now).unwrap()
            };
            seen.extend(spawned(&hit.replies));
            at_tick = at;
            if (wait_for_rear || wait_for_royal_hatch) && fight.roster.iter().enumerate()
                .any(|(i, slot)| slot.key == "boss" && fight.guid(Some(i)) == guid)
            {
                // Hailstorm summons the rear pack after 22 s. Arachnia must
                // cross 80% health, lay the egg and survive until it hatches.
                let (tag, ticks) = if wait_for_rear { ("rear", 92) } else { ("actor:royal_young", 22) };
                for _ in 0..ticks {
                    now += 250;
                    let tick = engine.tick(at, job, now).unwrap();
                    seen.extend(spawned(&tick.replies));
                    assert!(tick.kills.is_empty());
                    if engine.fight_run().unwrap().alive(tag) > 0 {
                        wait_for_rear = false;
                        wait_for_royal_hatch = false;
                        break;
                    }
                }
            }
            // Sy-W_AHbwcw 376–412 s: keep Liana alive after engaging her. A fast
            // kill skips the guardians; the full roster replay needs all three illusions.
            if wait_for_illusions && Some(guid) == last {
                wait_for_illusions = false;
                assert!(hit.kills.is_empty());
                let deadline = now + 30_000;
                while engine.fight_run().unwrap().alive("illusions") == 0 {
                    now += 100;
                    assert!(now <= deadline, "fight {id}: Liana never summoned her illusions");
                    let tick = engine.tick(at, BRAWLER, now).unwrap();
                    seen.extend(spawned(&tick.replies));
                    assert!(tick.kills.is_empty());
                }
                assert_eq!(engine.fight_run().unwrap().alive("actor:boss"), 0);
            }
            if wait_for_rear && slots[&guid].boss && engine.fight_run().unwrap().alive("pack") > 0 {
                wait_for_rear = false;
                let deadline = now + 30_000;
                while engine.fight_run().unwrap().alive("rear") == 0 {
                    now += 500;
                    assert!(now <= deadline, "Hailstorm never released the rear guard");
                    let tick = engine.tick(at, job, now).unwrap();
                    assert!(tick.kills.is_empty());
                    seen.extend(spawned(&tick.replies));
                }
            }
            if id == 14057 && slots[&guid].boss && engine.fight_run().unwrap().alive("actor:royal_egg") > 0 {
                // The queen lays an egg below 80%; leave her alive through its hatch.
                let deadline = now + 6000;
                while !seen.contains(&actor("royal_young")) {
                    now += 500;
                    assert!(now <= deadline, "the royal egg never hatched");
                    let tick = engine.tick(at, job, now).unwrap();
                    assert!(tick.kills.is_empty());
                    seen.extend(spawned(&tick.replies));
                }
            }
            for kill in &hit.kills {
                assert_eq!(kill.fight, Some(credit), "fight {id}: a kill names its credit");
                kinds.insert(kill.kind);
                if let Some(quest) = &mut taking_aim {
                    assert_eq!(slots[&kill.guid].side, Side::Enemy);
                    assert_eq!(kill.kind, slots[&kill.guid].definition_id);
                    quest.on_event(QuestEvent::Kill { fact: kill.clone() }).unwrap();
                }
                if let Some(quest) = &mut burial {
                    let before = quest.progress(3957912).unwrap().counts[0];
                    quest.on_event(QuestEvent::Kill { fact: kill.clone() }).unwrap();
                    let count = quest.progress(3957912).unwrap().counts[0];
                    assert_eq!(count, before + u32::from(kill.kind == 1400702));
                    let bonus = engine.fight_run().unwrap().goal("bonus").unwrap();
                    assert_eq!((bonus.1, bonus.2), (count, 6));
                    assert_eq!(bonus.0 == GoalState::Done, count == 6);
                }
                if let Some(quest) = &mut vysha {
                    let before = quest.progress(3957622).unwrap().counts[0];
                    quest.on_event(QuestEvent::Kill { fact: kill.clone() }).unwrap();
                    let cray = matches!(kill.kind, 1400706 | 930075 | 930078 | 950016);
                    assert_eq!(quest.progress(3957622).unwrap().counts[0], (before + u32::from(cray)).min(20));
                }
                if let Some(quest) = &mut contract {
                    let changed = quest.on_event(QuestEvent::Kill { fact: kill.clone() }).unwrap().changed;
                    assert_eq!(changed, engine.fight_run().unwrap().exit_is_open(), "fight {id}: only the final Scout counts");
                }
            }
            kills += hit.kills.len();
        } else if let Some(at) = fight.objectives.iter()
            .filter(|g| g.route.is_some() && run.goal(&g.id).unwrap().0 == GoalState::Active)
            .flat_map(|g| fight.targets(&g.target))
            .map(|i| fight.guid(Some(i)))
            .find_map(|guid| (run.life(guid) == Some(Life::Alive)).then(|| escorts[&guid]))
            .or_else(|| walking.map(|(_, at)| at))
        {
            at_tick = at;
        } else if !points.is_empty() {
            at_tick = points[step % points.len()];
        }
        // Return to Tyra after the correct pair falls; contact before then only calls for help.
        if id == 14116 && !rescued_tyra && engine.fight_run().unwrap().alive("tyra_guards") == 0 {
            at_tick = fight.points["rescue"][0];
            rescued_tyra = true;
        }
        // Keep a walk-through exit clear until the explicit door interaction.
        if !fight.place.exit_requires_use && engine.fight_run().unwrap().exit_is_open()
            && (at_tick[0] - fight.exit_spot()[0]).hypot(at_tick[2] - fight.exit_spot()[2]) <= 3.0
        {
            at_tick = arrive;
        }
        let tick = engine.tick(at_tick, job, now + 100).unwrap();
        for packet in &tick.replies {
            if packet.starts_with(&[125, 0]) {
                let guid = u64::from_le_bytes(packet[2..10].try_into().unwrap());
                let at = [10, 14, 18].map(|j| f32::from_le_bytes(packet[j..j + 4].try_into().unwrap()));
                if let Some(pos) = escorts.get_mut(&guid) {
                    *pos = at;
                }
                if let Some((leader, pos)) = &mut following && *leader == guid {
                    *pos = at;
                }
            }
        }
        seen.extend(spawned(&tick.replies));
        // Freed allies can land the last hit between player attacks.
        for kill in tick.kills {
            assert_eq!(kill.fight, Some(credit), "fight {id}: an ally kill names its credit");
            kinds.insert(kill.kind);
            if let Some(kind) = counters.remove(&kill.guid) {
                // A counter is a quest credit, not an enemy death. Require the actual
                // non-targetable thrower exactly once, never just another Fumbler kind.
                assert_eq!(kind, kill.kind, "fight {id}: unexpected tick kill {kill:?}");
                assert!(seen.contains(&kill.guid) && enemies.iter().all(|e| e.0 != kill.guid));
                assert_eq!(engine.fight_run().unwrap().life(kill.guid), Some(Life::Dead));
                let quest = taking_aim.as_mut().unwrap();
                assert_eq!(quest.progress(3010005).unwrap().counts[0], if counters.is_empty() { 7 } else { 3 });
                assert!(quest.on_event(QuestEvent::Kill { fact: kill }).unwrap().changed);
            } else {
                kills += 1;
            }
        }
        assert_eq!(
            engine.run_phase(),
            Some(EncounterPhase::Fighting),
            "fight {id}: nothing ends it before the door"
        );
    }
    assert!(counters.is_empty(), "fight {id}: missing assist credits {counters:?}");
    if let Some(quest) = taking_aim {
        // Two trios, two boss counters. The boss itself is not a ninth Fumbler.
        assert_eq!(quest.progress(3010005).unwrap().counts, [8, 0]);
        assert_eq!(kills, 7);
    }
    let run = engine.fight_run().unwrap();
    assert!(
        run.exit_is_open(),
        "fight {id}: the exit door never opened ({kills} kills, standing: {:?})",
        engine.standing_enemies().iter().map(|(guid, _, _)| &slots[guid].key).collect::<Vec<_>>()
    );
    // Allies (a dungeon's captives and the NPC it is fought for) are not fought, nor a
    // spawner's brood (tag `brood`) still inside it when it was destroyed (the Bixie Tunnels).
    let mut waves = BTreeMap::new();
    let mut bosses = Vec::new();
    let mut enemies = 0;
    for (i, slot) in fight.roster.iter().enumerate() {
        if slot.side != Side::Enemy {
            continue;
        }
        let guid = fight.guid(Some(i));
        let life = run.life(guid).unwrap();
        if life == Life::Waiting && slot.tags.iter().any(|t| t == "brood") {
            continue;
        }
        let spawn = seen.iter().position(|&g| g == guid)
            .unwrap_or_else(|| panic!("fight {id}: {} never appeared", slot.key));
        // A freed sentinel can die before Venoxa dismisses it. Withdrawn
        // eggs and thorn guards return to Waiting, but must have appeared.
        if life == Life::Dead {
            enemies += 1;
        } else if slot.kind == "egg" && (id == 14072 || (id == 14057 && slot.key.ends_with("_egg"))) {
            // These visible shells are withdrawn by the hatch rule, not killed.
            assert!(fight.script.iter().flat_map(|rule| &rule.steps).any(|step| {
                matches!(step.action, Action::Withdraw)
                    && step.on.as_ref().is_some_and(|tag| slot.tags.contains(tag))
            }));
            assert_eq!(life, Life::Waiting, "fight {id}: {} did not hatch", slot.key);
        } else {
            let retired = fight.script.iter().flat_map(|rule| &rule.steps).any(|step| {
                step.on.as_ref().is_some_and(|tag| slot.tags.contains(tag))
                    && matches!((&step.action, life),
                        (Action::Brain(Act::Leave(_)), Life::Gone) | (Action::Withdraw, Life::Waiting))
            });
            assert!(retired, "fight {id}: {} left in {life:?}", slot.key);
        }
        if let Some((wave, _)) = slot.wave {
            let (first_spawn, count) = waves.entry(wave).or_insert((spawn, 0));
            *first_spawn = (*first_spawn).min(spawn);
            *count += 1;
        }
        if slot.boss {
            bosses.push((&slot.key, life));
        }
    }
    if let Some(quest) = contract {
        assert_eq!(quest.progress(3030031).unwrap().counts[1], 1, "fight {id}");
        assert_eq!(bosses.len(), 1, "fight {id}: guards must not show boss bars");
    }
    if let Some(quest) = vysha {
        assert_eq!(quest.progress(3957622).unwrap().counts, [20, 0]);
    }
    if let Some(mut quest) = burial {
        assert_eq!(quest.progress(3957912).unwrap().counts, [6, 0]);
        quest.on_event(QuestEvent::TalkToNpc { npc_id: 9500000076 }).unwrap();
        assert_eq!(quest.state().pending_turnin, Some(3957912));
        let inventory = Inventory::load(npc_quest_chain::reference_with_reward_items(), None).unwrap();
        let coins = inventory.state().coins;
        let profiles = ProfileState {
            version: 1,
            active: BRAWLER,
            unlocked: BTreeSet::from([BRAWLER]),
            experience: BTreeMap::new(),
        };
        let bag = RewardState::new(inventory, profiles, 1000);
        let (_, paid) = quest.finish_turnin(3957912, &bag).unwrap();
        assert_eq!(quest.progress(3957912).unwrap().status, QuestStatus::Completed);
        assert_eq!(paid.inventory.state().coins, coins + 24);
        assert!(!quest.finish_turnin(3957912, &paid).unwrap().0.changed);
    }
    // Proximity waves are stored by ID. Check and report them in route order.
    let wave_order: Vec<_> = if id == 13072 {
        assert_eq!(waves.len(), cemetery.len());
        cemetery
            .iter()
            .map(|&(_, _, _, name)| {
                let w = fight.waves.iter().position(|wave| wave.id == name).unwrap();
                waves[&w]
            })
            .collect()
    } else {
        waves.values().copied().collect()
    };
    assert!(wave_order.iter().map(|w| w.0).is_sorted(), "fight {id}: wave starts {waves:?}");
    for goal in &fight.objectives {
        assert_eq!(run.goal(&goal.id).unwrap().0, GoalState::Done, "fight {id}: {}", goal.id);
    }
    assert_eq!(
        run.kills as usize, enemies,
        "fight {id}: every enemy of the roster was fought"
    );
    // A kind with no kill-credit id reports no kill (the captured battle's Prowlers); the
    // quest fights give every kind one.
    assert!(
        kills == enemies || id == 12365,
        "fight {id}: {kills} kills reported for {enemies} enemies"
    );
    let exit = fight.exit_spot();
    if fight.place.exit_requires_use {
        engine.tick(arrive, job, now + 500).unwrap();
        let approach = engine.tick(exit, job, now + 1_000).unwrap();
        assert_eq!(approach.win_completed, None, "fight {id}: Exit needs an interaction");
        assert!(engine.fight_run().unwrap().exit_is_open());
    }
    let won = engine
        .handle(
            &click(fight.guid(None)),
            1,
            [exit[0], exit[1], exit[2] - 2.0],
            job,
            now + 5_000,
        )
        .unwrap();
    assert_eq!(engine.run_phase(), Some(EncounterPhase::Won), "fight {id}");
    assert!(won.facts.contains(&FightFact::Won { fight: credit }), "fight {id}");
    assert_eq!(won.win_completed, Some(credit), "fight {id}");
    assert_eq!(won.rewards.len(), 1, "fight {id}");
    if id == 14016 {
        assert!(matches!(won.rewards[0].items.last(), Some((75871..=75882, 1))));
    }
    if id == 14007 {
        assert!(matches!(won.rewards[0].items.last(), Some((75853..=75858, 1))));
    }
    // The file's coins, and the wheel's coin slot when the wheel stops on it (rc-0137).
    // A bonus purse flagged `bonus_currency_on_completion` is paid as its own reward
    // when the bonus goal completes, not with the primary win.
    let bonus_coins = if file["rewards"]["bonus_currency_on_completion"].as_bool().unwrap_or(false) {
        0
    } else {
        file["rewards"]["bonus"]["coins"].as_u64().unwrap_or(0)
    };
    let coins = file["rewards"]["coins"].as_u64().unwrap_or(0) + bonus_coins;
    let slot = file["rewards"]["wheel_coins"].as_u64().unwrap_or(0);
    let paid = u64::from(won.rewards[0].coins);
    assert!(
        paid == coins || (slot > 0 && paid == coins + slot),
        "fight {id}: the file's coins are paid"
    );
    let returned = engine.exit().unwrap();
    assert_eq!(returned.zoning.unwrap().position, origin.position, "fight {id}");
    // Repeatable fights must not persist a spent reward flag or a live instance.
    let saved = serde_json::to_vec(engine.state()).unwrap();
    let restored: osfr_tools::encounter::EncounterState = serde_json::from_slice(&saved).unwrap();
    assert!(restored.active.is_none() && !restored.rewarded.contains(&id), "fight {id}");
    assert_ne!(restored.next_instance_id, first, "fight {id}");
    let duplicate = engine.exit().unwrap();
    assert!(duplicate.zoning.is_none() && duplicate.rewards.is_empty(), "fight {id}");
    if let Some(row) = row {
        engine.handle(&click(row.guid), 1, row.at, job, now + 6_000).unwrap();
        assert_eq!(engine.take_pending_battle(row.at), Some(id), "{}", row.id);
    }
    engine.begin(id, origin, job).unwrap();
    engine.on_zone_ready(job, now + 7_000).unwrap();
    assert_ne!(engine.state().active.as_ref().unwrap().instance_id, first, "fight {id}");
    let replay = engine.fight_run().unwrap();
    assert_eq!(replay.kills, 0, "fight {id}");
    if matches!(id, 14007 | 14016) {
        assert_eq!(replay.goal("bonus").unwrap().1, 0);
    }
    assert!(!replay.exit_is_open(), "fight {id}");
    let sizes: Vec<_> = wave_order.into_iter().map(|(_, n)| n).collect();
    eprintln!("cleared: {id} credit={credit} waves={sizes:?} bosses={bosses:?} deaths={enemies} coins={paid}");
    (credit, kinds)
}

/// Fight id to the kinds its kills report: every fight file played, plus the rosters of the
/// `field_battles.json` rows (their runs are `tests/field_battle_roster.rs`).
fn fights_played() -> &'static BTreeMap<u32, BTreeSet<u32>> {
    static PLAYED: OnceLock<BTreeMap<u32, BTreeSet<u32>>> = OnceLock::new();
    PLAYED.get_or_init(|| {
        let mut base = EncounterEngine::load(content(), None).unwrap();
        base.load_field_battles(&content().join("field_battles.json")).unwrap();
        base.prepare_fights().unwrap();
        let mut played: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for file in fight_files() {
            let id = file["id"].as_u64().unwrap() as u32;
            let (credit, kinds) = play(&base, &file);
            if credit != id {
                played.entry(credit).or_default().extend(&kinds);
            }
            played.entry(id).or_default().extend(kinds);
        }
        let battles = read(&content().join("field_battles.json"));
        for battle in battles["battles"].as_array().unwrap() {
            let kinds = battle["enemies"]
                .as_array()
                .unwrap()
                .iter()
                .map(|enemy| enemy["definition_id"].as_u64().unwrap() as u32);
            played
                .entry(battle["id"].as_u64().unwrap() as u32)
                .or_default()
                .extend(kinds);
        }
        played
    })
}

#[test]
fn dojo_timelines_share_only_the_scene_and_return_to_their_own_entrances() {
    let mut base = EncounterEngine::load(content(), None).unwrap();
    base.load_field_battles(&content().join("field_battles.json")).unwrap();
    base.prepare_fights().unwrap();
    let play_story = |id: u32| {
        let file = read(&content().join(format!("fights/{id}.json")));
        let (credit, kinds) = play(&base, &file);
        assert_eq!(credit, id);
        assert!(!kinds.is_empty());
        kinds
    };
    let past = play_story(13135);
    let present = play_story(13136);
    assert!(past.is_disjoint(&present));
}
#[test]
fn every_quest_fight_plays_from_arrival_through_the_exit_door() {
    let played = fights_played();
    let files = fight_files();
    assert!(files.len() >= 40, "the quest fights ship: {}", files.len());
    // A load of the same scene with a different roster is not proof for this fight.
    for file in &files {
        let id = file["id"].as_u64().unwrap() as u32;
        assert!(!played[&id].is_empty(), "fight {id} reported no kill");
        let arena = file["place"]["arena"].as_str().unwrap();
        let loaded = format!("fight {id} loaded {arena}");
        let documented = file["source"].as_array().unwrap().iter().any(|row| {
            let evidence = row["evidence"].as_str().unwrap();
            evidence.contains("needs one native load")
                || (row["kind"] == "capture"
                    && evidence.contains("client-baseline-")
                    && evidence.contains(&loaded))
        });
        assert!(
            arena == "sg_random_encounter_clearing" || documented,
            "fight {id}: document a native load of {arena} or mark the scene unproven"
        );
    }
    // The loader the engine uses takes the whole folder at once (ids, limits, the catalogue).
    let loaded = director::load_dir(&content()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(loaded.iter().filter(|f| f.is_enabled()).count(), files.len());
}

fn eligibility() -> CharacterEligibility {
    CharacterEligibility {
        player_level: 20,
        nonmember_quest_limit: 30,
        member_quest_limit: 30,
        ..Default::default()
    }
}

/// The shipped catalogue with `quest` active and every step before `step` done.
fn engine_at(quest: u32, required: &[u32], step: usize) -> QuestEngine {
    let engine =
        QuestEngine::from_split_content(&content(), CHARACTER, eligibility(), None).unwrap();
    let mut state = engine.state().clone();
    let counts = required
        .iter()
        .enumerate()
        .map(|(index, required)| if index < step { *required } else { 0 })
        .collect();
    state.quests.insert(
        quest,
        QuestProgress {
            status: QuestStatus::Active,
            counts,
        },
    );
    let mut active = QuestEngine::from_split_content(&content(), CHARACTER, eligibility(), Some(state)).unwrap();
    if quest == CATASTROPHE {
        assert!(active.set_open_events(&BTreeSet::from([quest])).is_empty());
    }
    active
}

fn kill(kind: u32, fight: Option<u32>, job: u32) -> QuestEvent {
    QuestEvent::Kill {
        fact: KillFact {
            kind,
            guid: 1,
            rank: Rank::Normal,
            tags: Vec::new(),
            zone: 0,
            area: None,
            fight,
            solo: true,
            job,
            ability: None,
            item: None,
        },
    }
}

#[test]
fn chaggis_counts_only_nibblers_in_the_battle() {
    let mut quest = engine_at(3957451, &[9, 1], 0);
    for (enemy, fight) in [(930015, None), (930015, Some(14070)), (950169, Some(14066))] {
        assert!(!quest.on_event(kill(enemy, fight, BRAWLER as u32)).unwrap().changed);
    }
    quest.on_event(kill(930015, Some(14066), BRAWLER as u32)).unwrap();
    assert_eq!(quest.state().quests[&3957451].counts, [1, 0]);
}

#[test]
fn cook_off_catastrophe_keeps_partial_servant_credit_on_a_fresh_entry_after_reload() {
    use osfr_tools::quest_engine::QuestDenial;
    const TARISA: u64 = 9_000_000_213;
    let quest = CATASTROPHE;
    let mut player = eligibility();
    player.member = true;
    player.job_levels.insert("chef".into(), 20);
    player.job_levels.insert("brawler".into(), 4);
    let mut journal = QuestEngine::from_split_content(&content(), CHARACTER, player.clone(), None).unwrap();
    assert!(journal.event_quests().any(|pair| pair == (quest, "seaside_summer_splash")));
    let open = BTreeSet::from([quest]);
    assert!(journal.set_open_events(&open).is_empty());
    assert_eq!(journal.offer(quest, TARISA).denial, Some(QuestDenial::Level));
    player.player_level = 1;
    player.job_levels.insert("medic".into(), 5);
    journal.set_eligibility(player.clone());
    assert!(journal.offer(quest, TARISA).changed);
    assert!(journal.accept(quest).changed);

    let servant = |kind| kill(kind, Some(14086), 11);
    for other in [kill(930074, None, 11), kill(930008, Some(14074), 11),
        servant(930075), servant(1408601), QuestEvent::CompleteDungeon { encounter_id: 14086 }] {
        assert!(!journal.on_event(other).unwrap().changed);
    }
    for kind in [930074, 930074, 930008, 930008, 930008] {
        assert!(!journal.on_event(servant(kind)).unwrap().activated_step());
    }
    assert!(!journal.on_event(QuestEvent::TalkToNpc { npc_id: TARISA }).unwrap().changed);
    let saved = serde_json::to_vec(journal.state()).unwrap();
    let state = serde_json::from_slice(&saved).unwrap();
    let mut resumed = QuestEngine::from_split_content(&content(), CHARACTER, player, Some(state)).unwrap();
    assert!(resumed.set_open_events(&open).is_empty());
    assert_eq!(resumed.progress(quest).unwrap().counts, [5, 0]);
    assert!(!resumed.on_event(QuestEvent::EnterFight { fight_id: 14086 }).unwrap().changed);
    for (count, kind) in [(6, 930074), (7, 930074), (8, 930008)] {
        let hit = resumed.on_event(servant(kind)).unwrap();
        assert_eq!(hit.activated_step(), count == 8);
        assert_eq!(resumed.progress(quest).unwrap().counts, [count, 0]);
    }
    assert!(!resumed.on_event(servant(930008)).unwrap().changed);
    let mut journal = osfr_tools::startup_selfdata::QuestRecords::default();
    resumed.restore_journal(&mut journal, &BTreeSet::new()).unwrap();
    let row = journal.first.iter().find(|r| r.quest_id() == quest).unwrap();
    assert_eq!(row.prefix[29], 0, "future quest notices must not be muted");
    assert_eq!(&row.prefix[30..], &0.5f32.to_le_bytes());
    let goals = &row.objectives;
    assert_eq!(goals.iter().map(|g| (g.key, g.tail[0], g.tail[4], g.tail[8])).collect::<Vec<_>>(),
        [(1, 2, 8, 8), (2, 1, 0, 1)], "eight earned, only the return goal active");
    assert!(resumed.on_event(QuestEvent::TalkToNpc { npc_id: TARISA }).unwrap().changed);
    assert_eq!(resumed.state().pending_turnin, Some(quest));
}

#[test]
fn warm_fuzzy_feeling_excludes_ordinary_bears_and_other_instances() {
    let mut quest = engine_at(3958139, &[20, 1], 0);
    for (kind, fight) in [(930051, None), (930051, Some(14042)), (1404201, Some(14016)), (950101, Some(14042))] {
        assert!(!quest.on_event(kill(kind, fight, BRAWLER as u32)).unwrap().changed);
    }
    quest.on_event(kill(1404201, Some(14042), BRAWLER as u32)).unwrap();
    assert_eq!(quest.progress(3958139).unwrap().counts, [1, 0]);
}

#[test]
fn safety_first_counts_both_species_before_whigguma_in_either_order() {
    const QUEST: u32 = 3957514;
    let talk = || QuestEvent::TalkToNpc { npc_id: 9500000231 };
    let open = |q: &QuestEngine| q.current_objectives(QUEST).iter().map(|o| o.id).collect::<Vec<_>>();
    let moldy = (950169, 6, 1);
    let rotten = (1407001, 3, 2);
    for (first, second) in [(rotten, moldy), (moldy, rotten)] {
        let mut q = engine_at(QUEST, &[6, 3, 1], 0);
        assert_eq!(open(&q), [1, 2]);
        for (kind, fight) in [(2813, Some(14070)), (first.0, None), (second.0, Some(14066))] {
            assert!(!q.on_event(kill(kind, fight, 43)).unwrap().changed);
        }
        let hit = |kind| kill(kind, Some(14070), 43);
        for _ in 0..first.1 {
            assert!(!q.on_event(hit(first.0)).unwrap().activated_step());
        }
        assert_eq!(open(&q), [second.2]);
        assert!(!q.on_event(hit(first.0)).unwrap().changed);
        assert!(!q.on_event(talk()).unwrap().changed);
        q = QuestEngine::from_split_content(&content(), CHARACTER, eligibility(), Some(q.state().clone())).unwrap();
        let mut journal = osfr_tools::startup_selfdata::QuestRecords::default();
        q.restore_journal(&mut journal, &BTreeSet::new()).unwrap();
        let row = journal.first.iter().find(|r| r.quest_id() == QUEST).unwrap();
        let states = row.objectives.iter().map(|g| (g.key, g.tail[0], g.tail[8])).collect::<Vec<_>>();
        assert_eq!(states, [(1, if first.2 == 1 { 2 } else { 1 }, 6),
                            (2, if first.2 == 2 { 2 } else { 1 }, 3), (3, 0, 1)]);
        for n in 1..=second.1 {
            assert_eq!(q.on_event(hit(second.0)).unwrap().activated_step(), n == second.1);
        }
        assert_eq!(q.progress(QUEST).unwrap().counts, [6, 3, 0]);
        assert_eq!(open(&q), [3]);
        assert!(q.on_event(talk()).unwrap().changed);
        assert_eq!(q.state().pending_turnin, Some(QUEST));
    }
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// Every enabled quest: each `defeat` that names kinds or a fight, each `complete_dungeon` and
/// each `enter_fight` counts from what a played fight (or the open world) reports.
#[test]
fn every_enabled_fight_step_counts_from_the_kills_the_fights_report() {
    let played = fights_played();
    let (mut steps, mut in_fights) = (0, BTreeSet::new());
    for entry in fs::read_dir(content().join("quests")).unwrap() {
        let document = read(&entry.unwrap().path());
        for record in document["records"].as_array().unwrap() {
            if record["enabled"] == false {
                continue;
            }
            let quest = number(&record["id"]).unwrap();
            let goals = record["objectives"].as_array().unwrap();
            let required: Vec<u32> = goals
                .iter()
                .map(|goal| number(&goal["count"]).or(number(&goal["quantity"])).unwrap_or(1))
                .collect();
            for (step, goal) in goals.iter().enumerate() {
                let fight = number(&goal["in_fight"]);
                let event = match goal["kind"].as_str().unwrap_or_default() {
                    "defeat" => {
                        // A step with an area, zone, ability or item rule is its own suite's.
                        if ["in_area", "in_zone", "ability", "item"]
                            .iter()
                            .any(|key| !goal[*key].is_null() || !goal["with"][*key].is_null())
                        {
                            continue;
                        }
                        let kinds: Vec<u32> = number(&goal["model_id"])
                            .into_iter()
                            .chain(goal["kinds"].as_array().into_iter().flatten().filter_map(number))
                            .collect();
                        let kind = match (fight, kinds.first()) {
                            // Inside a fight: a kind that fight really reported.
                            (Some(id), _) => {
                                let reported = played.get(&id).unwrap_or_else(|| {
                                    panic!("quest {quest}: fight {id} is not a played fight")
                                });
                                in_fights.insert(id);
                                *reported
                                    .iter()
                                    .find(|kind| kinds.is_empty() || kinds.contains(kind))
                                    .unwrap_or_else(|| {
                                        panic!("quest {quest}: fight {id} reports none of {kinds:?}")
                                    })
                            }
                            (None, Some(kind)) => *kind,
                            (None, None) => continue,
                        };
                        let job = number(&goal["with"]["job"]).unwrap_or(43);
                        if fight.is_some() {
                            let mut engine = engine_at(quest, &required, step);
                            let outside = engine.on_event(kill(kind, None, job)).unwrap();
                            assert!(
                                !outside.changed,
                                "quest {quest} step {step}: a kill outside fight {fight:?} counts nothing"
                            );
                        }
                        kill(kind, fight, job)
                    }
                    "complete_dungeon" => {
                        let id = number(&goal["encounter_id"]).unwrap();
                        assert!(
                            played.contains_key(&id) || id == 411,
                            "quest {quest}: fight {id} is not a played fight"
                        );
                        QuestEvent::CompleteDungeon { encounter_id: id }
                    }
                    "enter_fight" => {
                        let id = number(&goal["fight_id"]).unwrap();
                        assert!(
                            played.contains_key(&id),
                            "quest {quest}: fight {id} is not a played fight"
                        );
                        QuestEvent::EnterFight { fight_id: id }
                    }
                    _ => continue,
                };
                let mut engine = engine_at(quest, &required, step);
                assert!(
                    engine.on_event(event).unwrap().changed,
                    "quest {quest} step {step}: the fight's own fact counts"
                );
                assert_eq!(engine.progress(quest).unwrap().counts[step], 1);
                steps += 1;
            }
        }
    }
    assert!(steps >= 35, "fight steps counted: {steps}");
    assert!(!in_fights.is_empty(), "some step names its fight");
}
