//! Play the shipped Games-window boards, including the actual falls and chain scores.
use super::*;
use gateway_vendor::count_definition;
use mining_quest_chain::{type8_frame, type8_payload};
use npc_quest_chain::counts;
use osfr_tools::{
    activity_portal, harvesting, mail_sorting,
    mining::{self, Type8BoardSpec, Type8Engine, Type8Phase, Type8Run},
};
use serde_json::Value;
use std::sync::LazyLock;

#[path = "gathering/moves.rs"]
mod moves;
#[path = "gathering/digs.rs"]
mod digs;

pub(super) fn dig(q: &RawQuest) -> bool {
    q.objectives.iter().any(|o| matches!(o["minigame_id"].as_u64(), Some(57 | 681..=683)))
}

pub(super) struct Board {
    row: Option<u32>,
    job: i32,
    spec: Type8BoardSpec,
    powers: BTreeMap<u16, usize>,
}

static BOARDS: LazyLock<BTreeMap<i32, Board>> = LazyLock::new(|| {
    let root = content_dir();
    let rows = activity_portal::load_live(&root).unwrap();
    let mut boards = BTreeMap::new();
    for (file, home, first) in [
        (
            mining::CONTENT_FILE,
            mining::MINING_GAME_ID,
            mining::FIRST_MINING_INSTANCE,
        ),
        (harvesting::CONTENT_FILE, 111, harvesting::FIRST_INSTANCE_ID),
        (mail_sorting::CONTENT_FILE, mail_sorting::GAME_ID, mail_sorting::FIRST_INSTANCE_ID),
    ] {
        let engine = Type8Engine::load(&root, file, home, first, None).unwrap();
        let data = read_json(&root.join(file));
        for (id, spec) in engine.games() {
            let row = rows
                .iter()
                .find(|r| r.entry_type == 2 && r.content_id == id as u32)
                .map(|r| r.id);
            let powers = data["powerup_definitions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| {
                    (
                        p["value"].as_u64().unwrap() as u16,
                        p["power"].as_u64().unwrap() as usize,
                    )
                })
                .collect();
            boards.insert(
                id,
                Board {
                    row,
                    job: engine.profile_id(),
                    spec: spec.clone(),
                    powers,
                },
            );
        }
    }
    boards
});

fn item(step: &Value) -> Option<i32> {
    let key = match step["kind"].as_str()? {
        "gather_resource" => "resource_id",
        "collect_item" => "item_id",
        _ => return None,
    };
    Some(step[key].as_i64()? as i32)
}

pub(super) fn board(quest: &RawQuest, step: &Value) -> Option<i32> {
    if step["kind"] == "finish_minigame" {
        let id = step["minigame_id"].as_i64()? as i32;
        return BOARDS.get(&id)?.row.map(|_| id);
    }
    let target = item(step)?;
    if quest.id == 3_020_033 {
        return Some(if target == 2739 { 335 } else { 336 });
    }
    // Stay on the farm that grows the whole order, not the first one selling a shared crop.
    let offers = |b: &Board, id| b.spec.outputs.iter().any(|o| o.definition_id == id);
    BOARDS
        .iter()
        .filter(|(_, b)| b.row.is_some() && offers(b, target))
        .max_by_key(|(_, b)| {
            quest
                .objectives
                .iter()
                .filter_map(item)
                .filter(|&id| offers(b, id))
                .count()
        })
        .map(|(&id, _)| id)
}

pub(super) fn smelt_recipe(goal: &Value) -> Option<u32> {
    match (goal["kind"].as_str(), goal["recipe_id"].as_u64()) {
        (Some("craft_recipe"), Some(id @ 4..=7)) => Some(id as u32),
        (Some("finish_minigame"), _) if goal["minigame_id"] == 137 => Some(8),
        _ => None,
    }
}

pub(super) fn train<'a>(
    state: &mut GameplayState,
    quests: impl Iterator<Item = &'a RawQuest>,
    fixture: &Fixture,
) {
    let profiles = state.profiles.as_mut().unwrap();
    let mut rank = 0;
    let mut postman = 0;
    for q in quests {
        for recipe in q.objectives.iter().filter_map(smelt_recipe) {
            profiles.unlocked.insert(mining::MINER_PROFILE_ID);
            rank = rank.max(mining::rank_floor(if recipe == 8 { 99 } else { 97 }));
            state.inventory.coins = 1_000;
            state.learned_recipes.insert(recipe);
        }
        if gems(q) {
            profiles.unlocked.insert(mining::MINER_PROFILE_ID);
            rank = rank.max(mining::rank_floor(mining::RICH_GOLD_MINING_GAME_ID));
        }
        for id in q.objectives.iter().filter_map(|o| board(q, o)) {
            profiles.unlocked.insert(BOARDS[&id].job);
            rank = rank.max(mining::rank_floor(id));
            postman = postman.max(mail_sorting::rank_floor(id));
        }
    }
    if rank > 0 || postman > 0 {
        let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
        for (job, level) in [(mining::MINER_PROFILE_ID, rank), (mail_sorting::POSTMAN_PROFILE_ID, postman)] {
            if level > 0 {
                let xp = profiles.experience.entry(job).or_default();
                *xp = (*xp).max(curves[&job].xp_for(level));
            }
        }
    }
}

pub(super) fn fixture() -> Fixture {
    let fixture = Fixture::new();
    for file in [
        mining::CONTENT_FILE,
        harvesting::CONTENT_FILE,
        "activity_catalogue.json",
    ] {
        fixture.copy_content(file);
    }
    for file in ["item-table.json", "job_xp_curve.json"] {
        std::fs::copy(
            content_dir().with_file_name("release").join(file),
            fixture.path().join(file),
        )
        .unwrap();
    }
    fixture
}

pub(super) fn gems(q: &RawQuest) -> bool {
    matches!(q.id, 3020028 | 3020029)
}

