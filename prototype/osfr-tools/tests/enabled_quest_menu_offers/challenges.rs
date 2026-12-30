//! Quest-linked timed courses. Use the actors the server actually sends on Go
//! and at each stage change. Position reports test contacts, not walkability.
use super::*;
use npc_quest_chain::{
    coins, counts, dialogue_line, find_menu_option, gateway_send, menu_option_bytes, menu_option_opt,
};
use osfr_tools::{
    gateway::Gateway,
    item_bar::use_wire::{Target, encode_client_request_start_ability},
    mail::{LIMITS, chat as mail},
    mail_sorting,
    startup_world::parse_add_npc,
    world_challenge::{Challenge, Challenges, Kind},
};
use serde_json::Value;
use std::sync::LazyLock;

const GUEST_QUEST: u32 = 3_080_013;
const SQUEE: u64 = 9_500_000_949;

pub(super) fn course(step: &Value) -> Option<&'static Challenge> {
    static COURSES: LazyLock<Challenges> =
        LazyLock::new(|| Challenges::load(&content_dir()).unwrap().unwrap());
    let id = step.get("minigame_id")?.as_u64()? as u32;
    COURSES.get(id).map(AsRef::as_ref)
}

#[test]
fn timed_courses_reach_their_own_end_screen_and_pay_once() {
    // Karl's course starts with a visit to Darklit Lagoon. Its exit needs the world.
    let fixture = Fixture::new();
    fixture.copy_content("quest_nodes.json");
    fixture.copy_content("world_challenges.json");
    check_routes(fixture, "timed challenge", |steps| {
        steps.iter().any(|o| o["kind"] == "finish_minigame")
            && steps.iter().all(|o| match o["kind"].as_str() {
                Some("finish_minigame") => course(o).is_some(),
                Some("talk_to_npc" | "collect_node" | "visit_position" | "interact_actor") => true,
                _ => false,
            })
    });
}

#[path = "../common/gateway_packets.rs"]
mod gateway_packets;

fn postbox_fixture() -> Fixture {
    let fixture = gathering::fixture().with_bulk_quests();
    fixture.copy_content(mail_sorting::CONTENT_FILE);
    std::fs::copy(
        content_dir().with_file_name("release").join("profiles.json"),
        fixture.path().join("profiles.json"),
    ).unwrap();
    fixture
}

// The session gateway intercepts 26/8 on a mail actor before Gameplay sees it.
// Follow the rows the player was sent, including the mailbox-to-menu camera close.
fn rows(g: &mut Gateway, guid: u64, now: u64) -> Vec<[u32; 5]> {
    let replies = gateway_send(g, &npc_interact(guid), now);
    no_course(&replies);
    let (body, rows) = dialogue_line(&replies);
    assert_eq!(body, mail::MAILBOX_TEXT_ID);
    assert!(rows.contains(&goodbye_dialogue_choice()));
    rows
}

fn answer(rows: &[[u32; 5]], label: u32) -> Vec<u8> {
    let row = rows.iter().find(|row| row[2] == label).expect("missing mailbox choice");
    dialogue_choice(row[0] as i32)
}

fn no_course(replies: &[Vec<u8>]) {
    assert!(!replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0]) || p.starts_with(&[39, 0, 16])));
}

