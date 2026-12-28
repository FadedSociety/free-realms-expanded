//! Farmer Chug's personal errands. The lot, merchant and plant handlers report
//! completed actions; neither client objective updates nor bag deltas qualify.
use super::*;
use crate::quest_dialogue::{DialogueLine, TalkDialogue};
use crate::quest_engine::{FARMER_CHUG, FarmAction, ObjectiveKind, QuestEvent, QuestObjective, QuestStatus};
use crate::quest_journal::Pin;

const MEET: u32 = 3_960_001;
const COUSIN: u32 = 3_960_005;
const WUG: u64 = 9_500_000_475;

impl Gameplay {
    // PC 434655–656: Wug directs players to the named Atlas patches. Use the
    // actual landing, not a particular plant which may already have been picked.
    // (R) As with other journal pins, follow the first open goal with a place.
    pub(super) fn farm_errand_pin(&self, quest_id: u32, open: &[&QuestObjective]) -> Option<Pin> {
        open.iter().find_map(|goal| {
            let (guid, position) = match goal.kind {
                ObjectiveKind::FarmAction { action: FarmAction::BuySoil, .. } => {
                    (WUG, self.npc_interaction.as_ref()?.location(WUG)?.1)
                }
                ObjectiveKind::FarmAction { action: FarmAction::Sample, item_id } => {
                    let patch = match item_id {
                        38_735 => 134, // Spiralmint
                        38_734 => 135, // Bumbleberry
                        38_736 => 136, // Wildroot
                        _ => return None,
                    };
                    let [x, y, z, _] = self.warp.destination(patch)?.position;
                    (0, [x, y, z])
                }
                _ => return None,
            };
            Some(Pin { quest_id, objective_id: goal.id, guid, position, zone_id: crate::world::OPEN_WORLD_ZONE })
        })
    }

    /// Fanbyte bfa814 and V3xStzxf-IU 0:26: the introduction starts outside
    /// the lot. Retry on entering if the quest log was full. Respect abandon.
    pub(super) fn start_farm_intro(&mut self) -> Option<crate::quest_engine::QuestOutcome> {
        if self.in_rehearsal() {
            return None;
        }
        let book = self.npc_quests.as_mut()?;
        if book.progress(MEET).is_some()
            || book.state().pending_turnin.is_some()
            || !book.offer(MEET, FARMER_CHUG).changed
        {
            return None;
        }
        Some(book.accept(MEET))
    }

    /// Repeat instructions on Talk between the offer and report. These lines
    /// are not goals, so even the last answer must never advance the journal.
    pub(super) fn farm_lesson(&self, npc: u64) -> Option<TalkDialogue> {
        let range = match npc {
            FARMER_CHUG => 3_960_002..=3_960_018,
            crate::quest_engine::FARM_REGINALD => 3_960_101..=3_960_110,
            9_500_000_037 => 3_960_106..=3_960_108, // Landon, Blackspore
            _ => return None,
        };
        let book = self.npc_quests.as_ref()?;
        let (&quest_id, progress) = book.state().quests.range(range).find(|(id, p)| {
            p.status == QuestStatus::Active && !matches!(**id, 3_960_010 | 3_960_011 | 3_960_017)
        })?;
        let ids: &[u32] = match (quest_id, progress.counts.as_slice()) {
            (3_960_002, [0..=9, _]) => &[436_173],
            (3_960_003, [0, ..]) => &[434_716],
            (3_960_003, [1, 0, _]) => &[435_127, 435_129, 435_131],
            (3_960_004, _) => &[134_942],
            (COUSIN, [0, ..]) if self.visiting_house().is_some() => &[436_190],
            (COUSIN, _) => &[436_179],
            (3_960_006, _) => &[434_728],
            (3_960_007, _) => &[436_201],
            (3_960_008, _) => &[436_210],
            (3_960_009, _) => &[134_962],
            (3_960_012, _) => &[134_957, 134_958, 435_133],
            (3_960_013, _) => &[435_308],
            (3_960_014, _) => &[134_966],
            (3_960_015, _) => &[134_972],
            (3_960_016, _) => &[134_969],
            (3_960_018, _) => &[134_977],
            (3_960_101, _) => &[435_683],
            (3_960_102, _) => &[435_685],
            (3_960_103, _) => &[435_688],
            (3_960_104, _) => &[435_692],
            (3_960_105, _) => &[435_694],
            (3_960_106, _) if npc == 9_500_000_037 => &[435_696],
            (3_960_107, _) if npc == crate::quest_engine::FARM_REGINALD => &[435_586],
            (3_960_108, _) if npc == 9_500_000_037 => &[435_834],
            (3_960_108, _) => &[435_590],
            (3_960_109, _) => &[435_897],
            (3_960_110, _) => &[435_598],
            _ => return None,
        };
        Some(TalkDialogue {
            quest_id,
            objective_id: book.current_objectives(quest_id).first()?.id,
            complete_after_dialogue: false,
            lines: ids
                .iter()
                .map(|&text_id| DialogueLine {
                    text_id,
                    response_text_id: match text_id {
                        436_190 => Some(436_339),
                        435_683 | 435_692 => Some(text_id + 1),
                        _ => None,
                    },
                    choices: Vec::new(),
                })
                .collect(),
        })
    }

