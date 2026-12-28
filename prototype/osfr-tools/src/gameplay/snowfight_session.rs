//! One client's seat in the World's match. The scene, timed actions and score
//! never replace the saved overworld position, job, inventory or hit points.
use super::*;
use crate::{
    encounter::wire::{self, bits},
    snowfight::{self as sf, bar::{self, Aura}, field, hud, Phase, Special, Team},
};

#[derive(Clone)]
pub(super) struct Seat {
    pub id: u32,
    pub scene: crate::zone_transition::ZoneTransition,
    pub entering: bool,
    pub lost: bool,
    back: CharacterState,
    hud: bool,
    settled: bool,
    seen: Option<View>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct View {
    playing: bool,
    shield: u64,
    frozen: u64,
    ammo: Option<(Special, u64)>,
}

impl View {
    fn auras(self) -> [Option<(Aura, u64)>; 4] {
        [
            (!self.playing).then_some((Aura::Silence, 0)),
            (self.shield != 0).then_some((Aura::Shield, self.shield)),
            (self.frozen != 0).then_some((Aura::Freeze, self.frozen)),
            self.ammo.map(|(kind, end)| (Aura::Ammo(kind), end)),
        ]
    }
}

fn actor(guid: u64, model: i32, label: i32, title: i32, [x,y,z]: [f32;3]) -> io::Result<Vec<u8>> {
    let npc = crate::startup_world::NpcSpawn {
        actor_id: guid, model_id: model, position: [x,y,z,1.], rotation: [1.,0.,0.,0.],
        name_string_id: label, sub_text_name_string_id: title, hide_nameplate: 0,
        is_interactable: u8::from(title == 0), interact_range: 4, unknown_float_51: 4.,
        scale: if guid == sf::EXIT { 1.2 } else { 1. },
        ..crate::world::content_spawn_template()
    };
    crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&npc))
        .map_err(|e| invalid(e.to_string()))
}

impl Gameplay {
    pub fn can_queue_snowfight(&self) -> bool {
        self.snow_line_stats.is_some() && self.event_running("snow_days")
            && self.encounter.is_some() && self.warp_blocker().is_none()
            && self.hosted_table().is_none()
    }

    pub fn sit_snowfight(&mut self, game: &sf::Match, back: CharacterState) {
        let Some(p) = game.player(back.guid) else { return };
        self.snow_seat = Some(Box::new(Seat {
            id: game.id, scene: field::scene(p.team, p.seat), back,
            entering: true, lost: false, hud: false, settled: false, seen: None,
        }));
    }

    pub(crate) fn snow_active(&self) -> bool { self.snow_seat.is_some() }

    pub(crate) fn snow_return(&self) -> Option<CharacterState> {
        self.snow_seat.as_ref().map(|seat| seat.back.clone())
    }

    pub(crate) fn snow_blocks_step(&self, character: &CharacterState, to: [f32;3], now: u64) -> bool {
        if self.snow_seat.is_none() { return false; }
        character.zone_id != sf::ZONE || !field::contains(to)
            || self.snow_table.as_ref().and_then(|g| g.player(character.guid))
                .is_none_or(|p| !p.loaded || p.landing.is_some() || (p.frozen > now && to != p.position))
    }

    pub(super) fn snow_move(&mut self, character: &CharacterState) {
        if let Some(p) = self.snow_table.as_mut().and_then(|g| g.player_mut(character.guid)) {
            p.position = character.position;
        }
    }

    pub(crate) fn snow_landing(&mut self, guid: u64) -> Option<[f32;3]> {
        self.snow_seat.as_ref()?;
        self.snow_table.as_mut()?.player_mut(guid)?.landing.take()
    }

