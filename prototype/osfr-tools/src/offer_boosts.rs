//! The Marketplace panel on every minigame offer (P-games-window): which store bundles an offer
//! advertises, and the session's watch over the offer that is open.
//!
//! Client evidence (2014 `FreeRealms.exe`):
//! * 39/44 `MiniGameStoreAdvertisementWorldClient` (constructor `009a9f80`, dispatcher `009bfea0`
//!   case 0x2C). Reader `009b5f10`: the 15-byte minigame header, an i32, then `009b0700`'s counted
//!   list of i32 store bundle ids.
//! * `009b6fe0` hands the ids to the store data source `BaseClient.MiniGame.MarketplaceAd` and
//!   calls Lua `OnMarketplaceAd(7, the i32)` on the start handler; `MinigameStartScreen` then
//!   shows the bundles in its flyout, and BUY! opens the Marketplace on them
//!   (`MarketplaceHandler:ShowCustomView`). An encounter's own start packet does the same with
//!   referrer 8 (`00aa36c0`): the context and counted ids are inside 41/114 instead.
//! * The rows come from the client's store, so the bundles must be Marketplace listings the client
//!   already holds (66/5).
//!
//! `offer_boosts.json` combines recorded promotions and reconstructed rotations.

use serde::Deserialize;
use std::{collections::BTreeMap, io, path::Path};

pub const FILE: &str = "offer_boosts.json";
/// The client's bundle id set holds 32 ids (`009b4060`).
pub const MAX_ADS: usize = 32;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MINIGAME: [u8; 2] = [39, 0];
const OFFER: u8 = 16;
const ADVERTISEMENT: u8 = 44;
/// 39/17 start, 39/18 game over, 39/19 end, 39/7 removal: the offer is no longer open.
const CLOSES_OFFER: [u8; 4] = [7, 17, 18, 19];
/// The client's own 39/5 (Go) and 39/6 (leave): the offer is no longer open, whatever the game
/// answers.
const CLIENT_CLOSES_OFFER: [u8; 2] = [5, 6];

/// When the Marketplace rows are pushed (R; see `store_push_note` in the data).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorePush {
    WorldReady,
    #[default]
    FirstOffer,
    Never,
}

/// One advertised bundle. Empty filters mean every game.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ad {
    pub item_id: u32,
    /// MiniGameInfo type ids (`RunSpec::type_id`).
    #[serde(default)]
    pub game_types: Vec<i32>,
    #[serde(default)]
    pub game_ids: Vec<i32>,
    #[serde(default)]
    pub source: String,
}

impl Ad {
    fn fits(&self, game: i32, kind: i32) -> bool {
        (self.game_types.is_empty() || self.game_types.contains(&kind))
            && (self.game_ids.is_empty() || self.game_ids.contains(&game))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    schema_version: u32,
    #[serde(default)]
    source: String,
    pub enabled: bool,
    #[serde(default)]
    pub store_push: StorePush,
    #[serde(default)]
    store_push_note: String,
    #[serde(default)]
    pub use_when_bought_at_offer: bool,
    #[serde(default)]
    use_note: String,
    pub max_ads: usize,
    pub ads: Vec<Ad>,
    /// An event's own ads, by event key: the events framework's hook.
    #[serde(default)]
    pub event_ads: BTreeMap<String, Vec<Ad>>,
    #[serde(default)]
    event_note: String,
}

impl Table {
    /// `offer_boosts.json`, or `None` when the content set has none (no panel is sent).
    pub fn load(directory: &Path) -> io::Result<Option<Self>> {
        let path = directory.join(FILE);
        if !path.is_file() {
            return Ok(None);
        }
        if path.metadata()?.len() > MAX_FILE_BYTES {
            return Err(invalid("offer_boosts.json is too large"));
        }
        let table: Self = serde_json::from_slice(&std::fs::read(path)?).map_err(invalid)?;
        let ads = table.ads.iter().chain(table.event_ads.values().flatten());
        if table.schema_version != 1
            || !(1..=MAX_ADS).contains(&table.max_ads)
            || ads.clone().any(|ad| ad.item_id == 0)
            || ads.count() > 4096
        {
            return Err(invalid("invalid offer_boosts.json"));
        }
        let _ = (&table.source, &table.store_push_note, &table.use_note, &table.event_note);
        Ok(Some(table))
    }

