//! Western Shores: the chest is already open when the player reaches it.
//! Its receipt is independent of both the defeat counter and reporting to Kai.
use super::*;
use crate::quest_engine::QuestStatus;
use crate::rewards::{GrantFailure, ItemGrant, RewardGrant, apply_grant};

pub(super) const CHEST: u64 = 100_003_100_049;
pub(super) const POSITION: [f32; 3] = [-514., -47.705, -1520.];
const QUEST: u32 = 3_000_097;
const CANNOT: &str = "You cannot open that treasure right now.";
const FULL: &str = "Your bag is full. Make room before opening the treasure.";

// (R) Equal weights in the supplement's G442832–37 order. A refused click or
// reconnect cannot reroll the prize. Membership and job restrict equip, not loot.
fn riptide(player: u64) -> i32 {
    911_330 + (crate::hash::mix64(player ^ CHEST) % 6) as i32
}

fn receipt(player: u64, gender: i32) -> RewardGrant {
    let weapon = riptide(player);
    // (R) The timer covers the Hedge suffix; the visible line width fits Wizard
    // Slacks best. Use the corresponding Skirt for girls, not the later cap.
    let wand = [3084, if gender == 1 { 76399 } else { 76400 }, 36931, 36880, 911336];
    // Keep the four filmed receipts together, in display order. (R) The two
    // wiki-only weapons (Nekark rev 50128) substitute on the no-leggings rolls.
    let (coins, items): (u32, &[i32]) = match weapon {
        911330 => (14, &[3023, 75864, 36906, 36875, 911337]), // ymwOsqW0sTw 178–180
        911335 => (12, &wand), // ulQgc4FLiYI 162–164
        911332 | 911333 => (4, &[3013, 76405, 36356, 36346]), // t0W7EPnbrWU 104–106 (R) soft digit
        _ => (10, &[3023, 76222, 36366, 36875]), // XmXY75RsaBw 98–100
    };
    let mut grant = crate::progression_extras::empty_grant();
    grant.display.source_guid = CHEST;
    grant.display.player_guid = player;
    grant.coins = coins;
    grant.items = items.iter().copied().chain([weapon]).enumerate()
        .map(|(i, definition_id)| ItemGrant { definition_id, count: if i == 0 { 3 } else { 1 } })
        .collect();
    grant
}

impl Gameplay {
    pub(super) fn claim_nekark_treasure(&mut self, character: &CharacterState) -> io::Result<Outcome> {
        // (R) Five metres from the fixed chest, including depth. Never use the
        // clicker's target packet as evidence of proximity or participation.
        let distance_sq: f32 = POSITION.into_iter().zip(character.position)
            .map(|(a, b)| (a - b).powi(2)).sum();
        if character.zone_id != 0 || !(0.0..=25.0).contains(&distance_sq)
            || !self.npc_quests.as_ref().is_some_and(|quests| {
                quests.state().character_id == character.guid && quests.progress(QUEST).is_some_and(|p| {
                    matches!(p.status, QuestStatus::Active | QuestStatus::Completed)
                        && p.counts.first() == Some(&1)
                })
            })
        {
            return Ok(Outcome::default());
        }
        let refuse = |packet| Ok(Outcome { replies: vec![packet], ..Outcome::default() });
        if self.activity_busy() {
            return refuse(chat::system("Finish the active activity before opening the treasure."));
        }
        // t0W7EPnbrWU 106–116: yellow G715, prompt remains. (R) Lifetime per character.
        if self.progression_extras.has_world_claim(CHEST) {
            return refuse(chat::notice(715, 3));
        }
        if !matches!(self.gender, 1 | 2) {
            return refuse(chat::system(CANNOT));
        }

        let grant = receipt(character.guid, self.gender);
        let rewards = self.reward_snapshot().with_gender(self.gender);
        let (next, replies) = match apply_grant(&rewards, &grant, "nekark-treasure") {
            Ok(result) => result,
            Err(GrantFailure::BagFull) => return refuse(chat::system(FULL)),
            Err(_) => return refuse(chat::system(CANNOT)),
        };
        let before = self.inventory.state();
        let bag = next.inventory.state();
        let mut staged = self.clone();
        if !staged.progression_extras.record_world_claim(CHEST) {
            return refuse(chat::system(CANNOT));
        }
        let mut out = Outcome { replies, ..Outcome::default() };
        // apply_grant sends the coin toast. Inventory grants only grow stacks
        // in place or append them; identify the actual changed instance for
        // each item toast. Never commit a partial, gender-filtered receipt.
        for award in &grant.items {
            let Some((_, stack)) = bag.items.iter().enumerate().find(|(i, item)| {
                item.definition_id == award.definition_id
                    && item.count.checked_sub(before.items.get(*i).map_or(0, |old| old.count)) == Some(award.count)
            }) else {
                return refuse(chat::system(CANNOT));
            };
            out.granted_items.push((stack.id, award.count));
            out.replies.push(mystery_chest::item_toast(
                CHEST, character.guid, stack.id, stack.definition_id, award.count, stack.tint,
                next.inventory.presentation(stack.definition_id)?,
            )?);
        }
        staged.adopt_reward_state(next, &mut out)?;
        // (R) XmXY75RsaBw 98: large gold burst, no lid transition or despawn.
        out.replies.push(crate::abilities::effect_packets::encode_play_composite_effect(
            CHEST, 5597, POSITION,
        ));
        *self = staged;
        Ok(out)
    }
}

