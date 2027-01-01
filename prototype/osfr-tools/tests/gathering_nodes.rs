//! W171: mining and harvesting from a real node, as an ordinary player.
//!
//! A player with dev tools off clicks (26/8) a node actor in range, plays the Type8 game the
//! node starts, wins and is paid once; the node then hides and grows back (R timers). Refusals
//! (out of range, busy, hidden, forged ids, wrong job, full bag) change no state. The board is
//! the synthetic W140 one, the node content is the repository's `data/content`.

#[path = "common/content_copy.rs"]
mod content_copy;
#[path = "common/field_battle_fixture.rs"]
mod field_battle_fixture;
#[path = "support/quest_loadout.rs"]
mod quest_loadout;
#[path = "common/cooking_movie.rs"]
mod cooking_movie;
#[path = "support/json.rs"]
mod json;
#[path = "support/pickup_packets.rs"]
mod pickup_packets;
#[path = "support/quest_marker_packets.rs"]
mod quest_marker_packets;
#[path = "support/npc_visibility.rs"]
mod npc_visibility;
#[path = "support/node_content.rs"]
mod node_content;

use osfr_tools::{
    account_store::AccountRole,
    activity_portal::{MISSING_JOB_TEXT, join_error},
    character_store::CharacterState,
    game_store,
    gameplay::{Gameplay, GameplayState},
    gateway::{Gateway, GatewayOutcome},
    harvest_nodes::{GatheringNodes, NodeActor},
    harvesting::{
        self, CHEF_PROFILE_ID, FARMING_LAUNCH_MOVIE, FARMING_PRELOAD_FILE,
        lifecycle::RECONSTRUCTED_CHEF_XP_PER_WIN,
    },
    inventory::{InventoryItem, MAX_ITEMS},
    artifact_hunt, mail_sorting,
    mining::{
        self, MINER_PROFILE_ID, MINING_GAME_ID, Type8BoardSpec, Type8Goal, Type8Kind,
        Type8Output, Type8Phase, Type8Run, lifecycle::RECONSTRUCTED_MINER_XP_PER_WIN,
    },
    npc_interaction::{NpcInteractRequest, NpcInteraction},
    quest_engine::{QuestProgress, QuestStatus},
    startup_world::parse_add_npc,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

// The shipped Copper board: ten by ten on the 13 by 13 grid.
const SIDE: usize = 13;
const LEFT: usize = 2;
const TOP: usize = 1;
const PLAYABLE: usize = 10;
const BOTTOM: usize = TOP + PLAYABLE - 1;
/// Manifest-defined stand-ins that exist in the private campaign inventory.
const OUTPUTS: [i32; 4] = [2739, 879, 65834, 2436];
/// T553: the regional Harvesting games the farm plots start, with disjoint manifest-defined
/// stand-ins for their produce (the real bundle definitions are not all in the private campaign).
const REGION_OUTPUTS: [(i32, [i32; 4]); 3] = [
    (109, [2875, 2876, 2877, 2880]),
    (115, [2882, 2884, 2886, 2887]),
    (117, [2889, 1194, 1196, 3941]),
];
const VALUES: [u16; 4] = [601, 602, 603, 604];
const FILLER: i32 = 1195;
const COPPER_RECIPE: i32 = 4;
const WORLD_FORGE: [f32; 3] = [-2631.933, 0.03999766, -216.5819];
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Game {
    node: &'static str,
    json_key: &'static str,
    profile: i32,
    goals: usize,
    /// The produce definitions the game pays, in goal order.
    outputs: [i32; 4],
    /// T553: the Harvesting game a farm plot of this name starts; `None` for every other node.
    region: Option<i32>,
}

const MINING: Game = Game {
    node: "Copper Vein",
    json_key: "mining",
    profile: MINER_PROFILE_ID,
    goals: 1,
    outputs: OUTPUTS,
    region: None,
};
const HARVEST: Game = Game {
    node: "Mushrooms",
    json_key: "harvesting",
    profile: CHEF_PROFILE_ID,
    goals: 4,
    outputs: OUTPUTS,
    region: None,
};
/// T553: a Queensfields farm plot. The Lakesfield and Perry's Pastures plots are covered by
/// `each_farm_plot_starts_its_own_region_game_and_pays_its_own_produce`.
const PLOT: Game = Game {
    node: "Harvesting",
    json_key: "harvesting",
    profile: CHEF_PROFILE_ID,
    goals: 4,
    outputs: REGION_OUTPUTS[0].1,
    region: Some(REGION_OUTPUTS[0].0),
};
const GAMES: [Game; 3] = [MINING, HARVEST, PLOT];

fn board(goals: usize) -> Type8BoardSpec {
    let values = &VALUES[..goals];
    let mut shape = vec![0_i32; SIDE * SIDE];
    for dy in 0..PLAYABLE {
        for dx in 0..PLAYABLE {
            shape[(TOP + dy) * SIDE + LEFT + dx] = 1;
        }
    }
    for (slot, value) in values.iter().enumerate() {
        shape[(TOP + PLAYABLE - 1) * SIDE + LEFT + slot] = -i32::from(*value);
    }
    for x in LEFT..LEFT + PLAYABLE {
        shape[(TOP + PLAYABLE) * SIDE + x] = 4;
    }
    Type8BoardSpec {
        width: SIDE,
        height: SIDE,
        shape,
        selectable: vec![401, 402, 403, 404],
        collectable: values.to_vec(),
        tiles: [401, 402, 403, 404]
            .iter()
            .map(|value| Type8Kind {
                value: *value,
                category: 400,
                icon_id: i32::from(*value) - 400,
            })
            .chain(values.iter().map(|value| Type8Kind {
                value: *value,
                category: 600,
                icon_id: 700 + i32::from(*value),
            }))
            .collect(),
        goals: values
            .iter()
            .enumerate()
            .map(|(slot, value)| Type8Goal {
                index: slot as i32,
                value: *value,
                quota: 1,
                per_reward: 1,
                icon_id: 700 + i32::from(*value),
            })
            .collect(),
        outputs: values
            .iter()
            .enumerate()
            .map(|(slot, value)| Type8Output {
                value: *value,
                definition_id: OUTPUTS[slot],
                cluster_quantity: 1,
            })
            .collect(),
        duration_seconds: 180,
        seed: 171,
        wildcard_percent: 0,
        collectable_percent: 0,
        blocker_percent: 0,
        powerup_percent: 0,
        meter_id: 0,
        reconstructed_rules: true,
        rule_notice: "Synthetic private W171 fixture; original level tables unrecovered.".into(),
    }
}

fn manifest_path(relative: &str, variable: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative))
}

struct Fixture {
    game: Game,
    directory: PathBuf,
    reference: PathBuf,
    node: NodeActor,
    /// A second node of the same game, for the busy case.
    other: NodeActor,
}

impl Fixture {
    fn new(game: Game) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "osfr-gathering-nodes-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        content_copy::copy_tree(
            &manifest_path(
                "../../../lab/references/opening-journal-text-v2/content",
                "OSFR_TYPE8_CONTENT",
            ),
            &directory,
        );
        let mining = json!({
            "schema_version": 1, "game_id": MINING_GAME_ID, "profile_id": MINER_PROFILE_ID,
            "name_id": 7910, "description_id": 7911, "icon_id": 909, "spec": board(1),
        });
        let spec = board(4);
        let games: Vec<Value> = REGION_OUTPUTS
            .iter()
            .map(|(id, outputs)| {
                let region = harvesting::region(*id).unwrap();
                json!({
                    "game_id": id, "name_id": region.name_id,
                    "description_id": region.description_id, "icon_id": region.icon_id,
                    "selectable": spec.selectable, "tiles": spec.tiles, "goals": spec.goals,
                    "outputs": VALUES.iter().zip(outputs).map(|(value, definition_id)| json!({
                        "value": value, "definition_id": definition_id, "cluster_quantity": 1,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let harvest = json!({
            "schema_version": 1, "game_id": 111, "profile_id": CHEF_PROFILE_ID,
            "name_id": 100834, "description_id": 94150, "icon_id": 908,
            "preload_file": FARMING_PRELOAD_FILE, "launch_movie": FARMING_LAUNCH_MOVIE,
            "games": games, "spec": spec,
        });
        for (file, content) in [
            (mining::CONTENT_FILE, mining),
            (harvesting::CONTENT_FILE, harvest),
        ] {
            fs::write(directory.join(file), serde_json::to_vec(&content).unwrap()).unwrap();
        }
        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let nodes = GatheringNodes::load(&content).unwrap().unwrap();
        let named: Vec<_> = nodes
            .actors()
            .filter(|actor| actor.name == game.node)
            .collect();
        // A plot is the one of the game's own region; any other node of the name is the spare.
        let node = (*named
            .iter()
            .find(|actor| game.region.is_none() || nodes.game_id(actor.guid) == game.region)
            .expect("node content for the game"))
        .clone();
        let other = (*named
            .iter()
            .find(|actor| actor.guid != node.guid)
            .expect("two nodes"))
        .clone();
        Self {
            game,
            directory,
            reference: manifest_path(
                "../../../lab/references/rust-gateway-reference",
                "OSFR_GATEWAY_REFERENCE",
            ),
            node,
            other,
        }
    }

    /// Save state with the game's job unlocked and active (`active` false: left on the default).
    fn state(&self, active: bool, unlocked: bool) -> GameplayState {
        let mut state = Gameplay::load(&self.directory, None).unwrap().state();
        let profiles = state.profiles.as_mut().unwrap();
        if unlocked {
            profiles.unlocked.insert(self.game.profile);
        }
        if active {
            profiles.active = self.game.profile;
        }
        state
    }

    /// An ordinary player: dev tools off, role Player, standing `offset` metres east of `at`.
    fn gateway_at(&self, state: GameplayState, at: &NodeActor, offset: f32) -> Gateway {
        self.open(state, at, offset).0
    }

    /// Like `gateway_at`, with everything the server sent while logging in.
    fn open(
        &self,
        state: GameplayState,
        at: &NodeActor,
        offset: f32,
    ) -> (Gateway, Vec<GatewayOutcome>) {
        let mut character: CharacterState = Gateway::reference_state(&self.reference).unwrap();
        character.zone_id = 0;
        character.position = [at.position[0] + offset, at.position[1], at.position[2]];
        let mut gateway =
            Gateway::load_gameplay(&self.reference, character, &self.directory, Some(state))
                .unwrap();
        let sent = login(&mut gateway);
        (gateway, sent)
    }

    fn near(&self, state: GameplayState) -> Gateway {
        self.gateway_at(state, &self.node, 2.0)
    }

    /// Standing at the node, ready to click it: the usual start.
    fn ready(&self) -> Gateway {
        self.near(self.state(true, true))
    }

    /// Dev tools on, so the `realm mine` / `realm harvest` command reaches the
    /// shared developer gather path. The node route itself needs no dev tools.
    fn dev_near(&self, state: GameplayState) -> Gateway {
        let mut gateway = self.near(state);
        gateway.set_dev_tools(true);
        gateway.set_role(AccountRole::Admin);
        gateway
    }

    /// A campaign whose `harvesting.json` predates T553: no `games`, so no plot game is offered.
    fn without_plot_games(self) -> Self {
        let path = self.directory.join(harvesting::CONTENT_FILE);
        let mut content = json::read(&path);
        content.as_object_mut().unwrap().remove("games").unwrap();
        json::write_pretty(&path, &content);
        self
    }

    /// L927: the release `job_xp_curve.json` beside the content, so a win pays the job's `activity_xp`.
    fn with_activity_rates(self) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release/job_xp_curve.json");
        fs::copy(source, self.directory.join("job_xp_curve.json")).unwrap();
        self
    }

    /// The shipped boards, less their clickable powerups in this private copy: the test's bot
    /// plays chains and falls only, so pressable tiles would pile up until no chain is left (C5's
    /// spawns are proven in `minigame_rewards_gateway.rs`).
    fn with_shipped_mining(self) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content/mining.json");
        let mut content: Value = serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
        content["spec"]["powerup_percent"] = json!(0);
        content.as_object_mut().unwrap().remove("powerup_definitions");
        fs::write(
            self.directory.join(mining::CONTENT_FILE),
            serde_json::to_vec(&content).unwrap(),
        )
        .unwrap();
        self
    }

    /// L934: the shipped regions, Chugaroot Farm (113) and Thorny Tillage (119) among them.
    fn with_shipped_harvesting(self) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content/harvesting.json");
        fs::copy(source, self.directory.join(harvesting::CONTENT_FILE)).unwrap();
        self
    }

    /// L934: the release item table beside the campaign inventory, which lacks the iron, silver
    /// and gold ore and some produce the shipped boards pay.
    fn with_release_items(self) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release/item-table.json");
        fs::copy(source, self.directory.join("item-table.json")).unwrap();
        self
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn wrap(inner: &[u8]) -> Vec<u8> {
    let mut b = vec![5, 0, 1];
    b.extend((inner.len() as u32).to_le_bytes());
    b.extend(inner);
    b
}

fn inner(reply: &[u8]) -> &[u8] {
    if reply.starts_with(&[5, 0, 1]) && reply.len() >= 7 {
        let length = u32::from_le_bytes(reply[3..7].try_into().unwrap()) as usize;
        if length == reply.len() - 7 {
            return &reply[7..];
        }
    }
    reply
}

fn chat_inner(text: &str) -> Vec<u8> {
    let mut p = vec![15, 0, 1, 0, 0, 0];
    p.extend(1u64.to_le_bytes());
    p.extend(0u64.to_le_bytes());
    for _ in 0..2 {
        p.extend([0; 12]);
        p.extend(0u32.to_le_bytes());
        p.extend(0u32.to_le_bytes());
    }
    p.extend((text.len() as u32).to_le_bytes());
    p.extend(text.as_bytes());
    p.extend([0; 28]);
    p
}

fn login(gateway: &mut Gateway) -> Vec<GatewayOutcome> {
    let mut b = 1u16.to_le_bytes().to_vec();
    for (i, s) in ["local-private-test", "1.910.1.530630", ""]
        .iter()
        .enumerate()
    {
        b.extend((s.len() as u32).to_le_bytes());
        b.extend(s.as_bytes());
        if i == 0 {
            b.extend(1u64.to_le_bytes());
        }
    }
    vec![
        gateway.handle_at(&b, 0).unwrap(),
        send(gateway, &13u16.to_le_bytes(), 1_000),
        send(gateway, &10u16.to_le_bytes(), 1_000),
    ]
}

fn send(gateway: &mut Gateway, packet: &[u8], now_ms: u64) -> GatewayOutcome {
    gateway
        .handle_at(&wrap(packet), now_ms)
        .expect("gateway frame")
}

fn tick(gateway: &mut Gateway, now_ms: u64) -> GatewayOutcome {
    gateway.tick_at(now_ms).expect("tick")
}

/// The client's click on an actor: 26/8 with the target guid.
fn click(gateway: &mut Gateway, guid: u64, now_ms: u64) -> GatewayOutcome {
    let request = NpcInteractRequest {
        target: guid,
        trailing_flag: false,
    };
    send(gateway, &request.encode(), now_ms)
}

/// The client's movement sender `sub_934A20` fills the opcode-125 object and
/// serializer `sub_912A80` writes it as u16 125, the u64 guid, position and
/// direction (six f32), then the state and unknown bytes.
fn move_pose(gateway: &mut Gateway, position: [f32; 3], now_ms: u64) -> GatewayOutcome {
    let mut body = 125u16.to_le_bytes().to_vec();
    body.extend(1u64.to_le_bytes());
    for value in position.into_iter().chain([0.0, 0.0, 1.0]) {
        body.extend(value.to_le_bytes());
    }
    body.extend([0, 0]);
    send(gateway, &body, now_ms)
}

/// Client `RequestRecipeStart 0x00c23970` builds the request via constructor
/// `0x00c14b30`; serializer `0x00c21290` calls header writer `0x0090ac70`:
/// family 26, sub 24, then one i32 recipe id.
fn book_start(gateway: &mut Gateway, recipe: i32, now_ms: u64) -> GatewayOutcome {
    let mut body = vec![26, 0, 24, 0];
    body.extend(recipe.to_le_bytes());
    send(gateway, &body, now_ms)
}

fn frame(sub: u8, instance: i32, game: i32) -> Vec<u8> {
    let mut b = 39_u16.to_le_bytes().to_vec();
    b.push(sub);
    for n in [instance, -1, game] {
        b.extend(n.to_le_bytes());
    }
    b
}

fn payload(instance: i32, text: &str) -> Vec<u8> {
    let mut b = frame(14, instance, -1);
    b.extend(((text.len() + 1) as i32).to_le_bytes());
    b.extend(text.as_bytes());
    b.push(0);
    b
}

const CLOSE: [u8; 4] = [26, 0, 42, 0];

fn gameplay_json(gateway: &Gateway) -> Value {
    serde_json::to_value(gateway.snapshot().gameplay.unwrap()).unwrap()
}

fn active(gateway: &Gateway, game: Game) -> Option<i64> {
    gameplay_json(gateway)[game.json_key]["active"]["instance_id"].as_i64()
}

fn wall_ms(gateway: &Gateway, game: Game) -> u64 {
    gameplay_json(gateway)[game.json_key]["active"]["wall_ms"]
        .as_u64()
        .unwrap()
}

fn count(gateway: &Gateway, definition: i32) -> u32 {
    gateway
        .snapshot()
        .gameplay
        .unwrap()
        .inventory
        .items
        .iter()
        .filter(|item| item.definition_id == definition && item.rental.is_none())
        .map(|item| item.count)
        .sum()
}

fn ore(gateway: &Gateway, game: Game) -> Vec<u32> {
    game.outputs[..game.goals]
        .iter()
        .map(|d| count(gateway, *d))
        .collect()
}

fn xp(gateway: &Gateway, game: Game) -> u64 {
    gameplay_json(gateway)["profiles"]["experience"][game.profile.to_string()]
        .as_u64()
        .unwrap_or(0)
}

fn profile_xp(gateway: &Gateway, profile: i32) -> u64 {
    gameplay_json(gateway)["profiles"]["experience"][profile.to_string()]
        .as_u64()
        .unwrap_or(0)
}

fn coins(gateway: &Gateway) -> i64 {
    gameplay_json(gateway)["inventory"]["coins"]
        .as_i64()
        .unwrap()
}

/// Play the offered run to the win request and take the payout.
fn win(gateway: &mut Gateway, game: Game, id: i32, base_ms: u64) {
    for (step, packet) in [
        frame(5, id, -1),
        payload(id, "OnConnectMsg"),
        payload(id, "OnStartGameMsg"),
        payload(id, "OnStartLevelMsg"),
    ]
    .iter()
    .enumerate()
    {
        send(gateway, packet, base_ms + 100 * step as u64);
    }
    for slot in 0..game.goals {
        let text = format!("OnLevelEventMsg\t50\t{}\t{}", LEFT + slot, BOTTOM);
        send(gateway, &payload(id, &text), base_ms + 600 + slot as u64);
    }
    send(gateway, &payload(id, "OnNextLevelMsg"), base_ms + 700);
}

/// The next level of a run `win` has just finished one level of.
fn win_next_level(gateway: &mut Gateway, game: Game, id: i32, base_ms: u64) -> GatewayOutcome {
    send(gateway, &payload(id, "OnStartLevelMsg"), base_ms);
    for slot in 0..game.goals {
        let text = format!("OnLevelEventMsg\t50\t{}\t{}", LEFT + slot, BOTTOM);
        send(gateway, &payload(id, &text), base_ms + 600 + slot as u64);
    }
    send(gateway, &payload(id, "OnNextLevelMsg"), base_ms + 700)
}

fn mining_run(gateway: &Gateway) -> Type8Run {
    gateway
        .snapshot()
        .gameplay
        .unwrap()
        .mining
        .unwrap()
        .active
        .unwrap()
}

fn extend_chain(run: &Type8Run, value: u16, path: &mut Vec<(usize, usize)>) -> bool {
    if path.len() == 3 {
        return true;
    }
    let (x, y) = *path.last().unwrap();
    for (next_x, next_y) in [
        (x.checked_sub(1), Some(y)),
        (Some(x + 1), Some(y)),
        (Some(x), y.checked_sub(1)),
        (Some(x), Some(y + 1)),
    ] {
        let (Some(next_x), Some(next_y)) = (next_x, next_y) else {
            continue;
        };
        let at = (next_x, next_y);
        let index = next_y * SIDE + next_x;
        if index >= run.board.len()
            || !(run.board[index] == value || run.board[index] == 200)
            || !run.idle[index]
            || path.contains(&at)
        {
            continue;
        }
        path.push(at);
        if extend_chain(run, value, path) {
            return true;
        }
        path.pop();
    }
    false
}

fn chain_from(run: &Type8Run, start: (usize, usize)) -> Option<Vec<(usize, usize)>> {
    let value = run.board[start.1 * SIDE + start.0];
    if !run.idle[start.1 * SIDE + start.0] {
        return None;
    }
    // A wildcard takes the colour of what follows, as the player's chain does.
    let colours = match value {
        200 => 400..500,
        400..500 => value..value + 1,
        _ => return None,
    };
    colours.into_iter().find_map(|colour| {
        let mut path = vec![start];
        extend_chain(run, colour, &mut path).then_some(path)
    })
}

fn mining_chain(run: &Type8Run) -> Vec<(usize, usize)> {
    let width = SIDE;
    for y in 0..SIDE {
        for x in 0..SIDE {
            if !matches!(run.board[y * width + x], 600..800) {
                continue;
            }
            for below in (y + 1)..SIDE {
                if let Some(path) = chain_from(run, (x, below)) {
                    return path;
                }
            }
        }
    }
    for y in 0..SIDE {
        for x in 0..SIDE {
            if let Some(path) = chain_from(run, (x, y)) {
                return path;
            }
        }
    }
    panic!(
        "shipped Mining18 board has no idle three-tile chain: {:?}",
        run.board
    );
}

/// Play the shipped Mining18 board through ordinary match/fall messages. The
/// board is read only to choose legal client moves; the server still owns the
/// quotas, drops and payout.
fn finish_shipped_mining(gateway: &mut Gateway, id: i32, base_ms: u64) -> u64 {
    let [primary, _] = osfr_tools::minigame::goal_done_packets(1);
    for step in 0..6000 {
        let run = mining_run(gateway);
        if run.phase == Type8Phase::LevelComplete {
            return base_ms + step * 2;
        }
        let idle: Vec<(usize, usize)> = run
            .idle
            .iter()
            .enumerate()
            .filter(|(_, idle)| !**idle)
            .map(|(index, _)| (index % SIDE, index / SIDE))
            .collect();
        if !idle.is_empty() {
            let list = idle
                .iter()
                .flat_map(|(x, y)| [x.to_string(), y.to_string()])
                .collect::<Vec<_>>()
                .join(",");
            send(
                gateway,
                &payload(id, &format!("OnIdleMsg\t{list}")),
                base_ms + step * 2,
            );
            continue;
        }
        // A shaped board's columns end on different rows, each above its own dropzone.
        let foot = |x: usize| (0..SIDE - 1).find(|y| run.board[(y + 1) * SIDE + x] == 100);
        let falling = (0..SIDE).find_map(|x| {
            let y = foot(x)?;
            matches!(run.board[y * SIDE + x], 600..800).then_some((x, y))
        });
        if let Some((x, y)) = falling {
            let now = base_ms + step * 2;
            let fall = send(gateway, &payload(id, &format!("OnLevelEventMsg\t50\t{x}\t{y}")), now);
            // Numbered ore boards keep playing after the primary goal lights up.
            if inners(&fall).contains(&primary.as_slice()) {
                let run = mining_run(gateway);
                assert_eq!(run.phase, Type8Phase::Playing);
                let end = now + u64::from(run.remaining_ms);
                tick(gateway, end);
                return end;
            }
            continue;
        }
        let chain = mining_chain(&run);
        let list = chain
            .iter()
            .flat_map(|(x, y)| [x.to_string(), y.to_string()])
            .collect::<Vec<_>>()
            .join(",");
        send(
            gateway,
            &payload(id, &format!("OnChainMsg\t{list}")),
            base_ms + step * 2,
        );
    }
    let run = mining_run(gateway);
    panic!(
        "shipped Mining18 board did not complete its quotas: phase={:?} collected={:?} board={:?}",
        run.phase, run.collected, run.board
    );
}

#[test]
fn shipped_mining_board_pays_ore_and_xp_once_through_the_node() {
    let fixture = Fixture::new(MINING).with_shipped_mining();
    let mut gateway = fixture.ready();
    tick(&mut gateway, 1_500);
    click(&mut gateway, fixture.node.guid, 2_000);
    let id = active(&gateway, MINING).expect("shipped Mining18 run offered") as i32;

    for (step, packet) in [
        frame(5, id, -1),
        payload(id, "OnConnectMsg"),
        payload(id, "OnStartGameMsg"),
        payload(id, "OnStartLevelMsg"),
    ]
    .iter()
    .enumerate()
    {
        send(&mut gateway, packet, 2_100 + 20 * step as u64);
    }
    finish_shipped_mining(&mut gateway, id, 2_200);
    assert_eq!(mining_run(&gateway).phase, Type8Phase::LevelComplete);
    assert_eq!(count(&gateway, 2739), 0);
    assert_eq!(xp(&gateway, MINING), 0);

    send(&mut gateway, &payload(id, "OnNextLevelMsg"), 5_000);
    assert_eq!(mining_run(&gateway).phase, Type8Phase::Won);
    // Six 601 drops and six 602 drops, and a tile that falls past a met quota still pays.
    assert!(count(&gateway, 2739) >= 12);
    assert_eq!(xp(&gateway, MINING), 25, "(R) Miner XP per win");
    let paid = gateway.snapshot();

    let replay = send(&mut gateway, &payload(id, "OnNextLevelMsg"), 5_100);
    assert!(replay.replies.is_empty());
    assert_eq!(gateway.snapshot(), paid, "a replayed win paid again");
}

/// P-quest-games: a Dartmoor rich copper vein (`mining_nodes.json` pool `dartmoor-rich-copper`)
/// starts Rich Copper Mining, MiniGameData 92, whose board pays copper ore and malachite.
const RICH_COPPER: Game = Game {
    node: "Copper Vein",
    json_key: "mining",
    profile: MINER_PROFILE_ID,
    goals: 2,
    outputs: [2739, 2746, 0, 0],
    region: Some(92),
};

#[test]
fn a_rich_copper_vein_starts_rich_copper_mining_and_pays_copper_and_malachite() {
    let fixture = Fixture::new(RICH_COPPER)
        .with_shipped_mining()
        .with_release_items();
    let mut gateway = fixture.ready();
    tick(&mut gateway, 1_500);
    let started = click(&mut gateway, fixture.node.guid, 2_000);
    assert_eq!(
        started_game(&started),
        (92, 16226, 7911),
        "the vein's own row: Rich Copper Mining, the mining description"
    );
    let id = active(&gateway, RICH_COPPER).expect("Rich Copper Mining offered") as i32;
    for (step, packet) in [
        frame(5, id, -1),
        payload(id, "OnConnectMsg"),
        payload(id, "OnStartGameMsg"),
        payload(id, "OnStartLevelMsg"),
    ]
    .iter()
    .enumerate()
    {
        send(&mut gateway, packet, 2_100 + 20 * step as u64);
    }
    let end = finish_shipped_mining(&mut gateway, id, 2_200);
    assert_eq!(mining_run(&gateway).phase, Type8Phase::LevelComplete);
    assert_eq!(count(&gateway, 2739), 0, "nothing before the win request");

    send(&mut gateway, &payload(id, "OnNextLevelMsg"), end + 100);
    assert_eq!(mining_run(&gateway).phase, Type8Phase::Won);
    assert!(
        count(&gateway, 2739) >= 16,
        "the rich copper quota, 16 ore (client 92849), is paid as copper ore"
    );
    assert!(
        count(&gateway, 2746) >= 1,
        "the malachite that fell with the ore (bonus tile 709) is paid as Malachite"
    );
    assert_eq!(
        xp(&gateway, RICH_COPPER),
        u64::from(RECONSTRUCTED_MINER_XP_PER_WIN),
        "(R) Miner XP per win"
    );
}

/// The Dartmoor rich tin vein (Rich Tin Mining 94, Miner rank 5) and a Snorg's camp rich gold
/// vein (Rich Gold Mining 100, rank 17).
const RICH_TIN: Game = Game {
    node: "Tin Vein",
    outputs: [2740, 2745, 0, 0],
    region: Some(94),
    ..RICH_COPPER
};
const RICH_GOLD: Game = Game {
    node: "Gold Vein",
    outputs: [2743, 2744, 0, 0],
    region: Some(100),
    ..RICH_COPPER
};

/// P-quest-games: the rich veins have no Games window row, so the node click is their one rank
/// gate. A Miner at the starting rank is refused at the rich tin (rank 5) and rich gold (rank 17)
/// veins with the Games window's own line, and nothing starts or changes.
#[test]
fn a_low_rank_miner_is_refused_at_the_rich_tin_and_gold_veins() {
    for game in [RICH_TIN, RICH_GOLD] {
        let fixture = Fixture::new(game).with_shipped_mining().with_release_items();
        let mut gateway = fixture.ready();
        tick(&mut gateway, 1_500);
        assert!(
            mining::rank_floor(game.region.unwrap()) > 1,
            "{} asks a rank the fresh Miner lacks",
            game.node
        );
        let before = gateway.snapshot();
        let refused = click(&mut gateway, fixture.node.guid, 2_000);
        assert_eq!(
            chat_text(&refused).trim_end(),
            "Your Miner rank is too low for that game.",
            "{} refusal",
            game.node
        );
        assert!(!refused.gameplay_changed, "{} refusal saved", game.node);
        assert_eq!(gateway.snapshot(), before, "{} refusal changed state", game.node);
        assert!(active(&gateway, game).is_none(), "{} started a run", game.node);
        assert_eq!(ore(&gateway, game), vec![0, 0], "{} paid", game.node);
    }
}

/// P-quest-games: a vein may name any ore row, but a campaign whose `mining.json` does not offer
/// the row refuses the click (the synthetic board offers only game 18), and nothing changes.
#[test]
fn a_rich_vein_whose_row_the_campaign_does_not_offer_is_refused_at_the_click() {
    let fixture = Fixture::new(RICH_COPPER);
    let mut gateway = fixture.ready();
    tick(&mut gateway, 1_500);
    let before = gateway.snapshot();
    let refused = click(&mut gateway, fixture.node.guid, 2_000);
    assert_eq!(
        chat_text(&refused).trim_end(),
        "Gathering is not available in this campaign."
    );
    assert!(!refused.gameplay_changed, "the refusal saved");
    assert_eq!(gateway.snapshot(), before);
    assert!(active(&gateway, RICH_COPPER).is_none());
}

/// The packets in `outcome` as inner family/sub pairs plus the raw bytes.
fn inners(outcome: &GatewayOutcome) -> Vec<&[u8]> {
    outcome.replies.iter().map(|r| inner(r)).collect()
}

fn has_guid(packet: &[u8], guid: u64) -> bool {
    let bytes = guid.to_le_bytes();
    packet.windows(8).any(|w| w == bytes)
}

fn added(outcome: &GatewayOutcome, guid: u64) -> bool {
    inners(outcome)
        .iter()
        .any(|p| p.starts_with(&[35, 0, 2, 0]) && has_guid(p, guid))
}

fn removed(outcome: &GatewayOutcome, guid: u64) -> bool {
    inners(outcome)
        .iter()
        .any(|p| p.starts_with(&[35, 0, 3, 0]) && has_guid(p, guid))
}

fn said(outcome: &GatewayOutcome, needle: &str) -> bool {
    inners(outcome)
        .iter()
        .any(|p| String::from_utf8_lossy(p).contains(needle))
}

/// The exact `chat::system` lines in `outcome`, one per line.
fn chat_text(outcome: &GatewayOutcome) -> String {
    let mut text = String::new();
    for packet in inners(outcome) {
        if packet.starts_with(&[15, 0, 3, 0]) && packet.len() >= 8 {
            let length = u32::from_le_bytes(packet[4..8].try_into().unwrap()) as usize;
            text.push_str(std::str::from_utf8(&packet[8..8 + length]).unwrap());
            text.push('\n');
        }
    }
    text
}

fn fill_inventory(state: &mut GameplayState, records: usize) {
    let items = &mut state.inventory.items;
    let mut next = items.iter().map(|item| item.id).max().unwrap_or(0) + 1;
    while items.len() < records {
        items.push(osfr_tools::inventory::InventoryItem {
            id: next,
            definition_id: FILLER,
            tint: 0,
            count: 1,
            consumed_count: 0,
            stored_count: 0,
            last_cast_time: i64::from(i32::MAX),
            rental: None,
            ability_count: 0,
            activate_enabled: false,
        });
        next += 1;
    }
    state.inventory.next_instance_id = Some(i64::from(next));
}

fn stock_copper_recipe(state: &mut GameplayState) {
    let items = &mut state.inventory.items;
    let mut next = items.iter().map(|item| item.id).max().unwrap_or(0) + 1;
    for (definition_id, count) in [(2739, 5), (879, 3)] {
        items.push(InventoryItem {
            definition_id,
            tint: 0,
            id: next,
            count,
            consumed_count: 0,
            stored_count: 0,
            last_cast_time: 0,
            rental: None,
            ability_count: 0,
            activate_enabled: true,
        });
        next += 1;
    }
    state.inventory.next_instance_id = Some(i64::from(next));
}

#[test]
fn an_ordinary_player_gathers_from_a_node_is_paid_once_and_the_node_grows_back() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let mut gateway = fixture.ready();
        let guid = fixture.node.guid;

        // The node is drawn for this player and dev tools are off.
        tick(&mut gateway, 1_500);
        let started = click(&mut gateway, guid, 2_000);
        let id =
            active(&gateway, game).unwrap_or_else(|| panic!("{} run offered", game.node)) as i32;
        assert!(!inners(&started).is_empty(), "{}", game.node);
        assert_eq!(ore(&gateway, game), vec![0; game.goals]);
        let coins_before = coins(&gateway);

        win(&mut gateway, game, id, 2_100);
        assert_eq!(
            ore(&gateway, game),
            vec![1; game.goals],
            "{} paid",
            game.node
        );
        let reward_xp = match game.profile {
            MINER_PROFILE_ID => RECONSTRUCTED_MINER_XP_PER_WIN,
            CHEF_PROFILE_ID => RECONSTRUCTED_CHEF_XP_PER_WIN,
            _ => unreachable!(),
        };
        assert_eq!(
            xp(&gateway, game),
            u64::from(reward_xp),
            "{} (R) XP",
            game.node
        );
        let other = if game.profile == MINER_PROFILE_ID {
            CHEF_PROFILE_ID
        } else {
            MINER_PROFILE_ID
        };
        assert_eq!(profile_xp(&gateway, other), 0, "{} other job XP", game.node);
        assert_eq!(coins(&gateway), coins_before, "{} coins", game.node);

        // The node stays until the results close, then hides.
        let waiting = tick(&mut gateway, 3_000);
        assert!(!removed(&waiting, guid), "{}", game.node);
        send(&mut gateway, &CLOSE, 3_100);
        assert!(active(&gateway, game).is_none());
        // A queued client click can beat the first idle tick that hides the node.
        let replay = click(&mut gateway, guid, 3_101);
        assert!(said(&replay, "already been gathered"), "{}", game.node);
        assert!(active(&gateway, game).is_none());
        let gone = tick(&mut gateway, 3_200);
        assert!(removed(&gone, guid), "{} hides", game.node);

        // A paid node cannot be gathered again until it returns; the click changes nothing.
        let before = gateway.snapshot();
        let refused = click(&mut gateway, guid, 4_000);
        assert!(said(&refused, "already been gathered"), "{}", game.node);
        assert_eq!(gateway.snapshot(), before);
        assert_eq!(ore(&gateway, game), vec![1; game.goals]);

        // Not back before its time (60 s from the hide), back after it.
        assert!(!added(&tick(&mut gateway, 63_000), guid));
        let back = tick(&mut gateway, 63_300);
        assert!(added(&back, guid), "{} returns", game.node);
        click(&mut gateway, guid, 63_400);
        let second = active(&gateway, game).unwrap() as i32;
        assert_eq!(second, id + 1, "{} fresh instance", game.node);
        win(&mut gateway, game, second, 63_500);
        assert_eq!(ore(&gateway, game), vec![2; game.goals]);
        assert_eq!(xp(&gateway, game), u64::from(reward_xp) * 2);
        assert_eq!(profile_xp(&gateway, other), 0);
        assert_eq!(coins(&gateway), coins_before);
    }
}

#[test]
fn a_player_standing_at_a_node_is_sent_its_actor_and_not_a_far_ones() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let (_, sent) = fixture.open(fixture.state(true, true), &fixture.node, 2.0);
        let drawn = |guid| sent.iter().any(|outcome| added(outcome, guid));
        assert!(drawn(fixture.node.guid), "{} drawn at login", game.node);
        let (_, sent) = fixture.open(fixture.state(true, true), &fixture.node, 900.0);
        let drawn = |guid| sent.iter().any(|outcome| added(outcome, guid));
        assert!(
            !drawn(fixture.node.guid),
            "{} not drawn from afar",
            game.node
        );
    }
}

