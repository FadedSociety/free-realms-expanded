//! L963: Pirate's Plunder's match shell for `Gameplay`. The arena visit follows the fishing hole
//! (`gameplay/fishing_scene.rs`): keep the world pose and zone back once. A shared match offers
//! each player a choice before zoning; the solo command offers it on load. The match itself is a
//! `ship_combat::Fleet`: this player's own in a developer's solo match, the World's in a queued one
//! (`ship_combat::HostedPirates`), lent around each message and tick as a lobby derby is, so every
//! player's session plays the one match. The rules are `crate::ship_combat`.
use super::*;
use crate::minigame::{Activity, ActivityFinish, MinigameRuns, RunMode, RunSpec};
use crate::ship_combat::{self, Fleet, HostedPirates, PiratesSeat, QueueRequest as PiratesQueueRequest};
use std::sync::atomic::{AtomicI32, Ordering};

/// The run ids a match's offer takes, out of the other games' ranges.
static NEXT_RUN: AtomicI32 = AtomicI32::new(63_000_001);

/// (R) The line a player reads when the match went on before they pressed Go.
pub const PIRATES_SEAT_LOST: &str = "The match started without you.";

/// What a finished match reports to its run. Any place reports the win (R): the client shows
/// the wheel only after status 1 (`ScoreScreen:PopulateLootWheel` needs `lastStatus > 0`), and
/// "completing the entire game, regardless of ranking at the end, will give you a chance to spin
/// the prize wheel" (the maps' fan wiki pages). The quest credit keeps first place.
struct Round {
    gold: u32,
}

impl Activity for Round {
    fn score(&self) -> u32 {
        self.gold
    }

    fn finish(&self) -> Option<ActivityFinish> {
        Some(ActivityFinish {
            won: true,
            stars: 0,
            elapsed_seconds: 0,
        })
    }
}

/// This player's part in the World's matches: a line request, the match they sit in, and that
/// match on loan for one transaction.
#[derive(Clone, Debug, Default)]
pub(super) struct PiratesLink {
    /// This session runs under a shared World, whose line forms matches (a gateway alone plays
    /// solo).
    pub(super) line: Option<(u32, u32)>,
    requests: std::collections::VecDeque<PiratesQueueRequest>,
    /// The World's match this player sits in, from the line's formation to the end of the visit.
    table: Option<u32>,
    /// The match's World-side record while its fleet is on loan; the fleet sits in the visit, or
    /// in `fleet` before the visit starts.
    lent: Option<PiratesSeat>,
    fleet: Option<Fleet>,
    /// What this transaction owes the other players.
    relay: Vec<(u64, Vec<u8>)>,
}

#[derive(Clone, Debug)]
pub(super) struct PirateArena {
    /// The world pose kept at the start.
    pub(super) return_to: CharacterState,
    /// Only an accepted shared offer, or a solo visit, owns a scene and a return trip.
    pub(super) entered: bool,
    /// The solo offer or shared start acknowledgements to release once the scene loads.
    on_load: Option<Vec<Vec<u8>>>,
    /// Not yet aboard: this client hears nothing of the match until both Go and load.
    waiting_go: bool,
    /// A report was inside the base's cave: its window opens once per visit.
    in_cave: bool,
    /// The window is open: only then does a SelectShip count, or any client could call its ship
    /// home from the far side of the map.
    choosing: bool,
    /// This client's first ship report in Playing let its ship and the captains go.
    launched: bool,
    /// The family-39 run: the title bar, the hidden world HUD and the ways out hang on it.
    runs: MinigameRuns,
    run_id: i32,
    game_id: i32,
    /// The arena scene; `current_zone` reports it, as for a fishing hole.
    pub(super) scene: crate::zone_transition::ZoneTransition,
    /// The match: this player's own in a solo match; the World's, on loan, in a queued one.
    fleet: Option<Fleet>,
    /// The World's match id, in a queued one.
    hosted: Option<u32>,
    /// The items this match's offer shows (the player's gender's), its coin slot, and where its
    /// wheel stops once the match is settled.
    wheel: Vec<ship_combat::Prize>,
    coins: u32,
    landing: Option<ship_combat::Landing>,
    /// The run's end screen is up (the offer keeps it whenever the map has a wheel): the arena
    /// stays behind it until the player's own results Close (26/42), or this time for a client
    /// that never answers (`end_screen_timeout_seconds`, R). Nothing the server sends closes it:
    /// `ScoreScreen:ExitScreen` runs only on the movie's events (its close, or
    /// `LootWheelCompleted` once the spin stops), and a zone back under it leaves the chat log
    /// hidden, the GameDock off and `isActive` set (`HUD:showMain` only calls `Hide2`).
    end_screen_until: Option<u64>,
    /// Exiting went out to this client, and its run ended.
    told_exit: bool,
    /// What this transaction owes the other players.
    relay: Vec<(u64, Vec<u8>)>,
}

impl PirateArena {

    fn me(&self) -> u64 {
        self.return_to.guid
    }

    fn remove_lost_seat(&self, out: &mut Outcome) {
        if !self.entered {
            // Terminate the outstanding 41/107 before removing its seat.
            // The dock card observes the resulting invalid row via its prize list.
            out.replies.push(crate::encounter::wire::terminate(self.game_id.cast_unsigned(), self.run_id));
        }
        out.replies.push(crate::minigame::state_remove_packet(self.run_id, self.game_id));
    }

    /// `packets` for every player who hears the match: this client's own replies when it does, the
    /// others' through the relay.
    fn tell(&mut self, packets: Vec<Vec<u8>>, out: &mut Outcome) {
        if packets.is_empty() {
            return;
        }
        let me = self.me();
        let Some(fleet) = &self.fleet else {
            return;
        };
        let mut own = false;
        for other in fleet.listeners() {
            if other == me {
                own = true;
            } else {
                self.relay.extend(packets.iter().map(|packet| (other, packet.clone())));
            }
        }
        if own {
            out.replies.extend(packets);
        }
    }

