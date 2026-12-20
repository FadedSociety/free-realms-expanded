//! Exercise the server side of each duel. The card client, not the realm, plays the cards;
//! its single-player start and end records are the boundary of this test.
use super::*;
use mining_quest_chain::type8_frame;
use npc_quest_chain::{coins, counts, profile_xp};
use osfr_tools::{card_game, card_service::SinglePlayerRecord as Record};
use std::sync::LazyLock;

#[path = "../support/card_packets.rs"]
mod card_packets;

pub(super) struct Deck {
    activity: u32,
    label: u32,
    game: u32,
    owner: Option<u64>,
}

static DECKS: LazyLock<BTreeMap<u32, Deck>> = LazyLock::new(|| {
    let content = card_game::Content::load(&content_dir().join(card_game::CONTENT_FILE)).unwrap();
    let mut decks = BTreeMap::new();
    for (owner, rows) in content.npc_decks() {
        for (activity, label, game) in rows {
            let deck = Deck { activity, label, game, owner: Some(owner) };
            assert!(decks.insert(game, deck).is_none(), "ambiguous opponent for deck {game}");
        }
    }
    let practice = content.row(1049).unwrap();
    decks.insert(practice.minigame_id, Deck {
        activity: practice.id,
        label: practice.name_id,
        game: practice.minigame_id,
        owner: None,
    });
    decks
});

pub(super) fn deck(goal: &serde_json::Value) -> Option<&'static Deck> {
    DECKS.get(&(goal["minigame_id"].as_u64()? as u32))
}

#[test]
fn card_quests_settle_only_after_their_own_decks() {
    let fixture = gathering::fixture();
    fixture.copy_content(card_game::CONTENT_FILE);
    fixture.copy_content("quest_nodes.json");
    check_records(fixture, "card record", |q| {
        q.objectives.iter().any(|o| deck(o).is_some())
    });
}

#[test]
fn senari_sends_the_player_to_the_snowhill_baron() {
    let fixture = Fixture::new().with_bulk_quests();
    let catalogue = shipped();
    let id = 3040051;
    catalogue.visit_layers(&fixture, &[id], true, |game, _| {
        let (at, actor) = catalogue.giver(CHARACTER, catalogue.records[&id].giver_npc_id).unwrap();
        let mut c = Client::new(game.clone(), at);
        c.walk(actor, Some(id)).unwrap();
        assert!(c.send(quest_reply(id, true)).unwrap().changed);
        c.visit_baron(9_500_000_556);
        assert_eq!(counts(&c.game, id), [0]);
        let snow = c.visit_baron(9_000_000_020);
        assert_eq!(npc_quest_chain::pending_turnin(&c.game), Some(id));
        npc_quest_chain::release_end_screen(&mut c.game, &c.at, id, snow, 2591, c.now + 2);
        assert!(c.send(quest_end_reply(id)).unwrap().changed);
        assert_eq!(quest_status(&c.game, id), QuestStatus::Completed);
    });
}

impl Client {
    fn visit_baron(&mut self, npc: u64) -> u64 {
        let (at, actor) = shipped().giver(CHARACTER, npc).unwrap();
        self.at = at;
        let menu = self.send(npc_interact(actor)).unwrap();
        if let Some(choice) = menu.replies.iter().filter(|p| p.starts_with(&[26, 0, 9, 0]))
            .find_map(|p| npc_quest_chain::menu_option_opt(p, TALK_LABEL))
        {
            self.send(npc_select(actor, choice)).unwrap();
        }
        actor
    }