    /// 436190 / 436339. Only a finished, still in-range Chug conversation
    /// authorizes this trip. Leave normally so the lot is saved and unloaded.
    /// (R) Land two metres beside the actual Sanctuary spawn; no Talk credit.
    pub(super) fn visit_cousin(
        &mut self,
        open: &crate::quest_dialogue::OpenConversation,
        at: &CharacterState,
    ) -> io::Result<Option<Outcome>> {
        if (open.npc_id, open.quest_id, open.objective_id) != (FARMER_CHUG, COUSIN, 1)
            || self.visiting_house().is_none()
            || self.busy_outside_housing()
            || !self
                .npc_quests
                .as_ref()
                .and_then(|q| q.progress(COUSIN))
                .is_some_and(|p| p.status == QuestStatus::Active && p.counts.first() == Some(&0))
        {
            return Ok(None);
        }
        let Some([x, y, z]) = self.npc_table().and_then(|table| table.actor_position(WUG)) else {
            return Ok(None);
        };
        let mut exit = self.handle_housing(&[127, 0, 10, 0], at)?;
        if let Some(scene) = exit.as_mut().and_then(|out| out.scene_zoning.as_mut()) {
            scene.id = 0;
            scene.position = [x + 2.0, y, z, 1.0];
            scene.rotation = [-1.0, 0.0, 0.0, 0.0];
        }
        Ok(exit)
    }

    /// Both merchant protocols validate the open window before granting the
    /// purchase. 165/4 with merchant zero is the separate Coin Shop, even if
    /// Wug's window happens to be open. A buy-back is not a new purchase.
    pub(super) fn wug_purchase(
        &mut self,
        inner: &[u8],
        at: &CharacterState,
        out: &mut Outcome,
    ) -> io::Result<()> {
        let merchant_buy = match inner {
            [165, 0, 4, 0, ..] => crate::le::u64(inner, 4).is_some_and(|id| id != 0),
            [66, 0, 43, 0, ..] => true,
            _ => false,
        };
        if merchant_buy
            && self
                .npc_interaction
                .as_ref()
                .is_some_and(|menu| menu.in_reach_of_active(WUG, at.zone_id, at.position))
            && out.granted_items.iter().any(|&(id, count)| {
                count > 0
                    && self.inventory.state().items.iter().any(|item| {
                        item.id == id && matches!(item.definition_id, 77_745 | 78_660..=78_662)
                    })
            })
        {
            self.farm_event("buy_soil", 0, 1, out)?;
        }
        Ok(())
    }

