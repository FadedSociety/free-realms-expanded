//! The item bar and the consumable effect stack on `Gameplay` (W146, T474).
//!
//! The stack (`consumable_effects::EffectStack`) is session-only: it is not in the save, so a
//! relog starts with no effects and no buff rows (R, both reference servers do the same).
//! Packets for the owner go to `Outcome.replies`, packets neighbours must see to
//! `Outcome.nearby`; the gateway fans those out through the interest set.
use super::*;
use crate::consumable_effects::{self, Emit, Refusal, Spec};
use crate::item_bar::{EffectKind, use_wire};

/// C3: the high word of a shared potion's group-heal key ('POTI'); kill keys carry enemy guids.
const SHARED_POTION: u64 = 0x504f_5449_0000_0000;

/// `Outcome.changed` follows what a stranger can see (R): the AddPc snapshot a late joiner gets
/// must be refreshed, so a visual change marks the character changed. That is one save per apply
/// or expiry, which is rare. A buff row alone changes nothing visible.
fn outcome_of(emit: Emit) -> Outcome {
    Outcome {
        changed: !emit.to_nearby.is_empty(),
        replies: emit.to_self,
        nearby: emit.to_nearby,
        ..Outcome::default()
    }
}

impl Gameplay {
    fn bar_instance(&self, slot: i32) -> Option<i32> {
        self.item_bar
            .bindings()
            .iter()
            .find(|b| b.slot == slot)
            .map(|b| b.item_instance_id)
    }

    fn bound_definition(&self, instance: i32) -> Option<i32> {
        self.inventory
            .state()
            .items
            .iter()
            .find(|i| i.id == instance)
            .map(|i| i.definition_id)
    }

    /// Only targeted cosmetic bursts need the host's actor view. Battle items validate their
    /// targets separately, and a self/no-target cast keeps the ordinary item-bar behavior.
    pub fn aimed_party_target(&self, inner: &[u8], owner: u64) -> Option<u64> {
        let request = use_wire::decode_client_request_start_ability(inner)?;
        let use_wire::Target::Guid(target) = request.target else { return None };
        if request.bar != use_wire::ITEM_ACTION_BAR_ID || target == 0 || target == owner {
            return None;
        }
        let definition = self.bound_definition(self.bar_instance(request.slot)?)?;
        let row = self.item_bar.effect(definition)?;
        matches!(row.effect, EffectKind::Burst { at_target: true, .. }).then_some(target)
    }

    /// The live effects, for the spawn snapshot of a late joiner.
    pub fn consumable_effects(&self) -> &consumable_effects::EffectStack {
        &self.consumable_effects
    }

    /// Applies a treat, cake or transformation to this player. A refusal changes nothing, so a
    /// caller that spends an item stages with `EffectStack::admits` first and spends only on `Ok`.
    pub fn apply_consumable_effect(
        &mut self,
        guid: u64,
        position: [f32; 3],
        spec: Spec,
        now_ms: u64,
    ) -> Result<Outcome, Refusal> {
        let previous = self.consumable_effects.combat_buff();
        let (_, emit) = self
            .consumable_effects
            .apply(guid, position, spec, now_ms)?;
        let mut out = outcome_of(emit);
        self.sync_consumable_buff(previous, &mut out);
        self.sync_ninja_concealment();
        Ok(out)
    }

