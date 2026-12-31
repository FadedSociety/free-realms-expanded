//! PC 134953/134960 announce a flock/swarm already on the farm. 434634–7
//! name the two quest casts. Do not wait for a random crop disease, or
//! infect a player's crops to stage the lesson. Only journal counts persist.
use super::*;
use actors::{Point, REACH, near};
use crate::quest_engine::QuestStatus;

#[derive(Debug, Clone, Copy)]
pub(super) struct Pest {
    guid: u64,
    at: Point,
    bugs: bool,
}

impl Visit {
    pub(super) fn pest(&self, guid: u64) -> Option<Pest> {
        self.pests.iter().copied().find(|p| p.guid == guid)
    }

    pub(super) fn dismiss_pests(&mut self, out: &mut Outcome) {
        for p in self.pests.drain(..) {
            out.replies.push(farming::exit_packet(p.guid, 0));
        }
    }

    pub(super) fn start_pest(
        &mut self, pest: Pest, at: &CharacterState, bag: &Inventory, ms: u64, out: &mut Outcome,
    ) {
        if !near(at.position, pest.at, REACH) {
            out.replies.push(chat::system("Move closer to use that."));
        } else if self.tool != if pest.bugs { 7 } else { 0 } {
            out.replies.push(browser::add_failure(if pest.bugs { 434904 } else { 434900 }));
        } else if pest.bugs && held(bag, 15963) == 0 {
            out.replies.push(browser::add_failure(434897));
        } else {
            let action = if pest.bugs { 7 } else { 8 };
            let end = cast(at, pest.guid, action, 0, 2, ms, out);
            self.work = Some(Work::Pest { guid: pest.guid, action, end });
        }
    }
}

impl Gameplay {
    pub(in crate::gameplay) fn sync_farm_pests(&mut self, out: &mut Outcome) -> io::Result<()> {
        let Some(session) = self.housing.as_mut() else { return Ok(()) };
        if session.editing() { return Ok(()); }
        let Some(v) = session.farm.as_mut().filter(|v| v.owner && v.ready() && !v.briar) else {
            return Ok(());
        };
        let Some(book) = &self.npc_quests else { return Ok(()) };
        for (id, bugs) in [(3_960_011, false), (3_960_013, true)] {
            let wanted = book.progress(id)
                .filter(|p| p.status == QuestStatus::Active && book.is_enabled(id))
                .and_then(|p| Some(book.personal_objectives(id)?.first()?.required
                    .saturating_sub(*p.counts.first()?)))
                .unwrap_or(0) as usize;
            // A normal crop treatment or duster can satisfy the same goal.
            let mut kept = 0;
            v.pests.retain(|p| {
                if p.bugs != bugs { return true; }
                if kept < wanted {
                    kept += 1;
                    true
                } else {
                    out.replies.push(farming::exit_packet(p.guid, 0));
                    false
                }
            });
            if kept == wanted { continue; }
            let field = session.service.housing.farm(v.house).ok_or_else(|| invalid("missing farm"))?;
            // (R) Separate sides for concurrent quests. The invisible click
            // volume carries the live bug particle system, not a second crop.
            let (name, model, dx) = if bugs { (434505, 271, -16) } else { (434502, 3693, 0) };
            let mut pads = [[0.; 3]; 8];
            let needed = pads.get_mut(..wanted - kept).ok_or_else(|| invalid("too many farm pests"))?;
            let occupied = |at| v.pests.iter().any(|p| near(p.at, at, 1.5));
            if !actors::route(field, dx, occupied, needed) {
                out.replies.push(chat::system(actors::NO_SPACE));
                continue;
            }
            for &at in needed.iter() {
                let guid = actors::spawn(at, name, model, true, out)?;
                if !bugs {
                    out.replies.push(crate::encounter::wire::animation(guid, 1404, false));
                }
                v.pests.push(Pest { guid, at, bugs });
            }
        }
        if let Some(Work::Pest { guid, .. }) = v.work && v.pest(guid).is_none() {
            v.end_work(out);
        }
        Ok(())
    }

    pub(super) fn tick_pest(
        &mut self, at: &CharacterState, guid: u64, done: bool, out: &mut Outcome,
    ) -> io::Result<()> {
        let Some((v, field)) = self.current_farm(at) else { return Ok(()) };
        let Some(pest) = v.pest(guid) else {
            self.farm_visit_mut()?.end_work(out);
            return Ok(());
        };
        let member = self.game_rules.membership.is_active_at(self.farm_time());
        if !member && v.locked(field, field.working_rank(member)) {
            let v = self.housing.as_mut().unwrap().farm.as_mut().unwrap();
            return v.release_locked(&mut self.inventory, out);
        }
        if self.busy_outside_housing() || !near(at.position, pest.at, REACH) {
            self.farm_visit_mut()?.end_work(out);
            out.replies.push(chat::system("Farm action interrupted."));
            return Ok(());
        }
        if !done { return Ok(()); }
        self.farm_visit_mut()?.end_work(out);
        if pest.bugs {
            let Ok(spent) = spend_one(&mut self.inventory, 15963) else {
                out.replies.push(browser::add_failure(434897));
                return Ok(());
            };
            out.replies.extend(spent.replies);
            out.changed = true;
        }
        let v = self.housing.as_mut().unwrap().farm.as_mut().unwrap();
        v.pests.retain(|p| p.guid != guid);
        if pest.bugs {
            out.replies.push(farming::exit_packet(guid, 0));

        } else {
            out.replies.push(Trouble::Crow.flee(guid));
        }
        self.farm_event(if pest.bugs { "bug" } else { "bird" }, 0, 1, out)
    }
}
