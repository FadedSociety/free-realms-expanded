//! Shared soccer match drivers for the suites that play a real match
//! (`soccer_entry`, `soccer_quest_credit`, `soccer_star_chapter`). Test-only.
//!
//! Every helper drives a production seam: `Gameplay::handle_in_world` for the
//! 167/1/2 portal Play, the family-39 lifecycle and the family-76 soccer
//! requests, `Gameplay::initialize_world` for the client's Loaded after the
//! scene change, and `Gameplay::tick` for the authoritative clock whose
//! `tick_world` settles the match. The family-39 envelope is the fishing
//! suites' builder (base constructor `008a4420`: family, subtype, then
//! instance, `-1`, game id).
#![allow(dead_code)]

#[path = "fishing_packets.rs"]
mod fishing_packets;

pub use fishing_packets::lifecycle;

use osfr_tools::{
    character_store::CharacterState,
    gameplay::Gameplay,
    soccer::{self, SoccerPacket},
};

/// 167/1/2 activity-portal Play: activity id, then a zero dword. L095: a shipped soccer game
/// (MiniGameData 42/43/44) is listed as the live Games window row with its name (72/73/18), the
/// id the client names (L952: the Soccer Tutorial 1030 is row 1050); any other id goes out as given.
pub fn play(activity: u32) -> Vec<u8> {
    let listed: u32 = match activity {
        42 => 72,
        43 => 73,
        44 => 18,
        1030 => 1050,
        other => other,
    };
    let mut inner = vec![167, 0, 1, 2];
    inner.extend(listed.to_le_bytes());
    inner.extend(0u32.to_le_bytes());
    inner
}

/// The run instance the server offered in its 39/16.
pub fn offer_instance(replies: &[Vec<u8>]) -> i32 {
    let offer = replies
        .iter()
        .find(|reply| reply.starts_with(&[39, 0, 16]))
        .expect("39/16 soccer offer");
    i32::from_le_bytes(offer[3..7].try_into().unwrap())
}

pub fn position(player: u64, position: [f32; 3]) -> Vec<u8> {
    soccer::encode_inner(&SoccerPacket::UpdatePlayerPos {
        player,
        position,
        tail: [0; 45],
    })
}

pub fn shot(player: u64) -> Vec<u8> {
    soccer::encode_inner(&SoccerPacket::UpdatePlayerState {
        player,
        state: 17,
        aux: 255,
        state_counter: 1,
        // L932: team 0 attacks the -x goal in the first half (the goals are on the x ends).
        vectors: [[-1.0, 0.0, 0.0, 1.0], [0.0; 4], [0.0; 4]],
    })
}

/// Play both regulation halves against the released field players and keepers.
/// Quest-only teams are reached through their own arena, not a forged portal id.
pub fn win_regulation(
    session: &mut Gameplay,
    at: &CharacterState,
    mut now: u64,
    content: &osfr_tools::soccer_entry::Content,
    game: &osfr_tools::soccer_entry::Game,
) -> u64 {
    use osfr_tools::{
        soccer_match::{MatchPhase, STEAL_TACKLE},
        soccer_service::wire_from_inner,
    };
    use std::{collections::BTreeMap, sync::LazyLock};

    static FILE: LazyLock<serde_json::Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../data/content/soccer.json")).unwrap()
    });
    let entry = if game.quest_only {
        content.games().iter().find(|g| {
            !g.quest_only && g.client_script.is_none() && g.arena == game.arena
        }).unwrap()
    } else {
        game
    };
    let action = |state: u8, counter: u32, direction: [f32; 4]| {
        soccer::encode_inner(&SoccerPacket::UpdatePlayerState {
            player: at.guid,
            state,
            aux: 255,
            state_counter: counter,
            vectors: [direction, [0.0; 4], [0.0; 4]],
        })
    };
    let arena = &FILE["arenas"][game.arena.as_deref().unwrap()];
    let config = content.config();
    let mut centre = config.kickoff_spawn;
    centre[0] += arena["delta"][0].as_f64().unwrap() as f32;
    centre[2] += arena["delta"][1].as_f64().unwrap() as f32;
    enter_match(session, at, entry.id, now);
    now += 200;
    let mut position = centre;
    let mut ball = centre;
    let mut holder = None;
    let mut sign = -1.0;
    let mut players = BTreeMap::new();
    let mut next_tackle = 0;
    let mut next_juke = 0;
    let mut shots = 0;
    let mut flank = 1.0;
    session.handle_in_world(&self::position(at.guid, centre), at, now).unwrap();
    for frame in 1..=2400 {
        now += 250;
        let tick = session.tick(at, now).unwrap();
        if let Some(end) = tick.replies.iter().find(|p| p.starts_with(&[39, 0, 18])) {
            let [home, away] = session.soccer_score().unwrap();
            println!("game {}: {home}-{away}, {shots} player shots", game.id);
            assert_eq!(end[11..15], game.id.to_le_bytes());
            assert!(home > away && game.counts(away) && end[15] == 1, "row {}", game.id);
            return now;
        }
        for packet in &tick.replies {
            if !matches!(packet.as_slice(), [76, 0, 1 | 4 | 5 | 11 | 12, 0, ..]) {
                continue;
            }
            match soccer::decode(&wire_from_inner(packet).unwrap()).unwrap().packet {
                SoccerPacket::UpdatePlayerPos { player, position, .. } => {
                    players.insert(player, position);
                }
                SoccerPacket::AcquireBall { holder: id, .. } => holder = Some(id),
                SoccerPacket::FreeBall { position, .. } => {
                    holder = None;
                    ball = position;
                }
                SoccerPacket::UpdateSoccerBall { transform, .. } => {
                    ball = [transform[12], centre[1], transform[14]];
                    holder = None;
                }
                SoccerPacket::UpdateGameState { words } => {
                    sign = if words[1] == 0 { -1.0 } else { 1.0 };
                }
                _ => unreachable!(),
            }
        }
        if session.soccer_phase() != Some(MatchPhase::Running) {
            continue;
        }
        let carrying = holder == Some(at.guid);
        // Goal Stopper is a defensive assignment. Once ahead, keep the
        // ball wide, away from our goal, instead of forcing another shot.
        let [home, away] = session.soccer_score().unwrap();
        let defend = game.max_conceded.is_some() && home > away;
        let target = if carrying && defend {
            if flank * (position[2] - centre[2]) > config.bounds.half_z - 3.0 {
                flank = -flank;
            }
            [centre[0] + sign * 9.0, centre[1], centre[2] + flank * (config.bounds.half_z - 1.0)]
        } else if carrying {
            [centre[0] + sign * 20.0, centre[1], centre[2] + 8.0]
        } else {
            holder.and_then(|id| players.get(&id)).copied().unwrap_or(ball)
        };
        let dx = target[0] - position[0];
        let dz = target[2] - position[2];
        let gap = dx.hypot(dz);
        if carrying && !defend && gap < 3.0 {
            let aim = [
                centre[0] + sign * config.bounds.half_x - position[0],
                0.0, centre[2] - 6.5 - position[2], 1.0,
            ];
            session.handle_in_world(&action(17, frame, aim), at, now).unwrap();
            shots += 1;
            holder = None;
            continue;
        }
        // 8 m/s, the same sprint pace the field bots use.
        let fraction = 2.0 / gap.max(2.0);
        position[0] += dx * fraction;
        position[2] += dz * fraction;
        session.handle_in_world(&self::position(at.guid, position), at, now).unwrap();
        if carrying && frame >= next_juke {
            session.handle_in_world(&action(5, frame, [0.0; 4]), at, now).unwrap();
            next_juke = frame + 8;
        } else if !carrying && holder.is_some() && gap - 2.0 < 1.7 && frame >= next_tackle {
            // Challenge on arrival, not a quarter second after passing the carrier.
            let reply = session.handle_in_world(&action(STEAL_TACKLE, frame, [0.0; 4]), at, now).unwrap();
            if reply.replies.iter().any(|p| p.starts_with(&[76, 0, 11, 0])) {
                holder = Some(at.guid);
                // Save the juke until the 1.5 s protection from winning the ball ends.
                next_juke = next_juke.max(frame + 6);
            }
            // The human slide recovers in 0.8 s, not the field bots' three seconds.
            next_tackle = frame + 4;
        }
    }
    panic!("soccer never settled for row {}", game.id);
}

