//! Farm vending weapons have two Freestyle abilities, not an item-bar use or a combat kit.
use super::{Gameplay, InventoryState};
use crate::consumable_effects::{Kind, Spec};
use crate::opening_abilities::{ability_entry, definition};

// (R) Social range and timing. One cooldown survives switching weapons/jobs. The
// recipient's existing cancellable effect stack owns the lifetime, not the caster.
pub const RANGE: f32 = 10.0;
const COOLDOWN_MS: u64 = 15_000;
const DURATION_MS: u64 = 10_000;

#[derive(Clone, Default)]
pub(super) struct SprayState {
    ready_at: u64,
}

pub struct Spray {
    pub ability: i32,
    pub animation: i32,
    pub effect: Spec,
}

pub(super) struct Sprayer {
    id: i32,
    names: [i32; 2],
    images: [i32; 2],
    animation: i32,
    kind: Kind,
}

// Retail item tooltips (wiki: Mega growth sprayer.jpg, Withering can item.jpg,
// Fungal sprayer.jpg, Spider sprayer.jpg), locale name/description pairs, and
// Images.txt. The weapon ADRs key their spray and spray_self FX to these motions.
// (R) Magnitudes and model variants follow the equivalent food transformations.
pub(super) fn weapon(id: i32) -> Option<Sprayer> {
    let (names, images, animation, kind) = match id {
        910370 => ([436233, 436971], [37232, 35576], 3_900_017, Kind::Scale { scale: 1.3 }),
        910371 => ([436235, 436973], [37268, 35350], 3_900_004, Kind::Scale { scale: 0.65 }),
        910372 => (
            [436337, 436977], [37214, 33703], 3_900_004,
            Kind::Transform { model_id: 71, poof_effect_id: 21 },
        ),
        910373 => (
            [436326, 436975], [37166, 9820], 3_900_007,
            Kind::Transform { model_id: 412, poof_effect_id: 21 },
        ),
        _ => return None,
    };
    Some(Sprayer { id, names, images, animation, kind })
}

/// The item's weapon tab and the equipped toolbar share the same two definition ids.
pub fn weapon_entries(id: i32) -> Option<[[i32; 4]; 2]> {
    let weapon = weapon(id)?;
    Some([0, 1].map(|slot| [slot as i32, weapon.ability(slot), 0, weapon.images[slot]]))
}

impl Sprayer {
    fn ability(&self, slot: usize) -> i32 {
        crate::inventory::ITEM_ABILITY_BASE + 2 * self.id + slot as i32
    }

    pub(super) fn definition(&self, slot: usize) -> Vec<u8> {
        let name = self.names[slot];
        definition(self.ability(slot), name, name + 1, self.images[slot], 0)
    }

    pub(super) fn bar(&self, profile: i32) -> Vec<Vec<u8>> {
        let mut toolbar = vec![36, 0, 5, 0];
        toolbar.extend(profile.to_le_bytes());
        toolbar.extend(8_i32.to_le_bytes());
        for (slot, range) in [RANGE, 0.0].into_iter().enumerate() {
            ability_entry(&mut toolbar, self.ability(slot), 0, self.images[slot], self.names[slot], range);
        }
        toolbar.extend([0; 6 * 4]);
        vec![self.definition(0), self.definition(1), toolbar]
    }
}

impl Gameplay {
    pub(super) fn sprayer(&self, state: &InventoryState, profile: i32) -> Option<Sprayer> {
        if !matches!(profile, 1 | 120) {
            return None;
        }
        let instance = state.equipped_weapon_item(profile);
        let item = state.items.iter().find(|i| i.id == instance && i.spendable() > i.consumed_count)?;
        let weapon = weapon(item.definition_id)?;
        (self.inventory.definition_class(weapon.id) == Some(149)
            && self.inventory.definition_slot(weapon.id) == Some(7)).then_some(weapon)
    }

    /// Resolve from the current character's slot 7, never an ability or item id from the wire.
    pub fn farm_spray(&self, slot: i32) -> Option<Spray> {
        let weapon = self.sprayer(self.inventory.state(), self.active_profile()?)?;
        // A farm challenge temporarily owns the same keys.
        if self.farm_spray_blocked() || !matches!(slot, 0 | 1) {
            return None;
        }
        let slot = slot as usize;
        Some(Spray {
            ability: weapon.ability(slot),
            animation: if slot == 0 { weapon.animation } else { 43_370_020 },
            effect: Spec {
                kind: weapon.kind,
                duration_ms: DURATION_MS,
                icon_id: weapon.images[slot],
                name_id: weapon.names[slot],
            },
        })
    }

    /// Both participants must be free to take part. Never replace a live transformation.
    pub fn allows_farm_spray(&self) -> bool {
        self.is_opening() && !self.is_mounted() && !self.field_engaged
            && !self.busy_outside_housing() && !self.farm_spray_blocked()
            && !self.consumable_effects.has_transform()
            && !self.encounter.as_ref().is_some_and(|e| e.state().player_health == 0)
    }

    pub fn farm_spray_ready(&self, now_ms: u64) -> bool {
        now_ms >= self.farm_spray.ready_at
    }

    pub fn note_farm_spray(&mut self, now_ms: u64) {
        self.farm_spray.ready_at = now_ms.saturating_add(COOLDOWN_MS);
    }
}
