//! F3 (rc-0136, owner: "sellable sc mounts and pets aren't clickable to open the shop menu in the
//! overworld"): the Station Cash ride and pet displays that stand in the world. In the original a
//! click on one opened its shop; here every click answered `unknown_runtime_guid`, because the
//! displays are Legacy extra spawns with no NPC content record.
//!
//! Each ride display sells its own listed item, never all items sharing its name.
//! Its click (26/8) opens the client's Station Cash merchant window: 66/42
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
        if crate::world_events::WorldEvents::is_event_guid(target) {
            // Timed mannequins belong to this viewer's live event, not the static NPC table.
            return self.party_display(target, character).is_some();
        }
        self.npc_visibility.as_ref()
            .and_then(|v| v.model_location(target))
            .is_some_and(|(_, zone, at)| zone == character.zone_id && within_reach(at, character))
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
        let winter = crate::station_cash::WINTER_DISPLAYS.iter().any(|&(guid, _)| guid == request.target);
        if let Some(sku) = self.party_display(request.target, character) {
            if let Some(busy) = self.busy_interaction_refusal() { return Ok(Some(busy)); }
            // Innertube's fixed 77038 shirt has only a human male mesh (Models.txt 1).
            let fits = self.inventory.reward_fits_gender(sku, self.gender)
                && (sku != 910_233 || self.look().is_some_and(|look| look.model == 1));
            let Some(shop) = self.npc_coin_shop.as_mut() else { return Ok(None); };
            let Some(offer) = shop.sc_catalogue().party_offer(sku) else { return Ok(None); };
            let mut out = Outcome::default();
            if winter {
                out.replies.push(crate::station_cash::store_packet(shop.sc_catalogue(), &[offer]));
            }
            let rows = std::iter::once((&offer.listing, (!fits).then_some(0)));
            let context = [request.target as u32, (request.target >> 32) as u32, now_ms as u32];
            let window = sc_window(shop, context, u32::MAX, rows)?;
            shop.open_sc_merchant(context, Vec::new());
            if fits { shop.party_display = Some((request.target, offer)); }
            out.replies.push(window);
            return Ok(Some(out));
        }
        // Seasonal displays outside their party window stay closed.
        if winter { return Ok(Some(Outcome::default())); }
        // Only placed displays may open a shop. A name is neither exclusive (the
        // playground chest and both SC chests use 5091) nor stable across tables
        // (Seaside's Bat mount 2241 sells ride 14288, not pet certificates).
        // Legacy spawn GUIDs in npc_spawns_extra.json -> the listed candidate for
        // the matching mounts.json body. Pet displays use bind_adoption_displays.
        let item = match request.target {
            100_000_001_736 => 14288, // Seaside stables
            100_000_001_738 | 100_000_002_268 | 100_000_033_564 | 100_000_033_570 => 76855,
            100_000_001_739 => 76768,
            100_000_001_740 => 38799,
            100_000_004_661 | 100_000_033_565 | 100_000_033_566 => 76853,
            100_000_004_662 | 100_000_033_322 | 100_000_033_569 => 76859,
            100_000_004_663 => 76856,
            100_000_004_770 => 78397, // vehicle displays
            100_000_004_772 => 78332,
            100_000_004_773 => 78396,
            100_000_004_774 => 78394,
            100_000_033_450 => 78395,
            100_000_033_323 => 17197,
            100_000_033_324 => 76875,
            100_000_033_329 => 76873,
            _ => return Ok(None),
        };
        if self.content_npc_key(request.target).is_some() {
            return Ok(None);
        }
        let Some((_, zone, at)) = self.npc_visibility.as_ref()
            .and_then(|visibility| visibility.model_location(request.target))
        else {
            return Ok(None);
        };
        let Some(listing) = self.npc_coin_shop.as_ref()
            .and_then(|shop| shop.sc_catalogue().listing(item)).copied()
        else {
            return Ok(None);
        };
        if character.zone_id != zone || self.busy_interaction_refusal().is_some() || !within_reach(at, character) {
            npc_event(serde_json::json!({
                "event": "sc_display", "guid": request.target, "outcome": "refused"
            }));
            return Ok(Some(Outcome::default()));
        }
        self.open_display_shop(request.target, listing, now_ms).map(Some)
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
        self.open_display_shop(target, listing, now_ms)
    }

    fn open_display_shop(
        &mut self,
        target: u64,
        listing: crate::station_cash::Listing,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        let context = [target as u32, (target >> 32) as u32, now_ms as u32];
        let shop = self.npc_coin_shop.as_mut().expect("display listing came from this shop");
        let window = sc_window(shop, context, u32::MAX, std::iter::once((&listing, None)))?;
        let bundles = vec![listing.bundle_id];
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