    fn board(&mut self, now_ms: u64, content: &ship_combat::Content, extras: &offer_extras::Extras) -> Vec<Vec<u8>> {
        let me = self.me();
        if !self.fleet.as_mut().is_some_and(|fleet| fleet.aboard(me, now_ms)) {
            return Vec::new();
        }
        self.runs.started(self.run_id);
        self.waiting_go = false;
        self.start_packets(content, extras)
    }

    /// A move, fire or leave can beat the server tick at the finish line.
    /// Freeze the scores for every listener before acting on that request.
    fn end_if_due(&mut self, now_ms: u64, out: &mut Outcome) -> bool {
        let Some(fleet) = self.fleet.as_mut() else {
            return false;
        };
        if fleet.game.state() != ship_combat::PLAYING {
            return false;
        }
        let moved = fleet.advance(now_ms);
        if moved.is_empty() {
            return false;
        }
        self.tell(moved.into_iter().map(ship_combat::game_state).collect(), out);
        true
    }

    /// The run's end: its result packets, with the wheel's landing (39/45) between the scores and
    /// the closing 39/19 once the match was settled, as a battle's wheel follows its 39/18; the
    /// arena then waits for the end screen's close. `None` when the run had already ended.
    fn finish_run(&mut self, now_ms: u64, hold_ms: u64) -> io::Result<Option<Vec<Vec<u8>>>> {
        let me = self.me();
        let round = Round { gold: self.fleet.as_ref().map_or(0, |f| f.plunder.gold(me)) };
        // Taken while the run still plays, as `choose_wheel_prize` needs.
        let wheel = match &self.landing {
            Some(ship_combat::Landing::Item(prize)) => {
                (self.runs).choose_wheel_prize(self.run_id, prize.row())?.replies
            }
            Some(ship_combat::Landing::Coins(coins)) => {
                vec![ship_combat::coin_landing(self.run_id, self.game_id, *coins)]
            }
            None => Vec::new(),
        };
        let ended = self.runs.finish_win_without_reward(self.run_id, &round)?;
        if !ended.accepted {
            return Ok(None);
        }
        let mut replies = ended.replies;
        self.hold_for_results(now_ms, hold_ms);
        let close = replies.len().saturating_sub(1);
        replies.splice(close..close, wheel);
        Ok(Some(replies))
    }

    /// A run with a wheel ends on its end screen (flag +616, `009bf190`), so the arena waits.
    fn hold_for_results(&mut self, now_ms: u64, hold_ms: u64) {
        if !self.wheel.is_empty() {
            self.end_screen_until = Some(now_ms.saturating_add(hold_ms));
        }
    }

    /// This player's start packets on Go: the ship combat processor on, the arena, the players and
    /// AI ships the match holds, the match's state, the camera, every ship with its standings
    /// row, this player's Ship Selection lists, the X marks and the chests.
    fn start_packets(&self, content: &ship_combat::Content, extras: &offer_extras::Extras) -> Vec<Vec<u8>> {
        let (Some(fleet), me) = (self.fleet.as_ref(), self.me()) else {
            return Vec::new();
        };
        let Some(place) = content.arenas.get(fleet.arena) else {
            return Vec::new();
        };
        let colours = &content.colours;
        let movies = extras.dock_movies(&place.scene, colours);
        // Zoning turns every processor off (`OnPlayerBeginZoning` 0093d180), so the status that
        // turns ship combat on waits for the load with the rest.
        let mut out = vec![
            crate::kart_gateway::player_status(me, ship_combat::STATUS_SHIP_COMBAT),
            ship_combat::zone_config(place, &content.zone_config, colours, &content.treasure, &movies),
            fleet.player_count(),
            ship_combat::game_state(fleet.state_of(me)),
            // Status selects the ship controller. A frame can run as soon as a ship exists,
            // even while the remaining ships and selection lists are still in transit.
            ship_combat::camera_config(&content.camera),
        ];
        for helm in fleet.plunder.helms() {
            let slot = helm.slot as usize;
            let (Some(dock), Some(colour)) = (place.docks.get(slot), colours.get(slot)) else {
                continue;
            };
            let name = fleet.sailor(helm.guid).map_or("", |sailor| sailor.name.as_str());
            let flag = (content.decals.iter().find(|d| d.alias == helm.ship.flag))
                .or(content.decals.first());
            out.push(ship_combat::create_ship(helm.guid, helm.slot, dock.bank, &helm.ship, colour));
            out.push(ship_combat::spawn_state(helm.guid, &helm.ship));
            out.push(ship_combat::player_card(helm.guid, name, &helm.ship, flag, colour));
        }
        out.push(ship_combat::ship_lists(me, &content.fleet, &content.decals));
        out.extend(fleet.crew().iter().flat_map(|bot| bot.introduce(content)));
        out.push(ship_combat::mark_treasure(&place.pickups));
        out.extend(ship_combat::show_pickups(&place.pickups, &content.treasure));
        // The standings show from the first frame, not the first bank.
        out.push(ship_combat::refresh_ui());
        out
    }
}

/// (R) A spread of the run ids, so the map and the wheel look random: the live Play picked one
/// of the three maps at random (Fandom: "three different maps that randomly generate").
fn spread(run_id: i32, guid: u64) -> u64 {
    (u64::from(run_id.unsigned_abs())).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ guid
}

