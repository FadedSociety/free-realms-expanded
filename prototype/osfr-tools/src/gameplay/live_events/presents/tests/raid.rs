use super::*;
use crate::world_events::snowfall::{Snowfall, BOSS, CHEST, MAX_HP};

const RED: u64 = DEC_13 + 11 * DAY + 156_000;
const TROPHY: &str = "wiki:achievement:311:snowballer";

fn sample(game: &mut Gameplay, field: &Snowfall, date: u64, guid: u64) -> CharacterState {
    game.set_event_clock(Some(date));
    let mut player = at_tree(game);
    player.guid = guid;
    game.sample_invasion(field, 0, 0, player.position);
    let table = game.npc_table().unwrap();
    player.position = table.actor_position(BOSS).or_else(|| table.actor_position(CHEST)).unwrap();
    game.update_npc_visibility(&player).unwrap();
    player
}

fn send(game: &mut Gameplay, field: &mut Snowfall, player: &CharacterState, now: u64, msg: &[u8]) -> Outcome {
    let known = game.npc_table().unwrap().visible();
    game.lend_invasion(field.access(0, player.guid, game.invasion_time(), now, known));
    let out = game.handle_in_world(msg, player, now).unwrap();
    if let Some(action) = game.take_invasion() { field.publish(0, player.guid, now, action); }
    out
}

fn key_three(target: u64) -> Vec<u8> {
    let mut p = vec![36, 0, 10, 0];
    for word in [1_i32, 2, 0] { p.extend(word.to_le_bytes()); }
    p.extend(target.to_le_bytes());
    p
}

#[test]
fn ordinary_piles_share_a_minute_but_cannot_fuel_the_invasion() {
    use crate::abilities::effect_packets::encode_remove_effect_tag;
    let mut game = load(DEC_13 + 300_000, None);
    let mut here = at_tree(&game);
    let profile = game.profiles().unwrap().active();
    let original = game.ability_activation_for(profile).unwrap();
    let tag = crate::abilities::build_effect_tag(SOCIAL_TAG, 60_000, 26946, 422856);
    let remove = encode_remove_effect_tag(SOCIAL_TAG);
    for id in [100_000_033_613, 100_000_033_622, 100_000_033_716] {
        here.position = game.npc_table().unwrap().actor_position(id).unwrap();
        game.update_npc_visibility(&here).unwrap();
        let mut far = here.clone();
        far.position[0] += 20.;
        assert!(!snow_click(&mut game, &far, id, 1_900).replies.contains(&tag));
        let got = snow_click(&mut game, &here, id, 2_000);
        assert!(got.replies.contains(&tag));
        assert!(got.nearby.contains(&crate::encounter::wire::cast(here.guid, here.guid, 4657)));
        let bar = game.ability_activation_for(profile).unwrap();
        let definition = crate::abilities::slot_definition_as(&bar, 2, 4656).unwrap();
        assert_eq!(crate::le::i32(&definition, 10), Some(22959));
        assert_eq!(crate::le::i32(&definition, 18), Some(26947));
    }
    let mut out = Outcome::default();
    game.tick_snowman(61_999, &mut out).unwrap();
    assert!(!out.replies.contains(&remove));
    game.tick_snowman(62_000, &mut out).unwrap();
    assert!(out.replies.contains(&remove) && out.replies.ends_with(&original));
    game.set_event_clock(Some(DEC_13));
    let plain = 100_000_033_716;
    snow_click(&mut game, &here, plain, 63_000);
    let tree = at_tree(&game);
    game.update_npc_visibility(&tree).unwrap();
    snow_click(&mut game, &tree, INVADER, 63_100);
    assert_eq!(count(&game, 70454), 0);
    let swap = snow_click(&mut game, &tree, PILE, 63_200);
    assert!(swap.replies.contains(&remove));
    assert_eq!(game.snowball_tag(), Some(AMMO_TAG));
    let mut stale = vec![35, 0, 33, 0];
    stale.extend(SOCIAL_TAG.to_le_bytes());
    game.handle_in_world(&stale, &tree, 63_201).unwrap();
    assert_eq!(game.snowball_tag(), Some(AMMO_TAG));
    game.update_npc_visibility(&here).unwrap();
    let again = snow_click(&mut game, &here, plain, 64_000);
    assert!(again.replies.contains(&encode_remove_effect_tag(AMMO_TAG)));
    assert_eq!(game.snowball_tag(), Some(SOCIAL_TAG));
    game.handle_in_world(&stale, &here, 64_100).unwrap();
    assert_eq!(game.ability_activation_for(profile).unwrap(), original);
    snow_click(&mut game, &here, plain, 65_000);
    game.set_event_clock(Some(DEC_13 + 90 * DAY));
    game.tick_snowman(65_100, &mut Outcome::default()).unwrap();
    assert!(game.snowball_tag().is_none());
    assert!(!snow_click(&mut game, &here, plain, 65_200).replies.contains(&tag));
}

