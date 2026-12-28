use super::*;
use mining_quest_chain::word;
use osfr_tools::game_rules::{GameRuleSet, MembershipState};

fn membership(r: &mut FarmRun, active: bool, end: Option<u64>) {
    r.client.game.set_game_rules(GameRuleSet::new(
        MembershipState::new(active, end), Default::default(),
    ));
}

fn stars(r: &FarmRun) -> u32 {
    let g = &r.client.game;
    g.own_house_lot(g.visiting_house().unwrap()).unwrap().farm.unwrap().xp
}

fn select_tool(r: &mut FarmRun, tool: u8, allowed: bool) {
    let shed = if r.client.at.zone_id == 34 { 3415 } else { 3799 };
    r.use_actor(&r.fixture(shed));
    let list = r.send(vec![188, 0, 6, 0]);
    let row = response(&list, 188, 22)[8..].chunks_exact(64)
        .find(|row| word(row, 4) == u32::from(tool)).unwrap();
    assert_eq!(row[63], u8::from(allowed));
    let equip = r.send(vec![188, 0, 7, 0, tool, 0, 0, 0]);
    assert_eq!(&response(&equip, 188, 23)[4..], &[u8::from(allowed), tool, 0, 0, 0]);
}

fn trial_notice(out: &Outcome, reason: Option<u32>) {
    let is_notice = |p: &Vec<u8>| p.starts_with(&[188, 0, 30, 0]);
    let mut notices = out.replies.iter().filter(|p| is_notice(p));
    if let Some(reason) = reason {
        let packet = notices.next().unwrap();
        assert_eq!((packet.len(), word(packet, 4), word(packet, 8)), (12, reason, 0));
    }
    assert!(notices.next().is_none());
    assert!(!out.nearby.iter().any(is_notice));
    if let Some(shared) = &out.house_broadcast {
        assert!(!shared.packets.iter().any(is_notice));
    }
}

#[test]
fn trial_stops_one_star_before_five_on_each_lot_and_renewal_keeps_earned_stars() {
    let mut r = FarmRun::from_save(3_960_002, &[], |housing| {
        for lot in &mut housing.lots {
            if let Some(f) = &mut lot.farm { f.xp = 1528; }
        }
    });
    for (npc, model) in [(CHUG, 3424), (REGINALD, 3786)] {
        membership(&mut r, false, None);
        r.loaded = r.visit(npc);
        assert_eq!(stars(&r), 1528);
        let weeds = spawns(&r.loaded).filter(|s| s.model_id == model).take(4).collect::<Vec<_>>();
        for (weed, notice) in weeds.iter().zip([Some(1), None]) {
            r.use_actor(weed);
            let pulled = r.tick(10_000);
            assert!(npc_quest_chain::removed(&pulled, weed.actor_id));
            trial_notice(&pulled, notice);
            assert!(!pulled.replies.iter().any(|p| p.starts_with(&[188, 0, 29, 0])));
            assert_eq!(stars(&r), 1529);
        }
        r.loaded = r.visit(npc);
        trial_notice(&r.loaded, None);
        assert_eq!(stars(&r), 1529);
        select_tool(&mut r, 9, false);
        membership(&mut r, true, None);
        r.use_actor(&weeds[2]);
        let promotion = r.tick(10_000);
        trial_notice(&promotion, None);
        assert_eq!(word(response(&promotion, 188, 29), 15), 5);
        select_tool(&mut r, 9, true);
        r.equip(0);
        membership(&mut r, false, None);
        r.use_actor(&weeds[3]);
        r.tick(10_000);
        assert_eq!(stars(&r), 1530);
        select_tool(&mut r, 9, false);
        select_tool(&mut r, 4, true);
    }
}

