//! Quick Play picks a random side; Invite Friends keeps the first two together
//! (locale 419546, 9clzUZgtV5E at 60s). The line shows each player a cancellable
//! row (kHXyeaeKq1g at 10s). Formation and timeout policy are reconstructed (R).
use super::Team;
use std::collections::VecDeque;

const DUEL_WAIT_MS: u64 = 15_000;
const INVITE_MS: u64 = 20_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Joined { guid: u64, request: u64, unix: u64 },
    Removed { guid: u64, request: u64, unix: u64 },
    Invite { guid: u64, request: u64 },
    Launch { id: u32, players: Vec<(u64, Team)> },
}

#[derive(Clone, Debug)]
struct Row {
    guid: u64,
    request: u64,
    unix: u64,
    since: u64,
    ready: bool,
}

impl Row {
    fn removed(&self) -> Notice {
        Notice::Removed { guid: self.guid, request: self.request, unix: self.unix }
    }
}

#[derive(Clone, Debug)]
struct Offer {
    invited: u64,
    // The two equal halves are the two teams, fixed before anyone answers.
    rows: Vec<Row>,
    first: Team,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    singles: VecDeque<Row>,
    pairs: VecDeque<[Row; 2]>,
    large: VecDeque<Vec<Row>>,
    offers: Vec<Offer>,
    last_request: u64,
    last_game: u32,
    wait_ms: u64,
    admitted: u64,
}

