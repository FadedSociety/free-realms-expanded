//! Shared housing directory. Only this gateway event loop writes the sidecar. Each operation
//! reads a fresh, bounded ledger and publishes a single atomic replacement before replying.
//! Entries are not grants: check the current owner account, lot, lock and ignores on every use.
use super::*;
use osfr_tools::housing::LotSnapshot;
use osfr_tools::housing_rating::{
    Browse, CandidateInfoReply, CandidateRatingInfo, DirectoryEntry, DirectoryRequest as Request,
    MAX_STRING, Page, encode_page, vote_reply,
};
use osfr_tools::character_store::replace_bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{cell::LazyCell, io::Read, sync::Arc};

const DIRECTORY_BYTES: u64 = 8 * 1024 * 1024; // Local JSON ceiling, not a client limit.
const PAGE_SIZE: usize = 50;
const SEARCH_MS: u64 = 2_500; // 00ac7260: 2500.0 default; milliseconds reconstructed.

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    owner: u64,
    account: u64,
    property: i32,
    published: u64,
    name: String,
    description: String,
    keywords: String,
    // Build Guides/Gameplay/Housing: one vote per account per house. Don't cache a separate
    // aggregate that can get out of step on a failed write or unpublish.
    votes: BTreeMap<u64, u8>,
}

type Directory = BTreeMap<u64, Listing>;

fn valid_text(value: &str) -> bool {
    value.len() <= MAX_STRING && !value.contains(['<', '>']) && !value.chars().any(char::is_control)
}

fn valid_name(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 64 && valid_text(value)
}

impl Listing {
    fn valid(&self) -> bool {
        self.owner != 0 && self.account != 0 && self.property > 0 && self.published != 0
            && valid_name(&self.name) && valid_text(&self.description) && valid_text(&self.keywords)
            && self.votes.iter().all(|(&account, stars)| {
                account != 0 && account != self.account && (1..=5).contains(stars)
            })
    }

    fn rating(&self) -> f32 {
        let count = self.votes.len();
        if count == 0 {
            return 0.0;
        }
        let sum: u64 = self.votes.values().copied().map(u64::from).sum();
        (sum as f64 / count as f64) as f32
    }

    fn eligible(&self, house: u64, viewer: Viewer) -> bool {
        viewer.visiting == Some(house) && viewer.account != 0
            && viewer.account != self.account && viewer.character != self.owner
            && !self.votes.contains_key(&viewer.account)
    }

    fn candidate(&self, house: u64, name: &str, viewer: Viewer) -> CandidateRatingInfo {
        CandidateRatingInfo {
            candidate_id: house.to_string(),
            owner_name: name.to_owned(),
            house_name: self.name.clone(),
            rating: self.rating(),
            votes: self.votes.len() as i32,
            has_rating: true,
            can_vote: self.eligible(house, viewer),
        }
    }
}

fn path(state: &Path) -> PathBuf {
    state.with_extension("housing-directory.json")
}

fn journal(state: &Path) -> PathBuf {
    state.with_extension("housing-directory.undo")
}

fn read_bounded(file: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let file = match fs::File::open(file) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid_io("housing transaction exceeds local storage limit"));
    }
    Ok(Some(bytes))
}

fn load(state: &Path) -> io::Result<Directory> {
    if journal(state).try_exists()? {
        return Err(invalid_io("housing directory needs recovery"));
    }
    let Some(bytes) = read_bounded(&path(state), DIRECTORY_BYTES)? else {
        return Ok(Directory::new());
    };
    decode(&bytes)
}

fn decode(bytes: &[u8]) -> io::Result<Directory> {
    let listings: Directory = serde_json::from_slice(bytes).map_err(invalid_io)?;
    if listings.iter().any(|(&id, row)| id == 0 || !row.valid()) {
        return Err(invalid_io("invalid housing directory"));
    }
    Ok(listings)
}

fn encode(listings: &Directory) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(listings).map_err(invalid_io)?;
    if bytes.len() as u64 > DIRECTORY_BYTES {
        return Err(invalid_io("housing directory exceeds local storage limit"));
    }
    Ok(bytes)
}

#[cfg(test)]
fn persist(state: &Path, listings: &Directory) -> io::Result<()> {
    replace_bytes(&path(state), &encode(listings)?)
}

