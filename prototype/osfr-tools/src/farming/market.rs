//! The cart is the factory view of the recipe book, not a Chef station.
//! ScriptsBase.lua RecipeHandler:Show / BrowserOnUserEvent (29374–29431):
//! Housing:GetIsInFactory selects headings 435232/435234 and sends 26/24.
//! The shopping list then has its own Go button (ljDRabG8Akk, 414–422).

use super::{crops::CROPS, stock};
use crate::{
    chat,
    consumable_effects::Boost,
    inventory::{Inventory, InventoryOutcome, MAX_ITEMS},
    minigame::{
        self, Activity, ActivityFinish, Goal, MinigameRuns, Prize, RunMode, RunSpec, RunState, Wheel,
        WheelSlice,
    },
    recipe_book,
    recipes::{self, RecipeWireComponent, RecipeWireRow},
};
use std::{
    io,
    sync::atomic::{AtomicI32, Ordering},
};

// MiniGameData 750–769 in the same order as ImageSets 7214–7233 and the
// customer introductions 435170–189. Briarwood reuses these portraits and
// names in a different order. The portrait, not the rank, identifies the chef.
const TITLES: [u32; 20] = [
    435208, 435191, 435200, 435195, 435197, 435201, 435193, 435209, 435206, 435204, 435203, 435194,
    435196, 435198, 435192, 435205, 435207, 435199, 435202, 435210,
];

#[derive(Debug)]
struct Order {
    game: i32,
    rank: u32,
    chef: usize,
    // (FactoryBlueprints ID, units of harvested produce), never seed/sample IDs.
    needs: &'static [(usize, u32)],
}

const fn order(game: i32, rank: u32, chef: usize, needs: &'static [(usize, u32)]) -> Order {
    Order {
        game,
        rank,
        chef,
        needs,
    }
}

// Fanbyte FR Place:Wilds Farm (e496059f), Farmer's Market. Edward's tooltip
// (pjvw6oAT-zQ, 32) shows Wildroot, even though Chug teaches Spiralmint.
const WILDS: [Order; 20] = [
    order(750, 1, 0, &[(4, 25), (2, 25)]),
    order(751, 1, 1, &[(3, 25), (4, 25)]),
    order(752, 3, 2, &[(5, 25), (3, 25)]),
    order(753, 5, 3, &[(2, 25), (6, 25), (4, 25)]),
    order(754, 7, 4, &[(7, 25), (3, 25), (4, 25)]),
    order(755, 8, 5, &[(8, 25), (7, 25), (4, 25)]),
    order(756, 9, 6, &[(7, 25), (5, 25), (3, 25), (9, 25)]),
    order(757, 10, 7, &[(5, 25), (3, 25), (10, 25), (9, 25)]),
    order(758, 11, 8, &[(8, 25), (7, 25), (11, 25), (4, 25)]),
    order(759, 12, 9, &[(12, 25), (6, 25), (11, 25), (4, 25)]),
    order(
        760,
        13,
        10,
        &[(13, 25), (7, 25), (3, 25), (10, 25), (4, 50)],
    ),
    order(
        761,
        14,
        11,
        &[(13, 25), (5, 25), (14, 25), (10, 25), (9, 25)],
    ),
    order(
        762,
        15,
        12,
        &[(15, 25), (5, 25), (9, 25), (3, 25), (13, 25)],
    ),
    order(
        763,
        16,
        13,
        &[(7, 25), (8, 50), (16, 25), (11, 50), (4, 50)],
    ),
    order(
        764,
        17,
        14,
        &[(2, 100), (17, 75), (8, 75), (12, 75), (6, 75), (11, 75)],
    ),
    order(
        765,
        18,
        15,
        &[(13, 25), (7, 50), (16, 50), (15, 50), (10, 25), (18, 50)],
    ),
    order(
        766,
        19,
        16,
        &[(13, 25), (5, 25), (14, 25), (10, 25), (9, 25), (19, 25)],
    ),
    order(
        767,
        20,
        17,
        &[(7, 50), (16, 50), (15, 50), (20, 50), (4, 75)],
    ),
    // pjvw6oAT-zQ 48s: Wilds Elden shows 100/100 Honeytwig, not the
    // 20 on Fanbyte. Don't transfer the correction to Briarwood Diggy.
    order(
        768,
        20,
        18,
        &[(2, 125), (12, 100), (17, 75), (11, 100), (6, 100), (8, 75)],
    ),
    order(
        769,
        20,
        19,
        &[(13, 25), (20, 50), (3, 50), (14, 25), (10, 25), (19, 25)],
    ),
];

