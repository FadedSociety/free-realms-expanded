//! Native 26/8 actor click and 26/10 radial selection. Never interpret a
//! client-supplied number as an item, effect, animation or other player's lot.
use super::*;
use crate::boombox::{FixtureMusic, Playback};

// hsg_jukebox_01, hsg_stereo_01 and hsg_dance_floor_deluxe_01 bind the
// player's own radio to amb_loop_01..07 and off to amb_loop_10. Labels R.
const CHANNELS: [i32; 8] = [421187, 421196, 421197, 421202, 421198, 421199, 421201, 429889];

fn radio_menu(actor: u64) -> Vec<u8> {
    let mut packet = vec![26, 0, 9, 0];
    packet.extend(actor.to_le_bytes());
    packet.push(0);
    packet.extend((CHANNELS.len() as i32).to_le_bytes());
    for (index, label) in CHANNELS.iter().enumerate() {
        for value in [index as i32 + 1, 0, *label, 0, 0, 0, 0] {
            packet.extend(value.to_le_bytes());
        }
    }
    packet.extend([0, 0, 0, 0, 1, 0]);
    packet
}

impl Gameplay {
    pub(in crate::gameplay) fn fixture_interaction(
        &mut self, inner: &[u8], at: &CharacterState, now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let (actor, choice) = match inner {
            [26, 0, 8, 0, ..] => {
                let Ok(click) = npc_interaction::decode_npc_interact_26_8(inner) else { return Ok(None) };
                if let Some(session) = &mut self.housing { session.radio_menu = None; }
                (click.target, None)
            }
            [26, 0, 10, 0, ..] if inner.len() == 16 => {
                let Some((target, since)) = self.housing.as_mut().and_then(|s| s.radio_menu.take()) else { return Ok(None) };
                if crate::le::u64(inner, 4) != Some(target) { return Ok(None); }
                if now_ms.saturating_sub(since) > 30_000 { return Ok(Some(Outcome::default())); }
                (target, crate::le::i32(inner, 12))
            }
            _ => return Ok(None),
        };
        let Some(session) = self.housing.as_ref() else { return Ok(None) };
        let Some(house) = session.house else { return Ok(None) };
        if session.loading() || session.editing()
            || session.scene.as_ref().is_none_or(|scene| scene.id as u32 != at.zone_id)
        { return Ok(None); }
        let Some((item, position)) = session.service.reachable_fixture(at.guid, house, actor, at.position) else {
            return Ok(None);
        };
        let mut out = Outcome::default();
        let action = match item {
            1834 | 16884 | 16911 | 36191 | 77423 | 2730 | 11037 | 16886 => match choice {
                None => {
                    self.housing.as_mut().unwrap().radio_menu = Some((actor, now_ms));
                    out.replies.push(radio_menu(actor));
                    return Ok(Some(out));
                }
                Some(slot @ 1..=7) => Playback::Radio {
                    animation: 2100 + (slot - 1) * 10,
                    // The floor also invites nearby players and pets to dance (R:
                    // use the synchronized standard box steps, not its song).
                    dance: if matches!(item, 2730 | 11037 | 16886) { self.boombox_row(878) } else { None },
                },
                Some(8) => Playback::Off,
                _ => return Ok(Some(out)),
            },
            _ if choice.is_some() => return Ok(Some(out)),
            3067..=3069 | 4977 | 911081 | 911272 | 911277 => return self.timed_fixture(actor, item, at),
            911034 | 911042 => Playback::Piano,
            78580 => {
                // Same timed aura as the carried Toxic Barrel. No dispenser
                // grant: freely placed creative items must not mint inventory.
                use crate::consumable_effects::{Kind, Spec};
                let spec = Spec {
                    kind: Kind::Aura { composite_effect_id: 15974, delay_ms: 0 },
                    duration_ms: 1_800_000, icon_id: 3843, name_id: 5_102_546,
                };
                return Ok(Some(self.apply_consumable_effect(at.guid, at.position, spec, now_ms)
                    .unwrap_or_else(|_| Outcome { replies: vec![chat::system("That effect is unavailable.")], ..Outcome::default() })));
            }
            _ if reactions::handles(item) => {
                let lot = session.service.lot(house).map_err(|e| invalid(format!("{e:?}")))?;
                let s = self.housing.as_mut().unwrap();
                let Some((packets, lot_wide)) = s.reactions.click(actor, item, position, now_ms, &lot, s.service.config()) else {
                    return Ok(None);
                };
                let changes = s.switch_changes.get_or_insert_default();
                if lot_wide {
                    changes.extend_from_slice(&packets);
                } else {
                    out.nearby = packets.clone();
                }
                out.replies = packets;
                return Ok(Some(out));
            }
            9118 | 10398 | 10357 => return self.house_race_start(at, actor, now_ms),
            _ => {
                let Some(row) = self.boombox_row(item) else { return Ok(None) };
                Playback::Box(row)
            }
        };
        self.housing.as_mut().unwrap().music = Some(FixtureMusic { house, actor, position, action });
        Ok(Some(out))
    }

    /// The world publishes the sound only after the gateway commits. A later
    /// edit, pickup or transfer in the same bundle invalidates the click.
    pub fn take_fixture_music(&mut self) -> Option<FixtureMusic> {
        let session = self.housing.as_mut()?;
        let command = session.music.take()?;
        if session.house != Some(command.house) || session.editing() || session.loading() { return None; }
        Some(command)
    }

    /// Publish transient switch state only from a committed interaction.
    pub fn take_house_switch_change(&mut self) -> Option<Vec<Vec<u8>>> {
        self.housing.as_mut()?.switch_changes.take()
    }

    pub fn sync_house_switches(&mut self, source: &Self, replay: bool) -> Vec<Vec<u8>> {
        let (Some(to), Some(from)) = (&mut self.housing, &source.housing) else { return Vec::new() };
        if to.house.is_none() || to.house != from.house { return Vec::new(); }
        to.reactions.clone_from(&from.reactions);
        if replay { to.reactions.replay() } else { Vec::new() }
    }

    pub(in crate::gameplay) fn tick_reactions(&mut self, now_ms: u64, out: &mut Outcome) {
        if let Some(s) = self.housing.as_mut() && s.reactions.due(now_ms) {
            // Every viewer advances the same committed wave on the gateway clock.
            out.replies.extend(s.reactions.tick(now_ms));
        }
    }
}