#[test]
fn anata_takes_only_the_stones_mined_for_each_order() {
    let fixture = fixture();
    fixture.copy_content("mining_nodes.json");
    check_records(fixture, "Anata gemstone", gems);
}

#[test]
fn two_smelts_supply_each_ten_bar_order() {
    let fixture = fixture();
    fixture.copy_content("recipes.json");
    check_records(fixture, "smelting", |q| matches!(q.id, 3020002 | 3100022));
}

#[test]
fn miner_records_require_the_iron_score_gold_ore_and_plunkawugs_grade() {
    let fixture = fixture();
    fixture.copy_content("recipes.json");
    check_records(fixture, "Miner records", |q| matches!(q.id, 3100017 | 3100025 | 3956080));
}

#[test]
fn gathering_boards_require_rucks_scores_on_completed_runs() {
    check_records(fixture(), "Rucks", |q| {
        matches!(q.id, 3953285 | 3953168 | 3953373)
    });
}

fn sorts_mail(q: &RawQuest) -> bool {
    q.objectives.iter().any(|o| matches!(o["minigame_id"].as_u64(), Some(376..=381)))
}

#[test]
fn mail_orders_pay_only_after_their_town_board_and_remaining_errands() {
    let fixture = fixture();
    fixture.copy_content(mail_sorting::CONTENT_FILE);
    // The opening reference lacks the Postman outfit needed on a festival job switch.
    std::fs::copy(
        content_dir().with_file_name("release").join("profiles.json"),
        fixture.path().join("profiles.json"),
    ).unwrap();
    fixture.copy_content("quest_nodes.json");
    fixture.copy_content("world_challenges.json");
    check_records(fixture, "mail sorting", sorts_mail);
}

#[test]
fn gathering_boards_pay_their_quests_from_real_chains_and_falls() {
    let fixture = fixture();
    fixture.copy_content("mining_nodes.json");
    check_records(fixture, "gathering", |q| {
        // The record challenges and Rucks have their own boundary runs above.
        !matches!(q.id, 3100017 | 3100025 | 3953285 | 3953168 | 3953373)
            && !sorts_mail(q)
            && q.objectives.iter().any(|o| board(q, o).is_some())
            && q.objectives.iter().all(|o| {
                matches!(o["kind"].as_str(), Some("talk_to_npc" | "visit_position"))
                    || board(q, o).is_some()
            })
    });
}

fn check_baskets(id: i32, replies: &[Vec<u8>]) {
    let mut bins = Vec::new();
    for p in replies.iter().filter(|p| p.starts_with(&[39, 0, 14])) {
        let msg = std::str::from_utf8(&p[19..p.len() - 1]).unwrap();
        if let Some(args) = msg.strip_prefix("OnQuotaInitMsg\t") {
            let fields: Vec<_> = args.split('\t').map(|v| v.parse::<i32>().unwrap()).collect();
            assert_eq!(fields[0], bins.len() as i32, "final slot must center four bins");
            assert_eq!(&fields[2..4], &[0, 25], "count-only basket, four percent per tile");
            bins.push(fields[1]);
        }
    }
    assert_eq!(bins.len(), 4);
    // game_farming.gfx: mBin3, mBin1, mBin2, mBin4. The surviving Perry's
    // and Lakesfield board photos crop out the row of baskets.
    let visible = [bins[2], bins[0], bins[1], bins[3]];
    match id {
        109 => assert_eq!(visible, [415, 401, 410, 407]), // Queensfields 131403
        111 => assert_eq!(visible, [416, 411, 403, 413]), // Farnum 131488
        113 => assert_eq!(visible, [414, 405, 401, 410]), // Chugaroot 130947
        119 => assert_eq!(visible, [409, 404, 403, 413]), // Thorny 128279
        _ => {}
    }
}

fn harvest_bonus(id: i32) -> &'static [i32] {
    match id {
        109 | 113 => &[2887, 2877], // Stainberry, Spiralmint
        111 | 115 | 119 => &[2884, 2875], // Rainleaf, Gummyfruit
        117 => &[],
        _ => panic!("unexpected harvest {id}"),
    }
}

#[test]
fn timed_harvest_keeps_earned_bundles_but_not_win_rewards_on_quit_or_loss() {
    let fixture = fixture();
    let b = &BOARDS[&109];
    let mut state = fixture.game(None).state();
    state.profiles.as_mut().unwrap().unlocked.insert(b.job);
    let at = character_at_for(CHARACTER, 0, [0.; 3]);
    for quit in [true, false] {
        let mut client = Client::new(fixture.game(Some(state)), at.clone());
        let row = b.row.unwrap().to_le_bytes();
        client.send([&[167, 0, 1, 2][..], &row, &[0; 4]].concat()).unwrap();
        let instance = client.run(b.job).instance_id;
        client.send(type8_frame(5, instance)).unwrap();
        let movie = |msg: &str| type8_payload(instance, msg);
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
            client.send(movie(msg)).unwrap();
        }
        let xp = npc_quest_chain::profile_xp(&client.game, b.job);
        let old = client.game.inventory_state().clone();
        for _ in 0..100 {
            let run = client.run(b.job);
            if let Some(idle) = b.idle(&run) {
                client.send(movie(&idle)).unwrap();
            }
            client.send(movie(&b.action(&run, Some(2881), false))).unwrap();
            if count_definition(client.game.inventory_state(), 2881) > count_definition(&old, 2881) {
                break;
            }
        }
        let held = client.game.inventory_state().clone();
        assert!(count_definition(&held, 2881) > count_definition(&old, 2881));
        assert_eq!(held.coins, old.coins);
        for &extra in harvest_bonus(109) {
            assert_eq!(count_definition(&held, extra), count_definition(&old, extra));
        }
        if !quit {
            client.now += u64::from(client.run(b.job).remaining_ms);
            client.game.tick(&client.at, client.now).unwrap();
            assert_eq!(client.run(b.job).phase, Type8Phase::Lost);
            client.send(movie("OnNextLevelMsg")).unwrap();
            client.send(movie("FRServer_GameOver")).unwrap();
        }
        client.send(vec![26, 0, 42, 0]).unwrap();
        assert_eq!(client.game.inventory_state(), &held);
        assert_eq!(npc_quest_chain::profile_xp(&client.game, b.job), xp);
        state = client.game.state();
        assert_eq!(state.harvesting.as_ref().unwrap().completed, 0);
        assert_eq!(fixture.game(Some(state.clone())).inventory_state(), &held);
    }
}