/// T553: a farm plot's AddNpc carries its terrain object id and does not replace the terrain
/// (client `00968c80` then adopts the terrain's own plot, so it draws once); every other node
/// sends no terrain id.
#[test]
fn a_farm_plot_binds_to_its_terrain_object_and_other_nodes_do_not() {
    let file = json::read(&node_content::content_dir().join("harvest_nodes.json"));
    for game in GAMES {
        let fixture = Fixture::new(game);
        let (_, sent) = fixture.open(fixture.state(true, true), &fixture.node, 2.0);
        let guid = fixture.node.guid;
        let spawn = sent
            .iter()
            .flat_map(inners)
            .filter(|p| p.starts_with(&[35, 0, 2, 0]) && has_guid(p, guid))
            .filter_map(|p| parse_add_npc(p).ok())
            .find(|spawn| spawn.actor_id == guid)
            .expect("the node's AddNpc");
        let row = file["spawns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == guid & 0xffff_ffff);
        let expected = row
            .and_then(|row| row["terrain_object_id"].as_i64())
            .unwrap_or(0);
        assert_eq!(
            i64::from(spawn.terrain_object_id),
            expected,
            "{}",
            game.node
        );
        assert_eq!(spawn.replace_terrain_object, 0, "{}", game.node);
        assert_eq!(expected != 0, game.region.is_some(), "{}", game.node);
    }
}

#[test]
fn quit_and_reconnect_before_a_win_pay_nothing_and_the_node_stays() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let mut gateway = fixture.ready();
        let guid = fixture.node.guid;
        click(&mut gateway, guid, 2_000);
        let id = active(&gateway, game).unwrap() as i32;
        send(&mut gateway, &frame(6, id, -1), 2_100); // Quit
        assert!(active(&gateway, game).is_none());
        assert_eq!(ore(&gateway, game), vec![0; game.goals]);
        assert_eq!(xp(&gateway, game), 0);
        assert!(
            !removed(&tick(&mut gateway, 2_200), guid),
            "{} stays",
            game.node
        );

        // The same node starts a fresh run at once; a reconnect mid-run forfeits it.
        click(&mut gateway, guid, 2_300);
        assert_eq!(active(&gateway, game), Some(i64::from(id) + 1));
        let snapshot = gateway.snapshot();
        let path = fixture.directory.join("w171-save.json");
        game_store::save(&path, &snapshot).unwrap();
        let loaded = game_store::load_or_create(&path, snapshot.character.clone()).unwrap();
        let mut again = fixture.gateway_at(loaded.gameplay.unwrap(), &fixture.node, 2.0);
        assert!(active(&again, game).is_none(), "{} forfeited", game.node);
        assert_eq!(ore(&again, game), vec![0; game.goals]);
        click(&mut again, guid, 2_000);
        assert!(active(&again, game).is_some(), "{} node intact", game.node);
    }
}

#[test]
fn refusals_leave_no_trace() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let guid = fixture.node.guid;

        // Out of range (a 40 m walk away).
        let mut far = fixture.gateway_at(fixture.state(true, true), &fixture.node, 40.0);
        let before = far.snapshot();
        let out = click(&mut far, guid, 2_000);
        assert!(said(&out, "closer"), "{}", game.node);
        assert_eq!(far.snapshot(), before);

        // Job not unlocked. L936: an unlocked job that is not the active one is no refusal any
        // more (the click switches into it): see `unlocked_but_inactive_job_switches_on_a_node_*`.
        let mut none = fixture.near(fixture.state(false, false));
        let before = none.snapshot();
        assert!(said(&click(&mut none, guid, 2_000), "You need to be a"));
        assert_eq!(none.snapshot(), before);

        // Busy: a run is under way, so a second node (even in range) and a repeat click do nothing.
        let mut gateway = fixture.ready();
        click(&mut gateway, guid, 2_000);
        let id = active(&gateway, game).unwrap();
        let before = gateway.snapshot();
        for target in [guid, fixture.other.guid] {
            let out = click(&mut gateway, target, 2_100);
            assert!(said(&out, "Finish what"), "{}", game.node);
            assert_eq!(gateway.snapshot(), before);
        }
        assert_eq!(active(&gateway, game), Some(id));

        // Forged ids: other tags, other spawn ids, zero, max, a neighbouring bit. Nothing starts.
        let mut gateway = fixture.ready();
        let before = gateway.snapshot();
        for forged in [
            0,
            u64::MAX,
            guid ^ (1 << 40),
            guid ^ (1 << 63),
            guid + 1_000_000,
            (guid & !0xffff_ffff) | 0xffff_fff0,
        ] {
            click(&mut gateway, forged, 2_000);
            assert_eq!(
                gateway.snapshot(),
                before,
                "{} forged {forged:#x}",
                game.node
            );
        }
        // Malformed requests on a real node id: dropped (or refused) with no state change.
        let mut bad = NpcInteractRequest {
            target: guid,
            trailing_flag: false,
        }
        .encode();
        bad[12] = 2;
        for packet in [
            bad.clone(),
            bad[..12].to_vec(),
            [bad.clone(), vec![0]].concat(),
        ] {
            let _ = gateway.handle_at(&wrap(&packet), 2_100);
            assert_eq!(gateway.snapshot(), before, "{} malformed", game.node);
        }

        // The ordinary route does not open the developer commands.
        let before = gateway.snapshot();
        let command = if game.json_key == "mining" {
            "realm mine"
        } else {
            "realm harvest"
        };
        send(&mut gateway, &chat_inner(command), 2_200);
        assert_eq!(gateway.snapshot(), before, "{} dev command", game.node);
        assert!(active(&gateway, game).is_none());
    }
}

#[test]
fn a_full_bag_refuses_the_start_instead_of_stranding_the_win() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let mut state = fixture.state(true, true);
        fill_inventory(&mut state, MAX_ITEMS);
        let mut gateway = fixture.near(state);
        let before = gateway.snapshot();
        let before_bytes = serde_json::to_vec(&before).unwrap();
        let out = click(&mut gateway, fixture.node.guid, 2_000);
        assert_eq!(
            chat_text(&out).trim_end(),
            "Your bag is full. Make room before gathering.",
            "{}",
            game.node
        );
        assert_eq!(gateway.snapshot(), before);
        assert_eq!(
            serde_json::to_vec(&gateway.snapshot()).unwrap(),
            before_bytes,
            "{}: the full-bag refusal changed the save bytes",
            game.node
        );
        assert!(active(&gateway, game).is_none());
    }
}

#[test]
fn begin_gather_stamps_the_clock_only_after_begin() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let mut gateway = fixture.ready();
        let guid = fixture.node.guid;

        tick(&mut gateway, 1_500);
        click(&mut gateway, guid, 2_000);
        assert!(active(&gateway, game).is_some(), "{}", game.node);
        assert_eq!(
            wall_ms(&gateway, game),
            0,
            "{}: a start must not tick the run",
            game.node
        );

        // The 250 ms movie step is due only because begin_gather stamped the
        // shared clock after the engine accepted the run.
        tick(&mut gateway, 2_100);
        assert_eq!(
            wall_ms(&gateway, game),
            0,
            "{}: a not-due tick advanced the run",
            game.node
        );
        tick(&mut gateway, 2_250);
        assert_eq!(
            wall_ms(&gateway, game),
            250,
            "{}: the due tick did not run",
            game.node
        );
    }
}

/// L936 (client 76669, "you'll automatically switch into the necessary Job"): a node click from an
/// unlocked-but-inactive job switches into the node's job and starts the run; the developer
/// command keeps its own "Switch to the X job" refusal.
#[test]
fn unlocked_but_inactive_job_switches_on_a_node_click_and_the_dev_command_refuses() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let guid = fixture.node.guid;
        let (word, noun) = if game.json_key == "mining" {
            ("Miner", "mining")
        } else {
            ("Chef", "harvesting")
        };

        // The node click switches into the job (38/21 activation) and starts the run.
        let mut gateway = fixture.near(fixture.state(false, true));
        assert_ne!(
            gateway.gameplay().unwrap().active_profile(),
            Some(game.profile),
            "{}",
            game.node
        );
        let node = click(&mut gateway, guid, 2_000);
        assert!(node.gameplay_changed, "{}", game.node);
        assert_eq!(
            gateway.gameplay().unwrap().active_profile(),
            Some(game.profile),
            "{}",
            game.node
        );
        assert!(
            inners(&node).iter().any(|p| p.starts_with(&[38, 0, 21, 0])),
            "{}: the job switch sends an activation",
            game.node
        );
        let at = |head: &[u8]| inners(&node).iter().position(|p| p.starts_with(head)).unwrap();
        assert!(
            at(&[39, 0, 16]) < at(&[38, 0, 21, 0]),
            "{}: the offer goes first, or the start screen waits and may never draw",
            game.node
        );
        assert!(!said(&node, "Switch to the"), "{}", chat_text(&node));
        assert!(active(&gateway, game).is_some(), "{}", game.node);
        assert_eq!(
            gameplay_json(&gateway)["profiles"]["active"],
            game.profile,
            "{}: the save records the new job",
            game.node
        );

        // The developer command names the same job and its own test.
        let mut gateway = fixture.dev_near(fixture.state(false, true));
        let before = gateway.snapshot();
        let command = if game.json_key == "mining" {
            "realm mine"
        } else {
            "realm harvest"
        };
        let dev = send(&mut gateway, &chat_inner(command), 2_000);
        assert_eq!(
            chat_text(&dev).trim_end(),
            format!("Switch to the {word} job before starting the {noun} test."),
            "{}",
            game.node
        );
        assert_eq!(gateway.snapshot(), before);
        assert!(active(&gateway, game).is_none());
    }
}

