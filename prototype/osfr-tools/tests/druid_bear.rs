use osfr_tools::{
    encounter::{EncounterEngine, EncounterOutcome, wire},
    opening_abilities::OpeningAbilities,
};

#[path = "common/kit_fixture.rs"]
mod kit_fixture;
use kit_fixture::{Fixture, dealt, hits, shipped};

const DRUID: i32 = 13;
const START: u64 = 1000;

fn summoned(out: &EncounterOutcome) -> u64 {
    let spawn = out.replies.iter().find(|p| {
        p.starts_with(&[35, 0, 2, 0]) && p[16..20] == 1566_i32.to_le_bytes()
    }).expect("bear_m_druid AddNpc");
    assert_eq!(spawn[12..16], 408905_i32.to_le_bytes());
    assert_eq!(spawn[77..81], 1_i32.to_le_bytes(), "friendly actor");
    let guid = u64::from_le_bytes(spawn[4..12].try_into().unwrap());
    assert!(EncounterEngine::is_bear_guid(guid));
    assert!(out.replies.iter().any(|p| p.starts_with(&[35, 0, 5, 0])
        && p[4..12] == guid.to_le_bytes() && p[12..16] == 100_i32.to_le_bytes()));
    guid
}

fn removed(packets: &[Vec<u8>], guid: u64) -> bool {
    packets.iter().any(|p| p.starts_with(&[35, 0, 3, 0, 1, 0]) && p[6..14] == guid.to_le_bytes())
}

#[test]
fn bear_follows_then_closes_to_melee_without_banking_attacks() {
    let f = Fixture::new(1, 0, false);
    let mut e = f.load(DRUID, 1);
    let cast = e.cast_slot(3, 0, [-40., 0., 2.], DRUID, START).unwrap();
    let bear = summoned(&cast);
    let follow = e.tick([-30., 0., 2.], DRUID, 4000).unwrap();
    assert!(dealt(&follow).is_empty());
    assert!(follow.replies.iter().any(|p| p.starts_with(&[125, 0])
        && p[2..10] == bear.to_le_bytes() && f32::from_le_bytes(p[10..14].try_into().unwrap()) > -38.));
    let at = [-9., 0., 2.];
    let chase = e.tick(at, DRUID, 4100).unwrap();
    assert!(chase.replies.contains(&wire::animation(bear, 3, true)));
    assert!(dealt(&chase).is_empty(), "no damage from across the field");
    let hit = (1..=5).map(|i| e.tick(at, DRUID, 4100 + i * 1000).unwrap())
        .find(|out| !out.kills.is_empty()).expect("the bear caught up");
    assert!(hit.replies.contains(&wire::animation(bear, 1001, false)));
    assert_eq!(dealt(&hit).len(), 1);
    assert_eq!(hit.kills.len(), 1);
    assert_eq!((hit.kills[0].ability, hit.kills[0].job), (Some(63813), DRUID as u32));
}

#[test]
fn recast_replaces_the_actor_and_switch_or_expiry_removes_it_once() {
    let f = Fixture::new(100_000, 0, false);
    let mut e = f.load(DRUID, 5);
    let (kit, _) = e.kit_of(DRUID).unwrap();
    let ability = kit.slot(3).unwrap();
    let summon = ability.summon.as_ref().unwrap();
    let at = [0.; 3];
    let first = summoned(&e.cast_slot(3, 0, at, DRUID, START).unwrap());
    let recast_at = START + u64::from(ability.recast_ms);
    e.restore_player_energy_percent(100);
    let refused = e.cast_slot(3, 0, at, DRUID, recast_at - 1).unwrap();
    assert!(!removed(&refused.replies, first));
    let recast = e.cast_slot(3, 0, at, DRUID, recast_at).unwrap();
    let second = summoned(&recast);
    assert!(removed(&recast.replies, first));
    assert_ne!(first, second);
    let mut switched = e.clone();
    assert!(removed(&switched.set_player_job(12, 5), second));
    let expired = recast_at + u64::from(summon.ms);
    assert!(dealt(&switched.tick(at, 12, expired).unwrap()).is_empty());
    let end = e.tick(at, DRUID, expired).unwrap();
    assert!(removed(&end.replies, second));
    assert!(dealt(&end).is_empty());
    let after = e.tick(at, DRUID, expired + 1000).unwrap();
    assert!(!removed(&after.replies, second));
    assert!(dealt(&after).is_empty());
}

#[test]
fn shared_field_uses_the_current_roster_and_the_owners_hit_credit() {
    let f = Fixture::new(100_000, 0, false);
    let mut e = f.load(DRUID, 10);
    let owner = 77;
    e.set_player_guid(owner);
    let mut field = e.take_shared_fields().unwrap();
    let before = field.health(100).unwrap(); // the fixture's three identical enemies
    let abilities = OpeningAbilities::load(&shipped("")).unwrap();
    let slot = abilities.job_slot(DRUID, 3, 10).unwrap();
    let at = [0.; 3];
    let player = e.field_participant(owner, at, true);
    e.shared_motion(&mut field, &[player], START, 100).unwrap();
    let cast = e.shared_job_ability(&mut field, owner, slot, owner, at, DRUID, START).unwrap();
    let bear = summoned(&cast);
    let (kit, _) = e.kit_of(DRUID).unwrap();
    let summon = kit.slot(3).unwrap().summon.as_ref().unwrap();
    let due = START + u64::from(summon.every_ms);
    let private = e.tick(at, DRUID, due).unwrap();
    assert!(!private.replies.contains(&wire::animation(bear, 1001, false)));
    let hit = e.shared_effects(&mut field, owner, due).unwrap();
    assert!(hit.replies.contains(&wire::animation(bear, 1001, false)));
    let damage = hits(&hit);
    assert_eq!(damage.len(), 1);
    let (attacker, target, amount) = damage[0];
    assert_eq!(attacker, owner);
    assert!(amount >= summon.damage[2]);
    assert_eq!(field.health(target), Some(before - amount));
    assert!(hits(&e.shared_effects(&mut field, owner, due + 100).unwrap()).is_empty());
}
