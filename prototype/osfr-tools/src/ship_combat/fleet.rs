//! A Pirate's Plunder match shared by its players: the round (`Plunder`), the match's states on one
//! clock, and each player's own way in and out. A developer's solo match is a fleet of one held by
//! its player's session. A queued match is held by the World (`HostedPirates`) and lent to each
//! player's session around one message or tick (`bin/osfr_gateway/room_routing.rs`), as a lobby
//! derby is: every player's session reads and writes the one fleet.
//!
//! The queue (`Queue`) is the World's: Play on the Games row, the dock's stands and the client's own
//! 141/3 for the queue all join it, and it forms a match when it is full or its oldest player has
//! waited long enough (R: the live matchmaking frame `IZ4GPcc7vXk_176.00` shows "Max Players 5,
//! Min Players 1"; Fandom "up to four different players (and up to 5 AI)").
use super::{
    Bot, Content, EXIT_DELAY_MS, EXITING, GAME_OVER, MAX_DOCKS, MAX_SECONDS, Match, Plunder, WAITING_FOR_CLIENTS,
};
use serde::Deserialize;
use std::collections::{BTreeSet, VecDeque};

/// The bits of the client's report word (UpdatePlayerGameStates, sub 3) the shared gates read.
const GATES: u32 = 0x2 | 0x8 | 0x10;
/// The client's results close (`00a4fb50`).
const RESULTS_CLOSED: u32 = 0x800;

/// `ship_combat.json` `queue`: the match's queue in the client's matchmaking lists (141/2) and how
/// it fills (R).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct QueueRules {
    /// The queue the client's `Pirates.Play` joins (`Lobby:JoinQueueWithID(41)`, ScriptsBase.lua).
    pub queue_id: u32,
    /// The row's name, description and icon in the client's lists (the Games row's own).
    pub name_id: u32,
    pub description_id: u32,
    pub icon_id: u32,
    /// The most players a match takes; the captains fill the docks after them.
    pub max_players: usize,
    /// How long the first player in line waits before a match starts with whoever is there.
    pub wait_seconds: u32,
}

impl QueueRules {
    pub(super) fn valid(&self) -> bool {
        self.queue_id > 0
            && i32::try_from(self.queue_id).is_ok()
            && (1..=MAX_DOCKS).contains(&self.max_players)
            && f64::from(self.wait_seconds) <= MAX_SECONDS
    }
}

/// A change to the World's line a session's transaction asks for, applied after its commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueRequest {
    Join,
    /// The client's 141/6 for its request.
    Cancel(u64),
}

/// One player waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub guid: u64,
    /// The request id the client's QuickMatch window keys its row by (141/4 and 141/5).
    pub request: u64,
    pub since_ms: u64,
    /// The wall-clock seconds the window counts the wait from (141/4 +0x58).
    pub since_unix: u64,
}

/// The World's line for the match.
#[derive(Clone, Debug, Default)]
pub struct Queue {
    waiting: VecDeque<Waiting>,
    next_request: u64,
    /// The matches the line has formed.
    matches: u32,
    // Observed waits for players admitted since this World started, excluding cancellations.
    wait_ms: u64,
    admitted: u64,
}