// FR Place:Briarwood Farm (740cb8ca). Jacque's game 771 is rank 20;
// Truffenglug's list has two 25 Gumdrop lines, combined for the stock check.
const BRIARWOOD: [Order; 20] = [
    order(770, 1, 17, &[(1, 25), (4, 25)]),
    order(772, 1, 9, WILDS[0].needs),
    order(773, 3, 5, WILDS[2].needs),
    order(774, 5, 1, WILDS[3].needs),
    order(775, 7, 16, WILDS[4].needs),
    order(776, 8, 8, WILDS[5].needs),
    order(777, 9, 0, &[(1, 25), (5, 25), (3, 25), (9, 25)]),
    order(778, 10, 15, WILDS[7].needs),
    order(779, 11, 12, WILDS[8].needs),
    order(780, 12, 7, &[(7, 25), (8, 50), (11, 25), (4, 25)]),
    order(781, 13, 4, WILDS[10].needs),
    order(782, 14, 19, WILDS[11].needs),
    order(783, 15, 3, &[(15, 25), (5, 25), (1, 25), (3, 25), (13, 25)]),
    order(
        784,
        16,
        18,
        &[(7, 25), (8, 25), (16, 25), (11, 50), (4, 25)],
    ),
    order(
        785,
        17,
        6,
        &[(2, 75), (17, 50), (8, 50), (12, 75), (6, 75), (11, 75)],
    ),
    order(786, 18, 11, WILDS[15].needs),
    order(787, 19, 2, WILDS[16].needs),
    order(771, 20, 13, WILDS[17].needs),
    order(
        788,
        20,
        10,
        &[(17, 75), (2, 125), (8, 75), (12, 20), (6, 100), (11, 100)],
    ),
    order(789, 20, 14, WILDS[19].needs),
];



impl Order {
    // FactoryRanks 58/63: both fourth tiles show the badge (Bluerose
    // r1QnzF92r-s 160s; Auguste ONZRazRhw1E 46s).
    fn members_only(&self) -> bool {
        self.rank >= super::ranks::FARM_MEMBERS_ONLY_FROM_RANK
    }

    fn produce(&self) -> impl Iterator<Item = (i32, u32)> {
        self.needs
            .iter()
            .map(|&(crop, count)| (CROPS[crop - 1].produce, count))
    }

    fn ready(&self, inventory: &Inventory) -> bool {
        self.produce().all(|(definition, mut remaining)| {
            stock(inventory, definition).any(|(_, count)| {
                remaining = remaining.saturating_sub(count);
                remaining == 0
            })
        })
    }