// Arrange one star below each FactoryRanks threshold, then do the actual
// work. Both seed and tool menus must reflect the promotion before relog.
#[test]
fn every_promotion_unlocks_the_right_seed_and_tool_on_each_farm() {
    let mut r = FarmRun::begin(3_960_002, &[]);
    let base = r.client.game.state();
    let thresholds = [180, 540, 990, 1530, 2370, 3330, 4410, 5910, 7710, 10230,
        13110, 16890, 21930, 28410, 35700, 45000, 57600, 72810, 90000];
    for (level, xp) in (2u32..).zip(thresholds) {
        let mut save = base.clone();
        for lot in &mut save.housing.as_mut().unwrap().lots {
            if let Some(f) = &mut lot.farm { f.xp = xp - 1; }
        }
        r.client.game = r._fixture.game(Some(save));
        r.client.at.zone_id = 0;
        r.client.game.set_event_clock(Some(SOWING));
        for (npc, weed, shed) in [(CHUG, 3424, 3415), (REGINALD, 3786, 3799)] {
            r.loaded = r.visit(npc);
            assert_eq!(stars(&r), xp - 1);
            let menu = r.open_bed(SOWING, BED);
            let bed = u64::from_le_bytes(response(&menu, 188, 24)[4..12].try_into().unwrap());
            let check = |r: &mut FarmRun, menu: &Outcome, rank: u32| {
                let rows = response(menu, 188, 24);
                let seeds = &rows[16..16 + 8 * word(rows, 12) as usize];
                for (item, needed) in (38718..).zip([3, 5].into_iter().chain(7..=20)) {
                    assert_eq!(seeds.chunks_exact(8).any(|p| word(p, 4) == item), rank >= needed,
                               "seed {item}, rank {rank}, farm {npc}");
                }
                r.use_actor(&r.fixture(shed));
                let list = r.send(vec![188, 0, 6, 0]);
                let tools = &response(&list, 188, 22)[8..];
                for (tool, needed) in (4..).zip([3, 10, 6, 7, 8, 5, 14, 12, 20, 17]) {
                    let row = tools.chunks_exact(64).find(|p| word(p, 4) == tool).unwrap();
                    assert_eq!(row[63], u8::from(rank >= needed), "tool {tool}, rank {rank}");
                }
            };
            check(&mut r, &menu, level - 1);
            r.use_actor(&r.fixture(weed));
            let paid = r.tick(10_000);
            assert_eq!(stars(&r), xp);
            trial_notice(&paid, None);
            let popup = response(&paid, 188, 29);
            let percent = if level == 20 { 100 } else { 0 };
            assert_eq!((word(popup, 15), word(popup, 19)), (level, percent));
            let shared = &paid.house_broadcast.as_ref().unwrap().packets;
            assert!(!shared.iter().any(|p| p.starts_with(&[188, 0, 29, 0])));
            assert!(shared.iter().any(|p| p.starts_with(&[35, 0, 41, 0]) && word(p, 16) == 15263));
            r.pose(BED);
            let reopened = r.click(osfr_tools::housing_service::fixture_actor_guid(bed));
            check(&mut r, &reopened, level);
        }
    }
}
#[test]
fn expiring_during_a_cut_or_with_a_full_soaker_releases_only_temporary_stock() {
    let mut r = FarmRun::begin(3_960_002, &[(15966, 1)]);
    let end = SOWING / 1000 + 1;
    let plant = r.sow(BERRY, SOWING, BED);
    membership(&mut r, true, Some(end));
    r.equip(10);
    let tree = r.fixture(3573);
    let before = (stars(&r), coins(&r.client.game));
    response(&r.use_actor(&tree), 36, 3);
    r.client.game.set_event_clock(Some(end * 1000));
    let stopped = r.tick(10_000);
    response(&stopped, 36, 18);
    trial_notice(&stopped, Some(2));
    assert_eq!(&response(&stopped, 188, 23)[4..], &[1, 0, 0, 0, 0]);
    assert!(stopped.house_broadcast.is_none());
    assert_eq!(r.held(15966), 1);
    assert_eq!((stars(&r), coins(&r.client.game)), before);
    select_tool(&mut r, 10, false);
    membership(&mut r, true, Some(end + 1));
    r.equip(12);
    r.use_actor(&r.fixture(3519));
    r.tick(10_000);
    assert_eq!(r.held(15970), 20);
    r.client.game.set_event_clock(Some((end + 1) * 1000));
    let expired = r.use_actor(&plant);
    trial_notice(&expired, Some(2));
    assert_eq!(&response(&expired, 188, 23)[4..], &[1, 0, 0, 0, 0]);
    assert!(!expired.replies.iter().any(|p| p.starts_with(&[36, 0, 3, 0])));
    assert_eq!(r.held(15970), 0);
    r.water(&plant);
    membership(&mut r, true, None);
    r.equip(10);
    r.use_actor(&tree);
    assert!(spawns(&r.tick(10_000)).any(|s| s.model_id == 3574));
    assert_eq!(r.held(15966), 0);
}

#[test]
fn membership_expiring_mid_sowing_keeps_the_seed_and_locks_the_second_chute() {
    let mut r = FarmRun::begin(3_960_002, &[(38_719, 1), (38_738, 1), (38_739, 1)]);
    let menu = r.open_bed(SOWING, BED);
    membership(&mut r, true, Some(SOWING / 1000 + 1));
    response(&r.select_seed(&menu, 38_719), 36, 3);
    r.client.game.set_event_clock(Some(SOWING + 1000));
    let stop = r.tick(10_000);
    response(&stop, 36, 18);
    trial_notice(&stop, Some(2));
    assert_eq!(r.held(38_719), 1);
    assert!(stop.house_broadcast.is_none());
    market::open_machine(&mut r);
    let samples = [(38_738, 1), (38_739, 1)];
    market::mix(&mut r, &samples, false);
    membership(&mut r, true, None);
    market::mix(&mut r, &samples, true);
    assert_eq!(r.held(38_721), 2);
    r.loaded = r.visit(CHUG);
    let bed = r.fixture(3416);
    let menu = r.use_actor(&bed);
    r.plant(&menu, 38_719);
    assert_eq!(r.held(38_719), 0);
}