/// L936: the developer command stays refused for a missing or inactive job and changes nothing;
/// a node click is refused (and changes nothing) only without the job unlocked. With the job
/// unlocked but inactive it switches into the job and starts the run instead.
#[test]
fn a_refused_developer_gather_and_a_jobless_node_click_change_nothing() {
    for game in GAMES {
        let fixture = Fixture::new(game);
        let guid = fixture.node.guid;
        let command = if game.json_key == "mining" {
            "realm mine"
        } else {
            "realm harvest"
        };

        for unlocked in [false, true] {
            let mut gateway = fixture.dev_near(fixture.state(false, unlocked));
            let before = gateway.snapshot();
            let before_bytes = serde_json::to_vec(&before).unwrap();

            // The developer command is refused by the same eligibility and changes nothing,
            // including the save bytes.
            let refused = send(&mut gateway, &chat_inner(command), 2_000);
            assert!(
                !refused.gameplay_changed,
                "{}: command refusal saved",
                game.node
            );
            assert_eq!(gateway.snapshot(), before, "{}: command refusal", game.node);
            assert_eq!(
                serde_json::to_vec(&gateway.snapshot()).unwrap(),
                before_bytes,
                "{}: command refusal bytes",
                game.node
            );
            assert!(active(&gateway, game).is_none(), "{}", game.node);

            if unlocked {
                // L936: an unlocked job is admitted and switched into, not refused.
                let started = click(&mut gateway, guid, 2_100);
                assert!(started.gameplay_changed, "{}: switch saved", game.node);
                assert_eq!(
                    gateway.gameplay().unwrap().active_profile(),
                    Some(game.profile),
                    "{}",
                    game.node
                );
                assert!(active(&gateway, game).is_some(), "{}", game.node);
                continue;
            }

            // A node click without the job unlocked changes nothing, including the save bytes.
            let refused = click(&mut gateway, guid, 2_100);
            assert!(
                !refused.gameplay_changed,
                "{}: node refusal saved",
                game.node
            );
            assert_eq!(gateway.snapshot(), before, "{}: node refusal", game.node);
            assert_eq!(
                serde_json::to_vec(&gateway.snapshot()).unwrap(),
                before_bytes,
                "{}: node refusal bytes",
                game.node
            );
            assert!(active(&gateway, game).is_none(), "{}", game.node);
        }
    }
}

#[test]
fn an_unclosed_mining_run_refuses_recipe_start_without_a_save() {
    let fixture = Fixture::new(MINING);
    let mut state = fixture.state(true, true);
    stock_copper_recipe(&mut state);
    let mut gateway = fixture.gateway_at(state, &fixture.node, 2.0);

    click(&mut gateway, fixture.node.guid, 2_000);
    assert!(active(&gateway, MINING).is_some());

    let near_node = [
        fixture.node.position[0] + 1.0,
        fixture.node.position[1],
        fixture.node.position[2],
    ];
    move_pose(&mut gateway, near_node, 2_100);
    move_pose(&mut gateway, WORLD_FORGE, 600_000);
    assert_eq!(gateway.snapshot().character.position, WORLD_FORGE);

    let before = gateway.snapshot();
    let refused = book_start(&mut gateway, COPPER_RECIPE, 600_100);
    assert!(said(&refused, "Finish what"));
    assert!(!refused.state_changed, "refusal must not request a save");
    assert!(
        !refused.gameplay_changed,
        "refusal must not persist gameplay"
    );
    assert_eq!(gateway.snapshot(), before);
    assert!(active(&gateway, MINING).is_some());
}

#[test]
fn patch_plants_pay_one_sample_without_starting_a_chef_game() {
    let (dir, base) = shipped_world();
    for (target, sample) in [
        (100_000_004_145, 38_734),
        (100_000_095_500, 38_735),
        (100_000_095_510, 38_736),
    ] {
        let mut game = base.clone();
        let who = CharacterState {
            guid: 1,
            zone_id: 0,
            position: game.npc_table().unwrap().actor_position(target).unwrap(),
            rotation: [1.0, 0.0, 0.0],
        };
        game.initialize_world(&who, 1_000).unwrap();
        let samples = |g: &Gameplay| g.inventory_state().items.iter()
            .filter(|row| row.definition_id == sample).map(|row| row.spendable()).sum::<u32>();
        let before = samples(&game);
        let request = NpcInteractRequest { target, trailing_flag: false }.encode();
        let picked = game.handle_in_world(&request, &who, 2_100).unwrap();
        assert!(picked.changed && pickup_packets::said(&picked.replies, "You gathered"));
        assert!(!picked.replies.iter().any(|packet| packet.starts_with(&[39, 0, 16])));
        assert_eq!(samples(&game), before + 1);
        let spent = game.handle_in_world(&request, &who, 2_101).unwrap();
        assert!(!spent.changed && pickup_packets::said(&spent.replies, "grow back soon"));
        assert!(!spent.replies.iter().any(|p| p.starts_with(&[50, 0, 1, 1])));
        assert_eq!(samples(&game), before + 1);
    }
    let _ = fs::remove_dir_all(dir);
}