    fn blocked(&self, rank: u32, inventory: &Inventory) -> Option<&'static str> {
        if self.rank > rank {
            Some("Your current farm rank no longer qualifies for this order.")
        } else if !self.ready(inventory) {
            Some("You need more farm produce to fill this shopping list.")
        } else {
            None
        }
    }

    fn recipe(&self, id: u32, filter: u32, inventory: &Inventory) -> io::Result<RecipeWireRow> {
        let mut components = Vec::with_capacity(self.needs.len());
        for (definition, required_count) in self.produce() {
            let item = inventory.presentation(definition)?;
            // 00c8b360 checks a single instance. Never name a rental; Go can
            // additionally spend across multiple permanent stacks.
            let fullest = stock(inventory, definition).max_by_key(|&(_, count)| count);
            components.push(RecipeWireComponent {
                name_id: item.name_id as u32,
                icon_id: item.icon_id as u32,
                tint_key: item.icon_tint as u32,
                description_id: item.description_id as u32,
                required_count,
                inventory_key: fullest.map_or(0, |(id, _)| id as u32),
                unknown_20: u32::MAX,
                item_definition_id: definition as u32,
            });
        }
        Ok(RecipeWireRow {
            id,
            name_id: TITLES[self.chef],
            icon_id: 7214 + self.chef as u32,
            description_id: 435170 + self.chef as u32,
            members_only: self.members_only(),
            filter_type: filter,
            components,
            passes_requirement: true,
            // (R) The market produces a wheel, not a crafted inventory item.
            item_definition_id: 0,
            tint_key: 0,
            unknown_1c: 0,
            unknown_2c: 0,
        })
    }

    fn coins(&self) -> u32 {
        match self.game {
            // Fanbyte: Assistant Chef Edward's Shopping List (24e2d3) and
            // Farmer's Market - Auguste Frydaze through Glerga, Jacque, Terrence.
            750 => 598,
            751 => 943,
            752 => 1_413,
            // Same basket: ONZRazRhw1E 52–54s shows Auguste paying 880
            // without a buff, r1QnzF92r-s 164–166s Bluerose paying 1760
            // with the coin arrow. Apply Power Hour at checkout, not twice.
            753 | 774 => 880,
            754 => 1_338,
            755 => 1_218,
            756 => 2_998,
            757 => 3_750,
            758 => 1_525,
            759 => 1_350,
            760 => 3_585,
            761 => 5_100,
            763 => 3_248,
            // ljDRabG8Akk 400/436/462s: coin boost visible through both
            // sales. (R) Treat the 10436 and 13156 receipts as 2x payouts.
            764 => 5_218,
            765 => 6_578,
            768 => 7_810, // pjvw6oAT-zQ 56–58s, before the separate wheel prize.
            769 => 6_610,
            // (R) Pro-rate Edward's 50-unit price where no payout survives.
            _ => self.needs.iter().map(|&(_, n)| n).sum::<u32>() * 598 / 50,
        }
    }

    // ONZRazRhw1E 52s and r1QnzF92r-s 250s: Goals (1), completed at
    // checkout, before the wheel. The order itself is the primary goal.
    fn goal(&self, price: u32) -> Goal {
        let name = TITLES[self.chef];
        Goal {
            id: name,
            name_id: name,
            description_id: 435190,
            category: 1,
            bonus: false,
            stars: 0,
            coins: price as i32,
            total: 1,
            failure_condition: false,
            members_only: self.members_only(),
        }
    }

    fn card(&self, price: u32, wheel: &Wheel) -> RunSpec {
        let mut spec = RunSpec::empty(self.game, 1, RunMode::InWorld);
        let goal = self.goal(price);
        spec.name_id = goal.name_id as i32;
        spec.description_id = goal.description_id as i32;
        spec.icon_id = 35556;
        spec.members_only = goal.members_only;
        spec.objectives.push(goal);
        spec.reward_bundles = wheel.offer_bundles();
        // First bundle is the order price; leave the preview for the wheel.
        spec.reward_bundles[1..5].copy_from_slice(&price.to_le_bytes());
        spec
    }

    fn wheel_coins(&self) -> u32 {
        match self.game {
            // r1QnzF92r-s 178–182s: Coins lands *after* the 1760 receipt.
            // Balance 316029 → 318271 includes a separate boosted 482.
            753 => 241,
            _ => 100, // (R) No coin landing recorded for these orders.
        }
    }

    fn wheel(&self, inventory: &Inventory, gender: i32) -> io::Result<Wheel> {
        // General Purpose wheels on the shopping-list pages above. (R) Extend
        // the same supply rotation and apparel tiers to the undocumented lists
        // and Briarwood. The gender filter below splits the paired shirts.
        let supply = match self.rank {
            1 if self.game == 751 => 15963,
            7 | 10 | 13 | 16 | 19 | 20 => 15963, // Bug Repellent
            3 | 8 | 11 | 14 | 17 => super::SOIL,
            _ => 15964, // Fungus Killer
        };
        let clothes: &[i32] = match self.rank {
            1..=3 => &[32543],
            5..=8 => &[7295, 7297],
            9..=12 => &[7291, 33803, 7303],
            13..=16 => &[7293, 7290],
            _ => &[79361, 79421, 33579],
        };

        // A permanent pot for each ingredient, and a single-use transformation
        // for the highest blueprint (all of them on the first three lists).
        // Edward also offers Spiralmint. ljDRabG8Akk 422/450 shows the packet
        // critters and matching pots for Briarmelon / Winter Melon. (R) Apply
        // this pattern to missing wheels. Briarapple has only a named pot.
        let ingredients = if self.game == 750 { WILDS[0].needs } else { self.needs };
        let crops = ingredients
            .iter()
            .map(|&(crop, _)| crop)
            .chain(matches!(self.game, 750 | 772).then_some(3));
        let highest = crops.clone().max();
        // Supplement definitions in PC text order: 435051–069, 435089–107.
        let pots = crops.clone().map(|crop| match crop {
            1 => 910339, // text 435701
            _ => 910320 + (crop as i32 - 2),
        });
        let packets = crops
            .filter(|&crop| crop != 1 && (self.rank <= 3 || Some(crop) == highest))
            // pjvw6oAT-zQ 60s: Elden's packet has the blue and gold
            // Rainbowleaf badge (7283), not the order's Briarmelon.
            .map(|crop| if self.game == 768 { 910318 } else { 910300 + (crop as i32 - 2) });
        let mut wheel = Wheel {
            coins: self.wheel_coins(),
            slices: Vec::with_capacity(self.needs.len() + clothes.len() + 5),
        };
        for item_id in std::iter::once(supply)
            .chain(pots)
            .chain(packets)
            .chain(clothes.iter().copied())
        {
            if inventory.reward_fits_gender(item_id, gender) {
                let item = inventory.presentation(item_id)?;
                wheel.slices.push(WheelSlice {
                    item_id,
                    name_id: item.name_id,
                    icon_id: item.icon_id,
                    quantity: 1,
                    gender: 0,
                });
            }
        }
        Ok(wheel)
    }
}

// (R) Fresh local recipe keys per visit, disjoint from learned patterns. A
// delayed 26/24 cannot select even the same customer in a reopened market.
static NEXT_VISIT: AtomicI32 = AtomicI32::new(0);

#[derive(Clone, Debug)]
pub(crate) struct Menu {
    pub(crate) actor: u64,
    cart: u64,
    pub(crate) briarwood: bool,
    first: u32,
    instance: i32,
    orders: &'static [Order],
    stage: Stage,
}

#[derive(Clone, Debug)]
enum Stage {
    Browsing,
    Offered(Box<Offer>),
    // Already paid. Only a private coin notification can still be pending.
    Sold { wheel_coins: u32, acknowledged: bool },
}

#[derive(Clone, Debug)]
struct Offer {
    order: &'static Order,
    runs: MinigameRuns,
    wheel: Wheel,
    price: u32,
}