// As for gift settlements, the character's atomic replacement is the commit point.
// The event loop is the sole writer. Never accept a path or character data from a receipt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    guid: u64,
    prior: Option<[u8; 32]>,
    before: Option<String>,
    after: [u8; 32],
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn fingerprint(character: &Path) -> io::Result<Option<[u8; 32]>> {
    Ok(read_bounded(character, osfr_tools::game_store::MAX_SNAPSHOT_BYTES as u64)?
        .as_deref().map(digest))
}

impl Undo {
    fn rollback(&self, state: &Path) -> io::Result<()> {
        let current = read_bounded(&path(state), DIRECTORY_BYTES)?;
        let before = self.before.as_deref().map(str::as_bytes);
        if current.as_deref() == before {
            return Ok(());
        }
        if current.as_deref().map(digest) != Some(self.after) {
            return Err(invalid_io("housing directory changed during recovery"));
        }
        if let Some(bytes) = before {
            decode(bytes)?;
            replace_bytes(&path(state), bytes)
        } else {
            fs::remove_file(path(state))
        }
    }
}

pub(super) fn recover(options: &Options) -> io::Result<()> {
    let file = journal(&options.state);
    // Quoting the original JSON string can double its size.
    let Some(bytes) = read_bounded(&file, 2 * DIRECTORY_BYTES + 1024)? else { return Ok(()) };
    let undo: Undo = serde_json::from_slice(&bytes).map_err(invalid_io)?;
    let character = if options.account_store.is_some() {
        character_state_path(&options.state, undo.guid)
    } else {
        options.state.clone()
    };
    if fingerprint(&character)? == undo.prior {
        undo.rollback(&options.state)?;
    }
    fs::remove_file(file)
}

pub(super) struct Write {
    state: PathBuf,
    listings: Directory,
}

impl Write {
    fn begin(&self, guid: u64, character: &Path, coupled: bool) -> io::Result<Option<Undo>> {
        let state = &self.state;
        let bytes = encode(&self.listings)?;
        if !coupled {
            replace_bytes(&path(state), &bytes)?;
            return Ok(None);
        }
        let undo = Undo {
            guid,
            prior: fingerprint(character)?,
            before: read_bounded(&path(state), DIRECTORY_BYTES)?
                .map(String::from_utf8).transpose().map_err(invalid_io)?,
            after: digest(&bytes),
        };
        replace_bytes(&journal(state), &serde_json::to_vec(&undo).map_err(invalid_io)?)?;
        if let Err(error) = replace_bytes(&path(state), &bytes) {
            fs::remove_file(journal(state))?;
            return Err(error);
        }
        Ok(Some(undo))
    }

    pub(super) fn commit(
        self, guid: u64, character: &Path, coupled: bool,
        save_character: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<bool> {
        let undo = match self.begin(guid, character, coupled) {
            Ok(Some(undo)) => undo,
            Ok(None) => return Ok(true),
            Err(error) => {
                event(json!({"event": "housing_directory_write_failed", "reason": error.to_string()}));
                return Ok(false);
            }
        };
        let result = save_character();
        if result.is_err() {
            undo.rollback(&self.state)?;
        }
        // A cleanup failure cannot undo an already committed save. Block further directory
        // access until startup can resolve the receipt under the save lease.
        if let Err(error) = fs::remove_file(journal(&self.state)) {
            event(json!({"event": "housing_directory_cleanup_failed", "reason": error.to_string()}));
        }
        result.map(|()| true)
    }
}

/// Only an owner lookup hint for a legacy lot id. Admission rechecks the actual lot below.
pub(super) fn owner(state: &Path, house: u64) -> Option<u64> {
    Some(load(state).ok()?.get(&house)?.owner)
}

// 00ac5250 refuses a FactoryPlot (009d9c10). The owner's first entry initializes
// its farm before any publication can be requested.
fn publishable(lot: &LotSnapshot) -> bool {
    !lot.locked && lot.farm.is_none()
}

/// A 127/14 can describe many lots; consult the ledger at most once per admission.
pub(super) fn publications(state: &Path) -> impl Fn(&LotSnapshot, u64) -> bool + '_ {
    let directory = LazyCell::new(move || load(state).ok());
    move |lot: &LotSnapshot, account| {
        publishable(lot) && directory.as_ref()
            .and_then(|rows| rows.get(&lot.lot_guid))
            .is_some_and(|row| {
                row.owner == lot.owner_guid && row.account == account && row.property == lot.property_id
            })
    }
}

#[derive(Clone, Copy)]
struct Viewer {
    character: u64,
    account: u64,
    visiting: Option<u64>,
}

