#[path = "support/fight_kit.rs"]
mod fight_kit;

use fight_kit::{Replay, content};
use osfr_tools::encounter::{
    brain::Act,
    director::{self, DirectorAct, Life},
};

#[test]
fn idol_first_releases_the_speaker_without_finishing_the_rescue_bonus() {
    let fight = director::load_dir(&content())
        .unwrap()
        .into_iter()
        .find(|fight| fight.id == 14037)
        .unwrap();
    for (players, rescues) in [(1, 2), (2, 0)] {
        let mut replay = Replay::start(&fight, players);
        for mound in ["budling_2", "budling_4"].into_iter().take(rescues) {
            replay.talk(replay.guid(mound));
        }
        let guard = replay.guid("evil_1");
        let ally = replay.guid("freed_floren");
        assert_eq!(replay.run.life(guard), Some(Life::Alive));
        assert_eq!(replay.run.life(ally), Some(Life::Waiting));

        replay.kill(replay.guid("boss"));
        assert_eq!(replay.run.life(guard), Some(Life::Gone));
        assert_eq!(replay.run.life(ally), Some(Life::Alive));
        assert!(replay.run.exit_is_open());
        assert_eq!(replay.run.outcome(), None);
        replay.step(3000);
        assert!(replay.acts.iter().any(|act| matches!(act,
            DirectorAct::Actor { guid, act: Act::Say(line) }
                if *guid == ally && line.text_id == Some(386219)
        )));
        let (_, done, total) = replay.run.goal("bonus").unwrap();
        assert_eq!((done, total), (rescues as u32, 4));
        replay.leave();
        assert_eq!(replay.run.outcome(), Some(true));
    }
}
