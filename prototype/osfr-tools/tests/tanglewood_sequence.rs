#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::Replay;
use osfr_tools::encounter::director::{Catalogue, Fight, Signal};

#[test]
fn scouting_the_battlements_does_not_spend_the_hill_ambush() {
    let fight = Fight::parse(
        include_bytes!("../data/content/fights/14039.json"),
        &Catalogue::default(),
        "14039.json",
    )
    .unwrap();
    let mut run = Replay::start(&fight, 1);
    let reach = |place: &str| Signal::Reached { place: place.into() };
    run.fact(reach("nest_1"));
    run.talk(run.guid("lookout_3"));
    assert_eq!(run.run.goal("bonus").unwrap().1, 1);
    assert_eq!(run.run.alive("brood"), 0);
    run.fact(reach("left:nest_1"));

    run.talk(run.guid("commander"));
    for guard in run.living("training").into_iter().take(7) {
        run.kill(guard);
    }
    run.talk(run.guid("return_commander"));
    run.talk(run.guid("chef"));
    run.clear("escaped");
    run.talk(run.guid("return_chef"));
    run.step(5_000);

    // Breaking a nest from range must not release its pack or silence the next nest.
    run.kill(run.guid("nest_2"));
    run.fact(reach("nest_2"));
    assert_eq!(run.run.alive("brood"), 0);
    run.fact(reach("nest_1"));
    let local = run.living("nest_1_brood");
    assert!(!local.is_empty());
    assert_eq!(run.living("brood"), local);
    run.clear("brood");
    run.fact(reach("left:nest_1"));
    run.fact(reach("nest_1"));
    assert_eq!(run.run.alive("brood"), 0);

    run.fact(reach("anvil"));
    assert_eq!(run.run.alive("actor:brix"), 1, "the infestation is not an extra trial");
}
