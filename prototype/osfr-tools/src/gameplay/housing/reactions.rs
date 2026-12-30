//! Click reactions on the placed actor, never a second spawn. Slot IDs come from
//! AnimationTypes.xml and the individual model ADRs, not the clip filenames.
//! The mapping from clicks to those slots is reconstructed (R). Only held poses,
//! lights and the lot-wide head setting are replayed, never a past one-shot.

use crate::{
    abilities::effect_packets::{
        encode_add_composite_effect, encode_play_composite_effect, encode_remove_composite_effect,
    },
    consumable_effects::{encode_remove_temporary_appearance, encode_temporary_appearance},
    encounter::animation,
    housing::LotSnapshot,
    housing_service::{FixtureConfig, fixture_actor_guid},
};
use std::collections::{BTreeMap, VecDeque};

const STAND: i32 = 1;
const SHOT: i32 = 2001; // amb_oneshot_01; the subsequent one-shots are consecutive.
const LOOP_1: i32 = 2100;
const LOOP_2: i32 = 2110;
const YETI: i32 = 2713;
const FINALE: i32 = 3077;
const NORMAL: i32 = 10;

#[derive(Clone, Copy, Debug)]
enum Switch {
    Door(Option<i32>),
    Attached(i32),
    Torch,
    Appliance,
    Train,
    Balloons,
}

enum Action {
    Toggle(Switch),
    Shots(i32),
    Head(i32),
    Yeti,
    Fireworks,
}

fn action(item: i32) -> Option<Action> {
    use Action::*;
    Some(match item {
        // Models.txt: the two open variants have their own .cdt but the same
        // four slots. There is no corresponding snowflake appearance to swap.
        36339..=36343 => Toggle(Switch::Door(Some(4090))),
        36344..=36348 => Toggle(Switch::Door(Some(4087))),
        911154 | 911155 => Toggle(Switch::Door(None)),
        2763 | 15596 | 15610 | 16195 | 16910 | 36142 | 36143 | 36168 | 36169 | 36190
        | 36196 | 36197 | 36206 | 36207 => Toggle(Switch::Attached(16343)),
        16912 | 36200 => Toggle(Switch::Torch),
        // ActorCompositeEffectDefinitions: X_gold_pirate-map-{painting,rug}_loop.
        3017 | 3055 => Toggle(Switch::Attached(16497)),
        3019 => Toggle(Switch::Attached(16499)),
        15600 | 15605 | 36161 | 36177 => Toggle(Switch::Appliance),
        1179 | 16893 => Toggle(Switch::Train),
        911021..=911024 => Toggle(Switch::Balloons),
        16904 | 36108 => Head(32),
        2706 | 16894 => Head(4),
        YETI => Yeti,
        FINALE => Fireworks,
        911273 => Shots(1), // souvenir piñata: candy_explosion, never a daily gift
        2710 => Shots(2), // rocket: blastoff, reset
        225 | 911072 => Shots(3), // snowman: startle, hat, robot; gingerbread chimney
        2711 | 16885 => Shots(5), // stone head: yawn, burp, raspberry, laugh, sneeze
        // Pirate cannon and ship bed; roasting spits, grill, blender, stove,
        // sink, toilet, hydrant, jug lamp, jack-in-the-box and gumball machine.
        // The assembled pool .agr includes the same flush actor as its lid.
        2737 | 3018 | 9046 | 14305..=14307 | 15613 | 16848 | 16905 | 16908 | 16909 | 18096
        | 18121 | 18131 | 18136 | 36109 | 36149 | 36153 | 36195 | 36201 | 36205 => Shots(1),
        // Coffin, gravestones, pumpkins, mausoleums, clock, painting, inflatables.
        10472 | 16838 | 16839 | 17753 | 17755 | 18128 | 18132 | 18133 | 22941 | 22943
        | 78582 | 78583 => Shots(1),
        // Both Valentine armoires bind amb_oneshot_01 despite the _02 filename.
        911029 | 911037 | 911073..=911080 => Shots(1),
        _ => return None,
    })
}

pub(super) fn handles(item: i32) -> bool {
    action(item).is_some()
}