impl Menu {
    pub(crate) fn can_fill(&self, instance: i32, rank: u32, inventory: &Inventory) -> bool {
        self.instance == instance && matches!(&self.stage, Stage::Offered(offer)
            if offer.order.blocked(rank, inventory).is_none())
    }

    fn customer(&self, inner: &[u8]) -> Option<&'static Order> {
        let row = match inner {
            [188, 0, 14, 0, ..] if inner.len() == 8 => crate::le::u32(inner, 4)?,
            _ => u32::try_from(recipe_book::decode(inner).ok()??).ok()?,
        };
        self.orders.get(row.checked_sub(self.first)? as usize)
    }

    pub(crate) fn accepts_packet(&self, inner: &[u8]) -> bool {
        if matches!(self.stage, Stage::Browsing) {
            return self.customer(inner).is_some();
        }
        // The PC loses the instance after acknowledging 39/19. Only that
        // already-paid visit may consume its all-minus-one wheel stop.
        inner == [26, 0, 42, 0]
            || (matches!(self.stage, Stage::Sold { acknowledged: true, .. })
                && matches!(inner, [39, 0, 46, ids @ ..] if ids == [0xff; 12]))
            || (inner.len() == 15 && matches!(inner, [39, 0, 5 | 6 | 7 | 46, ..])
                && crate::le::i32(inner, 3) == Some(self.instance))
    }

    fn remove_rows(&self) -> Vec<Vec<u8>> {
        (0..self.orders.len() as u32)
            .map(|i| recipes::encode_recipe_remove(self.first + i))
            .collect()
    }

    pub(crate) fn close(self) -> Vec<Vec<u8>> {
        match &self.stage {
            Stage::Browsing => self.remove_rows(),
            Stage::Offered(offer) => vec![minigame::state_remove_packet(self.instance, offer.order.game)],
            Stage::Sold { .. } => Vec::new(),
        }
    }
}

pub(crate) enum Board {
    Wilds,
    Chug,
    Briarwood,
}

// (R) The older Big Harvest (Fanbyte 9b4db0bf) taught Wildroot. In the final
// client, Chug teaches Spiralmint and promises it fills Edward's order
// (436205, 434448). Keep all other lists and the usual wheel unchanged.
const CHUG: [Order; 20] = {
    let mut board = WILDS;
    board[0].needs = &[(3, 25), (2, 25)];
    board
};

pub(crate) fn open(
    actor: u64,
    cart: u64,
    board: Board,
    rank: u32,
    inventory: &Inventory,
    mut learned: Vec<(u32, RecipeWireRow)>,
) -> io::Result<(Menu, Vec<Vec<u8>>)> {
    let visit = NEXT_VISIT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 13_999_999).then_some(n + 1)
        })
        .map_err(|_| io::Error::other("market instance range exhausted"))?;
    // Between garage (64M) and sword game (79M); one Go per visit.
    let instance = 65_000_001 + visit;
    let first = 1_000_000 + visit as u32 * 20;
    // Pin the list when it is drawn, not when Go arrives. An owner who
    // already grew the recorded Wildroot order can still sell that harvest.
    let farm = match board {
        Board::Briarwood => &BRIARWOOD,
        Board::Chug if !WILDS[0].ready(inventory) => &CHUG,
        Board::Wilds | Board::Chug => &WILDS,
    };
    let orders = &farm[..farm.partition_point(|order| order.rank <= rank)];
    let menu = Menu {
        actor,
        cart,
        briarwood: matches!(board, Board::Briarwood),
        first,
        instance,
        orders,
        stage: Stage::Browsing,
    };
    // 00c8d170: 63/1 prints RecipeLearned for every add. Replace the list
    // silently, retaining every ordinary learned recipe, then filter by visit
    // (00aa0920 -> 00c8cd70). Only the temporary keys come out on close.
    learned.reserve(orders.len());
    for (index, order) in orders.iter().enumerate() {
        let id = first + index as u32;
        learned.push((id, order.recipe(id, first, inventory)?));
    }
    let mut show = vec![26, 0, 25, 0];
    show.extend(first.to_le_bytes());
    show.extend(0_u32.to_le_bytes());
    Ok((
        menu,
        vec![recipes::encode_recipe_replace_all(&learned)?, show],
    ))
}

type Selection = (Option<Menu>, InventoryOutcome, Option<u32>);

fn refused(menu: Menu, message: &str) -> Selection {
    let mut replies = menu.close();
    replies.push(chat::system(message));
    (
        None,
        InventoryOutcome {
            replies,
            ..Default::default()
        },
        None,
    )
}

