//! Power-ups on the ground. A kill's drop table and (rc-0136) a paced fight's heal drop both
//! place their pickups through [`EncounterEngine::place_pickup`]; moved out of `encounter.rs`.
//!
//! The client decides none of this: it holds no combat power-up drop chances (its one pickup
//! chance table, `PickupSpawnChanceLoad` `01066cf0`, belongs to the pirate ship battles'
//! `ShipZoneConfigLoad` `010680f0`). It draws the pickup's model (736
//! `powerup_health_buff.adr` for a heart) and plays the pickup effect the server sends.
use super::*;

// ActorCompositeEffectDefinitions.xml: 15093 fires ballistic emitter 16216 for .5 s,
// then starts continuous 16226 at .75 s. A world-position 35/16 leaves that loop
// orphaned. Use the pile's own tag (35/41, 35/42) and the finite 15094 on removal.
const COIN_DROP_EFFECT: i32 = 15093;
const COIN_PICKUP_EFFECT: i32 = 15094;
const COIN_DROP_TAG: i32 = 2; // One tag per actor, as for a fight ally's pose.
const USE_CURSOR: u8 = 17; // Cursors.txt: cursor_interaction_default_use

impl PowerUpDrop {
    fn stop_burst(&mut self, replies: &mut Vec<Vec<u8>>) -> bool {
        if self.burst_until_ms.take().is_none() {
            return false;
        }
        replies.push(wire::detach(self.guid, COIN_DROP_TAG));
        true
    }
}

/// (R) rc-0137 (owner: "no fight dropped a single power-up or heal"): the drop table of an
/// enemy that names none, by its rank, as field enemies drop by theirs (`power_ups.json`: `boss`
/// a guaranteed big heart, `elite` more often, `standard` the rest). An object and a minion (a
/// summoned helper, which must not be farmed) drop nothing.
pub(in crate::encounter) fn rank_table(rank: Rank) -> Option<String> {
    let table = match rank {
        Rank::Object | Rank::Minion => return None,
        Rank::Normal => "standard",
        Rank::Tough | Rank::Elite => "elite",
        Rank::Boss | Rank::DungeonBoss | Rank::NamedBoss | Rank::WorldBoss => "boss",
    };
    Some(table.to_owned())
}

impl EncounterEngine {
    /// Heal `percent` of max health and show the "+N" number. Says nothing when
    /// nothing was healed (full health, or knocked out: healing never revives).
    fn heal_with_number(&mut self, percent: u32, out: &mut EncounterOutcome) {
        let before = self.state.player_health;
        let replies = self.heal_player_percent(percent);
        let healed = self.state.player_health.saturating_sub(before) as i32;
        if healed > 0 {
            out.replies.extend(replies);
            let player = self.me();
            let (max, current) = (self.max_health as i32, self.state.player_health as i32);
            out.replies.push(wire::hitpoints(
                player, player, true, max, current, healed, false,
            ));
            out.changed = true;
        }
    }

    /// Another player's big heart: heal this player by the same percent.
    pub fn receive_group_heal(&mut self, percent: u32) -> EncounterOutcome {
        let mut out = EncounterOutcome::default();
        self.heal_with_number(percent.min(100), &mut out);
        out
    }

    /// The player is in `zone` now. Pickups left in another zone are gone from
    /// the client already, so forget them (no removal packets).
    pub fn enter_zone(&mut self, zone: u32) {
        if self.pickup_zone.is_some_and(|previous| previous != zone) {
            self.pickups.clear();
        }
        self.pickup_zone = Some(zone);
    }

    /// How many ground pickups this session still holds (tests and diagnostics).
    pub fn pickup_count(&self) -> usize {
        self.pickups.len()
    }