/// W5NLGqGVa0E 01:10: the purple hedge at Brambleback is Stainberry, not
/// the Spiralmint listed among the bushel game's four produce types.
#[test]
fn brambleback_bush_shows_its_name_and_pays_stainberry_not_spiralmint() {
    let (dir, mut game) = shipped_world();
    let target = 100_000_002_606;
    let [x, y, z] = game.npc_table().unwrap().actor_position(target).unwrap();
    let who = CharacterState {
        guid: 7, zone_id: 0, position: [x + 2.0, y, z], rotation: [-1.0, 0.0, 0.0],
    };
    let mut view = game.initialize_world(&who, 1_000).unwrap().replies;
    view.extend(game.update_npc_visibility(&who).unwrap());
    let at = quest_marker_packets::spawn_index(&view, target).unwrap();
    let bush = parse_add_npc(&view[at]).unwrap();
    assert_eq!((bush.model_id, bush.name_string_id), (3666, 5_100_854));
    assert_eq!((bush.hide_nameplate, bush.is_interactable), (0, 1));
    assert!(quest_marker_packets::cursors(&view).contains(&(target, Some(17), false)));
    let held = |g: &Gameplay, id| g.inventory_state().items.iter()
        .filter(|i| i.definition_id == id).map(|i| i.spendable()).sum::<u32>();
    let before = (held(&game, 2887), held(&game, 2877), held(&game, 38_735));
    let request = NpcInteractRequest { target, trailing_flag: false }.encode();
    let pick = game.handle_in_world(&request, &who, 2_000).unwrap();
    assert!(pickup_packets::removed(&pick.replies, target));
    assert!(pickup_packets::said(&pick.replies, "Stainberry Plant"));
    assert_eq!((held(&game, 2887), held(&game, 2877), held(&game, 38_735)),
               (before.0 + 1, before.1, before.2));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_bundle_and_sample_need_room_for_both_or_the_plant_stays() {
    let (dir, base) = shipped_world();
    let target = 100_000_095_500;
    let who = CharacterState {
        guid: 1,
        zone_id: 0,
        position: base.npc_table().unwrap().actor_position(target).unwrap(),
        rotation: [1.0, 0.0, 0.0],
    };
    let mut saved = base.state();
    fill_inventory(&mut saved, MAX_ITEMS - 1);
    let mut game = Gameplay::load(&dir, Some(saved)).unwrap();
    game.initialize_world(&who, 1_000).unwrap();
    let before = game.state();
    let request = NpcInteractRequest { target, trailing_flag: false }.encode();
    let denied = game.handle_in_world(&request, &who, 2_000).unwrap();
    assert!(!denied.changed && pickup_packets::said(&denied.replies, "Your bag is full"));
    assert!(!denied.replies.iter().any(|p| p.starts_with(&[50, 0, 1, 1])));
    assert_eq!(game.inventory_state(), &before.inventory);
    assert_eq!(game.state().plant_regrowth_ms, before.plant_regrowth_ms);
    assert!(game.npc_model(target).is_some());
    let _ = fs::remove_dir_all(dir);
}

mod mae {
    use super::*;
    use osfr_tools::gameplay::Outcome;
    use osfr_tools::opening::OpeningEngine;

    const MAE: u64 = 9_000_000_396;
    const LEAF: u64 = 100_000_002_540;
    const FRUIT: u64 = 100_000_002_546;
    const TABLE: u64 = 100_000_002_537;
    const FIRST: u32 = 910004;
    const REPEAT: u32 = 910013;

    fn at(game: &Gameplay, target: u64) -> CharacterState {
        CharacterState {
            guid: 1, zone_id: 0,
            position: game.npc_table().unwrap().actor_position(target).unwrap(),
            rotation: [1., 0., 0.],
        }
    }

    fn resume(dir: &Path, state: GameplayState) -> Gameplay {
        let bytes = serde_json::to_vec(&state).unwrap();
        let mut game = Gameplay::load(dir, Some(serde_json::from_slice(&bytes).unwrap())).unwrap();
        let who = at(&game, MAE);
        game.initialize_world(&who, 1_000).unwrap();
        game
    }

    fn chapter(dir: &Path, mut state: GameplayState, id: u32) -> Gameplay {
        let script = OpeningEngine::load(dir, None).unwrap();
        let stages = &mut state.opening.as_mut().unwrap().stages;
        for stage in script.stages().iter().take_while(|s| s.id != id) {
            let p = stages.get_mut(&stage.id).unwrap();
            p.accepted = true;
            p.completed = true;
            p.rewarded = true;
            p.counts = stage.objectives.iter().map(|g| g.required).collect();
        }
        resume(dir, state)
    }

    fn choose(target: u64) -> Vec<u8> {
        let mut packet = vec![26, 0, 10, 0];
        packet.extend(target.to_le_bytes());
        packet.extend(1_i32.to_le_bytes());
        packet
    }

    fn select(game: &mut Gameplay, target: u64, now: u64) -> Outcome {
        let who = at(game, target);
        game.on_location(&who, now).unwrap();
        let request = NpcInteractRequest { target, trailing_flag: false }.encode();
        let menu = game.handle_in_world(&request, &who, now).unwrap();
        assert!(menu.replies.iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "menu {target}");
        game.handle_in_world(&choose(target), &who, now + 1).unwrap()
    }

    fn ingredients(game: &Gameplay) -> [u32; 6] {
        [2884, 2875, 2862, 2900, 38738, 38739].map(|id| {
            game.inventory_state().items.iter().filter(|i| i.definition_id == id)
                .map(|i| i.count).sum()
        })
    }

    fn start(dir: &Path, state: GameplayState) -> Gameplay {
        let mut game = chapter(dir, state, FIRST);
        let old = ingredients(&game);
        let offer = select(&mut game, MAE, 2_000);
        let add = offer.replies.iter().find(|p| p.starts_with(&[49, 0, 3, 0, 0, 0])
            && p[6..10] == FIRST.to_le_bytes()).unwrap();
        for label in [5101005_u32, 5101007, 5100037, 5100039] {
            assert!(add.windows(4).any(|w| w == label.to_le_bytes()));
        }
        assert_eq!(ingredients(&game), old, "no acceptance materials");
        let who = at(&game, MAE);
        game.handle_in_world(&[26, 0, 13, 0, 45, 0, 0, 0], &who, 3_000).unwrap();
        assert_eq!(game.state().opening.unwrap().stages[&FIRST].counts, [1, 1, 1, 0, 0, 0, 0]);
        game
    }

    #[test]
    fn direct_picks_resume_in_either_order_exchange_once_and_cook_the_earned_recipe() {
        let (dir, base) = shipped_world();
        let mut state = base.state();
        let size = state.inventory.items.len();
        fill_inventory(&mut state, size + 2);
        for (row, definition) in state.inventory.items[size..].iter_mut().zip([2884, 2875]) {
            row.definition_id = definition;
            row.count = 8;
            row.stored_count = 2;
        }
        let fresh = start(&dir, state);
        for (first, second) in [(FRUIT, LEAF), (LEAF, FRUIT)] {
            let mut game = fresh.clone();
            let first_pose = at(&game, first);
            // The gateway draws the local scene after login/movement. Only
            // actors actually sent to this viewer can receive a 35/3 removal.
            let drawn = game.update_npc_visibility(&first_pose).unwrap();
            assert!(pickup_packets::added(&drawn, first));
            assert!(pickup_packets::added(&drawn, second));
            let pick = select(&mut game, first, 4_000);
            assert_eq!(pick.granted_items.iter().map(|x| x.1).collect::<Vec<_>>(), [1, 3]);
            assert!(pickup_packets::removed(&pick.replies, first));
            let mut game = resume(&dir, game.state());
            game.on_location(&first_pose, 5_000).unwrap();
            let rejoined = game.update_npc_visibility(&first_pose).unwrap();
            assert!(!pickup_packets::added(&rejoined, first));
            assert!(pickup_packets::added(&rejoined, second));
            assert!(!game.handle_in_world(&choose(first), &first_pose, 5_001).unwrap().changed);
            let who = at(&game, MAE);
            game.on_location(&who, 6_000).unwrap();
            game.handle_in_world(&choose(MAE), &who, 6_001).unwrap();
            assert_eq!(ingredients(&game), if first == LEAF { [9,8,0,0,3,0] } else { [8,9,0,0,0,3] });
            let other = select(&mut game, second, 7_000);
            assert!(pickup_packets::removed(&other.replies, second));
            assert_eq!(ingredients(&game), [9,9,0,0,3,3]);
            // A spent pick must not make the eight preexisting units eligible.
            let mut spent = game.state();
            spent.inventory.items.iter_mut().find(|i| i.definition_id == 2875).unwrap().count -= 1;
            let mut missing = resume(&dir, spent);
            let denied = select(&mut missing, MAE, 8_000);
            assert!(pickup_packets::said(&denied.replies, "Bring Mae"));
            assert_eq!(ingredients(&missing), [9,8,0,0,3,3]);
            assert_eq!(missing.state().opening, game.state().opening);
            let mut game = resume(&dir, game.state());
            let handoff = select(&mut game, MAE, 8_000);
            assert_eq!(handoff.granted_items.iter().map(|x| x.1).collect::<Vec<_>>(), [4; 4]);
            assert_eq!(ingredients(&game), [12,12,4,4,3,3]);
            let mut game = resume(&dir, game.state());
            let who = at(&game, MAE);
            game.handle_in_world(&choose(MAE), &who, 9_000).unwrap();
            assert_eq!(ingredients(&game), [12,12,4,4,3,3]);
            assert_eq!(game.state().opening.unwrap().stages[&FIRST].counts, [1,1,1,1,1,1,0]);

            let reference = manifest_path("../../../lab/references/rust-gateway-reference", "OSFR_GATEWAY_REFERENCE");
            let mut gateway = Gateway::load_gameplay(&reference, at(&game, TABLE), &dir, Some(game.state())).unwrap();
            login(&mut gateway);
            click(&mut gateway, TABLE, 2_000);
            send(&mut gateway, &choose(TABLE), 2_001);
            cooking_movie::play(&mut gateway, 3_000);
            assert_eq!(ingredients(gateway.gameplay().unwrap()), [8,8,0,0,3,3]);
            assert_eq!(count(&gateway, 35), 1);
            let mut game = resume(&dir, gateway.snapshot().gameplay.unwrap());
            select(&mut game, MAE, 4_000);
            assert!(game.state().opening.unwrap().stages[&FIRST].rewarded);
            assert_eq!(ingredients(&game), [8,8,0,0,3,3]);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn full_bag_or_missing_pick_keeps_both_the_journal_and_inventory_retryable() {
        let (dir, base) = shipped_world();
        let mut game = start(&dir, base.state());
        let fill = |mut saved: GameplayState, room: usize| {
            fill_inventory(&mut saved, MAX_ITEMS - room);
            resume(&dir, saved)
        };
        let mut tight = fill(game.state(), 1);
        let refused = select(&mut tight, LEAF, 4_000);
        assert!(pickup_packets::said(&refused.replies, "Your bag is full"));
        assert!(refused.granted_items.is_empty() && tight.npc_model(LEAF).is_some());
        assert_eq!(ingredients(&tight), [0; 6]);
        assert_eq!(tight.state().opening.unwrap().stages[&FIRST].counts, [1,1,1,0,0,0,0]);
        select(&mut game, LEAF, 4_000);
        select(&mut game, FRUIT, 7_000);
        let mut full = fill(game.state(), 0);
        let before = full.state();
        let denied = select(&mut full, MAE, 8_000);
        assert!(pickup_packets::said(&denied.replies, "Your bag is full"));
        assert!(denied.granted_items.is_empty());
        assert_eq!(full.inventory_state(), &before.inventory);
        assert_eq!(full.state().opening, before.opening);
        let mut banked = game.state();
        banked.inventory.items.iter_mut().find(|i| i.definition_id == 2875).unwrap().stored_count = 1;
        let mut blocked = resume(&dir, banked);
        let denied = select(&mut blocked, MAE, 9_000);
        assert!(pickup_packets::said(&denied.replies, "Bring Mae"));
        assert_eq!(ingredients(&blocked), [1,1,0,0,3,3]);
        assert_eq!(blocked.state().opening, game.state().opening);
        let mut freed = full.state();
        let len = freed.inventory.items.len();
        freed.inventory.items.truncate(len - 2);
        let mut retry = resume(&dir, freed);
        select(&mut retry, MAE, 10_000);
        assert_eq!(ingredients(&retry), [4,4,4,4,3,3]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn old_accepted_cooking_and_second_helping_keep_their_supplies_and_four_pick_goals() {
        let (dir, base) = shipped_world();
        let chef = start(&dir, base.state());
        let mut old = chef.state();
        old.opening.as_mut().unwrap().stages.get_mut(&FIRST).unwrap().counts = vec![1,1,1,2,0,0];
        let mut legacy = resume(&dir, old);
        select(&mut legacy, LEAF, 4_000);
        assert_eq!(ingredients(&legacy), [1,0,0,0,0,0]);
        assert_eq!(legacy.state().opening.unwrap().stages[&FIRST].counts, [1,1,1,3,0,0]);
        let repeat = chapter(&dir, chef.state(), REPEAT);
        let mut game = resume(&dir, repeat.state());
        assert_eq!(ingredients(&game), [0; 6]);
        select(&mut game, MAE, 2_000);
        assert_eq!(ingredients(&game), [0,0,4,4,0,0]);
        let mut game = resume(&dir, game.state());
        let who = at(&game, MAE);
        game.handle_in_world(&choose(MAE), &who, 3_000).unwrap();
        assert_eq!(ingredients(&game), [0,0,4,4,0,0]);
        for n in 0..4 {
            select(&mut game, LEAF, 4_000 + n * 3_000);
        }
        let mut game = resume(&dir, game.state());
        for n in 0..4 {
            select(&mut game, FRUIT, 4_000 + n * 3_000);
        }
        assert_eq!(ingredients(&game), [4,4,4,4,0,0]);
        assert_eq!(game.state().opening.unwrap().stages[&REPEAT].counts, [1,4,4,0]);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn tutorial_copper_belongs_only_to_the_current_gather_step() {
    use osfr_tools::opening::{OpeningEngine, OpeningTrigger};
    use pickup_packets::{added, removed};

    let (dir, mut base) = shipped_world();
    let script = OpeningEngine::load(&dir, None).unwrap();
    let ore = script.actors().iter().find(|a| {
        matches!(a.action, Some(OpeningTrigger::Gather { resource_id: 1003 }))
    }).unwrap();
    let who = CharacterState {
        guid: 1, zone_id: ore.zone_id, position: ore.position, rotation: [1.0, 0.0, 0.0],
    };
    let mut select = vec![26, 0, 10, 0];
    select.extend(ore.guid.to_le_bytes());
    select.extend(1_i32.to_le_bytes());
    assert!(!added(&base.initialize_world(&who, 1_000).unwrap().replies, ore.guid));
    assert!(!base.handle_in_world(&select, &who, 1_001).unwrap().changed);

    for id in [910005, 910014] {
        let mut save = base.state();
        let profiles = save.profiles.as_mut().unwrap();
        profiles.unlocked.insert(MINER_PROFILE_ID);
        profiles.active = MINER_PROFILE_ID;
        let stages = &mut save.opening.as_mut().unwrap().stages;
        for earlier in script.stages().iter().take_while(|s| s.id != id) {
            let p = stages.get_mut(&earlier.id).unwrap();
            p.accepted = true;
            p.completed = true;
            p.rewarded = true;
            p.counts = earlier.objectives.iter().map(|o| o.required).collect();
        }
        let stage = script.stages().iter().find(|s| s.id == id).unwrap();
        let index = stage.objectives.iter().position(|o| {
            matches!(o.trigger, OpeningTrigger::Gather { resource_id: 1003 })
        }).unwrap();
        let required = stage.objectives[index].required;
        let p = stages.get_mut(&id).unwrap();
        p.accepted = true;
        for (count, goal) in p.counts.iter_mut().zip(&stage.objectives).take(index) {
            *count = goal.required;
        }
        p.counts[index] = required - 2;
        let mut game = Gameplay::load(&dir, Some(save)).unwrap();
        assert!(added(&game.initialize_world(&who, 2_000).unwrap().replies, ore.guid));
        let first = game.handle_in_world(&select, &who, 3_000).unwrap();
        assert!(!removed(&first.replies, ore.guid));
        let last = game.handle_in_world(&select, &who, 4_000).unwrap();
        assert!(removed(&last.replies, ore.guid));
        assert_eq!(game.state().opening.unwrap().stages[&id].counts[index], required);
        assert!(!game.handle_in_world(&select, &who, 5_000).unwrap().changed);
        let mut resumed = Gameplay::load(&dir, Some(game.state())).unwrap();
        assert!(!added(&resumed.initialize_world(&who, 6_000).unwrap().replies, ore.guid));
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn pull_the_plug_reveals_only_the_next_artifact_and_rejects_stale_clicks() {
    use osfr_tools::opening::{OpeningEngine, OpeningTrigger};
    use osfr_tools::opening_world::share_world_npcs;
    use pickup_packets::{added, removed, said};

    let (dir, base) = shipped_world();
    let mut script = OpeningEngine::load(&dir, None).unwrap();
    share_world_npcs(&mut script, base.npc_table().unwrap());
    let stage = script.stages().iter().find(|s| s.id == 910010).unwrap();
    let actor = |guid| script.actors().iter().find(|a| a.guid == guid).unwrap();
    let giver = actor(stage.giver_guid);
    let artifacts: Vec<_> = stage.objectives.iter().map(|goal| {
        let OpeningTrigger::Interact { actor_guid } = goal.trigger else {
            panic!("expected an artifact");
        };
        actor(actor_guid)
    }).collect();
    let select = |guid: u64| {
        let mut bytes = vec![26, 0, 10, 0];
        bytes.extend(guid.to_le_bytes());
        bytes.extend(1_i32.to_le_bytes());
        bytes
    };
    let mut save = base.state();
    for earlier in script.stages().iter().take_while(|s| s.id != stage.id) {
        let p = save.opening.as_mut().unwrap().stages.get_mut(&earlier.id).unwrap();
        p.accepted = true;
        p.completed = true;
        p.rewarded = true;
        p.counts = earlier.objectives.iter().map(|goal| goal.required).collect();
    }
    let mut game = Gameplay::load(&dir, Some(save)).unwrap();
    let mut who = CharacterState {
        guid: 1, zone_id: giver.zone_id, position: giver.position, rotation: [1.0, 0.0, 0.0],
    };
    let login = game.initialize_world(&who, 1_000).unwrap();
    assert!(artifacts.iter().all(|a| !added(&login.replies, a.guid)));
    let accepted = game.handle_in_world(&select(giver.guid), &who, 1_001).unwrap();
    assert!(added(&accepted.replies, artifacts[0].guid));
    assert!(artifacts[1..].iter().all(|a| !added(&accepted.replies, a.guid)));
    for (i, artifact) in artifacts.iter().enumerate() {
        let now = 2_000 + 100 * i as u64;
        game = Gameplay::load(&dir, Some(game.state())).unwrap();
        who.position = artifact.position;
        who.position[0] += artifact.interaction_radius + 0.25;
        let login = game.initialize_world(&who, now).unwrap();
        for other in &artifacts {
            assert_eq!(added(&login.replies, other.guid), other.guid == artifact.guid);
        }
        let select = select(artifact.guid);
        let far = game.handle_in_world(&select, &who, now + 1).unwrap();
        assert!(said(&far.replies, "Move closer"));
        assert!(!removed(&far.replies, artifact.guid));
        who.position[0] -= 0.5;
        game.on_location(&who, now + 2).unwrap();
        let clicked = game.handle_in_world(&select, &who, now + 3).unwrap();
        assert!(removed(&clicked.replies, artifact.guid));
        if let Some(next) = artifacts.get(i + 1) {
            assert!(added(&clicked.replies, next.guid));
            assert!(quest_marker_packets::cursors(&clicked.replies).iter()
                .any(|(id, cursor, _)| *id == next.guid && cursor.is_some()));
        }
        let progress = game.state().opening.unwrap();
        assert_eq!(progress.stages[&stage.id].counts[i], 1);
        let stale = game.handle_in_world(&select, &who, now + 4).unwrap();
        assert!(!stale.changed);
    }
    let revisit = game.initialize_world(&who, 4_000).unwrap();
    assert!(artifacts.iter().all(|a| !added(&revisit.replies, a.guid)));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_gummyfruit_pick_retires_one_plant_and_its_tutorial_twin_for_one_viewer() {
    let (dir, mut game) = shipped_world();
    let plant = 100_000_002_546;
    let who = CharacterState {
        guid: 1,
        zone_id: 0,
        position: game.npc_table().unwrap().actor_position(plant).unwrap(),
        rotation: [1.0, 0.0, 0.0],
    };
    let login = game.initialize_world(&who, 1_000).unwrap();
    assert!(!pickup_packets::added(&login.replies, 5_715_144_128_442_925_069));
    let drawn = game.update_npc_visibility(&who).unwrap();
    assert!(pickup_packets::added(&drawn, plant));
    let plant_icons = |packets: &[Vec<u8>]| {
        quest_marker_packets::markers(packets).0.into_iter()
            .filter(|m| m.guid == plant).map(|m| (m.image, m.name)).collect::<Vec<_>>()
    };
    assert_eq!(plant_icons(&drawn), [(321, 434_163)]);
    let other = game.clone();
    let request = NpcInteractRequest { target: plant, trailing_flag: false }.encode();
    let picked = game.handle_in_world(&request, &who, 2_000).unwrap();
    assert!(pickup_packets::removed(&picked.replies, plant));
    assert!(game.npc_model(plant).is_none());
    assert!(game.npc_model(plant + 1).is_some(), "neighbor stays");
    assert!(other.npc_model(plant).is_some());
    let motion = osfr_tools::farming::action_animation(who.guid, 3_900_000);
    assert!(picked.replies.contains(&motion) && picked.nearby.contains(&motion));
    let again = game.handle_in_world(&request, &who, 2_001).unwrap();
    assert!(pickup_packets::said(&again.replies, "grow back soon"));
    assert!(!again.changed && !again.replies.contains(&motion));
    let early = game.tick(&who, 301_999).unwrap();
    assert!(!pickup_packets::added(&early.replies, plant));
    assert!(plant_icons(&early.replies).is_empty());
    let due = game.tick(&who, 302_000).unwrap();
    assert!(pickup_packets::added(&due.replies, plant));
    assert_eq!(plant_icons(&due.replies), [(321, 434_163)]);
    assert!(quest_marker_packets::cursors(&due.replies).iter()
        .any(|(id, cursor, _)| *id == plant && cursor.is_some()));
    assert!(!pickup_packets::added(&game.tick(&who, 302_001).unwrap().replies, plant));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn gummyfruit_replays_the_kneel_for_a_second_plant_without_restarting_on_a_spent_one() {
    let (dir, mut game) = shipped_world();
    let first = 100_000_002_546;
    let who = CharacterState {
        guid: 1,
        zone_id: 0,
        position: game.npc_table().unwrap().actor_position(first).unwrap(),
        rotation: [1.0, 0.0, 0.0],
    };
    game.initialize_world(&who, 1_000).unwrap();
    game.update_npc_visibility(&who).unwrap();
    for (target, now, replay) in [(first, 2_000, false), (first + 1, 2_500, true)] {
        let request = NpcInteractRequest { target, trailing_flag: false }.encode();
        let pick = game.handle_in_world(&request, &who, now).unwrap();
        assert!(pickup_packets::removed(&pick.replies, target));
        for packets in [&pick.replies, &pick.nearby] {
            let mut actions = packets.iter().filter(|p| {
                matches!(p.get(..4), Some([35, 0, 8, 0] | [36, 0, 18, 0]))
                    && p[4..12] == who.guid.to_le_bytes()
            });
            if replay {
                let release = actions.next().expect("release the previous kneel first");
                assert!(release.starts_with(&[36, 0, 18, 0]));
                assert_eq!(&release[12..], &3_900_000i32.to_le_bytes());
            }
            let play = actions.next().expect("play the new kneel");
            assert!(play.starts_with(&[35, 0, 8, 0]));
            assert_eq!(&play[12..16], &3_900_000i32.to_le_bytes());
            assert_eq!(&play[16..], &[1, 0, 0, 0, 0], "once, not a base pose");
            assert!(actions.next().is_none());
        }
        let spent = game.handle_in_world(&request, &who, now + 1).unwrap();
        assert!(!spent.replies.iter().chain(&spent.nearby).any(|p| {
            matches!(p.get(..4), Some([35, 0, 8, 0] | [36, 0, 18, 0]))
                && p[4..12] == who.guid.to_le_bytes()
        }));
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn gummyfruit_relog_keeps_individual_deadlines_without_repaying_or_restarting() {
    const NOW: u64 = 1_798_200_000_000;
    let (dir, mut game) = shipped_world();
    let first = 100_000_002_546;
    let second = first + 1;
    let who = CharacterState {
        guid: 1,
        zone_id: 0,
        position: game.npc_table().unwrap().actor_position(first).unwrap(),
        rotation: [1.0, 0.0, 0.0],
    };
    let click = |target| NpcInteractRequest { target, trailing_flag: false }.encode();
    let bundles = |game: &Gameplay| game.inventory_state().items.iter()
        .filter(|row| row.definition_id == 2875).map(|row| row.spendable()).sum::<u32>();
    let before = bundles(&game);
    game.set_event_clock(Some(NOW));
    game.initialize_world(&who, 7_000).unwrap();
    game.handle_in_world(&click(first), &who, 7_000).unwrap();
    game.set_event_clock(Some(NOW + 30_000));
    game.handle_in_world(&click(second), &who, 37_000).unwrap();
    assert_eq!(bundles(&game), before + 2);

    let json = serde_json::to_vec(&game.state()).unwrap();
    let saved = serde_json::from_slice(&json).unwrap();
    let rejoin = Gameplay::load(&dir, Some(saved)).unwrap();
    let mut online = rejoin.clone();
    online.set_event_clock(Some(NOW + 290_000));
    let login = online.initialize_world(&who, 900_000).unwrap();
    let draw = online.update_npc_visibility(&who).unwrap();
    for guid in [first, second] {
        assert!(!pickup_packets::added(&login.replies, guid));
        assert!(!pickup_packets::added(&draw, guid));
        let stale = online.handle_in_world(&click(guid), &who, 909_999).unwrap();
        assert!(!stale.changed);
    }
    assert_eq!(bundles(&online), before + 2);
    let due = online.tick(&who, 910_000).unwrap();
    assert!(pickup_packets::added(&due.replies, first));
    assert!(!pickup_packets::added(&due.replies, second));
    online.set_event_clock(Some(NOW + 300_000));
    online.handle_in_world(&click(first), &who, 910_001).unwrap();
    online.handle_in_world(&click(first), &who, 910_002).unwrap();
    assert_eq!(bundles(&online), before + 3);

    // A second connection after the first expiry must not restart either timer.
    let mut later = rejoin;
    later.set_event_clock(Some(NOW + 300_000));
    later.initialize_world(&who, 10).unwrap();
    let draw = later.update_npc_visibility(&who).unwrap();
    assert!(pickup_packets::added(&draw, first));
    assert!(!pickup_packets::added(&draw, second));
    assert!(pickup_packets::added(&later.tick(&who, 30_010).unwrap().replies, second));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn relog_bounds_future_deadlines_for_both_bundle_and_sample_only_plants() {
    let (dir, base) = shipped_world();
    let plant = 100_000_002_546;
    let briarapple = 100_000_002_601;
    let who = CharacterState {
        guid: 1,
        zone_id: 0,
        position: base.npc_table().unwrap().actor_position(plant).unwrap(),
        rotation: [1.0, 0.0, 0.0],
    };
    let mut saved = base.state();
    saved.plant_regrowth_ms.extend([(plant, u64::MAX), (briarapple, u64::MAX)]);
    let mut game = Gameplay::load(&dir, Some(saved)).unwrap();
    game.set_event_clock(Some(1_798_200_000_000));
    game.initialize_world(&who, 100).unwrap();
    assert!(game.npc_model(briarapple).is_none());
    assert!(game.npc_model(plant).is_none());
    game.tick(&who, 300_099).unwrap();
    assert!(game.npc_model(plant).is_none());
    game.tick(&who, 300_100).unwrap();
    assert!(game.npc_model(plant).is_some());
    assert!(game.npc_model(briarapple).is_some());
    let _ = fs::remove_dir_all(dir);
}

// One saved world per pickup ordinal: a single ordered quest cannot have all its
// sites active at once. Reuse those worlds across the individual clicks below.
fn pickup_worlds(
    dir: &Path,
    base: &Gameplay,
) -> (std::collections::HashMap<String, Option<usize>>, Vec<Gameplay>) {
    let mut states = Vec::new();
    let mut steps = std::collections::HashMap::new();
    for entry in fs::read_dir(dir.join("quests")).unwrap() {
        let file = json::read(&entry.unwrap().path());
        for quest in file["records"].as_array().unwrap() {
            let goals = quest["objectives"].as_array().unwrap();
            let mut counts = vec![0; goals.len()];
            let mut step = 0;
            for (i, goal) in goals.iter().enumerate() {
                if goal["kind"] == "collect_node" {
                    let key = goal["node_type"].as_str().unwrap().to_owned();
                    if quest["enabled"] == false {
                        steps.insert(key, None);
                    } else {
                        // Both inspections are first objectives at the same dais. Mac's
                        // open objective hides Tommy's, so give Tommy a journal without Mac.
                        if key == "quest-temple-tommy-research" {
                            step += 1;
                        }
                        while states.len() <= step {
                            states.push(base.state());
                        }
                        let journal = states[step].npc_quests.as_mut().unwrap();
                        journal.quests.insert(quest["id"].as_u64().unwrap() as u32, QuestProgress {
                            status: QuestStatus::Active,
                            counts: counts.clone(),
                        });
                        steps.insert(key, Some(step));
                        step += 1;
                    }
                }
                // A delivery consumes a batch but credits one handoff. An oversized
                // counter resets the journal on reload and hides the next pickup.
                counts[i] = if goal["kind"] == "deliver_item" {
                    1
                } else {
                    goal["quantity"].as_u64().or_else(|| goal["count"].as_u64()).unwrap_or(1) as u32
                };
            }
        }
    }
    let worlds = states.into_iter()
        .map(|state| {
            let mut game = Gameplay::load(dir, Some(state)).unwrap();
            game.bind_npc_quest_catalogue(dir, 1).unwrap();
            game
        })
        .collect();
    (steps, worlds)
}

// Dungeon collection crates are personal to the active fight and combat job.
fn material_world(dir: &Path, base: &Gameplay) -> Gameplay {
    const BRAWLER: i32 = 43;
    let mut state = base.state();
    let profiles = state.profiles.as_mut().unwrap();
    profiles.active = BRAWLER;
    let curves = osfr_tools::profiles::load_curves(dir).unwrap();
    profiles.experience.insert(BRAWLER, curves[&BRAWLER].xp_for(20));
    quest_loadout::equip_weapon(&mut state, BRAWLER);
    let mut game = Gameplay::load(dir, Some(state)).unwrap();
    game.seed_collection_rolls(1);
    game
}

fn enter_material_room(
    game: &mut Gameplay,
    doors: &osfr_tools::encounter::director::entrances::Table,
    fight: u32,
    who: &CharacterState,
) {
    let door = doors.entrances.iter().find(|d| d.fight == Some(fight)).unwrap();
    let mut at = CharacterState { zone_id: 0, position: door.at, ..who.clone() };
    game.initialize_world(&at, 1_000).unwrap();
    game.update_npc_visibility(&at).unwrap();
    let click = NpcInteractRequest { target: door.guid, trailing_flag: false }.encode();
    let card = game.handle_in_world(&click, &at, 1_100).unwrap();
    let details = card.replies.iter().find(|p| p.starts_with(&[41, 0, 114, 0])).unwrap();
    let go = game.handle_in_world(&field_battle_fixture::go(details), &at, 1_200).unwrap();
    let zone = go.zoning.expect("Go enters the material node's fight");
    assert_eq!(zone.zone_id, who.zone_id);
    at.zone_id = zone.zone_id;
    at.position = zone.position;
    game.initialize_world(&at, 1_300).unwrap();
}

/// rc-0136 F4 gather 2 (owner, build 3a3280a3: "there are flowers in front of the dog house and
/// it still wont let me gather them", the Pile of Flowers at the Frostfang Snarler den). Every
/// placed gathering node and every wild plant, in every zone, on the shipped content: drawn with
/// a 35/12 cursor, without which the client never offers an actor as a click
/// (`SetCharacterStateFlags` 00962f30), and a click is answered with a game, an item or a chat
/// line; a job gate names the job. A wild plant gives its bundle, samples or both.
#[test]
fn every_placed_plant_and_node_is_clickable_and_answers() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let (dir, base) = shipped_world();
    let nodes = GatheringNodes::load(&data.join("content")).unwrap().unwrap();
    // L1182 (lead): EV's event pick-ups (`quest_nodes.json` spawns with a `live_event`: Presents,
    // Balloons) stand only while their event runs, and `tests/event_assets.rs` covers them. This
    // walk is every always-placed node; each event spawn is matched by its spot and left out.
    let events = json::read(&data.join("content/quest_nodes.json"));
    let seasonal: Vec<[f32; 2]> = (events["spawns"].as_array().unwrap().iter())
        .filter(|spawn| spawn["live_event"].is_string())
        .map(|spawn| {
            let at = |i: usize| spawn["position"][i].as_f64().unwrap() as f32;
            [at(0), at(2)]
        })
        .collect();
    let is_seasonal = |at: [f32; 3]| {
        (seasonal.iter()).any(|p| (p[0] - at[0]).abs() < 1e-3 && (p[1] - at[2]).abs() < 1e-3)
    };
    let left_out = nodes.actors().filter(|actor| is_seasonal(actor.position)).count();
    assert_eq!(left_out, seasonal.len(), "every event spawn is a placed node");
    let mut rows: Vec<_> = nodes
        .actors()
        .filter(|actor| !is_seasonal(actor.position))
        .map(|actor| (actor.guid, actor.position, actor.name.clone(), false, actor.zone_id))
        .collect();
    let extras = json::read(&data.join("content/npc_spawns_extra.json"));
    for row in extras["records"].as_array().unwrap() {
        let wild = row["model_file_name"]
            .as_str()
            .is_some_and(|model| model.starts_with("overworld_") && model.contains("_harvestable_"));
        if wild {
            rows.push((
                row["spawn_guid"].as_u64().unwrap(),
                serde_json::from_value(row["position"].clone()).unwrap(),
                row["name"].as_str().unwrap_or("an unnamed plant").to_owned(),
                true,
                0,
            ));
        }
    }
    assert!(rows.iter().any(|row| row.3) && rows.iter().any(|row| !row.3));
    let fighter = material_world(&dir, &base);
    let doors = osfr_tools::encounter::director::entrances::Table::load(&dir).unwrap().unwrap();
    let mut base = base;
    base.bind_npc_quest_catalogue(&dir, 1).unwrap();
    let (steps, worlds) = pickup_worlds(&dir, &base);
    let mut faults = Vec::new();
    for (guid, at, name, wild, zone) in &rows {
        let step = nodes.pickup_kind(*guid).map(|key| steps[key]);
        let materials = *zone != 0 && nodes.is_collect(*guid);
        let mut game = if materials {
            fighter.clone()
        } else {
            step.flatten().map_or(&base, |i| &worlds[i]).clone()
        };
        let who = CharacterState {
            guid: 1,
            zone_id: *zone,
            position: *at,
            rotation: [1.0, 0.0, 0.0],
        };
        let request = NpcInteractRequest { target: *guid, trailing_flag: false }.encode();
        if matches!(nodes.pickup_kind(*guid),
            Some("quest-cat-2" | "quest-ice-hole-q3070038" | "quest-bear-2" | "quest-pour-ink-q3070021")) {
            // The positive cases load the trip in fisherman_entry_chain and enabled_quest_menu_offers.
            let outside = game.update_npc_visibility(&who).unwrap();
            assert!(!pickup_packets::added(&outside, *guid), "{guid} before loading its fishing hole");
            let denied = game.handle_in_world(&request, &who, 100).unwrap();
            assert!(!denied.changed && !denied.replies.is_empty(), "{guid} outside its trip");
            continue;
        }
        if materials {
            let outside = game.update_npc_visibility(&who).unwrap();
            assert!(!pickup_packets::added(&outside, *guid), "{guid} drawn without a fight");
            let denied = game.handle_in_world(&request, &who, 100).unwrap();
            assert!(!denied.changed && !denied.replies.is_empty(), "{guid} outside its fight");
            let fight = u32::try_from(nodes.game_id(*guid).unwrap()).unwrap();
            enter_material_room(&mut game, &doors, fight, &who);
        }
        let drawn = game.update_npc_visibility(&who).unwrap();
        if step == Some(None) {
            assert!(quest_marker_packets::spawn_index(&drawn, *guid).is_none(), "disabled {name}");
            continue;
        }
        let Some(spawned) = quest_marker_packets::spawn_index(&drawn, *guid) else {
            faults.push(format!("{guid} {name}: not drawn"));
            continue;
        };
        if nodes.pickup_kind(*guid) == Some("quest-quagmire-mining-tools") {
            let tool = parse_add_npc(&drawn[spawned]).unwrap();
            let model = match tool.terrain_object_id {
                1254776849 | 1254776860..=1254776862 | 1254776919 | 1254776943 => 196,
                1254776850 | 1254776851 | 1254776918 | 1254777062 => 197,
                id => panic!("not a mining camp tool: {id}"),
            };
            assert_eq!((tool.name_string_id, tool.model_id), (90652, model));
            assert_eq!(tool.replace_terrain_object, 0, "do not replace a static tool");
        }
        if nodes.pickup_kind(*guid) == Some("quest-corrupted-bixie-honey") {
            let vat = parse_add_npc(&drawn[spawned]).unwrap();
            assert_eq!((vat.name_string_id, vat.model_id), (18266, 265));
            assert_ne!(vat.terrain_object_id, 0);
            assert_eq!(vat.replace_terrain_object, 0, "never redraw a vat or remove scenery");
        }
        // The cursor entry follows the actor's own 35/2 in the batch that draws it.
        let cursor = drawn.iter().position(|packet| {
            (quest_marker_packets::cursors(std::slice::from_ref(packet)).iter())
                .any(|(id, cursor, _)| id == guid && cursor.is_some())
        });
        if !cursor.is_some_and(|at| at > spawned) {
            faults.push(format!("{guid} {name}: no 35/12 cursor, so the client cannot click it"));
        }
        let held = |game: &Gameplay| -> u32 {
            game.state().inventory.items.iter().map(|item| item.count).sum()
        };
        let before = held(&game);
        let replies = game.handle_in_world(&request, &who, 10_000).unwrap().replies;
        let said = |needle: &str| pickup_packets::said(&replies, needle);
        if replies.is_empty() {
            faults.push(format!("{guid} {name}: the click is not answered"));
        } else if materials {
            assert!(pickup_packets::removed(&replies, *guid), "{guid} not consumed");
            assert!(replies.iter().any(|p| p.starts_with(&[38, 0, 10, 0])), "{guid} no entry");
            assert_eq!(held(&game), before + 1, "{guid} missing Brawler material");
        } else if *zone != 0 {
            // The matching live run is exercised in enabled_quest_menu_offers.
            // Merely occupying the right coordinates cannot grant credit.
            assert!(!pickup_packets::removed(&replies, *guid));
            assert!(!replies.iter().any(|p| p.starts_with(&[49, 0, 9, 0])));
        } else if step.is_some() {
            if !pickup_packets::removed(&replies, *guid)
                || !replies.iter().any(|p| p.starts_with(&[49, 0, 9, 0, 0, 0]))
            {
                faults.push(format!("{guid} {name}: the pickup did not retire and credit its goal"));
            }
        } else if said("Your bag is full") || said("You cannot gather that right now") {
            faults.push(format!("{guid} {name}: an empty bag is refused"));
        } else if *wild && said("You gathered from the") {
            let expected = match name.as_str() {
                "Punkin Plant" | "Choychoy Plant" | "Tumtumnip Plant"
                | "Stainberry Plant" | "Honeytwig Plant" => 1,
                "Wildroot Plant" if (100_000_095_510..=100_000_095_519).contains(guid) => 1,
                "Wildroot Plant" | "Briarapple Plant" => 3,
                _ if matches!(*guid, 100_000_004_145..=100_000_004_151
                    | 100_000_004_867..=100_000_004_869 | 100_000_095_500..=100_000_095_509) => 2,
                _ => 4,
            };
            if held(&game) != before + expected {
                faults.push(format!("{guid} {name}: expected {expected} harvested items"));
            }
        } else if *wild {
            faults.push(format!("{guid} {name}: the plant gave no harvest"));
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(faults.is_empty(), "{} of {} rows: {faults:#?}", faults.len(), rows.len());
}

/// The shipped content (`data/content` with the `data/release` overlay) in a scratch folder and
/// its fresh gameplay, as a release loads it: the opening campaign stays, since the Type8 games
/// (mining, harvesting, the hunt) load only beside it. The caller removes the folder.
fn shipped_world() -> (PathBuf, Gameplay) {
    let dir = std::env::temp_dir().join(format!(
        "osfr-shipped-world-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    content_copy::copy_release(&dir);
    let game = Gameplay::load(&dir, None).unwrap();
    (dir, game)
}

/// The regional Atlas icons can be among decorative plants, well away from the
/// terrain bushel that opens Harvesting. Click the actor sent after travel.
#[test]
fn farm_atlas_arrivals_face_a_bushel_that_starts_the_local_game() {
    let fixture = Fixture::new(PLOT).with_shipped_harvesting().with_release_items();
    let content = node_content::content_dir();
    for file in ["travel.json", "harvest_nodes.json"] {
        fs::copy(content.join(file), fixture.directory.join(file)).unwrap();
    }
    let nodes = GatheringNodes::load(&content).unwrap().unwrap();
    let state = fixture.state(true, true);
    for (point, region) in [(20, 115), (21, 113), (22, 117), (23, 111), (24, 109), (25, 119)] {
        let mut gateway = fixture.gateway_at(state.clone(), &fixture.node, 300.0);
        let travel = send(&mut gateway, &[90, 0, point, 0, 0, 0], 6_000);
        let visible = tick(&mut gateway, 6_100);
        let at = gateway.snapshot().character;
        let packets = travel.replies.iter().chain(&visible.replies).map(|r| inner(r));
        let bushel = packets.clone()
            .filter_map(|packet| parse_add_npc(packet).ok())
            .find(|npc| {
                let dx = npc.position[0] - at.position[0];
                let dz = npc.position[2] - at.position[2];
                let distance = dx.hypot(dz);
                nodes.game_id(npc.actor_id) == Some(region)
                    && npc.terrain_object_id != 0
                    && (2.0..=3.0).contains(&distance)
                    && dx * at.rotation[0] + dz * at.rotation[2] > distance * 0.99
            })
            .unwrap_or_else(|| panic!("{point}: no local bushel ahead at {:?}", at.position));
        let game = harvesting::region(region).unwrap();
        assert_eq!((bushel.name_string_id, bushel.hide_nameplate), (game.name_id, 0));
        let presentation: Vec<_> = packets
            .filter(|p| matches!(p, [35, 0, 10 | 12, 0, ..]))
            .map(<[u8]>::to_vec)
            .collect();
        assert!(quest_marker_packets::markers(&presentation).0.iter().any(|m| {
            m.guid == bushel.actor_id && (m.kind, m.state, m.image, m.name) == (6, 36, 61, game.name_id)
        }), "missing regional Harvesting marker at Atlas {point}");
        assert!(quest_marker_packets::cursors(&presentation).contains(&(bushel.actor_id, Some(18), false)));
        let offered = click(&mut gateway, bushel.actor_id, 6_200);
        assert_eq!(started_game(&offered), (region, game.name_id, game.description_id));
    }
}

/// C10: the bushels of the three farms that had none (Farnum's Farm, Wugachug's Chugaroot Farm,
/// Brambleback's Thorny Tillage) start their own farm's game for a Chef, and a player without the
/// Chef job is refused on the same click with the job line, nothing saved.
#[test]
fn c10_the_new_farm_bushels_start_their_own_games_and_refuse_a_player_without_the_job() {
    for region in [111, 113, 119] {
        let game = Game {
            region: Some(region),
            ..PLOT
        };
        let fixture = Fixture::new(game).with_shipped_harvesting().with_release_items();
        let mut jobless = fixture.near(fixture.state(false, false));
        let before = jobless.snapshot();
        let refused = click(&mut jobless, fixture.node.guid, 2_000);
        assert_eq!(
            chat_text(&refused).trim_end(),
            "You need to be a Chef to gather that.",
            "a bushel of game {region} without the job"
        );
        assert!(!refused.gameplay_changed, "the refusal saved");
        assert_eq!(jobless.snapshot(), before, "the refusal changed state");

        let mut chef = fixture.ready();
        tick(&mut chef, 1_500);
        let started = click(&mut chef, fixture.node.guid, 2_000);
        let named = harvesting::region(region).unwrap();
        assert_eq!(
            started_game(&started),
            (region, named.name_id, named.description_id),
            "a bushel of game {region}"
        );
        assert!(active(&chef, game).is_some(), "game {region} is offered");
    }
}

#[test]
fn dig_sites_resolve_menu_keys_and_direct_props_but_not_unrelated_or_missing_actors() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let mut world = osfr_tools::world::NpcVisibility::load(&dir).unwrap();
    let mut menu = NpcInteraction::load(&dir.join("npcs"), &dir.join("stores.json")).unwrap();
    let mut sites = artifact_hunt::load_dig_sites(&dir).unwrap();
    sites.reverse(); // Direct props can precede their regional quest keys.
    let unknown = menu.set_dig_sites(&sites, Some(&world));
    assert!(unknown.is_empty(), "unresolved dig sites: {unknown:?}");
    for site in &sites {
        assert_eq!(menu.dig_site_game(site.npc_id), Some(site.game_id));
        if site.game_id == 57 {
            let position = world.actor_position(site.npc_id).unwrap();
            let packets = world.update(0, position).unwrap();
            assert!(
                quest_marker_packets::cursors(&packets).contains(&(site.npc_id, Some(17), false)),
                "dig prop {} has no use prompt", site.npc_id
            );
        }
    }

    let ramirez = 100_000_001_469;
    let bunsen_body = 100_000_003_006;
    assert!(world.content_key(bunsen_body).is_some());
    world.exclude_actor_guids([ramirez]);
    let invalid = [ramirez, bunsen_body, u64::MAX];
    let rows = invalid.map(|npc_id| artifact_hunt::DigSite { npc_id, game_id: 57, name_id: 35604 });
    assert_eq!(menu.set_dig_sites(&rows, Some(&world)), invalid);
    for target in invalid {
        assert_eq!(menu.dig_site_game(target), None);
    }
}

/// Outside a named quest step all four visible tripods offer the ordinary hunt. The
/// content keys stay available for quests but never draw a second copy of the prop.
#[test]
fn c10_a_dig_site_prop_starts_its_hunt_through_the_games_window_gates() {
    const RAMIREZ: u64 = 100_000_001_469;
    const TYRONE: u64 = 100_000_001_588;
    const WELLINGTON: u64 = 100_000_002_732;
    const AMBROSE: u64 = 100_000_003_495;
    let (dir, fresh) = shipped_world();
    let mut state = fresh.state();
    let profiles = state.profiles.as_mut().unwrap();
    profiles.unlocked.insert(artifact_hunt::ADVENTURER_PROFILE_ID);
    let base = Gameplay::load(&dir, Some(state)).unwrap();
    let extras = json::read(&dir.join("npc_spawns_extra.json"));
    let at = |guid: u64| -> [f32; 3] {
        let row = (extras["records"].as_array().unwrap().iter())
            .find(|row| row["spawn_guid"] == guid)
            .unwrap_or_else(|| panic!("{guid}: no extra row"));
        serde_json::from_value(row["position"].clone()).unwrap()
    };
    let standing = |position: [f32; 3]| CharacterState {
        guid: 1,
        zone_id: 0,
        position,
        rotation: [1.0, 0.0, 0.0],
    };
    let request = |target: u64| {
        NpcInteractRequest {
            target,
            trailing_flag: false,
        }
        .encode()
    };
    let hunting = |game: &Gameplay| game.state().artifact_hunt.and_then(|hunt| hunt.active).is_some();
    let world = osfr_tools::world::NpcVisibility::load(&dir).unwrap();
    for prop in [RAMIREZ, TYRONE, WELLINGTON, AMBROSE] {
        let who = standing(at(prop));
        let actors = npc_visibility::seen_from(&world, who.position);
        let tripods = actors.iter().filter(|a| a.model_id == 310).map(|a| a.actor_id);
        assert!(tripods.eq([prop]), "expected only tripod {prop}");
        let mut game = base.clone();
        let started = game.handle_in_world(&request(prop), &who, 10_000).unwrap();
        let packets: Vec<&[u8]> = started.replies.iter().map(Vec::as_slice).collect();
        assert!(
            packets.iter().any(|packet| packet.starts_with(&[39, 0, 16])),
            "{prop} answered {:?}",
            packets.iter().map(|p| String::from_utf8_lossy(p)).collect::<Vec<_>>()
        );
        assert_eq!(started_game_in(&packets).0, 57, "ordinary dig at {prop}");
        assert!(hunting(&game), "{prop}: the hunt is offered");
        let busy = game.handle_in_world(&request(prop), &who, 11_000).unwrap().replies;
        assert!(
            pickup_packets::said(&busy, "Finish what you are doing first."),
            "{prop}: a second click while the hunt is on is refused"
        );
        assert!(!busy.iter().any(|packet| packet.starts_with(&[39, 0, 16])));
    }
    let mut locked = base.state();
    let jobs = locked.profiles.as_mut().unwrap();
    jobs.unlocked.remove(&artifact_hunt::ADVENTURER_PROFILE_ID);
    jobs.experience.remove(&artifact_hunt::ADVENTURER_PROFILE_ID);
    jobs.unlocked.insert(CHEF_PROFILE_ID);
    jobs.active = CHEF_PROFILE_ID;
    let mut locked = Gameplay::load(&dir, Some(locked)).unwrap();
    let denied = locked.handle_in_world(&request(AMBROSE), &standing(at(AMBROSE)), 10_000).unwrap();
    assert!(denied.replies.contains(&join_error(MISSING_JOB_TEXT)));
    assert!(!hunting(&locked));

    let mut game = base;
    let [x, y, z] = at(AMBROSE);
    let far = game
        .handle_in_world(&request(AMBROSE), &standing([x + 30.0, y, z]), 10_000)
        .unwrap()
        .replies;
    assert!(pickup_packets::said(&far, "Move closer"), "30 m away is out of reach");
    assert!(!hunting(&game), "and starts nothing");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn node_content_is_bounded_and_unique() {
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let nodes = GatheringNodes::load(&content).unwrap().unwrap();
    let actors: Vec<_> = nodes.actors().collect();
    // 12 + 2 mushroom nodes (pool maxima), 4 copper veins, 5 quest-only tin-ore pickups
    // (T503, `quest_nodes.json`), 21 T539 quest pickups (5 hammers, 5 chisels, 3 rocks,
    // 8 homework pages), 166 placed collection nodes (T524, the 34 pool maxima) and the
    // 8 Snowhill copper veins T547 places from the 17 recovered rows and the 13 T553 farm
    // plots (every recovered plot is active), and 496 spots for the quest pick-ups (with the Chapter 1 caravan)
    // (`quest_wire.py`: up to count + 2 each, on a ring round the giver), and the 12 rich veins
    // P-quest-games places (3 rich copper and 3 rich tin at Dartmoor, 2 each of rich iron, silver
    // and gold at Snorg's camp: the pool maxima of 4, 4, 2, 2, 2 spots). Collections piece: 12 + 2
    // Mushroom Ring collection nodes on the hardpoints the Chef file does not place.
    // Lead 2026-11-10: collections on the quest stack (L1129): its 1,051 plus collections' 14.
    // Lead 2026-11-10: kart racing on the quest stack (L1123, L1126, L1127): its counts plus kart's.
    // Lead 2026-11-10: counts combine P-quest-npcs with the 35-quest batch (L1123); three crate spawns were the same in both (1,030); P-pickup-fix adds 12 split-step spots (1,042).
    // P-quest-npcs: 60 spots for 17 more quest pick-ups (983).
    // P-quest-crate: Somewhere in Storage's three crates leave the quest-crate pool (nine spots, max 6)
    // for their own pool of three, so all nine crates are live (1,051 -> 1,054); collections' 14 on top.
    // Combat quests on: 6 spots for 2 pick-ups behind combat quests (sap samples, junk) (1,074).
    // Combat quests wave 2 (quest_wire.py): 9 spots for the Kart Driver karts, mugs and keys and 4
    // for the Purr...fect Secret cat bowls (1,087). C10: the 15 bushels of Farnum's Farm,
    // Chugaroot Farm and Thorny Tillage (1,102). L1202's quest pass added 91 pick-up spots (1,193).
    // The total moves with every quest pass, so the check is the invariant (DONT-DO 4): no
    // fewer than the floor above, and every guid once.
    assert!(actors.len() >= 1102, "{} node actors", actors.len());
    let mut ids: Vec<_> = actors.iter().map(|a| a.guid).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), actors.len(), "every node actor guid is unique");
    assert!(
        actors
            .iter()
            .all(|a| a.position.iter().all(|v| v.is_finite()))
    );
    assert!(nodes.is_node(actors[0].guid) && !nodes.is_node(0));
}

/// The game a started run advertises: the 39/16 info packet's header game id, then its name and
/// description ids (`mining.rs` `info_packet`).
fn started_game(outcome: &GatewayOutcome) -> (i32, i32, i32) {
    started_game_in(&inners(outcome))
}

/// The game, name and description ids of the 39/16 info packet among `packets` (inner bodies).
fn started_game_in(packets: &[&[u8]]) -> (i32, i32, i32) {
    let info = (packets.iter())
        .find(|packet| packet.starts_with(&[39, 0, 16]))
        .expect("a 39/16 info packet");
    let at = |offset: usize| i32::from_le_bytes(info[offset..offset + 4].try_into().unwrap());
    (at(11), at(15), at(23))
}

fn mushroom() -> NodeActor {
    node_content::shipped_nodes()
        .actors()
        .find(|actor| actor.name == "Mushrooms")
        .expect("a mushroom node")
        .clone()
}

/// The client's Games window Play (167/1/2): the live row id, then the clock dword it never
/// trusts.
fn play(gateway: &mut Gateway, row: u32, now_ms: u64) -> GatewayOutcome {
    let mut packet = vec![167, 0, 1, 2];
    packet.extend(row.to_le_bytes());
    packet.extend(0_u32.to_le_bytes());
    send(gateway, &packet, now_ms)
}

#[test]
fn games_win_before_the_next_idle_tick_does_not_spend_a_cancelled_plot() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.ready();
    let guid = fixture.node.guid;
    click(&mut gateway, guid, 2_000);
    let cancelled = active(&gateway, PLOT).unwrap() as i32;
    send(&mut gateway, &frame(6, cancelled, -1), 2_100);
    play(&mut gateway, 410, 2_101);
    let id = active(&gateway, PLOT).unwrap() as i32;
    assert_ne!(id, cancelled);
    win(&mut gateway, PLOT, id, 2_200);
    assert_eq!(ore(&gateway, PLOT), vec![1; PLOT.goals]);
    send(&mut gateway, &CLOSE, 3_100);
    assert!(!removed(&tick(&mut gateway, 3_200), guid));
    click(&mut gateway, guid, 3_300);
    assert_eq!(active(&gateway, PLOT), Some(i64::from(id) + 1));
}

/// L100: Play on a live harvest row starts that row's game 60 m from every node, under the
/// node's own job lines, and pays its produce; a live row no engine offers stays closed. With
/// the shipped `mining.json`, Copper Mining (row 400) starts game 91 on the copper board.
/// L936: Play from an unlocked-but-inactive job switches into it and starts the game; Play without
/// the job unlocked is the refusal that changes nothing.
#[test]
fn games_window_play_starts_the_rows_gather_game_away_from_every_node() {
    let fixture = Fixture::new(PLOT);
    let mut none = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    let before = none.snapshot();
    let refused = play(&mut none, 410, 2_000);
    assert!(
        inners(&refused).contains(&join_error(MISSING_JOB_TEXT).as_slice()),
        "B4: the client's own missing-job alert (147/2 116214)"
    );
    assert_eq!(none.snapshot(), before, "a refused Play changes nothing");

    let mut idle = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    assert_ne!(
        idle.gameplay().unwrap().active_profile(),
        Some(CHEF_PROFILE_ID)
    );
    tick(&mut idle, 1_500);
    let switched = play(&mut idle, 410, 2_000);
    assert!(
        !said(&switched, "Switch to the"),
        "{}",
        chat_text(&switched)
    );
    assert_eq!(
        idle.gameplay().unwrap().active_profile(),
        Some(CHEF_PROFILE_ID)
    );
    assert!(
        inners(&switched)
            .iter()
            .any(|p| p.starts_with(&[38, 0, 21, 0])),
        "the job switch sends an activation"
    );
    assert_eq!(started_game(&switched).0, 109);
    assert!(active(&idle, PLOT).is_some(), "the row's run is offered");

    let mut gateway = fixture.gateway_at(fixture.state(true, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let started = play(&mut gateway, 410, 2_000);
    let queensfields = harvesting::region(109).unwrap();
    assert_eq!(
        started_game(&started),
        (109, queensfields.name_id, queensfields.description_id)
    );
    let id = active(&gateway, PLOT).expect("the row's run is offered") as i32;
    win(&mut gateway, PLOT, id, 2_100);
    assert_eq!(ore(&gateway, PLOT), vec![1; 4], "game 109 produce");
    send(&mut gateway, &CLOSE, 3_100);
    let closed = play(&mut gateway, 412, 3_200);
    assert!(said(&closed, "not open yet"), "{}", chat_text(&closed));

    let fixture = Fixture::new(MINING).with_shipped_mining();
    let mut gateway = fixture.gateway_at(fixture.state(true, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let started = play(&mut gateway, 400, 2_000);
    assert_eq!(started_game(&started), (91, 16221, 7911));
    assert!(
        active(&gateway, MINING).is_some(),
        "Copper Mining run offered"
    );
    // L934: Tin Mining (row 401) is open now, so a run in progress refuses it as busy.
    let tin = play(&mut gateway, 401, 2_100);
    assert!(
        said(&tin, "Finish what you are doing"),
        "{}",
        chat_text(&tin)
    );
}

/// Artifact Hunt, Games window row 413 (game 57): an arcade row, so Play neither asks for a job
/// nor changes the one the player is in, and a finished hunt pays that job once and no item.
#[test]
fn games_window_play_hunts_artifacts_in_any_job() {
    const POSTMAN: i32 = mail_sorting::POSTMAN_PROFILE_ID;
    let hunt = Game {
        node: "",
        json_key: "artifact_hunt",
        profile: artifact_hunt::ADVENTURER_PROFILE_ID,
        goals: 4,
        outputs: OUTPUTS,
        region: None,
    };
    let fixture = Fixture::new(PLOT).with_activity_rates();
    let mut spec = serde_json::to_value(board(4)).unwrap();
    spec["outputs"] = json!([]);
    let content = json!({
        "schema_version": 1, "game_id": 57, "profile_id": artifact_hunt::ADVENTURER_PROFILE_ID,
        "name_id": 35604, "description_id": 35605, "icon_id": 912,
        "preload_file": "ArtifactAssets.txt", "launch_movie": "game_artifact.gfx", "spec": spec,
    });
    let path = fixture.directory.join(artifact_hunt::CONTENT_FILE);
    fs::write(path, serde_json::to_vec(&content).unwrap()).unwrap();
    let mut state = fixture.state(false, false);
    let profiles = state.profiles.as_mut().unwrap();
    profiles.unlocked.insert(POSTMAN);
    profiles.active = POSTMAN;
    let mut gateway = fixture.gateway_at(state, &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let started = play(&mut gateway, 413, 2_000);
    assert_eq!(started_game(&started), (57, 35604, 35605));
    assert_eq!(gateway.gameplay().unwrap().active_profile(), Some(POSTMAN));
    let id = active(&gateway, hunt).expect("the hunt is offered") as i32;
    let (xp, items) = (
        profile_xp(&gateway, POSTMAN),
        gameplay_json(&gateway)["inventory"].clone(),
    );
    win(&mut gateway, hunt, id, 2_100);
    let paid = artifact_hunt::RECONSTRUCTED_XP_PER_WIN;
    assert_eq!(profile_xp(&gateway, POSTMAN), xp + u64::from(paid));
    assert_eq!(gameplay_json(&gateway)["inventory"], items, "no item is paid");
    send(&mut gateway, &payload(id, "OnNextLevelMsg"), 3_000);
    assert_eq!(profile_xp(&gateway, POSTMAN), xp + u64::from(paid), "paid once");
}

/// L103: Mail Sorting runs on a third Type8 engine for the Postman. Play on the live Sanctuary
/// row (414, game 376) refuses a player without the job unlocked and changes nothing; L936: an
/// unlocked-but-inactive Postman is switched into the job; as the Postman it starts the board
/// 60 m from every node, and a won run pays Postman XP once and no item. The board is the
/// synthetic W171 one with no outputs, the shipped file's payout shape.
#[test]
fn games_window_play_sorts_mail_for_the_postman() {
    const POSTMAN: i32 = mail_sorting::POSTMAN_PROFILE_ID;
    let mail = Game {
        node: "",
        json_key: "mail_sorting",
        profile: POSTMAN,
        goals: 4,
        outputs: OUTPUTS,
        region: None,
    };
    let fixture = Fixture::new(PLOT);
    let mut spec = serde_json::to_value(board(4)).unwrap();
    spec["outputs"] = json!([]);
    let content = json!({
        "schema_version": 1, "game_id": 376, "profile_id": POSTMAN, "name_id": 102030,
        "description_id": 35611, "icon_id": 911, "preload_file": "MailsortingAssets.txt",
        "launch_movie": "game_mailsorting.gfx", "spec": spec,
    });
    let path = fixture.directory.join(mail_sorting::CONTENT_FILE);
    fs::write(path, serde_json::to_vec(&content).unwrap()).unwrap();
    // L936: the switch needs a job it can dress (Chest and Legs). The reference campaign has no
    // Postman starter row, so give it the play package's two pieces (`postman_trainer.rs`).
    let profiles_path = fixture.directory.join("profiles.json");
    let mut profiles = json::read(&profiles_path);
    profiles["starter_items"]["4"] = json!([12_827, 13_197]);
    json::write_pretty(&profiles_path, &profiles);
    let state = |active: bool| {
        let mut state = fixture.state(false, false);
        let profiles = state.profiles.as_mut().unwrap();
        profiles.unlocked.insert(POSTMAN);
        if active {
            profiles.active = POSTMAN;
        }
        state
    };

    let mut none = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    let before = none.snapshot();
    let refused = play(&mut none, 414, 2_000);
    assert!(
        inners(&refused).contains(&join_error(MISSING_JOB_TEXT).as_slice()),
        "B4: the client's own missing-job alert (147/2 116214)"
    );
    assert_eq!(none.snapshot(), before, "a refused Play changes nothing");

    let mut idle = fixture.gateway_at(state(false), &fixture.node, 60.0);
    assert_ne!(idle.gameplay().unwrap().active_profile(), Some(POSTMAN));
    tick(&mut idle, 1_500);
    let switched = play(&mut idle, 414, 2_000);
    assert!(
        !said(&switched, "Switch to the"),
        "{}",
        chat_text(&switched)
    );
    assert_eq!(idle.gameplay().unwrap().active_profile(), Some(POSTMAN));
    assert!(
        inners(&switched)
            .iter()
            .any(|p| p.starts_with(&[38, 0, 21, 0])),
        "the job switch sends an activation"
    );
    assert_eq!(started_game(&switched), (376, 102030, 35611));
    assert!(active(&idle, mail).is_some(), "the mail run is offered");

    use osfr_tools::mail::chat::{Action, response};
    let mut postbox = vec![26, 0, 6, 0];
    postbox.extend(response(Action::Sort, 376).to_le_bytes());
    let mut at = fixture.node.clone();
    at.position = osfr_tools::mail::LIMITS.mailboxes.iter()
        .find(|postbox| postbox.game == 376).unwrap().position;
    for field in [false, true] {
        let start = |gateway: &mut Gateway, now| {
            let started = if field { send(gateway, &postbox, now) } else { play(gateway, 414, now) };
            assert_eq!(started_game(&started), (376, 102030, 35611));
            active(gateway, mail).expect("the mail run is offered") as i32
        };
        let mut gateway = fixture.gateway_at(state(true), &at, 0.0);
        tick(&mut gateway, 1_500);
        let xp = profile_xp(&gateway, POSTMAN);
        let items = gameplay_json(&gateway)["inventory"].clone();
        let cancelled = start(&mut gateway, 2_000);
        send(&mut gateway, &frame(6, cancelled, -1), 2_100);
        assert!(active(&gateway, mail).is_none());
        let lost = start(&mut gateway, 3_000);
        send(&mut gateway, &frame(5, lost, -1), 3_100);
        for msg in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"] {
            send(&mut gateway, &payload(lost, msg), 3_200);
        }
        // Three accepted falls. The fourth reaches the deadline before the next tick.
        for slot in 0..mail.goals {
            let text = format!("OnLevelEventMsg\t50\t{}\t{}", LEFT + slot, BOTTOM);
            let now = if slot == 3 { 183_200 } else { 3_300 };
            send(&mut gateway, &payload(lost, &text), now);
        }
        let result = send(&mut gateway, &payload(lost, "FRServer_GameOver"), 183_300);
        let over = inners(&result).into_iter().find(|p| p.starts_with(&[39, 0, 18])).unwrap();
        assert_eq!(over[15], 0);
        assert_eq!(over[24..28], 1_500_u32.to_le_bytes());
        send(&mut gateway, &CLOSE, 183_400);
        assert_eq!(profile_xp(&gateway, POSTMAN), xp, "no award for quit or loss");

        let id = start(&mut gateway, 184_000);
        send(&mut gateway, &payload(lost, "OnNextLevelMsg"), 184_010);
        win(&mut gateway, mail, id, 184_100);
        let paid = xp + u64::from(mail_sorting::RECONSTRUCTED_POSTMAN_XP_PER_WIN);
        assert_eq!(profile_xp(&gateway, POSTMAN), paid);
        for msg in ["OnNextLevelMsg", "FRServer_GameOver", "FRServer_GameOver"] {
            send(&mut gateway, &payload(id, msg), 185_000);
        }
        assert_eq!(profile_xp(&gateway, POSTMAN), paid, "paid once");
        assert_eq!(gameplay_json(&gateway)["inventory"], items, "no item is paid");
        let saved = gateway.snapshot().gameplay.unwrap();
        let restored = fixture.gateway_at(saved, &at, 0.0);
        assert_eq!(profile_xp(&restored, POSTMAN), paid, "saved on the Postman");
        assert!(active(&restored, mail).is_none());
    }
}

/// L927: with the release `job_xp_curve.json` in the content, a won run pays the job's `activity_xp`
/// (Miner 63, Chef 86); the (R) 25 of the constants is only the fallback the other tests keep.
#[test]
fn a_won_gather_run_pays_the_jobs_activity_xp_from_the_curve_file() {
    for (game, rate) in [(MINING, 63), (HARVEST, 86), (PLOT, 86)] {
        let fixture = Fixture::new(game).with_activity_rates();
        let mut gateway = fixture.ready();
        tick(&mut gateway, 1_500);
        click(&mut gateway, fixture.node.guid, 2_000);
        let id = active(&gateway, game).expect("run offered") as i32;
        win(&mut gateway, game, id, 2_100);
        assert_eq!(xp(&gateway, game), rate, "{}", game.node);
    }
}

/// L104: Play on the live checkers row (514, MiniGameData 21) offers the table; after the
/// movie's handshake a player move is answered by the server's own computer move.
#[test]
fn games_window_play_opens_a_checkers_table_against_the_server() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let offered = play(&mut gateway, 514, 2_000);
    let offer = inners(&offered)
        .into_iter()
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the 39/16 offer")
        .to_vec();
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 21);
    let id = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    send(&mut gateway, &frame(5, id, -1), 2_100);
    for (step, text) in ["OnConnectMsg", "OnStartGameMsg\t0", "OnReadyMsg"]
        .iter()
        .enumerate()
    {
        send(&mut gateway, &payload(id, text), 2_200 + step as u64);
    }
    let moved = send(&mut gateway, &payload(id, "OnMoveMsg\t21\t17"), 2_300);
    assert!(
        said(&moved, "OnCheckersEventMsg\t10\t21\t17"),
        "the player's move"
    );
    assert!(
        said(&moved, "OnCheckersEventMsg\t2\t1"),
        "the computer's turn ended"
    );
}

/// L961: Play on a live Feeling the Beat! row (511, MiniGameData 201) offers that song with its two
/// goals (8655 "Complete the game!", 102506 "Score 135,000 points!"); the
/// movie launches on 39/5, its data request gets the song's row, and a second Play while it is
/// open is refused by the occupation gate.
#[test]
fn games_window_play_opens_a_feeling_the_beat_song() {
    // The release item table, so the wheel's items are defined and the wheel shows (C4).
    let fixture = Fixture::new(PLOT).with_release_items();
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let offered = play(&mut gateway, 511, 2_000);
    let offer = inners(&offered)
        .into_iter()
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the 39/16 offer")
        .to_vec();
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 201);
    for goal in [8_655_u32, 102_506] {
        assert!(offer.windows(4).any(|w| w == goal.to_le_bytes()), "goal {goal}");
    }
    assert!(
        (offer.windows(25)).any(|w| w == b"MusicConductingAssets.txt"),
        "the movie's preload list, or the start screen stays on Loading..."
    );
    let id = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    let again = play(&mut gateway, 512, 2_050);
    // The open song is an occupation, so the shared gate refuses another activity.
    assert_eq!(
        chat_text(&again).trim_end(),
        "Finish what you are doing before starting an activity."
    );
    let started = send(&mut gateway, &frame(5, id, -1), 2_100);
    assert!(said(&started, "game_music.gfx"), "the music movie launches");
    send(&mut gateway, &payload(id, "OnConnectMsg"), 2_200);
    let data = send(
        &mut gateway,
        &payload(id, "FRServer_ReadyForGameData"),
        2_300,
    );
    assert!(said(&data, "OnGameDataMsg	201"), "the song's data");
    assert!(said(&data, "OnPhaseDataMsg	20101^201^"), "its level row");

    // L961: the song's end (37 s after its row) wins once and pays its coins once.
    let before = coins(&gateway);
    send(&mut gateway, &payload(id, "FRServer_ScoreSet	1000"), 20_000);
    let won = send(
        &mut gateway,
        &payload(id, "FRServer_GameWon	1000	0"),
        39_400,
    );
    let result = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 18]))
            .map(<[u8]>::to_vec)
    };
    assert_eq!(result(&won).expect("the result screen")[15], 1, "won");
    // The song's `music_game.json` win_coins, and C4's wheel: an item, or its Coins slot.
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let music = osfr_tools::music_game::MusicContent::load(&content).unwrap();
    let win_coins = music.games.iter().find(|row| row.game_id == 201).unwrap().win_coins;
    let rewards = osfr_tools::minigame::MinigameRewards::load(&content).unwrap();
    let wheel_coins = rewards.game(201).map_or(0, |game| game.wheel.coins);
    assert!(inners(&won).iter().any(|p| p.starts_with(&[39, 0, 45])), "the wheel lands");
    let paid = coins(&gateway) - before;
    assert!(
        paid == i64::from(win_coins) || paid == i64::from(win_coins + wheel_coins),
        "the song's coins and at most the wheel's Coins slot: {paid}"
    );
    let again = send(
        &mut gateway,
        &payload(id, "FRServer_GameWon	1000	0"),
        39_500,
    );
    assert!(result(&again).is_none(), "the verdict is given once");
    assert_eq!(coins(&gateway), before + paid, "and paid once");
    send(&mut gateway, &payload(id, "FRServer_GameOver"), 39_600);
    send(&mut gateway, &CLOSE, 40_000);
    let next = play(&mut gateway, 568, 41_000);
    let offer = inners(&next)
        .into_iter()
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("a new song after the close");
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 204);
}

/// Play on row 510: the offer names the preload list, the movie launches, the rows and the sword
/// row go out, six rounds win once and pay once, and the job never changes. A later Play reopens.
#[test]
fn games_window_play_opens_hack_n_slash_and_keeps_the_job() {
    // The release item table, so the wheel's items are defined and the wheel shows (C4).
    let fixture = Fixture::new(PLOT).with_release_items();
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let job = gateway.gameplay().unwrap().active_profile();
    let offer_of = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 16]))
            .map(<[u8]>::to_vec)
    };
    let offered = play(&mut gateway, 510, 2_000);
    let offer = offer_of(&offered).expect("the 39/16 offer");
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 79);
    assert!(
        (offer.windows(22)).any(|w| w == b"SwordTestingAssets.txt"),
        "the movie's preload list, or the start screen stays on Loading..."
    );
    let id = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    let started = send(&mut gateway, &frame(5, id, -1), 2_100);
    assert!(said(&started, "game_sword.gfx"), "the sword movie launches");
    send(&mut gateway, &payload(id, "OnConnectMsg"), 2_200);
    let data = send(
        &mut gateway,
        &payload(id, "FRServer_ReadyForGameData"),
        2_300,
    );
    assert!(said(&data, "OnPhaseDataMsg\t7906^79^6^"), "the last round");
    assert!(said(&data, "OnCustomDataMsg\t7901^79^3^"), "the sword row");

    let before = coins(&gateway);
    for round in 1..=6 {
        let total = format!("FRServer_ScoreSet\t{}", round * 3_000);
        send(&mut gateway, &payload(id, &total), 5_000 * round);
        send(&mut gateway, &payload(id, "FRServer_CompleteLevel"), 5_000 * round);
    }
    send(&mut gateway, &payload(id, "FRServer_StopLevel\t6\t1"), 31_000);
    let win = payload(id, "FRServer_GameWon\t18000\t0");
    let won = send(&mut gateway, &win, 31_100);
    let result = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 18]))
            .map(<[u8]>::to_vec)
    };
    assert_eq!(result(&won).expect("the result screen")[15], 1, "won");
    let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    // C4: the win also lands the game's prize wheel (39/45) and pays its slot: an item, or the
    // wheel's Coins slot on top of the win's coins.
    let win_coins = osfr_tools::sword_game::SwordContent::load(&content).unwrap().win_coins;
    let rewards = osfr_tools::minigame::MinigameRewards::load(&content).unwrap();
    let wheel_coins = rewards.game(79).map_or(0, |game| game.wheel.coins);
    assert!(inners(&won).iter().any(|p| p.starts_with(&[39, 0, 45])), "the wheel lands");
    let paid = coins(&gateway) - before;
    assert!(
        paid == i64::from(win_coins) || paid == i64::from(win_coins + wheel_coins),
        "the win's coins and at most the wheel's Coins slot: {paid}"
    );
    assert!(result(&send(&mut gateway, &win, 31_200)).is_none(), "given once");
    assert_eq!(coins(&gateway), before + paid, "and paid once");
    assert_eq!(gateway.gameplay().unwrap().active_profile(), job);
    send(&mut gateway, &payload(id, "FRServer_GameOver"), 31_300);
    send(&mut gateway, &CLOSE, 32_000);
    let next = play(&mut gateway, 510, 33_000);
    assert!(offer_of(&next).is_some(), "a new game after the close");
}

/// A ship report as the client's frame update sends it (UpdateShipPhysics, 117 bytes): the guid,
/// a flag and a stamp, the identity rotation, the position row, a vec4 and four values.
fn ship_report(guid: u64, at: [f32; 3]) -> Vec<u8> {
    let mut packet = vec![94, 0, 16, 0];
    packet.extend(guid.to_le_bytes());
    packet.extend([0; 9]);
    let rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    for value in rows.into_iter().chain([at[0], at[1], at[2], 1.0]) {
        packet.extend(f32::to_le_bytes(value));
    }
    packet.extend([0; 32]);
    packet
}

/// The map a Pirate's Plunder Play or stand zoned into: either picks one of the content's maps.
fn pirates_arena<'a>(
    content: &'a osfr_tools::ship_combat::Content,
    entered: &GatewayOutcome,
) -> &'a osfr_tools::ship_combat::Arena {
    (content.arenas.iter())
        .find(|arena| said(entered, &arena.scene))
        .expect("zoned into one of the maps")
}