fn delivery(g: &mut Gateway, choice: &[u8], guid: u64, now: u64) -> Vec<u8> {
    let replies = gateway_send(g, choice, now);
    assert!(!replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    let close = replies.iter().position(|p| p == &[26, 0, 4, 0]).unwrap();
    let menu = replies.into_iter().skip(close + 1).find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
    assert_eq!(&menu[4..12], &guid.to_le_bytes());
    assert_eq!(menu_option_opt(&menu, TALK_LABEL), None);
    gateway_send(g, &[26, 0, 4, 0], now + 1);
    menu
}

#[test]
fn postbox_courses_through_gateway() {
    use osfr_tools::chat;
    fn play(g: &mut Gateway, guid: u64, row: &Challenge, menu: &[u8]) {
        let option = menu_option_bytes(menu, row.name_id);
        let select = npc_select(guid, option);
        let offer = gateway_send(g, &select, 2_000);
        let card = offer.iter().find(|p| p.starts_with(&[39, 0, 16])).expect("missing game card");
        assert_eq!(&card[11..15], &row.id.to_le_bytes());
        no_course(&gateway_send(g, &select, 2_001));
        let go = gateway_send(g, &lifecycle(5, &card[3..7]), 2_100);
        assert!(go.iter().any(|p| p.starts_with(&[39, 0, 17]) && p[11..15] == row.id.to_le_bytes()));
        assert!(go.iter().any(|p| p.starts_with(&[47, 0, 10]) && p[3..] == row.time_limit_seconds.to_le_bytes()));
    }

    let fixture = postbox_fixture();
    let games = Challenges::load(&content_dir()).unwrap().unwrap();
    let mut trained = fixture.game(None).state();
    seed_active_profile(&mut trained, 4, &[]);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    trained.profiles.as_mut().unwrap().experience.insert(4, curves[&4].xp_for(mail_sorting::rank_floor(379)));
    let mut seen = BTreeSet::new();
    for postbox in &LIMITS.mailboxes {
        let guid = postbox.guid;
        let mut g = fixture.session(CHARACTER, postbox.position, Some(trained.clone()));
        if postbox.game == 378 {
            // Wugachug's terrain group offers sorting but has no delivery course.
            let choices = rows(&mut g, guid, 1_000);
            assert!(!choices.iter().any(|row| row[2] == 429_950));
            let sort = answer(&choices, mail::MAIL_SORTING_TEXT_ID);
            let sorting = gateway_send(&mut g, &sort, 1_010);
            assert!(sorting.iter().any(|p| p.starts_with(&[39, 0, 16]) && p[11..15] == postbox.game.to_le_bytes()));
            continue;
        }
        let key = g.gameplay().unwrap().npc_table().unwrap().content_key(guid).unwrap();
        let alias = gateway_send(&mut g, &npc_interact(key), 950);
        no_course(&alias);
        assert!(!alias.iter().any(|p| p.starts_with(&[26, 0, 3, 0])), "content key is not a second mailbox");
        let choices = rows(&mut g, guid, 1_000);
        let read = answer(&choices, mail::READ_MAIL_TEXT_ID);
        let sort = answer(&choices, mail::MAIL_SORTING_TEXT_ID);
        let route = answer(&choices, 429_950);
        // Fixture::session has no realm store: the reader, not a course, must answer.
        let reader = gateway_send(&mut g.clone(), &read, 1_010);
        assert!(reader.contains(&chat::system("Mail is not available on this realm (it needs the account store).")));
        let sorting = gateway_send(&mut g.clone(), &sort, 1_010);
        assert!(sorting.iter().any(|p| p.starts_with(&[39, 0, 16]) && p[11..15] == postbox.game.to_le_bytes()));
        let menu = delivery(&mut g, &route, guid, 1_020);
        no_course(&gateway_send(&mut g, &route, 1_030)); // spent dialog row
        no_course(&gateway_send(&mut g, &npc_select(guid, 1), 1_040)); // stale Talk
        for row in games.rows().filter(|row| row.giver == key) {
            assert!(seen.insert(row.id));
            let select = npc_select(guid, menu_option_bytes(&menu, row.name_id));
            let mut replaced = g.clone();
            rows(&mut replaced, guid, 1_050);
            no_course(&gateway_send(&mut replaced, &select, 1_060));
            let mut run = g.clone();
            no_course(&gateway_send(&mut run, &npc_select(key, menu_option_bytes(&menu, row.name_id)), 1_070));
            play(&mut run, guid, row, &menu);
            let busy = gateway_send(&mut run, &npc_interact(guid), 2_200);
            assert!(busy.contains(&chat::system("Finish what you are doing first.")));
            no_course(&gateway_send(&mut run, &route, 2_210));
        }
    }
    assert_eq!(seen, BTreeSet::from([241, 246, 248, 262, 263, 265, 301]));

    let snow = LIMITS.mailboxes.iter().find(|p| p.game == 379).unwrap();
    let mut guest = fixture.session(CHARACTER, snow.position, None);
    let choices = rows(&mut guest, snow.guid, 1_000);
    let route = answer(&choices, 429_950);
    let mut referred = guest.clone();
    let referral = gateway_send(&mut referred, &answer(&choices, 412_445), 1_010);
    assert_eq!(pending_offer(referred.gameplay().unwrap()), Some(3_130_001));
    assert_eq!(referral.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap().quest_id, 3_130_001);
    no_course(&gateway_send(&mut referred, &route, 1_011));
    let wrong = dialogue_choice(mail::response(mail::Action::Challenges, 376));
    no_course(&gateway_send(&mut guest.clone(), &wrong, 1_010));
    let mut closed = guest.clone();
    gateway_send(&mut closed, &[26, 0, 4, 0], 1_010);
    no_course(&gateway_send(&mut closed, &route, 1_020));
    let menu = delivery(&mut guest, &route, snow.guid, 1_030);
    let biting = games.get(301).unwrap();
    let select = npc_select(snow.guid, menu_option_bytes(&menu, biting.name_id));
    let locked = gateway_send(&mut guest, &select, 1_040);
    no_course(&locked);
    assert!(locked.contains(&chat::system("You can't play this minigame because you don't have the required job.")));

    // A different Sanctuary body, not the town mailbox: keep the direct Marksman menu.
    let marksman = games.get(239).unwrap();
    let (at, actor) = shipped().giver(CHARACTER, marksman.giver).unwrap();
    let mut direct = fixture.session(CHARACTER, at.position, Some(trained));
    let far = gateway_send(&mut direct, &npc_interact(snow.guid), 1_000);
    no_course(&far);
    assert!(!far.iter().any(|p| p.starts_with(&[26, 0, 3, 0])));
    no_course(&gateway_send(&mut direct, &route, 1_010));
    let replies = gateway_send(&mut direct, &npc_interact(actor), 1_020);
    let menu = replies.iter().find(|p| p.starts_with(&[26, 0, 9, 0])).unwrap();
    play(&mut direct, actor, marksman, menu);

    // A private NPC set without world_challenges.json still offers ordinary mail.
    let bare = Fixture::minimal(CHARACTER).with_field_enemies(&[]);
    let mut g = bare.session(CHARACTER, snow.position, None);
    let choices = rows(&mut g, snow.guid, 1_000);
    assert!(choices.iter().any(|r| r[2] == mail::READ_MAIL_TEXT_ID));
    assert!(choices.iter().any(|r| r[2] == mail::MAIL_SORTING_TEXT_ID));
    assert!(!choices.iter().any(|r| r[2] == 429_950));
    no_course(&gateway_send(&mut g, &route, 1_010));
}

#[test]
fn snowhill_sorting_to_biting_back_pays_each_report_once() {
    use npc_quest_chain::{end_screen_reward, gateway_talk, has_family, pending_turnin, profile_xp};
    const PLEA: u32 = 3_130_025;
    const BITING: u32 = 3_130_026;
    const SUMMIT: u32 = 3_130_027;

    fn travel(g: &mut Gateway, to: [f32; 3], now: &mut u64) {
        let from = g.state().position;
        let steps = ((to[0] - from[0]).hypot(to[2] - from[2]) / 8.0).ceil().max(1.0) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let pos = [0, 1, 2].map(|i| from[i] + (to[i] - from[i]) * t);
            *now += 500;
            gateway_send(g, &gateway_packets::move_to(CHARACTER, pos), *now);
        }
        assert!((g.state().position[0] - to[0]).hypot(g.state().position[2] - to[2]) < 0.01);
    }

    fn accept_card(g: &mut Gateway, replies: &[Vec<u8>], id: u32, now: u64) {
        let card = replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap();
        assert_eq!(card.quest_id, id);
        let accepted = gateway_send(g, &quest_reply(id, true), now);
        assert!(accepted.iter().any(|p| has_family(p, 49, 3, Some(id))));
        assert_eq!(counts(g.gameplay().unwrap(), id), [0, 0]);
    }

    fn refuse_claim(g: &mut Gateway, id: u32, now: u64) {
        let before = saved(g.gameplay().unwrap());
        let denied = gateway_send(g, &quest_end_reply(id), now);
        assert!(!denied.iter().any(|p| has_family(p, 49, 4, None)));
        assert_eq!(saved(g.gameplay().unwrap()), before);
    }

    // The first Snowhill sorting wheel lands on 76514 for either wearer.
    fn wallet(g: &Gateway, fits: i32, other: i32) -> [u32; 6] {
        let game = g.gameplay().unwrap();
        let qty = |id| gateway_vendor::count_definition(game.inventory_state(), id);
        [coins(game), profile_xp(game, 4), qty(76514), qty(13019), qty(fits), qty(other)]
    }

    let fixture = postbox_fixture();
    fixture.copy_content("minigame_rewards.json");
    let book = shipped();
    let (home, loryn) = book.giver(CHARACTER, 9_000_000_132).unwrap();
    let snow = LIMITS.mailboxes.iter().find(|p| p.game == 379).unwrap();
    let (mut state, _) = book.eligible(&fixture.game(None).state(), &[PLEA]);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(4, curves[&4].xp_for(15));
    let quests = &state.npc_quests.as_ref().unwrap().quests;
    assert!([PLEA, BITING, SUMMIT].iter().all(|q| !quests.contains_key(q)));

    for (mut identity, fits, other) in [(style_card_fixture::boy(), 12889, 13294), (style_card_fixture::girl(), 13294, 12889)] {
        identity.guid = CHARACTER;
        let login = |pos, state| {
            let mut g = fixture.session(CHARACTER, pos, Some(state));
            g.set_identity(identity.clone()).unwrap();
            g
        };
        let reconnect = |g: &Gateway| {
            let loaded = fixture.save_and_reload(g.gameplay().unwrap(), g.state());
            login(g.state().position, loaded.state())
        };
        let balance = |g: &Gateway| wallet(g, fits, other);
        let mut g = login(home.position, state.clone());
        let mut now = 1_000;
        let report = |g: &mut Gateway, id, text: u32, fee, now: &mut u64| {
            travel(g, home.position, now);
            let before = balance(g);
            let screen = gateway_talk(g, loryn, *now + 10);
            let end = screen.iter().find(|p| has_family(p, 49, 13, Some(id))).unwrap();
            assert_eq!(end[6..14], loryn.to_le_bytes());
            assert_eq!(end[18..22], text.to_le_bytes());
            assert_eq!(end_screen_reward(end), (fee, 950));
            assert_eq!(pending_turnin(g.gameplay().unwrap()), Some(id));
            assert_eq!(balance(g), before, "the card is not the receipt");
            *now += 100;
            let paid = gateway_send(g, &quest_end_reply(id), *now);
            assert!(paid.iter().any(|p| has_family(p, 49, 4, Some(id))));
            assert_eq!(quest_status(g.gameplay().unwrap(), id), QuestStatus::Completed);
            assert_eq!(pending_turnin(g.gameplay().unwrap()), None);
            paid
        };

        let [cash, xp, wheel, gloves, shoes, wrong] = balance(&g);
        let plea = gateway_talk(&mut g, loryn, now);
        accept_card(&mut g, &plea, PLEA, now + 20);
        travel(&mut g, snow.position, &mut now);
        let sort = answer(&rows(&mut g, snow.guid, now + 10), mail::MAIL_SORTING_TEXT_ID);
        let opened = gateway_send(&mut g, &sort, now + 20);
        let card = opened.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(card[11..15], 379_i32.to_le_bytes());
        assert_eq!(card[3..7], mail_sorting::FIRST_INSTANCE_ID.to_le_bytes());
        // Continue the open instance through the shared Type8 move driver, not a Games-window restart.
        let mut board = Client::new(g.gameplay().unwrap().clone(), g.state().clone());
        board.now = now + 20;
        board.finish_open_board(379, 0, None, gathering::Play::Normal);
        now = board.now;
        *g.gameplay_mut().unwrap() = board.game;
        assert_eq!(counts(g.gameplay().unwrap(), PLEA), [1, 0]);
        assert_eq!(balance(&g), [cash + 2, xp + 303, wheel + 1, gloves, shoes, wrong]);
        assert!(!g.gameplay().unwrap().state().npc_quests.unwrap().quests.contains_key(&BITING));
        refuse_claim(&mut g, PLEA, now + 10);
        let biting = report(&mut g, PLEA, 130284, 9, &mut now);
        let mut expected = [cash + 11, xp + 1253, wheel + 1, gloves + 1, shoes, wrong];
        assert_eq!(balance(&g), expected);
        accept_card(&mut g, &biting, BITING, now + 10);
        refuse_claim(&mut g, PLEA, now + 20);
        let early = gateway_talk(&mut g, loryn, now + 30);
        assert!(!early.iter().any(|p| has_family(p, 49, 13, None)));
        assert_eq!(pending_turnin(g.gameplay().unwrap()), None);
        refuse_claim(&mut g, BITING, now + 40);
        gateway_send(&mut g, &[26, 0, 4, 0], now + 50);

        // Quit at four, win from zero, then earn a fresh game win after the report.
        for attempt in 0..3 {
            travel(&mut g, snow.position, &mut now);
            let route = answer(&rows(&mut g, snow.guid, now + 10), 429_950);
            let menu = delivery(&mut g, &route, snow.guid, now + 20);
            let select = npc_select(snow.guid, menu_option_bytes(&menu, 130298));
            let opened = gateway_send(&mut g, &select, now + 30);
            let card = opened.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
            assert_eq!(card[11..15], 301_i32.to_le_bytes());
            let instance = &card[3..7];
            now += 100;
            let go = gateway_send(&mut g, &lifecycle(5, instance), now);
            let dogs: Vec<_> = go.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
                .map(|p| parse_add_npc(p).unwrap()).filter(|a| a.model_id == 489).collect();
            assert_eq!(dogs.len(), 8);
            assert_eq!(dogs.iter().map(|a| a.actor_id).collect::<BTreeSet<_>>().len(), 8);
            let mut result = Vec::new();
            for (i, index) in [7, 0, 4, 1, 6].into_iter().enumerate() {
                let dog = &dogs[index];
                travel(&mut g, dog.position[..3].try_into().unwrap(), &mut now);
                let send = npc_interact(dog.actor_id);
                result = gateway_send(&mut g, &send, now + 10);
                let progress = result.iter().find(|p| p.starts_with(&[47, 0, 2])).unwrap();
                assert_eq!(progress[7..11], ((i + 1) as u32).to_le_bytes());
                if i == 4 {
                    break;
                }
                assert!(!result.iter().any(|p| p.starts_with(&[39, 0, 18])));
                assert_eq!(balance(&g), expected);
                if i == 3 {
                    let again = gateway_send(&mut g, &send, now + 20);
                    assert!(!again.iter().any(|p| p.starts_with(&[47, 0, 2]) || p.starts_with(&[39, 0, 18])));
                    if attempt == 0 {
                        result = gateway_send(&mut g, &lifecycle(6, instance), now + 30);
                        break;
                    }
                }
            }
            let over = result.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
            assert_eq!(over[15], u8::from(attempt != 0));
            let bundle = result.iter().find(|p| p.starts_with(&[39, 0, 68]));
            if attempt == 0 {
                assert!(bundle.is_none());
            } else {
                assert_eq!(over[24..28], 5_u32.to_le_bytes());
                assert_eq!(over[16..20], 93_u32.to_le_bytes());
                let paid = bundle.unwrap();
                assert_eq!(paid[41..45], 50_u32.to_le_bytes());
                assert_eq!(paid[45..49], 93_u32.to_le_bytes());
                expected[0] += 50;
                expected[1] += 93;
            }
            assert_eq!(balance(&g), expected);
            let late = gateway_send(&mut g, &npc_interact(dogs[6].actor_id), now + 40);
            assert!(!late.iter().any(|p| p.starts_with(&[39, 0, 18]) || p.starts_with(&[47, 0, 2])));
            gateway_send(&mut g, &lifecycle(7, instance), now + 50);
            gateway_send(&mut g, &[26, 0, 42, 0], now + 60);
            gateway_send(&mut g, &lifecycle(7, instance), now + 70);
            assert_eq!(balance(&g), expected);
            g = reconnect(&g);
            let game = g.gameplay().unwrap();
            assert_eq!(counts(game, BITING), [[0, 0], [1, 0], [1, 1]][attempt]);
            assert_eq!(quest_status(game, PLEA), QuestStatus::Completed);
            assert_eq!(pending_turnin(game), None);
            refuse_claim(&mut g, BITING, now + 80);
            assert_eq!(balance(&g), expected);
            if attempt == 1 {
                let next = report(&mut g, BITING, 130297, 0, &mut now);
                expected[1] += 950;
                expected[4] += 1;
                assert_eq!(balance(&g), expected);
                assert!(next.iter().any(|p| decode_quest_offer_49_1(p).is_ok_and(|q| q.quest_id == SUMMIT)));
                gateway_send(&mut g, &quest_reply(SUMMIT, false), now + 10);
                refuse_claim(&mut g, BITING, now + 20);
                g = reconnect(&g);
                refuse_claim(&mut g, BITING, now + 30);
                assert_eq!(balance(&g), expected);
            }
        }
        assert_eq!(quest_status(g.gameplay().unwrap(), BITING), QuestStatus::Completed);
        println!("379 -> 301: wearer {fits}, quit 4/5, win and replay 5/8, two Loryn receipts; {expected:?}");
    }
}

