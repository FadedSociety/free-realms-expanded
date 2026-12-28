//! Snowball Fighting, family 141. Layout references: Sanctuary (AGPL-3.0),
//! `BaseMatchmakingPacket`, `MatchmakingRequest` and `VehicleGameManager.Queues`.
//! Only the catalogue row is from a retail capture.

use super::{
    JOIN_QUEUE_ID_IN_BODY, Packet141, QueueRow, REQUEST_BODY_LEN, SUB_MATCH_JOIN, cancel_id,
    request_record,
};
use crate::{le, snowfight::QUEUE};

const NAME: u32 = 419_545;
const PARAM1: u32 = 369; // A queue parameter, not the Forging activity with the same number.

/// Fifth row at byte 335 of the demo derby 141/2 capture (frame 41862).
pub fn snow_row() -> QueueRow {
    QueueRow::new(
        QUEUE, NAME, 4, 4, 4, 1, 1, 0, [PARAM1, 0, 0, 0, 0, 0, 0], 419_546, 282, [1, 0], 0, 1,
    )
}

/// Server → client 141/12. Selects the advertised page, not a join.
pub fn snow_select() -> Vec<u8> {
    let mut bytes = Packet141::start(12, 4);
    bytes.extend(QUEUE.to_le_bytes());
    bytes
}

/// 141/4 adds, 141/5 clears. Each recipient gets their own Quick Match row
/// (R), with the client’s individual-request group sentinel.
pub fn snow_record(sub_op: u16, request: u64, guid: u64, since_unix: u64) -> Vec<u8> {
    request_record(sub_op, request, QUEUE, guid, since_unix, -1, PARAM1)
}

/// A nonzero request id doubles as the invitation id (R). Zero would make
/// the client answer an encounter instead. Timeout is in seconds (R).
pub fn snow_invite(request: u64) -> Vec<u8> {
    invitation(request, NAME, 20)
}

/// Close the 141/9 countdown with its original id and no name or time.
pub fn snow_dismiss(request: u64) -> Vec<u8> {
    invitation(request, 0, 0)
}