impl Viewer {
    fn from_session(me: &Session, game: &Gameplay) -> Self {
        Self {
            character: me.character_guid,
            account: me.account_guid,
            // A staff inspection is not a qualifying visit for ratings.
            visiting: game.visiting_house().filter(|_| me.pending_housing.inspection.is_none()),
        }
    }
}

struct Owner {
    account: u64,
    name: String,
    friend: bool,
    open: BTreeMap<u64, i32>,
}

// One account read per request at most, and one strict save read per relevant offline owner.
// Never serve a disk copy while the owner has a selected session (including while zoning).
fn resolve<'a>(
    me: &'a Session,
    game: &'a Gameplay,
    options: &'a Options,
    world: &'a SharedWorld,
    sessions: &'a SessionMap,
) -> impl Fn(u64) -> Option<Owner> + 'a {
    let accounts = LazyCell::new(move || AccountStore::load(options.account_store.as_ref()?).ok());
    move |guid| {
        if world.trade_recovery.contains_key(&guid) {
            return None;
        }
        let live = std::iter::once(me).chain(sessions.values())
            .find(|s| s.selected_character && s.character_guid == guid);
        let (account, name) = if let Some(session) = live {
            if let Some(id) = world.identities.get(&guid).or(session.social_identity.as_ref()) {
                if id.account_id != session.account_guid || id.character_guid != guid {
                    return None;
                }
                (session.account_guid, id.name.display())
            } else if options.account_store.is_none() && options.identity.is_none()
                && guid == me.character_guid && session.account_guid == guid
            {
                // Direct solo login has self-data but no social profile. Never infer
                // another owner's identity or repair a missing account-store record.
                (guid, game.session_avatar_name().to_owned())
            } else {
                return None;
            }
        } else {
            if world.active_sessions.contains_key(&guid) {
                return None;
            }
            let record = accounts.as_ref()?.character(guid)?;
            (record.owner_account_id, record.identity.display_name())
        };
        if account == 0 || name.is_empty() || !valid_text(&name) {
            return None;
        }
        let friend = guid != me.character_guid && house_visits::relationship(
            world, &options.state, guid, account, me.character_guid,
        )?;
        let lots = match live {
            Some(_) if guid == me.character_guid => game.own_house_lots(),
            Some(session) => session.gateway.gameplay()?.own_house_lots(),
            None => house_visits::offline_lots(game, &options.state, guid, None)?.0,
        };
        let open = lots.into_iter().filter(|lot| lot.owner_guid == guid && publishable(lot))
            .map(|lot| (lot.lot_guid, lot.property_id)).collect();
        Some(Owner { account, name, friend, open })
    }
}

impl Owner {
    fn shows(&self, house: u64, row: &Listing) -> bool {
        self.account == row.account && self.open.get(&house) == Some(&row.property)
    }
}

fn visible<'a>(
    owners: &'a BTreeMap<u64, Option<Owner>>,
    house: u64,
    row: &Listing,
) -> Option<&'a Owner> {
    owners.get(&row.owner)?.as_ref().filter(|owner| owner.shows(house, row))
}

fn info(correlation: u64, candidates: Vec<CandidateRatingInfo>) -> io::Result<Vec<u8>> {
    CandidateInfoReply { correlation, candidates }.encode_inner()
}