#[test]
fn key_three_refresh_cancel_and_expiry_restore_the_previous_toolbar() {
    use crate::abilities::effect_packets::{encode_play_composite_effect, encode_remove_effect_tag};
    let mut game = load(DEC_13, None);
    let here = at_tree(&game);
    game.update_npc_visibility(&here).unwrap();
    let profile = game.profiles().unwrap().active();
    let original = game.ability_activation_for(profile).unwrap();
    let charged = snow_click(&mut game, &here, PILE, 2_000);
    let icon = crate::abilities::build_effect_tag(AMMO_TAG, 30_000, 26946, 421164);
    let remove = encode_remove_effect_tag(AMMO_TAG);
    assert!(charged.replies.contains(&icon));
    assert!(charged.nearby.contains(&encode_play_composite_effect(here.guid, 5196, here.position)));
    for job in [1, 43] {
        let active = game.ability_activation_for(job).unwrap();
        let definition = crate::abilities::slot_definition_as(&active, 2, THROW.definition_id).unwrap();
        assert_eq!(crate::le::i32(&definition, 10), Some(421181));
        assert_eq!(crate::le::i32(&definition, 14), Some(424486));
        assert_eq!(crate::le::i32(&definition, 18), Some(26947));
        if job == 1 {
            let bar = active.iter().find(|p| p.starts_with(&[36, 0, 5, 0])).unwrap();
            assert_eq!(bar.len(), 12 + 7 * 4 + 41);
            assert_eq!(crate::le::i32(bar, 24), Some(THROW.definition_id));
        }
    }
    let key = key_three(INVADER);
    let wrong = game.handle_in_world(&key_three(PILE), &here, 2_100).unwrap();
    assert!(wrong.replies.iter().any(|p| p.starts_with(&[36, 0, 1, 0])));
    assert!(game.handle_in_world(&key[..23], &here, 2_110).is_err());
    let mut away = here.clone();
    away.position[0] -= 40.;
    game.handle_in_world(&key, &away, 2_200).unwrap();
    assert_eq!(count(&game, 70454), 0);
    let hit = game.handle_in_world(&key, &here, 2_300).unwrap();
    assert!(hit.replies.contains(&crate::encounter::animation(INVADER, 1151, false)));
    let coal = count(&game, 70454);
    assert!((1..=2).contains(&coal));
    snow_click(&mut game, &here, INVADER, 2_301);
    assert_eq!(count(&game, 70454), coal);
    let refreshed = snow_click(&mut game, &here, PILE, 10_000);
    assert!(refreshed.replies.contains(&remove) && refreshed.replies.contains(&icon));
    let before = game.tick(&here, 39_999).unwrap();
    assert!(!before.replies.contains(&remove));
    let restored = |out: &Outcome| {
        assert!(out.replies.contains(&remove));
        assert!(original.iter().all(|p| out.replies.contains(p)));
    };
    let mut cancel = vec![35, 0, 33, 0];
    cancel.extend(AMMO_TAG.to_le_bytes());
    let mut stripped = game.clone();
    restored(&stripped.handle_in_world(&cancel, &here, 39_999).unwrap());
    assert_eq!(stripped.ability_activation_for(profile).unwrap(), original);
    assert!(!stripped.handle_in_world(&cancel, &here, 40_000).unwrap().replies.contains(&remove));
    let mut ended = game.clone();
    ended.set_event_clock(Some(DEC_13 + 300_000));
    restored(&ended.tick(&here, 39_999).unwrap());
    let mut zoned = game.clone();
    zoned.initialize_world(&here, 39_999).unwrap();
    assert_eq!(zoned.ability_activation_for(profile).unwrap(), original);
    let mut between = game.clone();
    restored(&between.handle_in_world(&key, &here, 40_000).unwrap());
    assert_eq!(count(&between, 70454), coal);
    restored(&game.tick(&here, 40_000).unwrap());
    assert!(!game.tick(&here, 40_100).unwrap().replies.contains(&remove));
}