impl Queue {
    pub fn waiting(&self) -> impl Iterator<Item = u64> + '_ {
        self.waiting.iter().map(|row| row.guid)
    }

    /// `guid` joins the line. `None` when it is already in it.
    pub fn join(&mut self, guid: u64, now_ms: u64, now_unix: u64) -> Option<Waiting> {
        if self.waiting.iter().any(|row| row.guid == guid) {
            return None;
        }
        self.next_request = self.next_request.wrapping_add(1).max(1);
        let row = Waiting { guid, request: self.next_request, since_ms: now_ms, since_unix: now_unix };
        self.waiting.push_back(row.clone());
        Some(row)
    }

    /// `guid` leaves the line; its row, for the client's 141/5.
    pub fn leave(&mut self, guid: u64) -> Option<Waiting> {
        let at = self.waiting.iter().position(|row| row.guid == guid)?;
        self.waiting.remove(at)
    }

    /// The request `request` of `guid` is cancelled (141/6): only its own.
    pub fn cancel(&mut self, guid: u64, request: u64) -> Option<Waiting> {
        let at = (self.waiting.iter()).position(|row| row.guid == guid && row.request == request)?;
        self.waiting.remove(at)
    }

    /// The player first in line.
    pub fn first(&self) -> Option<&Waiting> {
        self.waiting.front()
    }

    /// A new match's number, from 1.
    pub fn next_match(&mut self) -> u32 {
        self.matches = self.matches.wrapping_add(1).max(1);
        self.matches
    }

    pub fn contains(&self, guid: u64) -> bool {
        self.waiting.iter().any(|row| row.guid == guid)
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The players a match takes now, first come first: a full match at once, or whoever is in
    /// line once the first has waited `wait_seconds`. They leave the line.
    pub fn due(&mut self, now_ms: u64, rules: &QueueRules) -> Vec<Waiting> {
        let full = self.waiting.len() >= rules.max_players;
        let waited = (self.waiting.front())
            .is_some_and(|row| now_ms.saturating_sub(row.since_ms) >= u64::from(rules.wait_seconds) * 1000);
        if !full && !waited {
            return Vec::new();
        }
        let take = self.waiting.len().min(rules.max_players);
        let seats: Vec<_> = self.waiting.drain(..take).collect();
        for row in &seats {
            self.wait_ms = self.wait_ms.saturating_add(now_ms.saturating_sub(row.since_ms));
            self.admitted += 1;
        }
        seats
    }

    /// Pending players and mean wait in seconds, for the matchmaking window.
    pub fn stats(&self) -> (u32, u32) {
        let mean_ms = self.wait_ms.checked_div(self.admitted).unwrap_or(0);
        let seconds = mean_ms.saturating_add(500) / 1000;
        (u32::try_from(self.len()).unwrap_or(u32::MAX), u32::try_from(seconds).unwrap_or(u32::MAX))
    }
}

/// One player in a match.
#[derive(Clone, Debug, PartialEq)]
pub struct Sailor {
    pub guid: u64,
    /// The name the standings show.
    pub name: String,
    /// The report word its client has sent so far.
    reported: u32,
    /// Go was pressed: its start packets went out and it hears the match from now on.
    aboard: bool,
    /// It left the match, or the match left it, at this time: Exiting is its own.
    exiting: Option<u64>,
    /// Its own session has credited and paid it.
    pub settled: bool,
}

/// A match: its arena, its states on one clock, the round, and its players by dock.
#[derive(Clone, Debug)]
pub struct Fleet {
    /// Which of the content's arenas.
    pub arena: usize,
    pub game: Match,
    pub plunder: Plunder,
    sailors: Vec<Sailor>,
    /// When the sea last stepped (chests, captains, balls), so a second player's tick at the same
    /// time steps nothing twice.
    stepped_ms: Option<u64>,
    departed: Vec<u64>,
}

impl Fleet {
    /// A match in `arena` for `players` (guid, name), each on the dock of their place in line with
    /// the opening ship; the captains take the docks after them. `None` for an arena the content
    /// lacks, or more players than it has docks.
    pub fn new(content: &Content, arena: usize, players: &[(u64, String)]) -> Option<Self> {
        let place = content.arenas.get(arena)?;
        if players.is_empty() || players.len() > place.docks.len() {
            return None;
        }
        let mut plunder = Plunder::new(place.pickups.len());
        let grace = content.zone_config.get("InvincibleAfterTeleportTime").copied().unwrap_or_default();
        plunder.teleport_grace_ms = (grace * 1000.0) as u64;
        let mut sailors = Vec::new();
        for ((guid, name), slot) in players.iter().zip(0..) {
            plunder.seat(*guid, slot, content.opening_ship());
            sailors.push(Sailor {
                guid: *guid,
                name: name.clone(),
                reported: 0,
                aboard: false,
                exiting: None,
                settled: false,
            });
        }
        plunder.man(content.crew_after(place, players.len()));
        Some(Self { arena, game: Match::new(content), plunder, sailors, stepped_ms: None, departed: Vec::new() })
    }