fn invitation(request: u64, name: u32, seconds: u32) -> Vec<u8> {
    let mut bytes = Packet141::start(9, 24);
    bytes.extend(request.to_le_bytes());
    bytes.extend(0_u64.to_le_bytes()); // unused GUID
    bytes.extend(name.to_le_bytes());
    bytes.extend(seconds.to_le_bytes());
    bytes
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnowRequest {
    /// Raw 141/3 group word. -1 denotes an individual row on display, but
    /// Quick Play can send 0. Resolve leadership and members from the session.
    Join { group_id: i32 },
    Cancel(u64),
    Answer { request: u64, accept: bool },
}

/// Only 141/3 names a queue. Route 141/6 and 141/10 by the session's owned
/// request id, never the client-supplied player GUID or the active season.
pub fn snow_request(inner: &[u8]) -> Option<SnowRequest> {
    let (sub_op, body) = Packet141::split(inner).ok()?;
    match sub_op {
        // The client sends the request without an id, participants or name
        // strings. Neither the timestamp nor the requesting GUID is authority.
        SUB_MATCH_JOIN if body.len() == REQUEST_BODY_LEN => {
            if le::u64(body, 0)? != 0
                || le::u32(body, JOIN_QUEUE_ID_IN_BODY)? != QUEUE
                || le::u32(body, 32)? != PARAM1
                || le::u32(body, 36)? != 0
                || body[48] > 1
                || body[61..] != [0; 8]
            {
                return None;
            }
            Some(SnowRequest::Join { group_id: le::i32(body, 24)? })
        }
        6 => {
            let request = cancel_id(body).ok()?;
            (request != 0).then_some(SnowRequest::Cancel(request))
        }
        // Invitation id, one boolean, then the player's GUID.
        10 if body.len() == 17 && body[8] <= 1 => {
            let request = le::u64(body, 0)?;
            (request != 0).then_some(SnowRequest::Answer { request, accept: body[8] != 0 })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matchmaking::{
        Listings, MatchmakingError, QueueListResponse, QueueStatsResponse, encode_cancel_match_request,
        encode_request_record, join_queue_id,
    };

    const ID: u64 = 0x0123_4567_89ab_cdef;
    const PLAYER: u64 = 0x1234_5678_9abc_def0;

    #[test]
    fn snow_page_uses_the_captured_row_beside_pirates() {
        let pirates = QueueRow::new(41, 427_834, 0, 1, 5, 1, 5, 0, [0; 7], 420_998, 30_449, [0; 2], 0, 0);
        let listings = Listings::from_activities(&[]).unwrap()
            .with_hosted_queue(pirates, (3, 0)).unwrap()
            .with_hosted_queue(snow_row(), (7, 2)).unwrap();
        let bytes = listings.queue_list(PLAYER).unwrap();
        let rows = QueueListResponse::decode(&bytes).unwrap().rows;
        assert_eq!(rows[0].queue_id(), 41);
        assert_eq!(rows[1].wire_dwords, [
            51, 419_545, 4, 4, 4, 1, 1, 0, 369, 0, 0, 0, 0, 0, 0, 419_546, 282, 1, 0,
        ]);
        assert_eq!(&bytes[16 + 78 + 76..], &[0, 1]);
        let stats = QueueStatsResponse::decode(&listings.queue_stats(PLAYER).unwrap()).unwrap();
        assert_eq!(stats.values_a, [3, 7]);
        assert_eq!(stats.values_b, [0, 2]);
        assert!(matches!(listings.with_hosted_queue(snow_row(), (0, 0)), Err(MatchmakingError::InvalidQueue)));
        assert_eq!(snow_select(), [141, 0, 12, 0, 51, 0, 0, 0]);
        assert_eq!(snow_request(&snow_select()), None);
    }

    fn join(group_id: i32) -> [u8; 73] {
        let mut bytes = [0; 73];
        bytes[..4].copy_from_slice(&[141, 0, 3, 0]);
        bytes[16..20].copy_from_slice(&51_u32.to_le_bytes());
        bytes[20..28].copy_from_slice(&PLAYER.to_le_bytes());
        bytes[28..32].copy_from_slice(&group_id.to_le_bytes());
        bytes[36..40].copy_from_slice(&369_u32.to_le_bytes());
        bytes[44..52].copy_from_slice(&1_396_310_000_u64.to_le_bytes());
        bytes[52] = 1;
        bytes
    }

    #[test]
    fn join_preserves_the_group_word_and_checks_the_whole_request() {
        for group_id in [-1, 0, 0x1234_5678] {
            assert_eq!(snow_request(&join(group_id)), Some(SnowRequest::Join { group_id }));
        }
        for other in [41_u32, 369, 733] {
            let mut bytes = join(0);
            bytes[16..20].copy_from_slice(&other.to_le_bytes());
            assert_eq!(snow_request(&bytes), None);
            assert_eq!(join_queue_id(&bytes), Some(other));
        }
        for offset in [0, 4, 36, 40, 52, 65, 69] {
            let mut bytes = join(0);
            bytes[offset] ^= 2;
            assert_eq!(snow_request(&bytes), None, "byte {offset}");
        }
    }

    #[test]
    fn queued_and_cleared_records_keep_the_same_key_player_and_time() {
        for sub_op in [4, 5] {
            let mut expected = join(-1);
            expected[2] = sub_op;
            expected[4..12].copy_from_slice(&ID.to_le_bytes());
            assert_eq!(snow_record(sub_op.into(), ID, PLAYER, 1_396_310_000), expected);
            let pirates = encode_request_record(sub_op.into(), ID, 41, PLAYER, 1_396_310_000);
            assert_eq!(&pirates[28..44], &[0; 16]);
        }
    }

    fn answer(accept: u8) -> Vec<u8> {
        let mut bytes = vec![141, 0, 10, 0];
        bytes.extend(ID.to_le_bytes());
        bytes.push(accept);
        bytes.extend(PLAYER.to_le_bytes());
        bytes
    }

    #[test]
    fn invitation_answer_dismiss_and_cancel_use_the_full_id() {
        let mut expected = vec![141, 0, 9, 0];
        expected.extend(ID.to_le_bytes());
        expected.extend([0; 8]);
        expected.extend(419_545_u32.to_le_bytes());
        expected.extend(20_u32.to_le_bytes());
        assert_eq!(snow_invite(ID), expected);
        expected[20..].fill(0);
        assert_eq!(snow_dismiss(ID), expected);
        assert_eq!(snow_request(&expected), None);
        for accept in [false, true] {
            assert_eq!(snow_request(&answer(accept.into())), Some(SnowRequest::Answer { request: ID, accept }));
        }
        assert_eq!(snow_request(&encode_cancel_match_request(ID)), Some(SnowRequest::Cancel(ID)));
        assert_eq!(snow_request(&answer(2)), None);
        let mut zero = answer(1);
        zero[4..12].fill(0);
        assert_eq!(snow_request(&zero), None);
        assert_eq!(snow_request(&encode_cancel_match_request(0)), None);
    }

    #[test]
    fn truncated_or_extended_client_packets_are_not_actions() {
        for mut bytes in [join(0).to_vec(), answer(1), encode_cancel_match_request(ID)] {
            for end in 0..bytes.len() {
                assert_eq!(snow_request(&bytes[..end]), None, "prefix {end}");
            }
            bytes.push(0);
            assert_eq!(snow_request(&bytes), None);
        }
    }
}
