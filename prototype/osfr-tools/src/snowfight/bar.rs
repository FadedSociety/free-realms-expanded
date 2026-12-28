//! Snowball Fighting presentation. The match owns charges, deadlines and hit decisions.
use super::{BASIC_MS, RANGE, RECAST_MS, SPECIAL_MS, Special, Team};
use crate::{
    abilities::effect_packets::encode_play_composite_effect,
    base_ui::execute_script,
    encounter::wire,
    opening_abilities::{ability_entry, bar_header, definition},
    power_ups::DEFINITION_BASE,
};
use std::io;

// (R) Match the packed pixels to 9clzUZgtV5E 68/76/82 and H_KE9TDWTU4 16.
// ImageSetMappings type 5, NOT set IDs: event_snowball_fights (5596),
// demo_shield (2764), brawler_rockthrow (869), blue_hot_spring_ice_cube
// (2147), status_silence (1132). The pile icons also appear beside the portrait.
const BASIC_ICON: i32 = 26946;
const SHIELD_ICON: i32 = 11981;
const POWER_ICON: i32 = 2617;
const ICE_ICON: i32 = 9203;
const SILENCE_ICON: i32 = 3835;

// (R) No arena definition IDs recovered. Like the field power-ups, use local
// keys in the temporary range, not locale IDs or the pond's social throw 4656.
// Keep the cast key independent of the team's localized toolbar label.
const BASIC: i32 = DEFINITION_BASE + 419535;
const SHIELD: i32 = DEFINITION_BASE + 438417;
const POWER: i32 = DEFINITION_BASE + 419562;
const FREEZING: i32 = DEFINITION_BASE + 41334;

pub(crate) fn toolbar(
    profile: i32,
    team: Team,
    special: Option<Special>,
    silenced: bool,
) -> io::Result<Vec<Vec<u8>>> {
    if profile <= 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid hotbar profile"));
    }
    let mut replies = Vec::with_capacity(5);
    let mut bar = bar_header(profile);
    let mut add = |id, name, description, icon, range| {
        replies.push(definition(id, name, description, icon, 0));
        ability_entry(&mut bar, id, 0, icon, name, range);
    };
    // PC locale: tutorial 424484 and team actions. (R) Borrow the literal
    // Shield and Freezing Snowball labels (Gloam and Hot Spring, respectively)
    // where no matching arena action string survives, not their descriptions.
    let range = f32::from(RANGE);
    add(BASIC, 419535, 424484, BASIC_ICON, range);
    add(SHIELD, 438417, 7930, SHIELD_ICON, 0.0);
    if let Some(kind) = special {
        let (id, name, icon) = match (team, kind) {
            (Team::Blue, Special::Power) => (POWER, 419562, POWER_ICON),
            (Team::Red, Special::Power) => (POWER, 426503, POWER_ICON),
            (Team::Blue, Special::Freezing) => (FREEZING, 41334, ICE_ICON),
            (Team::Red, Special::Freezing) => (FREEZING, 426507, ICE_ICON),
        };
        add(id, name, 0, icon, range);
    } else {
        // No third binding before pickup or after the second throw. Retail
        // shows no item-stack counter on this ability (9clzUZgtV5E 68–82).
        bar.extend(0_i32.to_le_bytes());
    }
    bar.extend([0; 5 * 4]); // clear the remaining job rows of the eight-slot 36/5
    replies.push(bar);
    // The new slot zero resets the dock. Disable AFTER populating so silence
    // dims the existing icons rather than deleting them (ScriptsBase.lua:5211–5278).
    let command = if silenced {
        "GraphicActionBar.setAllDisabled"
    } else {
        "GraphicActionBar.setAllEnabled"
    };
    replies.push(execute_script(command, &[])?);
    Ok(replies)
}

/// Reapply a live timer after a pickup or silence repaints the bar. The native
/// handler 009cfd60 uses milliseconds; setTimer's third argument is elapsed
/// time (ScriptsBase.lua:5296). Do not restart a minute-long shield on redraw.
pub(crate) fn timer(slot: i32, remaining_ms: u64) -> Vec<u8> {
    timer_at(slot, Some(remaining_ms))
}

