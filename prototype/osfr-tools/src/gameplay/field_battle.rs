//! Field-battle start screen, prize preflight and arena entry.
//!
//! Every production starter (client Go, activity portal, developer command and
//! the balance simulator) asks this module before the encounter, inventory or
//! open start screen can change.

use super::*;

/// (R) Local copy: no recovered client locale row exists for this refusal.
pub(super) const UNAVAILABLE_BATTLE_PRIZE: &str =
    "This battle is unavailable because one of its rewards cannot be granted.";

/// Result of a production field-battle start attempt.
pub(super) enum BattleStart {
    Started,
    /// A previewed prize cannot resolve against this save's item catalogue.
    Unavailable,
    /// FRX-7: the battle stands only during an event that is not running; the player's line.
    Closed(String),
    /// The encounter engine refused the start (busy, level or content state).
    Refused(io::Error),
}

impl BattleStart {
    /// The activity portal's chat line for a start that did not happen.
    pub(super) fn portal_refusal(&self) -> Option<&str> {
        match self {
            Self::Started => None,
            Self::Unavailable => Some(UNAVAILABLE_BATTLE_PRIZE),
            Self::Closed(line) => Some(line),
            Self::Refused(_) => Some("You cannot start that activity here."),
        }
    }
}

impl Gameplay {
    /// A field battle is playable only when every previewed prize can be
    /// granted by the loaded item catalogue and the whole previewed bundle fits
    /// this bag: individual stacks must resolve, and together the rows must not
    /// need a stack the bag has no room for.
    pub(super) fn battle_prizes_available(&self, id: u32) -> bool {
        let bundle = std::cell::RefCell::new(Vec::new());
        let rows_available = self.encounter.as_ref().is_some_and(|encounter| {
            encounter.battle_prizes_available(id, |item, quantity| {
                let accepted = self.inventory.accepts_reward(item, quantity);
                if accepted {
                    bundle.borrow_mut().push((item, quantity));
                }
                accepted
            })
        });
        rows_available && self.inventory.accepts_reward_bundle(&bundle.into_inner())
    }

    /// FRX-7: `Some(line)` when `battle` stands only during an event that is not running now:
    /// the first `live_event` among its starter and enemies, asked through the one event gate
    /// (`event_running`). Every start route asks it: Go, the portal, `realm battle`, a group join.
    fn battle_closed(&self, battle: u32) -> Option<String> {
        let (title, key) = self.encounter.as_ref()?.battle_event(battle)?;
        (!self.event_running(key))
            .then(|| format!("{title} only stands during {}.", self.event_name(key)))
    }

