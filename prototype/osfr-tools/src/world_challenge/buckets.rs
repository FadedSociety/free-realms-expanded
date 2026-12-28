//! Beach and fishing buckets: pickup and matching return are separate goals.
//! The player can carry only one object, even with both sets on the beach.
use super::{Challenge, Deserialize, End, Pin, Session, Step, WIN_GOAL_ID, wire};
use crate::{minigame, quest_engine::{QuestEngine, QuestStatus}};

pub(crate) fn bucket_quest(id: u32) -> Option<u32> {
    match id {
        572 => Some(3_951_427),
        571 => Some(3_954_201),
        573 => Some(3_954_042),
        super::LIVE_BAIT => Some(3_070_026),
        _ => None,
    }
}

pub(crate) fn bucket_unlocked(id: u32, quests: Option<&QuestEngine>) -> bool {
    bucket_quest(id).zip(quests).is_some_and(|(quest, engine)| {
        // Unlike the beach games, Dooba lends the bucket only on this step.
        if id == super::LIVE_BAIT {
            return engine.quest_wants_minigame(quest, id);
        }
        engine.progress(quest).is_some_and(|p| {
            matches!(p.status, QuestStatus::Active | QuestStatus::Completed)
        })
    })
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bucket {
    pub key: u64,
    pub return_goal: u32,
    pub return_first: bool,
}

impl Challenge {
    pub(super) fn valid_bucket_layout(&self) -> bool {
        self.bonuses.is_empty() && self.stages.iter().enumerate().all(|(i, stage)| {
            stage.radius == self.stages[0].radius && stage.bucket.is_some_and(|bucket| {
                !self.stages[..i].iter().any(|s| s.bucket.is_some_and(|b| b.key == bucket.key))
            })
        }) && self.stages.iter().any(|s| s.bucket.is_some_and(|b| b.key == self.giver))
    }
}

#[derive(Debug, Clone)]
struct Target {
    key: u64,
    position: [f32; 3],
    grab: u32,
    deposit: u32,
    picked: u64, // One bit per authored pickup (MAX_COUNT = 64).
    returned: u32,
}

#[derive(Debug, Clone)]
pub(super) struct BucketRun {
    targets: Vec<Target>,
    held: Option<usize>,
}

impl BucketRun {
    pub(super) fn new(row: &Challenge, locations: &[(u64, [f32; 3])]) -> Option<Self> {
        let mut targets = Vec::with_capacity(row.stages.len());
        for (i, stage) in row.stages.iter().enumerate() {
            let b = stage.bucket?;
            let position = locations.iter().find(|(key, _)| *key == b.key)?.1;
            let base = row.first_goal_id(i);
            targets.push(Target {
                key: b.key,
                position,
                grab: base + u32::from(b.return_first),
                deposit: base + u32::from(!b.return_first),
                picked: 0,
                returned: 0,
            });
        }
        Some(Self { targets, held: None })
    }

    pub(super) fn start(&self, run: &Session) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        for (i, stage) in run.challenge.stages.iter().enumerate() {
            for thing in &run.laid[i] {
                packets.extend(wire::spawn(thing.guid, stage.model_id, stage.label_id,
                    thing.position, 0.0, run.tuning.click_range, stage.effect_id));
            }
            for goal in run.challenge.stage_goals(i, stage.count) {
                packets.push(minigame::goal_row_packet(&goal));
                packets.push(minigame::goal_activate_packet(&goal));
            }
        }
        packets
    }

    pub(super) fn cleanup(&self, run: &Session) -> Vec<Vec<u8>> {
        let mut packets = Vec::new();
        for (target, things) in self.targets.iter().zip(&run.laid) {
            for (n, thing) in things.iter().enumerate() {
                if target.picked & (1 << n) == 0 {
                    packets.push(wire::remove_after(thing.guid, 0));
                }
            }
        }
        packets
    }

    pub(super) fn finish(&self, run: &Session, won: bool, packets: &mut Vec<Vec<u8>>) {
        let timer = run.challenge.first_goal_id(self.targets.len()) as i32;
        if won {
            packets.push(wire::objective_complete(timer, 0));
            return;
        }
        for (target, stage) in self.targets.iter().zip(&run.challenge.stages) {
            if target.picked.count_ones() < stage.count {
                packets.extend(minigame::goal_failed_packets(target.grab));
            }
            if target.returned < stage.count {
                packets.extend(minigame::goal_failed_packets(target.deposit));
            }
        }
        packets.push(wire::objective_fail(timer));
        packets.push(wire::objective_fail(WIN_GOAL_ID as i32));
    }
}

impl Session {
    pub(super) fn bucket_click(&mut self, guid: u64, at: [f32; 3], now: u64) -> Option<Step> {
        let buckets = self.buckets.as_mut()?;
        let mut step = Step::default();
        let near = |p: [f32; 3]| {
            (0..3).map(|i| (at[i] - p[i]).powi(2)).sum::<f32>() <= self.tuning.click_range.powi(2)
        };
        let mut update = |id, count, total| {
            step.packets.extend(minigame::goal_progress_packets(id, count));
            if count == total {
                step.packets.extend(minigame::goal_done_packets(id));
            }
        };
        if let Some(i) = buckets.targets.iter().position(|t| t.key == guid) {
            let t = &mut buckets.targets[i];
            if now >= self.ends_ms {
                return Some(Step::ended(End::TimedOut));
            }
            if buckets.held != Some(i) || !near(t.position) {
                return Some(step);
            }
            buckets.held = None;
            t.returned += 1;
            update(t.deposit, t.returned, self.challenge.stages[i].count);
            self.score += 1;
            let stars = u64::from(self.xp) * u64::from(self.score) / u64::from(self.total);
            step.packets.push(wire::stars_earned(self.instance, self.challenge.id as i32, stars as i32));
            if self.score == self.total {
                step.end = Some(End::Won);
            } else {
                step.packets.push(Pin::encode(None));
            }
        } else {
            let (i, n) = self.laid.iter().enumerate().find_map(|(i, things)| {
                things.iter().position(|p| p.guid == guid).map(|n| (i, n))
            })?;
            if now >= self.ends_ms {
                return Some(Step::ended(End::TimedOut));
            }
            let t = &mut buckets.targets[i];
            if buckets.held.is_some() || t.picked & (1 << n) != 0 || !near(self.laid[i][n].position) {
                return Some(step);
            }
            buckets.held = Some(i);
            t.picked |= 1 << n;
            update(t.grab, t.picked.count_ones(), self.challenge.stages[i].count);
            step.packets.push(wire::remove_with_sparkle(guid));
            step.packets.push(Pin::encode(Some(&Pin {
                quest_id: self.challenge.id,
                objective_id: t.deposit,
                zone_id: self.zone_id,
                guid: 0,
                position: t.position,
            })));
        }
        Some(step)
    }
}