#[test]
fn timed_harvest_reloads_do_not_reuse_the_previous_regions_bins() {
    let fixture = fixture();
    let chef = harvesting::CHEF_PROFILE_ID;
    let mut state = fixture.game(None).state();
    state.profiles.as_mut().unwrap().unlocked.insert(chef);
    let at = character_at_for(CHARACTER, 0, [0.; 3]);
    let save = fixture.path().join("harvest-tour.json");
    // The fields share a job and some, but not all, produce. Switch back to
    // the default board (111) between regional runs on the same character.
    for id in [113, 119, 109, 111, 115, 117] {
        let mut client = Client::new(fixture.game(Some(state)), at.clone());
        let xp = npc_quest_chain::profile_xp(&client.game, chef);
        let wins = client.game.state().harvesting.unwrap().completed;
        client.play_board(id, 0, None);
        let snapshot = game_store::Snapshot {
            character: client.at,
            gameplay: Some(client.game.state()),
            pets: None,
        };
        game_store::save(&save, &snapshot).unwrap();
        state = game_store::load_or_create(&save, at.clone()).unwrap().gameplay.unwrap();
        let board = state.harvesting.as_ref().unwrap();
        assert_eq!(board.completed, wins + 1, "game {id}");
        assert!(board.active.is_none());
        assert!(state.profiles.as_ref().unwrap().experience[&chef] > xp, "game {id}");
    }
}
fn score_rows(replies: &[Vec<u8>]) -> BTreeMap<&str, [i32; 5]> {
    let packet = replies.iter().find(|p| p.starts_with(&[39, 0, 47])).unwrap();
    let mut rest = &packet[15..];
    let word = |bytes: &mut &[u8]| {
        let (value, tail) = bytes.split_at(4);
        *bytes = tail;
        i32::from_le_bytes(value.try_into().unwrap())
    };
    let mut rows = BTreeMap::new();
    for _ in 0..word(&mut rest) {
        let length = word(&mut rest) as usize;
        let (name, fields) = rest.split_at(length);
        rest = fields;
        let row = std::array::from_fn(|_| word(&mut rest));
        assert!(rows.insert(std::str::from_utf8(name).unwrap(), row).is_none());
    }
    assert!(rest.is_empty());
    rows
}

fn queensfields(instance: i32) -> Type8Engine {
    let state = mining::Type8State { next_instance_id: instance, ..Default::default() };
    let mut game = Type8Engine::load(
        &content_dir(), harvesting::CONTENT_FILE, 111, harvesting::FIRST_INSTANCE_ID, Some(state),
    ).unwrap();
    game.begin_game(Some(109), harvesting::CHEF_PROFILE_ID).unwrap();
    game.handle(&type8_frame(5, instance)).unwrap();
    for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
        game.handle(&type8_payload(instance, msg)).unwrap();
    }
    game
}

#[test]
fn queensfields_whirlwind_keeps_the_visible_chain_and_refills_the_queue() {
    let instance = harvesting::FIRST_INSTANCE_ID + 1;
    let mut game = queensfields(instance);
    let movie = |msg: &str| type8_payload(instance, msg);
    let b = &BOARDS[&109];
    // On this board the whirlwind draws 410, 410, locked 410, 415, 415, ...
    // Grid.startShuffle skips all three like-coloured tiles, lock or no lock.
    game.handle(&movie("OnActionMsg\t953\t7,6,2,8,12,2,2,3,4,10,10,1,3,7,9,6,1,4,12,6,3,5,11,6,")).unwrap();
    let run = game.state().active.as_ref().unwrap();
    assert_eq!(run.board[7 * b.spec.width + 3], 510, "the lock travels with the fruit");
    game.handle(&movie(&b.idle(run).unwrap())).unwrap();
    game.handle(&movie("OnChainMsg\t2,3,2,4,3,4,")).unwrap();
    assert_eq!(game.state().active.as_ref().unwrap().collected, [0, 0, 3, 0]);

    // Grid.addToChain stops the drag when the local queue runs short.
    // Keep playing past the initial supply using the movie's refill packets.
    let mut refills = 0;
    for _ in 0..40 {
        let run = game.state().active.as_ref().unwrap();
        if let Some(idle) = b.idle(run) {
            game.handle(&movie(&idle)).unwrap();
        }
        let msg = b.short_chain(game.state().active.as_ref().unwrap());
        let result = game.handle(&movie(&msg)).unwrap();
        for reply in result.replies.iter().filter(|r| r.starts_with(&[39, 0, 14])) {
            if let Some(list) = reply[19..].strip_prefix(b"OnTileQueueMsg\t-1\t") {
                refills += list.split(|&c| c == b',').count();
            }
        }
    }
    let run = game.state().active.as_ref().unwrap();
    let picked = run.collected.iter().sum::<u32>() as usize;
    assert!(picked > 70 && refills >= picked - 70 + 3, "picked {picked}, refilled {refills}");
}