fn click(target: u64) -> Vec<u8> {
    npc_interaction::NpcInteractRequest { target, trailing_flag: false }.encode()
}

pub(super) fn ten_hits(game: &mut Gameplay) {
    let mut field = Snowfall::default();
    let date = game.invasion_time();
    let red = date - date % 900_000 + 156_000;
    let at = sample(game, &field, red, 1);
    let packet = click(BOSS);
    let hits = |g: &Gameplay| g.npc_quests.as_ref().unwrap().progress(QUESTS[11]).unwrap().counts[0];
    // Day six's last throw was at 434_100. Let that pile charge expire.
    let start = 500_000;
    send(game, &mut field, &at, start, &packet);
    assert_eq!(hits(game), 0, "bare hands");
    let pile = at_tree(game);
    snow_click(game, &pile, PILE, start + 100);
    send(game, &mut field, &pile, start + 200, &packet);
    assert_eq!(hits(game), 0, "out of range");
    for i in 0..10 {
        let now = start + 1_000 + i * 500;
        send(game, &mut field, &at, now, &key_three(BOSS));
        send(game, &mut field, &at, now + 499, &packet);
        assert_eq!(u64::from(hits(game)), i + 1, "one hit, including at nine and ten");
    }
    let boss = field.scene(0, red + 6_000).boss.unwrap();
    assert_eq!(boss.hp, MAX_HP - 10, "no kill needed");
    assert!(!game.progression_extras.achievement_state_ref().completed.contains(TROPHY));
    game.set_event_clock(Some(date));
    game.sample_invasion(&field, 0, 0, at.position);
}

fn prompt(game: &mut Gameplay, field: &mut Snowfall, at: &CharacterState, now: u64, eligible: bool) -> Vec<u8> {
    let out = send(game, field, at, now, &click(CHEST));
    let text = if eligible { 421217u32 } else { 421219 };
    let packet = out.replies.iter().find(|p| p.starts_with(&[26, 0, 3, 0])).unwrap();
    assert!(packet.windows(4).any(|part| part == text.to_le_bytes()));
    let dialog = npc_interaction::decode_dialogue_26_3(packet).unwrap();
    let [choice] = dialog.choices.as_slice() else { panic!("expected a single choice") };
    assert!(choice.contains(&(text + 1)));
    let mut request = vec![26, 0, 6, 0];
    request.extend(choice[0].to_le_bytes());
    request
}