    pub fn player_count(&self) -> Vec<u8> {
        super::player_count(self.plunder.helms().len() as u32, self.crew().len() as u32)
    }

    /// Loading expired for these seats. The clients that already loaded must drop
    /// their ships and stop waiting for their readiness reports.
    pub fn take_departures(&mut self) -> Vec<Vec<u8>> {
        if self.departed.is_empty() {
            return Vec::new();
        }
        let mut packets: Vec<_> = self.departed.drain(..).map(super::destroy_ship).collect();
        packets.push(self.player_count());
        packets
    }

    pub fn sailors(&self) -> &[Sailor] {
        &self.sailors
    }

    pub fn sailor(&self, guid: u64) -> Option<&Sailor> {
        self.sailors.iter().find(|sailor| sailor.guid == guid)
    }

    fn sailor_mut(&mut self, guid: u64) -> Option<&mut Sailor> {
        self.sailors.iter_mut().find(|sailor| sailor.guid == guid)
    }

    /// The captains at sea.
    pub fn crew(&self) -> &[Bot] {
        self.plunder.crew()
    }

    /// The players who hear the match: aboard and not on their way out.
    pub fn listeners(&self) -> impl Iterator<Item = u64> + '_ {
        (self.sailors.iter())
            .filter(|sailor| sailor.aboard && sailor.exiting.is_none())
            .map(|sailor| sailor.guid)
    }

    /// `guid` pressed Go. The first Go starts the match's clock; a player who comes after the
    /// players were counted has lost the seat (`false`).
    pub fn aboard(&mut self, guid: u64, now_ms: u64) -> bool {
        let counting = self.game.state() == WAITING_FOR_CLIENTS;
        let Some(sailor) = self.sailor_mut(guid) else {
            return false;
        };
        if !counting || sailor.exiting.is_some() {
            return false;
        }
        sailor.aboard = true;
        self.game.loaded(now_ms);
        true
    }

    /// The state `guid`'s client is in: the match's, or Exiting once it has left.
    pub fn state_of(&self, guid: u64) -> u32 {
        match self.sailor(guid) {
            Some(sailor) if sailor.exiting.is_none() => self.game.state(),
            _ => EXITING,
        }
    }

    /// When `guid` left the match.
    pub fn exiting(&self, guid: u64) -> Option<u64> {
        self.sailor(guid).map_or(Some(0), |sailor| sailor.exiting)
    }

    /// Exiting went out to `guid` a beat ago: its visit ends.
    pub fn finished(&self, guid: u64, now_ms: u64) -> bool {
        self.exiting(guid).is_some_and(|since| now_ms.saturating_sub(since) >= EXIT_DELAY_MS)
    }

    /// `guid`'s client's report word, and the match's states it unlocks for every listener. Each
    /// shared gate opens once every player still in has the bit (or on the match's timeout); the
    /// results close is each player's own.
    pub fn report(&mut self, guid: u64, bits: u32, now_ms: u64) -> Vec<u32> {
        let over = self.game.state() == GAME_OVER;
        if let Some(sailor) = self.sailor_mut(guid) {
            if !sailor.aboard || sailor.exiting.is_some() {
                return Vec::new();
            }
            sailor.reported |= bits & GATES;
            if over && bits & RESULTS_CLOSED != 0 && sailor.exiting.is_none() {
                sailor.exiting = Some(now_ms);
            }
        }
        let all = self.all_reported();
        let moved = self.game.report(all, now_ms);
        self.after(moved, now_ms)
    }

    /// The gate bits every player still in has reported; a player not yet aboard has none.
    fn all_reported(&self) -> u32 {
        let mut still = self.sailors.iter().filter(|sailor| sailor.exiting.is_none()).peekable();
        if still.peek().is_none() {
            return GATES | RESULTS_CLOSED;
        }
        still.fold(GATES | RESULTS_CLOSED, |bits, sailor| {
            bits & if sailor.aboard { sailor.reported } else { 0 }
        })
    }

    /// The match's states due now, for every listener; the players who never came aboard by the
    /// time the players were counted lose their seat (their own sessions send them home).
    pub fn advance(&mut self, now_ms: u64) -> Vec<u32> {
        // A departure can release the last readiness gate without another report.
        let moved = self.game.report(self.all_reported(), now_ms);
        self.after(moved, now_ms)
    }

    /// Who the states `moved` leave behind or send home; the states the listeners hear (Exiting is
    /// each player's own).
    fn after(&mut self, moved: Vec<u32>, now_ms: u64) -> Vec<u32> {
        if self.game.state() != WAITING_FOR_CLIENTS {
            for sailor in &mut self.sailors {
                if !sailor.aboard && sailor.exiting.is_none() {
                    sailor.exiting = Some(now_ms);
                    if self.plunder.unseat(sailor.guid).is_some() {
                        self.departed.push(sailor.guid);
                    }
                }
            }
        }
        if self.game.state() == EXITING {
            for sailor in &mut self.sailors {
                sailor.exiting.get_or_insert(now_ms);
            }
        }
        moved.into_iter().filter(|state| *state != EXITING).collect()
    }

    /// Only Playing can end here. Readiness and the results hold still belong to reports/ticks.
    pub(crate) fn finish_if_due(&mut self, now_ms: u64) -> bool {
        self.game.state() == super::PLAYING && self.game.advance(now_ms).contains(&GAME_OVER)
    }

    /// `guid` leaves the match now (the X, a quit, or its client gone): its ship leaves the others'
    /// sea unless the match is over. The ship's guid, when it went.
    pub fn quit(&mut self, guid: u64, now_ms: u64) -> Option<u64> {
        let over = self.game.state() >= GAME_OVER;
        let sailor = self.sailor_mut(guid)?;
        sailor.exiting.get_or_insert(now_ms);
        if self.sailors.iter().all(|sailor| sailor.exiting.is_some()) {
            self.game.quit(now_ms);
        }
        if over {
            return None;
        }
        self.plunder.unseat(guid).map(|helm| helm.guid)
    }

    /// Whether every player has left.
    pub fn all_out(&self) -> bool {
        self.sailors.iter().all(|sailor| sailor.exiting.is_some())
    }

    /// Whether the sea has already stepped at `now_ms`; marks it stepped.
    pub fn step_once(&mut self, now_ms: u64) -> bool {
        if self.stepped_ms.is_some_and(|stepped| stepped >= now_ms) {
            return false;
        }
        self.stepped_ms = Some(now_ms);
        true
    }

    pub fn mark_settled(&mut self, guid: u64) {
        if let Some(sailor) = self.sailor_mut(guid) {
            sailor.settled = true;
        }
    }
}

