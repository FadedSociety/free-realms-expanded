//! Clicking a quest NPC opens its quest window: no wheel, no empty dialogue first
//! (`XzhxhHmpXfs` 0-2 s), and an offer left open never locks a character out.

#[path = "support/npc_quest_chain.rs"]
mod npc_quest_chain;

use npc_quest_chain::{
    ADVENTURER, CHARACTER, Fixture, character_at_for, content_position, interact, talk, zone_player,
};

const DARREL: u64 = 9_500_000_118;

fn offers(replies: &[Vec<u8>]) -> usize {
    let offer = |packet: &&Vec<u8>| packet.starts_with(&[49, 0, 1, 0]);
    replies.iter().filter(offer).count()
}

#[test]
fn a_lone_action_skips_the_wheel_and_a_giver_opens_on_its_quest_window() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    game.open_quests_directly();
    let character = character_at_for(CHARACTER, 0, content_position("briarwood.json", DARREL));

    let menu = interact(&mut game, &character, DARREL, 1_000);
    let list = menu
        .replies
        .iter()
        .find(|packet| packet.starts_with(&[26, 0, 9, 0]))
        .expect("the click answers 26/9");
    assert_eq!(list[12], 1, "the 26/9 auto-select byte (client popup +0x18)");

    let talked = talk(&mut game, &character, DARREL, 1_100);
    assert_eq!(offers(&talked.replies), 1);
    assert!(
        !talked.replies.iter().any(|packet| packet.starts_with(&[26, 0, 3, 0])),
        "no dialogue before the quest window"
    );
}

#[test]
fn a_trainers_talk_selection_is_consumed_but_declining_allows_another_offer() {
    use npc_quest_chain::{TALK_LABEL, accept, menu_option, npc_select, pending_offer, quest_reply, send};
    const FELIPE: u64 = 9_000_000_086;
    const REFERRAL: u32 = 3_130_001;
    let fixture = Fixture::minimal(CHARACTER);
    let mut game = fixture.game(None);
    game.open_quests_directly();
    let here = character_at_for(CHARACTER, 0, content_position("sanctuary.json", FELIPE));
    let menu = interact(&mut game, &here, FELIPE, 1_000);
    let choose = npc_select(FELIPE, menu_option(&menu, TALK_LABEL));
    assert!(menu_option(&menu, 412_445) > 0, "the distinct direct lesson");
    assert_eq!(offers(&send(&mut game, &here, &choose, 1_001).replies), 1);
    assert_eq!(pending_offer(&game), Some(REFERRAL));
    let again = send(&mut game, &here, &choose, 1_002);
    assert!(!again.changed && offers(&again.replies) == 0);
    assert_eq!(pending_offer(&game), Some(REFERRAL));
    send(&mut game, &here, &quest_reply(REFERRAL, false), 1_003);
    assert_eq!(offers(&talk(&mut game, &here, FELIPE, 1_010).replies), 1);
    let accepted = accept(&mut game, &here, REFERRAL, 1_020);
    assert_eq!(offers(&accepted.replies), 0);
    for kind in [3, 8] {
        assert_eq!(accepted.replies.iter().filter(|p| p.starts_with(&[49, 0, kind, 0])).count(), 1);
    }
}

#[test]
fn an_offer_left_open_is_offered_again_in_session_and_after_a_reload() {
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let mut game = zone_player(&fixture, CHARACTER, ADVENTURER);
    game.open_quests_directly();
    let character = character_at_for(CHARACTER, 0, content_position("briarwood.json", DARREL));

    assert_eq!(offers(&talk(&mut game, &character, DARREL, 1_000).replies), 1);
    // Escape closes the client's window with no reply; the next click just offers again.
    assert_eq!(offers(&talk(&mut game, &character, DARREL, 2_000).replies), 1);

    // The game closed with the window open: the next session is not locked out.
    let saved = game.state();
    let mut back = fixture.game_as(CHARACTER, Some(saved));
    back.open_quests_directly();
    assert_eq!(offers(&talk(&mut back, &character, DARREL, 3_000).replies), 1);
}