#[test]
fn public_defense_requires_a_real_hit_and_a_separate_claim_per_character() {
    let mut field = Snowfall::default();
    let mut game = load(RED, None);
    let at = sample(&mut game, &field, RED, 1);
    let pile = at_tree(&game);
    snow_click(&mut game, &pile, PILE, 2_000);
    let mut busy = game.clone();
    let spots = crate::fishing_service::FishingSpots::load(&crate::content::bundled_content()).unwrap().unwrap();
    let rewards = busy.reward_snapshot();
    busy.fishing.enter(&spots, 9_000_000_181, 1, 0, at.position, false, 1, rewards).unwrap();
    send(&mut busy, &mut field, &at, 2_100, &click(BOSS));
    assert_eq!(field.scene(0, RED).boss.unwrap().hp, MAX_HP);
    let mut partner = game.clone();
    let ball = click(BOSS);
    for n in 0..MAX_HP {
        let (g, id) = if n % 2 == 0 { (&mut game, 1) } else { (&mut partner, 2) };
        let ms = u64::from(n) * 250;
        let player = sample(g, &field, RED + ms, id);
        send(g, &mut field, &player, 3_000 + ms, &ball);
    }
    let end = RED + u64::from(MAX_HP - 1) * 250;
    assert_eq!(field.scene(0, end).boss.unwrap().hp, 0);
    assert_eq!(field.scene(1, end).boss.unwrap().hp, MAX_HP);
    assert!(!game.progression_extras.achievement_state_ref().completed.contains(TROPHY));
    assert!(field.scene(0, end + 3_999).chest.is_none());
    let death = game.npc_table().unwrap().actor_position(BOSS).unwrap();
    let mut again = load(end + 4_000, Some(game.state()));
    let chest = sample(&mut again, &field, end + 4_000, 1);
    assert!((death[0] - chest.position[0]).abs() < 1.0);
    let (_, packets) = again.npc_table().unwrap().shared_view(0, chest.position, &[], &BTreeSet::new()).unwrap();
    let body = packets.iter().filter_map(|p| crate::startup_world::parse_add_npc(p).ok())
        .find(|s| s.actor_id == CHEST).unwrap();
    assert_eq!((body.model_id, body.texture_alias.as_str(), body.animation_id), (151, "Default3", 1301));
    assert!(packets.contains(&crate::abilities::effect_packets::encode_play_composite_effect(
        CHEST, 5597, chest.position,
    )));
    let mut stranger = load(end + 4_000, None);
    let other = sample(&mut stranger, &field, end + 4_000, 3);
    let dismiss = prompt(&mut stranger, &mut field, &other, 32_000, false);
    let claim = prompt(&mut again, &mut field, &chest, 32_000, true);
    send(&mut stranger, &mut field, &other, 32_010, &claim);
    send(&mut stranger, &mut field, &other, 32_020, &dismiss);
    let prizes = |game: &Gameplay| count(game, 76621) + count(game, 76624) + count(game, 76625);
    assert_eq!(prizes(&stranger), 0);
    again.on_location(&pile, 32_050).unwrap();
    send(&mut again, &mut field, &chest, 32_200, &claim);
    assert_eq!(prizes(&again), 0, "abandoned prompt");
    for tint in 1..=crate::inventory::BAG_STACKS as i32 {
        if again.inventory.state().bag_stacks() == crate::inventory::BAG_STACKS { break; }
        again.inventory.grant_with_tint(0, 76_622, 1, tint).unwrap();
    }
    let claim = prompt(&mut again, &mut field, &chest, 33_000, true);
    send(&mut again, &mut field, &chest, 33_010, &claim);
    assert_eq!(prizes(&again), 0);
    assert!(!again.progression_extras.achievement_state_ref().completed.contains(TROPHY));
    again.inventory.consume_definition(76_622, 1).unwrap();
    let claim = prompt(&mut again, &mut field, &chest, 34_000, true);
    let loot = send(&mut again, &mut field, &chest, 34_010, &claim);
    let toast = loot.replies.iter().find(|p| p.starts_with(&[50, 0, 1, 1]) && crate::le::i32(p, 16) == Some(3)).unwrap();
    let item = crate::le::i32(toast, 89).unwrap();
    let qty = match item { 76621 | 76625 => 2, 76624 => 1, _ => panic!("unexpected chest item {item}") };
    assert_eq!(crate::le::i32(toast, 85), Some(qty));
    assert!(again.inventory.state().items.iter().any(|i| i.definition_id == item
        && Some(i.id) == crate::le::i32(toast, 106) && i.count == qty as u32));
    assert!(again.progression_extras.achievement_state_ref().completed.contains(TROPHY));
    send(&mut again, &mut field, &chest, 34_100, &claim);
    let mut returned = load(end + 7_000, Some(again.state()));
    let at = sample(&mut returned, &field, end + 7_000, 1);
    prompt(&mut returned, &mut field, &at, 35_000, false);
    assert_eq!(prizes(&returned), qty as u32);
    let at = sample(&mut partner, &field, end + 7_000, 2);
    let claim = prompt(&mut partner, &mut field, &at, 35_000, true);
    send(&mut partner, &mut field, &at, 35_010, &claim);
    assert!((1..=2).contains(&prizes(&partner)));
    assert!(field.scene(0, end + 64_000).chest.is_none());
    assert_eq!(field.scene(0, RED + 900_000).boss.unwrap().hp, MAX_HP);
}