/// A missing, stale or denied publication has the same wire result as an unknown id. A
/// successful removal drops the votes in the same replacement as the listing itself.
fn handle(
    directory: &mut Directory,
    viewer: Viewer,
    request: Request<'_>,
    resolve: impl Fn(u64) -> Option<Owner>,
) -> io::Result<(Vec<Vec<u8>>, bool)> {
    let who = viewer.character;
    let mut replies = Vec::new();
    let mut changed = false;
    match request {
        Request::Publish { house, owner, name, description, keywords } => {
            if viewer.visiting == Some(house) && owner == who && valid_name(name)
                && valid_text(description) && valid_text(keywords)
                && let Some(source) = resolve(who)
                && source.account == viewer.account
                && let Some(&property) = source.open.get(&house)
            {
                // Retrying Publish must not erase votes, rename an active entry or bump New.
                if !directory.contains_key(&house) {
                    let latest = directory.values().map(|l| l.published).max().unwrap_or(0);
                    let published = latest.checked_add(1).ok_or_else(|| invalid_io("publication order"))?;
                    directory.insert(house, Listing {
                        owner: who, account: viewer.account, property, published,
                        name: name.to_owned(), description: description.to_owned(),
                        keywords: keywords.to_owned(), votes: BTreeMap::new(),
                    });
                    changed = true;
                }
                let listing = &directory[&house];
                if listing.owner == who && source.shows(house, listing) {
                    replies.push(info(who, vec![listing.candidate(house, &source.name, viewer)])?);
                }
            }
        }
        Request::Remove { house } => {
            // A locked home may still be taken down. Only the original publisher can do it.
            if directory.get(&house).is_some_and(|row| row.owner == who && row.account == viewer.account) {
                let row = directory.remove(&house).expect("publisher matched");
                let publisher = resolve(who);
                let name = publisher.as_ref().map_or("", |source| source.name.as_str());
                let mut candidate = row.candidate(house, name, viewer);
                candidate.has_rating = false;
                candidate.rating = 0.0;
                candidate.votes = 0;
                replies.push(info(who, vec![candidate])?);
                changed = true;
            }
        }
        Request::Vote { house, voter, stars } => {
            if voter == who
                && let Some(row) = directory.get_mut(&house)
                && row.eligible(house, viewer)
                && let Some(owner) = resolve(row.owner)
                && owner.shows(house, row)
            {
                row.votes.insert(viewer.account, stars);
                replies.push(vote_reply(who, true));
                replies.push(info(who, vec![row.candidate(house, &owner.name, viewer)])?);
                changed = true;
            } else {
                replies.push(vote_reply(who, false));
            }
        }
        Request::Info { correlation, owner, house } => {
            // 00ac2a10 asks for My Houses even while visiting someone. 00ac36c0
            // supplies the specific house id for the in-zone panel.
            let mut candidates = Vec::new();
            let mut owners = BTreeMap::new();
            for (&id, row) in directory.iter() {
                if house.map_or(owner != row.owner, |target| target != id) {
                    continue;
                }
                owners.entry(row.owner).or_insert_with(|| resolve(row.owner));
                if let Some(source) = visible(&owners, id, row) {
                    candidates.push(row.candidate(id, &source.name, viewer));
                }
            }
            replies.push(info(correlation, candidates)?);
        }
        request => {
            let (page, correlation, mode, search, mut previous) = match request {
                Request::Browse { mode, previous } => (Page::Browse, who, mode, None, previous),
                Request::Search { correlation, query } => (
                    Page::Search, correlation, Browse::Popular, Some(query.to_lowercase()), Vec::new(),
                ),
                Request::Featured { correlation } => (
                    Page::Featured, correlation, Browse::Popular, None, Vec::new(),
                ),
                _ => unreachable!(),
            };
            let mut owners = BTreeMap::new();
            for row in directory.values() {
                owners.entry(row.owner).or_insert_with(|| resolve(row.owner));
            }
            let mut rows = Vec::new();
            for (&house, row) in directory.iter() {
                let Some(owner) = visible(&owners, house, row) else { continue };
                if mode == Browse::Friends && !owner.friend {
                    continue;
                }
                if let Some(query) = &search && !query.is_empty()
                    && ![&owner.name, &row.name, &row.keywords, &row.description]
                        .iter().any(|text| text.to_lowercase().contains(query))
                {
                    continue;
                }
                rows.push(DirectoryEntry {
                    house, property: row.property, owner: row.owner, owner_name: &owner.name, name: &row.name,
                    keywords: &row.keywords, description: &row.description,
                    rating: row.rating(), votes: row.votes.len() as i32,
                });
            }
            // New is publication order (R). No reliable last-visit timestamps exist; equal
            // ratings and vote counts use a deterministic house id tie-breaker instead.
            rows.sort_unstable_by(|a, b| {
                if mode == Browse::New {
                    directory[&b.house].published.cmp(&directory[&a.house].published)
                } else {
                    b.rating.total_cmp(&a.rating).then(b.votes.cmp(&a.votes))
                }.then(a.house.cmp(&b.house))
            });
            let total = rows.len();
            // More replaces the client's rows (00c869e0), not an append. Advance
            // only from a complete page in this viewer's current ranking (R).
            // Stale hints, a different ranking or the last page restart at the top.
            let entries = match page {
                Page::Browse => {
                    let mut pages = rows.chunks(PAGE_SIZE);
                    if previous.len() == PAGE_SIZE {
                        previous.sort_unstable();
                        let _ = pages.find(|page| page.len() == PAGE_SIZE
                            && page.iter().all(|row| previous.binary_search(&row.house).is_ok()));
                    }
                    pages.next().unwrap_or(&rows[..total.min(PAGE_SIZE)])
                }
                // 00abc0d0 replaces the search list. There is no continuation field.
                Page::Search => &rows[..total.min(osfr_tools::housing_native::MAX_COUNT)],
                Page::Featured => &rows[..total.min(1)],
            };
            replies.push(encode_page(page, correlation, entries, total)?);
        }
    }
    Ok((replies, changed))
}