    pub(super) fn farm_event(
        &mut self,
        event: &str,
        item: i32,
        count: u32,
        out: &mut Outcome,
    ) -> io::Result<()> {
        if self.npc_quests.is_none() || count == 0 || self.in_rehearsal() {
            return Ok(());
        }
        let wilds = self.farm_rank(3);
        let briar = self.farm_rank(5);
        if let Some(engine) = &mut self.npc_quests {
            engine.set_farm_rank(wilds);
            engine.set_briar_rank(briar);
            engine.set_farm_gender(self.gender);
        }
        if event == "enter" {
            if let Some(accepted) = self.start_farm_intro() {
                self.append_npc_quest_outcome_synced(accepted, out)?;
            }
            return Ok(());
        }
        // The same vocabulary as the split catalogue, with no allocation
        // for the event. Not every tool has an authored lesson.
        if matches!(event, "rock" | "tree" | "fungus" | "heal" | "critter") {
            return Ok(());
        }
        let Ok(action) =
            <FarmAction as serde::Deserialize>::deserialize(serde::de::value::StrDeserializer::<
                serde::de::value::Error,
            >::new(event))
        else {
            return Ok(());
        };
        let item_id = match action {
            FarmAction::Plant
            | FarmAction::Water
            | FarmAction::Harvest
            | FarmAction::Seed
            | FarmAction::Mix
            | FarmAction::Sample => item,
            _ => 0,
        };
        // A Wildroot roll can produce junk, not a seed.
        if matches!(action, FarmAction::Mix | FarmAction::Seed) && !action.valid_item(item_id) {
            return Ok(());
        }
        let briarwood = self.in_briarwood_farm();
        self.npc_quest_event(
            QuestEvent::FarmAction {
                briarwood,
                action,
                item_id,
                quantity: count,
            },
            out,
        )?;
        if action == FarmAction::Till {
            // A till replaces the spent tile instead of leaving an empty space.
            self.npc_quest_event(
                QuestEvent::FarmAction {
                    briarwood,
                    action: FarmAction::Clear,
                    item_id: 0,
                    quantity: count,
                },
                out,
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(game: &Gameplay, id: u32) -> &[u32] {
        &game
            .npc_quests
            .as_ref()
            .unwrap()
            .progress(id)
            .unwrap()
            .counts
    }

    fn take(game: &mut Gameplay, id: u32) {
        let book = game.npc_quests.as_mut().unwrap();
        assert!(book.dev_mark_offered(id));
        assert_eq!(book.accept(id).denial, None);
    }

    #[test]
    fn chug_starts_once_and_only_completed_actions_advance_the_open_step() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
        let mut game = Gameplay::load(&root, None).unwrap();
        game.bind_npc_quest_catalogue(&root, 1).unwrap();
        let mut out = Outcome::default();
        game.farm_event("enter", 0, 1, &mut out).unwrap();
        let intro = game.npc_quests.as_ref().unwrap().progress(MEET).unwrap();
        assert_eq!(intro.status, QuestStatus::Active);
        assert!(out.replies.iter().any(|p| p.starts_with(&[49, 0, 3, 0])));
        assert!(game.start_farm_intro().is_none());
        let mut menu = crate::npc_interaction::NpcInteraction::load(
            &root.join("npcs"),
            &root.join("stores.json"),
        )
        .unwrap();
        assert_eq!(menu.location(FARMER_CHUG), None, "not a continent actor");
        let at = [1404., 0.07196, 755.];
        menu.set_in_house(true);
        let options = menu
            .interact(FARMER_CHUG, 34, at, game.npc_quests.as_ref())
            .unwrap()
            .options;
        let title = options.iter().find(|o| o.string_id == 435_264).unwrap();
        let mut select = vec![26, 0, 10, 0];
        select.extend(FARMER_CHUG.to_le_bytes());
        select.extend(title.id.to_le_bytes());
        assert!(matches!(
            menu.select(&select, 34, at, game.npc_quests.as_mut())
                .unwrap(),
            crate::npc_interaction::NpcSelection::Talk(_)
        ));

        const TOIL: u32 = 3_960_003;
        take(&mut game, TOIL);
        game.farm_event("plant", 38_715, 1, &mut out).unwrap();
        game.farm_event("soil", 0, 1, &mut out).unwrap();
        let help = game.farm_lesson(FARMER_CHUG).unwrap();
        assert_eq!(help.lines[1].text_id, 435_129);
        assert!(!help.complete_after_dialogue);
        assert_eq!(counts(&game, TOIL), [1, 0, 0]);

        const THIRST: u32 = 3_960_004;
        take(&mut game, THIRST);
        for (action, item) in [
            ("fill", 0),
            ("can", 0),
            ("water", 38_715),
            ("fill", 0),
            ("water", 38_716),
        ] {
            game.farm_event(action, item, 1, &mut out).unwrap();
        }
        assert_eq!(counts(&game, THIRST), [1, 1, 0, 0]);
        game.farm_event("water", 38_715, 1, &mut out).unwrap();
        assert_eq!(counts(&game, THIRST), [1, 1, 1, 0]);

        const SUPPLIES: u32 = 3_960_005;
        take(&mut game, SUPPLIES);
        let wug = QuestEvent::TalkToNpc { npc_id: WUG };
        game.npc_quest_event(wug.clone(), &mut out).unwrap();
        game.npc_quest_event(
            QuestEvent::CollectItem {
                item_id: 78_660,
                quantity: 1,
            },
            &mut out,
        )
        .unwrap();
        game.farm_event("sample", 38_735, 10, &mut out).unwrap();
        assert_eq!(counts(&game, SUPPLIES), [1, 0, 0, 0, 0, 0]);
        game.farm_event("buy_soil", 0, 1, &mut out).unwrap();
        game.npc_quest_event(wug, &mut out).unwrap();
        game.farm_event("sample", 38_735, 8, &mut out).unwrap();
        game.farm_event("sample", 38_736, 10, &mut out).unwrap();
        game.farm_event("sample", 38_734, 12, &mut out).unwrap();
        assert_eq!(counts(&game, SUPPLIES), [1, 1, 1, 10, 8, 0]);

        const BIG: u32 = 3_960_008;
        take(&mut game, BIG);
        game.farm_event("harvest", 38_716, 5, &mut out).unwrap();
        game.farm_event("harvest", 38_715, 10, &mut out).unwrap();
        game.farm_event("seed", 38_716, 5, &mut out).unwrap();
        game.bind_npc_quest_catalogue(&root, 1).unwrap();
        assert_eq!(counts(&game, BIG), [10, 5, 0]);
        assert_eq!(counts(&game, SUPPLIES), [1, 1, 1, 10, 8, 0]);

        // A level-one Adventurer's unlocked farm tools still qualify.
        let book = game.npc_quests.as_mut().unwrap();
        let market = 3_960_009;
        let done = book
            .admin_target(market, crate::character_admin::QuestOp::Complete)
            .unwrap();
        book.admin_set_progress(market, None, done).unwrap();
        book.set_farm_rank(4);
        assert!(book.can_offer(3_960_011, FARMER_CHUG));
        assert!(!book.can_offer(3_960_012, FARMER_CHUG));
        book.set_farm_rank(5);
        assert!(book.can_offer(3_960_012, FARMER_CHUG));
        assert!(!book.can_offer(3_960_016, FARMER_CHUG));
        book.set_farm_rank(12);
        assert!(book.can_offer(3_960_016, FARMER_CHUG));
    }
}
