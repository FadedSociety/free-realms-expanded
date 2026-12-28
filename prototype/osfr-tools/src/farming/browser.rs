//! Factory browser packets, including both u16s but no gateway tunnel. Client
//! dispatch 009e9d40, header reader/writer 009e0340/009e6860. The plots,
//! foundations and blueprint updates are separate from these UI messages.

use crate::le;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    SelectSeed {
        item_id: u32,
        foundation: u64,
    },
    Tooltip(u64),
    ListTools,
    EquipTool(u32),
    Create {
        first: Sample,
        second: Option<Sample>,
    },
}

/// Farm-O-Matic sends definition IDs and selected quantities, not stack GUIDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sample {
    pub(crate) item_id: u32,
    pub(crate) quantity: u32,
}

fn sample(body: &[u8]) -> Option<Sample> {
    let item_id = le::i32(body, 0)?;
    let quantity = le::i32(body, 4)?;
    if item_id <= 0 || quantity <= 0 {
        return None;
    }
    Some(Sample {
        item_id: item_id as u32,
        quantity: quantity as u32,
    })
}

/// Refuse unknown, truncated or extended packets. The Lua bindings accept
/// numeric pairs (00bfeea0); FarmOMatic:OnUserEvent has exactly two slots.
pub(crate) fn decode(inner: &[u8]) -> Option<Request> {
    let [188, 0, sub, 0, body @ ..] = inner else {
        return None;
    };
    Some(match (*sub, body.len()) {
        // 009e8c20/009e7020: item first even though Lua passes the GUID first.
        (2, 12) => Request::SelectSeed {
            item_id: le::u32(body, 0)?,
            foundation: le::u64(body, 4)?,
        },
        (5, 8) => Request::Tooltip(le::u64(body, 0)?), // 009e7c00
        (6, 0) => Request::ListTools,                  // 009e7f90
        (7, 4) => Request::EquipTool(le::u32(body, 0)?), // 009e7090; 0 unequips
        // 009e93e0/009e75b0/009e6960: count and two dwords per entry.
        (8, 12 | 20) => {
            let entries = &body[4..];
            if le::u32(body, 0)? as usize != entries.len() / 8 {
                return None;
            }
            Request::Create {
                first: sample(entries)?,
                second: if entries.len() == 16 {
                    Some(sample(&entries[8..])?)
                } else {
                    None
                },
            }
        }
        _ => return None,
    })
}

fn packet(sub: u16, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    out.extend(188u16.to_le_bytes());
    out.extend(sub.to_le_bytes());
    out
}

// 009e0550/009e05b0: signed byte length and category, no terminator.
const FARMING: &[u8] = b"\x07\0\0\0FARMING";

fn open(sub: u16) -> Vec<u8> {
    let mut out = packet(sub, 4 + FARMING.len());
    out.extend_from_slice(FARMING);
    out
}

// FactoryPacketDoUpsell (009d9960/009e0610/009e5f40). CodeStringMappings
// FactoryUpsellTextId_1 and _2 select the cap and membership expiry messages.
pub(crate) enum TrialEnd {
    RankLimit = 1,
    MembershipExpired = 2,
}

pub(crate) fn trial_end(reason: TrialEnd) -> Vec<u8> {
    let mut out = packet(30, 12);
    out.extend((reason as u32).to_le_bytes());
    // 00c6a270 and JobTrialHandler:ShowForFarming use no offer row at zero.
    out.extend(0u32.to_le_bytes());
    out
}

pub(crate) fn tool_shed() -> Vec<u8> {
    open(26)
}

pub(crate) fn farm_o_matic() -> Vec<u8> {
    open(27)
}

/// 009e4ed0/009e6a00: false raises OnBlueprintCreateFailed (locale 434700).
pub(crate) fn create_response(success: bool) -> Vec<u8> {
    let mut out = packet(25, 5);
    out.push(u8::from(success));
    out
}

/// 009e3a00/009e5980: clears the pending selection, optionally shows a string.
pub(crate) fn add_failure(string_id: u32) -> Vec<u8> {
    let mut out = packet(20, 8);
    out.extend(string_id.to_le_bytes());
    out
}

/// 009e04a0/009e5800: only success updates the tool and edit button.
pub(crate) fn equip_tool(success: bool, tool_id: u32) -> Vec<u8> {
    let mut out = packet(23, 9);
    out.push(u8::from(success));
    out.extend(tool_id.to_le_bytes());
    out
}

fn pairs(out: &mut Vec<u8>, rows: &[(u32, u32)]) {
    // Callers bound both counts before allocating the packet.
    out.extend((rows.len() as i32).to_le_bytes());
    for &(key, value) in rows {
        out.extend(key.to_le_bytes());
        out.extend(value.to_le_bytes());
    }
}

