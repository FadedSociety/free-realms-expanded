#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{Replay, content};
use osfr_tools::encounter::{
    brain::Act,
    director::{Catalogue, DirectorAct, Fight, Signal},
};

#[test]
fn spirit_calls_repeat_without_reentry_but_stop_when_the_elder_falls() {
    let file = std::fs::read(content().join("fights/14023.json")).unwrap();
    let fight = Fight::parse(&file, &Catalogue::default(), "14023.json").unwrap();
    let mut run = Replay::start(&fight, 1);
    run.kill(run.guid("first"));

    // OawnLys6j-o: the second and final Elder each call again during the same approach.
    for (place, first_window) in [("middle", 13_000), ("boss", 21_000)] {
        let elder = run.guid(place);
        let calls = |batch: &[DirectorAct]| {
            batch.iter().any(|action| matches!(action,
                DirectorAct::Actor { guid, act: Act::Say(line) }
                    if *guid == elder && line.text_id == Some(419738)))
        };
        run.fact(Signal::Reached { place: place.into() });
        assert!(calls(&run.step(first_window)), "missing initial call at {place}");
        assert!(calls(&run.step(15_000)), "no repeat while still at {place}");
        run.kill(elder);
        assert!(!calls(&run.step(20_000)), "stale call after {place} defeat");
    }
}