fn timer_at(slot: i32, remaining_ms: Option<u64>) -> Vec<u8> {
    let total = match slot {
        0 => BASIC_MS,
        1 => RECAST_MS,
        2 => SPECIAL_MS,
        _ => unreachable!("only active snowfight slots have timers"),
    };
    let elapsed = total.saturating_sub(remaining_ms.unwrap_or(total));
    execute_script("GraphicActionBar.setTimer", &[slot, total as i32, elapsed as i32])
        .expect("fixed timer method and three integer arguments")
}

/// The projectile and any persistent shield are sent separately by the match.
pub(crate) fn cast(guid: u64, slot: i32, special: Option<Special>) -> Vec<Vec<u8>> {
    let id = match (slot, special) {
        (0, _) => BASIC,
        (1, _) => SHIELD,
        (2, Some(Special::Power)) => POWER,
        (2, Some(Special::Freezing)) => FREEZING,
        _ => return Vec::new(),
    };
    // (R) AnimationTypes.xml:699,731: upper-body range attack (the pond
    // launch's 1101) and cast, both allowing the running seen in 6mlYpIzNXhM.
    vec![
        wire::cast(guid, guid, id),
        wire::animation(guid, if id == SHIELD { 1111 } else { 1101 }, false),
        timer_at(slot, None),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aura {
    Shield,
    Freeze,
    Ammo(Special),
    Silence,
}

impl Aura {
    fn label(self) -> (i32, i32) {
        match self {
            Self::Shield => (7930, SHIELD_ICON),
            Self::Freeze => (7932, ICE_ICON),
            Self::Ammo(Special::Power) => (419560, POWER_ICON),
            Self::Ammo(Special::Freezing) => (419568, ICE_ICON),
            Self::Silence => (7929, SILENCE_ICON),
        }
    }

    fn tag(self) -> i32 {
        DEFINITION_BASE + self.label().0
    }
}

/// Owner-only 38/16: the client keys its own buff bar by instance, not GUID.
pub(crate) fn aura(_guid: u64, kind: Aura, ms: u64) -> Vec<Vec<u8>> {
    let (name_id, icon_id) = kind.label();
    vec![wire::tag_add(&wire::Tag { id: kind.tag(), duration_ms: ms, icon_id, name_id })]
}

pub(crate) fn remove(kind: Aura) -> Vec<u8> {
    wire::tag_remove(kind.tag())
}

/// Broadcast loops, separate from private icons so spectators see the same
/// actor and never gain its buffs. ActorCompositeEffectDefinitions.xml:
/// (R) gold sphere 17936 (H_KE9TDWTU4 16), full ice cube 3798 (9clzUZgtV5E 118).
pub(crate) fn visual(guid: u64, kind: Aura, on: bool) -> Vec<u8> {
    let effect = match kind {
        Aura::Shield => 16437,
        Aura::Freeze => 5337,
        _ => unreachable!("only shield and freeze have attached visuals"),
    };
    if on {
        wire::attach(guid, kind.tag(), effect, guid)
    } else {
        wire::detach(guid, kind.tag())
    }
}

pub(crate) fn impact(guid: u64, special: Option<Special>) -> Vec<Vec<u8>> {
    // Zero XYZ selects the victim by GUID (00931d8d). Keep the white land's
    // sound even for Power's larger, particle-only blast (6mlYpIzNXhM 158;
    // ActorCompositeEffectDefinitions.xml:3005,13335). (R) Frozen stays
    // upright in the cube; other hits use the pond knockdown/get-up pair.
    let mut packets = Vec::with_capacity(if special == Some(Special::Power) { 3 } else { 2 });
    packets.push(encode_play_composite_effect(guid, 5236, [0.; 3]));
    if special == Some(Special::Power) {
        packets.push(encode_play_composite_effect(guid, 15799, [0.; 3]));
    }
    let animation = if special == Some(Special::Freezing) { 1401 } else { 1402 };
    packets.push(wire::animation(guid, animation, false));
    packets
}

pub(crate) fn recover(guid: u64) -> Vec<u8> {
    wire::animation(guid, 1403, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{abilities::effect_packets, le};

    const PLAYER: u64 = 0x1234_5678_0000_0009;

    #[test]
    fn replacement_and_exhaustion_clear_job_keys_and_keep_the_active_profile() {
        for (team, special, name) in [
            (Team::Blue, Special::Power, 419562),
            (Team::Red, Special::Freezing, 426507),
        ] {
            let packets = toolbar(43, team, Some(special), true).unwrap();
            // 36/5 CreateToolbarSlot: type 3 spans 41 bytes; slot 2 starts at 94.
            let bar = &packets[3];
            assert!(bar.starts_with(&[36, 0, 5, 0]));
            assert_eq!((le::i32(bar, 4), le::i32(bar, 8)), (Some(43), Some(8)));
            assert_eq!(le::i32(bar, 94 + 16), Some(name));
            assert_eq!(&bar[135..], &[0; 20]);
            assert!(packets[4][7..].starts_with(b"GraphicActionBar.setAllDisabled"));
            for (slot, at) in [(0, 12), (1, 53), (2, 94)] {
                let activation = cast(PLAYER, slot, Some(special));
                assert_eq!(le::u64(&activation[0], 4), Some(PLAYER));
                assert_eq!(le::i32(&activation[0], 28), le::i32(bar, at + 4));
                assert_eq!(le::i32(bar, at + 8), Some(0));
            }
        }
        let empty = toolbar(43, Team::Blue, None, false).unwrap();
        assert_eq!(&empty[2][94..], &[0; 24]);
        assert!(empty[3][7..].starts_with(b"GraphicActionBar.setAllEnabled"));
        assert!(cast(PLAYER, 2, None).is_empty());
        assert!(cast(PLAYER, -1, Some(Special::Power)).is_empty());
    }

    #[test]
    fn cooldown_resumes_at_elapsed_time_instead_of_restarting_on_redraw() {
        for (slot, duration) in [(0, BASIC_MS), (1, RECAST_MS), (2, SPECIAL_MS)] {
            let packets = cast(PLAYER, slot, Some(Special::Freezing));
            let initial = packets.last().unwrap();
            assert!(initial[7..].starts_with(b"GraphicActionBar.setTimer"));
            assert_eq!(le::i32(initial, initial.len() - 12), Some(slot));
            assert_eq!(le::u32(initial, initial.len() - 8), Some(duration as u32));
            assert_eq!(le::i32(initial, initial.len() - 4), Some(0));
            let resumed = timer(slot, 100);
            assert_eq!(le::u32(&resumed, resumed.len() - 4), Some(duration as u32 - 100));
        }
    }

    #[test]
    fn basic_power_and_freeze_affect_only_the_victim_without_health_updates() {
        for special in [None, Some(Special::Power), Some(Special::Freezing)] {
            let hits = impact(PLAYER, special);
            let mut blast = false;
            for packet in &hits {
                assert_eq!(le::u64(packet, 4), Some(PLAYER));
                match &packet[..4] {
                    [35, 0, 16, 0] => blast |= le::i32(packet, 20) == Some(15799),
                    [35, 0, 8, 0] => {}
                    _ => panic!("unexpected non-cosmetic hit packet"),
                }
            }
            assert_eq!(blast, special == Some(Special::Power));
            let pose = if special == Some(Special::Freezing) { 1401 } else { 1402 };
            assert_eq!(le::i32(hits.last().unwrap(), 12), Some(pose));
        }
        let up = recover(PLAYER);
        assert_eq!((le::u64(&up, 4), le::i32(&up, 12)), (Some(PLAYER), Some(1403)));
    }

    #[test]
    fn simultaneous_private_tags_expire_independently_of_actor_loops() {
        let mut tags = std::collections::BTreeSet::new();
        for kind in [
            Aura::Shield, Aura::Freeze, Aura::Silence,
            Aura::Ammo(Special::Power), Aura::Ammo(Special::Freezing),
        ] {
            let packets = aura(PLAYER, kind, 1001);
            let (id, row) = effect_packets::decode_add_effect_tag(&packets[0]).unwrap();
            assert!(tags.insert(id));
            assert_eq!(row.unknown_1, id);
            assert_eq!(row.unknown_7, 2);
            assert!(row.unknown_20 > 0);
            assert_eq!(effect_packets::decode_remove_effect_tag(&remove(kind)).unwrap(), id);
            if matches!(kind, Aura::Shield | Aura::Freeze) {
                let attached = effect_packets::decode_add_composite_effect(&visual(PLAYER, kind, true)).unwrap();
                assert_eq!((attached.guid, attached.tag_id), (PLAYER, id));
                let off = effect_packets::decode_remove_composite_effect(&visual(PLAYER, kind, false)).unwrap();
                assert_eq!(off, (PLAYER, id));
            }
        }
    }
}
