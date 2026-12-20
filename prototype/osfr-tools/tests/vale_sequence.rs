#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::Replay;
use osfr_tools::encounter::director::{Catalogue, Fight, Life};

#[test]
fn only_a_living_partner_releases_a_hostile_toad_and_it_never_counts_as_a_rescue() {
    let fight = Fight::parse(
        include_bytes!("../data/content/fights/14012.json"),
        &Catalogue::default(),
        "14012.json",
    )
    .unwrap();
    for (hurt, partner, released, still_caged) in [
        ("boss", "han", "han_toad", "hannah_toad"),
        ("han", "boss", "hannah_toad", "han_toad"),
    ] {
        let mut replay = Replay::start(&fight, 2);
        let (hurt, partner) = (replay.guid(hurt), replay.guid(partner));
        let (released, still_caged) = (replay.guid(released), replay.guid(still_caged));
        assert_eq!(replay.run.life(released), Some(Life::Waiting));
        replay.run.set_health(hurt, 30);
        replay.step(100);
        assert_eq!(replay.run.life(released), Some(Life::Alive));
        assert_eq!(replay.run.life(still_caged), Some(Life::Waiting));
        replay.kill(hurt);
        replay.run.set_health(partner, 30);
        replay.step(4000);
        assert_eq!(replay.run.life(still_caged), Some(Life::Waiting));
        replay.kill(partner);
        assert!(replay.run.exit_is_open());
        assert_eq!(replay.run.life(released), Some(Life::Alive));
        assert_eq!(replay.run.goal("bonus").unwrap().1, 0);
        replay.talk(replay.guid("trap_5"));
        assert_eq!(replay.run.goal("bonus").unwrap().1, 1);
    }
}