impl Line {
    /// Includes invited players, even after their last yes. The host checks
    /// availability and calls `leave` for stale members before each `tick`.
    pub fn members(&self) -> impl Iterator<Item = u64> + '_ {
        self.singles.iter()
            .chain(self.pairs.iter().flatten())
            .chain(self.large.iter().flatten())
            .chain(self.offers.iter().flat_map(|offer| &offer.rows))
            .map(|row| row.guid)
    }

    pub fn contains(&self, guid: u64) -> bool {
        self.members().any(|member| member == guid)
    }

    /// Pending players and mean wait in seconds for admitted players only.
    pub fn stats(&self) -> (u32, u32) {
        let pending = self.members().count();
        let mean = self.wait_ms.checked_div(self.admitted).unwrap_or(0);
        let seconds = mean.saturating_add(500) / 1000;
        (u32::try_from(pending).unwrap_or(u32::MAX), u32::try_from(seconds).unwrap_or(u32::MAX))
    }

    pub fn join(&mut self, party: &[u64], now: u64, unix: u64) -> Vec<Notice> {
        if !(1..=4).contains(&party.len()) || party.iter().enumerate().any(|(i, &guid)| {
            guid == 0 || party[..i].contains(&guid) || self.contains(guid)
        }) {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(party.len());
        let mut row = |guid| {
            self.last_request = self.last_request.wrapping_add(1).max(0x5100_0001);
            let request = self.last_request;
            out.push(Notice::Joined { guid, request, unix });
            Row { guid, request, unix, since: now, ready: false }
        };
        match *party {
            [a] => self.singles.push_back(row(a)),
            [a, b] => self.pairs.push_back([row(a), row(b)]),
            _ => self.large.push_back(party.iter().copied().map(row).collect()),
        }
        out
    }

    pub fn leave(&mut self, guid: u64) -> Vec<Notice> {
        self.withdraw(|row| row.guid == guid)
    }

    pub fn cancel(&mut self, guid: u64, request: u64) -> Vec<Notice> {
        self.withdraw(|row| row.guid == guid && row.request == request)
    }

    // Never split a party or carry consent across a change of opponents.
    fn withdraw(&mut self, owns: impl Fn(&Row) -> bool) -> Vec<Notice> {
        if let Some(i) = self.singles.iter().position(&owns) {
            return self.singles.remove(i).iter().map(Row::removed).collect();
        }
        if let Some(i) = self.pairs.iter().position(|pair| pair.iter().any(&owns)) {
            return self.pairs.remove(i).iter().flatten().map(Row::removed).collect();
        }
        if let Some(i) = self.large.iter().position(|party| party.iter().any(&owns)) {
            return self.large.remove(i).iter().flatten().map(Row::removed).collect();
        }
        if let Some(i) = self.offers.iter().position(|offer| offer.rows.iter().any(&owns)) {
            return self.offers.remove(i).rows.iter().map(Row::removed).collect();
        }
        Vec::new()
    }

    pub fn answer(&mut self, guid: u64, request: u64, accept: bool, now: u64) -> Vec<Notice> {
        for offer in &mut self.offers {
            let Some(row) = offer.rows.iter_mut().find(|row| {
                row.guid == guid && row.request == request && !row.ready
            }) else {
                continue;
            };
            if !accept || now.saturating_sub(offer.invited) >= INVITE_MS {
                return self.leave(guid);
            }
            row.ready = true;
            break;
        }
        Vec::new()
    }

    pub fn tick(&mut self, now: u64, mut seed: u64) -> Vec<Notice> {
        let mut out = Vec::new();
        self.offers.retain(|offer| {
            let ready = offer.rows.iter().all(|row| row.ready);
            if !ready && now.saturating_sub(offer.invited) < INVITE_MS {
                return true;
            }
            out.extend(offer.rows.iter().map(Row::removed));
            if ready {
                // Stay below the Pirates table range starting at 0x7000_0000.
                self.last_game = match self.last_game {
                    0 | 0x6fff_ffff => 0x6100_0001,
                    id => id + 1,
                };
                let mut players = Vec::with_capacity(offer.rows.len());
                for (i, row) in offer.rows.iter().enumerate() {
                    let team = if i < offer.rows.len() / 2 { offer.first } else { offer.first.other() };
                    players.push((row.guid, team));
                    self.wait_ms = self.wait_ms.saturating_add(now.saturating_sub(row.since));
                    self.admitted = self.admitted.saturating_add(1);
                }
                out.push(Notice::Launch { id: self.last_game, players });
            }
            false
        });
        while let Some(offer) = self.form(now, seed) {
            out.extend(offer.rows.iter().map(|row| Notice::Invite { guid: row.guid, request: row.request }));
            self.offers.push(offer);
            seed = seed.rotate_right(8);
        }
        out
    }

    fn form(&mut self, now: u64, seed: u64) -> Option<Offer> {
        let first = if seed & 1 == 0 { Team::Blue } else { Team::Red };
        // The native lobby has three friend slots (071432Z, frame 35). (R)
        // Start a closed four together; a trio needs one Quick Play opponent.
        // Preserve group order across the two halves and ask everyone separately.
        if let Some(i) = self.large.iter().position(|party| party.len() == 4 || !self.singles.is_empty()) {
            let mut rows = self.large.remove(i)?;
            if rows.len() == 3 {
                rows.push(self.singles.pop_front()?);
            }
            return Some(Offer { invited: now, rows, first });
        }
        if self.pairs.len() + self.singles.len() / 2 < 2 {
            // Only Quick Play players can be opponents in a short match.
            if self.singles.len() < 2 || now.saturating_sub(self.singles[0].since) < DUEL_WAIT_MS {
                return None;
            }
            return Some(Offer { invited: now, rows: self.singles.drain(..2).collect(), first });
        }

        // Take the oldest player who can form a complete side, twice. A lone
        // single must not block two pairs; a pair must never be broken up.
        let mut rows = Vec::with_capacity(4);
        let mut all_singles = true;
        for _ in 0..2 {
            if self.singles.len() >= 2
                && self.pairs.front().is_none_or(|pair| self.singles[0].request < pair[0].request)
            {
                rows.extend(self.singles.drain(..2));
            } else {
                rows.extend(self.pairs.pop_front()?);
                all_singles = false;
            }
        }
        if all_singles {
            // Randomize the first player's teammate too, not just their colour.
            rows.swap(1, 1 + ((seed >> 1) % 3) as usize);
        }
        Some(Offer { invited: now, rows, first })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join(line: &mut Line, party: &[u64], now: u64) -> Vec<(u64, u64)> {
        let joined = line.join(party, now, 1_700_000_000);
        let mut tickets = Vec::new();
        for notice in joined {
            let Notice::Joined { guid, request, .. } = notice else { panic!("unexpected {notice:?}") };
            assert!(request > 0x5100_0000);
            tickets.push((guid, request));
        }
        assert!(tickets.iter().map(|&(guid, _)| guid).eq(party.iter().copied()));
        tickets
    }

    fn accept(line: &mut Line, invites: &[Notice], now: u64) {
        for notice in invites {
            let &Notice::Invite { guid, request } = notice else { panic!("unexpected {notice:?}") };
            assert!(line.answer(guid, request, true, now).is_empty());
        }
    }

    #[test]
    fn friends_face_two_singles_only_after_four_distinct_answers_and_host_tick() {
        let mut line = Line::default();
        let mut tickets = join(&mut line, &[11, 12], 0);
        tickets.extend(join(&mut line, &[13], 0));
        assert!(line.tick(DUEL_WAIT_MS, 0).is_empty());
        tickets.extend(join(&mut line, &[14], DUEL_WAIT_MS));
        let invites = line.tick(DUEL_WAIT_MS, 1);
        let expected: Vec<_> = tickets.iter().map(|&(guid, request)| Notice::Invite { guid, request }).collect();
        assert_eq!(invites, expected);
        assert_ne!(tickets[0].1, tickets[1].1);
        accept(&mut line, &invites[..3], DUEL_WAIT_MS);
        assert!(line.answer(14, tickets[0].1, true, DUEL_WAIT_MS).is_empty());
        assert!(line.answer(13, tickets[2].1, false, DUEL_WAIT_MS).is_empty());
        assert!(line.tick(DUEL_WAIT_MS, 0).is_empty());
        accept(&mut line, &invites[3..], DUEL_WAIT_MS);
        assert!(tickets.iter().all(|&(guid, _)| line.contains(guid)));
        let mut expected: Vec<_> = tickets.iter().map(|&(guid, request)| Notice::Removed {
            guid, request, unix: 1_700_000_000,
        }).collect();
        expected.push(Notice::Launch {
            id: 0x6100_0001,
            players: vec![(11, Team::Red), (12, Team::Red), (13, Team::Blue), (14, Team::Blue)],
        });
        assert_eq!(line.tick(DUEL_WAIT_MS, 0), expected);
        assert!(line.tick(DUEL_WAIT_MS, 1).is_empty());
        assert_eq!(line.members().count(), 0);
    }

    #[test]
    fn trio_waits_for_one_opponent_without_blocking_a_full_lobby() {
        let mut line = Line::default();
        let trio = join(&mut line, &[1, 2, 3], 0);
        assert!(line.tick(DUEL_WAIT_MS, 0).is_empty());
        let mut cancelled = line.clone();
        assert_eq!(cancelled.cancel(3, trio[2].1).len(), 3);
        assert_eq!(cancelled.stats(), (0, 0));
        join(&mut line, &[5, 6, 7, 8], DUEL_WAIT_MS);
        let full = line.tick(DUEL_WAIT_MS, 0);
        accept(&mut line, &full[..3], DUEL_WAIT_MS);
        assert!(line.tick(DUEL_WAIT_MS, 0).is_empty());
        let Notice::Invite { guid: 8, request } = full[3] else { panic!() };
        assert_eq!(line.answer(8, request, false, DUEL_WAIT_MS).len(), 4);
        join(&mut line, &[4], DUEL_WAIT_MS);
        let offers = line.tick(DUEL_WAIT_MS, 0);
        accept(&mut line, &offers, DUEL_WAIT_MS);
        assert!(matches!(line.tick(DUEL_WAIT_MS, 1).last(), Some(Notice::Launch { players, .. })
            if players == &[(1, Team::Blue), (2, Team::Blue), (3, Team::Red), (4, Team::Red)]));
    }

    #[test]
    fn invalid_or_duplicate_party_is_atomic_and_only_own_live_ticket_can_cancel() {
        let mut line = Line::default();
        let first = join(&mut line, &[41, 42], 0);
        for party in [&[][..], &[0], &[3, 3], &[7, 8, 7], &[1, 2, 3, 4, 5], &[44, 41], &[42]] {
            assert!(line.join(party, 0, 0).is_empty());
        }
        assert_eq!(line.stats(), (2, 0));
        assert!(line.cancel(42, first[0].1).is_empty());
        assert_eq!(line.cancel(42, first[1].1).len(), 2);
        let next = join(&mut line, &[41], 1);
        assert_ne!(next[0].1, first[0].1);
        assert!(line.cancel(41, first[0].1).is_empty());
        assert!(line.contains(41) && !line.contains(42));
    }

    #[test]
    fn oldest_singles_duel_after_wait_and_stale_answers_never_transfer() {
        let mut line = Line::default();
        let old = join(&mut line, &[9], 0)[0].1;
        join(&mut line, &[8], 2_000);
        join(&mut line, &[7], 3_000);
        assert!(line.tick(DUEL_WAIT_MS - 1, 0).is_empty());
        let invites = line.tick(DUEL_WAIT_MS, 0);
        assert!(matches!(invites.as_slice(), [Notice::Invite { guid: 9, .. }, Notice::Invite { guid: 8, .. }]));
        assert_eq!(line.answer(9, old, false, DUEL_WAIT_MS).len(), 2);
        assert!(line.members().eq([7]));
        let new = join(&mut line, &[9], DUEL_WAIT_MS)[0].1;
        let now = DUEL_WAIT_MS + 3_000;
        let invites = line.tick(now, 0);
        accept(&mut line, &invites[..1], now);
        assert!(line.answer(9, old, true, now).is_empty());
        assert!(line.tick(now, 0).is_empty());
        assert!(line.answer(9, new, true, now).is_empty());
        let launched = line.tick(now, 0);
        assert!(matches!(launched.last(), Some(Notice::Launch { players, .. })
            if players == &[(7, Team::Blue), (9, Team::Red)]));
        assert_eq!(line.stats(), (0, 9));
    }

    #[test]
    fn timeout_and_disconnect_after_readiness_clear_the_whole_offer_without_launch() {
        let mut line = Line::default();
        join(&mut line, &[51, 52], 0);
        let last = join(&mut line, &[53, 54], 0)[1].1;
        let invites = line.tick(100, 0);
        accept(&mut line, &invites[..3], 100);
        let expiry = 100 + INVITE_MS;
        assert!(line.tick(expiry - 1, 0).is_empty());
        let mut late = line.clone();
        let mut disconnected = line.clone();
        accept(&mut disconnected, &invites[3..], expiry - 1);
        for notices in [line.tick(expiry, 0), late.answer(54, last, true, expiry), disconnected.leave(52)] {
            assert!(matches!(notices.as_slice(), [Notice::Removed { guid: 51, .. },
                Notice::Removed { guid: 52, .. }, Notice::Removed { guid: 53, .. },
                Notice::Removed { guid: 54, .. }]));
        }
        for mut line in [line, late, disconnected] {
            assert!(line.tick(expiry + 1, 0).is_empty());
            assert_eq!(line.stats(), (0, 0));
        }
    }

    #[test]
    fn unmatched_single_and_pending_offer_do_not_block_independent_matches() {
        let mut line = Line::default();
        join(&mut line, &[70], 0);
        join(&mut line, &[71, 72], 0);
        join(&mut line, &[73, 74], 0);
        let first = line.tick(0, 0);
        assert!(matches!(first.as_slice(), [Notice::Invite { guid: 71, .. },
            Notice::Invite { guid: 72, .. }, Notice::Invite { guid: 73, .. },
            Notice::Invite { guid: 74, .. }]));
        assert!(line.join(&[74], 1, 0).is_empty());
        for guid in 75..=81 {
            join(&mut line, &[guid], 1);
        }
        let others = line.tick(1, 2);
        assert_eq!(others.len(), 8);
        accept(&mut line, &others, 2);
        let launches: Vec<_> = line.tick(2, 0).into_iter().filter_map(|notice| match notice {
            Notice::Launch { id, players } => Some((id, players)),
            _ => None,
        }).collect();
        assert_eq!(launches.len(), 2);
        assert_ne!(launches[0].0, launches[1].0);
        for ((_, players), expected) in launches.iter().zip([[70, 75, 76, 77], [78, 79, 80, 81]]) {
            let mut guids: Vec<_> = players.iter().map(|p| p.0).collect();
            guids.sort_unstable();
            assert_eq!(guids, expected);
            assert_eq!(players.iter().filter(|p| p.1 == Team::Blue).count(), 2);
        }
        assert!(line.members().eq([71, 72, 73, 74]));
        accept(&mut line, &first, 3);
        assert!(matches!(line.tick(3, 0).last(), Some(Notice::Launch { .. })));
    }
}