#[test]
fn queensfields_wildtiles_follow_surviving_tiles_after_refills() {
    // Two chains, two dynamites and consecutive Wildtile clicks on the PC.
    // Only the first blast's tiles have landed at the first Wildtile press.
    let instance = harvesting::FIRST_INSTANCE_ID + 6;
    let mut game = queensfields(instance);
    let movie = |msg: &str| type8_payload(instance, msg);
    let settle = |game: &mut Type8Engine| {
        let idle = BOARDS[&109].idle(game.state().active.as_ref().unwrap()).unwrap();
        game.handle(&movie(&idle)).unwrap();
    };
    for chain in ["8,8,9,8,9,9,9,10,", "3,2,4,2,4,3,"] {
        game.handle(&movie(&format!("OnChainMsg\t{chain}"))).unwrap();
        settle(&mut game);
    }
    game.handle(&movie("OnActionMsg\t950\t2,4,2,3,2,5,3,4,1,4,1,5,")).unwrap();
    let landed = BOARDS[&109].idle(game.state().active.as_ref().unwrap()).unwrap();
    game.handle(&movie("OnActionMsg\t950\t7,4,6,4,7,3,7,5,5,4,6,3,")).unwrap();
    game.handle(&movie(&landed)).unwrap();
    let wrong = movie("OnActionMsg\t951\t2,9,5,9,9,3,11,6,");
    assert!(game.handle(&wrong).is_err(), "row order would desync the movie");
    game.handle(&movie("OnActionMsg\t951\t2,9,6,10,4,4,7,7,")).unwrap();
    settle(&mut game);
    game.handle(&movie("OnActionMsg\t951\t12,2,4,2,1,7,3,4,")).unwrap();
    let run = game.state().active.as_ref().unwrap();
    for (x, y) in [(6, 10), (4, 4), (7, 7), (4, 2), (1, 7), (3, 4)] {
        assert_eq!(run.board[y * BOARDS[&109].spec.width + x], mining::TILE_WILDCARD);
    }
}

#[test]
fn harvest_stats_count_only_accepted_presses_and_reset_on_a_new_board() {
    let mut game = Type8Engine::load(
        &content_dir(), harvesting::CONTENT_FILE, 111, harvesting::FIRST_INSTANCE_ID, None,
    ).unwrap();
    let keys = ["m3_DynamitesUsed", "m3_WildTilesUsed", "m3_DestructsUsed", "m3_ShufflesUsed"];
    for (id, expected) in [(111, [1, 2, 3, 4]), (109, [0; 4])] {
        let b = &BOARDS[&id];
        game.begin_game(Some(id), harvesting::CHEF_PROFILE_ID).unwrap();
        let instance = game.state().active.as_ref().unwrap().instance_id;
        game.handle(&type8_frame(5, instance)).unwrap();
        let movie = |text: &str| type8_payload(instance, text);
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
            game.handle(&movie(msg)).unwrap();
        }
        let mut used = [0; 4];
        let mut locks = 0;
        for _ in 0..500 {
            if used == expected && (id == 109 || locks > 0) {
                break;
            }
            if let Some(idle) = b.idle(game.state().active.as_ref().unwrap()) {
                game.handle(&movie(&idle)).unwrap();
            }
            let run = game.state().active.as_ref().unwrap();
            let wanted = run.board.iter().enumerate().find(|&(_, &tile)| {
                b.powers.contains_key(&tile) && {
                    let i = usize::from(tile - 950);
                    used[i] < expected[i]
                }
            });
            let action = if let Some((at, &tile)) = wanted {
                used[usize::from(tile - 950)] += 1;
                b.press(run, at)
            } else {
                let chain = b.action(run, None, false);
                let mut coords = chain.strip_prefix("OnChainMsg\t").unwrap()
                    .split_terminator(',').map(|v| v.parse::<usize>().unwrap());
                while let Some(x) = coords.next() {
                    let tile = run.board[coords.next().unwrap() * b.spec.width + x];
                    locks += i32::from((500..600).contains(&tile));
                }
                chain
            };
            game.handle(&movie(&action)).unwrap();
        }
        assert_eq!(used, expected);
        assert!(game.handle(&movie("OnActionMsg\t950\t0,0,")).is_err());
        game.tick(game.state().active.as_ref().unwrap().remaining_ms).unwrap();
        game.handle(&movie("OnNextLevelMsg")).unwrap();
        let results = game.handle(&movie("FRServer_GameOver")).unwrap();
        let stats = score_rows(&results.replies);
        for (key, count) in keys.into_iter().zip(expected) {
            assert_eq!(stats[key], [-1, 101, count, -1, 0], "{id} {key}");
        }
        assert_eq!(stats["m3_TilesUnlocked"], [-1, 101, locks, -1, 0]);
        game.handle(&movie("FRServer_GameClose")).unwrap();
    }
}