#[test]
fn shooshbooming_gates_and_tads_shortcut_require_the_earned_state() {
    use npc_quest_chain::{dialogue_body, pending_turnin, quest_abandon, talk};
    use osfr_tools::game_rules::{GameRuleSet, MembershipState, RulePolicy};
    const QUEST: u32 = 3_958_677;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    fixture.copy_content("world_challenges.json");
    let book = shipped();
    let (village, tad) = book.giver(CHARACTER, 9_500_000_773).unwrap();
    let (summit, barrel) = book.giver(CHARACTER, 9_600_000_127).unwrap();
    let mut c = Client::new(fixture.game(None), village.clone());
    c.game.open_quests_directly();
    let free = GameRuleSet::new(MembershipState::new(false, None), RulePolicy::default());
    let mut guest = c.game.clone();
    guest.set_game_rules(free.clone());
    talk(&mut guest, &village, tad, 100);
    assert_eq!(pending_offer(&guest), None);
    let locked = |c: &mut Client| {
        c.at = summit.clone();
        let out = c.send(npc_interact(barrel)).unwrap();
        assert!(!out.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
        assert!(!out.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
    };
    locked(&mut c);
    let card = talk(&mut c.game, &village, tad, c.now);
    assert!(card.replies.iter().find_map(|p| decode_quest_offer_49_1(p).ok()).unwrap().members_only);
    c.at = village.clone();
    c.send(quest_reply(QUEST, true)).unwrap();
    let reminder = talk(&mut c.game, &village, tad, c.now);
    assert_eq!(dialogue_body(&reminder), 117264);
    assert!(reminder.relocation.is_none());
    let start = |c: &mut Client| {
        c.at = summit.clone();
        let menu = c.send(npc_interact(barrel)).unwrap();
        let offer = c.send(npc_select(barrel, menu_option(&menu, 36770))).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        assert_eq!(&card[35..40], &[1, 0, 0, 0, 1], "timed game board, members only");
        assert!(!offer.replies.iter().any(|p| p.starts_with(&[47, 0, 10])));
        <[u8; 4]>::try_from(&card[3..7]).unwrap()
    };
    let instance = start(&mut c);
    let mut far = Client::new(c.game.clone(), village.clone());
    let refused = far.send(lifecycle(5, &instance)).unwrap();
    assert!(!refused.replies.iter().any(|p| p.starts_with(&[47, 0, 10])), "no course timer");
    assert!(refused.replies.iter().any(|p| p.starts_with(&[39, 0, 19])), "close the launch");
    let before = coins(&c.game);
    let go = c.send(lifecycle(5, &instance)).unwrap();
    assert!(go.replies.contains(&vec![47, 0, 10, 90, 0, 0, 0]));
    let flags: Vec<_> = go.replies.iter().filter_map(|p| parse_add_npc(p).ok())
        .filter(|p| matches!(p.model_id, 371 | 374)).collect();
    assert_eq!(flags.len(), 12);
    let mut centers = Vec::new();
    for (i, pair) in flags.chunks_exact(2).enumerate() {
        let [a, b] = pair else { unreachable!() };
        assert_eq!((a.model_id, b.model_id), if i == 0 { (371, 371) } else { (374, 374) });
        assert_ne!(a.actor_id, b.actor_id);
        assert_eq!((a.is_interactable, b.is_interactable), (0, 0));
        assert!(a.rotation[0] * b.rotation[0] + a.rotation[2] * b.rotation[2] < -0.99);
        centers.push(std::array::from_fn(|i| (a.position[i] + b.position[i]) * 0.5));
    }
    let mut high = centers[0];
    high[1] += 30.;
    let mut wide = centers[0];
    wide[2] += 6.;
    for miss in [centers[5], high, wide] {
        assert!(!c.contact(miss).replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    }
    c.at.position = centers[0];
    let clicked = c.send(npc_interact(flags[0].actor_id)).unwrap();
    assert!(!clicked.replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    let green = c.contact(centers[0]);
    assert!(green.replies.iter().any(|p| p.starts_with(&[35, 0, 41, 0])));
    assert!(!c.contact(centers[0]).replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
    for mode in ["quit", "timeout", "abandon", "expire"] {
        let mut trial = Client::new(c.game.clone(), c.at.clone());
        trial.now = c.now;
        let loss = if mode == "quit" {
            trial.send(lifecycle(6, &instance)).unwrap()
        } else {
            match mode {
                "timeout" => trial.now += 90_000,
                "expire" => trial.game.set_game_rules(free.clone()),
                _ => assert!(trial.send(quest_abandon(QUEST)).unwrap().changed),
            }
            trial.contact(centers[1])
        };
        assert!(loss.replies.iter().any(|p| p.starts_with(&[39, 0, 18]) && p[15] == 0), "{mode}");
        assert!(loss.replies.iter().any(|p| p.starts_with(&[35, 0, 42, 0])), "{mode}");
        assert_eq!(coins(&trial.game), before);
        trial.send(lifecycle(7, &instance)).unwrap();
        if matches!(mode, "quit" | "timeout") {
            assert_ne!(start(&mut trial), instance, "a fresh run after {mode}");
        } else {
            locked(&mut trial);
        }
    }
    for i in 1..5 {
        let mut through = centers[i];
        if i == 2 { through[1] += 5.; }
        let step = c.contact(through);
        assert!(step.replies.iter().any(|p| p.starts_with(&[47, 0, 3])));
        assert_eq!(counts(&c.game, QUEST), [0, 0]);
    }
    let finish = c.contact(centers[5]);
    assert!(finish.replies.iter().any(|p| p.starts_with(&[45, 0, 3, 8, 0, 0, 0])), "fast bonus");
    assert!(finish.replies.iter().any(|p| p.starts_with(&[35, 0, 42, 0])));
    c.contact(centers[5]);
    c.send(lifecycle(7, &instance)).unwrap();
    assert_eq!(coins(&c.game), before + 5);
    assert_eq!(counts(&c.game, QUEST), [1, 0]);
    locked(&mut c);
    c.at = village.clone();
    talk(&mut c.game, &village, tad, c.now);
    assert_eq!(pending_turnin(&c.game), Some(QUEST));
    c.send(quest_end_reply(QUEST)).unwrap();
    c.send(quest_end_reply(QUEST)).unwrap();
    assert_eq!(coins(&c.game), before + 14);
    c.game = fixture.reload_serialized(&c.game);
    let ask = |c: &mut Client| {
        c.at = village.clone();
        let prompt = talk(&mut c.game, &village, tad, c.now);
        assert_eq!(dialogue_body(&prompt), 140801);
        let rows = prompt.replies.iter().find_map(|p| decode_dialogue_26_3(p).ok()).unwrap().choices;
        assert_eq!(rows.iter().map(|row| row[2]).collect::<Vec<_>>(), [8073, 477]);
        (rows[0][0] as i32, rows[1][0] as i32)
    };
    let (yes, no) = ask(&mut c);
    assert!(c.send(dialogue_choice(no)).unwrap().relocation.is_none());
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    ask(&mut c);
    c.at = summit.clone();
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    ask(&mut c);
    let ride = c.send(dialogue_choice(yes)).unwrap();
    assert_eq!(ride.relocation.unwrap().position, [329., 113.56, 117.]);
    assert!(!ride.replies.iter().any(|p| p.starts_with(&[47, 0, 10])));
    assert!(c.send(dialogue_choice(yes)).unwrap().relocation.is_none());
    let replay = start(&mut c);
    c.send(lifecycle(5, &replay)).unwrap();
    c.now += 31_000;
    for &center in &centers[..5] { c.contact(center); }
    let slow = c.contact(centers[5]);
    assert!(slow.replies.iter().any(|p| p.starts_with(&[45, 0, 4, 8, 0, 0, 0])));
    assert_eq!(coins(&c.game), before + 19, "only the course pays again");
}

#[test]
fn old_barrel_talk_never_invents_a_win_or_loses_an_open_reward() {
    use npc_quest_chain::{pending_turnin, seed_quest};
    const QUEST: u32 = 3_140_017;
    let fixture = Fixture::minimal(CHARACTER).with_bulk_quests();
    let base = fixture.game(None).state();
    for (status, pending, old, expected) in [
        (QuestStatus::Active, false, 0, [0, 0]),
        (QuestStatus::Active, false, 1, [0, 0]),
        (QuestStatus::Active, true, 1, [1, 1]),
        (QuestStatus::Completed, false, 1, [1, 1]),
    ] {
        let mut save = base.clone();
        seed_quest(&mut save, QUEST, status.clone(), &[old]);
        let journal = save.npc_quests.as_mut().unwrap();
        journal.pending_turnin = pending.then_some(QUEST);
        journal.pending_turnin_actor = pending.then_some(9_500_003_335);
        let mut game = fixture.game(Some(save));
        assert_eq!(counts(&game, QUEST), expected);
        assert_eq!(pending_turnin(&game), pending.then_some(QUEST));
        assert_eq!(game.state().npc_quests.unwrap().pending_turnin_actor, pending.then_some(9_000_000_053));
        let (at, _) = shipped().giver(CHARACTER, 9_000_000_053).unwrap();
        let before = coins(&game);
        for now in [1000, 2000] {
            npc_quest_chain::send(&mut game, &at, &quest_end_reply(QUEST), now);
        }
        assert_eq!(coins(&game), before + if pending { 5 } else { 0 });
        assert_eq!(quest_status(&game, QUEST), if pending { QuestStatus::Completed } else { status });
    }
}
fn lifecycle(sub: u8, instance: &[u8]) -> Vec<u8> {
    let mut packet = vec![39, 0, sub];
    packet.extend(instance);
    packet.extend([255; 8]);
    packet
}

impl Client {
    fn contact(&mut self, position: [f32; 3]) -> Outcome {
        self.at.position = position;
        self.now += 100;
        self.game.pet_tick(&self.at, self.now).unwrap_or_default()
    }

    /// Continue the earned Stillwater order. The basket is a quest node;
    /// the five timed bundles belong to Gavin's new instance, not the farm tile.
    pub(super) fn harvest_hiccup(&mut self, fixture: &Fixture, gavin: u64) {
        use gateway_vendor::count_definition;
        use npc_quest_chain::{finish_quest, profile_xp, shipped_nodes};
        const QUEST: u32 = 3_050_017;
        let road = self.at.clone();
        self.gather_for_quest(QUEST, 0, "quest-ingredient", 1, &shipped_nodes());
        assert_eq!(counts(&self.game, QUEST), [1, 0, 0]);
        let balance = |game: &Gameplay| (coins(game), profile_xp(game, 45));
        let (money, xp) = balance(&self.game);
        let mut expired: Option<([u8; 4], u64)> = None;
        for win in [false, true] {
            self.at = road.clone();
            let menu = self.send(npc_interact(gavin)).unwrap();
            let choice = menu_option(&menu, 116497);
            let offer = self.send(npc_select(gavin, choice)).unwrap();
            let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16])).unwrap();
            let instance: [u8; 4] = card[3..7].try_into().unwrap();
            let go = self.send(lifecycle(5, &instance)).unwrap();
            let deadline = self.now + 120_000;
            assert!(go.replies.iter().any(|p| p.starts_with(&[39, 0, 17])));
            assert!(go.replies.iter().any(|p| p == &[47, 0, 10, 120, 0, 0, 0]));
            let targets: Vec<_> = go.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                .filter(|a| a.model_id == 80 && a.name_string_id == 116966).collect();
            assert_eq!(targets.len(), 5);
            assert_eq!(targets.iter().map(|a| a.actor_id).collect::<BTreeSet<_>>().len(), 5);
            if let Some((old, stale)) = expired {
                assert_ne!(old, instance);
                assert!(!self.send(lifecycle(6, &old)).unwrap().changed);
                assert!(!self.send(npc_interact(stale)).unwrap().changed);
            }
            // Too far away, then one repeated click at the right site.
            self.at.position[0] += 100.0;
            let far = self.send(npc_interact(targets[0].actor_id)).unwrap();
            assert!(!far.replies.iter().any(|p| p.starts_with(&[47, 0, 2])));
            for (index, target) in targets[..4].iter().enumerate() {
                self.at.position = target.position[..3].try_into().unwrap();
                let picked = self.send(npc_interact(target.actor_id)).unwrap();
                let counter = picked.replies.iter().find(|p| p.starts_with(&[47, 0, 2])).unwrap();
                assert_eq!(&counter[7..11], &((index + 1) as u32).to_le_bytes());
                let duplicate = self.send(npc_interact(target.actor_id)).unwrap();
                assert!(!duplicate.replies.iter().any(|p| p.starts_with(&[47, 0, 2])));
            }
            assert_eq!(counts(&self.game, QUEST), [1, 0, 0]);
            assert_eq!(balance(&self.game), (money, xp));
            self.at.position = targets[4].position[..3].try_into().unwrap();
            // send advances the clock by ten milliseconds. Arriving exactly
            // at expiry loses, reaching that same fifth target 1 ms early wins.
            self.now = deadline - 10 - u64::from(win);
            let end = self.send(npc_interact(targets[4].actor_id)).unwrap();
            let result = end.replies.iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
            assert_eq!(&result[3..7], &instance);
            assert_eq!(&result[11..15], &540_i32.to_le_bytes());
            assert_eq!(result[15], u8::from(win));
            assert_eq!(end.replies.iter().any(|p| p.starts_with(&[39, 0, 68])), win);
            self.send(lifecycle(7, &instance)).unwrap();
            self.send(vec![26, 0, 42, 0]).unwrap();
            assert_eq!(counts(&self.game, QUEST), [1, u32::from(win), 0]);
            if !win {
                assert_eq!(balance(&self.game), (money, xp));
                expired = Some((instance, targets[4].actor_id));
            }
        }
        // Chef's activity rate replaces the fallback stars on the challenge.
        assert_eq!(balance(&self.game), (money + 40, xp + 86));
        let hats = |game: &Gameplay| count_definition(game.inventory_state(), 75919);
        let before = hats(&self.game);
        self.at = road;
        assert!(matches!(self.step(gavin).unwrap(), Step::TurnIn(QUEST)));
        self.now += 10;
        finish_quest(&mut self.game, &self.at, QUEST, 45, 0, 125, self.now);
        self.game = fixture.reload_serialized(&self.game);
        assert_eq!(quest_status(&self.game, QUEST), QuestStatus::Completed);
        assert!(!self.send(quest_end_reply(QUEST)).unwrap().changed);
        assert_eq!(hats(&self.game), before + 1);
        assert_eq!(balance(&self.game), (money + 40, xp + 86 + 125));
    }

    pub(super) fn play_course(&mut self, q: &RawQuest, index: usize, row: &Challenge) {
        let quest = q.id;
        let (start, actor) = shipped().giver(CHARACTER, row.giver).unwrap();
        let click = if quest == 3_954_177 {
            Some(1) // Noglash stores the click after the win.
        } else {
            index.checked_sub(1).filter(|&i| q.objectives[i]["kind"] == "interact_actor")
        };
        if let Some(i) = click {
            assert_eq!(q.objectives[i]["actor_guid"], actor, "quest {quest}: wrong starter");
            assert_eq!(counts(&self.game, quest)[i], 0);
        }
        self.at = start.clone();
        if quest == GUEST_QUEST {
            assert_eq!((row.id, actor), (587, 100_000_004_059));
            assert_eq!(counts(&self.game, quest), [1, 0, 0, 0, 0], "Squee sent us to the cart");
            self.game.update_npc_visibility(&self.at).unwrap();
            assert!(self.game.npc_table().unwrap().visible().contains(&actor));
        }
        let menu = self.send(npc_interact(actor)).unwrap();
        if let Some(i) = click {
            assert_eq!(counts(&self.game, quest)[i], 1, "quest {quest}: prop interaction");
            assert_eq!(counts(&self.game, quest)[index], 0, "quest {quest}: credited on click");
        }
        let choice = find_menu_option(&menu, row.name_id)
            .unwrap_or_else(|| panic!("quest {quest}: {} missing at {actor}", row.title));
        let offer = self.send(npc_select(actor, choice)).unwrap();
        let card = offer.replies.iter().find(|p| p.starts_with(&[39, 0, 16]))
            .unwrap_or_else(|| panic!("quest {quest}: {} refused", row.title));
        let instance = &card[3..7];
        if quest == GUEST_QUEST {
            assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0]);
            assert_eq!(&card[35..39], &1_i32.to_le_bytes(), "in-world timed game");
        }
        if row.id == 674 {
            assert_eq!(self.at.zone_id, 0);
            assert_eq!(&card[27..31], &0i32.to_le_bytes(), "unrated course");
            self.check_bait_failures(actor, instance);
        }
        if quest == 3_060_041 {
            assert_eq!(counts(&self.game, quest), [0, 0, 0], "an offer is not a start");
        }
        let before = coins(&self.game);
        let mut step = self.send(lifecycle(5, instance)).unwrap();
        assert!(step.replies.iter().any(|p| p.starts_with(&[39, 0, 17])), "Go: {quest}");
        let progress = counts(&self.game, quest);
        if quest == 3_060_041 {
            assert_eq!(progress, [1, 0, 0], "Go starts the inspection without awarding a win");
        }
        assert_eq!(progress[index], 0, "quest {quest} credited on Go");
        if index > 0 && row.stages[0].bucket.is_some() {
            assert_eq!(progress[index - 1], 1, "quest {quest} did not credit bucket use");
        }
        // Both sides of Combo Challenge are laid out together, unlike sequential courses.
        let mut targets = Vec::new();
        for stage in &row.stages {
            if let Some([a, b]) = stage.gate {
                step = self.contact(std::array::from_fn(|i| (a[i] + b[i]) * 0.5));
                continue;
            }
            match stage.kind {
                Kind::Return if quest == GUEST_QUEST => {
                    let (at, squee) = shipped().giver(CHARACTER, SQUEE).unwrap();
                    self.at = at;
                    step = self.send(npc_interact(squee)).unwrap();
                    assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0], "not the post-game Talk");
                }
                Kind::Use if quest == GUEST_QUEST => {
                    let target = step.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                        .find(|a| a.model_id == 946).expect("Squee sets up the fireworks crate");
                    self.at.position = target.position[..3].try_into().unwrap();
                    let clicked = self.send(npc_interact(target.actor_id)).unwrap();
                    assert!(!clicked.replies.iter().any(|p| p.starts_with(&[39, 0, 18])));
                    assert_eq!(counts(&self.game, quest), [1, 1, 0, 0, 0], "a click cannot light it");
                    assert_eq!(coins(&self.game), before);

                    let light = encode_client_request_start_ability(1, 1, Target::Guid(target.actor_id));
                    let mut abandoned = Client::new(self.game.clone(), self.at.clone());
                    abandoned.now = self.now;
                    assert!(abandoned.send(npc_quest_chain::quest_abandon(quest)).unwrap().changed);
                    let stale = abandoned.send(light.clone()).unwrap();
                    assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
                    assert_eq!(coins(&abandoned.game), before);
                    step = self.send(light).unwrap();
                }
                Kind::Catch if row.id == 236 => {
                    for catch in 1..=5 {
                        let mut actors = step.replies.iter().filter_map(|p| parse_add_npc(p).ok())
                            .filter(|a| a.name_string_id == 21848 && a.actor_id != actor);
                        let target = actors.next().expect("Nenjai must reappear");
                        assert!(actors.next().is_none(), "one active Nenjai, not five at once");
                        self.at.position = target.position[..3].try_into().unwrap();
                        self.now += 500;
                        step = self.send(npc_interact(target.actor_id)).unwrap();
                        if catch < 5 {
                            assert_eq!(counts(&self.game, quest)[index], 0);
                            self.now += 8000;
                            step = self.game.pet_tick(&self.at, self.now).expect("next hiding spot");
                        }
                    }
                }
                Kind::Return => {
                    if let Some(&key) = stage.recipients.first() {
                        let (at, actor) = shipped().giver(CHARACTER, key).unwrap();
                        self.at = at;
                        step = self.send(npc_interact(actor)).unwrap();
                    } else {
                        step = self.contact(start.position);
                    }
                }
                Kind::Deliver => {
                    for &recipient in &stage.recipients {
                        let pos = shipped().npcs.location(recipient).map(|(_, p)| p)
                            .or_else(|| self.game.npc_table()?.actor_position(recipient)).unwrap();
                        step = self.contact(pos);
                    }
                }
                kind => {
                    if stage.bucket.is_none() || targets.is_empty() {
                        targets.clear();
                        targets.extend(step.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
                            .map(|p| parse_add_npc(p).unwrap()));
                    }
                    if quest == GUEST_QUEST {
                        // Leave the two competing thieves alone. Six contacts at 510 ms
                        // each beat their four-second head start timer.
                        targets.retain(|a| a.model_id == 1291 && a.name_string_id == 7616);
                        assert_eq!(targets.len(), 6);
                    }
                    let required = if stage.spawn_count.is_some() { stage.count as usize } else { targets.len() };
                    for object in &targets[..required] {
                        if stage.bucket.is_some() && object.model_id != stage.model_id {
                            continue;
                        }
                        let pos = object.position[..3].try_into().unwrap();
                        if kind == Kind::Race {
                            step = self.contact(pos);
                            continue;
                        }
                        self.at.position = pos;
                        self.now += 500;
                        step = self.send(npc_interact(object.actor_id)).unwrap();
                        if row.id == 239 {
                            assert!(!step.replies.iter().any(|p| p.starts_with(&[47, 0, 2])));
                            assert_eq!(counts(&self.game, quest)[index], 0);
                            let toss = encode_client_request_start_ability(3, 0, Target::Guid(self.at.guid));
                            step = self.send(toss).unwrap();
                        }
                        if let Some(bucket) = stage.bucket {
                            let (at, target) = shipped().giver(CHARACTER, bucket.key).unwrap();
                            if row.id == 674 {
                                assert_eq!(counts(&self.game, quest)[index], 0, "catch is not deposit");
                            }
                            self.at = at;
                            step = self.send(npc_interact(target)).unwrap();
                        } else if kind == Kind::Carry {
                            step = self.contact(start.position);
                        }
                    }
                }
            }
        }
        let verdict = step.replies.iter().find(|p| p.starts_with(&[39, 0, 18]));
        assert_eq!(verdict.map(|p| p[15]), Some(1), "quest {quest}: {}", row.title);
        let bundle = step.replies.iter().find(|p| p.starts_with(&[39, 0, 68])).unwrap();
        let pay = u32::from_le_bytes(bundle[41..45].try_into().unwrap());
        assert!(pay >= row.coins, "quest {quest}: missing base game reward");
        self.send(lifecycle(7, instance)).unwrap();
        assert_eq!(coins(&self.game), before + pay, "quest {quest}: game reward");
        assert_eq!(counts(&self.game, quest)[index], 1, "quest {quest}: no win credit");
        if quest == 3_060_041 {
            assert_eq!(counts(&self.game, quest), [1, 1, 0], "return to Jackson after one win");
        }
        if quest == GUEST_QUEST {
            assert_eq!(counts(&self.game, quest), [1, 1, 1, 0, 0], "go back to Squee");
            assert_eq!(&bundle[45..49], &0_u32.to_le_bytes(), "no stars for the game");
            self.at = start;
            let replay = self.send(npc_interact(actor)).unwrap();
            assert!(!replay.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])
                || p.starts_with(&[39, 0, 16])), "the cart is closed after a win");
            let stale = self.send(npc_select(actor, choice)).unwrap();
            assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 16])));
            assert_eq!(coins(&self.game), before + pay);
        }
        if row.id == 674 {
            assert_eq!(counts(&self.game, quest), [1, 1, 0], "return to Dooba");
            let menu = self.send(npc_interact(actor)).unwrap();
            assert!(!menu.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])
                || p.starts_with(&[39, 0, 16])), "no menu or replay after victory");
        }
    }

    fn check_bait_failures(&self, bucket: u64, instance: &[u8]) {
        const QUEST: u32 = 3_070_026;
        let mut trial = Client::new(self.game.clone(), self.at.clone());
        trial.now = self.now;
        let before = coins(&trial.game);
        let go = trial.send(lifecycle(5, instance)).unwrap();
        let fish: Vec<_> = go.replies.iter().filter_map(|p| parse_add_npc(p).ok())
            .filter(|a| a.name_string_id == 409188).collect();
        assert_eq!(fish.len(), 5);
        for (i, target) in fish.iter().take(2).enumerate() {
            trial.at.position = target.position[..3].try_into().unwrap();
            let take = trial.send(npc_interact(target.actor_id)).unwrap();
            assert_eq!(take.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])), i == 0,
                "cannot carry a second fish");
        }
        trial.at = self.at.clone();
        let mut abandoned = Client::new(trial.game.clone(), trial.at.clone());
        abandoned.now = trial.now;
        assert!(abandoned.send(npc_quest_chain::quest_abandon(QUEST)).unwrap().changed);
        let stale = abandoned.send(npc_interact(bucket)).unwrap();
        assert!(!stale.replies.iter().any(|p| p.starts_with(&[39, 0, 68])));
        assert!(stale.replies.iter().any(|p| p.starts_with(&[35, 0, 3, 0])), "stale run cleared");
        assert_eq!(coins(&abandoned.game), before);
        trial.now += 150_000;
        let loss = trial.send(npc_interact(bucket)).unwrap();
        assert!(loss.replies.iter().any(|p| p.starts_with(&[39, 0, 18]) && p[15] == 0));
        assert_eq!(coins(&trial.game), before);
        assert_eq!(counts(&trial.game, QUEST), [1, 0, 0]);
    }
}