// ulQgc4FLiYI 90–96, 150–164: the cleansed Orchid stays ashore, while
// Nekark's open chest appears out at the kelp during the collapse. Both
// are personal story props, not combat targets or public key chests.
const ORCHID: u64 = 100_003_100_050;
const SHORE: [f32; 3] = [-529., -46.90, -1496.];

#[derive(Clone, Default)]
pub(super) struct Shore {
    orchid: bool,
    chest: bool,
    greeted: bool,
    farewell: bool,
    leave_at: Option<u64>,
}

impl Shore {
    pub(super) fn won(&mut self) { self.farewell = true; }

    // In the original client 15/4 substitutes [*target*], not the [*player*]
    // in G5101855. Use an actor's literal Say so the farewell names this victor.
    fn farewell(player: &str) -> Vec<u8> {
        use crate::social_chat::{ChatChannel, NameData, PacketChat, encode_packet_chat};
        let words = crate::world_text::locale_text(5_101_855).unwrap_or_else(||
            "Good job [*player*]! If Nekark ever returns, so will I.".into());
        let name = crate::world_text::locale_text(5_101_599)
            .unwrap_or_else(|| "Orchid Eventide".into());
        encode_packet_chat(&PacketChat {
            channel: ChatChannel::Say,
            sender_guid: ORCHID,
            sender_name: NameData::new(name, ""),
            target_guid: 0,
            target_name: NameData::default(),
            message: words.replace("[*player*]", player),
            position: [SHORE[0], SHORE[1], SHORE[2], 1.],
            guild_guid: 0,
            language: 0,
            area_id: None,
        }).unwrap_or_else(|_| chat::string_say(ORCHID, 5_101_855))
    }

    fn spawn(chest: bool) -> Vec<u8> {
        let [x, y, z] = if chest { POSITION } else { SHORE };
        let pose = if chest { 1301 } else { 1 };
        let spawn = crate::startup_world::NpcSpawn {
            actor_id: if chest { CHEST } else { ORCHID },
            name_string_id: if chest { 5_101_726 } else { 5_101_599 },
            model_id: if chest { 151 } else { 4447 },
            texture_alias: if chest { "Default2" } else { "eventide" }.into(),
            scale: if chest { 1.5 } else { 1. },
            position: [x, y, z, 1.],
            rotation: if chest { [0., 0., 1., 0.] } else { [1., 0., 0., 0.] },
            animation_id: pose, stand_animation_id: pose, hide_nameplate: 0,
            is_interactable: u8::from(chest), interact_range: if chest { 5 } else { 0 },
            disposition: 1,
            ..crate::world::content_spawn_template()
        };
        crate::world::unframe_tunnel(&crate::startup_world::build_add_npc(&spawn))
            .expect("AddNpc builder produces a framed tunnel")
    }
}