    /// Start a battle from a production path other than the open start screen.
    /// The event and prize gates run before the encounter or inventory can change.
    pub(super) fn begin_field_battle(
        &mut self,
        battle: u32,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<BattleStart> {
        if let Some(line) = self.battle_closed(battle) {
            return Ok(BattleStart::Closed(line));
        }
        if !self.battle_prizes_available(battle) {
            return Ok(BattleStart::Unavailable);
        }
        let profile = self.profiles.as_ref().map_or(0, Profiles::active);
        let Some(encounter) = self.encounter.as_mut() else {
            return Ok(BattleStart::Refused(invalid("no encounter engine")));
        };
        if let Err(error) = encounter.prepare_fights() {
            return Ok(BattleStart::Refused(error));
        }
        match encounter.begin(battle, character.clone(), profile) {
            Ok(result) => {
                self.apply_encounter(result, out)?;
                Ok(BattleStart::Started)
            }
            Err(error) => Ok(BattleStart::Refused(error)),
        }
    }

    /// Go: 41/108 from the start card, or the client's own pick of an entrance's one-entry
    /// "Fight" menu (the straight launch of `entrances.json`).
    pub(super) fn is_battle_go(&self, inner: &[u8]) -> bool {
        inner.starts_with(&[41, 0, 108, 0])
            || (self.encounter.as_ref()).is_some_and(|encounter| encounter.entrance_picked(inner))
    }

    /// (R) The job an entrance switches a player into: their highest combat job (the lowest
    /// id on a tie). The live server switched too (41/120, text 634, in capture p12); which
    /// job it chose is not known.
    fn entry_combat_job(&self) -> Option<i32> {
        let (profiles, abilities) = (self.profiles.as_ref()?, self.abilities.as_ref()?);
        (profiles.state().unlocked.iter().copied())
            .filter(|&job| abilities.supports_basic(job))
            .max_by_key(|&job| (self.job_level(job), std::cmp::Reverse(job)))
    }

    /// The 26/13 job switch, made by an entrance (`Gameplay::switch_job`). `false`: the switch
    /// was refused (its chat line is in `out`), and the caller keeps its own refusal.
    fn switch_job_for_entry(
        &mut self,
        job: i32,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<bool> {
        self.switch_job(job, character.guid, out)
    }

    /// Go (41/108) on the open battle start screen; client constructor
    /// 0x008b6e70 and sender 0x00938f00. Returns false when no battle is
    /// pending so the caller can use the ordinary encounter handler.
    /// A refusal reopens the same screen instead of consuming it.
    pub(super) fn handle_battle_go(
        &mut self,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<bool> {
        // The opening route that calls this always has class content loaded.
        let Some(mut profile) = self.profiles.as_ref().map(Profiles::active) else {
            return Ok(false);
        };
        let combat_job = |game: &Self, job: i32| {
            (game.abilities.as_ref()).is_some_and(|abilities| abilities.supports_basic(job))
        };
        // An entrance's card (only it has a notice; read before Go consumes the card) enters
        // in the player's best combat job, so the level gate reads that job.
        let notice = (self.encounter.as_ref())
            .and_then(|encounter| encounter.entrance_job_notice(character.guid));
        let switch = (notice.zip(self.entry_combat_job())).filter(|_| !combat_job(self, profile));
        let entry_job = switch.as_ref().map_or(profile, |(_, job)| *job);
        if let Some(required) = (self.encounter.as_ref())
            .and_then(|encounter| encounter.pending_battle_level_refusal(self.job_level(entry_job)))
        {
            out.replies.push(chat::system(
                &crate::activity_portal::Refusal::LevelTooLow(required).message(),
            ));
            return Ok(true);
        }
        let pending = (self.encounter.as_ref()).and_then(|encounter| encounter.pending_battle_id());
        let Some(battle) = self
            .encounter
            .as_mut()
            .and_then(|encounter| encounter.take_pending_battle(character.position))
        else {
            // A refused Go is said aloud with the card back; dropped to the next handler it left
            // the client waiting with its HUD hidden (owner 2026-11-13).
            if let Some(battle) = pending {
                self.refuse_battle(battle, profile, "Move closer to the battle to start it.", out);
                return Ok(true);
            }
            return Ok(false);
        };
        if let Some(line) = self.battle_closed(battle) {
            self.refuse_battle(battle, profile, &line, out);
            return Ok(true);
        }
        if !self.battle_prizes_available(battle) {
            self.refuse_battle(battle, profile, UNAVAILABLE_BATTLE_PRIZE, out);
            return Ok(true);
        }
        if let Some((notice, job)) = switch
            && self.switch_job_for_entry(job, character, out)?
        {
            out.replies.push(notice);
            profile = job;
        }
        if !combat_job(self, profile) {
            // The start screen hides the HUD; keep it up so Switch Jobs is
            // reachable, then Go again or close.
            self.refuse_battle(
                battle,
                profile,
                "Switch to a combat job before starting a battle.",
                out,
            );
            return Ok(true);
        }
        let Some(encounter) = self.encounter.as_mut() else {
            return Ok(false);
        };
        let prepared = encounter.prepare_fights();
        let begun = prepared.and_then(|()| encounter.begin(battle, character.clone(), profile));
        let result = match begun {
            Ok(result) => result,
            // A refused `begin` (knocked out, busy) is a chat refusal with the
            // same screen, not a session error that ends the connection.
            Err(error) => {
                self.refuse_battle(battle, profile, &error.to_string(), out);
                return Ok(true);
            }
        };
        self.apply_encounter(result, out)?;
        Ok(true)
    }

    /// T440: the live field-battle run a group invite could point at (battle, run, title id).
    pub fn joinable_run(&self) -> Option<(u32, i32, i32)> {
        self.encounter.as_ref()?.joinable_run()
    }

    /// T440: the Go gates a group invite shares, minus the start screen and the prize preview: no
    /// busy activity, a combat job, the level floor. A knocked-out player passes; `begin` refuses it.
    fn group_battle_open(&self, battle: u32) -> bool {
        let profile = self.group_entry_job(battle);
        !self.activity_busy()
            && self
                .abilities
                .as_ref()
                .is_some_and(|abilities| abilities.supports_basic(profile))
            && self.encounter.as_ref().is_some_and(|encounter| {
                encounter
                    .battle_level_refusal(battle, self.job_level(profile))
                    .is_none()
            })
    }

    /// PB2: the job a group member enters `battle` in. An entrance switches a member who is not
    /// in a combat job into their best one, exactly as its Go does; a battle marker keeps the job.
    fn group_entry_job(&self, battle: u32) -> i32 {
        let profile = self.profiles.as_ref().map_or(0, Profiles::active);
        let combat = (self.abilities.as_ref()).is_some_and(|a| a.supports_basic(profile));
        let entrance = (self.encounter.as_ref()).is_some_and(|e| e.is_entrance_battle(battle));
        match (combat, entrance) {
            (false, true) => self.entry_combat_job().unwrap_or(profile),
            _ => profile,
        }
    }

    /// T440: whether this player could press Go on `battle` now (the open gates and the prizes).
    pub fn can_join_group_battle(&self, battle: u32) -> bool {
        self.group_battle_open(battle) && self.battle_prizes_available(battle)
    }

    /// T440: Accept on a group invite begins the inviter's battle for this player. Every Go gate
    /// runs; an `Err` leaves `self` untouched (callers stage on a clone).
    pub fn join_group_battle(
        &mut self,
        battle: u32,
        character: &CharacterState,
    ) -> io::Result<Outcome> {
        if !self.group_battle_open(battle) {
            return Err(invalid("cannot join this battle now"));
        }
        let mut out = Outcome::default();
        let job = self.group_entry_job(battle);
        if self.profiles.as_ref().map(Profiles::active) != Some(job)
            && !self.switch_job_for_entry(job, character, &mut out)?
        {
            return Err(invalid("cannot switch to a combat job for this battle"));
        }
        match self.begin_field_battle(battle, character, &mut out)? {
            BattleStart::Started => Ok(out),
            BattleStart::Unavailable => Err(invalid(UNAVAILABLE_BATTLE_PRIZE)),
            BattleStart::Closed(line) => Err(invalid(line)),
            BattleStart::Refused(error) => Err(error),
        }
    }

    fn refuse_battle(&mut self, battle: u32, profile: i32, message: &str, out: &mut Outcome) {
        out.replies.push(chat::system(message));
        if let Some(encounter) = self.encounter.as_mut() {
            out.replies
                .extend(encounter.reopen_battle_screen(battle, profile));
        }
    }
}