impl Switch {
    fn apply(self, actor: u64, on: bool, transition: bool, out: &mut Vec<Vec<u8>>) {
        let base = match self {
            Self::Door(model) => {
                if let Some(open) = model {
                    out.push(if on {
                        encode_temporary_appearance(open, actor)
                    } else {
                        encode_remove_temporary_appearance(actor)
                    });
                }
                if transition {
                    out.push(animation(actor, if on { SHOT } else { SHOT + 1 }, false));
                }
                if on { LOOP_1 } else { LOOP_2 }
            }
            Self::Attached(effect) => {
                const TAG: i32 = 0x4853_4701;
                out.push(if on {
                    encode_add_composite_effect(actor, TAG, effect, actor)
                } else {
                    encode_remove_composite_effect(actor, TAG)
                });
                // Maps have no animation slots. Lamps also switch pose (R: white light).
                if effect != 16343 { return; }
                if on { LOOP_1 } else { STAND }
            }
            // hsg_tiki_torch_01 owns its flame; don't attach the lamps' white light.
            Self::Torch => if on { LOOP_1 } else { STAND },
            // hsg_microwave_01 and hsg_refrigerator_01 bind open/close to
            // loc_stroll and loc_walk, not the usual furniture one-shots.
            Self::Appliance => if on { 5 } else { 2 },
            Self::Train => if on { LOOP_1 } else { LOOP_2 },
            // In all four birthday ADRs loc_stand maps to the first loop.
            Self::Balloons => if on { LOOP_2 } else { LOOP_1 },
        };
        out.push(animation(actor, base, true));
    }
}

// 00aca5d0 case 0x32 -> 00abb050 -> 00ab96e0: one size word in tenths,
// animated CuteMode:SetSize. ScriptsBase.lua Big/Small toggle 3.2/0.4 back to 1.
fn head_size(tenths: i32) -> Vec<u8> {
    let mut packet = Vec::with_capacity(8);
    packet.extend(super::FAMILY);
    packet.extend(50_u16.to_le_bytes());
    packet.extend(tenths.to_le_bytes());
    packet
}

#[derive(Clone, Copy, Debug)]
enum State {
    On(Switch),
    Next(i32),
    Preview(usize, i32),
    Fallen,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Reactions {
    actors: BTreeMap<u64, State>,
    head: Option<(u64, i32)>,
    // Only while a chain is moving: retain eligible domino poses, not the lot.
    targets: Vec<Domino>,
    fronts: VecDeque<(u64, Domino)>,
}

impl Reactions {
    pub(super) fn preview_crop(&mut self, actor: u64, models: [i32; 6]) -> Vec<u8> {
        let stage = match self.actors.get(&actor) {
            Some(State::Preview(index, _)) => (index + 1) % models.len(),
            _ => 1,
        };
        self.actors.insert(actor, State::Preview(stage, models[stage]));
        encode_temporary_appearance(models[stage], actor)
    }

    pub(super) fn click(
        &mut self,
        actor: u64,
        item: i32,
        position: [f32; 3],
        now_ms: u64,
        lot: &LotSnapshot,
        config: &FixtureConfig,
    ) -> Option<(Vec<Vec<u8>>, bool)> {
        let action = action(item)?;
        let lot_wide = matches!(action, Action::Toggle(_) | Action::Head(_) | Action::Yeti);
        let mut out = Vec::new();
        match action {
            Action::Toggle(switch) => {
                let on = self.actors.remove(&actor).is_none();
                if on {
                    self.actors.insert(actor, State::On(switch));
                }
                switch.apply(actor, on, true, &mut out);
            }
            Action::Shots(count) => {
                // (R) Cycle the supported reactions per actor. A reset on one
                // rocket cannot consume a different rocket's first launch.
                let slot = match self.actors.get(&actor) {
                    Some(State::Next(slot)) => *slot,
                    _ => SHOT,
                };
                if slot + 1 < SHOT + count {
                    self.actors.insert(actor, State::Next(slot + 1));
                } else if count > 1 {
                    self.actors.remove(&actor);
                }
                out.push(animation(actor, slot, false));
            }
            Action::Head(size) => {
                let off = self.head.is_some_and(|(_, current)| current == size);
                self.head = (!off).then_some((actor, size));
                out.push(animation(actor, SHOT, false));
                out.push(head_size(if off { NORMAL } else { size }));
            }
            Action::Yeti => {
                if matches!(self.actors.get(&actor), Some(State::Fallen)) {
                    // (R) A second click stands this one up, not the whole lot.
                    let _ = self.forget(actor);
                    out.push(animation(actor, 1403, false)); // com_get_up
                    out.push(animation(actor, STAND, true));
                } else {
                    let definition = |id| {
                        config.row_for_item_definition(id).ok().map(|r| r.fixture_definition_id)
                    };
                    let yeti = definition(YETI)?;
                    let finale = definition(FINALE);
                    let pieces = lot.fixtures.iter().filter_map(|piece| {
                        let id = piece.fixture_definition_id;
                        if piece.house_guid != lot.lot_guid || (id != yeti && Some(id) != finale) {
                            return None;
                        }
                        let actor = fixture_actor_guid(piece.fixture_guid);
                        let [x, y, z, _] = piece.transform.tilt;
                        Some(Domino {
                            actor,
                            position: piece.transform.position,
                            facing: [x, y, z],
                            scale: piece.transform.scale,
                            finale: id != yeti,
                        })
                    });
                    let start = pieces.clone().find(|d| d.actor == actor && !d.finale)?;
                    self.targets.clear();
                    self.targets.extend(
                        pieces.filter(|d| d.actor != actor && !self.actors.contains_key(&d.actor)),
                    );
                    self.fall(start, now_ms, &mut out);
                }
            }
            Action::Fireworks => out.push(fireworks(actor, position)),
        }
        Some((out, lot_wide))
    }