/// A queued match as the World holds it between messages.
#[derive(Clone, Debug)]
pub struct HostedPirates {
    id: u32,
    pub fleet: Fleet,
    /// Players whose session is done with the match (zoned back or gone).
    gone: BTreeSet<u64>,
}

/// The World's own record of a match while its fleet is on loan to a session.
#[derive(Clone, Debug)]
pub struct PiratesSeat {
    id: u32,
    gone: BTreeSet<u64>,
}

impl HostedPirates {
    pub fn new(id: u32, fleet: Fleet) -> Self {
        Self { id, fleet, gone: BTreeSet::new() }
    }

    /// The fleet for a session's transaction, and the record it goes back into.
    pub fn split(self) -> (PiratesSeat, Fleet) {
        (PiratesSeat { id: self.id, gone: self.gone }, self.fleet)
    }

    pub fn rejoin(seat: PiratesSeat, fleet: Fleet) -> Self {
        Self { id: seat.id, fleet, gone: seat.gone }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn seated(&self, guid: u64) -> bool {
        !self.gone.contains(&guid) && self.fleet.sailor(guid).is_some()
    }

    /// `guid` left the world: its ship leaves the others' sea. What they are owed.
    pub fn forfeit(&mut self, guid: u64, now_ms: u64) -> Vec<(u64, Vec<u8>)> {
        let over = self.fleet.finish_if_due(now_ms);
        let Some(ship) = self.fleet.quit(guid, now_ms) else {
            if over {
                return self.fleet.listeners().map(|other| (other, super::game_state(GAME_OVER))).collect();
            }
            return Vec::new();
        };
        let gone = super::destroy_ship(ship);
        let count = self.fleet.player_count();
        self.fleet.listeners().flat_map(|other| {
            [(other, gone.clone()), (other, count.clone())]
        }).collect()
    }

    pub fn release(&mut self, guid: u64) {
        self.gone.insert(guid);
    }

    pub fn is_settled(&self, guid: u64) -> bool {
        !self.seated(guid)
    }

    pub fn all_settled(&self) -> bool {
        self.fleet.sailors().iter().all(|sailor| self.gone.contains(&sailor.guid))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{COUNTDOWN, PLAYING, WAITING_FOR_ASSETS, destroy_ship, sunk};
    use super::*;
    use std::path::PathBuf;

    fn content() -> Content {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
        Content::load(&dir).unwrap().expect("shipped ship_combat.json")
    }

    fn rules(max_players: usize, wait_seconds: u32) -> QueueRules {
        QueueRules { queue_id: 41, name_id: 1, description_id: 1, icon_id: 1, max_players, wait_seconds }
    }

    fn players(count: u64) -> Vec<(u64, String)> {
        (1..=count).map(|guid| (guid, format!("Player {guid}"))).collect()
    }

    /// A full line starts at once; a short one once its first player has waited; each player
    /// joins once, and only their own request cancels.
    #[test]
    fn the_line_fills_a_match_or_waits_for_one() {
        let mut line = Queue::default();
        let first = line.join(1, 0, 100).expect("joined");
        assert_eq!(line.join(1, 50, 100), None, "once");
        line.join(2, 100, 100).unwrap();
        let rules = rules(2, 15);
        let full: Vec<u64> = line.due(100, &rules).into_iter().map(|row| row.guid).collect();
        assert_eq!(full, [1, 2], "first come first");
        assert!(line.is_empty());
        let third = line.join(3, 200, 101).unwrap();
        assert_ne!(third.request, first.request, "a fresh request id");
        assert!(line.due(15_199, &rules).is_empty(), "inside the wait");
        assert_eq!(line.cancel(4, third.request), None, "another player's request");
        assert_eq!(line.cancel(3, third.request + 1), None, "not this request");
        assert!(line.contains(3));
        let alone: Vec<u64> = line.due(15_200, &rules).into_iter().map(|row| row.guid).collect();
        assert_eq!(alone, [3], "whoever is in line once the wait is up");
        assert_eq!(line.stats(), (0, 5), "waits of 100 ms, 0 ms, and 15 s");
        line.join(5, 0, 0).unwrap();
        assert_eq!(line.leave(5).map(|row| row.guid), Some(5));
        assert_eq!(line.stats(), (0, 5), "cancelling is not a zero-second admission");
    }

    /// Each shared gate waits for every player still in, a player who never pressed Go is left
    /// behind once the players are counted, and the clock is one for all.
    #[test]
    fn the_match_waits_for_every_player_and_runs_on_one_clock() {
        let content = content();
        let mut fleet = Fleet::new(&content, 0, &players(3)).unwrap();
        let docks = content.arenas[0].docks.len();
        assert_eq!(fleet.crew().len(), content.captains.len().min(docks - 3), "captains after the players");
        let slots: Vec<u32> = fleet.plunder.helms().iter().map(|helm| helm.slot).collect();
        assert_eq!(slots, [0, 1, 2], "each player on the dock of their place in line");
        assert!(fleet.aboard(1, 1_000));
        assert!(fleet.report(1, 0x2 | 0x8 | 0x10, 1_100).is_empty(), "the others are not aboard");
        assert!(fleet.aboard(2, 2_000));
        assert!(fleet.report(2, 0x2, 2_100).is_empty(), "player 3 has not come aboard");
        let timeout = u64::from(content.report_timeout_seconds) * 1000;
        let counted = fleet.advance(1_000 + timeout);
        assert_eq!(counted.first(), Some(&WAITING_FOR_ASSETS), "the timeout counts the players");
        assert_eq!(fleet.state_of(3), EXITING, "player 3 lost the seat");
        assert!(fleet.plunder.helm(3).is_none());
        assert_eq!(fleet.take_departures(), [destroy_ship(3), fleet.player_count()]);
        assert!(fleet.take_departures().is_empty());
        assert!(!fleet.aboard(3, 1_000 + timeout + 1), "too late");
        let listeners: Vec<u64> = fleet.listeners().collect();
        assert_eq!(listeners, [1, 2]);
        let moved = fleet.report(2, 0x8 | 0x10, 1_000 + timeout + 10);
        assert!(moved.contains(&COUNTDOWN), "both had the rest: on to the countdown");
        let start = 1_000 + timeout + 10 + u64::from(content.countdown_seconds) * 1000;
        assert_eq!(fleet.advance(start), [PLAYING]);
        assert_eq!(fleet.state_of(1), PLAYING);
        assert_eq!(fleet.state_of(2), PLAYING);
    }

    /// The board's close is each player's own; the match ends for all once everyone has closed.
    #[test]
    fn each_player_closes_the_board_alone() {
        let content = content();
        let mut fleet = Fleet::new(&content, 0, &players(2)).unwrap();
        for guid in [1, 2] {
            fleet.aboard(guid, 0);
            fleet.report(guid, 0x2 | 0x8 | 0x10, 10);
        }
        let play = (content.zone_config["PlayTime"] * 1000.0) as u64;
        let countdown = u64::from(content.countdown_seconds) * 1000;
        fleet.advance(10 + countdown);
        let over = 10 + countdown + play;
        assert!(fleet.advance(over).contains(&GAME_OVER));
        fleet.report(1, 0x800, over + 100);
        assert_eq!(fleet.state_of(1), EXITING, "player 1 closed the board");
        assert_eq!(fleet.state_of(2), GAME_OVER, "player 2 still reads it");
        assert!(!fleet.finished(1, over + 100 + EXIT_DELAY_MS - 1));
        assert!(fleet.finished(1, over + 100 + EXIT_DELAY_MS));
        fleet.report(2, 0x800, over + 200);
        assert!(fleet.all_out());
        assert_eq!(fleet.game.state(), EXITING, "everyone closed");
    }

    /// An unready seat cannot keep the remaining players waiting after quitting.
    #[test]
    fn leaving_before_go_releases_the_gate_without_a_second_report() {
        let content = content();
        let mut fleet = Fleet::new(&content, 0, &players(2)).unwrap();
        assert!(fleet.aboard(1, 100));
        assert!(fleet.report(1, GATES, 200).is_empty());
        assert!(fleet.report(2, GATES, 200).is_empty());
        assert_eq!(fleet.quit(2, 300), Some(2));
        assert!(fleet.advance(301).contains(&COUNTDOWN));
        assert!(fleet.report(2, GATES, 10_000).is_empty());
        assert_eq!(fleet.game.state(), COUNTDOWN);
        assert_eq!(fleet.quit(1, 302), Some(1));
        assert_eq!(fleet.game.state(), EXITING);
        assert!(fleet.plunder.helms().is_empty());
    }

    #[test]
    fn a_disconnect_at_the_whistle_keeps_the_leader_in_the_standings() {
        let content = content();
        let mut fleet = Fleet::new(&content, 0, &players(2)).unwrap();
        for guid in [1, 2] {
            assert!(fleet.aboard(guid, 0));
            fleet.report(guid, GATES, 10);
        }
        let start = 10 + u64::from(content.countdown_seconds) * 1000;
        assert_eq!(fleet.advance(start), [PLAYING]);
        fleet.plunder.helm_mut(2).unwrap().gold = 1;
        let over = start + (content.zone_config["PlayTime"] * 1000.0) as u64;
        let mut early = HostedPirates::new(8, fleet.clone());
        early.forfeit(2, over - 1);
        assert_eq!(early.fleet.plunder.placement(1), 1);
        let mut table = HostedPirates::new(9, fleet);
        assert_eq!(table.forfeit(2, over), [(1, super::super::game_state(GAME_OVER))]);
        assert_eq!(table.fleet.plunder.placement(1), 2);
        assert!(table.fleet.advance(over + 1).is_empty());
        assert!(table.forfeit(2, over + 1).is_empty());
    }

    #[test]
    fn a_player_who_leaves_takes_the_ship_away() {
        let content = content();
        let mut fleet = Fleet::new(&content, 0, &players(2)).unwrap();
        fleet.aboard(1, 0);
        fleet.aboard(2, 0);
        let mut table = HostedPirates::new(9, fleet);
        assert!(table.seated(2));
        let told = table.forfeit(2, 50);
        assert_eq!(told, [(1, destroy_ship(2)), (1, table.fleet.player_count())]);
        assert!(table.fleet.plunder.helm(2).is_none());
        table.release(2);
        assert!(!table.all_settled(), "player 1 still plays");
        table.release(1);
        assert!(table.all_settled());
        let (seat, fleet) = table.split();
        assert_eq!(HostedPirates::rejoin(seat, fleet).id(), 9);
    }

    /// Two players share the chests, sink each other with the guns, and are placed against every
    /// ship.
    #[test]
    fn two_players_share_the_sea() {
        let content = content();
        let mut place = content.arenas[0].clone();
        let (one, two) = (place.docks[0].bank, place.docks[1].bank);
        // A chest on the water between the two pads, in reach of both.
        let chest = [(one[0] + two[0]) / 2.0, one[1], (one[2] + two[2]) / 2.0];
        place.pickups = vec![chest];
        let mut plunder = Plunder::new(1);
        plunder.seat(1, 0, content.opening_ship());
        plunder.seat(2, 1, content.opening_ship());
        plunder.begin(1, &place, 0);
        plunder.begin(2, &place, 0);
        let later = 3_600_000;
        let treasure = &content.treasure;
        let taken = |out: &[Vec<u8>]| out.iter().any(|p| p.starts_with(&[94, 0, 29, 0]));
        assert!(taken(&plunder.sail(1, chest, later, &place, treasure, Default::default())), "player 1 takes it");
        assert!(!taken(&plunder.sail(2, chest, later + 10, &place, treasure, Default::default())), "gone for player 2");
        assert_eq!((plunder.hold(1), plunder.hold(2)), (1, 0));
        // Player 1 fires on player 2, abeam, until it sinks.
        let at = [100.0, 53.6, 200.0];
        let mut sea = Plunder::new(0);
        sea.seat(1, 0, content.fleet_ship("Eel").unwrap());
        sea.seat(2, 1, content.fleet_ship("Eel").unwrap());
        for (guid, spot) in [(1, at), (2, [at[0] + 30.0, at[1], at[2]])] {
            let helm = sea.helm_mut(guid).unwrap();
            helm.position = Some(spot);
            helm.motion = Some(([0.0, 0.0, 1.0], [0.0; 3]));
        }
        let mut now = 0;
        let mut out = Vec::new();
        while !sea.sunk(2) {
            out.extend(sea.fire(1, 1, now, &content));
            out.extend(sea.volleys(now, &content, Default::default()));
            now += 50;
            assert!(now < 120_000, "sunk by now");
        }
        let hit = |p: &Vec<u8>| p.starts_with(&[94, 0, 23, 0]) && p[4..12] == 2_u64.to_le_bytes();
        assert!(out.iter().any(hit), "player 2 is hit");
        assert_eq!(sea.kills(1), 1);
        assert_eq!(sea.placement(1), 1);
        assert_eq!(sea.placement(2), 2, "kills break a tie in gold");
        assert!(out.contains(&sunk(1, 2, 1, false)), "the line names both players");
        assert!(sea.helm(2).unwrap().target(now).is_none(), "a sinking ship takes no more balls");
        assert_eq!(sea.placement(1), 1);
    }
}