impl Gameplay {
    pub(super) fn tick_nekark_shore(&mut self, who: &CharacterState, now: u64, out: &mut Outcome) {
        let progress = self.npc_quests.as_ref().and_then(|q| q.progress(QUEST));
        let scene = &mut self.nekark_shore;
        if progress.is_none() && !scene.orchid && !scene.chest { return; }
        let nearby = who.zone_id == 0 && flat_distance(who.position, POSITION) < 100.;
        let fighting = progress.is_some_and(|p| p.field_active(QUEST));
        let won = progress.is_some_and(|p| matches!(p.status, QuestStatus::Active | QuestStatus::Completed)
            && p.counts.first() == Some(&1));
        // A returning victor may still collect a missed reward. The used
        // chest stays in this view so repeated clicks can show G715.
        let chest = nearby && won && (scene.chest || !self.progression_extras.has_world_claim(CHEST));
        if scene.chest != chest {
            scene.chest = chest;
            out.replies.push(if chest { Shore::spawn(true) } else { crate::encounter::SharedFieldState::removal(CHEST) });
        }
        let orchid = nearby && (fighting || won && (scene.farewell || scene.leave_at.is_some_and(|t| now < t)));
        if scene.orchid != orchid {
            scene.orchid = orchid;
            out.replies.push(if orchid { Shore::spawn(false) } else { crate::encounter::SharedFieldState::removal(ORCHID) });
        }
        if scene.farewell {
            scene.farewell = false;
            if orchid {
                out.replies.push(Shore::farewell(&self.character_name));
                scene.leave_at = Some(now.saturating_add(8_000)); // (R) U152–160
            }
        } else if fighting && orchid && !scene.greeted && flat_distance(who.position, SHORE) <= 6. {
            scene.greeted = true;
            out.replies.push(chat::string_say(ORCHID, 5_101_853));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encounter::SharedFieldAction;
    use crate::inventory::MAX_ITEMS;

    fn release() -> PathBuf {
        crate::content::bundled_content().with_file_name("release")
    }

    fn bind(game: &mut Gameplay, player: u64, status: QuestStatus, counts: [u32; 2]) -> CharacterState {
        let mut who = CharacterState {
            guid: player, zone_id: 0, position: POSITION, rotation: [0., 0., 1.],
        };
        game.saved_npc_quests = Some(serde_json::from_value(serde_json::json!({
            "version": 1, "character_id": player, "auto_switch_selected": false,
            "quests": {"3000097": {"status": status, "counts": counts}}
        })).unwrap());
        game.bind_npc_quest_catalogue(&crate::content::bundled_content(), player).unwrap();
        game.gender = 1;
        game.game_rules.membership = crate::game_rules::MembershipState::new(false, None);
        who.position[0] += 3.;
        who.position[2] += 4.;
        who
    }

    fn click(game: &mut Gameplay, who: &CharacterState, now: u64) -> Outcome {
        let request = SharedFieldAction::Interact { target: CHEST, flag: 0 }.request();
        game.handle_in_world(&request, who, now).unwrap()
    }

    #[test]
    fn filmed_receipts_pay_in_order_and_include_the_two_wiki_weapon_alternatives() {
        let mut base = Gameplay::load_session(&release(), None).unwrap();
        // Exercise both a merged potion stack and a second, independently placeable toy.
        base.inventory.grant(0, 3023, 1).unwrap();
        base.inventory.grant(0, 36875, 1).unwrap();
        // Global.Text names on the receipts, not inventory IDs or the draw buckets.
        for (weapon, gender, coins, names) in [
            (911334, 1, 10, &[422907, 133230, 30897, 148395, 442836][..]),
            (911335, 1, 12, &[422913, 133407, 148451, 148400, 442537, 442837]),
            (911335, 2, 12, &[422913, 133408, 148451, 148400, 442537, 442837]),
            (911332, 2, 4, &[36527, 133413, 30857, 30817, 442834]),
            (911330, 2, 14, &[422907, 132872, 148426, 148395, 442544, 442832]),
            (911331, 1, 10, &[422907, 133230, 30897, 148395, 442833]),
            (911333, 2, 4, &[36527, 133413, 30857, 30817, 442835]),
        ] {
            let player = (7..1000).find(|&id| riptide(id) == weapon).unwrap();
            let mut game = base.clone();
            let who = bind(&mut game, player, QuestStatus::Active, [1, 0]);
            game.gender = gender;
            let before = game.inventory_state().clone();
            let paid = click(&mut game, &who, 100);
            let after = game.inventory_state();
            assert!(paid.changed);
            assert_eq!(after.coins, before.coins + coins);
            assert_eq!(after.equipment, before.equipment);
            assert_eq!(game.npc_quests.as_ref().unwrap().progress(QUEST).unwrap().counts, [1, 0]);
            let mut toasts = paid.replies.iter().filter(|p| p.starts_with(&[50, 0, 1, 1]));
            assert_eq!(le::u32(toasts.next().unwrap(), 4), Some(coins));
            for (i, &name) in names.iter().enumerate() {
                let p = toasts.next().unwrap();
                assert_eq!((le::u64(p, 40), le::u64(p, 48)), (Some(CHEST), Some(player)));
                assert_eq!(le::i32(p, 60), Some(name));
                let amount = if i == 0 { 3 } else { 1 };
                assert_eq!(le::u32(p, 85), Some(amount));
                let id = le::i32(p, 106).unwrap();
                let stack = after.items.iter().find(|s| s.id == id).unwrap();
                assert_eq!(le::i32(p, 89), Some(stack.definition_id));
                let held = before.items.iter().find(|s| s.id == id).map_or(0, |s| s.count);
                assert_eq!(stack.count, held + amount);
                if stack.definition_id == 36875 { assert_eq!(held, 0); }
            }
            assert!(toasts.next().is_none());
            assert!(paid.replies.iter().any(|p| p.starts_with(&[35, 0, 16, 0])
                && le::u64(p, 4) == Some(CHEST) && le::i32(p, 20) == Some(5597)));
            assert!(!paid.replies.iter().any(|p| {
                (p.starts_with(&[35, 0, 3, 0]) && le::u64(p, 6) == Some(CHEST))
                    || (p.starts_with(&[35, 0, 8, 0]) && le::u64(p, 4) == Some(CHEST))
            }));
        }
    }

    #[test]
    fn first_claim_after_reporting_survives_reload_and_repeats_only_warn() {
        let mut game = Gameplay::load_session(&release(), None).unwrap();
        let who = bind(&mut game, 73, QuestStatus::Completed, [1, 1]);
        let unpaid = game.inventory_state().coins;
        click(&mut game, &who, 100);
        assert!(game.inventory_state().coins > unpaid);
        let paid = game.state();
        let saved = serde_json::to_vec(&paid).unwrap();
        let mut again = Gameplay::load_session(&release(), Some(serde_json::from_slice(&saved).unwrap())).unwrap();
        again.bind_npc_quest_catalogue(&crate::content::bundled_content(), who.guid).unwrap();
        again.gender = 1;
        for session in [&mut game, &mut again] {
            let retry = click(session, &who, 86_400_100);
            assert!(!retry.changed);
            assert!(retry.replies.iter().any(|p| p.starts_with(&[103, 0])
                && le::i32(p, 2) == Some(715) && le::i32(p, 10) == Some(3)));
            assert!(!retry.replies.iter().any(|p| p.starts_with(&[50, 0, 1]) || p.starts_with(&[35, 0, 16, 0])));
            assert_eq!(session.inventory_state(), &paid.inventory);
        }
    }

    #[test]
    fn only_the_local_victor_outside_an_activity_can_claim() {
        let base = Gameplay::load_session(&release(), None).unwrap();
        let denied = |game: &mut Gameplay, who: &CharacterState| {
            let before = game.inventory_state().clone();
            let out = game.claim_nekark_treasure(who).unwrap();
            assert!(!out.changed && out.granted_items.is_empty());
            assert_eq!(game.inventory_state(), &before);
            assert!(!game.progression_extras.has_world_claim(CHEST));
        };
        for (status, counts) in [(QuestStatus::Active, [0, 0]), (QuestStatus::Abandoned, [1, 0])] {
            let mut game = base.clone();
            let who = bind(&mut game, 89, status, counts);
            denied(&mut game, &who);
        }
        let mut game = base.clone();
        let who = bind(&mut game, 89, QuestStatus::Active, [1, 0]);
        let mut visitor = base;
        visitor.gender = 1;
        denied(&mut visitor, &who);
        denied(&mut game, &CharacterState { guid: 90, ..who.clone() });
        denied(&mut game, &CharacterState { zone_id: 1, ..who.clone() });
        let mut far = who.clone();
        far.position[1] += 1.;
        denied(&mut game, &far);
        far.position[1] = f32::NAN;
        denied(&mut game, &far);
        game.gender = 0;
        denied(&mut game, &who);
        game.gender = 1;
        let spots = crate::fishing_service::FishingSpots::load(&crate::content::bundled_content()).unwrap().unwrap();
        let rewards = game.reward_snapshot();
        game.fishing.enter(&spots, 9_000_000_181, who.guid, 0, who.position, false, 1, rewards).unwrap();
        denied(&mut game, &who);
    }

    #[test]
    fn bag_wallet_and_receipt_failures_leave_the_entire_bundle_claimable() {
        let mut game = Gameplay::load_session(&release(), None).unwrap();
        let who = bind(&mut game, 101, QuestStatus::Active, [1, 0]);
        let refused = |g: &mut Gameplay| {
            let before = g.state();
            let out = g.claim_nekark_treasure(&who).unwrap();
            assert!(!out.changed && out.granted_items.is_empty());
            assert!(out.replies.iter().all(|p| p.starts_with(&[15, 0, 3, 0])));
            assert_eq!(g.state(), before);
        };
        let mut rich = game.clone();
        let room = i32::MAX as u32 - rich.inventory_state().coins;
        rich.inventory.grant_coins(room).unwrap();
        refused(&mut rich);
        let mut recorded = game.clone();
        for guid in 1..=10_000 {
            if !recorded.progression_extras.record_world_claim(guid) { break; }
        }
        refused(&mut recorded);
        // One free record: the first stack can fit, but the whole receipt cannot.
        game.inventory.fill_to(MAX_ITEMS - 1, 76624);
        refused(&mut game);
        let grant = receipt(who.guid, game.gender);
        game.inventory.consume_definition(76624, grant.items.len() as u32 - 1).unwrap();
        let before = game.inventory_state().clone();
        let paid = click(&mut game, &who, 200);
        assert!(paid.changed && game.progression_extras.has_world_claim(CHEST));
        let after = game.inventory_state();
        assert_eq!(after.coins, before.coins + grant.coins);
        // The NPC path consumes the transient grant list during pet settlement.
        // Check that the retry actually put every item in the player's bag.
        for award in grant.items {
            let held = |bag: &crate::inventory::InventoryState| bag.items.iter()
                .filter(|row| row.definition_id == award.definition_id)
                .map(|row| row.count).sum::<u32>();
            assert_eq!(held(after), held(&before) + award.count);
        }
    }
}