    /// Called only for a live, in-range shared prop. Refusal leaves both the player and the
    /// prop unchanged; a successful item grant travels through the ordinary gateway save.
    pub fn take_placed_reward(
        &mut self,
        guid: u64,
        at: [f32; 3],
        reward: crate::placed_cakes::Reward,
        now_ms: u64,
    ) -> Result<Outcome, &'static str> {
        use crate::placed_cakes::Reward;
        if self.is_mounted() || self.blocks(|g| g.start)
            || self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
        {
            return Err("You can't use that right now.");
        }
        match reward {
            Reward::Timed(spec) => self.apply_consumable_effect(guid, at, spec, now_ms)
                .map_err(|_| "That effect is unavailable."),
            Reward::PetTrial { item_id, duration_ms } => {
                if self.blocks(|g| g.pets) || !self.game_rules.policy.pet_trials_enabled {
                    return Err("Pet trials are unavailable here.");
                }
                let spawn = self.pets.start_trial(guid, at, item_id, now_ms.saturating_add(duration_ms), None)?;
                Ok(Outcome {
                    nearby: vec![spawn.clone()],
                    replies: vec![spawn],
                    ..Outcome::default()
                })
            }
            Reward::Item(item_id) => {
                // A dispenser must not mint unusable items or a permanent tool.
                if !self.inventory.has_definition(item_id)
                    || !self.item_bar.effect(item_id).is_some_and(|row| row.single_use)
                {
                    return Err("That item is unavailable.");
                }
                let grant = self.inventory.grant(0, item_id, 1)
                    .map_err(|_| "Make room in your bag first.")?;
                Ok(Outcome { changed: true, replies: grant.replies, ..Outcome::default() })
            }
        }
    }

    /// Expires due effects. With an empty stack this allocates nothing and touches nothing.
    pub(super) fn tick_consumable_effects(&mut self, guid: u64, now_ms: u64, out: &mut Outcome) {
        let previous = self.consumable_effects.combat_buff();
        let emit = self.consumable_effects.tick(guid, now_ms);
        if !emit.is_empty() {
            self.sync_consumable_buff(previous, out);
            self.sync_lure(guid);
            self.sync_ninja_concealment();
            out.absorb(outcome_of(emit));
        }
    }

    /// C3: expiry or cancellation removes the lure even between fishing trips.
    fn sync_lure(&mut self, guid: u64) {
        if !self.consumable_effects.has_lure() {
            let _ = self.fishing.set_lure(guid, None);
        }
    }

    /// A lure needs this character's own line before the bar can spend it or start a cooldown.
    fn lure_refusal(&self, guid: u64, definition: i32, pressed: bool) -> Option<Outcome> {
        if self.fishing.instance_id(guid).is_some() {
            return None;
        }
        crate::fishing_service::FishingService::lure_key_for_item(definition)?;
        let mut replies = vec![crate::chat::system("Use a lure while you are fishing.")];
        if pressed {
            replies.insert(0, crate::abilities::unsupported_cast_failure());
        }
        Some(Outcome {
            replies,
            ..Outcome::default()
        })
    }

    /// 35/33, the buff bar's cancel (client sender `00934740`, one i32 id). Only an effect this
    /// stack owns ends: an unknown id, or a job or power-up tag, is ignored and sends nothing (R,
    /// OSFR also ignores it). Cancelling Super Shield would also have to clear its caster buff
    /// (`encounter/power_up_use.rs`); that is not wired here. Activities never block a cancel.
    pub(super) fn handle_effect_strip(
        &mut self,
        inner: &[u8],
        guid: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(id) = consumable_effects::parse_strip(inner)? else {
            return Ok(None);
        };
        if self.snowball_tag() == Some(id) {
            let mut out = Outcome::default();
            self.end_snowballs(&mut out)?;
            return Ok(Some(out));
        }
        let previous = self.consumable_effects.combat_buff();
        let emit = self.consumable_effects.strip(guid, id).unwrap_or_default();
        let mut out = outcome_of(emit);
        self.sync_consumable_buff(previous, &mut out);
        self.sync_ninja_concealment();
        self.sync_lure(guid);
        Ok(Some(out))
    }

    /// C3: a restore row gives health and energy at once or over time through the encounter
    /// engine. A shared potion gives the full amounts once to nearby group members,
    /// centred on the drinker, not the target of the item-bar request.
    fn apply_restore(
        &mut self,
        restore: crate::item_bar::Restore,
        character: &CharacterState,
        now_ms: u64,
        out: &mut Outcome,
    ) {
        let Some(engine) = self.encounter.as_mut() else {
            return;
        };
        let (health, energy) = (restore.health_percent, restore.energy_percent);
        // The part at once (all of it without `over_ms`), then the rest a step a second.
        let now = |percent: u32| {
            if restore.over_ms == 0 {
                percent
            } else {
                restore.instant_percent.min(percent)
            }
        };
        if health > 0 && now(health) > 0 {
            out.replies.extend(engine.heal_player_percent(now(health)));
        }
        if energy > 0 && now(energy) > 0 {
            out.replies.extend(engine.restore_player_energy_percent(now(energy)));
        }
        if restore.over_ms > 0 {
            if health > now(health) {
                engine.heal_player_over_time(health - now(health), restore.over_ms, now_ms);
            }
            if energy > now(energy) {
                let rest = energy - now(energy);
                engine.restore_player_energy_over_time(rest, restore.over_ms, now_ms);
            }
        }
        if restore.shared && !engine.in_rehearsal() {
            out.group_heal = Some(crate::encounter::GroupHeal::restore(
                health,
                energy,
                restore.share_radius.map(|radius| (character.position, radius)),
                (SHARED_POTION | character.guid, now_ms),
            ));
        }
    }

    fn sync_ninja_concealment(&mut self) {
        if let Some(engine) = self.encounter.as_mut() {
            engine.set_ninja_concealment(self.consumable_effects.ninja_concealment_until());
        }
    }

    /// Capacity changes follow the same clamp, packet and job rules as worn gear.
    fn sync_consumable_buff(&mut self, previous: Option<(i32, i32, u64)>, out: &mut Outcome) {
        if previous != self.consumable_effects.combat_buff() {
            let before = self.startup_health();
            self.sync_player_level(out);
            out.changed |= before.map(|p| p.0) != self.startup_health().map(|p| p.0);
        }
    }

    /// Apply a due combat-food deadline before a shared hit or restore. The
    /// returned packets are private to the affected player.
    pub fn expire_combat_food(&mut self, guid: u64, now_ms: u64) -> Option<Outcome> {
        let previous = self.consumable_effects.combat_buff();
        let mut out = outcome_of(self.consumable_effects.expire_food(guid, now_ms)?);
        self.sync_consumable_buff(previous, &mut out);
        Some(out)
    }

    /// An ability or a regeneration step can beat the expiry tick. Send any
    /// lowered caps before the action's updates, never after them.
    pub(super) fn with_current_food(
        &mut self,
        guid: u64,
        now_ms: u64,
        action: impl FnOnce(&mut Self) -> io::Result<Outcome>,
    ) -> io::Result<Outcome> {
        if let Some(mut out) = self.expire_combat_food(guid, now_ms) {
            out.absorb(action(self)?);
            Ok(out)
        } else {
            action(self)
        }
    }

    /// W146: the four item-bar slots (38/25 at world entry), then the live effects again (R):
    /// the client rebuilds its own actor when it zones, so the model, size, auras and buff rows
    /// must follow every scene load. Empty after a fresh login.
    pub(super) fn append_item_bar(
        &mut self,
        guid: u64,
        now_ms: u64,
        out: &mut Outcome,
    ) -> io::Result<()> {
        // A scene load can beat the next world tick. Retire overdue rows once, before
        // rebuilding the bar, so expired modifiers cannot affect the next reward.
        if self.consumable_effects.has_expired_row(now_ms) {
            self.tick_consumable_effects(guid, now_ms, out);
        }
        out.replies
            .extend(self.item_bar.refresh(&self.inventory, now_ms)?);
        out.replies
            .extend(self.consumable_effects.resend_to_self(guid, now_ms));
        if matches!(self.consumable_effects.combat_buff(), Some((5, _, _)))
            && let Some(engine) = &self.encounter
        {
            let (energy, max) = engine.player_energy();
            out.replies.push(crate::abilities::build_energy(energy, max));
        }
        self.sync_ninja_concealment();
        Ok(())
    }

    /// W146: item-bar requests (42/6, 42/9, 42/15 and 42/16 for bar items, 36/10 on bar 2). They
    /// are routed before the chest route and the shared 42 branch, in both the opening path (after
    /// its movie block) and the no-opening path; a 36/10 on any other bar still reaches
    /// `unsupported_cast`.
    ///
    /// A single-use item is consumed and its effect applied in this one call, so the saved state
    /// never holds one without the other. A heal row needs the encounter engine's health; with
    /// none the player counts as alive and the heal row is refused (R), while an aura, transform
    /// or scale row still goes through the effect stack.
    ///
    /// T461: a boombox press is never spent. It is refused (36/1, nothing changed) while the
    /// player is mounted (the Mounts guide's wiki rule), busy (the start gate of the occupation
    /// table) or outside the open world (R), except for Plants Dance and the three
    /// vending-machine swarms on one's own active farm. A valid box press leaves the definition in
    /// `Outcome::boombox` for the host to place the box after the commit.
    ///
    /// L088: a battle item flies at the clicked enemy, else the nearest in reach; with none in reach
    /// (or the clicked one out of it) the bar refuses it and nothing is spent. `field` is the shared
    /// field for an aimed press or a self-targeted throw without a personal enemy in reach.
    pub(super) fn handle_item_bar(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
        mut field: Option<&mut crate::encounter::SharedFieldState>,
    ) -> io::Result<Option<Outcome>> {
        // T528: a saddle is not a bar item; its 42/16/42/15 pair opens the client's own ride
        // upgrade picker (36/17) and changes nothing.
        if let Some(out) = self.use_upgrade_item(inner)? {
            return Ok(Some(out));
        }
        let press = use_wire::decode_client_request_start_ability(inner)
            .filter(|request| request.bar == use_wire::ITEM_ACTION_BAR_ID);
        let instance = match press {
            Some(request) => self.bar_instance(request.slot),
            None => use_wire::decode_immediate_activation(inner).map(|(_, id)| id),
        };
        let definition = instance.and_then(|id| self.bound_definition(id));
        // Text 3021: a recipe ingredient, despite the activation word and the identically
        // named drink (2265). Never charge it, start a cooldown or open a use confirmation.
        if definition == Some(2894) {
            return Ok(Some(Outcome {
                replies: vec![chat::system("Sweetwater Sasparilla is a recipe ingredient.")],
                ..Outcome::default()
            }));
        }
        if let Some(refused) = definition
            .and_then(|id| self.lure_refusal(character.guid, id, press.is_some()))
        {
            return Ok(Some(refused));
        }
        let aimed = press.and_then(|request| match request.target {
            use_wire::Target::Guid(guid) if guid != 0 && guid != character.guid => Some(guid),
            _ => None,
        });
        let position = character.position;
        let row = definition.and_then(|id| self.item_bar.effect(id));
        let strike = row.and_then(crate::item_bar::Effect::strike);
        let decoy = row.is_some_and(|row| matches!(row.effect, EffectKind::ThugawugDecoy {}));
        let unavailable = match row.map(|row| row.effect) {
            Some(EffectKind::Boost { raises: consumable_effects::Boosted::Speed, .. })
                if self.mounts.is_none() => Some("Movement boosts are unavailable here."),
            Some(EffectKind::Stat { stat_id, .. })
                if self.encounter.is_none() && consumable_effects::COMBAT_STATS.contains(&stat_id) =>
            {
                Some("Combat boosts are unavailable here.")
            }
            _ => None,
        };
        if let Some(reason) = unavailable {
            let denial = if press.is_some() {
                crate::abilities::unsupported_cast_failure()
            } else {
                crate::chat::system(reason)
            };
            return Ok(Some(Outcome { replies: vec![denial], ..Outcome::default() }));
        }
        let animation = match row.map(|row| row.effect) {
            Some(EffectKind::Burst { animation_id, .. }) => animation_id,
            _ => None,
        };
        let target = match (self.encounter.as_mut(), field.as_deref_mut(), strike) {
            (Some(engine), _, Some(hit))
                if hit.bixie_flee_ms > 0 && character.zone_id != engine.world().zone_id => None,
            (Some(engine), Some(field), Some(hit)) => {
                engine.with_shared_fields(field, character.guid, |engine| {
                    Ok(engine.strike_target(&hit, position, aimed))
                })?
            }
            (Some(engine), None, Some(hit)) => engine.strike_target(&hit, position, aimed),
            _ => None,
        };
        // The 38/25 item template forces self (00a35600). After take_shared_fields the
        // player engine cannot see nearby field enemies. Defer to the host before spending,
        // but keep personal story fights and non-combat items on their own route.
        if field.is_none()
            && aimed.is_none()
            && (press.is_some() || strike.is_some() || decoy)
            && let Some(engine) = &self.encounter
            && !engine.active()
            && character.zone_id == engine.world().zone_id
            && engine.shared_field_guids().next().is_some()
            && (decoy || (strike.is_some() && target.is_none())
                || row.and_then(|row| row.scare).is_some_and(|scare| {
                    engine
                        .nearest_battle_item_target(position, scare.radius)
                        .is_none()
                }))
        {
            use crate::encounter::SharedFieldAction;
            // A 42/16 check and its 42/15 confirmation each need a fresh interest-limited
            // target check, even when the stack isn't bound to a bar slot.
            let action = match press {
                Some(use_wire::ActivateRequest { slot, target: use_wire::Target::Guid(target), .. }) =>
                    Some(SharedFieldAction::Item { slot, target }),
                None => inner.try_into().ok().map(|request| SharedFieldAction::ImmediateItem { request }),
                _ => None,
            };
            if action.is_some() {
                return Ok(Some(Outcome { shared_field: action, ..Outcome::default() }));
            }
        }
        let placement = if decoy && aimed.is_none() {
            self.encounter.as_ref().and_then(|engine| {
                engine.prepare_thugawug_decoy(character, field.as_deref(), now_ms)
            })
        } else {
            None
        };
        let player = crate::item_bar::Player {
            guid: character.guid,
            alive: self
                .encounter
                .as_ref()
                .is_none_or(|engine| engine.state().player_health > 0),
            can_place_box: !self.is_mounted()
                && if character.zone_id == crate::world::OPEN_WORLD_ZONE {
                    !self.activity_busy()
                } else {
                    matches!(definition, Some(crate::boombox::PLANTS_DANCE | 910_374..=910_376))
                        && self.idle_farm_owner(character)
                },
            can_heal: self.encounter.is_some(),
            transformed: self.consumable_effects.has_transform(),
            can_strike: target.is_some() || placement.is_some(),
        };
        let reply = if let Some(mut request) = press {
            // A selected opponent is not the recipient of a personal health drink.
            // Keep unrelated GUIDs, ground casts and targeted items on their normal checks.
            if let Some(guid) = aimed
                && matches!(row.map(|r| r.effect),
                    Some(EffectKind::Heal { .. } | EffectKind::Restore { health_percent: 1.., shared: false, .. }))
                && let Some(run) = self.encounter.as_ref().and_then(|e| e.state().active.as_ref())
                && run.phase == crate::encounter::EncounterPhase::Fighting
                && run.enemies.iter().any(|e| e.guid == guid && !e.dormant && e.health > 0)
            {
                request.target = use_wire::Target::Guid(character.guid);
            }
            self.item_bar.activate(request, &mut self.inventory, &player, now_ms)?
        } else {
            let Some(reply) = self.item_bar.handle(inner, &mut self.inventory, &player, now_ms)? else {
                return Ok(None);
            };
            reply
        };
        let cast_effect_id = self.item_bar.cast_effect_id(&reply);
        let mut out = Outcome {
            replies: reply.replies,
            changed: reply.changed,
            boombox: reply.boombox,
            ..Outcome::default()
        };
        if let Some(id) = cast_effect_id {
            let cast = crate::abilities::effect_packets::encode_play_composite_effect(
                character.guid,
                id,
                position,
            );
            out.nearby.push(cast.clone());
            out.replies.push(cast);
        }
        if reply.heal_percent > 0 {
            if let Some(encounter) = self.encounter.as_mut() {
                out.replies
                    .extend(encounter.heal_player_percent(reply.heal_percent));
            }
        }
        // L085: the rest of a heal over time comes a step a second from the engine's tick.
        if let (Some((percent, over_ms)), Some(encounter)) =
            (reply.heal_over, self.encounter.as_mut())
        {
            encounter.heal_player_over_time(percent, over_ms, now_ms);
        }
        if let Some(restore) = reply.restore {
            self.apply_restore(restore, character, now_ms, &mut out);
        }
        if let Some(spec) = reply.effect {
            if let Some(id) = animation {
                let motion = crate::encounter::animation(character.guid, id, false);
                out.nearby.push(motion.clone());
                out.replies.push(motion);
            }
            // The item bar admitted this exact spec in the same call, before spending the item,
            // and `apply` runs the same pure check: an error here is unreachable.
            if let Ok(applied) =
                self.apply_consumable_effect(character.guid, character.position, spec, now_ms)
            {
                out.absorb(applied);
            }
        }
        // C3: a lure goes on the fishing session's line (`lure_refusal` saw one open).
        let lure = reply
            .used_definition
            .and_then(crate::fishing_service::FishingService::lure_key_for_item);
        if let Some(key) = lure {
            let _ = self.fishing.set_lure(character.guid, Some(key));
        }
        if let (Some(placement), Some(_)) = (placement, reply.used_definition) {
            self.encounter_mut()?.place_thugawug_decoy(
                field.as_deref_mut(), placement, &mut out.replies,
            )?;
        }
        if let Some(strike) = reply.strike {
            let throw = move |engine: &mut crate::encounter::EncounterEngine| {
                engine.use_battle_item(strike, target, position, now_ms)
            };
            let result = match (self.encounter.as_mut(), field.as_deref_mut()) {
                (Some(engine), Some(field)) => {
                    Some(engine.with_shared_fields(field, character.guid, throw)?)
                }
                (Some(engine), None) => Some(throw(engine)?),
                (None, _) => None,
            };
            if let Some(result) = result {
                self.apply_encounter(result, &mut out)?;
            }
        }
        // L092: a scare sends the enemies around the player running.
        if let Some(scare) = reply.scare {
            let run = move |engine: &mut crate::encounter::EncounterEngine| {
                Ok(engine.scare(scare.radius, scare.flee_ms, position, now_ms))
            };
            let result = match (self.encounter.as_mut(), field) {
                (Some(engine), Some(field)) => {
                    Some(engine.with_shared_fields(field, character.guid, run)?)
                }
                (Some(engine), None) => Some(run(engine)?),
                (None, _) => None,
            };
            if let Some(result) = result {
                self.apply_encounter(result, &mut out)?;
            }
        }
        out.shared_cake = reply.place.map(|row| {
            use crate::placed_cakes::Action;
            if reply.used_definition.is_some() {
                Action::PlaceOnce { row }
            } else {
                Action::Place { row }
            }
        });
        // T789: only a single-use item that was actually spent credits a `use_item` objective.
        self.emit_item_use(reply.used_definition, &mut out)?;
        Ok(Some(out))
    }

    /// L088: an item-bar press aimed at a shared field enemy, under the same interest restriction
    /// as a job ability; the field is lent to the encounter engine for the check and the throw.
    pub(super) fn throw_battle_item(
        &mut self,
        action: &crate::encounter::SharedFieldAction,
        field: &mut crate::encounter::SharedFieldState,
        known: &std::collections::BTreeSet<u64>,
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let presence = field.restrict_to(known);
        let result = self.handle_item_bar(&action.request(), character, now_ms, Some(field));
        field.restore_presence(presence);
        let mut out = result?.unwrap_or_default();
        self.sync_tracked_target(character, &mut out);
        Ok(out)
    }

    /// T557: the host could not place the cake `definition` a press named (the world holds its
    /// cap of cakes). The press never happened: its recast is taken back, and the player gets the
    /// bar's refusal and the bar as it stands.
    pub fn refuse_cake_place(&mut self, definition: i32, now_ms: u64) -> io::Result<Vec<Vec<u8>>> {
        let mut replies = vec![crate::abilities::unsupported_cast_failure()];
        replies.extend(
            self.item_bar
                .cancel_use(definition, &self.inventory, now_ms)?,
        );
        Ok(replies)
    }

    /// T461: the catalogue row of a boombox definition a press named, for the host to place. The
    /// catalogue's shared pointer, so the host never copies the independent clip tables.
    pub fn boombox_row(&self, definition: i32) -> Option<std::sync::Arc<crate::boombox::Boombox>> {
        self.item_bar.boombox(definition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::InventoryItem;

    const TOTEM: i32 = 8185;
    const REED: u64 = 9_000_000_181; // a fishing guide in the bundled `fishing_spots.json`

    fn who() -> CharacterState {
        CharacterState {
            guid: 1,
            zone_id: 0,
            position: [-440.0, 0.8, 1292.0],
            rotation: [1.0, 0.0, 0.0],
        }
    }

    fn press() -> Vec<u8> {
        let mut bytes = [36_u16.to_le_bytes(), 10_u16.to_le_bytes()].concat();
        for field in [2_i32, 0, 0] {
            bytes.extend(field.to_le_bytes());
        }
        bytes.extend(1_u64.to_le_bytes());
        bytes
    }

    #[test]
    fn ninja_varnish_puffs_once_and_shares_a_longer_recast_with_inventory() {
        use crate::abilities::effect_packets::{
            decode_add_effect_tag, encode_play_composite_effect, encode_remove_effect_tag,
        };
        use use_wire::{ImmediateActivation, Target, encode_immediate_activation};

        let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Gameplay::load(&release, None).unwrap();
        game.encounter = Some(EncounterEngine::load(&crate::content::bundled_content(), None).unwrap());
        let player = who();
        let id = game.inventory.grant(0, 911316, 3).unwrap().granted[0].0;
        let held = |game: &Gameplay| game.inventory.state().items.iter().find(|i| i.id == id).unwrap().count;
        let use_item = |game: &mut Gameplay, request: &[u8], now| {
            game.handle_item_bar(request, &player, now, None).unwrap().unwrap()
        };
        let bind = use_wire::encode_item_action_bar_assign(0, id);
        let cast = |target| use_wire::encode_client_request_start_ability(2, 0, Target::Guid(target));
        let check = encode_immediate_activation(ImmediateActivation::Check, id);
        let confirm = encode_immediate_activation(ImmediateActivation::Use, id);
        assert!(use_item(&mut game, &bind, 1).changed);
        assert!(!use_item(&mut game, &cast(99), 2).changed);
        assert!(!use_item(&mut game, &check, 3).changed);
        assert_eq!(held(&game), 3);

        let applied = use_item(&mut game, &cast(0), 1_000);
        assert!(applied.changed && applied.shared_field.is_none());
        assert_eq!(held(&game), 2);
        let smoke = encode_play_composite_effect(player.guid, 21, player.position);
        assert_eq!(applied.replies.iter().filter(|packet| **packet == smoke).count(), 1);
        assert_eq!(applied.nearby, [smoke]);
        let tag = |out: &Outcome| out.replies.iter().find_map(|p| decode_add_effect_tag(p).ok()).unwrap();
        let (buff, row) = tag(&applied);
        assert_eq!((row.name_id(), row.icon_id(), row.duration_seconds()), (442079, 8336, 10));
        let slot = applied.replies.iter().find(|p| p.starts_with(&[38, 0, 25, 0])).unwrap();
        let slot = crate::item_bar::bar_wire::ActionBarSlot::from_bytes(&slot[12..]).unwrap();
        assert_eq!((slot.icon_id, slot.quantity, slot.total_refresh_time, slot.cast_age), (8336, 2, 60_000, 0));

        let mut scene = Outcome::default();
        game.append_item_bar(player.guid, 7_000, &mut scene).unwrap();
        let (same, remaining) = tag(&scene);
        assert_eq!((same, remaining.duration_seconds()), (buff, 4));
        assert!(scene.nearby.is_empty() && !scene.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])));
        let mut expired = Outcome::default();
        game.tick_consumable_effects(player.guid, 10_999, &mut expired);
        assert!(expired.replies.is_empty());
        game.tick_consumable_effects(player.guid, 11_000, &mut expired);
        assert_eq!(expired.replies, [encode_remove_effect_tag(buff)]);
        assert!(expired.nearby.is_empty());

        // Even an inventory confirmation staged before the belt press must recheck the recast.
        assert!(!use_item(&mut game, &confirm, 11_001).changed);
        assert!(!use_item(&mut game, &press(), 60_999).changed);
        assert_eq!(held(&game), 2);
        assert!(!use_item(&mut game, &check, 61_000).changed);
        let second = use_item(&mut game, &confirm, 61_000);
        assert!(second.changed && held(&game) == 1);
        let (buff, _) = tag(&second);
        let mut cancel = vec![35, 0, 33, 0];
        cancel.extend(buff.to_le_bytes());
        let stripped = game.handle_effect_strip(&cancel, player.guid).unwrap().unwrap();
        assert_eq!(stripped.replies, [encode_remove_effect_tag(buff)]);
        assert_eq!(game.consumable_effects.ninja_concealment_until(), 0);
        assert!(!use_item(&mut game, &press(), 61_001).changed);
        assert_eq!(held(&game), 1);
    }

    #[test]
    fn thugawug_decoy_rechecks_interest_before_spending_and_leaves_with_its_owner() {
        use use_wire::{ImmediateActivation, encode_immediate_activation};
        let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Gameplay::load(&release, None).unwrap();
        let content = crate::content::bundled_content();
        let mut engine = EncounterEngine::load(&content, None).unwrap();
        engine.load_field_enemies(&content.join("field_enemies.json")).unwrap();
        engine.load_field_camps(&content).unwrap();
        engine.load_field_battles(&content.join("field_battles.json")).unwrap();
        let (patrol, position) = engine.field_enemy_site(944715, None).unwrap();
        let player = CharacterState { position, ..who() };
        game.encounter = Some(engine);
        let mut field = game.take_shared_fields().unwrap();
        let known = BTreeSet::from([patrol]);
        let initial: BTreeSet<_> = field.interest_candidates(false).iter().map(|npc| npc.guid).collect();
        let id = game.inventory.grant(0, 911315, 3).unwrap().granted[0].0;
        let mut bind = vec![42, 0, 6, 0];
        bind.extend(0_i32.to_le_bytes());
        bind.extend(id.to_le_bytes());
        game.handle_item_bar(&bind, &player, 10, None).unwrap();
        let held = |game: &Gameplay| game.inventory.state().items.iter()
            .filter(|i| i.definition_id == 911315).map(|i| i.count).sum::<u32>();
        let before = held(&game);
        let mut use_item = |game: &mut Gameplay, request: &[u8], view: &BTreeSet<u64>, now| {
            let deferred = game.handle_item_bar(request, &player, now, None).unwrap().unwrap();
            assert!(!deferred.changed);
            game.handle_shared_field(&deferred.shared_field.unwrap(), &mut field, view, &player, now).unwrap()
        };
        let check = encode_immediate_activation(ImmediateActivation::Check, id);
        let confirm = encode_immediate_activation(ImmediateActivation::Use, id);
        assert!(!use_item(&mut game, &press(), &BTreeSet::new(), 100).changed);
        assert!(!use_item(&mut game, &check, &known, 200).changed);
        assert!(!use_item(&mut game, &confirm, &BTreeSet::new(), 300).changed);
        assert_eq!(held(&game), before);
        let accepted = use_item(&mut game, &confirm, &known, 400);
        assert!(accepted.changed && accepted.replies.contains(&crate::chat::string_say(patrol, 5_100_908)));
        assert!(!use_item(&mut game, &confirm, &known, 500).changed);
        assert!(!use_item(&mut game, &press(), &known, 600).changed);
        assert_eq!(held(&game), before - 1);
        let added: Vec<_> = field.interest_candidates(false).into_iter()
            .filter(|npc| !initial.contains(&npc.guid)).collect();
        assert_eq!(added.len(), 1);
        field.retain_casters(&BTreeSet::new(), 700);
        assert!(field.position(added[0].guid).is_none());
        assert!(field.initialization(added[0].guid).unwrap().is_empty());

        let action = game.handle_item_bar(&press(), &player, 800, None).unwrap().unwrap()
            .shared_field.unwrap();
        let early = game.handle_shared_field(&action, &mut field, &known, &player, 800).unwrap();
        assert!(!early.changed && held(&game) == before - 1, "departure does not reset the recast");
        let recast = game.item_bar.effect(911315).unwrap().cooldown_ms;
        let late = game.handle_shared_field(&action, &mut field, &known, &player, 400 + u64::from(recast)).unwrap();
        assert!(late.changed && held(&game) == before - 2);
    }

    /// A player who holds a box on bar slot 0 and is fishing (a busy occupation), or stands
    /// outside the open world, cannot place it; the refusal is a bare 36/1 that changes and
    /// stamps nothing, so the press works as soon as the player is free.
    #[test]
    fn a_busy_or_away_player_is_refused_without_a_recast_stamp() {
        let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/rust-opening-cooking-original-assets");
        let mut saved = Gameplay::load(&reference, None).unwrap().state();
        let id = saved
            .inventory
            .items
            .iter()
            .map(|i| i.id)
            .max()
            .unwrap_or(0)
            + 1000;
        saved.inventory.items.push(InventoryItem {
            definition_id: TOTEM,
            tint: 0,
            id,
            count: 1,
            consumed_count: 0,
            stored_count: 0,
            last_cast_time: i64::from(i32::MAX),
            rental: None,
            ability_count: 0,
            activate_enabled: false,
        });
        let mut game = Gameplay::load(&reference, Some(saved)).unwrap();
        game.initialize_world(&who(), 0).unwrap();
        let mut assign = [42_u16.to_le_bytes(), 6_u16.to_le_bytes()].concat();
        assign.extend(0_i32.to_le_bytes());
        assign.extend(id.to_le_bytes());
        game.handle_in_world(&assign, &who(), 500).unwrap();

        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let spots = crate::fishing_service::FishingSpots::load(&directory)
            .unwrap()
            .unwrap();
        let rewards = game.reward_snapshot();
        game.fishing
            .enter(&spots, REED, 1, 0, who().position, false, 1, rewards)
            .unwrap();
        assert!(game.is_occupied(super::occupation::Occupation::Fishing));

        let before = game.state();
        let refused = game.handle_in_world(&press(), &who(), 1_000).unwrap();
        assert!(refused.boombox.is_none() && !refused.changed);
        assert!(refused.replies.len() == 1 && refused.replies[0].starts_with(&[36, 0, 1, 0]));
        assert_eq!(game.state().inventory, before.inventory);

        game.fishing.reset_all();
        // Outside the open world (zone 5), free of any occupation: still refused.
        let away = CharacterState {
            zone_id: 5,
            ..who()
        };
        let refused = game.handle_in_world(&press(), &away, 1_000).unwrap();
        assert!(refused.boombox.is_none() && !refused.changed);
        assert!(refused.replies.len() == 1 && refused.replies[0].starts_with(&[36, 0, 1, 0]));
        assert_eq!(game.state().inventory, before.inventory);

        let placed = game.handle_in_world(&press(), &who(), 1_001).unwrap();
        assert_eq!(
            placed.boombox,
            Some(TOTEM),
            "no recast was stamped by the refusal"
        );
    }

    /// T557: a player in a live activity does not click a cake (silently), and the same click
    /// reaches the registry once the player is free.
    #[test]
    fn a_busy_player_does_not_click_a_cake() {
        let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/rust-opening-cooking-original-assets");
        let mut game = Gameplay::load(&reference, None).unwrap();
        game.initialize_world(&who(), 0).unwrap();
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let spots = crate::fishing_service::FishingSpots::load(&directory)
            .unwrap()
            .unwrap();
        let rewards = game.reward_snapshot();
        game.fishing
            .enter(&spots, REED, 1, 0, who().position, false, 1, rewards)
            .unwrap();
        let guid = crate::placed_cakes::GUID_TAG | 1;
        let click = crate::npc_interaction::NpcInteractRequest {
            target: guid,
            trailing_flag: false,
        }
        .encode();
        let busy = game.handle_in_world(&click, &who(), 1_000).unwrap();
        assert!(busy.shared_cake.is_none() && busy.replies.is_empty() && !busy.changed);
        game.fishing.reset_all();
        let free = game.handle_in_world(&click, &who(), 1_001).unwrap();
        assert_eq!(
            free.shared_cake,
            Some(crate::placed_cakes::Action::Click { guid })
        );
    }

    /// C3: a lure is refused (and kept) with a reason outside fishing; used while fishing it goes
    /// on the session's line, and comes off when its buff ends.
    #[test]
    fn c3_a_lure_goes_on_the_fishing_line_for_its_time() {
        use crate::item_bar::use_wire::{ImmediateActivation, encode_immediate_activation};
        const LURE: i32 = 68152; // 16oz Steak
        let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/rust-opening-cooking-original-assets");
        // The reference with the release item tables beside it, which define the lure.
        let dir = std::env::temp_dir().join(format!("osfr-c3-lure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for entry in std::fs::read_dir(&reference).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                std::fs::copy(&path, dir.join(path.file_name().unwrap())).unwrap();
            }
        }
        let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        for name in ["item-table.json", "item-table-supplement.json"] {
            std::fs::copy(release.join(name), dir.join(name)).unwrap();
        }
        let mut saved = Gameplay::load(&dir, None).unwrap().state();
        let id = saved.inventory.items.iter().map(|i| i.id).max().unwrap_or(0) + 1000;
        saved.inventory.items.push(InventoryItem {
            definition_id: LURE,
            tint: 0,
            id,
            count: 2,
            consumed_count: 0,
            stored_count: 0,
            last_cast_time: i64::from(i32::MAX),
            rental: None,
            ability_count: 0,
            activate_enabled: false,
        });
        let magnet = InventoryItem {
            definition_id: 68164,
            id: id + 1,
            ..saved.inventory.items.last().unwrap().clone()
        };
        let magnet_id = magnet.id;
        saved.inventory.items.push(magnet);
        let mut game = Gameplay::load(&dir, Some(saved)).unwrap();
        game.initialize_world(&who(), 0).unwrap();
        let check = encode_immediate_activation(ImmediateActivation::Check, id);
        let use_it = encode_immediate_activation(ImmediateActivation::Use, id);
        let refused = game.handle_in_world(&check, &who(), 1_000).unwrap();
        let said = |out: &Outcome| {
            out.replies
                .iter()
                .any(|p| String::from_utf8_lossy(p).contains("Use a lure while you are fishing."))
        };
        assert!(said(&refused), "not fishing: the reason");
        let held = |game: &Gameplay, id| {
            game.inventory.state().items.iter().find(|i| i.id == id)
                .map(|i| i.count - i.consumed_count)
        };
        assert_eq!(held(&game, id), Some(2), "kept");

        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let spots = crate::fishing_service::FishingSpots::load(&directory)
            .unwrap()
            .unwrap();
        let rewards = game.reward_snapshot();
        game.fishing
            .enter(&spots, REED, 1, 0, who().position, false, 1, rewards)
            .unwrap();
        let other = CharacterState { guid: 2, ..who() };
        for mode in [ImmediateActivation::Check, ImmediateActivation::Use] {
            let packet = encode_immediate_activation(mode, magnet_id);
            let reply = game.handle_item_bar(&packet, &other, 1_500, None).unwrap().unwrap();
            assert!(said(&reply), "another angler's line does not count");
            assert_eq!(held(&game, magnet_id), Some(2));
            assert_eq!(game.fishing.lure_key(1), None);
        }
        game.handle_in_world(&check, &who(), 2_000).unwrap();
        game.handle_in_world(&use_it, &who(), 2_001).unwrap();
        assert_eq!(game.fishing.lure_key(1), Some("16oz_steak"), "on the line");
        assert_eq!(held(&game, id), Some(1), "one lure spent");
        let length = match game.item_bar.effect(LURE).map(|row| row.effect) {
            Some(crate::item_bar::EffectKind::Stat { duration_ms, .. }) => duration_ms,
            other => panic!("{other:?}"),
        };
        let mut out = Outcome::default();
        game.tick_consumable_effects(1, 2_001 + length, &mut out);
        assert_eq!(game.fishing.lure_key(1), None, "off the line when the buff ends");
        let check = encode_immediate_activation(ImmediateActivation::Check, magnet_id);
        let use_it = encode_immediate_activation(ImmediateActivation::Use, magnet_id);
        game.handle_in_world(&check, &who(), 2_002 + length).unwrap();
        game.handle_in_world(&use_it, &who(), 2_003 + length).unwrap();
        assert_eq!(game.fishing.lure_key(1), Some("treasure_magnet"));
        assert_eq!(held(&game, magnet_id), Some(1), "one magnet spent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn farm_swarms_require_an_owned_self_cast_and_share_the_bag_and_bar_recast() {
        use crate::placed_cakes::Action;
        use use_wire::{ImmediateActivation, decode_slot_update, encode_immediate_activation};

        let release = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release");
        let mut game = Gameplay::load(&release, None).unwrap();
        let at = who();
        let slot = |out: &Outcome| {
            out.replies.iter().filter_map(|p| decode_slot_update(p))
                .find(|s| s.bar == 2 && s.slot == 0).unwrap()
        };
        let mut other = press();
        other[16..].copy_from_slice(&2_u64.to_le_bytes());
        for (item, icon, name, desc) in [
            (910374, 7602, 436261, 436286),
            (910375, 7604, 436265, 436290),
            (910376, 7603, 436268, 436293),
        ] {
            let now = (item as u64 - 910_373) * 60_000;
            game.handle_in_world(&[42, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0], &at, now).unwrap();
            let mut bind = vec![42, 0, 9, 0, 0, 0, 0, 0];
            bind.extend(i32::to_le_bytes(item));
            bind.extend(0_i32.to_le_bytes());
            game.handle_in_world(&bind, &at, now).unwrap();
            assert!(game.handle_in_world(&press(), &at, now).unwrap().shared_cake.is_none());

            let id = game.inventory.grant(0, item, 1).unwrap().granted[0].0;
            let owned = game.inventory.state().clone();
            let assign = game.handle_in_world(&bind, &at, now).unwrap();
            assert_eq!((slot(&assign).icon, slot(&assign).name), (icon, name));
            assert!(game.handle_in_world(&other, &at, now).unwrap().shared_cake.is_none());
            let away = CharacterState { zone_id: 5, ..who() };
            assert!(game.handle_in_world(&press(), &away, now).unwrap().shared_cake.is_none());

            let check = encode_immediate_activation(ImmediateActivation::Check, id);
            let use_it = encode_immediate_activation(ImmediateActivation::Use, id);
            assert!(game.handle_in_world(&use_it, &at, now).unwrap().shared_cake.is_none());
            let prompt = game.handle_in_world(&check, &at, now).unwrap();
            assert!(prompt.shared_cake.is_none());
            assert!(prompt.replies.contains(
                &use_wire::encode_immediate_activation_check(id, 0, 0, name, desc, true)
            ));
            let placed = game.handle_in_world(&use_it, &at, now).unwrap();
            assert_eq!(placed.shared_cake, Some(Action::Place { row: item }));
            assert!(!placed.changed && placed.nearby.is_empty());
            let cooldown = slot(&placed).recast_remaining_ms(0);
            assert_eq!(cooldown, 30_000);
            let ready = now + cooldown as u64;
            assert!(game.handle_in_world(&press(), &at, ready - 1).unwrap().shared_cake.is_none());
            assert!(game.handle_in_world(&use_it, &at, ready).unwrap().shared_cake.is_none());
            let again = game.handle_in_world(&press(), &at, ready).unwrap();
            assert_eq!(again.shared_cake, Some(Action::Place { row: item }));
            assert!(!again.changed && again.nearby.is_empty());
            assert_eq!(game.inventory.state(), &owned);
            assert_eq!(game.consumable_effects(), &consumable_effects::EffectStack::default());
        }
    }

    /// F690: the host's row is the catalogue's shared pointer, not a fresh copy of the clip table.
    #[test]
    fn a_boombox_row_lookup_returns_the_shared_catalogue_row() {
        let reference = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../lab/references/rust-opening-cooking-original-assets");
        let game = Gameplay::load(&reference, None).unwrap();
        let first = game
            .boombox_row(TOTEM)
            .expect("the bundled catalogue has the totem");
        let second = game.boombox_row(TOTEM).unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&first, &second),
            "the lookup copied the row instead of handing out the catalogue's pointer"
        );
    }
}
