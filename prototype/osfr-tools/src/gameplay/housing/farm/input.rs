use super::*;
const WUG: u64 = 9_500_000_475;

// R: one radial choice per PC treatment. wndDialog only has five buttons;
// reserve it for the selected treatment's price (the next locale row).
// (tool + 1, Images.txt, action label). Scare uses bare hands, tool zero.
const ORDERS: [(i32, i32, i32); 6] = [
    (1, 35591, 435907),
    (8, 35057, 435909),
    (2, 34961, 435911),
    (10, 35072, 435913),
    (4, 35063, 435915),
    (3, 35054, 435917),
];

fn tooltip(field: &Farm, target: u64, now: u64) -> Option<Vec<u8>> {
    let obj = field.objects.get(&field.id_for(target, now)?)?;
    let Growing(p) = obj.kind else { return None };
    let mut effects = vec![];
    if p.withered(now) {
        effects.push((35344, 435235));
    } else if p.watered.is_none() {
        // yoAEki9JiMM 1:22: water drop, Freshly Planted, time unknown.
        effects.push((35353, 434756));
    }
    if p.fertilized {
        effects.push((35347, 435230));
    }
    if p.damage > 0 {
        // Global.Text 434885/7/9/91: minor, moderate, severe and excessive.
        effects.push((35344, 434885 + 2 * u32::from(p.damage - 1)));
    }
    if let Some(t) = p.active_trouble(now) {
        effects.push(t.status());
    }
    browser::tooltip(target, p.spec().name_id as u32, p.seconds(now), &effects)
}
impl Gameplay {
    fn vending(&mut self, inner: &[u8], ms: u64, open: bool, in_reach: bool) -> io::Result<Outcome> {
        let (Some(npcs), Some(shop)) = (&self.npc_interaction, &self.npc_coin_shop) else {
            return Ok(message("No supplies are available."));
        };
        let merchant = crate::housing_service::fixture_actor_guid(VENDING);
        let supplies = npcs.merchant_items(WUG, self.npc_quests.as_ref());
        if open {
            let gear = farming::FARM_GEAR.iter().filter_map(|&(item, _)| {
                self.inventory.reward_fits_gender(item, self.gender)
                    .then(|| shop.merchant_item(item)).flatten()
            });
            let window = ni::MerchantWindow {
                npc_id: merchant,
                stock_description: None,
                items: gear.chain(supplies).collect(),
            };
            let (replies, stock) =
                npc::coin_merchant_packets(&window, self, ms).map_err(|_| invalid("farm shop"))?;
            self.npc_coin_shop.as_mut().unwrap().open_merchant(stock, false);
            return Ok(Outcome { replies, ..Outcome::default() });
        }
        // Both the player's position and the listing can have changed since
        // opening, including a move in Planning Mode or buying the ride.
        let allowed = inner.starts_with(&[165, 0, 4, 0]) && inner.len() == 28 && in_reach
            && le::u64(inner, 4) == Some(merchant)
            && le::i32(inner, 16).is_some_and(|item| {
                if farming::gear_rank(item).is_some() {
                    self.vendor_rank_eligible(item)
                } else {
                    supplies.into_iter().any(|i| i.item_id == item)
                }
            });
        let shop = self.npc_coin_shop.as_mut().unwrap();
        shop.sync_inventory(self.inventory.clone());
        let tx = if inner.starts_with(&[165, 0, 4, 0]) && !allowed {
            shop.refuse_coin_buy(inner, crate::coin_shop::RESULT_INVALID_ITEM)?
        } else if allowed || in_reach && (
            (inner.starts_with(&[165, 0, 5, 0]) && inner.len() == 20
                && le::u64(inner, 4).is_some_and(|id| id == 0 || id == merchant))
            || (inner.starts_with(&[165, 0, 12, 0]) && inner.len() == 12))
        {
            shop.handle(inner)?
        } else {
            return Ok(message("Move closer to the vending machine."));
        };
        if tx.changed {
            self.inventory = shop.inventory().clone();
        }
        Ok(Outcome {
            replies: tx.replies,
            changed: tx.changed,
            granted_items: tx.granted,
            ..Outcome::default()
        })
    }
    pub(in crate::gameplay) fn handle_farm(
        &mut self,
        inner: &[u8],
        at: &CharacterState,
        ms: u64,
    ) -> io::Result<Option<Outcome>> {
        let Some(session) = self.housing.as_ref().filter(|s| s.farm.is_some()) else {
            return Ok(None);
        };
        if inner.starts_with(&FAMILY) {
            // Pre-farming saves could have ordinary furniture on this lot.
            // Keep its original inventory ledger and editor controls available.
            let request = decode_request(inner);
            if let Some(house) = session.house
                && let Some(field) = session.service.housing.farm(house)
            {
                match request {
                    Ok(Request::Pickup { fixture_guid } | Request::Move { fixture_guid, .. })
                        if !field.objects.contains_key(&fixture_guid)
                            && session.service.lot(house).is_ok_and(|lot| {
                                lot.fixtures.iter().any(|f| f.fixture_guid == fixture_guid)
                            }) =>
                    {
                        return Ok(None);
                    }
                    Ok(Request::PickupAll)
                        if session
                            .service
                            .lot(house)
                            .is_ok_and(|lot| !lot.fixtures.is_empty()) =>
                    {
                        if !field
                            .objects
                            .values()
                            .any(|o| o.kind.movable() && o.kind.item().is_some())
                        {
                            return Ok(None);
                        }
                        let mut staged = self.clone();
                        let Some(mut old) = staged.handle_housing(inner, at)? else {
                            return Ok(None);
                        };
                        if !old.changed {
                            return Ok(Some(old));
                        }
                        let Some(farm) = staged.plan(at, Request::PickupAll)? else {
                            return Ok(None);
                        };
                        if !farm.changed {
                            return Ok(Some(farm));
                        }
                        old.absorb(farm);
                        *self = staged;
                        return Ok(Some(old));
                    }
                    _ => {}
                }
            }
            return match request {
                Ok(
                    req @ (Request::PlaceFixtureRequest { .. }
                    | Request::Place { .. }
                    | Request::Pickup { .. }
                    | Request::PickupAll
                    | Request::Move { .. }
                    | Request::Finish { .. }),
                ) => self.plan(at, req),
                _ => Ok(None),
            };
        }
        let Some((v, field)) = self.current_farm(at) else {
            return Ok(None);
        };
        let now = self.farm_time();
        let b = browser::decode(inner);
        let click = ni::decode_npc_interact_26_8(inner).ok().map(|c| c.target);
        if click.is_some_and(|id| field.drops.contains_key(&id)) {
            let mut out = Outcome::default();
            self.collect_farm_drop(at, ms, click, &mut out)?;
            return Ok(Some(out));
        }
        let market_packet = v.market.as_ref().is_some_and(|m| m.accepts_packet(inner));
        let runway = v.focus.filter(|id| field.objects.get(id).is_some_and(|o| o.kind == Duster));
        let order = if inner.len() == 16 && inner.starts_with(&[26, 0, 10, 0]) {
            crate::le::u64(inner, 4).filter(|&actor| runway.is_some() && field.id_for(actor, now) == runway)
        } else {
            None
        };
        if v.duster_order.is_some() && inner == [26, 0, 4, 0] {
            let visit = self.farm_visit_mut()?;
            visit.duster_order = None;
            visit.focus = None;
            return Ok(Some(Outcome::default()));
        }
        let choice = ni::decode_dialogue_response_26_6(inner).ok().filter(|i| {
            (435907..=435917).contains(i) || v.duster_order.is_some() && *i == ni::GOODBYE_CHOICE_RESPONSE
        });
        // Closing the vending window sends no deselection. The Coin Shop
        // uses merchant 0 / record -1 even if the machine is still focused.
        let sale = v.focus == Some(VENDING) && match inner {
            [165, 0, 4, 0, ..] => le::u64(inner, 4) != Some(0) || le::u32(inner, 12) != Some(u32::MAX),
            [165, 0, 5 | 12, 0, ..] => true,
            _ => false,
        };
        if !market_packet
            && b.is_none()
            && choice.is_none()
            && order.is_none()
            && !sale
            && click.is_none_or(|guid| field.id_for(guid, now).is_none() && v.pest(guid).is_none())
        {
            if click.is_some() && (v.focus.is_some() || v.market.is_some()) {
                let mut out = Outcome::default();
                self.farm_visit_mut()?.close(&mut out);
                if !out.replies.is_empty() {
                    if let Some(mut next) = self.handle_npc_packet(inner, at, ms)? {
                        next.replies.splice(0..0, out.replies);
                        return Ok(Some(next));
                    }
                    return Ok(Some(out));
                }
            }
            return Ok(None);
        }
        let mut out = Outcome::default();
        if let Some(Browser::Tooltip(target)) = b {
            out.replies.extend(tooltip(field, target, now));
            return Ok(Some(out));
        }
        if !v.owner {
            return Ok(Some(message("Only the owner can work this farm.")));
        }
        if session.editing() || self.busy_outside_housing() {
            return Ok(Some(message(
                "Finish your other activity or exit Planning Mode first.",
            )));
        }
        if v.work.is_some() && !matches!(b, Some(Browser::EquipTool(0))) {
            return Ok(Some(out));
        }
        let member = self.game_rules.membership.is_active_at(now);
        let rank = field.working_rank(member);
        let focused = v.focused(field, at);
        if sale {
            return self.vending(inner, ms, false, focused == Some(Vending)).map(Some);
        }
        let mut visit = v.clone();
        let mut events = vec![];
        if market_packet {
            let menu = visit
                .market
                .take()
                .ok_or_else(|| invalid("market closed"))?;
            if focused != Some(Market) || menu.briarwood != visit.briar || menu.actor != at.guid {
                out.replies.extend(menu.close());
            } else {
                let (next, update, customer) = market::select(
                    menu, inner, rank, self.gender, self.farm_boost(ms), &mut self.inventory,
                )?;
                out.replies.extend(update.replies);
                out.changed |= update.changed;
                out.granted_items.extend(update.granted);
                visit.market = next;
                if customer.is_some() {
                    self.advance_playtime(ms);
                    // PFX_coin_gold_head_farmers-market-checkout, only on payment.
                    let coins = crate::encounter::wire::attach(at.guid, 16774, 16774, at.guid);
                    show_action(&mut out, coins);
                }
                match customer {
                    Some(750) => events.push(("market", 0, 1)),
                    Some(770) => events.push(("simone", 0, 1)),
                    _ => {}
                }
            }
        } else if let Some(actor) = order {
            let id = crate::le::i32(inner, 12);
            let Some(&(id, _, label)) = ORDERS.iter().find(|r| Some(r.0) == id) else {
                return Ok(Some(out));
            };
            if focused != Some(Duster) || visit.flight.is_some() || visit.duster_order.is_some() {
                return Ok(Some(out));
            }
            let mut prompt = npc::dialogue_packet_rows((label + 1) as u32, vec![
                ni::dialogue_choice_row(label, 8073),
                ni::dialogue_choice_row(ni::GOODBYE_CHOICE_RESPONSE, 8072),
            ]).map_err(|_| invalid("crop duster confirmation"))?;
            npc::patch_npc_actor(&mut prompt, actor);
            visit.duster_order = Some((label, (id - 1) as u32));
            out.replies.push(prompt);
        } else if let Some(choice) = choice {
            let Some((pending, tool)) = visit.duster_order else { return Ok(Some(out)) };
            visit.close(&mut out);
            let Some(runway) = runway.filter(|_| focused == Some(Duster) && choice == pending) else {
                *self.farm_visit_mut()? = visit;
                return Ok(Some(out));
            };
            let mut bag = self.inventory.clone();
            match spray(field, tool, now, &mut bag) {
                Ok((next, credits)) => {
                    visit.flight = Some(farming::Flight::start(runway, tool, ms)?);
                    self.apply_farm(at.guid, visit, next, Some(bag), credits, &mut out)?;
                    return Ok(Some(out));
                }
                Err(e) => out.replies.push(chat::system(&e.to_string())),
            }
        } else if let Some(request) = b {
            match request {
                Browser::ListTools if focused == Some(Shed) => {
                    let tools: Vec<_> = visit.tools(rank).filter(|t| !t.hidden).collect();
                    out.replies.extend(browser::list_tools(&tools));
                }
                Browser::EquipTool(tool) => {
                    if tool == 0
                        || focused == Some(Shed)
                            && visit
                                .tools(rank)
                                .any(|t| t.id == tool && t.usable && !t.hidden)
                    {
                        visit.switch_tool(&mut self.inventory, tool, None, &mut out)?;
                        if can(tool).is_some() {
                            events.push(("can", 0, 1));
                        }
                        visit.close(&mut out);
                    } else {
                        out.replies.push(browser::equip_tool(false, tool));
                    }
                }
                Browser::SelectSeed {
                    item_id,
                    foundation,
                } => {
                    let seed = item_id as i32;
                    if visit.focus != Some(foundation)
                        || focused != Some(Soil)
                        || !permit(field, rank, seed)
                        || held(&self.inventory, seed) == 0
                    {
                        out.replies.push(browser::add_failure(434900));
                    } else {
                        visit.switch_tool(&mut self.inventory, 14, Some(seed), &mut out)?;
                        visit.close(&mut out);
                        visit.start(
                            at,
                            foundation,
                            crate::housing_service::fixture_actor_guid(foundation),
                            Soil,
                            &self.inventory,
                            now,
                            ms,
                            &mut out,
                        );
                    }
                }
                Browser::Create { first, second } => {
                    let pair = |s: browser::Sample| (s.item_id, s.quantity);
                    if let Some(machine) = visit.focus.filter(|_| focused == Some(Machine)) {
                        match mixing::combine(
                            &mut self.inventory,
                            pair(first),
                            second.map(pair),
                            rank,
                        ) {
                            Ok((seed, n, grant)) => {
                                let source = crate::housing_service::fixture_actor_guid(machine);
                                out.changed = true;
                                out.replies.extend(grant.replies);
                                farming::item_notices(
                                    &self.inventory, &grant.granted, source, at.guid, 0, &mut out.replies,
                                )?;
                                out.granted_items.extend(grant.granted);
                                out.replies.push(browser::create_response(true));
                                events.push(("seed", seed, n));
                                if let Some(other) = second {
                                    events.push(("mix", seed, n));
                                    if (first.item_id == 38736) != (other.item_id == 38736) {
                                        events.push(("wild_mix", seed, 1));
                                    }
                                }
                            }
                            Err(e) => {
                                out.replies.push(browser::create_response(false));
                                out.replies.push(chat::system(&e.to_string()));
                            }
                        }
                    } else {
                        out.replies.push(browser::create_response(false));
                    }
                }
                _ => return Ok(Some(out)),
            }
        } else if let Some(pest) = click.and_then(|guid| visit.pest(guid)) {
            visit.close(&mut out);
            if !member && visit.locked(field, rank) {
                visit.release_locked(&mut self.inventory, &mut out)?;
            } else {
                visit.start_pest(pest, at, &self.inventory, ms, &mut out);
            }
        } else if let Some(target) = click {
            visit.close(&mut out);
            let Some(id) = field.id_for(target, now) else {
                return Ok(None);
            };
            let obj = field.objects[&id];
            if !obj.near(at.position) {
                return Ok(Some(message("Move closer to use that.")));
            }
            visit.focus = Some(id);
            match obj.kind {
                Vending => out.replies.extend(self.vending(inner, ms, true, true)?.replies),
                Shed => out.replies.push(browser::tool_shed()),
                Market => {
                    let learned = self.recipe_catalog.wire_rows(
                        &self.learned_recipes.iter().copied().collect(),
                        &self.inventory,
                    )?;
                    let board = if visit.briar {
                        market::Board::Briarwood
                    } else if self.npc_quests.as_ref()
                        .and_then(|q| q.progress(3_960_009))
                        .is_some_and(|p| p.status == crate::quest_engine::QuestStatus::Active)
                    {
                        market::Board::Chug
                    } else {
                        market::Board::Wilds
                    };
                    let (menu, replies) =
                        market::open(at.guid, target, board, rank, &self.inventory, learned)?;
                    visit.market = Some(menu);
                    out.replies.extend(replies);
                    events.push(("wagon", 0, 1));
                }
                Machine => {
                    out.replies.push(browser::farm_o_matic());
                    events.push(("machine", 0, 1));
                }
                Soil if visit.tool != 14 => {
                    let mut allowed = vec![];
                    let mut hidden = vec![];
                    for c in CROPS {
                        if !self.inventory.has_definition(c.seed) || c.id == 1 && !visit.briar {
                            hidden.push((c.id, c.id));
                        } else if permit(field, rank, c.seed) {
                            allowed.push((c.id, c.seed as u32));
                        }
                    }
                    out.replies
                        .extend(browser::seed_browser(id, &allowed, &hidden));
                }
                Sprinkler(on) | Scarecrow(on) => {
                    let mut next = field.clone();
                    let water = matches!(obj.kind, Sprinkler(_));
                    let kind = if water {
                        Sprinkler(!on)
                    } else {
                        Scarecrow(!on)
                    };
                    let device = Object { kind, ..obj };
                    next.objects.insert(id, device);
                    protect(&mut next, device, now, &mut events);
                    out.replies.push(chat::system(if on {
                        "Protection off."
                    } else {
                        "Protection on."
                    }));
                    self.apply_farm(at.guid, visit, next, None, events, &mut out)?;
                    return Ok(Some(out));
                }
                Duster if visit.flight.is_some() => {
                    out.replies.push(chat::system("The Crop Duster is already flying."));
                }
                Duster => out.replies.push(crate::player_radial::rows_packet(
                    target, "Crop Duster", &ORDERS,
                )),
                Growing(p) if visit.tool == 0 && !p.ripe(now) && p.active_trouble(now).is_none() => {
                    out.replies.extend(tooltip(field, target, now));
                    if p.withered(now) {
                        out.replies.push(chat::system(
                            "Use Miracle Grow to revive this plant or the Scythe to remove it.",
                        ));
                    } else if p.watered.is_none() {
                        out.replies.push(browser::add_failure(434901));
                    } else {
                        out.replies.push(chat::system(&format!(
                            "{} seconds until harvest.",
                            p.seconds(now) as u32
                        )));
                    }
                }
                Weed | Tree | LargeTree | Rock | LargeRocks | Boulder | LargeBoulder | Stump | LargeStump
                    if field.drops.len() >= treasure::MAX_FINDS =>
                {
                    out.replies.push(chat::system("Collect your farm treasure before clearing more land."));
                }
                _ if !member && visit.locked(field, rank) => {
                    visit.release_locked(&mut self.inventory, &mut out)?;
                }
                kind => visit.start(at, id, target, kind, &self.inventory, now, ms, &mut out),
            }
        }
        *self.farm_visit_mut()? = visit;
        for (event, item, n) in events {
            self.farm_event(event, item, n, &mut out)?;
        }
        Ok(Some(out))
    }
}