#[test]
fn an_empty_timed_harvest_loses_without_granting_a_win_or_items() {
    let mut game = Type8Engine::load(
        &content_dir(),
        harvesting::CONTENT_FILE,
        111,
        harvesting::FIRST_INSTANCE_ID,
        None,
    )
    .unwrap();
    game.begin(harvesting::CHEF_PROFILE_ID).unwrap();
    let instance = game.state().active.as_ref().unwrap().instance_id;
    game.handle(&type8_frame(5, instance)).unwrap();
    let movie = |msg: &str| type8_payload(instance, msg);
    for msg in [
        "OnConnectMsg",
        "OnStartGameMsg",
        "OnStartLevelMsg",
        "FRServer_Pause\ttrue",
    ] {
        game.handle(&movie(msg)).unwrap();
    }
    game.tick(20_000).unwrap();
    assert_eq!(game.state().active.as_ref().unwrap().remaining_ms, 135_000);
    game.handle(&movie("FRServer_Pause\tfalse")).unwrap();
    game.tick(134_999).unwrap();
    assert_eq!(
        game.state().active.as_ref().unwrap().phase,
        Type8Phase::Playing
    );
    let stop = game.tick(1).unwrap();
    assert_eq!(
        game.state().active.as_ref().unwrap().phase,
        Type8Phase::Lost
    );
    assert!(stop.transaction.is_none());
    // Pausing the movie here prevents its failure animation from ever
    // sending FRServer_GameOver. A stray next-level request must not pay.
    for p in &stop.replies {
        let pause = b"OnActiveMsg\tfalse";
        assert!(!p.windows(pause.len()).any(|v| v == pause));
    }
    let next = game.handle(&movie("OnNextLevelMsg")).unwrap();
    assert!(next.transaction.is_none() && !next.completed);
    let out = game.handle(&movie("FRServer_GameOver")).unwrap();
    let over = out
        .replies
        .iter()
        .find(|p| p.starts_with(&[39, 0, 18]))
        .unwrap();
    assert_eq!(over[15], 0);
    assert_eq!(over[20..24], 135_u32.to_le_bytes());
    let rows = score_rows(&out.replies);
    assert_eq!(rows["TotalTime"], [-1, 2, 135, -1, 0]);
    assert_eq!(rows["m3_TotalBonusTime"], [-1, 2, 0, -1, 0]);
    assert_eq!(rows["m3_TotalTilesCollected"], [-1, 101, 0, -1, 0]);
    assert_eq!(game.state().completed, 0);
}

pub(super) enum Play {
    Normal,
    Plot(u64),
    QuitAtRecord,
    ShortChains,
}

impl Client {
    fn run(&self, job: i32) -> Type8Run {
        let state = self.game.state();
        let current = match job {
            mining::MINER_PROFILE_ID => state.mining,
            harvesting::CHEF_PROFILE_ID => state.harvesting,
            mail_sorting::POSTMAN_PROFILE_ID => state.mail_sorting,
            osfr_tools::artifact_hunt::ADVENTURER_PROFILE_ID => state.artifact_hunt,
            _ => panic!("unknown board profile {job}"),
        };
        current
            .unwrap()
            .active
            .expect("Games window did not open the gathering board")
    }

    pub(super) fn play_board(&mut self, id: i32, score: u32, target: Option<i32>) -> u32 {
        self.play_round(id, score, target, Play::Normal)
    }

    pub(super) fn play_plot(&mut self, id: i32) {
        let nodes = npc_quest_chain::shipped_nodes();
        let plot = nodes.actors()
            .filter(|n| n.model_id == 274 && nodes.game_id(n.guid) == Some(id))
            .min_by_key(|n| n.guid).unwrap();
        self.at = character_at_for(CHARACTER, plot.zone_id, plot.position);
        self.now += 100;
        self.game.tick(&self.at, self.now).unwrap();
        assert_eq!(self.game.npc_model(plot.guid), Some(plot.model_id));
        self.play_round(id, 0, None, Play::Plot(plot.guid));

        // The paid plot is spent even in the gap between closing results and the idle tick.
        let again = self.send(npc_interact(plot.guid)).unwrap();
        assert!(!again.changed);
        assert!(self.game.state().harvesting.unwrap().active.is_none());
        self.now += 100;
        self.game.tick(&self.at, self.now).unwrap();
        assert_eq!(self.game.npc_model(plot.guid), None);
        self.now += 59_999;
        self.game.tick(&self.at, self.now).unwrap();
        assert_eq!(self.game.npc_model(plot.guid), None);
        self.now += 1;
        self.game.tick(&self.at, self.now).unwrap();
        assert_eq!(self.game.npc_model(plot.guid), Some(plot.model_id));
    }

    fn play_round(&mut self, id: i32, score: u32, target: Option<i32>, play: Play) -> u32 {
        let b = &BOARDS[&id];
        let packet = if let Play::Plot(guid) = play {
            npc_interact(guid)
        } else if let Some(row) = b.row {
            [&[167, 0, 1, 2][..], &row.to_le_bytes(), &[0; 4]].concat()
        } else {
            // Node-only boards start in-world. A paid vein disappears on
            // the first idle tick and regrows after a minute.
            let nodes = npc_quest_chain::shipped_nodes();
            let node = nodes.actors().filter(|n| nodes.game_id(n.guid) == Some(id))
                .min_by_key(|n| n.guid).unwrap();
            self.at = character_at_for(CHARACTER, 0, node.position);
            self.now += 61_000;
            self.game.tick(&self.at, self.now).unwrap();
            npc_interact(node.guid)
        };
        let opened = self.send(packet).unwrap();
        assert!(opened.changed, "game {id} refused: {:?}", opened.replies);
        self.finish_open_board(id, score, target, play)
    }