/// L966: in a Pirate's Plunder match the client's ship reports take a chest within reach and bank
/// it at the player's dock: the chest goes (DestroyProxiedPickup), then the gold shows (UpdatePlayer
/// and RefreshUI).
#[test]
fn a_pirates_ship_takes_a_chest_and_banks_it_at_its_dock() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let start: Vec<_> = inners(&go).into_iter().map(<[u8]>::to_vec).collect();
    let ship = (start.iter())
        .find(|p| p.starts_with(&[94, 0, 9, 0]))
        .expect("the ship");
    let guid = u64::from_le_bytes(ship[4..12].try_into().unwrap());
    assert!(
        start.iter().any(|p| p.starts_with(&[94, 0, 28, 0])),
        "the chests"
    );
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir)
        .unwrap()
        .unwrap();
    let arena = pirates_arena(&content, &entered);
    let chest = arena.pickups[1];
    let gone: &[u8] = &[94, 0, 29, 0, 2, 0, 0, 0];
    let took = |out: &GatewayOutcome| inners(out).iter().any(|p| p.starts_with(gone));
    // The client is ready at once (clients, assets, physics); the countdown then runs. Reports
    // before Playing take nothing, even one with the chest in reach of an earlier one.
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let dock = arena.docks[0].bank;
    assert!(!took(&send(&mut gateway, &ship_report(guid, dock), 2_250)));
    assert!(!took(&send(&mut gateway, &ship_report(guid, chest), 6_250)));
    let playing: &[u8] = &[94, 0, 2, 0, 10, 0, 0, 0];
    let mut now = 6_300;
    while !inners(&tick(&mut gateway, now))
        .iter()
        .any(|p| *p == playing)
    {
        now += 500;
        assert!(now < 30_000, "Playing");
    }
    // The first report in Playing releases the hold without changing spawn health.
    let first = send(&mut gateway, &ship_report(guid, dock), now + 100);
    let state = (inners(&first).into_iter())
        .find(|p| p.starts_with(&[94, 0, 17, 0]))
        .expect("the ship let go");
    assert_eq!(state[12..16], 0_u32.to_le_bytes(), "the flags");
    assert_eq!(state[16..20], content.ship.health.to_le_bytes(), "the health");
    assert!(inners(&send(&mut gateway, &ship_report(guid, dock), now + 200)).is_empty());
    // The leg from the pad to the chest at the speed bound, with a second to spare.
    let leg = (chest[0] - dock[0]).hypot(chest[2] - dock[2]) / content.treasure.max_speed;
    let leg_ms = (leg.ceil() as u64 + 1) * 1000;
    let other = send(&mut gateway, &ship_report(guid + 1, chest), now + leg_ms);
    assert!(!took(&other), "another ship's report takes nothing");
    let taken = send(&mut gateway, &ship_report(guid, chest), now + leg_ms);
    assert!(took(&taken), "chest 2 taken");
    let banked = send(&mut gateway, &ship_report(guid, dock), now + 2 * leg_ms);
    let gold = (inners(&banked).into_iter())
        .find(|p| p.starts_with(&[94, 0, 8, 0]))
        .expect("the gold");
    assert_eq!(gold[16..20], content.treasure.value.to_le_bytes());
    assert!(
        inners(&banked).iter().any(|p| *p == [94, 0, 4, 0]),
        "RefreshUI"
    );
}