    /// Roll `table` for one participant of the kill and spawn each drop as a
    /// pickup actor. An unknown table, no loaded file or a full ground drops
    /// nothing. With several participants every chance is scaled by the file's
    /// group multiplier. `coin_piles` false skips coin piles (a field kill that already paid its
    /// coins straight to the wallet).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn drop_power_ups(
        &mut self,
        table: &str,
        kill: (u64, u64),
        at: [f32; 3],
        now_ms: u64,
        participants: usize,
        coin_piles: bool,
        out: &mut EncounterOutcome,
    ) {
        let Some(power_ups) = self.power_ups.clone() else {
            return;
        };
        let (Some(table), Some(rng)) = (power_ups.table(table), self.power_up_rng.as_mut()) else {
            return;
        };
        let scale = if participants > 1 {
            power_ups.group_chance_multiplier()
        } else {
            1.0
        };
        let kinds = power_ups::roll_scaled(table, rng, scale);
        // Centre the coin burst on the defeated actor even when a heart rolled first.
        // Swap only ground slots, not the order in which drops take the remaining capacity.
        let centre = if coin_piles && kinds.len() > 1 {
            kinds
                .iter()
                .position(|id| power_ups.kind(id).is_some_and(|k| k.coins_by_tier.is_some()))
        } else {
            None
        };
        for (i, kind_id) in kinds.into_iter().enumerate() {
            if self.pickups.len() >= power_ups.pickup.max_alive_per_instance as usize {
                break;
            }
            let kind = power_ups.kind(kind_id);
            if !coin_piles && kind.is_some_and(|k| k.coins_by_tier.is_some()) {
                continue;
            }
            // A paced fight's hearts all come out of its heal budget (`pacing.rs`).
            let heal = kind.and_then(|k| k.heal_pct_max).unwrap_or(0);
            if !self.paced_heart_fits(heal) {
                continue;
            }
            let slot = match centre {
                Some(c) if i == c => 0,
                Some(c) if i == 0 => c,
                _ => i,
            };
            if self.place_pickup(&power_ups, kind_id, slot, kill, at, now_ms, out) {
                self.charge_paced_heart(heal);
            }
        }
    }

    /// Spawn one pickup of `kind_id` beside `at` (the `i`th of its kill, side by side). False
    /// for an unknown kind or a full ground.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_pickup(
        &mut self,
        power_ups: &PowerUps,
        kind_id: &str,
        i: usize,
        kill: (u64, u64),
        at: [f32; 3],
        now_ms: u64,
        out: &mut EncounterOutcome,
    ) -> bool {
        let Some(kind) = power_ups.kind(kind_id) else {
            return false;
        };
        if self.pickups.len() >= power_ups.pickup.max_alive_per_instance as usize {
            return false;
        }
        self.next_pickup += 1;
        let guid = PICKUP_GUID_BASE | self.next_pickup;
        // (R) Several drops from one kill sit side by side, not stacked.
        let position = self
            .ground()
            .snapped([at[0] + i as f32 * 0.8, at[1], at[2]]);
        let coin = kind.coins_by_tier.is_some();
        let actor = Actor {
            guid,
            definition_id: 0,
            model_id: kind.model_id as i32,
            name_id: if coin { kind.name_id.unwrap_or(0) as i32 } else { 0 },
            name: String::new(),
            texture_alias: String::new(),
            position,
            max_health: 1,
            damage: 0,
            level: 1,
            boss: false,
            stages: Vec::new(),
            summon_below_percent: None,
            skittish: false,
            // (R) Start at the minimum pickup scale, then show the authored pile as
            // the coins fall. Keep the same actor so the burst can be stopped by tag.
            scale: if coin { Some(0.25) } else { kind.scale.map(|s| s as f32) },
            behaviour: None,
            power_up_table: None,
            ..Default::default()
        };
        // Disposition 1 (neutral): 0 is hostile and would be Tab-targeted.
        out.replies.push(self.spawn(&actor, position, 1));
        let burst_until_ms = coin.then(|| {
            out.replies
                .push(wire::attach(guid, COIN_DROP_TAG, COIN_DROP_EFFECT, kill.0));
            // Never keep a pickup in flight past the asset's transition to the idle loop.
            now_ms.saturating_add(u64::from(kind.duration_ms.unwrap_or(500).min(750)))
        });
        self.pickups.push(PowerUpDrop {
            guid,
            kind: kind_id.to_owned(),
            kill,
            position,
            expires_ms: now_ms.saturating_add(u64::from(power_ups.pickup.ttl_ms)),
            burst_until_ms,
            told: false,
        });
        true
    }

    /// A walk-over tick or a 26/8 on one personal coin pile (locale 431547).
    /// Both use the server position, the same deadline and the same consuming grant.
    pub(super) fn tick_power_ups(
        &mut self,
        position: [f32; 3],
        now_ms: u64,
        clicked: Option<u64>,
        out: &mut EncounterOutcome,
    ) {
        if self.pickups.is_empty() {
            return;
        }
        let Some(power_ups) = self.power_ups.clone() else {
            return;
        };
        let mut pickups = std::mem::take(&mut self.pickups);
        pickups.retain_mut(|drop| {
            if clicked.is_some_and(|guid| guid != drop.guid) {
                return true;
            }
            if now_ms >= drop.expires_ms {
                drop.stop_burst(&mut out.replies);
                out.replies.push(remove(drop.guid));
                return false;
            }
            if drop.burst_until_ms.is_some_and(|end| now_ms < end) {
                return true;
            }
            let landed = drop.stop_burst(&mut out.replies);
            let in_reach = if clicked.is_some() {
                distance(position, drop.position) <= wire::OBJECT_REACH as f32
                    && power_ups.kind(&drop.kind).is_some_and(|k| k.coins_by_tier.is_some())
            } else {
                horizontal_distance(position, drop.position) <= power_ups.pickup.radius as f32
            };
            if in_reach
                && self.state.player_health > 0
                && let Some(effect) = self.collect_power_up(drop, &power_ups, out)
            {
                out.replies.push(crate::abilities::effect_packets::encode_remove_gracefully(
                    drop.guid, effect,
                ));
                return false;
            }
            if landed {
                let Some(kind) = power_ups.kind(&drop.kind) else {
                    out.replies.push(remove(drop.guid));
                    return false;
                };
                out.replies.push(crate::consumable_effects::encode_update_scale(
                    drop.guid,
                    kind.scale.unwrap_or(1.0) as f32,
                ));
                out.replies.push(wire::hover(drop.guid, USE_CURSOR));
            }
            true
        });
        self.pickups = pickups;
    }

    /// The removal effect for a consumed pickup. `None` leaves it on the ground
    /// (the player already holds a power-up and this kind is stored, not automatic).
    fn collect_power_up(
        &mut self,
        drop: &mut PowerUpDrop,
        power_ups: &PowerUps,
        out: &mut EncounterOutcome,
    ) -> Option<i32> {
        // A reload that removed the kind just clears the stale pickup.
        let Some(kind) = power_ups.kind(&drop.kind) else {
            return Some(0);
        };
        if !kind.auto {
            if self.held_power_up.is_some() {
                if !drop.told && out.feedback.is_none() {
                    out.feedback = Some(ONE_POWER_UP_TEXT.into());
                    drop.told = true;
                }
                return None;
            }
            self.held_power_up = Some(drop.kind.clone());
        }
        if let Some(percent) = kind.heal_pct_max {
            self.heal_with_number(percent, out);
            if kind.group {
                out.group_heal = Some(GroupHeal {
                    percent: percent.min(100),
                    kill: drop.kill,
                });
            }
        }
        if let Some(energy) = kind.energy {
            self.energy = self
                .energy
                .saturating_add(energy as i32)
                .min(self.rules.energy.max);
            out.replies.push(crate::abilities::build_energy(
                self.energy,
                self.rules.energy.max,
            ));
        }
        // A40: a coin pile pays its tier's coins through the reward path (wallet, booster, 38/19).
        let coins = (kind.coins_by_tier.as_ref()).and_then(|t| t.get(self.battle_tier() - 1));
        if let Some(&coins) = coins {
            out.rewards.push(EncounterReward {
                coins,
                ..Default::default()
            });
            self.fight_state.pile_coins = self.fight_state.pile_coins.saturating_add(coins);
            return Some(COIN_PICKUP_EFFECT);
        }
        out.replies.push(composite_effect(self.me(), POWER_UP_PICKUP_EFFECT, drop.position));
        Some(0)
    }

    /// Coins this player has picked up from coin piles this session, before any booster. A
    /// pile's coins are random, so a check of what a fight pays leaves them out.
    pub fn pile_coins(&self) -> u32 {
        self.fight_state.pile_coins
    }

    /// Where the health pickups lying in this run stand (the simulator steps onto them).
    pub(super) fn health_pickups(&self) -> Vec<[f32; 3]> {
        let Some(power_ups) = self.power_ups.as_ref() else {
            return Vec::new();
        };
        (self.pickups.iter())
            .filter(|d| (power_ups.kind(&d.kind)).is_some_and(|k| k.heal_pct_max.is_some()))
            .map(|d| d.position)
            .collect()
    }
}

impl EncounterEngine {
    /// The pickups still on the ground, removed from the client. Leaving a run does not always
    /// wipe them: a tester's frame showed coin piles from earlier kills still floating after
    /// leaving Cracked Claw Caverns mid-run (tester notes, dungeons 10). They are the client's
    /// actors until now, so removing them is safe before the zone change.
    pub(in crate::encounter) fn remove_pickups(&mut self, replies: &mut Vec<Vec<u8>>) {
        for mut drop in self.pickups.drain(..) {
            drop.stop_burst(replies);
            replies.push(remove(drop.guid));
        }
    }
}
