//! Enter the lot and play each lesson from its own prerequisite save. Nothing
//! writes the objective counters: every update comes from a client request or tick.
use super::*;
use npc_quest_chain::{ADVENTURER, coins, counts, profile_xp};
use osfr_tools::{inventory::Inventory, startup_world::{NpcSpawn, parse_add_npc}};

#[allow(dead_code)]
#[path = "../common/gateway_packets.rs"]
mod gateway_packets;
#[path = "farming/collection.rs"]
mod collection;
#[path = "farming/field.rs"]
mod field;
#[path = "farming/market.rs"]
mod market;
#[path = "farming/shamblers.rs"]
mod shamblers;
#[path = "farming/vending.rs"]
mod vending;

struct FarmRun {
    _fixture: Fixture,
    client: Client,
    id: u32,
    accepted: Outcome,
    loaded: Outcome,
}

fn spawns(out: &Outcome) -> impl Iterator<Item = NpcSpawn> + '_ {
    out.replies.iter().filter(|p| p.starts_with(&[35, 0, 2, 0]))
        .map(|p| parse_add_npc(p).unwrap())
}

impl FarmRun {
    fn begin(id: u32, bag: &[(i32, u32)]) -> Self {
        Self::from_save(id, bag, |_| {})
    }

    fn from_save(id: u32, bag: &[(i32, u32)], prepare: impl FnOnce(&mut HousingServiceState)) -> Self {
        let fixture = gathering::fixture().with_bulk_quests();
        fixture.copy_content("houses.json");
        fixture.copy_content("travel.json");
        std::fs::copy(content_dir().with_file_name("release").join("item-table-supplement.json"),
                      fixture.path().join("item-table-supplement.json")).unwrap();
        static BASE: OnceLock<GameplayState> = OnceLock::new();
        let base = BASE.get_or_init(|| {
            let mut state = fixture.game(None).state();
            state.profiles.as_mut().unwrap().unlocked.insert(ADVENTURER);
            ranked_farms(&fixture, &state)
        });
        let book = shipped();
        let (mut state, _) = book.eligible(base, &[id]);
        // The template builds both ranked plots on the machine's current day.
        // Start this player's first login on the quest fixture's pinned UTC day.
        state.power_hour = None;
        prepare(state.housing.as_mut().unwrap());
        state.inventory.coins = 1_000;
        if !bag.is_empty() {
            let mut stock = Inventory::load(fixture.path(), Some(state.inventory)).unwrap();
            for &(item, n) in bag {
                stock.grant(0, item, n).unwrap();
            }
            state.inventory = stock.state().clone();
        }
        let npc = book.records[&id].giver_npc_id;
        let mut game = fixture.game(Some(state));
        game.set_event_clock(Some(102_000));
        let mut run = Self {
            _fixture: fixture,
            client: Client::new(game, character_at_for(CHARACTER, 0, [0.; 3])),
            id,
            accepted: Outcome::default(), loaded: Outcome::default(),
        };
        run.loaded = run.visit(npc);
        run.accept(id);
        run
    }

    fn accept(&mut self, id: u32) {
        let book = shipped();
        let npc = book.records[&id].giver_npc_id;
        let (_, actor) = book.giver(CHARACTER, npc).unwrap();
        let offers = self.client.walk(actor, Some(id)).unwrap_or_else(|e| panic!("offer {id}: {e}"));
        let shown = offers.last().unwrap();
        book.check_offer(npc, shown).unwrap();
        assert_eq!(shown.1.quest_id, id);
        self.id = id;
        self.accepted = self.send(quest_reply(id, true));
        assert_eq!(quest_status(&self.client.game, id), QuestStatus::Active);
    }

    fn send(&mut self, p: Vec<u8>) -> Outcome {
        self.client.send(p).unwrap()
    }

    fn track(&mut self) -> Outcome {
        self.send([&[47, 0, 12][..], &self.id.to_le_bytes()].concat())
    }

    fn check_pin(&self, out: &Outcome, objective_id: u32, target: &NpcSpawn) {
        use osfr_tools::quest_journal::Pin;
        let packet = Pin::encode(Some(&Pin {
            quest_id: self.id, objective_id, guid: target.actor_id, zone_id: self.client.at.zone_id,
            position: target.position[..3].try_into().unwrap(),
        }));
        assert!(out.replies.contains(&packet), "{} objective {objective_id} target {}", self.id, target.actor_id);
        assert!(!out.nearby.contains(&packet));
    }

