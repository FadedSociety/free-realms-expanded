//! Tiger's public parties: ticket-triggered Luaus and Snowhill's calendar event.
//! The server checks the host, active clothing and current run at settlement.
use super::{Gameplay, Outcome};
use crate::character_store::CharacterState;
use crate::quest_engine::{QuestEvent, QuestStatus, WINTER_PARTY};
use crate::world_events::luau::{Access, Parties, SITES, Site};
use std::io;

impl Gameplay {
    /// Only the gateway handling this request can lend access to the public instance.
    pub fn lend_luaus(&mut self, parties: Parties, access: Access) {
        self.update_luaus(parties);
        self.luau_access = access;
    }

    pub fn update_luaus(&mut self, parties: Parties) {
        if let Some(engine) = &mut self.npc_quests {
            engine.set_parties(parties);
        }
    }

    pub fn take_luau(&mut self) -> Option<Site> {
        self.luau_access = Access::default();
        let shop = self.npc_coin_shop.as_mut()?;
        shop.luau_seller = None;
        shop.pending_luau.take()
    }

    pub(super) fn party_display(&self, guid: u64, player: &CharacterState) -> Option<i32> {
        if player.zone_id != 0 { return None; }
        if let Some(sku) = self.luau_access.display(guid, player.position) { return Some(sku); }
        let &(_, sku) = crate::station_cash::WINTER_DISPLAYS.iter().find(|&&(id, _)| id == guid)?;
        let (_, at) = self.npc_visibility.as_ref()?.actor_name_at(guid)?;
        let distance = at.into_iter().zip(player.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>();
        (distance <= 12.0 * 12.0 && self.event_running("winter_party")
            && self.npc_coin_shop.as_ref()?.in_season(sku)).then_some(sku)
    }

    pub(super) fn party_checkout(&mut self, packet: &[u8], player: &CharacterState) {
        let public = player.zone_id == 0 && !self.activity_busy();
        let stale = self.npc_coin_shop.as_ref().and_then(|shop| shop.party_display)
            .is_some_and(|(guid, offer)| !public || self.party_display(guid, player) != Some(offer.listing.item_id));
        let Some(shop) = self.npc_coin_shop.as_mut() else { return; };
        shop.luau_seller = None;
        if stale { shop.party_display = None; }
        if !public { return; }
        // The gamedock (merchant 0) cannot start a party even with a vendor window open.
        if packet.starts_with(&[165, 0, 4, 0]) && crate::le::u64(packet, 4) == Some(0) { return; }
        shop.luau_seller = SITES.into_iter().find(|site| {
            self.luau_access.can_start(*site) && self.npc_interaction.as_ref().is_some_and(|menu|
                menu.in_reach_of_active(site.host(), player.zone_id, player.position))
        });
    }

    pub(super) fn at_party(&self, id: u32, player: &CharacterState) -> bool {
        let (host, attending) = if id == WINTER_PARTY {
            (9_500_000_774, self.event_running("winter_party"))
        } else if let Some(site) = Site::for_quest(id) {
            (site.host(), self.luau_access.attending(site))
        } else {
            return true;
        };
        player.zone_id == 0 && attending
            && self.npc_quests.as_ref().is_some_and(|engine| engine.current_party(id))
            && self.npc_interaction.as_ref().is_some_and(|menu|
                menu.in_reach(host, player.zone_id, player.position))
    }

    pub(super) fn wearing_party_outfit(&self, winter: bool) -> bool {
        let profile = self.active_profile();
        let bag = self.inventory.state();
        bag.equipment.iter().any(|slot| {
            if slot.item_id == 0 || profile.is_some_and(|id| id != slot.profile_id) { return false; }
            let Some(item) = bag.items.iter().find(|item| item.id == slot.item_id && item.count > 0)
                else { return false; };
            // Fanbyte Winter Party and wiki 12098: Snow Days costumes, tacky sweaters
            // and six Winterwear families. (R) Accept one worn piece; not standalone hats.
            if winter {
                return matches!(item.definition_id, 69072..=69106 | 76536..=76552
                    | 76564..=76565 | 76577..=76607 | 911099..=911100);
            }
            // Wiki 10694 and Fanbyte A Luau: Hula, Luau and Vintage, not generic beachwear.
            matches!(item.definition_id,
                11031 | 11034 | 15712..=15721 | 15725 | 15728..=15732 | 16029 | 16030 | 16032
                | 17988 | 57030 | 57136..=57170 | 57171..=57205 | 57242..=57381 | 57382..=57451
                | 57452..=57486 | 57557..=57591 | 58216..=58250 | 59790..=59964 | 76638)
        })
    }

    pub(super) fn credit_party_outfit(&mut self, out: &mut Outcome) -> io::Result<()> {
        for winter in [false, true] {
            let needs = self.npc_quests.as_ref().is_some_and(|engine| {
                engine.state().party_runs.keys().any(|&id| (id == WINTER_PARTY) == winter
                    && engine.progress(id).is_some_and(|p| p.status == QuestStatus::Active && p.counts.first() == Some(&0)))
            });
            if needs && self.wearing_party_outfit(winter) {
                let event = if winter { QuestEvent::WearingWinterOutfit } else { QuestEvent::WearingLuauOutfit };
                self.npc_quest_event(event, out)?;
            }
        }
        Ok(())
    }

    /// Clear only expired offers and active errands, including saved pending reward screens.
    /// A completion and its ordinal survive, so a reconnect cannot award another favor.
    pub(super) fn expire_parties(&mut self, out: &mut Outcome) -> io::Result<()> {
        while let Some(engine) = &mut self.npc_quests {
            let Some(id) = engine.stale_party() else { break; };
            let result = if engine.state().pending_offer == Some(id) {
                engine.decline(id)
            } else {
                engine.abandon(id)
            };
            self.append_npc_quest_outcome(result, out)?;
        }
        Ok(())
    }
}
