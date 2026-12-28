//! Snowball Fighting: H_KE9TDWTU4 at 0s and 140s shows two bonus rows, Blue first,
//! with just the winner checked at the exit. The stopwatch in 6mlYpIzNXhM is still
//! running outside at 204s; don't start or stop a 47/10 challenge countdown here.
//! (R) The wire sequence uses the in-world type 2 (no results card) and a hidden
//! offer like a hosted game. The recordings show the HUD, not the packets.

use super::{GAME, TARGET, Team};
use crate::minigame::{self, Goal, RunMode, RunSpec};
use crate::world_challenge::{TYPE_ID, wire};
use std::io;

// Run-local objective keys, not Global.Text ids. Only the team rows go on the HUD.
const WIN: u32 = 1;
const BLUE: u32 = 2;
const RED: u32 = 3;

pub(crate) fn start(instance: i32) -> io::Result<Vec<Vec<u8>>> {
    let mut spec = RunSpec::empty(GAME as i32, TYPE_ID, RunMode::InWorld);
    spec.hidden_offer = true; // Queue admission already took the place of Go (39/5).
    spec.name_id = 419_545;
    spec.description_id = 420_504;
    let goal = |id, name_id, description_id, bonus| Goal {
        id,
        name_id,
        description_id,
        category: if bonus { 4 } else { 1 },
        bonus,
        stars: 0,
        coins: 0,
        total: if bonus { TARGET } else { 1 },
        failure_condition: false,
        members_only: false,
    };
    spec.objectives = vec![
        goal(WIN, 420_503, 420_504, false),
        goal(BLUE, 420_509, 420_510, true),
        goal(RED, 420_511, 420_512, true),
    ];

    // The hidden offer skips the start screen's row reset. Install the fresh rows
    // before 39/17 opens the HUD, even if the previous activity used the same ids.
    let mut packets = Vec::with_capacity(8);
    packets.push(minigame::info_packet(instance, &spec)?);
    packets.extend(minigame::goal_panel_clear_packets());
    for team in &spec.objectives[1..] {
        packets.push(minigame::goal_row_packet(team));
        packets.push(minigame::goal_activate_packet(team));
    }
    packets.push(minigame::start_ack_packet(instance, spec.game_id));
    Ok(packets)
}

/// The match supplies the new absolute total. Both the panel and the objective
/// record need it before the final check mark replaces the winning count.
pub(crate) fn score(team: Team, hits: u32) -> Vec<Vec<u8>> {
    let id = match team {
        Team::Blue => BLUE,
        Team::Red => RED,
    };
    let hits = hits.min(TARGET);
    let mut packets = Vec::with_capacity(if hits == TARGET { 4 } else { 2 });
    packets.extend(minigame::goal_progress_packets(id, hits));
    if hits == TARGET {
        packets.extend(minigame::goal_done_packets(id));
    }
    packets
}

/// Resolve the private win objective only. No personal score, time award or
/// payout is evidenced; the team totals remain on screen until the player leaves.
pub(crate) fn finished(instance: i32, won: bool) -> io::Result<Vec<Vec<u8>>> {
    let result = if won {
        wire::objective_complete(WIN as i32, 0)
    } else {
        wire::objective_fail(WIN as i32)
    };
    Ok(vec![
        result,
        minigame::game_over_packet(instance, GAME as i32, won, 0, 0, 0)?,
    ])
}

/// On a mid-round quit send `finished(instance, false)` first: removing a
/// started run without 39/18 can leave the client's menus locked.
pub(crate) fn close(instance: i32) -> Vec<Vec<u8>> {
    let mut packets = minigame::goal_panel_clear_packets();
    packets.push(minigame::state_remove_packet(instance, GAME as i32));
    packets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(packet: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(packet[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn queue_admission_opens_two_fresh_bonus_counters_without_a_countdown() {
        let start = start(1234).unwrap();
        let [info, hide, clear, blue, blue_active, red, red_active, go] = start.as_slice() else {
            panic!("expected a hidden offer, panel reset, two counters and immediate start");
        };
        assert_eq!(&info[..3], &[39, 0, 16]);
        assert_eq!(word(info, 3), 1234);
        assert_eq!(word(info, 11), GAME);
        assert_eq!(word(info, 15), 419_545);
        assert_eq!(word(info, 35), 2); // In-world, no results page.
        assert_eq!(info[info.len() - 9], 1); // Hidden offer.
        assert_eq!(word(info, 247), 3); // After the three empty reward bundles.
        assert_eq!(word(info, 255), 420_503);
        assert_eq!(hide.as_slice(), &[47, 0, 5]);
        assert_eq!(&clear[7..clear.len() - 4], b"ObjectiveWindow.Clear");
        assert_ne!(word(blue, 3), word(red, 3));
        for (row, active, offer_at, name) in [
            (blue, blue_active, 251 + 103, 420_509),
            (red, red_active, 251 + 206, 420_511),
        ] {
            assert_eq!(&row[..3], &[47, 0, 1]);
            assert_eq!(word(row, 3), word(info, offer_at));
            assert_eq!(word(row, 11), name);
            assert_eq!(word(info, offer_at + 4), name);
            assert_eq!(word(info, offer_at + 86), 0);
            assert_eq!(word(info, offer_at + 90), TARGET);
            assert_eq!(row[15], 1);
            assert_eq!(word(row, 17), 4);
            assert_eq!(word(row, 22), TARGET);
            assert_eq!(&active[..3], &[45, 0, 1]);
            assert_eq!(word(active, 3), word(row, 3));
            assert_eq!(word(active, 7), TARGET);
        }
        assert_eq!(&go[..3], &[39, 0, 17]);
        assert_eq!(&go[3..], &info[3..15]);
    }

    #[test]
    fn only_the_scoring_row_is_checked_on_the_deciding_hit() {
        let rows = start(1234).unwrap();
        for (team, row) in [(Team::Blue, &rows[3]), (Team::Red, &rows[5])] {
            let id = word(row, 3);
            for hits in [TARGET - 1, TARGET, TARGET + 1] {
                let updates = score(team, hits);
                assert_eq!(updates.len(), if hits < TARGET { 2 } else { 4 });
                for (packet, family) in updates.iter().zip([47, 45, 47, 45]) {
                    assert_eq!(packet[0], family);
                    assert_eq!(word(packet, 3), id);
                }
                for progress in &updates[..2] {
                    assert_eq!(progress[2], 2);
                    assert_eq!(word(progress, 7), hits.min(TARGET));
                }
                for check in &updates[2..] {
                    assert_eq!(check[2], 3);
                }
            }
        }
    }

    #[test]
    fn win_and_loss_keep_scores_until_exit_without_a_wheel_or_scorecard() {
        for won in [false, true] {
            let end = finished(1234, won).unwrap();
            let [goal, over] = end.as_slice() else {
                panic!("only the win objective and round verdict belong at the finish");
            };
            assert_eq!(&goal[..3], &[45, 0, if won { 3 } else { 4 }]);
            assert_eq!(word(goal, 3), WIN);
            assert_eq!(&over[..3], &[39, 0, 18]);
            assert_eq!(word(over, 3), 1234);
            assert_eq!(word(over, 11), GAME);
            assert_eq!(over[15], u8::from(won));
            assert_eq!(&over[16..], &[0; 12]);
            let exit = close(1234);
            assert_eq!(exit[0], [47, 0, 5]);
            assert_eq!(&exit[1][7..exit[1].len() - 4], b"ObjectiveWindow.Clear");
            assert_eq!(&exit[2][..3], &[39, 0, 19]);
            assert_eq!(&exit[2][3..], &over[3..15]);
        }
    }
}