    fn click(&mut self, guid: u64) -> Outcome {
        self.send(npc_interact(guid))
    }

    fn tick(&mut self, ms: u64) -> Outcome {
        self.client.now += ms;
        self.client.game.tick(&self.client.at, self.client.now).unwrap()
    }

    fn pose(&mut self, p: [f32; 3]) {
        self.client.at.position = p;
        self.client.now += 100;
        self.client.game.on_location(&self.client.at, self.client.now).unwrap();
    }

    fn visit(&mut self, npc: u64) -> Outcome {
        let (mut at, _) = shipped().giver(CHARACTER, npc).unwrap();
        if self.client.game.visiting_house().is_some() {
            assert!(self.send(vec![127, 0, 10, 0]).scene_zoning.is_some());
            self.client.at.zone_id = 0;
        }
        if matches!(npc, CHUG | REGINALD) {
            let lot = self.client.game.own_house_lots().into_iter()
                .find(|l| l.property_id == at.zone_id as i32).unwrap();
            let mut enter = vec![127, 0, 19, 0];
            enter.extend(lot.lot_guid.to_le_bytes());
            enter.extend([0; 5]);
            assert_eq!(self.send(enter).scene_zoning.unwrap().id, lot.property_id);
        } else {
            at.zone_id = 0;
        }
        self.client.at = at;
        self.client.now += 1_000;
        let mut load = self.client.game.initialize_world(&self.client.at, self.client.now).unwrap();
        load.replies.extend(self.client.game.update_npc_visibility(&self.client.at).unwrap());
        load
    }

    fn held(&self, id: i32) -> u32 {
        self.client.game.inventory_state().items.iter().filter(|i| i.definition_id == id)
            .map(|i| i.spendable() - i.consumed_count).sum()
    }

    fn progress(&self) -> Vec<u32> {
        counts(&self.client.game, self.id)
    }

    fn fixture(&self, model: i32) -> NpcSpawn {
        spawns(&self.loaded).find(|s| s.model_id == model)
            .unwrap_or_else(|| panic!("missing model {model} on quest {}", self.id))
    }

    fn finish(&mut self) {
        let book = shipped();
        let id = self.id;
        let record = &book.records[&id];
        let npc = book.engine.turnin_npc_id(id).unwrap();
        let (at, actor) = book.giver(CHARACTER, npc).unwrap();
        if self.client.at.zone_id != (if matches!(npc, CHUG | REGINALD) { at.zone_id } else { 0 }) {
            self.loaded = self.visit(npc);
        } else {
            self.pose(at.position);
            self.client.game.update_npc_visibility(&self.client.at).unwrap();
        }
        let before = coins(&self.client.game);
        let xp = profile_xp(&self.client.game, ADVENTURER);
        let menu = self.click(actor);
        let option = npc_quest_chain::find_menu_option(&menu, book.title(id))
            .unwrap_or_else(|| menu_option(&menu, TALK_LABEL));
        let closing = self.send(npc_select(actor, option));
        assert_eq!(npc_quest_chain::pending_turnin(&self.client.game), Some(id),
            "hand-in for {id} at {npc}: {:?}", self.progress());
        assert_eq!(npc_quest_chain::dialogue_body(&closing), record.end_text_string_id);
        let end = self.send(dialogue_choice(QUEST_CHOICE));
        let end = npc_quest_chain::end_screen_from(end, id, actor, record.end_text_string_id);
        let reward = record.reward_totals(ADVENTURER);
        assert_eq!(npc_quest_chain::end_screen_reward(&end), reward);
        assert!(self.send(quest_end_reply(id)).changed);
        assert_eq!(quest_status(&self.client.game, id), QuestStatus::Completed);
        assert_eq!(coins(&self.client.game), before + reward.0);
        assert_eq!(profile_xp(&self.client.game, ADVENTURER), xp + reward.1);
        assert_packet_changes_nothing(&mut self.client.game, &self.client.at,
            &quest_end_reply(id), self.client.now + 1, "duplicate farm hand-in");
    }
}