/// 009e6620/009e3bb0/009e3c70. The client builds rows from definitions and
/// inventory (009e4570), looks up IsAllowed by blueprint ID (00c64d80), and
/// removes the second map's *values* from the row set (00c65170).
pub(crate) fn seed_browser(
    foundation: u64,
    eligibility: &[(u32, u32)],
    hidden: &[(u32, u32)],
) -> Option<Vec<u8>> {
    // R: use the housing codec's count ceiling for server-supplied maps.
    if eligibility.len().max(hidden.len()) > crate::housing_native::MAX_COUNT {
        return None;
    }
    let mut out = packet(24, 20 + 8 * (eligibility.len() + hidden.len()));
    out.extend(foundation.to_le_bytes());
    pairs(&mut out, eligibility);
    pairs(&mut out, hidden);
    Some(out)
}

/// 009e6e70/009e5100: two GUIDs, locale ID, seconds until harvest and
/// (icon, locale ID) pairs. ToolTipFactoryItem treats negative time as unknown.
pub(crate) fn tooltip(
    npc: u64,
    name_id: u32,
    seconds: f32,
    effects: &[(u32, u32)],
) -> Option<Vec<u8>> {
    // 009e1d70 constructs a ten-entry list; the movie shows the first six.
    if !seconds.is_finite() || effects.len() > 10 {
        return None;
    }
    let mut out = packet(21, 32 + 8 * effects.len());
    out.extend(npc.to_le_bytes()); // R: echo the request in the outer field.
    out.extend(npc.to_le_bytes()); // 009e79c0 matches the inner GUID on hover.
    out.extend(name_id.to_le_bytes());
    out.extend(seconds.to_le_bytes());
    pairs(&mut out, effects);
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tool {
    pub(crate) id: u32,
    pub(crate) housing_id: u32,
    pub(crate) name_id: u32,
    pub(crate) icon_id: u32,
    pub(crate) requirement_id: u32,
    pub(crate) effect_id: u32,
    pub(crate) item_id: u32,
    pub(crate) consumable_id: u32,
    pub(crate) tooltip_id: u32,
    pub(crate) delete_consumables: bool,
    pub(crate) notification: u32,
    pub(crate) hidden: bool,
    pub(crate) fuel_notification: u32,
    pub(crate) stamper: bool,
    pub(crate) hide_if_locked: bool,
    pub(crate) usable: bool,
}

/// FactoryTools farming IDs, including the seed bag used by the stamper.
/// R: 63 shares 58's tool definitions as it shares the plot and rank schedule.
/// Locale 435253–435262 gives the unlock levels for all gated tools.
pub(crate) fn tools(housing_id: u32, rank: u32) -> impl Iterator<Item = Tool> {
    // Tool, name, icon, requirement, consumable, tooltip, notification, fuel.
    [
        (1, 31035, 34961, 968, 15962, 435250, 194, 289),
        (2, 31045, 35054, 968, 15968, 435251, 195, 290),
        (3, 31046, 35063, 968, 15967, 435252, 196, 291),
        (4, 31036, 34958, 970, 0, 435253, 197, 0),
        (5, 31037, 35048, 977, 15969, 435254, 198, 292),
        (6, 31038, 34946, 973, 0, 435255, 199, 0),
        (7, 31039, 35057, 974, 15963, 435258, 200, 293),
        (8, 434670, 35566, 975, 0, 435257, 201, 0),
        (9, 31041, 35072, 972, 15964, 435256, 202, 294),
        (10, 31042, 35045, 981, 15966, 435259, 203, 295),
        (11, 31043, 35060, 979, 77745, 435260, 204, 296),
        (12, 31040, 35357, 987, 15970, 435261, 205, 297),
        (13, 31044, 35051, 984, 15965, 435262, 206, 298),
        (14, 30965, 35553, 968, 0, 0, 254, 0),
        (15, 435540, 36568, 968, 0, 435541, 299, 0),
    ]
    .into_iter()
    .take_while(move |_| matches!(housing_id, 58 | 63))
    .map(
        move |(id, name_id, icon_id, requirement_id, consumable_id, tooltip_id, notification, fuel)| {
            Tool {
                id,
                housing_id,
                name_id,
                icon_id,
                requirement_id,
                effect_id: 0,
                item_id: 0,
                consumable_id,
                tooltip_id,
                delete_consumables: matches!(id, 1 | 5 | 12),
                notification,
                hidden: id == 14,
                fuel_notification: fuel,
                stamper: id == 14,
                hide_if_locked: false,
                usable: rank >= requirement_id - 967,
            }
        },
    )
}

/// 009e7100/009e1010. The key precedes the tool ID, which comes *before*
/// housing ID on the wire (009e8de0). Charges are local inventory lookups
/// by consumable ID in 00a722e0, not an extra count in this message.
pub(crate) fn list_tools(tools: &[Tool]) -> Option<Vec<u8>> {
    if tools.len() > crate::housing_native::MAX_COUNT {
        return None;
    }
    let mut out = packet(22, 8 + 64 * tools.len());
    out.extend((tools.len() as i32).to_le_bytes());
    for tool in tools {
        for value in [
            tool.id,
            tool.id,
            tool.housing_id,
            tool.name_id,
            tool.icon_id,
            tool.requirement_id,
            tool.effect_id,
            tool.item_id,
            tool.consumable_id,
            tool.tooltip_id,
        ] {
            out.extend(value.to_le_bytes());
        }
        out.push(u8::from(tool.delete_consumables));
        out.extend(tool.notification.to_le_bytes());
        out.push(u8::from(tool.hidden));
        out.extend_from_slice(FARMING);
        out.extend(tool.fuel_notification.to_le_bytes());
        out.push(u8::from(tool.stamper));
        out.push(u8::from(tool.hide_if_locked));
        out.push(u8::from(tool.usable));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_writers_use_exact_lengths_and_preserve_full_guids() {
        let guid = 0x8877_6655_4433_2211u64;
        let mut seed = vec![188, 0, 2, 0];
        seed.extend(38715u32.to_le_bytes());
        seed.extend(guid.to_le_bytes());
        let mut hover = vec![188, 0, 5, 0];
        hover.extend(guid.to_le_bytes());
        for (mut bytes, expected) in [
            (
                seed,
                Request::SelectSeed {
                    item_id: 38715,
                    foundation: guid,
                },
            ),
            (hover, Request::Tooltip(guid)),
            (vec![188, 0, 6, 0], Request::ListTools),
            (vec![188, 0, 7, 0, 0, 0, 0, 0], Request::EquipTool(0)),
        ] {
            assert_eq!(decode(&bytes), Some(expected));
            assert_eq!(decode(&bytes[..bytes.len() - 1]), None);
            bytes.push(0);
            assert_eq!(decode(&bytes), None);
        }
    }

    #[test]
    fn create_requires_complete_positive_pairs_matching_the_slot_count() {
        let mut bytes = vec![188, 0, 8, 0, 1, 0, 0, 0, 7, 0, 0, 0, 3, 0, 0, 0];
        let first = Sample {
            item_id: 7,
            quantity: 3,
        };
        assert_eq!(
            decode(&bytes),
            Some(Request::Create {
                first,
                second: None
            })
        );
        bytes.extend([8, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(decode(&bytes), None);
        bytes[4] = 2;
        let second = Some(Sample {
            item_id: 8,
            quantity: 2,
        });
        assert_eq!(decode(&bytes), Some(Request::Create { first, second }));
        assert_eq!(decode(&bytes[..23]), None);
        bytes[20] = 0;
        assert_eq!(decode(&bytes), None);
        bytes[23] = 128;
        assert_eq!(decode(&bytes), None);
    }

    #[test]
    fn tool_rows_keep_the_hidden_stamper_and_gate_the_shovel_at_three() {
        let locked: Vec<_> = tools(63, 2).collect();
        let unlocked: Vec<_> = tools(63, 3).collect();
        assert!(!locked[3].usable && unlocked[3].usable);
        let out = list_tools(&[locked[13], unlocked[3]]).unwrap();
        assert_eq!(&out[..8], &[188, 0, 22, 0, 2, 0, 0, 0]);
        assert_eq!(le::u32(&out, 8), Some(14));
        assert_eq!(le::u32(&out, 12), Some(14));
        assert_eq!(le::u32(&out, 16), Some(63));
        assert_eq!(&out[53..65], b"\x01\x07\0\0\0FARMING");
        assert_eq!(&out[69..72], &[1, 0, 1]);
        assert_eq!(le::u32(&out, 72), Some(4));
        assert_eq!(out.last(), Some(&1));
    }

    #[test]
    fn tooltip_uses_the_hover_guid_inside_and_keeps_unknown_time() {
        let out = tooltip(77, 434696, -1.0, &[(222, 333)]).unwrap();
        assert_eq!(le::u64(&out, 12), Some(77));
        assert_eq!(le::u32(&out, 20), Some(434696));
        assert_eq!(le::f32(&out, 24), Some(-1.0));
        assert_eq!(&out[28..], &[1, 0, 0, 0, 222, 0, 0, 0, 77, 1, 0, 0]);
        assert!(tooltip(77, 0, f32::NAN, &[]).is_none());
        assert!(tooltip(77, 0, 0.0, &[(1, 2); 11]).is_none());
    }
}