impl Gameplay {
    /// An outstanding offer owns a berth, but only a scene transfer gives
    /// movement to the ship processor. At the dock the character can still walk.
    pub(crate) fn pirates_at_sea(&self) -> bool {
        self.pirates.as_ref().is_some_and(|arena| arena.entered)
    }

    /// The name the standings show.
    pub fn set_character_name(&mut self, name: String) {
        self.character_name = name;
    }

    /// Games and the dock both open Quick Play / Invite Friends (z4ndzULrtQg +32).
    /// `Pirates.Play` populates the queue list and enables QuickMatch events. Only the
    /// player's subsequent 141/3 joins the queue; closing the choice must not start a match.
    pub(super) fn join_pirates(
        &mut self,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<String> {
        if self.pirates.is_some() || self.pirates_link.table.is_some() {
            return Ok("A Pirate's Plunder match is already open.".into());
        }
        if self.activity_busy() {
            return Ok(crate::harvest_nodes::Denied::Busy.message());
        }
        let Some(rules) = self.pirates_queue_rules() else {
            return self.begin_pirates(0, character, out);
        };
        let open = if rules.queue_id == 41 {
            crate::base_ui::execute_script("Pirates.Play", &[])?
        } else {
            crate::base_ui::execute_script("Lobby.JoinQueueWithID", &[rules.queue_id.cast_signed()])?
        };
        out.replies.push(open);
        out.changed = true;
        Ok(String::new())
    }

    /// A solo match in arena 1-3; 0 picks one of the content's maps (R: the live Play's random
    /// map). Developer `realm pirates [arena]` names one. One line answers.
    pub(super) fn begin_pirates(
        &mut self,
        arena: usize,
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<String> {
        if self.pirates.is_some() || self.pirates_link.table.is_some() {
            return Ok("A Pirate's Plunder match is already open.".into());
        }
        // The Games row's own gate; the developer command passes here too, so a match never
        // starts from a fishing hole or a house (whose pose would become the way back).
        if self.activity_busy() {
            return Ok(crate::harvest_nodes::Denied::Busy.message());
        }
        let Some(content) = self.ship_combat.clone() else {
            return Ok("Pirate's Plunder is not available.".into());
        };
        let run_id = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        let seed = spread(run_id, character.guid);
        let arena = match arena {
            // Below the list's length, so the cast is exact.
            0 => (seed % content.arenas.len().max(1) as u64) as usize + 1,
            named => named,
        };
        let players = [(character.guid, self.character_name.clone())];
        let Some(fleet) = (arena.checked_sub(1)).and_then(|i| Fleet::new(&content, i, &players))
        else {
            return Ok(format!("Usage: realm pirates <1-{}>", content.arenas.len()));
        };
        let visit = self.pirate_visit(&content, fleet, None, run_id, seed, character)?;
        Ok(self.enter_visit(visit, out))
    }

    /// The arena visit for `fleet`: the scene, the offer with this map's wheel, and the run.
    fn pirate_visit(
        &self,
        content: &ship_combat::Content,
        fleet: Fleet,
        hosted: Option<u32>,
        run_id: i32,
        seed: u64,
        character: &CharacterState,
    ) -> io::Result<PirateArena> {
        let arena = content.arenas.get(fleet.arena).ok_or_else(|| invalid("no such arena"))?;
        let home = (fleet.plunder.helm(character.guid))
            .and_then(|helm| arena.docks.get(helm.slot as usize))
            .ok_or_else(|| invalid("no dock for the player"))?
            .bank;
        let [x, y, z] = home;
        let scene = crate::zone_transition::ZoneTransition {
            envelope_flag: 1,
            scene: arena.scene.clone(),
            type_id: 2,
            position: [x, y, z, 1.0],
            rotation: arena.rotation,
            unknown: 1,
            id: i32::try_from(arena.zone_id).map_err(invalid)?,
            // (R) As for the fishing holes.
            geometry_id: 214,
            override_update_radius: true,
            ..crate::zone_transition::ZoneTransition::default()
        };
        let game_id = i32::try_from(arena.minigame_id).map_err(invalid)?;
        let mut spec = RunSpec::empty(
            game_id,
            ship_combat::MINIGAME_TYPE,
            RunMode::Encounter {
                encounter_id: game_id,
                player_guid: character.guid,
            },
        );
        spec.name_id = arena.name_id;
        spec.icon_id = ship_combat::OFFER_ICON;
        spec.description_id = ship_combat::OFFER_DESCRIPTION;
        // The offer's Prizes and the wheel after the board: this map's own, the rows the player
        // may wear (a boys' or girls' piece only to that gender, `reward_fits_gender`).
        let mut wheel = arena.wheel(seed, |prize| {
            self.inventory.reward_fits_gender(prize.item_id, self.gender)
        });
        // RewardPreview.Entries resolves its own tint, not the item's default. Keep the
        // same icon/tint pair for the offer and the eventual 39/45 landing.
        for prize in &mut wheel {
            if let Ok(item) = self.inventory.presentation(prize.item_id)
                && item.icon_id == prize.icon_id
            {
                prize.icon_tint = item.icon_tint;
            }
        }
        let coins = if wheel.is_empty() { 0 } else { arena.wheel_coins };
        spec.reward_bundles = ship_combat::wheel_bundles(&wheel, coins);
        // The game's own board comes first. With a wheel, 39/19 then opens the end screen that
        // spins it ("YOU WIN!" and the map's name, `tL5gtHPAa5g_1932.00`); without one it only
        // gives the world HUD back.
        spec.flags[4] = u8::from(!wheel.is_empty());
        let mut runs = MinigameRuns::new(run_id)?;
        let offer = runs.offer(spec)?.replies;
        Ok(PirateArena {
            return_to: character.clone(),
            entered: hosted.is_none(),
            on_load: Some(offer),
            waiting_go: true,
            in_cave: false,
            choosing: false,
            launched: false,
            runs,
            run_id,
            game_id,
            scene,
            fleet: Some(fleet),
            hosted,
            wheel,
            coins,
            landing: None,
            end_screen_until: None,
            told_exit: false,
            relay: Vec::new(),
        })
    }

    /// Zone into `visit`'s arena; its load sends the offer.
    fn enter_visit(&mut self, visit: PirateArena, out: &mut Outcome) -> String {
        out.changed = true;
        out.scene_zoning = Some(visit.scene.clone());
        let text = format!("Pirate's Plunder: into {}.", visit.scene.scene);
        self.pirates = Some(Box::new(visit));
        text
    }

    /// Developer `realm pirates [arena]` (arena 1 without one).
    pub(super) fn developer_pirates(
        &mut self,
        rest: &[&str],
        character: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let arena = rest.first().and_then(|n| n.parse().ok()).unwrap_or(1);
        let text = self.begin_pirates(arena, character, out)?;
        out.replies.push(chat::system(&text));
        Ok(())
    }

    /// Starting a ship processor before the scene loads loses it to OnPlayerBeginZoning.
    /// Don't count the player as a listener until this point, either.
    pub(super) fn pirates_arena_loaded(&mut self, now_ms: u64) -> Option<Vec<Vec<u8>>> {
        let arena = self.pirates.as_mut()?;
        let mut packets = arena.on_load.take()?;
        if arena.hosted.is_some() {
            let start = arena.board(now_ms, self.ship_combat.as_deref()?, &self.offer_extras);
            if arena.waiting_go {
                // The other players' loading deadline elapsed. Supervision closes the offer.
                return Some(Vec::new());
            }
            packets.extend(start);
        }
        Some(packets)
    }

    /// Go starts this player's part of the match; the X or a cancel leaves it, a quit in play
    /// unpaid as a loss.
    fn pirates_run_packet(&mut self, inner: &[u8], now_ms: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let hold_ms = self.end_screen_hold_ms();
        let content = self.ship_combat.clone();
        if let Some(arena) = self.pirates.as_mut() {
            arena.end_if_due(now_ms, &mut out);
        }
        // Another player may have ended the match. Settle this seat before an
        // immediate close, but don't let that close dismiss a newly opened wheel.
        self.pirates_own_step(now_ms, &mut out)?;
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(out);
        };
        let me = arena.me();
        let exiting = arena.fleet.as_ref().is_none_or(|fleet| fleet.exiting(me).is_some());
        if arena.on_load.is_some() {
            return Ok(out);
        }
        if inner.starts_with(&[39, 0, 5]) {
            if exiting || !arena.waiting_go || arena.fleet.as_ref().is_none_or(|fleet| {
                fleet.game.state() != ship_combat::WAITING_FOR_CLIENTS
            }) {
                return Ok(out);
            }
            let go = arena.runs.handle_client(inner)?;
            if go.accepted && !arena.entered {
                arena.entered = true;
                arena.on_load = Some(go.replies);
                out.scene_zoning = Some(arena.scene.clone());
                out.changed = true;
            } else if go.accepted && let Some(content) = content.as_deref() {
                out.replies.extend(go.replies);
                out.replies.extend(arena.board(now_ms, content, &self.offer_extras));
            }
        } else if !exiting {
            // On the results board the match is over and paid; only before that is it a loss.
            let state = arena.fleet.as_ref().map_or(ship_combat::EXITING, |f| f.state_of(me));
            let quit = if state == ship_combat::GAME_OVER {
                arena.finish_run(now_ms, hold_ms)?
            } else {
                let lost = arena.runs.forfeit(arena.run_id)?;
                if lost.accepted {
                    // A quit in play ends on the end screen too (the loss), as soccer's does.
                    arena.hold_for_results(now_ms, hold_ms);
                }
                lost.accepted.then_some(lost.replies)
            };
            // Still on the offer, 39/19 alone closes it, as for a derby.
            out.replies.extend(quit.unwrap_or_else(|| {
                vec![crate::minigame::state_remove_packet(arena.run_id, arena.game_id)]
            }));
            let gone = arena.fleet.as_mut().and_then(|fleet| fleet.quit(me, now_ms));
            if let Some(ship) = gone {
                // The ship leaves the others' sea; this client's own goes with its run.
                let mut packets = vec![ship_combat::destroy_ship(ship)];
                if let Some(fleet) = &arena.fleet {
                    packets.push(fleet.player_count());
                }
                arena.tell(packets, &mut out);
            }
            arena.told_exit = true;
            if !arena.entered {
                self.end_pirate_visit();
                return Ok(out);
            }
            out.replies.push(ship_combat::game_state(ship_combat::EXITING));
            if inner.starts_with(&[41, 0, 109, 0]) {
                out.replies.push(crate::encounter::wire::terminate(arena.game_id.cast_unsigned(), arena.run_id));
            }
        } else if out.replies.is_empty() && inner == [26, 0, 42, 0] && arena.end_screen_until.is_some() {
            // The end screen's Close: the wheel is done with, so the world comes back.
            arena.end_screen_until = None;
        }
        Ok(out)
    }

    /// How long the end screen may hold the arena before the fallback zones the player back.
    fn end_screen_hold_ms(&self) -> u64 {
        let content = self.ship_combat.as_deref();
        content.map_or(0, |content| u64::from(content.end_screen_timeout_seconds) * 1000)
    }

    /// A match is open, or the World has seated this player in one, so the gateway's tick runs
    /// (`supervise_pirates`) whatever else is loaded.
    pub fn pirates_active(&self) -> bool {
        self.pirates.is_some() || self.pirates_link.table.is_some()
    }

    /// A family-94 packet while a match is open (`None` otherwise): the client's report word moves
    /// the states on; the rest is taken quietly until its slice routes it.
    pub(super) fn handle_pirates(
        &mut self,
        inner: &[u8],
        now_ms: u64,
    ) -> io::Result<Option<Outcome>> {
        if let Some(out) = self.handle_garage(inner)? {
            return Ok(Some(out));
        }
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(None);
        };
        if inner == [26, 0, 42, 0]
            || (inner.starts_with(&[41, 0, 109, 0])
                && crate::encounter::matches_battle_request(inner, arena.game_id.cast_unsigned(), arena.run_id))
        {
            return self.pirates_run_packet(inner, now_ms).map(Some);
        }
        if matches!(inner, [39, 0, 5..=7, ..]) && arena.runs.names_run(inner) {
            // names_run only checks the prefix. A removal ack (39/7) is not Leave,
            // and neither a partial header nor a different group may forfeit the ship.
            if inner[2] == 7 || inner[7..] != [0xff; 8] {
                return Ok(Some(Outcome::default()));
            }
            return self.pirates_run_packet(inner, now_ms).map(Some);
        }
        if !inner.starts_with(&ship_combat::FAMILY.to_le_bytes()) {
            return Ok(None);
        }
        let mut out = Outcome::default();
        let Some(content) = self.ship_combat.clone() else {
            return Ok(Some(out));
        };
        let me = arena.me();
        if arena.waiting_go || arena.fleet.as_ref().is_none_or(|fleet| fleet.exiting(me).is_some()) {
            // Before Go, or once out, this client's ship combat packets change nothing.
            return Ok(Some(out));
        }
        if let Some(bits) = ship_combat::client_states(inner) {
            let moved = (arena.fleet.as_mut()).map(|fleet| fleet.report(me, bits, now_ms));
            let mut states = arena.fleet.as_mut().map_or_else(Vec::new, Fleet::take_departures);
            states.extend(moved.unwrap_or_default().into_iter().map(ship_combat::game_state));
            arena.tell(states, &mut out);
            self.pirates_own_step(now_ms, &mut out)?;
            return Ok(Some(out));
        }
        if arena.end_if_due(now_ms, &mut out) {
            self.pirates_own_step(now_ms, &mut out)?;
            return Ok(Some(out));
        }
        if let Some((key, decal)) = ship_combat::selected_ship(inner) {
            self.swap_ship(&key, &decal, now_ms, &mut out);
            return Ok(Some(out));
        }
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(Some(out));
        };
        let Some(fleet) = arena.fleet.as_mut() else {
            return Ok(Some(out));
        };
        if let Some(side) = ship_combat::fired_side(inner) {
            if fleet.game.playing_since().is_some() {
                let volley = fleet.plunder.fire(me, side, now_ms, &content);
                arena.tell(volley, &mut out);
            }
            return Ok(Some(out));
        }
        // L966: the client's own ship report, while the clock runs.
        if let (Some((guid, at)), Some(start), Some(place)) =
            (ship_combat::ship_position(inner), fleet.game.playing_since(), content.arenas.get(fleet.arena))
            && guid == me
            && let Some(motion) = ship_combat::ship_motion(inner)
        {
            // A malformed transform must not collect a chest locally while the
            // other clients never see the corresponding motion.
            let physics = if arena.hosted.is_some() {
                let Some(packet) = ship_combat::relayed_physics(inner, now_ms) else {
                    return Ok(Some(out));
                };
                Some(packet)
            } else {
                None
            };
            let treasure = &content.treasure;
            // Spawn with health but keep the 0x100 hold through countdown. This first
            // Playing report proves the client built the physics; release the crew too.
            let mut told = Vec::new();
            told.extend(fleet.plunder.begin(me, place, start));
            let launch_crew = !std::mem::replace(&mut arena.launched, true);
            let before = fleet.plunder.position(me);
            let chart = ship_combat::Chart::new(self.terrain.as_deref(), place, &content);
            told.extend(fleet.plunder.sail(me, at, now_ms, place, treasure, chart));
            // A ship can stop or change heading without translating.
            let accepted = fleet.plunder.accepts_motion(me, at);
            if accepted {
                fleet.plunder.steer(me, at, motion, treasure.max_speed);
            }
            // (R) A hull touching its own cave's wash counts. A larger replacement can
            // reach the mouth without its centre crossing the EnterRadius.
            if accepted
                && let Some(helm) = fleet.plunder.helm(me)
                && let Some(dock) = place.docks.get(helm.slot as usize)
            {
                let near = |radius| ship_combat::near(dock.enter, at, radius);
                let in_cave = near(treasure.enter_radius + helm.ship.hit_radius);
                if in_cave && !arena.in_cave {
                    // DestroyProxiedShip replaced the player row. Populate the current
                    // player's choices before Show reads them (00a62280).
                    out.replies.push(ship_combat::ship_lists(me, &content.fleet, &content.decals));
                    out.replies.push(ship_combat::open_ship_selection(me));
                    arena.choosing = true;
                }
                arena.in_cave = in_cave;
                if arena.choosing && !near(treasure.enter_radius * 3.0) {
                    arena.choosing = false;
                }
            } else if fleet.plunder.position(me) != before {
                // A whirlpool moved the ship; a rejected report or collision correction did not.
                arena.in_cave = false;
                arena.choosing = false;
            }
            // Release this client's helm before introducing the captains' states.
            arena.tell(told, &mut out);
            if launch_crew && let Some(fleet) = &arena.fleet {
                out.replies.extend(fleet.plunder.launch_crew());
            }
            if accepted && let (Some(physics), Some(fleet)) = (physics, &arena.fleet) {
                arena.relay.extend(fleet.listeners().filter(|guid| *guid != me).map(|other| (other, physics.clone())));
            }
        }
        Ok(Some(out))
    }

    /// The cave's choice, in play: the old ship goes and the new one starts on the pad. An unknown
    /// key changes nothing; a flag off the list keeps the ship's own.
    fn swap_ship(&mut self, key: &str, decal: &str, now_ms: u64, out: &mut Outcome) {
        let (Some(arena), Some(content)) = (self.pirates.as_mut(), self.ship_combat.as_deref())
        else {
            return;
        };
        let me = arena.me();
        let Some(fleet) = arena.fleet.as_ref() else {
            return;
        };
        let Some(helm) = fleet.plunder.helm(me) else {
            return;
        };
        // An empty key keeps the ship: only the flag changed.
        let chosen = if key.is_empty() {
            Some(helm.ship.clone())
        } else {
            content.fleet_ship(key)
        };
        let slot = helm.slot;
        let (Some(mut ship), Some(place)) = (chosen, content.arenas.get(fleet.arena)) else {
            return;
        };
        // A ship going down has no say: the window may have opened before it was hit.
        if fleet.game.playing_since().is_none()
            || !std::mem::take(&mut arena.choosing)
            || fleet.plunder.sunk(me)
        {
            return;
        }
        let shown = content.decals.iter().find(|d| d.alias == decal)
            .or_else(|| content.decals.iter().find(|d| d.alias == helm.ship.flag));
        if let Some(flag) = shown {
            ship.flag.clone_from(&flag.alias);
        }
        arena.in_cave = false;
        let (Some(colour), Some(dock)) = (content.colours.get(slot as usize), place.docks.get(slot as usize))
        else {
            return;
        };
        let name = fleet.sailor(me).map_or("", |sailor| sailor.name.as_str());
        let home = dock.bank;
        // Recreating the ship also recreates its standings row. Restore the
        // bank and kills for every listener, not just the hull and flag.
        let packets = vec![
            ship_combat::destroy_ship(me),
            ship_combat::create_ship(me, slot, home, &ship, colour),
            ship_combat::spawn_state(me, &ship),
            ship_combat::player_card(me, name, &ship, shown, colour),
            ship_combat::player_gold(me, fleet.plunder.gold(me), fleet.plunder.kills(me), content.treasure.value),
            ship_combat::refresh_ui(),
        ];
        arena.tell(packets, out);
        if let Some(fleet) = arena.fleet.as_mut() {
            fleet.plunder.restart(me, ship, home, now_ms);
        }
    }

    /// This player's own end of the match, whichever session moved the match on: the board and
    /// the pay once the match is over, Exiting and the run's end once this player is out, and the
    /// way back once that has shown.
    fn pirates_own_step(&mut self, now_ms: u64, out: &mut Outcome) -> io::Result<()> {
        let hold_ms = self.end_screen_hold_ms();
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(());
        };
        let me = arena.me();
        let Some(fleet) = arena.fleet.as_ref() else {
            return Ok(());
        };
        let aboard = !arena.waiting_go;
        let state = fleet.state_of(me);
        let settle = aboard
            && !arena.told_exit
            && fleet.plunder.helm(me).is_some()
            && fleet.game.state() >= ship_combat::GAME_OVER
            && fleet.sailor(me).is_some_and(|sailor| !sailor.settled);
        if settle {
            if let Some(fleet) = arena.fleet.as_mut() {
                fleet.mark_settled(me);
            }
            out.replies.push(ship_combat::player_awards());
            self.settle_pirates(now_ms, out)?;
        }
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(());
        };
        if state == ship_combat::EXITING && !arena.told_exit {
            arena.told_exit = true;
            if arena.waiting_go {
                arena.remove_lost_seat(out);
                out.replies.push(chat::system(PIRATES_SEAT_LOST));
            } else {
                out.replies.push(ship_combat::game_state(ship_combat::EXITING));
                out.replies.extend(arena.finish_run(now_ms, hold_ms)?.into_iter().flatten());
            }
        }
        Ok(())
    }

    /// The match's credit and pay, for the arena's own row. First place is the win, and finishing
    /// pays whatever the place (R), the wheel's prize with it: "completing the entire game,
    /// regardless of ranking at the end, will give you a chance to spin the prize wheel" (the
    /// maps' fan wiki pages). The score is the gold banked. The wheel always stops somewhere: a
    /// prize the bag cannot take turns into the coin slot, and the player is told.
    fn settle_pirates(&mut self, now_ms: u64, out: &mut Outcome) -> io::Result<()> {
        let Some(arena) = self.pirates.as_ref() else {
            return Ok(());
        };
        let spun = ship_combat::spin(&arena.wheel, arena.coins, spread(arena.run_id, now_ms));
        let key = format!("pirates-match-{}-{now_ms}", arena.run_id);
        let coins = arena.coins;
        let Some(content) = self.ship_combat.clone() else {
            return Ok(());
        };
        let Some(fleet) = arena.fleet.as_ref() else {
            return Ok(());
        };
        let Some(place) = content.arenas.get(fleet.arena) else {
            return Ok(());
        };
        let guid = arena.me();
        let (gold, placement) = (fleet.plunder.gold(guid), fleet.plunder.placement(guid));
        let result = crate::quest_engine::MinigameResult {
            won: placement == 1,
            elapsed_seconds: None,
            score: Some(gold),
            placement: Some(placement),
            knocked_out: false,
        };
        self.credit_minigame(place.minigame_id, result, out)?;
        let pay = |landing: &Option<ship_combat::Landing>| {
            let (extra, items) = match landing {
                Some(ship_combat::Landing::Coins(coins)) => (*coins, Vec::new()),
                Some(ship_combat::Landing::Item(prize)) => {
                    let item = crate::rewards::ItemGrant {
                        definition_id: prize.item_id,
                        count: prize.quantity,
                    };
                    (0, vec![item])
                }
                None => (0, Vec::new()),
            };
            crate::rewards::RewardGrant {
                coins: content.win_coins.saturating_add(extra),
                items,
                job_xp: BTreeMap::new(),
                sc: 0,
                display: crate::rewards::RewardDisplay {
                    source_guid: guid,
                    player_guid: guid,
                    reward_kind: 0,
                    icon_id: 0,
                    name_id: 0,
                    rows: Vec::new(),
                },
            }
        };
        // The player's own gender, so the grant pays only what the wheel showed them.
        let rewards = self.reward_snapshot().with_gender(self.gender);
        let mut landing = spun;
        let mut paid = crate::rewards::apply_grant(&rewards, &pay(&landing), &key);
        if let (Err(error), Some(ship_combat::Landing::Item(_))) = (&paid, &landing) {
            eprintln!("pirates prize refused: {error}");
            let why = match error {
                crate::rewards::GrantFailure::BagFull => "Your bag is full",
                _ => "That prize can't be given",
            };
            out.replies.push(chat::system(&format!(
                "{why}, so the wheel stops on the {coins} coins instead."
            )));
            landing = Some(ship_combat::Landing::Coins(coins));
            paid = crate::rewards::apply_grant(&rewards, &pay(&landing), &key);
        }
        match paid {
            Ok((next, replies)) => {
                if let Some(arena) = self.pirates.as_mut() {
                    arena.landing = landing;
                }
                out.replies.extend(replies);
                self.adopt_reward_state(next, out)
            }
            Err(error) => {
                eprintln!("pirates payout refused: {error}");
                Ok(())
            }
        }
    }

    /// Per tick, onto the fishing supervision's `out`: a seat the World gave this player starts
    /// its visit; the match's states the clock brings, the sea, this player's ship, its own end,
    /// then the way back once Exiting has shown.
    pub(super) fn supervise_pirates(
        &mut self,
        mut out: Outcome,
        character: &CharacterState,
        now_ms: u64,
    ) -> io::Result<Outcome> {
        self.begin_hosted_visit(character, &mut out)?;
        let Some(content) = self.ship_combat.clone() else {
            return Ok(out);
        };
        let Some(arena) = self.pirates.as_mut() else {
            return Ok(out);
        };
        let me = arena.me();
        if arena.hosted.is_some() && arena.fleet.is_none() {
            // The World no longer has the match: home, as from a quit.
            arena.remove_lost_seat(&mut out);
            if arena.entered {
                let back = arena.return_to.clone();
                out.replies.push(crate::kart_gateway::player_status(back.guid, ship_combat::STATUS_NORMAL));
                self.leave_arena_scene(&back, &mut out)?;
            }
            out.changed = true;
            self.pirates = None;
            self.pirates_link.table = None;
            return Ok(out);
        }
        let Some(fleet) = arena.fleet.as_mut() else {
            return Ok(out);
        };
        let moved = fleet.advance(now_ms);
        let mut told = fleet.take_departures();
        told.extend(moved.into_iter().map(ship_combat::game_state));
        let place = content.arenas.get(fleet.arena);
        // The sea steps once for every player at this time, in whichever session ticks first.
        let playing = fleet.game.state() == ship_combat::PLAYING;
        let flying = matches!(fleet.game.state(), ship_combat::PLAYING | ship_combat::GAME_OVER);
        if let Some(place) = place.filter(|_| flying) && fleet.step_once(now_ms) {
            if playing {
                let chart = ship_combat::Chart::new(self.terrain.as_deref(), place, &content);
                told.extend(fleet.plunder.respawn(now_ms, &place.pickups, &content.treasure));
                told.extend(fleet.plunder.sail_crew(now_ms, place, &content, chart));
                told.extend(fleet.plunder.volleys(now_ms, &content, chart));
            } else {
                fleet.plunder.landings(now_ms, &content, &mut told);
            }
        }
        let mut guns = None;
        if !arena.waiting_go && fleet.exiting(me).is_none() {
            if let Some(place) = place.filter(|_| playing) {
                if fleet.plunder.sunk(me) {
                    // A choice from before the hit must not change the refloated ship.
                    arena.choosing = false;
                    arena.in_cave = false;
                }
                if let Some(reset) = fleet.plunder.refloat(me, now_ms, place, &content) {
                    told.extend(reset);
                }
                told.extend(fleet.plunder.release(me, now_ms));
            }
            if flying {
                let (states, own) = fleet.plunder.report(me, now_ms);
                told.extend(states);
                guns = own;
            }
        }
        arena.tell(told, &mut out);
        out.replies.extend(guns);
        self.pirates_own_step(now_ms, &mut out)?;
        let Some(arena) = self.pirates.as_ref() else {
            return Ok(out);
        };
        if !arena.entered && arena.told_exit {
            self.end_pirate_visit();
            return Ok(out);
        }
        let finished = (arena.fleet.as_ref()).is_some_and(|fleet| fleet.finished(me, now_ms));
        if finished && arena.end_screen_until.is_none_or(|until| now_ms >= until) {
            let back = arena.return_to.clone();
            let normal = ship_combat::STATUS_NORMAL;
            out.replies
                .push(crate::kart_gateway::player_status(back.guid, normal));
            self.leave_arena_scene(&back, &mut out)?;
            out.changed = true;
            self.end_pirate_visit();
        }
        Ok(out)
    }

    /// The visit ends: a queued match's fleet goes back to the World with this player released.
    fn end_pirate_visit(&mut self) {
        let Some(mut arena) = self.pirates.take() else {
            return;
        };
        if arena.hosted.is_some() {
            self.pirates_link.fleet = arena.fleet.take();
            self.pirates_link.relay.append(&mut arena.relay);
            self.pirates_link.table = None;
        }
    }

    /// IZ4GPcc7vXk +136/+244: the map offer and individual declines are at
    /// the dock. Only a player who accepts goes to the arena (+282).
    fn begin_hosted_visit(&mut self, character: &CharacterState, out: &mut Outcome) -> io::Result<()> {
        if self.pirates.is_some() || self.pirates_link.table.is_none() {
            return Ok(());
        }
        let (Some(fleet), Some(content)) = (self.pirates_link.fleet.take(), self.ship_combat.clone())
        else {
            return Ok(());
        };
        let me = character.guid;
        if fleet.exiting(me).is_some() {
            // The match went on (or ended) before this player's tick: nothing to join.
            self.pirates_link.fleet = Some(fleet);
            self.pirates_link.table = None;
            out.replies.push(chat::system(PIRATES_SEAT_LOST));
            return Ok(());
        }
        let run_id = NEXT_RUN.fetch_add(1, Ordering::Relaxed);
        let seed = spread(run_id, me);
        let hosted = self.pirates_link.table;
        let mut visit = self.pirate_visit(&content, fleet, hosted, run_id, seed, character)?;
        out.replies.extend(visit.on_load.take().into_iter().flatten());
        self.pirates = Some(Box::new(visit));
        Ok(())
    }

    /// The shared World's line is open to this session.
    pub(crate) fn open_pirates_line(&mut self, (waiting, seconds): (u32, u32)) {
        self.pirates_link.line = Some((seconds, waiting));
    }

    /// The line request this transaction made, for the World after the commit.
    pub(crate) fn take_pirates_request(&mut self) -> Option<PiratesQueueRequest> {
        self.pirates_link.requests.pop_front()
    }

    /// The match's queue in the content, for the World's line and the client's lists.
    pub(crate) fn pirates_queue_rules(&self) -> Option<ship_combat::QueueRules> {
        // A standalone session has no World to accept joins. Do not advertise
        // a queue that will refuse every player's request.
        self.pirates_link.line?;
        self.ship_combat.as_deref()?.queue.clone()
    }

    /// Free to start a queued match now.
    pub(crate) fn can_sail(&self) -> bool {
        self.ship_combat.is_some()
            && self.pirates.is_none()
            && self.pirates_link.table.is_none()
            && !self.activity_busy()
    }

    /// The queued match for `players` (guid, name), on a map picked as Play picks one, for the
    /// World to own as `id`.
    pub(crate) fn host_pirates(&self, id: u32, players: &[(u64, String)]) -> io::Result<HostedPirates> {
        let content = self.ship_combat.as_deref().ok_or_else(|| invalid("no ship combat content"))?;
        let first = players.first().map_or(0, |(guid, _)| *guid);
        let seed = spread(i32::try_from(id & 0x7fff_ffff).unwrap_or(0), first);
        // Below the list's length, so the cast is exact.
        let arena = (seed % content.arenas.len().max(1) as u64) as usize;
        let fleet = Fleet::new(content, arena, players).ok_or_else(|| invalid("no room for the match"))?;
        Ok(HostedPirates::new(id, fleet))
    }

    /// This player sits in the World's match `id`; their next tick starts the visit.
    pub(crate) fn sit_pirates(&mut self, id: u32) {
        self.pirates_link.table = Some(id);
    }

    /// The World's match this player sits in.
    pub(crate) fn pirates_table(&self) -> Option<u32> {
        self.pirates_link.table
    }

    /// The World's match, lent for this transaction: its fleet goes to this player's visit.
    pub(crate) fn lend_pirates(&mut self, table: HostedPirates) {
        let (seat, fleet) = table.split();
        self.pirates_link.lent = Some(seat);
        match self.pirates.as_mut().filter(|arena| arena.hosted.is_some()) {
            Some(arena) => arena.fleet = Some(fleet),
            None => self.pirates_link.fleet = Some(fleet),
        }
    }

    /// After the transaction: the match as this player left it, and what the others are owed.
    pub(crate) fn reclaim_pirates(&mut self) -> Option<(HostedPirates, Vec<(u64, Vec<u8>)>)> {
        let seat = self.pirates_link.lent.take()?;
        let mut relay = std::mem::take(&mut self.pirates_link.relay);
        let fleet = match self.pirates.as_mut().filter(|arena| arena.hosted.is_some()) {
            Some(arena) => {
                relay.append(&mut arena.relay);
                arena.fleet.take()
            }
            None => self.pirates_link.fleet.take(),
        }?;
        Some((HostedPirates::rejoin(seat, fleet), relay))
    }

    /// The World no longer has this player's match: the visit ends as a quit.
    pub(crate) fn orphan_pirates(&mut self) {
        self.pirates_link.table = None;
        if let Some(arena) = self.pirates.as_mut().filter(|arena| arena.hosted.is_some()) {
            arena.fleet = None;
        }
    }

    /// The client's matchmaking packets for the match's own queue: a 141/3 join or a 141/6
    /// cancel. `None` for any other.
    pub(super) fn pirates_queue_packet(&mut self, inner: &[u8]) -> Option<Outcome> {
        let rules = self.pirates_queue_rules()?;
        let request = if crate::matchmaking::join_queue_id(inner) == Some(rules.queue_id) {
            PiratesQueueRequest::Join
        } else {
            PiratesQueueRequest::Cancel(crate::matchmaking::decode_cancel_match_request(inner).ok()?)
        };
        self.pirates_link.requests.push_back(request);
        Some(Outcome { changed: true, ..Outcome::default() })
    }
}