/// A dock book stand lists the match and a choice zones into the arena, as the Games row does.
#[test]
fn a_dock_book_stand_sails_a_pirates_match() {
    const STAND: u64 = 100_000_001_910;
    let fixture = Fixture::new(PLOT);
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir)
        .unwrap()
        .expect("the shipped arenas");
    let stand = content.stands.iter().find(|s| s.npc == STAND).unwrap();
    let mut at = fixture.node.clone();
    at.position[..3].copy_from_slice(&stand.position);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &at, 1.0);
    tick(&mut gateway, 1_500);
    let mut click = vec![26, 0, 8, 0];
    click.extend(STAND.to_le_bytes());
    click.push(0);
    let menu = send(&mut gateway, &click, 2_000);
    assert!(inners(&menu).iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "the stand's menu");
    let mut choose = vec![26, 0, 10, 0];
    choose.extend(STAND.to_le_bytes());
    choose.extend(1_i32.to_le_bytes());
    let entered = send(&mut gateway, &choose, 2_100);
    pirates_arena(&content, &entered);
}

#[test]
fn pirates_atlas_arrival_reaches_the_existing_book_beside_jolly_roger() {
    let fixture = Fixture::new(PLOT);
    // Use the shipped dock destination and its actor presentation, not the opening defaults.
    let content_dir = node_content::content_dir();
    for file in ["travel.json", "npc_presentation.json"] {
        fs::copy(content_dir.join(file), fixture.directory.join(file)).unwrap();
    }
    let mut gateway = fixture.near(fixture.state(false, true));
    let travel = send(&mut gateway, &[90, 0, 132, 0, 0, 0], 6_000);
    let mut books = inners(&travel).into_iter()
        .filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .filter_map(|p| parse_add_npc(p).ok())
        .filter(|npc| npc.terrain_object_id == 1266445326);
    let book = books.next().expect("Atlas 132 delivers the registration book at the fence");
    assert_eq!(book.replace_terrain_object, 0);
    assert!(books.next().is_none(), "do not stack two actors on the book");
    // A direct click works even without the use cursor required for the X prompt.
    let presentation: Vec<_> = inners(&travel).into_iter()
        .filter(|p| matches!(p, [35, 0, 10 | 12, 0, ..]))
        .map(<[u8]>::to_vec)
        .collect();
    assert!(quest_marker_packets::cursors(&presentation).contains(&(book.actor_id, Some(17), false)));
    assert!(quest_marker_packets::markers(&presentation).0.iter().any(|m| {
        m.guid == book.actor_id && m.image == 250 && m.name == book.name_string_id
    }), "the dock book needs the gold-winged ship, not the plain ship");
    let distant = click(&mut gateway, 100_000_001_910, 6_500);
    assert!(!inners(&distant).iter().any(|p| p.starts_with(&[26, 0, 9, 0])));
    let menu = click(&mut gateway, book.actor_id, 7_000);
    assert!(inners(&menu).iter().any(|p| {
        p.starts_with(&[26, 0, 9, 0]) && p.windows(4).any(|w| w == 427834_i32.to_le_bytes())
    }));
    let mut choose = vec![26, 0, 10, 0];
    choose.extend(book.actor_id.to_le_bytes());
    choose.extend(1_i32.to_le_bytes());
    let entered = send(&mut gateway, &choose, 7_100);
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    pirates_arena(&content, &entered);
}

/// A game table lists chess and checkers, and each choice offers that game.
#[test]
fn a_game_table_offers_chess_and_checkers() {
    const TABLE: u64 = 100_000_001_404;
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content/board_tables.json");
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(data).unwrap()).unwrap();
    let tables = file["tables"].as_array().unwrap();
    assert!(tables.iter().any(|t| t["npc"] == 100_000_002_349_u64));
    assert!(!tables.iter().any(|t| t["npc"] == 100_000_002_344_u64));
    let table = tables.iter().find(|table| table["npc"] == TABLE).unwrap();
    let fixture = Fixture::new(PLOT);
    let mut at = fixture.node.clone();
    for (axis, value) in table["position"].as_array().unwrap().iter().enumerate() {
        at.position[axis] = value.as_f64().unwrap() as f32;
    }
    for (choice, game) in [(1_i32, 20_i32), (2, 21)] {
        let mut gateway = fixture.gateway_at(fixture.state(false, true), &at, 1.0);
        tick(&mut gateway, 1_500);
        let mut click = vec![26, 0, 8, 0];
        click.extend(TABLE.to_le_bytes());
        click.push(0);
        let menu = send(&mut gateway, &click, 2_000);
        assert!(inners(&menu).iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "the menu");
        let mut choose = vec![26, 0, 10, 0];
        choose.extend(TABLE.to_le_bytes());
        choose.extend(choice.to_le_bytes());
        let offered = send(&mut gateway, &choose, 2_100);
        let offers: Vec<_> = (inners(&offered).into_iter())
            .filter(|p| p.starts_with(&[39, 0, 16]))
            .map(|p| i32::from_le_bytes(p[11..15].try_into().unwrap()))
            .collect();
        assert_eq!(offers, [game]);
    }
}

/// Play on row 1087: the offer names the preload list, the movie launches, its tier goes out, a
/// finished round wins once and pays once, and the job never changes. Row 1089 runs its own tier.
#[test]
fn games_window_play_opens_spot_the_difference_and_keeps_the_job() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let job = gateway.gameplay().unwrap().active_profile();
    let offer_of = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 16]))
            .map(<[u8]>::to_vec)
    };
    let offered = play(&mut gateway, 1087, 2_000);
    let offer = offer_of(&offered).expect("the 39/16 offer");
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 1040);
    assert!(
        (offer.windows(19)).any(|w| w == b"ForcePerception.txt"),
        "the movie's preload list, or the start screen stays on Loading..."
    );
    let id = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    let started = send(&mut gateway, &frame(5, id, -1), 2_100);
    assert!(said(&started, "ForcePerception.gfx"), "the movie launches");
    let stage = send(&mut gateway, &payload(id, "FRServer_RequestStageId"), 2_300);
    assert!(said(&stage, "VOnServerSetStageIdMsg\t1"), "the tier");

    let before = coins(&gateway);
    for _ in 0..5 {
        send(&mut gateway, &payload(id, "FRServer_StatUpdate\t22\t1"), 5_000);
    }
    let win = payload(id, "FRServer_GameWon\t15000");
    let won = send(&mut gateway, &win, 30_000);
    let result = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 18]))
            .map(<[u8]>::to_vec)
    };
    assert_eq!(result(&won).expect("the result screen")[15], 1, "won");
    let paid = coins(&gateway) - before;
    assert!(paid > 0, "a win pays");
    assert!(result(&send(&mut gateway, &win, 30_100)).is_none(), "given once");
    assert_eq!(coins(&gateway), before + paid, "and paid once");
    assert_eq!(gateway.gameplay().unwrap().active_profile(), job);
    send(&mut gateway, &payload(id, "FRServer_GameClose"), 30_200);
    send(&mut gateway, &CLOSE, 31_000);
    let next = play(&mut gateway, 1089, 33_000);
    let offer = offer_of(&next).expect("a new game after the close");
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 1044);
}

/// A telescope lists all three games, and a choice offers that game.
#[test]
fn a_telescope_offers_spot_the_difference() {
    const TELESCOPE: u64 = 100_000_033_332;
    let fixture = Fixture::new(PLOT);
    let mut at = fixture.node.clone();
    at.position = [-1313.8291, -15.344327, 291.77377];
    for (choice, game) in [(1_i32, 1040_i32), (3, 1044)] {
        let mut gateway = fixture.gateway_at(fixture.state(false, true), &at, 1.0);
        tick(&mut gateway, 1_500);
        let mut click = vec![26, 0, 8, 0];
        click.extend(TELESCOPE.to_le_bytes());
        click.push(0);
        let menu = send(&mut gateway, &click, 2_000);
        assert!(inners(&menu).iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "the menu");
        let mut choose = vec![26, 0, 10, 0];
        choose.extend(TELESCOPE.to_le_bytes());
        choose.extend(choice.to_le_bytes());
        let offered = send(&mut gateway, &choose, 2_100);
        let offers: Vec<_> = (inners(&offered).into_iter())
            .filter(|p| p.starts_with(&[39, 0, 16]))
            .map(|p| i32::from_le_bytes(p[11..15].try_into().unwrap()))
            .collect();
        assert_eq!(offers, [game]);
    }
}

/// Two levels: clearing the first offers the second with no win; clearing the last wins once. A
/// normal timeout on level 2 keeps the first-level primary goal; quitting is not a win.
#[test]
fn a_two_level_hunt_wins_after_its_last_level_or_on_time_after_the_first() {
    let hunt = Game {
        node: "",
        json_key: "artifact_hunt",
        profile: artifact_hunt::ADVENTURER_PROFILE_ID,
        goals: 4,
        outputs: OUTPUTS,
        region: None,
    };
    let fixture = Fixture::new(PLOT).with_activity_rates();
    let mut spec = serde_json::to_value(board(4)).unwrap();
    spec["outputs"] = json!([]);
    let level = json!({
        "selectable": spec["selectable"], "tiles": spec["tiles"], "goals": spec["goals"],
        "duration_seconds": 30,
    });
    let content = json!({
        "schema_version": 1, "game_id": 57, "profile_id": artifact_hunt::ADVENTURER_PROFILE_ID,
        "name_id": 35604, "description_id": 35605, "icon_id": 912,
        "preload_file": "ArtifactAssets.txt", "launch_movie": "game_artifact.gfx",
        "levels": [level], "spec": spec,
    });
    let path = fixture.directory.join(artifact_hunt::CONTENT_FILE);
    fs::write(path, serde_json::to_vec(&content).unwrap()).unwrap();
    let completed = |gateway: &Gateway| gameplay_json(gateway)["artifact_hunt"]["completed"].clone();

    // The last level wins.
    let mut gateway = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 413, 2_000);
    let id = active(&gateway, hunt).expect("the hunt is offered") as i32;
    win(&mut gateway, hunt, id, 2_100);
    assert_eq!(completed(&gateway), 0, "level 1 is not the end");
    let done = win_next_level(&mut gateway, hunt, id, 4_000);
    assert!(said(&done, "OnGameWonMsg"), "the last level wins");
    assert_eq!(completed(&gateway), 1);

    // Time runs out on level 2: still a win.
    let mut gateway = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 413, 2_000);
    let id = active(&gateway, hunt).expect("the hunt is offered") as i32;
    win(&mut gateway, hunt, id, 2_100);
    send(&mut gateway, &payload(id, "OnStartLevelMsg"), 4_000);
    tick(&mut gateway, 40_000);
    tick(&mut gateway, 41_000);
    assert_eq!(completed(&gateway), 0, "the client ends the level first");
    let ended = send(&mut gateway, &payload(id, "OnNextLevelMsg"), 41_100);
    assert!(said(&ended, "OnGameWonMsg"), "level 1 was cleared");
    assert_eq!(completed(&gateway), 1);

    // Leaving on level 2 cancels, even after the first level was cleared.
    let mut gateway = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 413, 2_000);
    let id = active(&gateway, hunt).expect("the hunt is offered") as i32;
    win(&mut gateway, hunt, id, 2_100);
    send(&mut gateway, &payload(id, "OnStartLevelMsg"), 4_000);
    let profile = gateway.gameplay().unwrap().active_profile().unwrap();
    let before = profile_xp(&gateway, profile);
    send(&mut gateway, &frame(6, id, -1), 4_100);
    assert_eq!(completed(&gateway), 0);
    assert_eq!(profile_xp(&gateway, profile), before);
    assert!(active(&gateway, hunt).is_none(), "and the player is free");

    // Leaving before the next level is requested also cancels.
    let mut gateway = fixture.gateway_at(fixture.state(false, false), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 413, 2_000);
    let id = active(&gateway, hunt).expect("the hunt is offered") as i32;
    for (step, text) in ["OnConnectMsg", "OnStartGameMsg", "OnStartLevelMsg"].iter().enumerate() {
        if step == 0 {
            send(&mut gateway, &frame(5, id, -1), 2_100);
        }
        send(&mut gateway, &payload(id, text), 2_200 + step as u64);
    }
    for slot in 0..hunt.goals {
        let text = format!("OnLevelEventMsg\t50\t{}\t{}", LEFT + slot, BOTTOM);
        send(&mut gateway, &payload(id, &text), 2_700 + slot as u64);
    }
    send(&mut gateway, &frame(6, id, -1), 2_800);
    assert_eq!(completed(&gateway), 0);
    assert!(active(&gateway, hunt).is_none());
}