// 00ac5250 sends Publish before Unlock; 00ac8680 sends Remove after PickupAll.
// Match only the next corresponding command for this visit, not the next datagram.
const FOLLOW_UP_MS: u64 = 2_000;

#[derive(Clone, Default)]
pub(super) struct Pending {
    publish: Option<(u64, u64, Arc<[u8]>)>,
    pickup: Option<(u64, u64)>,
    /// Authorized owner and lot for this scene only. Never a pass for list or enter.
    pub(super) inspection: Option<(u64, u64)>,
}

impl Pending {
    fn retain(&mut self, visiting: Option<u64>, now_ms: u64) {
        let expired = |id, at| visiting != Some(id) || now_ms.saturating_sub(at) > FOLLOW_UP_MS;
        if self.publish.as_ref().is_some_and(|&(id, at, _)| expired(id, at)) {
            self.publish = None;
        }
        if self.pickup.is_some_and(|(id, at)| expired(id, at)) {
            self.pickup = None;
        }
    }
}

struct Stage {
    pending: Pending,
    last_search_ms: Option<u64>,
    directory: Option<Directory>,
    changed: bool,
}

impl Stage {
    fn route(
        &mut self, me: &Session, options: &Options, world: &SharedWorld, sessions: &SessionMap,
        now_ms: u64, game: &Gameplay, inner: &[u8], replies: &mut Vec<Vec<u8>>, start: usize,
    ) -> io::Result<bool> {
        let Some(catalog) = game.visit_catalog().filter(|_| me.selected_character) else {
            return Ok(false);
        };
        let viewer = Viewer::from_session(me, game);
        self.pending.retain(viewer.visiting, now_ms);
        let mut paired = false;
        let publish;
        let request = match inner {
            [127, 0, 4, 0] => {
                let Some(house) = viewer.visiting.filter(|&id| catalog.has_own_lot(id)) else {
                    return Ok(false);
                };
                self.pending.publish = None;
                self.pending.pickup = Some((house, now_ms));
                // Only this pickup's actual fixture removals count. A denial (including
                // inventory exhaustion) and an empty lot both keep their listing and votes.
                if !replies[start..].iter().any(|r| r.get(7..11) == Some(&[127, 0, 41, 0])) {
                    return Ok(false);
                }
                paired = true;
                Request::Remove { house }
            }
            [127, 0, 11, 0] => {
                self.pending.pickup = None;
                let Some((house, _, packet)) = self.pending.publish.take() else { return Ok(false) };
                if !game.own_house_lot(house).is_some_and(|lot| publishable(&lot)) {
                    return Ok(false);
                }
                publish = packet;
                paired = true;
                Request::decode(&publish).ok_or_else(|| invalid_io("invalid pending publication"))?
            }
            [174, 0, ..] => {
                let Some(request) = Request::decode(inner) else { return Ok(false) };
                if let Request::Remove { house } = request {
                    if self.pending.pickup.is_some_and(|(id, _)| id == house) {
                        self.pending.pickup = None;
                        return Ok(true);
                    }
                    if viewer.visiting == Some(house) {
                        self.pending.publish = None;
                    }
                }
                request
            }
            _ => return Ok(false),
        };
        if matches!(request, Request::Search { .. }) {
            if self.last_search_ms.is_some_and(|last| now_ms.saturating_sub(last) < SEARCH_MS) {
                return Ok(true);
            }
            self.last_search_ms = Some(now_ms);
        }
        if let Request::Publish { house, owner, name, description, keywords } = &request {
            if viewer.visiting != Some(*house) || *owner != viewer.character
                || !valid_name(name) || !valid_text(description) || !valid_text(keywords)
                || [*name, *description, *keywords].iter().any(|text| {
                    !text.is_empty() && me.chat_permissions.authorize_free_text(text).is_err()
                })
            {
                return Ok(true);
            }
            self.pending.pickup = None;
            if !paired && game.own_house_lot(*house).is_some_and(|lot| lot.locked) {
                self.pending.publish = Some((*house, now_ms, Arc::from(inner)));
                return Ok(true);
            }
        }
        if self.directory.is_none() {
            match load(&options.state) {
                Ok(rows) => self.directory = Some(rows),
                Err(error) if paired => return Err(error),
                Err(error) => {
                    event(json!({"event": "housing_directory_unavailable", "reason": error.to_string()}));
                    return Ok(false); // Preserve the standalone empty Info fallback.
                }
            }
        }
        let directory = self.directory.as_mut().expect("directory loaded");
        let (packets, changed) = handle(directory, viewer, request,
            resolve(me, game, options, world, sessions))?;
        self.changed |= changed;
        replies.extend(packets.iter().map(|packet| wrap_application(packet)));
        Ok(true)
    }
}

