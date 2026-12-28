//! Starting a soccer match: the Games window row, a soccer gate, or the row an open quest names (L932).
use super::*;
use crate::soccer_entry::HostedSoccer;

/// A seat keeps its own return pose, but the World lends the current authority
/// only for the duration of the staged gateway action.
#[derive(Clone)]
pub(super) struct SoccerRoom {
    pub(super) id: u32,
    pub(super) lent: Option<Box<HostedSoccer>>,
    pub(super) relay: Vec<(u64, Vec<u8>)>,
    pub(super) lost: bool,
    pub(super) entering: bool,
}

impl Gameplay {
    pub(crate) fn host_soccer(
        &self,
        room: u32,
        options: &[(u32, u32)],
        seats: &[u64],
    ) -> io::Result<HostedSoccer> {
        let content = self.soccer_content.as_deref().ok_or_else(|| unloaded("soccer"))?;
        HostedSoccer::new(content, room, options, seats)
    }

    pub(crate) fn sit_soccer(&mut self, table: &HostedSoccer, character: &CharacterState) {
        if !self.can_host_soccer() {
            return;
        }
        let Some(seat) = table.seat(character) else { return };
        self.soccer = Some(Box::new(seat));
        self.soccer_room = Some(Box::new(SoccerRoom {
            id: table.id(),
            lent: None,
            relay: Vec::new(),
            entering: true,
            lost: false,
        }));
    }

    pub(super) fn lend_soccer(&mut self, table: Box<HostedSoccer>) {
        if let (Some(room), Some(seat)) = (&mut self.soccer_room, &mut self.soccer)
            && table.id() == room.id
        {
            room.lost = !table.seated(seat.human);
            seat.borrow_match(&table);
            room.lent = Some(table);
        }
    }

    pub(super) fn reclaim_soccer(&mut self) -> Option<(Box<HostedSoccer>, Vec<(u64, Vec<u8>)>)> {
        let room = self.soccer_room.as_mut()?;
        let mut table = room.lent.take();
        let relay = std::mem::take(&mut room.relay);
        if let Some(seat) = self.soccer.as_ref().filter(|seat| seat.hosted()) {
            seat.publish_match(table.as_deref_mut()?);
        } else {
            // publish() forfeits/releases this seat after the scene return commits.
            self.soccer_room = None;
        }
        Some((table?, relay))
    }

    pub(super) fn hosted_soccer_step(&mut self, character: &CharacterState) -> io::Result<Option<Outcome>> {
        let Some(room) = &self.soccer_room else { return Ok(None) };
        if room.lost {
            let mut out = Outcome::default();
            out.replies.push(chat::system("Your soccer match is no longer available."));
            out.replies.push(crate::kart_gateway::player_status(character.guid, 1));
            self.exit_soccer(character, &mut out)?;
            return Ok(Some(out));
        }
        if room.lent.is_none() {
            return Ok(Some(Outcome::default()));
        }
        if !room.entering {
            // World.watch advances the shared match. Only settlement needs
            // another staged Gameplay transaction on each individual gateway.
            return Ok((self.soccer_phase() != Some(crate::soccer_match::MatchPhase::Finished))
                .then(Outcome::default));
        }
        let mut staged = self.clone();
        let mut out = Outcome::default();
        let xp = staged.soccer_job(character.guid, &mut out)?;
        let content = staged.soccer_content.as_deref().ok_or_else(|| unloaded("soccer"))?;
        let seat = staged.soccer.as_mut().ok_or_else(|| unloaded("soccer"))?;
        seat.offer_hosted(content, xp)?;
        out.scene_zoning = Some(seat.scene().clone());
        out.changed = true;
        if let Some(room) = &mut staged.soccer_room {
            room.entering = false;
        }
        *self = staged;
        Ok(Some(out))
    }

    fn soccer_job(&mut self, guid: u64, out: &mut Outcome) -> io::Result<Option<u32>> {
        let star = crate::soccer_entry::SOCCER_STAR_PROFILE;
        self.enter_activity_job(star, guid, out)?;
        Ok(self.profiles.as_ref()
            .filter(|p| p.state().unlocked.contains(&star))
            .and_then(|p| p.activity_xp(star)))
    }

    /// (R) Begin a portal soccer row: join the authenticated player, fill the
    /// solo roster with passive bots, and offer the shared type-12 run. The
    /// client sees the captured scene entry first; roster and the 39/16 offer
    /// follow after Loaded. Any failure leaves the player untouched.
    pub(super) fn begin_soccer(
        &mut self,
        activity: u32,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let Some(content) = self.soccer_content.clone() else {
            out.replies
                .push(chat::system("Soccer is not available right now."));
            return Ok(());
        };
        // L932: the match credits the open quest objective's row (a Games window row otherwise).
        let open = self
            .npc_quests
            .as_ref()
            .map(crate::quest_engine::QuestEngine::open_finish_minigame_ids)
            .unwrap_or_default();
        let row = content.credited_row(activity, &open);
        // Landon's Snowy Scrimmage and the Snow Days errand both name Snowhill.
        // Only the former selects the special encounter, and only on its live objective.
        let match_id = content.game(row).and_then(|game| game.quest_match)
            .filter(|variant| self.npc_quests.as_ref().is_some_and(|quests| {
                quests.current_objectives(variant.quest_id).iter().any(|objective| matches!(
                    objective.kind,
                    crate::quest_engine::ObjectiveKind::FinishMinigame { minigame_id } if minigame_id == row
                ))
            }))
            .map_or(row, |variant| variant.game_id);
        // The turnstile bypasses the Games window, and a quest can redirect either entry.
        // Apply each row's floor to the same pre-switch level as portal admission.
        let required = [activity, row, match_id].into_iter()
            .filter_map(|id| content.game(id).map(|game| game.required_level))
            .max().unwrap_or(0);
        if required != 0 && self.activity_viewer().level < required {
            let refusal = crate::activity_portal::Refusal::LevelTooLow(required);
            out.replies.push(chat::system(&refusal.message()));
            return Ok(());
        }
        // L936: the match switches the player into Soccer Star (client 101319), staged so a
        // refused start changes nothing. L927: the per-match `activity_xp`, only while that job
        // is unlocked (the payout refuses an XP row for a locked job whole).
        let mut staged = self.clone();
        let mut switch = Outcome::default();
        let xp = staged.soccer_job(character.guid, &mut switch)?;
        match crate::soccer_entry::Session::begin_match(&content, match_id, row, character, xp) {
            Ok(session) => {
                *self = staged;
                out.replies.extend(switch.replies);
                out.nearby.extend(switch.nearby);
                out.scene_zoning = Some(session.scene().clone());
                self.soccer = Some(Box::new(session));
                out.changed = true;
            }
            Err(_) => out
                .replies
                .push(chat::system("You cannot start that activity here.")),
        }
        Ok(())
    }

    /// L932: a soccer gate (`soccer.json` `gates`) starts the row chosen from its menu, or the
    /// row an open quest objective names, the way the portal's Play does.
    pub(super) fn begin_soccer_gate(
        &mut self,
        game: u32,
        character: &CharacterState,
    ) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        if self.warp_blocker().is_some() {
            let busy = crate::activity_portal::Refusal::Busy.message();
            out.replies.push(chat::system(&busy));
            return Ok(out);
        }
        self.begin_soccer(game, character, &mut out)?;
        Ok(out)
    }
}
