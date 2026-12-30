//! Housing rating directory codec checks, including the T517 entry probe.
//!
//! Layouts come from the 2014 client: request writer `0x00abfe70` (strings through `0x00911c30`),
//! reply reader `0x00c85530`, list reader `0x00c84e90` and record reader `0x00c83d90`. The
//! meaning of the reply's three strings is reconstructed (R); their order is the client's.
use osfr_tools::housing_rating::{
    Browse, CandidateInfoReply, CandidateInfoRequest, CandidateRatingInfo, DirectoryEntry,
    DirectoryRequest, HOUSING_SYSTEM, MAX_STRING, Page, encode_page, vote_reply,
};

/// One wire string: u32 byte length then UTF-8 bytes (client `0x00911c30`).
fn string(value: &str) -> Vec<u8> {
    let mut out = (value.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(value.as_bytes());
    out
}

/// 174/16 as the client writer lays it out: header, system, candidate id, owner, correlation.
fn request(system: &str, candidate_id: &str, owner: u64, correlation: u64) -> Vec<u8> {
    let mut inner = vec![174, 0, 16];
    inner.extend(string(system));
    inner.extend(string(candidate_id));
    inner.extend(owner.to_le_bytes());
    inner.extend(correlation.to_le_bytes());
    inner
}

fn body(sub: u8) -> Vec<u8> {
    let mut packet = vec![174, 0, sub];
    packet.extend(string("Housing"));
    packet
}

#[test]
fn directory_writers_have_distinct_guid_positions_and_exact_boundaries() {
    let mut publish = body(6);
    for text in ["42", "client name", "Tree House"] {
        publish.extend(string(text));
    }
    publish.extend(77u64.to_le_bytes());
    for text in ["untrusted snapshot", "garden", "trees"] {
        publish.extend(string(text));
    }
    let mut remove = body(7);
    remove.extend(string("42"));
    let mut search = vec![174, 0, 12];
    search.extend(99u64.to_le_bytes());
    search.extend(string("Housing"));
    search.extend(string(" tree "));
    let mut featured = body(20);
    featured.extend(88u64.to_le_bytes());
    let mut browse = body(3);
    browse.extend(3i32.to_le_bytes());
    browse.extend(1i32.to_le_bytes());
    browse.extend(17i32.to_le_bytes());
    browse.extend(string("42"));
    for (mut packet, expected) in [
        (publish, DirectoryRequest::Publish {
            house: 42, owner: 77, name: "Tree House", description: "garden", keywords: "trees",
        }),
        (remove, DirectoryRequest::Remove { house: 42 }),
        (search, DirectoryRequest::Search { correlation: 99, query: "tree" }),
        (featured, DirectoryRequest::Featured { correlation: 88 }),
        (browse, DirectoryRequest::Browse { mode: Browse::New, previous: vec![42] }),
        (request("Housing", "42", 77, 9), DirectoryRequest::Info {
            owner: 77, house: Some(42), correlation: 9,
        }),
    ] {
        assert_eq!(DirectoryRequest::decode(&packet), Some(expected));
        for end in 0..packet.len() {
            assert!(DirectoryRequest::decode(&packet[..end]).is_none());
        }
        packet.push(0);
        assert!(DirectoryRequest::decode(&packet).is_none());
    }
}

#[test]
fn browse_uses_decimal_history_not_its_hash_or_an_incomplete_set() {
    let mut packet = body(3);
    packet.extend(2i32.to_le_bytes());
    packet.extend(2i32.to_le_bytes());
    packet.extend((-1i32).to_le_bytes());
    packet.extend(string("42"));
    packet.extend(42i32.to_le_bytes());
    let mut complete = packet.clone();
    complete.extend(string("1080863910568919041"));
    assert_eq!(DirectoryRequest::decode(&complete), Some(DirectoryRequest::Browse {
        mode: Browse::Friends, previous: vec![42, 1_080_863_910_568_919_041],
    }));
    packet.extend(string("key"));
    assert_eq!(DirectoryRequest::decode(&packet), Some(DirectoryRequest::Browse {
        mode: Browse::Friends, previous: Vec::new(),
    }));
}

#[test]
fn vote_response_includes_the_full_guid_and_result_read_by_the_client() {
    for (accepted, result) in [(true, 1), (false, 0)] {
        assert_eq!(vote_reply(0x0807_0605_0403_0201, accepted),
            [174, 0, 18, 1, 2, 3, 4, 5, 6, 7, 8, result]);
    }
}

#[test]
fn malformed_votes_and_unknown_modes_never_select_a_house() {
    let vote = |id: &str, rating: f32| {
        let mut packet = body(8);
        for text in [id, "comment", "77"] {
            packet.extend(string(text));
        }
        packet.extend(rating.to_le_bytes());
        packet
    };
    assert_eq!(DirectoryRequest::decode(&vote("42", 5.0)),
        Some(DirectoryRequest::Vote { house: 42, voter: 77, stars: 5 }));
    for rating in [f32::NAN, f32::INFINITY, -1.0, 0.0, 3.5, 6.0] {
        assert!(DirectoryRequest::decode(&vote("42", rating)).is_none());
    }
    for id in ["0", "+42", "-42", "42 ", "", "18446744073709551616"] {
        assert!(DirectoryRequest::decode(&vote(id, 4.0)).is_none());
    }
    for (mode, count) in [(4i32, 0i32), (-1, 0), (1, -1), (2, i32::MAX)] {
        let mut packet = body(3);
        packet.extend(mode.to_le_bytes());
        packet.extend(count.to_le_bytes());
        assert!(DirectoryRequest::decode(&packet).is_none());
    }
}

#[test]
fn browse_has_keys_and_total_search_has_neither_and_featured_is_one_record() {
    let row = DirectoryEntry {
        house: 42, property: 25, owner: 88, owner_name: "Alice", name: "Condo", keywords: "forest",
        description: "Peaceful", rating: 3.5, votes: 2,
    };
    let mut expected = string("42");
    expected.extend(string("Alice"));
    expected.extend(string("Condo"));
    expected.extend(88u64.to_le_bytes());
    for text in ["condo_lot", "forest", "Peaceful"] {
        expected.extend(string(text));
    }
    expected.extend(3.5f32.to_le_bytes());
    expected.extend(2f32.to_le_bytes());
    for (kind, sub) in [(Page::Browse, 5), (Page::Search, 13), (Page::Featured, 22)] {
        let mut bytes = vec![174, 0, sub];
        bytes.extend(9u64.to_le_bytes());
        bytes.extend(string("Housing"));
        if sub != 22 {
            bytes.extend(1i32.to_le_bytes());
        }
        if sub == 5 {
            bytes.extend(0i32.to_le_bytes());
        }
        bytes.extend(&expected);
        if sub == 5 {
            bytes.extend(51i32.to_le_bytes());
        }
        assert_eq!(encode_page(kind, 9, std::slice::from_ref(&row), 51).unwrap(), bytes);
    }
}

#[test]
fn the_native_34_byte_request_decodes_field_by_field() {
    let inner = request("Housing", "", 0x1122_3344_5566_7788, 0x99aa_bbcc_ddee_ff00);
    assert_eq!(inner.len(), 34, "2 + 1 + 11 + 4 + 8 + 8");
    assert_eq!(
        CandidateInfoRequest::decode(&inner),
        Some(CandidateInfoRequest {
            system: HOUSING_SYSTEM.to_owned(),
            candidate_id: String::new(),
            owner_guid: 0x1122_3344_5566_7788,
            correlation: 0x99aa_bbcc_ddee_ff00,
        })
    );
}

#[test]
fn malformed_requests_are_refused() {
    let valid = request("Housing", "", 7, 9);
    let mut trailing = valid.clone();
    trailing.push(0);
    let mut wrong_family = valid.clone();
    wrong_family[0] = 173;
    let mut wrong_subtype = valid.clone();
    wrong_subtype[2] = 15;
    let mut short = valid.clone();
    short.truncate(valid.len() - 1);

    let mut oversize = vec![174, 0, 16];
    oversize.extend(257u32.to_le_bytes());
    oversize.extend(vec![b'A'; 257]);

    let mut oversize_candidate = vec![174, 0, 16];
    oversize_candidate.extend(string("Housing"));
    oversize_candidate.extend(257u32.to_le_bytes());
    oversize_candidate.extend(vec![b'A'; 257]);

    let mut bad_utf8 = vec![174, 0, 16];
    bad_utf8.extend(7u32.to_le_bytes());
    bad_utf8.extend([0xff; 7]);

    // The client reader treats a negative length as an error; so does this decoder.
    let mut negative = vec![174, 0, 16];
    negative.extend((-1i32).to_le_bytes());

    for (what, inner) in [
        ("truncated", short),
        ("trailing byte", trailing),
        ("wrong family", wrong_family),
        ("wrong subtype", wrong_subtype),
        ("system over the bound", oversize),
        ("candidate id over the bound", oversize_candidate),
        ("invalid utf-8", bad_utf8),
        ("negative length", negative),
        ("empty", Vec::new()),
    ] {
        assert_eq!(
            CandidateInfoRequest::decode(&inner),
            None,
            "{what}: {inner:02x?}"
        );
    }
}

#[test]
fn an_empty_reply_is_the_header_the_correlation_and_a_zero_count() {
    let reply = CandidateInfoReply {
        correlation: 0x0102_0304_0506_0708,
        candidates: Vec::new(),
    };
    let mut expected = vec![174, 0, 17];
    expected.extend(0x0102_0304_0506_0708u64.to_le_bytes());
    expected.extend(0u32.to_le_bytes());
    assert_eq!(reply.encode_inner().unwrap(), expected);
    assert_eq!(CandidateInfoReply::decode(&expected), Some(reply));
}

#[test]
fn a_one_entry_reply_follows_the_client_reader_order() {
    let candidate = CandidateRatingInfo {
        candidate_id: "house-1".to_owned(),
        owner_name: "owner".to_owned(),
        house_name: "condo".to_owned(),
        rating: 4.5,
        votes: 7,
        has_rating: true,
        can_vote: false,
    };
    let reply = CandidateInfoReply {
        correlation: 9,
        candidates: vec![candidate],
    };
    let mut expected = vec![174, 0, 17];
    expected.extend(9u64.to_le_bytes());
    expected.extend(1i32.to_le_bytes());
    for text in ["house-1", "owner", "condo"] {
        expected.extend((text.len() as i32).to_le_bytes());
        expected.extend(text.as_bytes());
    }
    expected.extend(4.5f32.to_le_bytes());
    expected.extend(7i32.to_le_bytes());
    expected.push(1);
    expected.push(0);
    assert_eq!(reply.encode_inner().unwrap(), expected);
    assert_eq!(CandidateInfoReply::decode(&expected), Some(reply));
}

#[test]
fn malformed_replies_are_refused() {
    let valid = CandidateInfoReply {
        correlation: 1,
        candidates: Vec::new(),
    }
    .encode_inner()
    .unwrap();
    let mut trailing = valid.clone();
    trailing.push(0);
    let mut wrong_subtype = valid.clone();
    wrong_subtype[2] = 16;

    // A count larger than the body can hold is refused before any allocation.
    let mut too_many = vec![174, 0, 17];
    too_many.extend(1u64.to_le_bytes());
    too_many.extend(i32::MAX.to_le_bytes());

    // One record of the one-entry reply is cut short.
    let mut truncated_record = vec![174, 0, 17];
    truncated_record.extend(1u64.to_le_bytes());
    truncated_record.extend(1i32.to_le_bytes());
    truncated_record.extend(4i32.to_le_bytes());
    truncated_record.extend(b"id-1");

    for (what, inner) in [
        ("trailing byte", trailing),
        ("wrong subtype", wrong_subtype),
        ("count larger than the body", too_many),
        ("truncated record", truncated_record),
        ("empty", Vec::new()),
    ] {
        assert_eq!(
            CandidateInfoReply::decode(&inner),
            None,
            "{what}: {inner:02x?}"
        );
    }
}

#[test]
fn an_oversize_string_is_not_encoded() {
    let reply = CandidateInfoReply {
        correlation: 0,
        candidates: vec![CandidateRatingInfo {
            candidate_id: "id".to_owned(),
            owner_name: "owner".to_owned(),
            house_name: "A".repeat(MAX_STRING + 1),
            rating: 0.0,
            votes: 0,
            has_rating: false,
            can_vote: false,
        }],
    };
    assert!(reply.encode_inner().is_err());
}