/// A Practice Dummy has one menu row, and it offers Hack 'n' Slash.
#[test]
fn a_practice_dummy_offers_hack_n_slash() {
    const DUMMY: u64 = 100_000_003_571;
    let fixture = Fixture::new(PLOT);
    let mut at = fixture.node.clone();
    at.position = [342.4284, 26.54423, 433.1978];
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &at, 1.0);
    tick(&mut gateway, 1_500);
    let mut click = vec![26, 0, 8, 0];
    click.extend(DUMMY.to_le_bytes());
    click.push(0);
    let menu = send(&mut gateway, &click, 2_000);
    assert!(inners(&menu).iter().any(|p| p.starts_with(&[26, 0, 9, 0])), "the menu");
    let mut choose = vec![26, 0, 10, 0];
    choose.extend(DUMMY.to_le_bytes());
    choose.extend(1_i32.to_le_bytes());
    let offered = send(&mut gateway, &choose, 2_100);
    let offers: Vec<_> = (inners(&offered).into_iter())
        .filter(|p| p.starts_with(&[39, 0, 16]))
        .map(|p| i32::from_le_bytes(p[11..15].try_into().unwrap()))
        .collect();
    assert_eq!(offers, [79]);
}

/// The offer in `loaded` (39/16) answered with Go (39/5).
fn press_go(gateway: &mut Gateway, loaded: &[GatewayOutcome], now_ms: u64) -> GatewayOutcome {
    let offer = (loaded.iter().flat_map(inners))
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the offer");
    let mut go = vec![39, 0, 5];
    go.extend(&offer[3..7]);
    go.extend([255; 8]);
    send(gateway, &go, now_ms)
}

/// Steering into the base's cave opens Ship Selection once a visit; a choice swaps the ship on the
/// pad, and a SelectShip with no window open changes nothing.
#[test]
fn the_caves_window_swaps_the_ship() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let ship = (inners(&go).into_iter())
        .find(|p| p.starts_with(&[94, 0, 9, 0]))
        .expect("the ship");
    let guid = u64::from_le_bytes(ship[4..12].try_into().unwrap());
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let playing: &[u8] = &[94, 0, 2, 0, 10, 0, 0, 0];
    let mut now = 6_300;
    while !inners(&tick(&mut gateway, now)).iter().any(|p| *p == playing) {
        now += 500;
        assert!(now < 30_000, "Playing");
    }
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let dock = &pirates_arena(&content, &entered).docks[0];
    send(&mut gateway, &ship_report(guid, dock.bank), now + 100);
    let [x, _, z] = dock.enter;
    let report = |dx, dz| ship_report(guid, [x + dx, dock.bank[1], z + dz]);
    let window = |p: &[u8]| p.starts_with(&[94, 0, 34, 0, 5, 0, 0, 0]);
    let swapped = |out: &GatewayOutcome| inners(out).iter().any(|p| p.starts_with(&[94, 0, 10, 0]));
    let state = |p: &[u8]| p.starts_with(&[94, 0, 17, 0]) && p[4..12] == guid.to_le_bytes();
    for (key, opens_at_mouth) in [("Juggernaut", false), ("Eel", true), ("Cutlass", false)] {
        let mut select = vec![94, 0, 21, 0];
        select.extend((key.len() as u32).to_le_bytes());
        select.extend(key.as_bytes());
        select.extend(0_u32.to_le_bytes());
        assert!(!swapped(&send(&mut gateway, &select, now + 200)), "no window, no swap");

        // Approach from open water around the island between the pad and cave in Shipwreck Cove.
        for (dx, dz) in [(60.0, -60.0), (25.0, -60.0)] {
            now += 5_000;
            send(&mut gateway, &report(dx, dz), now);
        }
        // At 26 m only the Juggernaut touches the 20 m wash. It need not sail any deeper.
        now += 3_000;
        let mouth = send(&mut gateway, &report(10.0, -24.0), now);
        assert_eq!(inners(&mouth).into_iter().any(window), opens_at_mouth, "choosing {key}");
        let at = if opens_at_mouth { report(10.0, -24.0) } else { report(6.0, -16.0) };
        let opened = if opens_at_mouth {
            mouth
        } else {
            now += 500;
            send(&mut gateway, &at, now)
        };
        let packets = inners(&opened);
        let show = packets.iter().position(|p| window(p)).expect("Ship Selection");
        assert!(packets[..show].iter().any(|p| p.starts_with(&[94, 0, 8, 0])
            && p[4..12] == guid.to_le_bytes() && p[12..16] == 4_u32.to_le_bytes()
            && p.windows(key.len()).any(|w| w == key.as_bytes())), "current choices before Show");
        let again = send(&mut gateway, &at, now + 100);
        assert!(!inners(&again).into_iter().any(window), "once a visit");
        let swap = send(&mut gateway, &select, now + 200);
        assert!(swapped(&swap), "the swap");
        let ship = content.fleet_ship(key).unwrap();
        assert!(inners(&swap).iter().any(|p| {
            p.starts_with(&[94, 0, 9, 0]) && p.windows(key.len()).any(|w| w == key.as_bytes())
        }), "the selected hull");
        assert!(inners(&swap).iter().any(|p| state(p) && p[12..16] == 0x100_u32.to_le_bytes()
            && p[16..20] == ship.health.to_le_bytes()), "held at full health");
        assert!(inners(&swap).iter().any(|p| {
            p.starts_with(&[94, 0, 8, 0]) && p.ends_with(&0xffd7_7373_u32.to_le_bytes())
        }), "the replacement ship retains the red player's flag tint");
        assert!(!swapped(&send(&mut gateway, &select, now + 300)), "the window closed");
        let held = tick(&mut gateway, now + 1_000);
        assert!(!inners(&held).into_iter().any(state), "still held");
        now += 2_000;
        let free = tick(&mut gateway, now);
        assert!(inners(&free).iter().any(|p| state(p) && p[12..16] == [0; 4]), "let go");
        let stale = send(&mut gateway, &at, now + 100);
        assert!(!inners(&stale).into_iter().any(window), "no instant return from the pad");
    }
}

/// The fire button in play: the loaded guns fire, the same frame's repeat does not, the balls come
/// down and the bars hear the guns come back.
#[test]
fn a_broadside_flies_and_splashes() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let ship = (inners(&go).into_iter())
        .find(|p| p.starts_with(&[94, 0, 9, 0]))
        .expect("the ship");
    let guid = u64::from_le_bytes(ship[4..12].try_into().unwrap());
    let mut fire = vec![94, 0, 20, 0];
    fire.extend([0; 16]);
    fire.extend(5_u32.to_le_bytes());
    let count = |out: &GatewayOutcome, sub: u8| {
        inners(out).iter().filter(|p| p.starts_with(&[94, 0, sub, 0])).count()
    };
    assert_eq!(count(&send(&mut gateway, &fire, 2_200), 26), 0, "not in play yet");
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let playing: &[u8] = &[94, 0, 2, 0, 10, 0, 0, 0];
    let mut now = 6_300;
    let mut bars = 0;
    loop {
        let out = tick(&mut gateway, now);
        bars += count(&out, 19);
        if inners(&out).iter().any(|p| *p == playing) {
            break;
        }
        now += 500;
        assert!(now < 30_000, "Playing");
    }
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let dock = pirates_arena(&content, &entered).docks[0].bank;
    send(&mut gateway, &ship_report(guid, dock), now + 100);
    assert_eq!(bars + count(&tick(&mut gateway, now + 150), 19), 1, "the bars start full");
    let cannons = content.opening_ship().cannons.len();
    assert_eq!(count(&send(&mut gateway, &fire, now + 200), 26), cannons, "both broadsides");
    assert_eq!(count(&send(&mut gateway, &fire, now + 216), 26), 0, "held down: still loading");
    let flight = (content.gunnery.flight_seconds * 1000.0) as u64;
    assert_eq!(count(&tick(&mut gateway, now + 200 + flight - 1), 27), 0, "in the air");
    let down = tick(&mut gateway, now + 200 + flight);
    assert_eq!(count(&down, 27), cannons, "in the water");
}

/// The captains come with the match: a ship and a row each, and they sail once Playing has begun.
#[test]
fn the_captains_sail_beside_the_player() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let crew = content.crew(pirates_arena(&content, &entered));
    let seats = crew.len();
    assert!(seats > 0);
    let packets = inners(&go);
    let mut ships = packets.windows(2).filter(|pair| pair[0].starts_with(&[94, 0, 9, 0]));
    let mut player = None;
    for health in std::iter::once(content.opening_ship().health).chain(crew.iter().map(|b| b.ship.health)) {
        let pair = ships.next().expect("each helm spawns before countdown");
        let (ship, state) = (pair[0], pair[1]);
        player.get_or_insert_with(|| u64::from_le_bytes(ship[4..12].try_into().unwrap()));
        assert!(state.starts_with(&[94, 0, 17, 0]));
        assert_eq!(state[4..12], ship[4..12]);
        assert_eq!(state[12..16], 0x100_u32.to_le_bytes(), "held");
        assert_eq!(state[16..20], health.to_le_bytes(), "undamaged");
    }
    assert!(ships.next().is_none());
    let guid = player.unwrap();
    let count: &[u8] = &[94, 0, 7, 0, 1, 0, 0, 0];
    let counted = inners(&go).into_iter().find(|p| p.starts_with(count)).expect("the count");
    assert_eq!(counted[8..12], (seats as u32).to_le_bytes());
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let playing: &[u8] = &[94, 0, 2, 0, 10, 0, 0, 0];
    let mut now = 6_300;
    while !inners(&tick(&mut gateway, now)).iter().any(|p| *p == playing) {
        now += 500;
        assert!(now < 30_000, "Playing");
    }
    let sailing = |out: &GatewayOutcome| {
        inners(out).iter().filter(|p| p.starts_with(&[94, 0, 16, 0])).count()
    };
    assert_eq!(sailing(&tick(&mut gateway, now + 50)), 0, "held until the round begins");
    let dock = pirates_arena(&content, &entered).docks[0].bank;
    let begun = send(&mut gateway, &ship_report(guid, dock), now + 100);
    let states = inners(&begun).iter().filter(|p| p.starts_with(&[94, 0, 17, 0])).count();
    assert_eq!(states, 1 + seats, "every ship is let go");
    tick(&mut gateway, now + 200);
    assert_eq!(sailing(&tick(&mut gateway, now + 500)), seats, "they report");
}

#[test]
fn a_pirates_player_cannot_pass_through_a_placed_rock_to_open_the_cave() {
    use osfr_tools::{obstacles::ZoneObstacles, terrain::Terrain};

    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&dir).unwrap().unwrap();
    let arena = pirates_arena(&content, &entered);
    let dock = &arena.docks[0];
    let [x, _, z] = dock.bank;
    let wall = (x + dock.enter[0]) * 0.5;
    let rock = ZoneObstacles::from_world_triangles(vec![
        [[wall, 40.0, z - 40.0], [wall, 40.0, z + 40.0], [wall, 90.0, z]],
    ], 8.0).unwrap();
    let mesh = fixture.directory.join(format!("zone_{}.obs", arena.zone_id));
    fs::write(mesh, rock.to_bytes()).unwrap();
    gateway.set_terrain(Some(Terrain::load(&fixture.directory).unwrap().into()));
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let ship = inners(&go).into_iter().find(|p| p.starts_with(&[94, 0, 9, 0])).unwrap();
    let guid = u64::from_le_bytes(ship[4..12].try_into().unwrap());
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let mut now = 6_300;
    while !inners(&tick(&mut gateway, now)).contains(&&[94, 0, 2, 0, 10, 0, 0, 0][..]) {
        now += 500;
        assert!(now < 30_000);
    }
    send(&mut gateway, &ship_report(guid, dock.bank), now + 100);
    let blocked = send(&mut gateway, &ship_report(guid, dock.enter), now + 10_000);
    let packets = inners(&blocked);
    let stop = packets.iter().find(|p| p.starts_with(&[94, 0, 11, 0]) && p[4..12] == guid.to_le_bytes())
        .expect("corrected to the safe side");
    assert_eq!(stop[60..64], x.to_le_bytes());
    assert!(!packets.iter().any(|p| p.starts_with(&[94, 0, 34, 0, 5, 0, 0, 0])));
}

/// A forged position past the speed bound opens no window, so it cannot call the ship home.
#[test]
fn a_forged_report_opens_no_ship_selection() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let go = press_go(&mut gateway, &loaded, 2_150);
    let ship = (inners(&go).into_iter())
        .find(|p| p.starts_with(&[94, 0, 9, 0]))
        .expect("the ship");
    let guid = u64::from_le_bytes(ship[4..12].try_into().unwrap());
    send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
    let playing: &[u8] = &[94, 0, 2, 0, 10, 0, 0, 0];
    let mut now = 6_300;
    while !inners(&tick(&mut gateway, now)).iter().any(|p| *p == playing) {
        now += 500;
        assert!(now < 30_000, "Playing");
    }
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let dock = &pirates_arena(&content, &entered).docks[0];
    send(&mut gateway, &ship_report(guid, dock.bank), now + 100);
    // Sail far away over time, then claim the cave in one hop.
    let far = [dock.bank[0] + 2_000.0, dock.bank[1], dock.bank[2]];
    send(&mut gateway, &ship_report(guid, far), now + 60_000);
    let forged = send(&mut gateway, &ship_report(guid, dock.enter), now + 60_100);
    let window: &[u8] = &[94, 0, 34, 0, 5, 0, 0, 0];
    assert!(!inners(&forged).iter().any(|p| p.starts_with(window)));
}

/// Closing the offer leaves the arena before anything started.
#[test]
fn closing_a_pirates_offer_zones_back() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 1059, 2_000);
    for op in [13_u16, 10] {
        send(&mut gateway, &op.to_le_bytes(), 2_100);
    }
    let closed = send(&mut gateway, &[26, 0, 42, 0], 3_000);
    assert!(inners(&closed).iter().any(|p| p.starts_with(&[39, 0, 19])), "the offer closed");
    assert!(tick(&mut gateway, 5_500).began_zoning, "the zone back");
}

/// A quit on the last playable millisecond is a loss. At the deadline the result wins
/// the race against quit or broadside, even if no clock tick arrived first.
#[test]
fn pirates_whistle_precedes_the_next_input() {
    let content = osfr_tools::ship_combat::Content::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content"))
        .unwrap().unwrap();
    for (offset, fire_first) in [(-1_i64, false), (0, false), (1, true)] {
        let fixture = Fixture::new(PLOT);
        let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
        tick(&mut gateway, 1_500);
        play(&mut gateway, 1059, 2_000);
        let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
        let offer = loaded.iter().flat_map(inners).find(|p| p.starts_with(&[39, 0, 16])).unwrap();
        let mut quit = vec![39, 0, 6];
        quit.extend(&offer[3..7]);
        quit.extend([255; 8]);
        press_go(&mut gateway, &loaded, 2_150);
        send(&mut gateway, &[94, 0, 3, 0, 0x1a, 0, 0, 0], 2_200);
        let start = 2_200 + u64::from(content.countdown_seconds) * 1000;
        let started = tick(&mut gateway, start);
        assert!(inners(&started).contains(&&[94, 0, 2, 0, 10, 0, 0, 0][..]));
        let due = start + (content.zone_config["PlayTime"] * 1000.0) as u64;
        let at = due.saturating_add_signed(offset);
        let before = coins(&gateway);
        let mut fire = vec![94, 0, 20, 0];
        fire.extend([0; 16]);
        fire.extend(5_u32.to_le_bytes());
        let first = send(&mut gateway, if fire_first { &fire } else { &quit }, at);
        let packets = inners(&first);
        assert_eq!(packets.contains(&&[94, 0, 2, 0, 12, 0, 0, 0][..]), offset >= 0);
        assert!(!packets.iter().any(|p| p.starts_with(&[94, 0, 26, 0])));
        let after = coins(&gateway);
        if offset < 0 {
            assert_eq!(after, before);
        } else {
            assert!(after >= before + i64::from(content.win_coins));
        }
        send(&mut gateway, &quit, at + 1);
        tick(&mut gateway, at + 2);
        assert_eq!(coins(&gateway), after);
    }
}

/// The X in play ends the match at once: the run closes as a loss, Exiting goes out and the player
/// zones back, unpaid.
#[test]
fn quitting_a_pirates_match_zones_back_unpaid() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    play(&mut gateway, 1059, 2_000);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let offer: Vec<u8> = (loaded.iter().flat_map(inners))
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the offer")
        .to_vec();
    press_go(&mut gateway, &loaded, 2_150);
    let before = coins(&gateway);
    let mut quit = vec![39, 0, 6];
    quit.extend(&offer[3..7]);
    quit.extend([255; 8]);
    let mut ack = quit.clone();
    ack[2] = 7;
    let mut wrong_group = quit.clone();
    wrong_group[7..11].copy_from_slice(&0_i32.to_le_bytes());
    for (i, packet) in [&ack[..], &quit[..7], &wrong_group[..]].into_iter().enumerate() {
        let ignored = send(&mut gateway, packet, 2_200 + i as u64);
        assert!(!inners(&ignored).iter().any(|p| p.starts_with(&[39, 0, 19]) || *p == [94, 0, 2, 0, 13, 0, 0, 0]));
    }
    let left = send(&mut gateway, &quit, 3_000);
    assert!(inners(&left).iter().any(|p| p.starts_with(&[39, 0, 19])), "the run closed");
    assert!(inners(&left).iter().any(|p| *p == [94, 0, 2, 0, 13, 0, 0, 0]), "Exiting");
    // The loss's end screen holds the arena until its Close (the map has a wheel).
    assert!(!tick(&mut gateway, 5_500).began_zoning, "behind the end screen");
    send(&mut gateway, &[26, 0, 42, 0], 6_000);
    assert!(tick(&mut gateway, 6_500).began_zoning, "the zone back");
    assert_eq!(coins(&gateway), before, "a quit pays nothing");

    // Return to the world and play again on the same connection. A delayed quit
    // from the first visit must leave the new offer and its ship usable.
    for op in [13_u16, 10] {
        send(&mut gateway, &op.to_le_bytes(), 6_600);
    }
    assert!(play(&mut gateway, 1059, 7_000).began_zoning);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 7_100));
    let next = loaded.iter().flat_map(inners).find(|p| p.starts_with(&[39, 0, 16])).unwrap();
    assert_ne!(next[3..7], offer[3..7]);
    send(&mut gateway, &quit, 7_125);
    let go = press_go(&mut gateway, &loaded, 7_150);
    assert!(inners(&go).iter().any(|p| p.starts_with(&[94, 0, 9, 0])));
    assert_eq!(coins(&gateway), before, "no payout carried over");
}

/// L963: Play on the Pirate's Plunder row (1059) zones into one of the maps; once it loads the start
/// packets go out (the player's own ship among them) and Play again is the busy refusal. The match
/// then runs on its timeouts and clock alone (a silent client) to Exiting. Its end screen, with
/// the wheel, holds the arena however long the player leaves it up (nothing the server sends
/// closes it), and the player's own Close zones back.
#[test]
fn games_window_play_zones_into_a_pirates_arena() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    pirates_arena(&content, &entered);
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let is_ship = |p: &[u8]| p.starts_with(&[94, 0, 9, 0]);
    assert!(!loaded.iter().flat_map(inners).any(is_ship), "no ship before Go");
    let go = press_go(&mut gateway, &loaded, 2_150);
    let start = inners(&go);
    let first_ship = start.iter().position(|p| is_ship(p)).expect("CreateProxiedShip on Go");
    let camera = start.iter().position(|p| p.starts_with(&[94, 0, 13, 0])).expect("CameraConfig");
    assert!(start[..camera].iter().any(|p| p.starts_with(&[35, 0, 20, 0])), "activate ship combat first");
    assert!(camera < first_ship, "the first drawable ship needs a configured camera");
    assert!(start.iter().any(|p| *p == [94, 0, 4, 0]), "the standings show at once");
    let again = play(&mut gateway, 1059, 2_200);
    assert_eq!(
        chat_text(&again).trim_end(),
        "Finish what you are doing before starting an activity."
    );
    let exiting: &[u8] = &[94, 0, 2, 0, 13, 0, 0, 0];
    let (mut exited, mut board, mut landing) = (None, 0, None);
    let before = coins(&gateway);
    // Three report timeouts, the countdown, PlayTime (540 s), Game Over's timeout and the exit beat.
    for second in 3..=900 {
        let out = tick(&mut gateway, second * 1_000);
        assert!(!out.began_zoning, "no zone back under the end screen");
        board += inners(&out).iter().filter(|p| p.starts_with(&[94, 0, 24, 0])).count();
        if let Some(p) = inners(&out).into_iter().find(|p| p.starts_with(&[39, 0, 45])) {
            landing = Some(wheel_stop(p));
        }
        if inners(&out).iter().any(|p| *p == exiting) {
            exited = Some(second * 1_000);
            break;
        }
    }
    let exit_ms = exited.expect("Exiting");
    assert_eq!(board, 1, "PlayerAwards opens the results board, once");
    // A player who leaves the wheel up for ten minutes is still behind it.
    for later in (exit_ms + 1_000..=exit_ms + 600_000).step_by(30_000) {
        assert!(!tick(&mut gateway, later).began_zoning, "the end screen holds the arena");
    }
    send(&mut gateway, &[26, 0, 42, 0], exit_ms + 601_000);
    assert!(tick(&mut gateway, exit_ms + 601_500).began_zoning, "the player's Close zones back");
    let wheel = match landing.expect("the wheel's landing") {
        WheelStop::Coins(coins) => i64::from(coins),
        WheelStop::Item { .. } => 0,
    };
    assert_eq!(coins(&gateway), before + 10 + wheel, "the content's win_coins once, and a coin slot's");
}

/// An end screen the client never closes holds the arena for the content's
/// `end_screen_timeout_seconds`, then the fallback sends the player back to the world (a client that
/// never answers still gets home).
#[test]
fn an_end_screen_never_closed_falls_back_to_the_world() {
    let fixture = pirates_fixture();
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let hold = u64::from(content.end_screen_timeout_seconds) * 1000;
    let mut run = finish_pirates_match(&fixture, fixture.state(false, true), 2);
    assert!(!tick(&mut run.gateway, run.exit_ms + hold - 1_000).began_zoning, "held to the last second");
    assert!(tick(&mut run.gateway, run.exit_ms + hold).began_zoning, "then the world");
}

/// A Pirate's Plunder fixture with the shipped item tables, so the wheel knows each prize's
/// gender and the prize pays as a released server pays it.
fn pirates_fixture() -> Fixture {
    let fixture = Fixture::new(PLOT);
    let release = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
    for file in ["item-table.json", "item-table-supplement.json"] {
        fs::copy(release.join(file), fixture.directory.join(file)).expect(file);
    }
    fixture
}