    fn fall(&mut self, piece: Domino, now_ms: u64, out: &mut Vec<Vec<u8>>) {
        self.actors.insert(piece.actor, State::Fallen);
        // sasquatch_boss.adr: com_death_01 followed by com_death_static_01.
        out.push(animation(piece.actor, 1151, false));
        out.push(animation(piece.actor, 1152, true));
        if !self.targets.is_empty() {
            self.fronts.push_back((now_ms.saturating_add(350), piece));
        }
    }

    pub(super) fn due(&self, now_ms: u64) -> bool {
        self.fronts.front().is_some_and(|(at, _)| *at <= now_ms)
    }

    pub(super) fn tick(&mut self, now_ms: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while self.due(now_ms) {
            let Some((_, source)) = self.fronts.pop_front() else { break };
            let mut i = 0;
            while i < self.targets.len() {
                if !source.reaches(self.targets[i].position) {
                    i += 1;
                    continue;
                }
                // Consume before propagation: two branches meeting, or a ring
                // of yetis facing one another, can never hit the same actor twice.
                let target = self.targets.swap_remove(i);
                if target.finale {
                    out.push(fireworks(target.actor, target.position));
                } else {
                    self.fall(target, now_ms, &mut out);
                }
            }
        }
        if self.fronts.is_empty() {
            self.targets.clear();
        }
        out
    }

    pub(super) fn replay(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for (&actor, state) in &self.actors {
            match state {
                State::On(switch) => switch.apply(actor, true, false, &mut out),
                State::Fallen => out.push(animation(actor, 1152, true)),
                State::Preview(_, model) => out.push(encode_temporary_appearance(*model, actor)),
                State::Next(_) => {}
            }
        }
        if let Some((_, size)) = self.head {
            out.push(head_size(size));
        }
        out
    }

    // A move invalidates a wave's captured pose, not a held switch or fall.
    pub(super) fn invalidate_wave(&mut self, actor: u64) -> bool {
        let before = self.fronts.len() + self.targets.len();
        self.fronts.retain(|(_, d)| d.actor != actor);
        if self.fronts.is_empty() {
            self.targets.clear();
        } else {
            self.targets.retain(|d| d.actor != actor);
        }
        before != self.fronts.len() + self.targets.len()
    }

    pub(super) fn forget(&mut self, actor: u64) -> (bool, Option<Vec<u8>>) {
        let removed = self.actors.remove(&actor).is_some();
        let interrupted = self.invalidate_wave(actor);
        if self.head.is_some_and(|(source, _)| source == actor) {
            self.head = None;
            return (true, Some(head_size(NORMAL)));
        }
        (removed || interrupted, None)
    }