pub(super) fn stage(
    me: &mut Session, gateway: &mut Gateway, message: &[u8], now_ms: u64,
    raven_lift: Option<[f32; 3]>, options: &Options, world: &SharedWorld, sessions: &SessionMap,
) -> io::Result<(GatewayOutcome, Pending, Option<Write>)> {
    let mut stage = Stage {
        pending: me.pending_housing.clone(),
        last_search_ms: me.last_housing_search_ms,
        directory: None,
        changed: false,
    };
    stage.pending.retain(me.gateway.visiting_house(), now_ms);
    let result = gateway.handle_at_with_housing(message, now_ms, raven_lift,
        &mut |game, inner, replies, start| {
            stage.route(me, options, world, sessions, now_ms, game, inner, replies, start)
        });
    // Throttling and shielding a follow-up after a failed pickup survive a refused save.
    me.last_housing_search_ms = stage.last_search_ms;
    if stage.pending.pickup.is_some()
        && (result.is_ok() || message.get(7..) == Some(&[127, 0, 4, 0]))
    {
        me.pending_housing.pickup = stage.pending.pickup;
    }
    let mut outcome = result?;
    if outcome.began_zoning {
        stage.pending.inspection = None;
    }
    stage.pending.retain(gateway.visiting_house(), now_ms);
    if let Some(game) = gateway.gameplay() {
        project(me, game, options, world, sessions, stage.directory.as_ref(), &mut outcome.replies)?;
    }
    let write = stage.directory.filter(|_| stage.changed).map(|listings| Write {
        state: options.state.clone(), listings,
    });
    Ok((outcome, stage.pending, write))
}

/// The same rating and eligibility are needed before a visitor's first 174/16, in the
/// 127/45 zone record and the owner's 127/39 list. Don't expose an unlocked visitor copy.
fn project(
    me: &Session,
    game: &Gameplay,
    options: &Options,
    world: &SharedWorld,
    sessions: &SessionMap,
    staged: Option<&Directory>,
    replies: &mut [Vec<u8>],
) -> io::Result<()> {
    let mut packets = replies.iter_mut().filter(|p| {
        p.starts_with(&[5, 0, 1]) && matches!(p.get(7..11), Some([127, 0, 39 | 45, 0]))
    }).peekable();
    if packets.peek().is_none() {
        return Ok(());
    }
    let disk;
    let directory = if let Some(directory) = staged {
        directory
    } else {
        let Ok(rows) = load(&options.state) else { return Ok(()) };
        disk = rows;
        &disk
    };
    if directory.is_empty() {
        return Ok(());
    }
    let resolve = resolve(me, game, options, world, sessions);
    let viewer = Viewer::from_session(me, game);
    let mut owners = BTreeMap::new();
    for packet in packets {
        if let Some(updated) = osfr_tools::housing_native::project_directory(&packet[7..], |record| {
            let Some(listing) = directory.get(&record.instance_guid) else { return false };
            if record.owner_guid != listing.owner || record.is_locked {
                return false;
            }
            owners.entry(listing.owner).or_insert_with(|| resolve(listing.owner));
            let Some(owner) = visible(&owners, record.instance_guid, listing) else { return false };
            record.owner_name.clone_from(&owner.name);
            record.house_name.clone_from(&listing.name);
            record.description.clone_from(&listing.description);
            record.keyword_list.clone_from(&listing.keywords);
            record.rating = listing.rating();
            record.votes = listing.votes.len() as i32;
            record.has_rating = true;
            record.can_vote = listing.eligible(record.instance_guid, viewer);
            true
        })? {
            *packet = wrap_application(&updated);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "housing_directory_tests.rs"]
mod tests;
