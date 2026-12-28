use super::*;
use crate::snowfight::{self as sf, field, Match, Team};

fn action(slot: i32, target: u64) -> Vec<u8> {
    let mut p = vec![36, 0, 10, 0];
    for word in [1_i32, slot, 0] { p.extend(word.to_le_bytes()); }
    p.extend(target.to_le_bytes());
    p
}

#[test]
fn calvin_offers_the_official_field_only_while_snow_days_is_open() {
    let mut game = load(OPEN, None);
    game.encounter = Some(EncounterEngine::load(&crate::content::bundled_content(), None).unwrap());
    game.snow_line_stats = Some((0, 0));
    let invitation = |p: &Vec<u8>| p.starts_with(&[26, 0, 3, 0]) && p[4..8] == 420408u32.to_le_bytes();
    assert!(talk_to(&mut game, sf::CALVIN, 5_000).replies.iter().any(invitation));
    game.set_event_clock(Some(OPEN - 120 * DAY));
    assert!(!game.can_queue_snowfight());
    let closed = talk_to(&mut game, sf::CALVIN, 6_000);
    assert!(closed.replies.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
    assert!(!closed.replies.iter().any(invitation));
}
fn enter() -> (Gameplay, CharacterState, CharacterState) {
    let mut game = load(OPEN, None);
    game.encounter = Some(EncounterEngine::load(&crate::content::bundled_content(), None).unwrap());
    start(&mut game, 2);
    let origin = CharacterState { position: [120.4,22.07,378.2], ..at_trina(&game) };
    let mut table = Match::new(77, &[(1,Team::Blue), (42,Team::Red)], 0).unwrap();
    game.sit_snowfight(&table, origin.clone());
    table.loaded(42, 100);
    game.snow_table = Some(Box::new(table));
    let scene = game.tick(&origin, 110).unwrap().scene_zoning.unwrap();
    assert_eq!(scene.scene, "sh_snowball_battle");
    let mut player = origin.clone();
    player.zone_id = scene.id as u32;
    player.position = field::spawn(Team::Blue,0);
    let init = game.initialize_world(&player, 200).unwrap();
    let has = |head: &[u8]| init.replies.iter().any(|p| p.starts_with(head));
    assert!(has(&[39,0,17]) && has(&[36,0,5,0]));
    assert!(!game.snow_table.as_mut().unwrap().cast(1, 1, 0, 201), "count in");
    game.snow_table.as_mut().unwrap().watch(3200);
    game.tick(&player, 3201).unwrap();
    (game, player, origin)
}

#[test]
fn both_sides_finish_day_two_only_at_eighty_then_exit_at_the_door() {
    for (who, target) in [(1,42),(42,1)] {
        let (mut game, mut player, origin) = enter();
        let balance = game.inventory.state().coins;
        let counts = |g: &Gameplay| g.npc_quests.as_ref().unwrap().progress(QUESTS[1]).unwrap().counts.clone();
        let mut end = 0;
        for hit in 1..=80 {
            let now = 4_000 + hit * 1_000;
            player.position = [100.,22.,395.];
            game.snow_move(&player);
            let table = game.snow_table.as_mut().unwrap();
            table.player_mut(42).unwrap().position = [100.,22.,399.];
            if who == 1 {
                let cast = game.handle_in_world(&action(0, target), &player, now).unwrap();
                assert!(cast.replies.iter().any(|p| p.starts_with(&[36,0,4,0])));
            } else {
                assert!(table.cast(who, 0, target, now));
            }
            let table = game.snow_table.as_mut().unwrap();
            assert!(!table.cast(who, 0, target, now+20));
            table.watch(now+101);
            assert_eq!(table.score.iter().sum::<u32>(), hit as u32);
            let field = game.tick(&player, now+102).unwrap();
            game.snow_landing(1);
            let result = field.replies.iter().find(|p| p.starts_with(&[39,0,18]));
            if hit == 80 {
                assert_eq!(result.unwrap()[15], u8::from(who == 1));
                assert_eq!(counts(&game), [1]);
                assert!(field.replies.iter().any(|p| p.starts_with(&[35,0,2,0]) && p[4..12]==sf::EXIT.to_le_bytes()));
            } else {
                assert!(result.is_none());
                assert_eq!(counts(&game), [0]);
            }
            end = now+200;
        }
        assert!(game.tick(&player, end).unwrap().replies.iter().all(|p| !p.starts_with(&[39,0,18])));
        assert!(snow_click(&mut game, &player, sf::EXIT, end+1).scene_zoning.is_none());
        player.position = field::EXIT;
        game.snow_move(&player);
        let leave = snow_click(&mut game, &player, sf::EXIT, end+2);
        let back = leave.scene_zoning.unwrap();
        assert_eq!(back.id, 0);
        assert_eq!(back.position[..3], origin.position);
        assert!(leave.replies.iter().any(|p| p.starts_with(&[39,0,19])));
        assert!(!game.snow_active());
        assert_eq!(game.inventory.state().coins, balance);
    }
}

#[test]
fn two_charges_replacement_shield_cooldown_freeze_and_abandonment() {
    let (mut game, mut player, origin) = enter();
    assert_eq!(game.snow_return().unwrap().position, origin.position);
    snow_click(&mut game, &player, sf::PILE, 3300);
    assert!(game.snow_table.as_ref().unwrap().player(1).unwrap().ammo.is_none());
    for (i, &(_, at)) in field::PILES[..2].iter().enumerate() {
        player.position = at;
        game.snow_move(&player);
        snow_click(&mut game, &player, sf::PILE+i as u64, 3400+i as u64);
    }
    player.position = [100.,22.,395.];
    game.snow_move(&player);
    let table = game.snow_table.as_mut().unwrap();
    assert_eq!(table.player(1).unwrap().ammo.unwrap().0, sf::Special::Freezing);
    table.player_mut(42).unwrap().position = [100.,22.,399.];
    assert!(!table.cast(1, 0, 1, 3500));
    assert!(!table.cast(1, 2, 999, 3500));
    assert!(table.cast(1, 2, 42, 3500));
    assert!(table.cast(42, 1, 0, 3550));
    table.watch(3600);
    assert_eq!(table.score, [0,0], "shield catches an incoming projectile");
    assert!(!table.cast(42, 0, 1, 3600));
    assert!(!table.cast(1, 2, 42, 12500));
    table.watch(13550);
    assert!(!table.cast(42, 1, 0, 13551));
    assert!(table.cast(1, 2, 42, 13552));
    assert!(table.player(1).unwrap().ammo.is_none());
    table.watch(13653);
    assert_eq!(table.score, [1,0]);
    assert!(!table.cast(42, 0, 1, 18651));
    table.watch(18652);
    assert!(table.cast(42, 0, 1, 18652));
    table.release(42);
    assert_eq!(game.tick(&player,19000).unwrap().scene_zoning.unwrap().id, 0);
    assert_eq!(game.npc_quests.as_ref().unwrap().progress(QUESTS[1]).unwrap().counts, [0]);
}