/// A client's own `GoalMade`; the server refuses it.
pub fn client_goal() -> Vec<u8> {
    soccer::encode_inner(&SoccerPacket::GoalMade { fields: [0, 1, 1] })
}

/// Portal Play through Loaded and the start request. Returns the run instance.
pub fn enter_match(game: &mut Gameplay, character: &CharacterState, activity: u32, at: u64) -> i32 {
    let played = game
        .handle_in_world(&play(activity), character, at)
        .unwrap();
    assert!(played.scene_zoning.is_some(), "Play zones into sg_soccer");
    let loaded = game.initialize_world(character, at + 100).unwrap();
    let instance = offer_instance(&loaded.replies);
    let started = game
        .handle_in_world(&lifecycle(5, instance), character, at + 200)
        .unwrap();
    assert!(
        started
            .replies
            .iter()
            .any(|reply| reply.starts_with(&[41, 0, 2, 0])),
        "shared encounter start"
    );
    instance
}

/// The server-scored goal a real client produces: report the pose, let the
/// server step, then send the sub-14 charged shot. For content whose kickoff
/// is the world origin; see [`shoot_from`].
pub fn shoot(game: &mut Gameplay, character: &CharacterState, at: u64) {
    shoot_from(game, character, at, [0.0; 3]);
}

/// [`shoot`] standing at `kickoff`, the loaded content's kickoff spawn.
pub fn shoot_from(game: &mut Gameplay, character: &CharacterState, at: u64, kickoff: [f32; 3]) {
    game.handle_in_world(&position(character.guid, kickoff), character, at)
        .unwrap();
    game.tick(character, at + 150).unwrap();
    game.handle_in_world(&shot(character.guid), character, at + 150)
        .unwrap();
}

/// Step the authoritative clock until full time settles the match. Returns the
/// settling tick's replies and the tick time. The bound covers the shipped
/// two 180 s halves at the 0.25 s physics step.
pub fn tick_to_full_time(
    game: &mut Gameplay,
    character: &CharacterState,
    mut now: u64,
) -> (Vec<Vec<u8>>, u64) {
    for _ in 0..1_600 {
        now += 250;
        let out = game.tick(character, now).unwrap();
        if out.replies.iter().any(|p| p.starts_with(&[39, 0, 18])) {
            return (out.replies, now);
        }
    }
    panic!("the soccer clock reached full time");
}

/// One full match: Play, start, server goal, full time. Returns the settling
/// tick's replies and its time.
pub fn win_match(
    game: &mut Gameplay,
    character: &CharacterState,
    activity: u32,
    at: u64,
) -> (Vec<Vec<u8>>, u64) {
    enter_match(game, character, activity, at);
    shoot(game, character, at + 200);
    tick_to_full_time(game, character, at + 350)
}