    pub(super) fn exit(&self) -> Option<Vec<u8>> {
        self.head.map(|_| head_size(NORMAL))
    }
}

#[derive(Clone, Copy, Debug)]
struct Domino {
    actor: u64,
    position: [f32; 3],
    facing: [f32; 3],
    scale: f32,
    finale: bool,
}

impl Domino {
    // Locale 5122, 9186–87: nearby dominos in a frontal area. (R) A 90 degree
    // cone, 2.5 units at normal scale, propagating once per 350 ms fall.
    fn reaches(self, target: [f32; 3]) -> bool {
        let [x, y, z] = self.position;
        let [dx, dy, dz] = [target[0] - x, target[1] - y, target[2] - z];
        let distance_sq = dx * dx + dy * dy + dz * dz;
        let [fx, fy, fz] = self.facing;
        let forward = dx * fx + dy * fy + dz * fz;
        forward > 0.0 && distance_sq <= (2.5 * self.scale).powi(2) && 2.0 * forward * forward >= distance_sq
    }
}

fn fireworks(actor: u64, position: [f32; 3]) -> Vec<u8> {
    // Locale 5129 calls for fireworks. The block itself has no animation;
    // (R) PFX_fireworks_multi_celebration-large, not a loop or an item grant.
    encode_play_composite_effect(actor, 5349, position)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::housing::{FixtureTransform, SavedFixture};

    fn lot() -> LotSnapshot {
        LotSnapshot {
            owner_guid: 1, property_id: 1, lot_guid: 7, zone_id: 1, name_id: 1,
            max_fixtures: 100, max_landmarks: 0, count: 0, build_areas: vec![],
            fixtures: vec![], surfaces: BTreeMap::new(), farm: None,
            permissions: vec![], locked: false,
        }
    }

    fn click(state: &mut Reactions, actor: u64, item: i32) -> Vec<Vec<u8>> {
        state.click(actor, item, [0.; 3], 0, &lot(), &FixtureConfig::capture_defaults())
            .unwrap().0
    }

    #[test]
    fn doors_hold_without_replaying_the_transition_or_swapping_snowflake_textures() {
        let mut state = Reactions::default();
        assert_eq!(click(&mut state, 10, 36344), [
            encode_temporary_appearance(4087, 10), animation(10, 2001, false), animation(10, 2100, true),
        ]);
        assert_eq!(click(&mut state, 11, 911154), [animation(11, 2001, false), animation(11, 2100, true)]);
        assert_eq!(state.replay(), [
            encode_temporary_appearance(4087, 10), animation(10, 2100, true), animation(11, 2100, true),
        ]);
        assert_eq!(click(&mut state, 10, 36344), [
            encode_remove_temporary_appearance(10), animation(10, 2002, false), animation(10, 2110, true),
        ]);
        assert_eq!(state.forget(11), (true, None));
        assert!(state.replay().is_empty());
    }

    #[test]
    fn lights_remove_the_attached_effect_and_birthday_loops_start_opposite_trains() {
        use crate::abilities::effect_packets::{decode_add_composite_effect, decode_remove_composite_effect};
        let mut state = Reactions::default();
        let on = click(&mut state, 20, 36207);
        let light = decode_add_composite_effect(&on[0]).unwrap();
        assert_eq!((light.guid, light.composite_effect_id), (20, 16343));
        assert_eq!(state.replay(), on);
        let off = click(&mut state, 20, 36207);
        assert_eq!(decode_remove_composite_effect(&off[0]).unwrap(), (20, light.tag_id));
        assert_eq!(off[1], animation(20, 1, true));
        for (item, effect) in [(3017, 16497), (3055, 16497), (3019, 16499)] {
            let on = click(&mut state, 25, item);
            let [packet] = &on[..] else { panic!("static map emitted an animation") };
            let mark = decode_add_composite_effect(packet).unwrap();
            assert_eq!((mark.guid, mark.composite_effect_id), (25, effect));
            assert_eq!(state.replay(), on);
            let off = click(&mut state, 25, item);
            assert_eq!(decode_remove_composite_effect(&off[0]).unwrap(), (25, mark.tag_id));
            assert!(state.replay().is_empty());
        }
        assert_eq!(click(&mut state, 21, 1179), [animation(21, 2100, true)]);
        assert_eq!(click(&mut state, 22, 911021), [animation(22, 2110, true)]);
        assert_eq!(click(&mut state, 21, 1179), [animation(21, 2110, true)]);
        assert_eq!(state.replay(), [animation(22, 2110, true)]);
    }

    #[test]
    fn head_size_is_lot_wide_and_only_the_current_source_resets_it_on_pickup() {
        let mut state = Reactions::default();
        let size = |n: u8| vec![127, 0, 50, 0, n, 0, 0, 0];
        assert_eq!(click(&mut state, 31, 16904), [animation(31, 2001, false), size(32)]);
        assert_eq!(click(&mut state, 32, 2706)[1], size(4));
        assert_eq!(state.forget(31), (false, None));
        assert_eq!(state.replay(), [size(4)]);
        assert_eq!(state.exit(), Some(size(10)));
        assert_eq!(click(&mut state, 33, 16894)[1], size(10));
        assert!(state.replay().is_empty());
        assert_eq!(click(&mut state, 34, 36108)[1], size(32));
        assert_eq!(state.forget(34), (true, Some(size(10))));
        assert_eq!(state.exit(), None);
    }

    #[test]
    fn one_shots_cycle_independently_and_never_replay() {
        let mut state = Reactions::default();
        for (actor, item, slot) in [
            (1, 2710, 2001), (2, 2710, 2001), (1, 2710, 2002),
            (3, 225, 2001), (3, 225, 2002), (3, 225, 2003), (3, 225, 2001),
            (4, 911037, 2001), (5, 2737, 2001), (6, 78583, 2001), (7, 911080, 2001),
        ] {
            assert_eq!(click(&mut state, actor, item), [animation(actor, slot, false)]);
        }
        assert_eq!(state.forget(2), (true, None));
        assert_eq!(click(&mut state, 2, 2710), [animation(2, 2001, false)]);
        assert!(state.replay().is_empty());
        for id in [878, 1834, 9118, 10358, 16911, 36604, 38901, 911034, 911081] {
            assert_eq!(state.click(10, id, [0.; 3], 0, &lot(), &FixtureConfig::capture_defaults()), None);
        }
    }

    #[test]
    fn domino_waves_follow_facing_and_config_keys_and_stop_at_a_removed_link() {
        let mut config = FixtureConfig::capture_defaults();
        config.rows[0].item_definition_id = YETI;
        config.rows[1].item_definition_id = FINALE;
        let mut house = lot();
        let piece = |guid, row: usize, x, z, yaw| {
            let rotation = [yaw, 0., 0., 0.];
            SavedFixture {
                fixture_guid: guid, house_guid: 7, placed_by: 1, item_instance_id: guid as u32,
                fixture_definition_id: config.rows[row].fixture_definition_id,
                transform: FixtureTransform {
                    position: [x, 0., z], rotation, tilt: FixtureTransform::facing(rotation),
                    ..FixtureTransform::default()
                },
            }
        };
        house.fixtures = vec![
            piece(1, 0, 0., 0., 0.), piece(2, 0, 0., 2., std::f32::consts::FRAC_PI_2),
            piece(3, 1, 2., 2., 0.), piece(4, 0, 0., -1., 0.), piece(5, 0, 1., 0., 0.),
        ];
        let first = fixture_actor_guid(1);
        let second = fixture_actor_guid(2);
        let mut state = Reactions::default();
        let (start, _) = state.click(first, YETI, [0.; 3], 100, &house, &config).unwrap();
        assert_eq!(start, [animation(first, 1151, false), animation(first, 1152, true)]);
        let mut interrupted = state.clone();
        assert_eq!(interrupted.forget(second), (true, None));
        assert!(interrupted.tick(1000).is_empty());
        assert!(!interrupted.due(2000));
        let mut moved = state.clone();
        assert!(moved.invalidate_wave(first));
        assert!(moved.tick(450).is_empty());
        assert_eq!(moved.replay(), [animation(first, 1152, true)]);
        let mut moved = state.clone();
        assert!(moved.invalidate_wave(fixture_actor_guid(3)));
        assert_eq!(moved.tick(450), [animation(second, 1151, false), animation(second, 1152, true)]);
        assert!(moved.tick(800).is_empty());
        assert!(!state.due(449));
        assert_eq!(state.tick(450), [animation(second, 1151, false), animation(second, 1152, true)]);
        assert_eq!(state.tick(800), [encode_play_composite_effect(fixture_actor_guid(3), 5349, [2., 0., 2.])]);
        assert_eq!(state.replay(), [animation(first, 1152, true), animation(second, 1152, true)]);
        assert!(!state.due(2000));
    }
}