    pub(super) fn snow_loaded(&mut self, c: &CharacterState, now: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let seat = self.snow_seat.as_mut().unwrap();
        if seat.hud || c.zone_id != sf::ZONE { return Ok(out); }
        let Some(game) = self.snow_table.as_mut() else { return Ok(out) };
        game.loaded(c.guid, now);
        if !game.player(c.guid).is_some_and(|p| p.loaded) { return Ok(out); }
        seat.hud = true;
        out.replies.extend(hud::start(seat.id as i32)?);
        for (i, &(kind, at)) in field::PILES.iter().enumerate() {
            let id = sf::PILE + i as u64;
            let label = if kind == Special::Power { 419529 } else { 419550 };
            out.replies.push(actor(id, 1757, label, 0, at)?);
            // (R) The retail piles have a floating yellow star (9clzUZgtV5E 76).
            out.replies.push(wire::attach(id, 2, 2, id));
        }
        for (i, (label, title)) in [(420183,420188), (420189,420190)].into_iter().enumerate() {
            // (R) The client's referee rig; the two original outfits aren't identified.
            out.replies.push(actor(sf::REFEREE + i as u64, 692, label, title, field::REFS[i])?);
        }
        out.replies.push(crate::chat::notice(424484, 3));
        self.refresh_snow_view(c.guid, now, &mut out)?;
        Ok(out)
    }

    fn refresh_snow_view(&mut self, guid: u64, now: u64, out: &mut Outcome) -> io::Result<()> {
        let game = self.snow_table.as_ref().unwrap();
        let p = game.player(guid).unwrap();
        let view = View { playing: game.phase == Phase::Playing, shield: p.shield, frozen: p.frozen,
            ammo: p.ammo.map(|(kind,_,end)| (kind,end)) };
        let seat = self.snow_seat.as_mut().unwrap();
        let old = seat.seen.replace(view);
        if old == Some(view) { return Ok(()); }
        if view.playing && !old.is_some_and(|v| v.playing) {
            // Wait for AddPc at both ends. The supplied red/blue flag loops
            // identify the teams even when the players wear identical clothes.
            for member in &game.players {
                let effect = if member.team == Team::Blue { 16258 } else { 16257 };
                out.replies.push(wire::attach(member.guid, sf::ZONE as i32, effect, member.guid));
            }
            out.replies.push(crate::chat::notice([422967,422968][p.team.index()], 1));
        }
        let previous = old.map_or([None;4], View::auras);
        for (was, next) in previous.into_iter().zip(view.auras()) {
            if was == next { continue; }
            if let Some((kind,_)) = was { out.replies.push(bar::remove(kind)); }
            if let Some((kind,end)) = next { out.replies.extend(bar::aura(guid, kind, end.saturating_sub(now))); }
        }
        let mut flags = bits::ALIVE;
        if !view.playing || view.shield != 0 || view.frozen != 0 { flags |= bits::SILENCED; }
        if view.shield != 0 { flags |= bits::NONATTACKABLE; }
        if view.frozen != 0 { flags |= bits::FROZEN | bits::ROOTED; }
        out.replies.push(wire::state(guid, flags));
        out.replies.extend(bar::toolbar(self.profiles()?.active(), p.team, view.ammo.map(|a| a.0), flags & bits::SILENCED != 0)?);
        for (slot, at) in p.ready.iter().enumerate() {
            if *at > now && (slot != 2 || view.ammo.is_some()) {
                out.replies.push(bar::timer(slot as i32, *at - now));
            }
        }
        Ok(())
    }

    pub(super) fn snow_tick(&mut self, c: &CharacterState, now: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let seat = self.snow_seat.as_ref().unwrap();
        if seat.lost || !self.event_running("snow_days") || self.snow_table.as_ref().is_none_or(|g|
            !g.seated(c.guid) || g.phase == Phase::Abandoned) {
            out.replies.push(crate::chat::system("The snowball fight has ended."));
            return self.leave_snow(out);
        }
        if seat.entering {
            out.scene_zoning = Some(seat.scene.clone());
            self.snow_seat.as_mut().unwrap().entering = false;
            self.end_snowballs(&mut out)?;
            out.changed = true;
            return Ok(out);
        }
        if !seat.hud { return Ok(out); }
        self.refresh_snow_view(c.guid, now, &mut out)?;
        self.settle_snow(c.guid, &mut out)?;
        Ok(out)
    }