    // A physical mailbox opens the same board as the Games window.
    pub(super) fn finish_open_board(&mut self, id: i32, score: u32, target: Option<i32>, play: Play) -> u32 {
        let b = &BOARDS[&id];
        let instance = self.run(b.job).instance_id;
        self.send(type8_frame(5, instance)).unwrap();
        let movie = |text: &str| type8_payload(instance, text);
        let farm = b.job == harvesting::CHEF_PROFILE_ID;
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
            let response = self.send(movie(msg)).unwrap();
            if farm && msg == "OnStartLevelMsg" {
                check_baskets(id, &response.replies);
            }
        }
        let started = self.now;
        let mut run = self.run(b.job);
        let before = |client: &Self, item| count_definition(client.game.inventory_state(), item);
        let quantities: Vec<_> = b
            .spec
            .outputs
            .iter()
            .map(|o| before(self, o.definition_id))
            .collect();
        let bonus: Vec<_> = if farm {
            harvest_bonus(id).iter().map(|&item| (item, before(self, item))).collect()
        } else {
            Vec::new()
        };
        let mut at_quota = None;
        let mut elapsed = None;
        for _ in 0..500 {
            if !farm && run.phase == Type8Phase::LevelComplete {
                if b.job != mail_sorting::POSTMAN_PROFILE_ID {
                    break;
                }
                // GameClient.OnLevelSuccess -> OnNextLevelMsg -> BeginLevel.
                self.send(movie("OnNextLevelMsg")).unwrap();
                run = self.run(b.job);
                if run.phase == Type8Phase::Won {
                    break;
                }
                assert_eq!(run.phase, Type8Phase::LevelOffered);
                self.send(movie("OnStartLevelMsg\t0")).unwrap();
                run = self.run(b.job);
            }
            assert_eq!(run.phase, Type8Phase::Playing);
            if matches!(play, Play::QuitAtRecord) && run.score >= score {
                self.send(vec![26, 0, 42, 0]).unwrap();
                assert!(self.game.state().harvesting.unwrap().active.is_none());
                return run.score;
            }
            if (farm || mining::is_ore_row(id))
                && b.spec
                    .goals
                    .iter()
                    .zip(&run.collected)
                    .all(|(g, &n)| n >= g.quota)
            {
                if !farm && run.score >= score {
                    self.now += u64::from(run.remaining_ms);
                    self.game.tick(&self.at, self.now).unwrap();
                    run = self.run(b.job);
                    break;
                }
                // The original keeps accepting chains after the goals light up.
                let first = *at_quota.get_or_insert(run.score);
                if run.score > first && run.score >= score {
                    // The two requests before pause still count as playing time.
                    assert!(run.remaining_ms > b.spec.duration_seconds * 1000);
                    let before_pause = self.now;
                    self.send(movie("OnNextLevelMsg")).unwrap();
                    self.send(movie("FRServer_Pause\ttrue")).unwrap();
                    let remaining = run.remaining_ms - (self.now - before_pause) as u32;
                    let played = self.now - started + u64::from(remaining);
                    assert!(played > u64::from(b.spec.duration_seconds) * 1000);
                    let paused = self.run(b.job);
                    assert!(paused.paused);
                    assert_eq!(paused.remaining_ms, remaining);
                    elapsed = Some((played / 1000) as u32);
                    self.now += 1_000;
                    self.game.tick(&self.at, self.now).unwrap();
                    assert_eq!(self.run(b.job).remaining_ms, remaining);
                    self.send(movie("FRServer_Pause\tfalse")).unwrap();
                    self.now += u64::from(remaining) - 250;
                    self.game.tick(&self.at, self.now).unwrap();
                    let near_end = self.run(b.job);
                    assert_eq!(near_end.phase, Type8Phase::Playing);
                    assert_eq!(near_end.remaining_ms, 250);
                    self.now += 250;
                    let stop = self.game.tick(&self.at, self.now).unwrap();
                    let pause = b"OnActiveMsg\tfalse";
                    assert!(!stop.replies.iter().any(|p| p.windows(pause.len()).any(|v| v == pause)));
                    let won = b"OnStopLevel\t1\ttrue";
                    assert!(
                        stop.replies
                            .iter()
                            .any(|p| p.windows(won.len()).any(|s| s == won))
                    );
                    run = self.run(b.job);
                    assert_eq!(run.remaining_ms, 0);
                    break;
                }
            }
            if let Some(idle) = b.idle(&run) {
                self.send(movie(&idle)).unwrap();
            }
            let action = if matches!(play, Play::ShortChains) {
                b.short_chain(&run)
            } else {
                b.action(&run, target, !farm && run.score < score)
            };
            let moved = self.send(movie(&action))
                .unwrap_or_else(|e| panic!("game {id}: {action}: {e}"));
            let next = self.run(b.job);
            if farm {
                let mut expected = BTreeMap::new();
                for (i, g) in b.spec.goals.iter().enumerate() {
                    let (was, now) = (run.collected[i], next.collected[i]);
                    let bundles = now / 25 - was / 25;
                    if bundles != 0 {
                        let item = b.spec.outputs.iter().find(|o| o.value == g.value).unwrap();
                        expected.insert(item.definition_id, bundles * item.cluster_quantity);
                    }
                    let threshold = match g.value {
                        407 | 411 | 405 | 402 | 408 | 404 => 75,
                        415 | 416 | 414 | 412 | 406 | 409 => 125,
                        _ => 0,
                    };
                    if was < threshold && now >= threshold {
                        for &extra in harvest_bonus(id) {
                            expected.insert(extra, 1);
                        }
                    }
                }
                for p in moved.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]) && p.len() == 114) {
                    let item = i32::from_le_bytes(p[89..93].try_into().unwrap());
                    let units = u32::from_le_bytes(p[85..89].try_into().unwrap());
                    assert_eq!(p[48..56], self.at.guid.to_le_bytes());
                    assert_eq!(expected.remove(&item), Some(units), "duplicate or unearned receipt {item}");
                    assert!(self.game.inventory_state().items.iter().any(|stack| {
                        stack.definition_id == item && p[106..110] == stack.id.to_le_bytes()
                    }));
                    assert!(!moved.nearby.contains(p));
                }
                assert!(expected.is_empty(), "missing harvest receipts {id}: {expected:?}");
            }
            run = next;
        }
        assert_eq!(
            run.phase,
            if b.job == mail_sorting::POSTMAN_PROFILE_ID {
                Type8Phase::Won
            } else {
                Type8Phase::LevelComplete
            },
            "game {id}: {:?}",
            run.collected
        );
        assert!(run.chains > 0);
        // Only the server's 39/18 result can establish a score, not the movie's report.
        self.send(movie("FRServer_ScoreSet\t999999")).unwrap();
        for &(item, old) in &bonus {
            assert_eq!(before(self, item), old + 2, "both goals paid before results in {id}");
        }
        if run.phase == Type8Phase::LevelComplete {
            self.send(movie("OnNextLevelMsg")).unwrap();
        }
        let results = self.send(movie("FRServer_GameOver")).unwrap();
        let over = results
            .replies
            .iter()
            .find(|p| p.starts_with(&[39, 0, 18]))
            .unwrap();
        assert_eq!(over[11..15], id.to_le_bytes());
        assert_eq!(over[15], 1);
        assert_eq!(over[24..28], run.score.to_le_bytes());
        let rows = score_rows(&results.replies);
        assert_eq!(rows["scoreTotalScore"], [-1, 4, -1, -1, run.score as i32]);
        if let Some(seconds) = elapsed {
            assert_eq!(over[20..24], seconds.to_le_bytes());
            let bonus = seconds - b.spec.duration_seconds;
            assert_eq!(rows["TotalTime"], [-1, 2, seconds as i32, -1, 0]);
            assert_eq!(rows["m3_TotalBonusTime"], [-1, 2, bonus as i32, -1, 0]);
            assert_eq!(rows["m3_HighestChain"], [-1, 101, run.best_chain as i32, -1, 0]);
            let matched = run.collected.iter().sum::<u32>();
            assert_eq!(rows["m3_TotalTilesCollected"], [-1, 101, matched as i32, -1, 0]);
        } else {
            assert_eq!(rows.len(), 1, "not a timed harvest");
        }
        self.send(movie("OnNextLevelMsg")).unwrap();
        assert!(
            !self
                .send(movie("FRServer_GameOver"))
                .unwrap()
                .replies
                .iter()
                .any(|p| p.starts_with(&[39, 0, 18]))
        );
        for (item, old) in bonus {
            assert_eq!(before(self, item), old + 2, "replayed extra {item} in {id}");
        }
        for (o, old) in b.spec.outputs.iter().zip(quantities) {
            let k = b
                .spec
                .goals
                .iter()
                .position(|g| g.value == o.value)
                .unwrap();
            let earned = run.collected[k] / b.spec.goals[k].per_reward * o.cluster_quantity;
            assert_eq!(
                before(self, o.definition_id),
                old + earned,
                "game {id}, item {}",
                o.definition_id
            );
        }
        self.send(vec![26, 0, 42, 0]).unwrap();
        if b.row.is_none() {
            self.now += 100;
            self.game.tick(&self.at, self.now).unwrap();
        }
        println!(
            "game {id}: {} chains, bins {:?}, score {}",
            run.chains, run.collected, run.score
        );
        run.score
    }

    pub(super) fn smelt_order(&mut self, quest: &RawQuest, index: usize) {
        use gateway_vendor::coin_buy_packet;
        use osfr_tools::npc_interaction::decode_coin_merchant_list_165_10;
        let goal = &quest.objectives[index];
        let recipe = smelt_recipe(goal).unwrap();
        let graded = recipe == 8;
        let needed = if graded { 1 } else { goal["quantity"].as_u64().unwrap() as u32 };
        let rounds = if graded { 2 } else { needed.div_ceil(5) };
        let (board, ore, flux, bars) = match recipe {
            4 => (91, 2739, 879, 21785),
            5 => (93, 2740, 880, 21786),
            6 => (95, 2741, 881, 21787),
            7 => (97, 2742, 882, 21788),
            8 => (99, 2743, 883, 21789),
            _ => panic!("no smelting route for {}", quest.id),
        };
        let vendor = if quest.id == 3020002 { 9_000_000_034 } else { 9_500_000_805 };
        let bag = |c: &Client, item| count_definition(c.game.inventory_state(), item);
        // Silver Mining has an eight-ore quota; one board need not fund both runs.
        while bag(self, ore) < rounds * 5 {
            let before = bag(self, ore);
            self.play_board(board, 0, Some(ore));
            assert!(bag(self, ore) > before);
        }
        assert_eq!(counts(&self.game, quest.id)[index], 0, "ore is not bars");
        let actor;
        (self.at, actor) = shipped().giver(CHARACTER, vendor).unwrap();
        let menu = self.send(npc_interact(actor)).unwrap();
        let shop = menu_option(&menu, 30_139);
        let opened = self.send(npc_select(actor, shop)).unwrap();
        let packet = opened.replies.iter().find(|p| p.starts_with(&[165, 0, 10, 0])).unwrap();
        let window = decode_coin_merchant_list_165_10(packet).unwrap();
        let before = bag(self, flux);
        self.send(coin_buy_packet(actor, window.fields[0], flux, rounds * 3)).unwrap();
        assert_eq!(bag(self, flux), before + rounds * 3);
        let (site, guid) = match quest.id {
            3020038 => ([903.6693, -0.93243, 1975.7606], 100_000_090_115),
            3020034 | 3020036 | 3020040 => ([574.93256, 88.93266, 1978.0752], 100_000_090_114),
            _ => ([-2631.933, 0.03999766, -216.5819], 100_000_004_582),
        };
        self.at = character_at_for(CHARACTER, 0, site);
        let furnace = self.send(npc_interact(guid)).unwrap();
        assert!(furnace.replies.iter().any(|p| p.starts_with(&[26, 0, 25, 0, 9])));
        for round in 1..=rounds {
            let stock = [ore, flux, bars].map(|item| bag(self, item));
            self.send([&[26, 0, 24, 0][..], &recipe.to_le_bytes()].concat()).unwrap();
            let instance = self.game.state().smelting.unwrap().active.unwrap().instance_id;
            let text = |s: &str| smelting_movie::payload_packet(instance, s).unwrap();
            self.send(type8_frame(5, instance)).unwrap();
            self.send(text("FRServer_ReadyForGameData")).unwrap();
            if graded {
                self.send(text("FRServer_ScoreSet\t999999")).unwrap();
                assert_eq!(counts(&self.game, quest.id)[index], 0);
            }
            // The movie reports mold performance in stat 8, not the fixed GameWon field.
            // Both a single mold and a full pour must pay the same five-bar recipe.
            let molds = if round == 1 { 1 } else { 5 };
            let score = if graded { 19_998 + round } else { 900 + 500 * molds };
            for stage in 101..=104 {
                for kind in 0..4 {
                    self.send(text(&format!("FRServer_StatUpdate\t{stage}\t{kind}\t1)"))).unwrap();
                }
                if stage == 103 {
                    let furnace = score - 500 * molds;
                    self.send(text(&format!("FRServer_ScoreSet\t{furnace}"))).unwrap();
                }
            }
            self.send(text(&format!("FRServer_ScoreSet\t{score}"))).unwrap();
            self.send(text(&format!("FRServer_StatUpdate\t-1\t8\t{molds})"))).unwrap();
            assert_eq!(counts(&self.game, quest.id)[index], if graded { 0 } else { (round - 1) * 5 });
            self.send(text(&format!("FRServer_GameWon\t{score}\t10"))).unwrap();
            self.send(vec![26, 0, 42, 0]).unwrap();
            assert_eq!(bag(self, ore), stock[0] - 5);
            assert_eq!(bag(self, flux), stock[1] - 3);
            assert_eq!(bag(self, bars), stock[2] + 5);
            let credit = if graded { u32::from(score >= 20_000) } else { (round * 5).min(needed) };
            assert_eq!(counts(&self.game, quest.id)[index], credit, "smelt score {score}");
        }
        if let Some(job) = quest.job {
            self.send(npc_quest_chain::select_job(job)).unwrap();
        }
    }

    pub(super) fn mine_order(&mut self, quest: &RawQuest, index: usize) {
        let step = &quest.objectives[index];
        let item = step["item_id"].as_i64().unwrap() as i32;
        let needed = step["quantity"].as_u64().unwrap() as u32;
        let (&game, _) = BOARDS.iter().find(|(_, b)| b.job == mining::MINER_PROFILE_ID
            && b.spec.outputs.iter().any(|o| o.definition_id == item)).unwrap();
        let before = counts(&self.game, quest.id);
        for _ in 0..needed * 4 {
            if count_definition(self.game.inventory_state(), item) >= needed {
                assert_eq!(counts(&self.game, quest.id), before, "mining is not delivery");
                self.send(npc_quest_chain::select_job(quest.job.unwrap())).unwrap();
                return;
            }
            self.play_board(game, 0, Some(item));
        }
        panic!("quest {}: could not mine {needed} of {item}", quest.id);
    }

    pub(super) fn play_boards(&mut self, quest: &RawQuest, index: usize, id: i32) {
        let step = &quest.objectives[index];
        let get = |c: &Self| counts(&c.game, quest.id)[index];
        let total = step["quantity"]
            .as_u64()
            .or_else(|| step["count"].as_u64())
            .unwrap() as u32;
        if quest.id == 3100025 { assert_eq!((id, total), (99, 40)); }
        let minimum = match quest.id {
            3100017 => 100_000,
            3953285 => 50_000,
            3953168 => 65_000,
            3953373 => 70_000,
            _ => 0,
        };
        println!(
            "quest {} step {}: game {id}, need {total} at {minimum}",
            quest.id,
            index + 1
        );
        if quest.id == 3_020_033 && index == 0 {
            self.play_board(91, 0, Some(2739));
            assert_eq!(counts(&self.game, quest.id), [0, 0], "ordinary copper is not valley ore");
        }
        if id == 381 {
            // Neither Vixie's contest nor the festival gift is in Sanctuary's mail.
            let before = counts(&self.game, quest.id);
            self.play_board(mail_sorting::GAME_ID, 0, None);
            assert_eq!(counts(&self.game, quest.id), before);
        }
        if minimum > 0 {
            let points = if BOARDS[&id].job == harvesting::CHEF_PROFILE_ID {
                let wins = self.game.state().harvesting.unwrap().completed;
                assert!(self.play_round(id, minimum, None, Play::QuitAtRecord) >= minimum);
                assert_eq!(get(self), 0, "a record without a win must not count");
                assert_eq!(self.game.state().harvesting.unwrap().completed, wins);
                let low = self.play_round(id, 0, None, Play::ShortChains);
                assert_eq!(self.game.state().harvesting.unwrap().completed, wins + 1);
                low
            } else {
                self.play_board(id, 0, None)
            };
            assert!(points < minimum, "expected a low-scoring win, got {points} of {minimum}");
            assert_eq!(get(self), 0, "a low-scoring win must not beat the record");
        }
        for _ in 0..total + 3 {
            let old = get(self);
            if old == total {
                if quest.id == 3_020_033 && index == 1 {
                    self.send(npc_quest_chain::select_job(quest.job.unwrap())).unwrap();
                }
                return;
            }
            let before = counts(&self.game, quest.id);
            let mut expected = before.clone();
            let start = index + usize::from(step["kind"] == "finish_minigame");
            let ingredients = quest
                .objectives
                .iter()
                .enumerate()
                .skip(start)
                .take_while(|(_, o)| o["kind"] == "gather_resource");
            let quantity = |client: &Self, o: &Value| {
                count_definition(client.game.inventory_state(), item(o).unwrap())
            };
            let stock: Vec<_> = ingredients
                .clone()
                .map(|(_, o)| quantity(self, o))
                .collect();
            let points = self.play_board(id, minimum, item(step));
            for ((i, o), previous) in ingredients.zip(stock) {
                let received = quantity(self, o) - previous;
                let required = o["quantity"].as_u64().unwrap() as u32;
                expected[i] = required.min(before[i] + received);
            }
            if step["kind"] == "finish_minigame" {
                expected[index] = old + u32::from(points >= minimum);
            }
            if step["kind"] != "collect_item" {
                assert_eq!(
                    counts(&self.game, quest.id),
                    expected,
                    "quest {} game {id}",
                    quest.id
                );
            }
        }
        assert_eq!(get(self), total, "quest {}, step {step}", quest.id);
    }
}