    pub(super) fn duel(&mut self, quest: u32, index: usize, deck: &Deck) {
        let before = counts(&self.game, quest);
        assert_eq!(before[index], 0);
        // Both Barons use the same four menu labels. The other location must not
        // offer this round, even when its label is identical to the wanted one.
        if matches!(quest, 3040052 | 3040057) {
            let (snow, sea) = (9_000_000_020, 9_500_000_556);
            let (right, wrong) = if quest == 3040052 { (snow, sea) } else { (sea, snow) };
            assert_eq!(deck.owner, Some(right));
            let (at, actor) = shipped().giver(CHARACTER, wrong).unwrap();
            self.at = at;
            let menu = self.send(npc_interact(actor)).unwrap();
            for packet in menu.replies.iter().filter(|p| p.starts_with(&[26, 0, 9, 0])) {
                assert!(npc_quest_chain::menu_option_opt(packet, deck.label).is_none());
            }
        }
        let packet = if let Some(npc) = deck.owner {
            let (at, actor) = shipped().giver(CHARACTER, npc).unwrap();
            self.at = at;
            let menu = self.send(npc_interact(actor)).unwrap();
            let choice = npc_quest_chain::find_menu_option(&menu, deck.label)
                .unwrap_or_else(|| panic!("quest {quest} missing deck {} at {npc}", deck.game));
            npc_select(actor, choice)
        } else {
            [&[167, 0, 1, 2][..], &deck.activity.to_le_bytes(), &[0; 4]].concat()
        };
        let opened = self.send(packet).unwrap();
        let offer = opened.replies.iter().find(|p| p.starts_with(&[39, 0, 16]))
            .unwrap_or_else(|| panic!("quest {quest} refused deck {}", deck.game));
        let run = i32::from_le_bytes(offer[3..7].try_into().unwrap());
        let ticket = self.send(type8_frame(37, run)).unwrap();
        let ticket = card_packets::ticket_in(&ticket.replies).to_string();
        let start = self.send(type8_frame(5, run)).unwrap();
        assert!(start.replies.iter().any(|p| p.starts_with(&[39, 0, 17])));
        assert_eq!(self.game.redeem_card_ticket(&ticket, "", self.now), Some(Ok(CHARACTER)));
        let practice = deck.game == 537;
        let mut record = Record {
            account: osfr_tools::card_service::account_id(CHARACTER),
            phase: Record::STARTED,
            game_type: if practice { Record::TUTORIAL } else { Record::SCENARIO },
            scenario: if practice { None } else { self.game.card_scenario() },
            result: 0,
            started: 1_793_000_000 + (self.now / 1_000) as i32,
        };
        let wallet = coins(&self.game);
        let xp = profile_xp(&self.game, card_game::CARD_DUELIST_PROFILE);
        assert!(self.game.card_single_player(CHARACTER, &record, self.now).unwrap().is_none());
        assert_eq!(counts(&self.game, quest), before);
        self.now += 65_000;
        record.phase = Record::ENDED;
        record.result = Record::WON;
        let (win, _) = self.game.card_single_player(CHARACTER, &record, self.now).unwrap().unwrap();
        assert_eq!(win.minigame_id, deck.game);
        assert!(self.game.card_single_player(CHARACTER, &record, self.now).unwrap().is_none());
        let close = self.send(type8_frame(6, run)).unwrap();
        assert!(close.replies.iter().any(|p| p.starts_with(&[39, 0, 18]) && p[15] == 1));
        self.send(type8_frame(7, run)).unwrap();
        if quest == 3040052 && index == 3 {
            self.visit_baron(9_500_000_556);
            assert_eq!(npc_quest_chain::pending_turnin(&self.game), None);
        }
        let mut expected = before;
        expected[index] = 1;
        assert_eq!(counts(&self.game, quest), expected, "quest {quest}, deck {}", deck.game);
        assert_eq!(coins(&self.game) - wallet, if practice { 0 } else { 25 });
        if practice {
            assert_eq!(profile_xp(&self.game, card_game::CARD_DUELIST_PROFILE), xp);
            assert!(self.game.earned_cards().is_empty());
        }
        println!("quest {quest}: settled card row {} game {}", deck.activity, deck.game);
    }
}