#[derive(Clone, Copy)]
struct PirateItem {
    gender: i64,
    members: bool,
    icon_tint: i32,
}

/// Read the shipped client table independently of the gameplay inventory.
fn item_rows() -> std::collections::HashMap<i32, PirateItem> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release/item-table.json");
    let table: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let column = |name: &str| (table["columns"].as_array().unwrap().iter()).position(|c| c == name);
    let (gender, flags) = (column("GenderUsage").unwrap(), column("Flags").unwrap());
    let tint = column("IconData.TintId").unwrap();
    let members = (table["flags"].as_array().unwrap().iter())
        .position(|f| f == "MembersOnly")
        .unwrap();
    (table["rows"].as_array().unwrap().iter())
        .map(|row| {
            let id = i32::try_from(row[0].as_i64().unwrap()).unwrap();
            let flags = row[1][flags].as_i64().unwrap();
            let item = PirateItem {
                gender: row[1][gender].as_i64().unwrap(),
                members: flags >> members & 1 == 1,
                icon_tint: i32::try_from(row[1][tint].as_i64().unwrap()).unwrap(),
            };
            (id, item)
        })
        .collect()
}

/// Where a 39/45 stops the wheel, read in the order `009b9700` reads it: the 15-byte header (the
/// family, sub, run, -1, game), then one RewardBundleBase through `008e7930`: the flag byte,
/// coins (+0x50) and five more words, the multiplier, two words, two guids, icon and name (61
/// bytes in all), the entry count, each entry's type word and body, a trailing word. One Item
/// entry (`0103c460`, 34 bytes: hidden, icon, tint, name, quantity, item id, ...) is the item the
/// wheel stops on (`StopMiniGameLootWheelAt` `009b6da0` matches it against the preview's
/// entries); no entry and coins stops it on the coin slot after them.
#[derive(Debug, PartialEq)]
enum WheelStop {
    Item { icon_id: i32, icon_tint: i32, name_id: i32, item_id: i32, quantity: i32 },
    Coins(i32),
}

fn wheel_stop(packet: &[u8]) -> WheelStop {
    assert_eq!(packet[..3], [39, 0, 45]);
    let bundle = &packet[15..];
    let word = |bytes: &[u8], at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    match word(bundle, 61) {
        0 => {
            assert_eq!(bundle.len(), 61 + 4 + 4, "the head, the count and the trailing word");
            WheelStop::Coins(word(bundle, 1))
        }
        1 => {
            assert_eq!(word(bundle, 65), 1, "an Item entry");
            assert_eq!(bundle.len(), 61 + 4 + 4 + 34 + 4, "one Item entry, then the trailing word");
            let body = &bundle[69..69 + 34];
            WheelStop::Item {
                icon_id: word(body, 1),
                icon_tint: word(body, 5),
                name_id: word(body, 9),
                quantity: word(body, 13),
                item_id: word(body, 17),
            }
        }
        count => panic!("a landing with {count} entries"),
    }
}

/// A boy (1) or a girl (2), as the client sends the identity.
fn pirate_identity(fixture: &Fixture, gender: i32) -> osfr_tools::identity::CharacterIdentity {
    use osfr_tools::identity::{CharacterIdentity, NativeCreation};
    CharacterIdentity {
        guid: Gateway::reference_state(&fixture.reference).unwrap().guid,
        first_name: "Ari".into(),
        last_name: "Vale".into(),
        model: 1,
        head: "head.adr".into(),
        hair: "hair.adr".into(),
        model_customization: String::new(),
        face_paint: "none".into(),
        skin_tone: "skin".into(),
        eye_color: 262,
        hair_color: 116,
        gender,
        creation: NativeCreation {
            first_name: "Ari".into(),
            last_name: "Vale".into(),
            temporary_first_name: String::new(),
            temporary_last_name: String::new(),
            choices: [0; 21],
        },
        attachments: Vec::new(),
    }
}

/// A silent client's whole Pirate's Plunder match, as `gender` on `state`, from Play to the run's
/// end at Exiting.
struct PiratesFinish {
    gateway: Gateway,
    /// The map Play picked, by its index in the shipped content.
    arena: usize,
    offer: Vec<u8>,
    /// The packets of the tick that sent Exiting: the run's end.
    end: Vec<Vec<u8>>,
    /// Every chat line on the way.
    chat: String,
    exit_ms: u64,
    coins_before: i64,
}

fn finish_pirates_match(fixture: &Fixture, state: GameplayState, gender: i32) -> PiratesFinish {
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let mut gateway = fixture.gateway_at(state, &fixture.node, 60.0);
    gateway.set_identity(pirate_identity(fixture, gender)).unwrap();
    tick(&mut gateway, 1_500);
    let entered = play(&mut gateway, 1059, 2_000);
    let map = pirates_arena(&content, &entered);
    let arena = content.arenas.iter().position(|a| a.scene == map.scene).unwrap();
    let loaded = [13_u16, 10].map(|op| send(&mut gateway, &op.to_le_bytes(), 2_100));
    let offer: Vec<u8> = (loaded.iter().flat_map(inners))
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the offer")
        .to_vec();
    let coins_before = coins(&gateway);
    press_go(&mut gateway, &loaded, 2_150);
    let mut chat = String::new();
    for second in 3..=900 {
        let out = tick(&mut gateway, second * 1_000);
        chat.push_str(&chat_text(&out));
        if inners(&out).iter().any(|p| *p == [94, 0, 2, 0, 13, 0, 0, 0]) {
            let end = inners(&out).into_iter().map(<[u8]>::to_vec).collect();
            let exit_ms = second * 1_000;
            return PiratesFinish { gateway, arena, offer, end, chat, exit_ms, coins_before };
        }
    }
    panic!("no Exiting");
}

impl PiratesFinish {
    fn packet(&self, sub: u8) -> Option<usize> {
        self.end.iter().position(|p| p.starts_with(&[39, 0, sub]))
    }

    /// The map's prizes the offer's preview lists (each found as its Item entry's type word and
    /// first fields, the `0103c460` order), and the preview's coin field: the bundle's head starts
    /// 65 bytes before its first entry (61 head bytes, then the count).
    fn shown(
        &self,
        map: &osfr_tools::ship_combat::Arena,
        rows: &std::collections::HashMap<i32, PirateItem>,
    ) -> (Vec<i32>, i32) {
        let mut found = Vec::new();
        for prize in &map.prizes {
            let mut entry = 1_u32.to_le_bytes().to_vec();
            entry.push(0);
            let tint = rows[&prize.item_id].icon_tint;
            for word in [prize.icon_id, tint, prize.name_id, 1, prize.item_id] {
                entry.extend(word.to_le_bytes());
            }
            if let Some(at) = self.offer.windows(entry.len()).position(|w| w == entry.as_slice()) {
                found.push((at, prize.item_id));
            }
        }
        found.sort();
        let first = found.first().expect("the preview lists prizes").0;
        let head = first - 65;
        let count = i32::from_le_bytes(self.offer[first - 4..first].try_into().unwrap());
        assert_eq!(count as usize, found.len(), "the preview's entry count");
        let coins = i32::from_le_bytes(self.offer[head + 1..head + 5].try_into().unwrap());
        (found.into_iter().map(|(_, id)| id).collect(), coins)
    }

    fn owned(&self, item_id: i32) -> u64 {
        (gameplay_json(&self.gateway)["inventory"]["items"].as_array().unwrap().iter())
            .filter(|item| item["definition_id"].as_i64() == Some(i64::from(item_id)))
            .map(|item| item["count"].as_u64().unwrap())
            .sum()
    }
}

/// A finished match spins its own map's wheel, for a boy and for a girl. The offer's preview
/// shows eight of the map's items, only those the player's gender wears (the client table's
/// GenderUsage), none of them members-only clothing, and the Coins slot (the preview's coin
/// field). Any place reports the win (39/18 status 1, which the wheel needs), and the run's end
/// lands the wheel (39/45) between the scores (39/47) and the close (39/19), on one of the items
/// shown, which is in the bag, or on the coin slot, which pays its coins beside the match's.
/// The client's 39/46 after the spin pays nothing more.
#[test]
fn a_finished_pirates_match_spins_its_maps_wheel_for_a_boy_and_a_girl() {
    let fixture = pirates_fixture();
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    let rows = item_rows();
    let row = |id: i32| *rows.get(&id).unwrap_or_else(|| panic!("item {id} in the client table"));
    for gender in [1, 2] {
        let mut run = finish_pirates_match(&fixture, fixture.state(false, true), gender);
        let map = &content.arenas[run.arena];
        let (shown, coins) = run.shown(map, &rows);
        let wears = |id: &i32| row(*id).gender == 0 || row(*id).gender == i64::from(gender);
        let fitting: Vec<i32> = map.prizes.iter().map(|p| p.item_id).filter(wears).collect();
        assert_eq!(shown.len(), fitting.len().min(8), "gender {gender}: eight of the rows they wear");
        assert!(shown.iter().all(wears), "gender {gender}: only their own rows: {shown:?}");
        assert_eq!(coins, map.wheel_coins as i32, "gender {gender}: the Coins slot");
        for id in &shown {
            let item = row(*id);
            assert!(item.gender == 0 || !item.members, "gender {gender}: {id} is a wearable a non-member can wear");
        }
        let (result, scores, wheel, close) = (run.packet(18), run.packet(47), run.packet(45), run.packet(19));
        assert_eq!(run.end[result.unwrap()][15], 1, "gender {gender}: status 1 at any place");
        assert!(scores < wheel && wheel < close, "39/47, 39/45, 39/19: {scores:?} {wheel:?} {close:?}");
        let paid = coins_paid(&run);
        match wheel_stop(&run.end[wheel.unwrap()]) {
            WheelStop::Item { icon_id, icon_tint, name_id, item_id, quantity } => {
                assert!(shown.contains(&item_id), "gender {gender}: one of the items shown");
                assert_eq!(icon_tint, row(item_id).icon_tint, "landing uses the same tint as the preview");
                let prize = map.prizes.iter().find(|p| p.item_id == item_id).unwrap();
                assert_eq!((icon_id, name_id, quantity), (prize.icon_id, prize.name_id, 1));
                assert_eq!(run.owned(item_id), 1, "gender {gender}: the prize is in the bag");
                assert_eq!(paid, i64::from(content.win_coins), "the match's coins alone");
            }
            WheelStop::Coins(landed) => {
                assert!(landed > 0, "the coin slot");
                assert_eq!(paid, i64::from(content.win_coins + map.wheel_coins), "and its coins");
            }
        }
        let mut stopped = vec![39, 0, 46];
        stopped.extend(&run.offer[3..7]);
        stopped.extend([255; 8]);
        send(&mut run.gateway, &stopped, run.exit_ms + 3_000);
        assert_eq!(coins_paid(&run), paid, "the spin's stop pays nothing");
    }
}

fn coins_paid(run: &PiratesFinish) -> i64 {
    coins(&run.gateway) - run.coins_before
}

fn bag_of(fixture: &Fixture, records: usize) -> GameplayState {
    let mut state = fixture.state(false, true);
    fill_inventory(&mut state, records);
    assert_eq!(state.inventory.items.len(), records);
    state
}

/// Item prizes still pay at and above the former limit. Only at the inventory record
/// ceiling does an item spin stop on the coin slot instead, pay its coins and say why.
#[test]
fn a_full_bag_stops_a_pirates_wheel_on_its_coins() {
    let fixture = pirates_fixture();
    let content_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
    let content = osfr_tools::ship_combat::Content::load(&content_dir).unwrap().unwrap();
    for records in [100, 101, MAX_ITEMS - 1] {
        let room = finish_pirates_match(&fixture, bag_of(&fixture, records), 2);
        if let WheelStop::Item { item_id, .. } = wheel_stop(&room.end[room.packet(45).unwrap()]) {
            assert_eq!(room.owned(item_id), 1, "{records} records: the prize fits");
        }
        assert!(!room.chat.contains("bag is full"), "{}", room.chat);
    }
    // Eight of the nine slots are items. A natural coin stop has no refusal notice.
    for _ in 0..20 {
        let run = finish_pirates_match(&fixture, bag_of(&fixture, MAX_ITEMS), 2);
        let map = &content.arenas[run.arena];
        let stop = wheel_stop(&run.end[run.packet(45).expect("a landing")]);
        assert_eq!(stop, WheelStop::Coins(map.wheel_coins as i32));
        assert_eq!(coins_paid(&run), i64::from(content.win_coins + map.wheel_coins));
        assert_eq!(run.gateway.snapshot().gameplay.unwrap().inventory.items.len(), MAX_ITEMS);
        if run.chat.contains("Your bag is full, so the wheel stops on the") {
            return;
        }
    }
    panic!("no refused prize was announced");
}

/// L962: Play on the Easy "Penguin Produce" row (532) offers Tower Defense game 350 with the movie's
/// preload list; its data goes out once, a cleared map (stages 0-10 reported) wins once and pays once,
/// and after the close Play on a Hard row (195) offers game 150.
#[test]
fn games_window_play_opens_a_tower_defense_map() {
    let fixture = Fixture::new(PLOT);
    let mut gateway = fixture.gateway_at(fixture.state(false, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let offered = play(&mut gateway, 532, 2_000);
    let offer = inners(&offered)
        .into_iter()
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("the 39/16 offer")
        .to_vec();
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 350);
    assert!(
        (offer.windows(22)).any(|w| w == b"TowerDefenseAssets.txt"),
        "the movie's preload list, or the start screen stays on Loading..."
    );
    let id = i32::from_le_bytes(offer[3..7].try_into().unwrap());
    let again = play(&mut gateway, 195, 2_050);
    assert_eq!(
        chat_text(&again).trim_end(),
        "Finish what you are doing before starting an activity."
    );
    let started = send(&mut gateway, &frame(5, id, -1), 2_100);
    assert!(said(&started, "towerdefense.gfx"), "the movie launches");
    let data = send(
        &mut gateway,
        &payload(id, "FRServer_ReadyForGameData"),
        2_300,
    );
    assert!(said(&data, "OnGameDataMsg	350"), "the game");
    assert!(said(&data, "OnMapDataMsg	350^350^"), "its map row");
    assert!(said(&data, "OnGameDataCompleteMsg"), "and the start");
    let twice = send(
        &mut gateway,
        &payload(id, "FRServer_ReadyForGameData"),
        2_400,
    );
    assert!(!said(&twice, "OnMapDataMsg"), "the data goes out once");

    let before = coins(&gateway);
    for stage in 0..=10 {
        let text = format!("FRServer_CompletedStage	{stage}");
        send(&mut gateway, &payload(id, &text), 3_000 + stage * 1_000);
    }
    let won = send(&mut gateway, &payload(id, "FRServer_GameWon	4321"), 90_000);
    let result = |out: &GatewayOutcome| {
        (inners(out).into_iter())
            .find(|p| p.starts_with(&[39, 0, 18]))
            .map(<[u8]>::to_vec)
    };
    assert_eq!(result(&won).expect("the result screen")[15], 1, "won");
    let paid = before + 10;
    assert_eq!(coins(&gateway), paid, "the content's win_coins");
    let again = send(&mut gateway, &payload(id, "FRServer_GameWon	4321"), 90_100);
    assert!(result(&again).is_none(), "the verdict is given once");
    assert_eq!(coins(&gateway), paid, "and paid once");
    send(&mut gateway, &payload(id, "FRServer_GameOver"), 90_200);
    send(&mut gateway, &CLOSE, 91_000);
    let next = play(&mut gateway, 195, 92_000);
    let offer = inners(&next)
        .into_iter()
        .find(|p| p.starts_with(&[39, 0, 16]))
        .expect("a new game after the close");
    assert_eq!(i32::from_le_bytes(offer[11..15].try_into().unwrap()), 150);
}

#[test]
fn each_farm_plot_starts_its_own_region_game_and_pays_its_own_produce() {
    for (region, outputs) in REGION_OUTPUTS {
        let game = Game {
            outputs,
            region: Some(region),
            ..PLOT
        };
        let fixture = Fixture::new(game);
        let mut gateway = fixture.ready();
        tick(&mut gateway, 1_500);
        let started = click(&mut gateway, fixture.node.guid, 2_000);
        let named = harvesting::region(region).unwrap();
        assert_eq!(
            started_game(&started),
            (region, named.name_id, named.description_id),
            "plot of game {region}"
        );
        let id = active(&gateway, game).expect("the plot's run is offered") as i32;
        win(&mut gateway, game, id, 2_100);
        assert_eq!(ore(&gateway, game), vec![1; 4], "game {region} produce");
        assert_eq!(ore(&gateway, HARVEST), vec![0; 4], "game 111's produce");
        assert_eq!(
            xp(&gateway, game),
            u64::from(RECONSTRUCTED_CHEF_XP_PER_WIN),
            "game {region} (R) XP"
        );
        send(&mut gateway, &CLOSE, 3_100);

        // The same Chef then clicks a mushroom: the engine is back on game 111, whose produce is
        // paid, and the run ids go on counting from the plot's.
        let saved = gateway.snapshot().gameplay.unwrap();
        let mut again = fixture.gateway_at(saved, &mushroom(), 2.0);
        let started = click(&mut again, mushroom().guid, 4_000);
        assert_eq!(started_game(&started), (111, 100834, 94150));
        assert_eq!(active(&again, HARVEST), Some(i64::from(id) + 1));
        win(&mut again, HARVEST, id + 1, 4_100);
        assert_eq!(ore(&again, HARVEST), vec![1; 4], "game 111 produce");
        assert_eq!(ore(&again, game), vec![1; 4], "the region's produce stays");
    }
}

#[test]
fn a_campaign_without_plot_games_refuses_the_plot_and_keeps_the_mushrooms() {
    let fixture = Fixture::new(PLOT).without_plot_games();
    let mut gateway = fixture.ready();
    let before = gateway.snapshot();
    let before_bytes = serde_json::to_vec(&before).unwrap();
    let refused = click(&mut gateway, fixture.node.guid, 2_000);
    assert_eq!(
        chat_text(&refused).trim_end(),
        "Gathering is not available in this campaign."
    );
    assert!(!refused.gameplay_changed, "the refusal saved");
    assert_eq!(gateway.snapshot(), before);
    assert_eq!(
        serde_json::to_vec(&gateway.snapshot()).unwrap(),
        before_bytes
    );
    assert!(active(&gateway, PLOT).is_none());

    let mut again = fixture.gateway_at(fixture.state(true, true), &mushroom(), 2.0);
    let started = click(&mut again, mushroom().guid, 2_000);
    assert_eq!(started_game(&started).0, 111);
}

/// L934: the Games window ore rows (row, MiniGameData game, the ore it pays, the Miner rank it
/// asks), and every ore the Miner's bars smelt.
/// Row, game, ore, and the ore its first goal asks (the client's "Collect N ... ore!").
const ORE_ROWS: [(u32, i32, i32, u32); 4] = [
    (401, 93, 2740, 10),
    (402, 95, 2741, 10),
    (577, 97, 2742, 8),
    (578, 99, 2743, 6),
];
const ORES: [i32; 5] = [2739, 2740, 2741, 2742, 2743];

/// The handshake a client sends after the 39/16 offer, up to the first level.
fn begin_level(gateway: &mut Gateway, id: i32, base_ms: u64) {
    for (step, packet) in [
        frame(5, id, -1),
        payload(id, "OnConnectMsg"),
        payload(id, "OnStartGameMsg"),
        payload(id, "OnStartLevelMsg"),
    ]
    .iter()
    .enumerate()
    {
        send(gateway, packet, base_ms + 20 * step as u64);
    }
}

/// L934: Tin, Iron, Silver and Gold Mining start from their Games window rows at their Miner
/// rank (a lower Miner is refused and nothing changes), play the shipped board and pay their own
/// ore, once, and no other ore.
#[test]
fn games_window_ore_rows_pay_their_own_ore_at_their_miner_rank() {
    let fixture = Fixture::new(MINING)
        .with_shipped_mining()
        .with_release_items();
    let miner = |xp: u32| {
        let mut state = fixture.state(true, true);
        let profiles = state.profiles.as_mut().unwrap();
        profiles.experience.insert(MINER_PROFILE_ID, xp);
        state
    };
    for (row, game, paid, asked) in ORE_ROWS {
        let mut novice = fixture.gateway_at(miner(0), &fixture.node, 60.0);
        let before = novice.snapshot();
        let refused = play(&mut novice, row, 2_000);
        assert!(
            said(&refused, "Miner rank is too low"),
            "row {row}: {}",
            chat_text(&refused)
        );
        assert_eq!(
            novice.snapshot(),
            before,
            "row {row}: a refused Play changed state"
        );

        let mut gateway = fixture.gateway_at(miner(1_000_000), &fixture.node, 60.0);
        tick(&mut gateway, 1_500);
        let started = play(&mut gateway, row, 2_000);
        assert_eq!(started_game(&started).0, game, "row {row}");
        let id = active(&gateway, MINING).expect("the ore run is offered") as i32;
        begin_level(&mut gateway, id, 2_100);
        let end = finish_shipped_mining(&mut gateway, id, 2_200);
        send(&mut gateway, &payload(id, "OnNextLevelMsg"), end + 100);
        assert_eq!(mining_run(&gateway).phase, Type8Phase::Won, "row {row}");
        for ore in ORES {
            // A tile that falls past a met quota still pays.
            let held = count(&gateway, ore);
            let right = if ore == paid { held >= asked } else { held == 0 };
            assert!(right, "row {row}: ore {ore} holds {held}");
        }
        let paid_state = gateway.snapshot();
        send(&mut gateway, &payload(id, "OnNextLevelMsg"), end + 200);
        assert_eq!(
            gateway.snapshot(),
            paid_state,
            "row {row}: a replayed win paid again"
        );
    }
}

/// L934: Mining Practice (row 1113, game 375) plays to a win and pays nothing: no ore, no job XP.
#[test]
fn mining_practice_finishes_and_pays_nothing() {
    let fixture = Fixture::new(MINING)
        .with_shipped_mining()
        .with_release_items();
    let mut gateway = fixture.gateway_at(fixture.state(true, true), &fixture.node, 60.0);
    tick(&mut gateway, 1_500);
    let started = play(&mut gateway, 1113, 2_000);
    assert_eq!(started_game(&started), (375, 92481, 92528));
    let id = active(&gateway, MINING).expect("the practice run is offered") as i32;
    let before = (
        gameplay_json(&gateway)["inventory"].clone(),
        xp(&gateway, MINING),
    );
    begin_level(&mut gateway, id, 2_100);
    finish_shipped_mining(&mut gateway, id, 2_200);
    send(&mut gateway, &payload(id, "OnNextLevelMsg"), 5_000);
    assert_eq!(mining_run(&gateway).phase, Type8Phase::Won);
    assert_eq!(gameplay_json(&gateway)["mining"]["completed"], json!(1));
    assert_eq!(
        (
            gameplay_json(&gateway)["inventory"].clone(),
            xp(&gateway, MINING)
        ),
        before,
        "practice paid something"
    );
}

/// L934: Chugaroot Farm (row 412, game 113) and Thorny Tillage (row 1036, game 119) start from
/// the Games window with their recovered names; the produce they pay is pinned against the
/// recovered region table in `farm_plots.rs`.
#[test]
fn games_window_starts_chugaroot_and_thorny_harvesting() {
    let fixture = Fixture::new(HARVEST)
        .with_shipped_harvesting()
        .with_release_items();
    for (row, game) in [(412, 113), (1036, 119)] {
        let mut gateway = fixture.gateway_at(fixture.state(true, true), &fixture.node, 60.0);
        tick(&mut gateway, 1_500);
        let started = play(&mut gateway, row, 2_000);
        let region = harvesting::region(game).unwrap();
        assert_eq!(
            started_game(&started),
            (game, region.name_id, region.description_id),
            "row {row}"
        );
        assert!(
            active(&gateway, HARVEST).is_some(),
            "row {row}: no run offered"
        );
    }
}