    /// The bundles an offer of `game` (of MiniGameInfo type `kind`) advertises: the live events'
    /// first, then the standing list, each once.
    pub fn ads(&self, game: i32, kind: i32, events: &[String]) -> Vec<u32> {
        let mut ids = Vec::new();
        let event = events.iter().filter_map(|key| self.event_ads.get(key)).flatten();
        for ad in event.chain(&self.ads).filter(|ad| ad.fits(game, kind)) {
            if !ids.contains(&ad.item_id) {
                ids.push(ad.item_id);
            }
        }
        ids
    }
}

/// 39/44: the bundles `instance`'s start screen advertises. `context` reaches Lua as the
/// Marketplace's referrer context (R: the game id).
pub fn ad_packet(instance: i32, game: i32, context: i32, bundles: &[u32]) -> Vec<u8> {
    let mut bytes = crate::minigame::family39_header(ADVERTISEMENT, instance, game);
    bytes.extend(context.to_le_bytes());
    // At most MAX_ADS.
    bytes.extend((bundles.len() as i32).to_le_bytes());
    for id in bundles {
        bytes.extend(id.to_le_bytes());
    }
    bytes
}

fn word(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// 41/114 ends with IsUpdate, MarketplaceId and a counted array of i32 bundle ids
/// (00aa32d0; Sanctuary EncounterDetailsResponsePacket). Only the two layouts we send
/// have known offsets. Never search arbitrary payloads for a candidate count.
fn encounter_panel(inner: &[u8]) -> Option<(i32, i32, usize)> {
    let (kind, count) = if word(inner, 28) == Some(8) && word(inner, 67) == Some(4) {
        // encounter::card::details_packet: no teams or nodes; empty ad list.
        (4, 0)
    } else if word(inner, 16) == Some(2) && matches!(word(inner, 99), Some(2 | 12)) {
        // Race and garage share kart_entry's loading template, including five old listings.
        (word(inner, 138)?, 5)
    } else {
        return None;
    };
    let tail = inner.len().checked_sub(9 + 4 * count)?;
    if inner[tail] != 0 || word(inner, tail + 5)? != count as i32 {
        return None;
    }
    Some((word(inner, 4)?, kind, tail))
}

#[derive(Clone, Copy, Debug)]
enum OfferSource {
    Battle(u32),
    Vehicle,
    Farm,
    Minigame,
}

#[derive(Clone, Debug)]
struct Pending {
    instance: i32,
    source: OfferSource,
    ads: Vec<u32>,
}

/// One session's panel state. Not saved: a new session starts with no offer and no rows sent.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    table: Option<std::sync::Arc<Table>>,
    events: Vec<String>,
    /// The open offer's instance and what it advertises.
    pending: Option<Pending>,
    store_sent: bool,
}

impl Watch {
    pub fn load(directory: &Path) -> io::Result<Self> {
        Ok(Self {
            table: (Table::load(directory)?.filter(|table| table.enabled)).map(Into::into),
            ..Self::default()
        })
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.store_sent = false;
    }

    /// The events framework's hook: the keys of the events running now.
    pub fn set_events(&mut self, keys: Vec<String>) {
        self.events = keys;
    }

    pub fn events(&self) -> &[String] {
        &self.events
    }

    /// The open offer's instance.
    pub fn pending_instance(&self) -> Option<i32> {
        self.pending.as_ref().map(|p| p.instance)
    }

    pub(crate) fn pending_battle(&self) -> Option<u32> {
        match self.pending.as_ref()?.source {
            OfferSource::Battle(id) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn pending_farm(&self) -> Option<i32> {
        let card = self.pending.as_ref()?;
        matches!(card.source, OfferSource::Farm).then_some(card.instance)
    }

    /// Close the offer on its own Go or leave, even if the game sends no reply.
    pub fn inbound(&mut self, inner: &[u8]) {
        let Some(pending) = &self.pending else { return };
        let closes = match pending.source {
            OfferSource::Battle(battle) => {
                crate::encounter::matches_battle_request(inner, battle, pending.instance)
            }
            // Match the same lifecycle header as MinigameRuns::handle_client.
            // A delayed Go from the previous cart or barrel must not dismiss this panel.
            OfferSource::Farm => matches!(inner, [39, 0, 5 | 6, ..])
                && inner.len() == 15 && word(inner, 3) == Some(pending.instance)
                && inner[7..] == [0xff; 8],
            // A delayed encounter Go or leave cannot close a 39/16 offer, even
            // if the two services allocated the same instance number.
            OfferSource::Vehicle if matches!(inner, [41, 0, 108 | 109, 0, ..]) => {
                word(inner, 8) == Some(pending.instance)
            }
            _ => inner.get(..2) == Some(&MINIGAME[..])
                && inner.get(2).is_some_and(|sub| CLIENT_CLOSES_OFFER.contains(sub)),
        };
        if closes || inner == [26, 0, 42, 0] {
            self.pending = None;
        }
    }

    /// Whether an offer is open and advertises every one of `bundles`.
    pub fn advertises(&self, mut bundles: impl Iterator<Item = u32>) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| !p.ads.is_empty() && bundles.all(|id| p.ads.contains(&id)))
    }

