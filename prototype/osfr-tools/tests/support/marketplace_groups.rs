fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

/// The 66/9 groups as (id, name id, bundle ids), read the way `00b45560` -> `00b3d770` does.
pub fn bundle_groups(packet: &[u8]) -> Vec<(u32, u32, Vec<u32>)> {
    assert_eq!(&packet[..4], &[66, 0, 9, 0], "66/9 header");
    let mut at = 4;
    let count = u32_at(packet, at) as usize;
    at += 4;
    let mut groups = Vec::with_capacity(count);
    for _ in 0..count {
        let key = u32_at(packet, at);
        let id = u32_at(packet, at + 4);
        let name_id = u32_at(packet, at + 8);
        assert_eq!(key, id, "group map key is its id");
        at += 16;
        for _ in 0..2 {
            let length = u32_at(packet, at) as usize;
            at += 4 + length;
        }
        at += 1 + 4;
        let entries = u32_at(packet, at) as usize;
        at += 4;
        let mut bundles = Vec::with_capacity(entries);
        for index in 0..entries {
            assert_eq!(u32_at(packet, at), u32_at(packet, at + 4), "entry key is its bundle id");
            assert_eq!(u32_at(packet, at + 8), index as u32 + 1, "display order");
            bundles.push(u32_at(packet, at));
            at += 12;
        }
        groups.push((id, name_id, bundles));
    }
    assert_eq!(at, packet.len(), "66/9 trailing bytes");
    groups
}

pub fn group(replies: &[Vec<u8>], id: u32) -> Vec<u32> {
    let packet = replies.iter().find(|p| p.starts_with(&[66, 0, 9, 0])).expect("66/9");
    bundle_groups(packet).into_iter().find(|g| g.0 == id).expect("published group").2
}
