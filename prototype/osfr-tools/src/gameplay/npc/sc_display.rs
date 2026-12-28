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

fn within_reach(at: [f32; 3], character: &CharacterState) -> bool {
    at.iter().zip(character.position).map(|(a, b)| (a - b).powi(2)).sum::<f32>() <= REACH_M * REACH_M
}

impl Gameplay {
    pub(super) fn display_in_reach(&self, context: [u32; 3], character: &CharacterState) -> bool {
        let target = u64::from(context[0]) | (u64::from(context[1]) << 32);
        self.npc_visibility.as_ref()
            .and_then(|v| v.actor_name_at(character.zone_id, target))
            .is_some_and(|(_, at)| within_reach(at, character))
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
        let Some((name, at)) = (self.npc_visibility.as_ref())
            .and_then(|visibility| visibility.actor_name_at(character.zone_id, request.target))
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
        if self.busy_interaction_refusal().is_some() || !within_reach(at, character) {
            npc_event(serde_json::json!({
                "event": "sc_display", "guid": request.target, "outcome": "refused"
            }));
            return Ok(Some(Outcome::default()));
        }
        let target = request.target;
        let context = [target as u32, (target >> 32) as u32, now_ms as u32];
        // -1 hides the window's sale timer (`NpcMerchantV2:Show` timeLeft).
        let window = sc_window(shop, context, u32::MAX, listings.iter().map(|row| (row, None)))?;
        let bundles: Vec<u32> = listings.iter().map(|listing| listing.bundle_id).collect();
        npc_event(serde_json::json!({
            "event": "sc_display", "guid": target, "outcome": "shop", "bundles": bundles
        }));
        // The window reads its bundles from the Marketplace rows (66/5) every world entry's wallet
        // request (66/10) already brought.
        if let Some(shop) = self.npc_coin_shop.as_mut() {
            shop.open_sc_merchant(context, bundles);
        }
        Ok(Some(Outcome {
            replies: vec![window],
            ..Outcome::default()
        }))
    }

    /// A fixed SC seller uses the same merchant-only definitions as a timed
    /// visit, but never participates in the rotation or consumes its counters.
    pub(super) fn fixed_sc_shop(&mut self, actor: u64, target: u64, now_ms: u64) -> io::Result<Option<Outcome>> {
        let Some(shop) = &mut self.npc_coin_shop else { return Ok(None) };
        if !shop.marketplace_enabled() || shop.fixed_rows(actor).next().is_none() {
            return Ok(None);
        }
        let context = [target as u32, (target >> 32) as u32, now_ms as u32];
        let window = sc_window(shop, context, u32::MAX,
            shop.fixed_rows(actor).map(|row| (&row.listing, None)))?;
        shop.open_fixed(context, actor);
        Ok(Some(Outcome { replies: vec![window], ..Outcome::default() }))
    }

    /// The filmed click opens the timed window directly. The town is a content
    /// key, but the window and its 66/43 must name the exact actor clicked.
    pub(super) fn travelling_shop(&mut self, actor: u64, target: u64, now_ms: u64) -> io::Result<Outcome> {
        let Some((run, seconds)) = self.current_visit() else {
            return Ok(Outcome::default());
        };
        let Some(shelf) = live_events::merchant_shelf(run, actor) else {
            return Ok(Outcome::default());
        };
        let Some(shop) = &mut self.npc_coin_shop else {
            return Ok(Outcome::default());
        };
        // Two logins can open a returning merchant at identical session uptimes.
        // Give successive visits disjoint stamp ranges within the wire dword.
        let cycle = live_events::CYCLE_MS;
        let stamp = (run * cycle + now_ms % cycle) as u32;
        let context = [target as u32, (target >> 32) as u32, stamp];
        let rows = match shop.open_visit(context, actor, run, shelf) {
            Ok(Some(open)) => open,
            Ok(None) => return Ok(Outcome::default()),
            Err(error) => {
                npc_event(serde_json::json!({"event": "travelling_stock_unavailable", "error": error.to_string()}));
                return Ok(Outcome {
                    replies: vec![chat::system("The travelling shop is unavailable right now.")],
                    ..Outcome::default()
                });
            }
        };
        let window = sc_window(shop, context, seconds,
            rows.iter().map(|row| (&row.listing, Some(row.available))))?;
        Ok(Outcome { replies: vec![window], ..Outcome::default() })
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
        members_only: shop.members_only_pet(listing.item_id),
        field_7: 0,
        // MerchantSellSC_DS.FirstItemId names the first delivered item, not the pack.
        first_item_id: shop.sc_catalogue().entries(listing.item_id)
            .next().map_or(0, |(id, _)| id.cast_unsigned()),
        available_tint_group_id: listing.tint_group_id,
        can_buy: remaining.is_none_or(|left| left > 0 && shop.visit_fits(listing.item_id)),
    }).collect();
    npc_interaction::encode_merchant_list_66_42(&npc_interaction::MerchantListV2 {
        initial_dword: seconds,
        group: npc_interaction::MerchantGroupV2 {
            fields: [stamp, 0, 0, low, high, 0, 0],
            entries,
        },
    }).map_err(|_| invalid("Station Cash display window could not be encoded"))
}