    pub fn use_when_bought(&self) -> bool {
        self.table.as_ref().is_some_and(|table| table.use_when_bought_at_offer)
    }

    /// Walk one commit's outgoing packets (each an inner packet after `head` wrapper bytes): every
    /// 39/16 offer is followed by its 39/44, and the Marketplace rows (`store`) go out once per
    /// session, ahead of the first panel: with the commit that entered the world (`entered_world`)
    /// or, failing that, just ahead of the first offer. `listed` says whether a bundle is a Marketplace listing.
    pub fn dress(
        &mut self,
        replies: &mut Vec<Vec<u8>>,
        head: usize,
        wrap: fn(&[u8]) -> Vec<u8>,
        entered_world: bool,
        listed: impl Fn(u32) -> bool,
        store: impl Fn() -> Vec<Vec<u8>>,
    ) {
        let Some(table) = self.table.clone() else {
            return;
        };
        let mut at = 0;
        while at < replies.len() {
            let inner = replies[at].get(head..).unwrap_or_default();
            at += 1;
            let (instance, game, kind, trailer) = if inner.starts_with(&[41, 0, 114, 0]) {
                let Some((game, kind, tail)) = encounter_panel(inner) else { continue };
                let Some(instance) = word(inner, 8) else { continue };
                (instance, game, kind, Some(tail))
            } else {
                if inner.get(..2) != Some(&MINIGAME[..]) {
                    continue;
                }
                let (Some(&sub), Some(instance)) = (inner.get(2), word(inner, 3)) else {
                    continue;
                };
                if sub != OFFER {
                    if CLOSES_OFFER.contains(&sub) && self.pending_instance() == Some(instance) {
                        self.pending = None;
                    }
                    continue;
                }
                let (Some(game), Some(kind)) = (word(inner, 11), word(inner, 35)) else {
                    continue;
                };
                (instance, game, kind, None)
            };
            let mut ads = table.ads(game, kind, &self.events);
            ads.retain(|id| listed(*id));
            ads.truncate(table.max_ads);
            if let Some(tail) = trailer {
                // The ad context is the low word of the encounter id (captured race: 62).
                // Rewrap after resizing: the gateway's length includes the inline list.
                let card = &mut replies[at - 1];
                card.truncate(head + tail + 1);
                card.extend((game & 0xffff).to_le_bytes());
                card.extend((ads.len() as i32).to_le_bytes());
                for id in &ads {
                    card.extend(id.to_le_bytes());
                }
                if head != 0 {
                    *card = wrap(&card[head..]);
                }
            }
            if !ads.is_empty() && !self.store_sent && table.store_push != StorePush::Never {
                self.store_sent = true;
                let rows = store();
                let before = at - 1;
                at += rows.len();
                replies.splice(before..before, rows.iter().map(|p| wrap(p)));
            }
            if !ads.is_empty() && trailer.is_none() {
                replies.insert(at, wrap(&ad_packet(instance, game, game, &ads)));
                at += 1;
            }
            self.pending = Some(Pending {
                instance,
                source: match trailer {
                    Some(_) if kind == 4 => OfferSource::Battle(game as u32),
                    Some(_) => OfferSource::Vehicle,
                    None if kind == 1 && matches!(game, 750..=789 | 801) => OfferSource::Farm,
                    None => OfferSource::Minigame,
                },
                ads,
            });
        }
        if entered_world && !self.store_sent && table.store_push == StorePush::WorldReady {
            self.store_sent = true;
            replies.extend(store().iter().map(|p| wrap(p)));
        }
    }
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}