/// Every successful exchange is already paid when the wheel appears. Its
/// spin, close, disconnect and zone change never owe or repeat a grant.
pub(crate) fn select(
    mut menu: Menu,
    inner: &[u8],
    rank: u32,
    gender: i32,
    boost: Boost,
    inventory: &mut Inventory,
) -> io::Result<Selection> {

    let mut out = InventoryOutcome::default();
    let id = menu.instance;
    if let Stage::Sold { wheel_coins, acknowledged } = menu.stage {
        if inner == [26, 0, 42, 0] {
            return Ok((None, out, None));
        }
        // r1QnzF92r-s 166/178–182s: 1760 at checkout, then 482 after
        // OnLootWheelRotationStopped (39/46), never on the 39/7 ack.
        if wheel_coins > 0 && menu.accepts_packet(inner) && inner[7..] == [0xff; 8] {
            if inner[2] == 7 {
                menu.stage = Stage::Sold { wheel_coins, acknowledged: true };
            } else if inner[2] == 46 {
                out.replies.push(crate::kart_rewards::reward_bundle_toast(
                    menu.cart, menu.actor, wheel_coins, 0,
                )?);
                menu.stage = Stage::Sold { wheel_coins: 0, acknowledged };
            }
        }
        return Ok((Some(menu), out, None));
    }
    let Stage::Offered(offer) = &mut menu.stage else {
        let Some(order) = menu.customer(inner) else {
            return Ok((Some(menu), out, None));
        };
        if inner[0] == 188 {
            // FactoryRecipeTooltipHandler waits for RewardPreview.Entries even
            // on grey rows. Answer while RecipeComponents is live (009bfea0,
            // case 68), not on the next game's 39/16. No guaranteed items:
            // pjvw6oAT-zQ 32s shows ingredients only; the wheel is on the card.
            let preview = RunSpec::empty(order.game, 1, RunMode::InWorld);
            out.replies.push(minigame::reward_update_packet(id, &preview)?);
            return Ok((Some(menu), out, None));
        }
        if let Some(reason) = order.blocked(rank, inventory) {
            return Ok(refused(menu, reason));
        }
        let price = boost.coins(order.coins());
        let mut wheel = order.wheel(inventory, gender)?;
        wheel.coins = boost.coins(wheel.coins);
        let spec = order.card(price, &wheel);
        let mut runs = MinigameRuns::new(id)?;
        out.replies = menu.remove_rows();
        out.replies.extend(runs.offer(spec)?.replies);
        menu.stage = Stage::Offered(Box::new(Offer { order, runs, wheel, price }));
        return Ok((Some(menu), out, None));
    };

    let control = offer.runs.handle_client(inner)?;
    if control.state != Some(RunState::Starting) {
        out.replies = control.replies;
        let closed = matches!(control.state, Some(RunState::Closed | RunState::Cancelled));
        return Ok(((!closed).then_some(menu), out, None));
    }
    let order = offer.order;
    if let Some(reason) = order.blocked(rank, inventory) {
        return Ok(refused(menu, reason));
    }
    // Never pay less than the preview or preserve a bonus past its deadline.
    let price = boost.coins(order.coins());
    if price < offer.price {
        return Ok(refused(menu, "Your coin bonus changed. Reopen the market for a new offer."));
    }
    // A scroll purchased on the card takes effect before Go. Refresh both
    // bundles before Start so the results screen and the wheel agree.
    if price > offer.price {
        offer.price = price;
        offer.wheel.coins = boost.coins(order.wheel_coins());
        let spec = order.card(price, &offer.wheel);
        out.replies.push(minigame::reward_update_packet(id, &spec)?);
    }
    // Require room for any landing before the draw. A near-full wallet or
    // deliberately full bag must never become a way to reroll one prize.
    if !inventory.can_grant_coins(offer.price + offer.wheel.coins) {
        return Ok(refused(
            menu,
            "Make room for more coins before filling this order.",
        ));
    }
    let goal = order.goal(price);
    out.replies.extend([
        minigame::goal_row_packet(&goal),
        minigame::goal_activate_packet(&goal),
    ]);
    out.replies.extend(control.replies); // 39/17 opens on the populated HUD.
    let mut staged = inventory.clone();
    for (definition, mut remaining) in order.produce() {
        for (stack, count) in stock(inventory, definition) {
            let take = remaining.min(count);
            out.replies.extend(staged.consume(stack, take)?.replies);
            remaining -= take;
            if remaining == 0 {
                break;
            }
        }
    }
    if staged.state().items.len() >= MAX_ITEMS {
        return Ok(refused(menu, "Make room in your bag for the market prize."));
    }
    // Roll at Go, not from a predictable visible instance number. Only the
    // server's choice goes into both the inventory and the wheel landing.
    let mut seed = [0; 4];
    getrandom::getrandom(&mut seed).map_err(|_| io::Error::other("market draw unavailable"))?;
    let prize = offer
        .wheel
        .prize(i32::from_le_bytes(seed))
        .ok_or_else(|| io::Error::other("empty market wheel"))?;
    let coins = offer.price + prize.coins();
    let reward = match &prize {
        Prize::Coins(_) => staged.grant_coins(coins)?,
        Prize::Item(slice) => {
            let tint = match slice.item_id {
                79361 => 264, // (R) Darkmatter Kung-Fu Shirt and Snowfall Felt Beret, frame 450.
                79421 => 263,
                _ => 0,
            };
            staged.grant_with_tint(coins, slice.item_id, slice.quantity, tint)?
        }
    };
    out.replies.extend(reward.replies);
    out.granted = reward.granted;
    out.changed = true;
    offer.runs.started(id);
    // 009b6700 invokes ObjectiveComplete on 45/3; the client draws the
    // checkmark and plays sound 15384. No second flash or reward grant.
    out.replies.extend(minigame::goal_progress_packets(goal.id, 1));
    out.replies.extend(minigame::goal_done_packets(goal.id));
    let mut end = offer.runs.finish_win_without_reward(id, order)?.replies;
    minigame::insert_before_close(
        &mut end,
        minigame::wheel_land_packet(id, order.game, &prize),
    );
    out.replies.extend(end);
    out.replies.extend(minigame::goal_panel_clear_packets());
    out.replies.push(crate::kart_rewards::reward_bundle_toast(
        menu.cart, menu.actor, offer.price, 0,
    )?);
    menu.stage = Stage::Sold { wheel_coins: prize.coins(), acknowledged: false };
    *inventory = staged;
    Ok((Some(menu), out, Some(order.game as u32)))
}

