//! Rank-15 job lessons using the shipped weapons, ability bars, fights, and NPC journal.
use super::{npc_quest_chain::*, quest_loadout};
use osfr_tools::{
    character_store::CharacterState,
    game_rules::{GameRuleSet, MembershipState, RulePolicy},
    gameplay::{Gameplay, GameplayState, Outcome},
    item_bar::use_wire::{Target, encode_client_request_start_ability},
};

pub fn training_fixture(profile: i32) -> (Fixture, GameplayState) {
    let fixture = Fixture::new().with_bulk_quests();
    copy_tree(&content_dir().join("fights"), &fixture.path().join("fights"));
    for name in ["opening-abilities.json", "job_abilities.json", "enemies.json", "instance_pacing.json",
                 "behaviours.json", "attacks.json", "entrances.json", "quest_nodes.json",
                 "weapon_kits.json", "status_effects.json", "combat_wire.json"] {
        fixture.copy_content(name);
    }
    std::fs::copy(
        content_dir().with_file_name("release").join("job_xp_curve.json"),
        fixture.path().join("job_xp_curve.json"),
    ).unwrap();
    let mut state = fixture.game(None).state();
    seed_active_profile(&mut state, profile, &[]);
    quest_loadout::equip_weapon(&mut state, profile);
    let curves = osfr_tools::profiles::load_curves(fixture.path()).unwrap();
    state.profiles.as_mut().unwrap().experience.insert(profile, curves[&profile].xp_for(15));
    (fixture, state)
}

pub fn member(fixture: &Fixture, state: GameplayState) -> Gameplay {
    let mut game = fixture.game(Some(state));
    game.set_game_rules(GameRuleSet::new(MembershipState::new(true, None), RulePolicy::default()));
    game
}

pub fn cast(game: &mut Gameplay, at: &CharacterState, slot: i32, target: u64, now: u64) -> Outcome {
    send(game, at, &encode_client_request_start_ability(1, slot, Target::Guid(target)), now)
}
