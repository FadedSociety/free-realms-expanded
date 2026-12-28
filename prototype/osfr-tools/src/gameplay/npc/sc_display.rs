//! F3 (rc-0136, owner: "sellable sc mounts and pets aren't clickable to open the shop menu in the
//! overworld"): the Station Cash ride and pet displays that stand in the world. In the original a
//! click on one opened its shop; here every click answered `unknown_runtime_guid`, because the
//! displays are Legacy extra spawns with no NPC content record.
//!
//! A display is a drawn actor with no content record whose nameplate text id is the name of an
//! item the Marketplace lists (the Gold-Tipped Dragon at the Seaside stables shows ride 76855,
//! named 4893). Its click (26/8) opens the client's Station Cash merchant window: 66/42
//! (`00b48a10` case 42 -> `00b40a60` -> `00b3d5f0`) raises `NpcMerchantV2` in its StationCash mode
//! on that bundle. The window's Buy sends 66/43 (`MerchantSell.BuyFromMerchant` `00c0aab0` ->
//! `00b43310` -> `00b3ab20`), paid by `CoinShop::buy_open_bundle` as a Marketplace order. The open
//! window is the coin shop's, the same open-vendor state a coin merchant's 165/8 reads.
use super::*;

/// (R) How near the display a click must come from, as an NPC click's reach.
const REACH_M: f32 = 12.0;

fn window_context(target: u64, now_ms: u64) -> [u32; 3] {
    [target as u32, (target >> 32) as u32, now_ms as u32]
}

impl Gameplay {
    pub(super) fn display_in_reach(&self, target: u64, character: &CharacterState) -> bool {
        self.npc_visibility.as_ref().and_then(|view| view.model_location(target))
            .is_some_and(|(_, zone, at)| zone == character.zone_id && at.iter()
                .zip(character.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>() <= REACH_M * REACH_M)
    }
    /// The 26/8 click on a Station Cash display; `None` for every other actor.
    pub(super) fn sc_display_26_8(
        &mut self,
        inner: &[u8],
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if !inner.starts_with(&[26, 0, 8, 0]) {
            return Ok(None);
        }
        let Ok(request) = npc_interaction::decode_npc_interact_26_8(inner) else {
            return Ok(None);
        };
        if self.content_npc_key(request.target).is_some() {
            return Ok(None);
        }
        let Some(name) = self.npc_visibility.as_ref()
            .and_then(|view| view.shown_spawn(request.target)).map(|actor| actor.name_string_id)
        else {
            return Ok(None);
        };
        let Some(shop) = self.npc_coin_shop.as_ref() else {
            return Ok(None);
        };
        let listings: Vec<crate::station_cash::Listing> = (shop.sc_catalogue().listings().iter())
            .filter(|listing| name > 0 && i64::from(listing.name_id) == i64::from(name))
            .copied()
            .collect();
        if listings.is_empty() {
            return Ok(None);
        }
        if self.busy_interaction_refusal().is_some() || !self.display_in_reach(request.target, character) {
            npc_event(serde_json::json!({
                "event": "sc_display", "guid": request.target, "outcome": "refused"
            }));
            return Ok(Some(Outcome::default()));
        }
        self.open_display_shop(request.target, &listings, now_ms).map(Some)
    }

    /// A named pet may have several palette or reward items. Offer only the
    /// configured Marketplace certificate, and never charge on opening.
    pub(super) fn open_adoption_shop(&mut self, target: u64, item: i32, now_ms: u64) -> io::Result<Outcome> {
        let Some(listing) = self.npc_coin_shop.as_ref()
            .and_then(|shop| shop.sc_catalogue().listing(item as u32)).copied()
        else {
            return Ok(Outcome {
                replies: vec![chat::system("This pet is not available in the Marketplace.")],
                ..Outcome::default()
            });
        };
        self.open_display_shop(target, &[listing], now_ms)
    }

    /// The merchant is an ordinary regional actor for visibility and reach, but
    /// the filmed click opens a timed Station Cash window, not a Talk/Shop menu.
    pub(super) fn travelling_shop(&mut self, actor: u64, target: u64, now_ms: u64) -> io::Result<Outcome> {
        let Some((run, seconds)) = self.current_visit() else {
            return Ok(Outcome::default());
        };
        let Some(shop) = self.npc_coin_shop.as_mut() else {
            return Ok(Outcome::default());
        };
        let offers = self.npc_interaction.as_ref().unwrap().travelling_stock();
        let context = window_context(target, now_ms);
        let Some((store, rows)) = shop.open_visit(context, actor, run, offers)? else {
            return Ok(Outcome::default());
        };
        let window = sc_window(shop, context, seconds,
            rows.iter().map(|row| (&row.listing, Some(row.available))))?;
        Ok(Outcome { replies: vec![store, window], ..Outcome::default() })
    }

    fn open_display_shop(
        &mut self,
        target: u64,
        listings: &[crate::station_cash::Listing],
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let shop = self.npc_coin_shop.as_mut().expect("display listings came from this shop");
        let context = window_context(target, now_ms);
        let window = sc_window(shop, context, u32::MAX, listings.iter().map(|row| (row, None)))?;
        let bundles: Vec<u32> = listings.iter().map(|listing| listing.bundle_id).collect();
        npc_event(serde_json::json!({
            "event": "sc_display", "guid": target, "outcome": "shop", "bundles": bundles
        }));
        // The window reads its bundles from the Marketplace rows (66/5) every world entry's wallet
        // request (66/10) already brought.
        shop.open_sc_merchant(context, bundles);
        Ok(Outcome {
            replies: vec![window],
            ..Outcome::default()
        })
    }
}

fn sc_window<'a>(
    shop: &crate::coin_shop::CoinShop,
    [low, high, stamp]: [u32; 3],
    seconds: u32,
    rows: impl Iterator<Item = (&'a crate::station_cash::Listing, Option<u32>)>,
) -> io::Result<Vec<u8>> {
    let entries = rows.map(|(listing, remaining)| npc_interaction::MerchantEntryV2 {
        item_id: listing.bundle_id,
        icon_id: listing.icon_id,
        tint_value: listing.icon_tint,
        name_id: listing.name_id,
        description_id: listing.description_id,
        quantity_available: remaining.unwrap_or(0),
        members_only: false,
        field_7: 0,
        // MerchantSellSC_DS.FirstItemId names the first delivered item, not the pack.
        first_item_id: shop.sc_catalogue().entries(listing.item_id)
            .next().map_or(0, |(id, _)| id.cast_unsigned()),
        available_tint_group_id: 0,
        can_buy: remaining != Some(0),
    }).collect();
    npc_interaction::encode_merchant_list_66_42(&npc_interaction::MerchantListV2 {
        initial_dword: seconds,
        group: npc_interaction::MerchantGroupV2 {
            fields: [stamp, 0, 0, low, high, 0, 0],
            entries,
        },
    }).map_err(|_| invalid("Station Cash display window could not be encoded"))
}