// No timed board, job stars or score: filling the entire order wins the game.
impl Activity for Order {
    fn score(&self) -> u32 {
        0
    }

    fn finish(&self) -> Option<ActivityFinish> {
        Some(ActivityFinish {
            won: true,
            stars: 0,
            elapsed_seconds: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::RentalState;
    use std::path::Path;

    fn inventory() -> Inventory {
        Inventory::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("data/release"),
            None,
        )
        .unwrap()
    }

    fn browse(bag: &Inventory, briarwood: bool, rank: u32) -> (Menu, Vec<u8>) {
        let board = if briarwood { Board::Briarwood } else { Board::Wilds };
        let (menu, packets) = open(17, 23, board, rank, bag, Vec::new()).unwrap();
        let mut choose = vec![26, 0, 24, 0];
        choose.extend(&packets[0][7..11]); // First key from the 63/5 recipe table.
        (menu, choose)
    }

    fn go(out: &InventoryOutcome) -> Vec<u8> {
        let info = out
            .replies
            .iter()
            .find(|p| p.starts_with(&[39, 0, 16]))
            .unwrap();
        let mut start = vec![39, 0, 5];
        start.extend(&info[3..7]);
        start.extend([0xff; 8]);
        start
    }

    #[test]
    fn edward_pays_only_on_go_and_only_for_unreserved_produce() {
        let mut bag = inventory();
        bag.grant(0, 38753, 25).unwrap();
        bag.grant(0, 38755, 20).unwrap();
        bag.grant_with_tint(0, 38755, 10, 1).unwrap();
        let mut state = bag.state().clone();
        let stack = state
            .items
            .iter_mut()
            .find(|i| i.definition_id == 38755)
            .unwrap();
        stack.stored_count = 3;
        stack.consumed_count = 2;
        bag.adopt_state(state.clone()).unwrap();
        let (menu, choose) = browse(&bag, false, 1);
        let instance = menu.instance;
        let (offer, out, credit) = select(menu, &choose, 1, 1, Boost::default(), &mut bag).unwrap();
        assert_eq!(credit, None);
        assert_eq!(bag.state(), &state);
        let start = go(&out);
        let (won, out, credit) = select(offer.unwrap(), &start, 1, 1, Boost::default(), &mut bag).unwrap();
        assert_eq!(credit, Some(750));
        assert!(out.changed);
        assert!(stock(&bag, 38753).next().is_none());
        assert!(stock(&bag, 38755).next().is_none());
        let left = bag
            .state()
            .items
            .iter()
            .find(|i| i.definition_id == 38755)
            .unwrap();
        assert_eq!(
            (left.count, left.stored_count, left.consumed_count),
            (5, 3, 2)
        );
        // The random slot may vary, but its landing and payment must agree.
        let landing = out
            .replies
            .iter()
            .find(|p| p.starts_with(&[39, 0, 45]))
            .unwrap();
        let paid = match out.granted.as_slice() {
            [] => Prize::Coins(100),
            &[(id, 1)] => {
                let gift = bag.state().items.iter().find(|i| i.id == id).unwrap();
                let slot = WILDS[0]
                    .wheel(&bag, 1)
                    .unwrap()
                    .slices
                    .into_iter()
                    .find(|s| s.item_id == gift.definition_id)
                    .unwrap();
                Prize::Item(slot)
            }
            other => panic!("unexpected grants {other:?}"),
        };
        assert_eq!(bag.state().coins - state.coins, 598 + paid.coins());
        assert_eq!(*landing, minigame::wheel_land_packet(instance, 750, &paid));
        let paid = bag.state().clone();
        let (_, replay, credit) = select(won.unwrap(), &start, 1, 1, Boost::default(), &mut bag).unwrap();
        assert!(!replay.changed && credit.is_none());
        assert_eq!(bag.state(), &paid);
    }

    #[test]
    fn coin_stop_is_a_single_receipt_not_a_second_grant_or_a_claim_requirement() {
        for (close_first, native_stop) in [(true, false), (false, false), (false, true)] {
            let mut bag = inventory();
            for (item, count) in WILDS[3].produce() {
                bag.grant(0, item, count).unwrap();
            }
            let (menu, _) = browse(&bag, false, 5);
            let mut choose = vec![26, 0, 24, 0];
            choose.extend((menu.first + 3).to_le_bytes());
            let boost = Boost { coins: 100, stars: 0 };
            let send = |menu, packet: &[u8], bag: &mut Inventory| {
                select(menu, packet, 5, 1, boost, bag).unwrap()
            };
            let (Some(mut menu), card, _) = send(menu, &choose, &mut bag) else { panic!() };
            let start = go(&card);
            let mut stop = start.clone();
            stop[2] = 46;
            // Restrict the draw to its real Coins slot, independent of server RNG.
            let Stage::Offered(offer) = &mut menu.stage else { panic!() };
            offer.wheel.slices.clear();
            let balance = bag.state().coins;
            let (Some(mut sold), sale, _) = send(menu, &start, &mut bag) else { panic!() };
            let paid = bag.state().clone();
            assert_eq!(paid.coins - balance, 1_760 + 482);
            let receipt = |coins| crate::kart_rewards::reward_bundle_toast(23, 17, coins, 0).unwrap();
            assert!(sale.replies.contains(&receipt(1_760)));
            assert!(!sale.replies.contains(&receipt(482)));
            if close_first {
                let (closed, out, event) = send(sold, &[26, 0, 42, 0], &mut bag);
                assert!(closed.is_none() && out.replies.is_empty() && event.is_none());
                assert_eq!(bag.state(), &paid);
                continue;
            }
            let mut ack = start.clone();
            ack[2] = 7;
            let mut stale = stop.clone();
            stale[3] ^= 1;
            let mut malformed = stop.clone();
            malformed[7] = 0;
            let mut unkeyed = stop.clone();
            unkeyed[3..7].fill(0xff);
            let mut wrong_ack = ack.clone();
            wrong_ack[3] ^= 1;
            let mut wrong_stop = unkeyed.clone();
            wrong_stop[8] = 0;
            assert!(!sold.accepts_packet(&unkeyed));
            for ignored in [start, wrong_ack, unkeyed.clone(), ack, stale, malformed, wrong_stop] {
                let (next, out, event) = send(sold, &ignored, &mut bag);
                assert!(out.replies.is_empty() && !out.changed && event.is_none());
                sold = next.unwrap();
            }
            let first = if native_stop { &unkeyed } else { &stop };
            assert!(sold.accepts_packet(first));
            let (next, out, event) = send(sold, first, &mut bag);
            assert_eq!(out.replies, [receipt(482)]);
            assert!(!out.changed && event.is_none());
            let other = if native_stop { &stop } else { &unkeyed };
            let (_, replay, event) = send(next.unwrap(), other, &mut bag);
            assert!(replay.replies.is_empty() && !replay.changed && event.is_none());
            assert_eq!(bag.state(), &paid);
        }
    }

    #[test]
    fn two_briarapple_landings_award_individually_placeable_pots() {
        let mut bag = inventory();
        for (item, count) in BRIARWOOD[0].produce() {
            bag.grant(0, item, count * 2).unwrap();
        }
        let mut awards = Vec::new();
        for _ in 0..2 {
            let (menu, choose) = browse(&bag, true, 1);
            let (offer, card, _) = select(menu, &choose, 1, 1, Boost::default(), &mut bag).unwrap();
            let mut menu = offer.unwrap();
            let Stage::Offered(offer) = &mut menu.stage else { panic!() };
            // Keep the real Potted Briarapple slice, independent of the draw.
            offer.wheel.coins = 0;
            offer.wheel.slices.retain(|s| s.name_id == 435701);
            let (_, paid, credit) = select(menu, &go(&card), 1, 1, Boost::default(), &mut bag).unwrap();
            assert_eq!(credit, Some(770));
            awards.extend(paid.granted);
        }
        assert_ne!(awards[0].0, awards[1].0, "a shared stack cannot back two fixtures");
        assert_eq!(stock(&bag, 910339).collect::<Vec<_>>(), awards);
    }

    #[test]
    fn an_enchanted_prize_is_used_once_and_its_pot_is_furniture() {
        use crate::consumable_effects::Kind;
        use crate::housing_service::FixtureConfig;
        use crate::item_bar::{ItemBar, Player, use_wire};

        let content = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut bag = inventory();
        let wheel = WILDS[0].wheel(&bag, 2).unwrap();
        let item = |name| {
            wheel
                .slices
                .iter()
                .find(|s| s.name_id == name)
                .unwrap()
                .item_id
        };
        let pot = item(435089);
        let fixtures = FixtureConfig::load(&content.join("housing_fixtures.json")).unwrap();
        assert_eq!(
            fixtures.row_for_item_definition(pot).unwrap().model_id,
            3682
        );
        let mut bar = ItemBar::load(&content, Default::default(), None).unwrap();
        assert!(bar.effect(pot).is_none());

        let packet = item(435051);
        // DescriptionPane.as only shows Inventory > Use for type 28.
        assert_eq!(bag.presentation(packet).unwrap().item_type, 28);
        let id = bag.grant(0, packet, 2).unwrap().granted[0].0;
        let player = Player {
            guid: 23,
            alive: true,
            can_place_box: false,
            can_heal: false,
            transformed: false,
            can_strike: false,
        };
        let mut request = |action, now| {
            let inner = use_wire::encode_immediate_activation(action, id);
            bar.handle(&inner, &mut bag, &player, now).unwrap().unwrap()
        };
        assert!(!request(use_wire::ImmediateActivation::Check, 0).changed);
        let effect = request(use_wire::ImmediateActivation::Use, 1)
            .effect
            .unwrap();
        assert!(matches!(
            effect.kind,
            Kind::Transform { model_id: 3699, .. }
        ));
        assert_eq!(effect.duration_ms, 30 * 60_000);
        // A replay after the effect and cooldown end still needs a fresh check.
        assert!(!request(use_wire::ImmediateActivation::Use, 1_800_002).changed);
        assert_eq!(stock(&bag, packet).next(), Some((id, 1)));
    }

    #[test]
    fn briarwood_rechecks_bag_on_go_and_ignores_old_requests() {
        let mut bag = inventory();
        bag.grant(0, 14263, 25).unwrap();
        bag.grant(0, 38755, 25).unwrap();
        let (old, choose) = browse(&bag, true, 1);
        let (offer, out, _) = select(old, &choose, 1, 2, Boost::default(), &mut bag).unwrap();
        let stale = go(&out);
        let (_, cancel, credit) = select(offer.unwrap(), &[26, 0, 42, 0], 1, 2, Boost::default(), &mut bag).unwrap();
        assert!(!cancel.changed && credit.is_none());

        let (menu, fresh) = browse(&bag, true, 1);
        assert!(!menu.accepts_packet(&choose));
        let (offer, out, _) = select(menu, &fresh, 1, 2, Boost::default(), &mut bag).unwrap();
        let offer = offer.unwrap();
        assert!(!offer.accepts_packet(&stale));
        let mut state = bag.state().clone();
        let apple = state
            .items
            .iter_mut()
            .find(|i| i.definition_id == 14263)
            .unwrap();
        apple.rental = Some(RentalState {
            expiration: 99999,
            upsells: 0,
            bundle_id: 0,
        });
        bag.adopt_state(state.clone()).unwrap();
        let (_, refused, credit) = select(offer, &go(&out), 1, 2, Boost::default(), &mut bag).unwrap();
        assert!(!refused.changed && credit.is_none());
        assert_eq!(bag.state(), &state);
    }

    #[test]
    fn market_reserves_a_prize_record_only_at_the_inventory_ceiling() {
        let mut bag = inventory();
        for (item, count) in WILDS[0].produce() {
            bag.grant(0, item, count + 1).unwrap(); // No stack disappears at checkout.
        }
        bag.fill_to(MAX_ITEMS, 1195);
        let before = bag.state().clone();
        for full in [true, false] {
            let (menu, choose) = browse(&bag, false, 1);
            let (offer, out, _) = select(menu, &choose, 1, 1, Boost::default(), &mut bag).unwrap();
            let (_, sale, credit) =
                select(offer.unwrap(), &go(&out), 1, 1, Boost::default(), &mut bag).unwrap();
            if full {
                assert!(!sale.changed && credit.is_none());
                assert_eq!(bag.state(), &before);
                bag.consume(before.items.last().unwrap().id, 1).unwrap();
            } else {
                assert!(sale.changed);
                assert_eq!(credit, Some(750));
                for (item, _) in WILDS[0].produce() {
                    assert_eq!(stock(&bag, item).next().unwrap().1, 1);
                }
            }
        }
    }

    #[test]
    fn a_full_wallet_or_a_lapsed_rank_cannot_cost_any_crops() {
        let mut bag = inventory();
        for (item, count) in BRIARWOOD[9].produce() {
            bag.grant(0, item, count).unwrap();
        }
        let (mut state, rank) = (bag.state().clone(), 12);
        let gumdrop = state
            .items
            .iter_mut()
            .find(|i| i.definition_id == 38759)
            .unwrap();
        assert_eq!(gumdrop.count, 50);
        gumdrop.stored_count = 1;
        bag.adopt_state(state).unwrap();
        assert!(!BRIARWOOD[9].ready(&bag));
        bag.grant(0, 38759, 1).unwrap();
        for effective_rank in [4, rank] {
            let (menu, _) = browse(&bag, true, rank);
            let mut choose = vec![26, 0, 24, 0];
            choose.extend((menu.first + 9).to_le_bytes());
            let (offer, out, _) = select(menu, &choose, rank, 1, Boost::default(), &mut bag).unwrap();
            let mut state = bag.state().clone();
            if effective_rank == rank {
                state.coins = i32::MAX as u32;
                bag.adopt_state(state.clone()).unwrap();
            }
            let (_, refused, credit) =
                select(offer.unwrap(), &go(&out), effective_rank, 1, Boost::default(), &mut bag).unwrap();
            assert!(!refused.changed && credit.is_none());
            assert_eq!(bag.state(), &state);
        }
    }
}