    fn settle_snow(&mut self, guid: u64, out: &mut Outcome) -> io::Result<()> {
        let game = self.snow_table.as_ref().unwrap();
        let Phase::Won(winner) = game.phase else { return Ok(()) };
        let seat = self.snow_seat.as_mut().unwrap();
        if seat.settled { return Ok(()); }
        seat.settled = true;
        out.replies.extend(hud::finished(seat.id as i32, game.player(guid).unwrap().team == winner)?);
        out.replies.push(crate::chat::actor_say(sf::REFEREE + winner.index() as u64,
            [420807,420808][winner.index()], Some(3)));
        out.replies.push(actor(sf::EXIT, 846, 4826, 0, field::EXIT)?);
        out.replies.push(wire::disposition(sf::EXIT, 1));
        out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(sf::EXIT, 16380, field::EXIT));
        // 441133 says complete, not win. No coins, XP or wheel are evidenced.
        self.npc_quest_event(crate::quest_engine::QuestEvent::FinishMinigame { minigame_id: sf::GAME }, out)?;
        out.changed = true;
        Ok(())
    }

    fn leave_snow(&mut self, mut out: Outcome) -> io::Result<Outcome> {
        let seat = self.snow_seat.take().unwrap();
        if seat.hud {
            if !seat.settled { out.replies.extend(hud::finished(seat.id as i32, false)?); }
            out.replies.extend(hud::close(seat.id as i32));
            if let Some(view) = seat.seen {
                for (aura,_) in view.auras().into_iter().flatten() { out.replies.push(bar::remove(aura)); }
            }
            out.replies.push(wire::state(seat.back.guid, bits::ALIVE));
            out.replies.push(wire::detach(seat.back.guid, sf::ZONE as i32));
            out.replies.extend(self.ability_activation_for(self.profiles()?.active())?);
            out.replies.push(crate::base_ui::execute_script("GraphicActionBar.setAllEnabled", &[])?);
        }
        if !seat.entering { out.scene_zoning = Some(self.world_zoning(&seat.back)?); }
        out.changed = true;
        Ok(out)
    }

    pub(super) fn snow_input(&mut self, inner: &[u8], c: &CharacterState, now: u64) -> io::Result<Outcome> {
        let mut out = Outcome::default();
        let seat = self.snow_seat.as_ref().unwrap();
        if !seat.hud || c.zone_id != sf::ZONE || seat.lost { return Ok(out); }
        let Some(game) = self.snow_table.as_mut().filter(|g| g.seated(c.guid)) else { return Ok(out) };
        let quit = matches!(inner, [41,0,109,0,..] if inner.len()==12)
            && matches!(crate::le::u32(inner,4), Some(0 | sf::GAME)) && crate::le::u32(inner,8)==Some(seat.id);
        if quit {
            self.settle_snow(c.guid, &mut out)?;
            return self.leave_snow(out);
        }
        if inner.starts_with(&[26,0,8,0]) {
            let Ok(request) = crate::npc_interaction::decode_npc_interact_26_8(inner) else { return Ok(out) };
            if request.target == sf::EXIT && matches!(game.phase, Phase::Won(_)) && sf::near(c.position, field::EXIT, 4.) {
                self.settle_snow(c.guid, &mut out)?;
                return self.leave_snow(out);
            }
            if game.collect(c.guid, request.target, now) {
                self.refresh_snow_view(c.guid, now, &mut out)?;
            }
            return Ok(out);
        }
        if !inner.starts_with(&[36,0,10,0]) { return Ok(out); }
        let slot = crate::le::i32(inner,8).unwrap_or(-1);
        let target = crate::le::u64(inner,16).unwrap_or_default();
        let special = game.player(c.guid).and_then(|p| p.ammo).map(|a| a.0);
        if crate::le::i32(inner,4) != Some(1) || crate::abilities::unsupported_cast(inner)?.is_some()
            || !game.cast(c.guid, slot, target, now) {
            out.replies.push(crate::abilities::unsupported_cast_failure());
            return Ok(out);
        }
        let mut cast = bar::cast(c.guid, slot, special);
        let cooldown = cast.pop().unwrap();
        cast.push(if slot == 1 { bar::visual(c.guid, Aura::Shield, true) }
            else { sf::launch(c.guid, target, now, slot, sf::RANGE) });
        for packet in cast {
            for guid in game.members().filter(|g| *g != c.guid) { self.snow_relay.push((guid, packet.clone())); }
            out.replies.push(packet);
        }
        out.replies.push(cooldown);
        self.refresh_snow_view(c.guid, now, &mut out)?;
        Ok(out)
    }
}
