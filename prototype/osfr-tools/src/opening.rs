//! Bounded, persistent opening-story progression from private recovered content.
//! The local quest IDs, bindings, interaction substitutes and reward economy are
//! explicitly reconstructed. Original text/assets are loaded outside the repo.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

pub const JOB_CENTER: u32 = 910016;
const SPLIT_RELEASE: &str = "c1f5ed3b124bdc35a5b51f56cbe596f83c88efa577242495b02b0421832a4470";
const UNIFIED_RELEASE: &str = "c658e1658d98ef49568a54276a52aef6f03c1a58a956337ccec54175faa33110";
const SHOWDOWN_RELEASE: &str = "215bbb1a528d7d9d46eb6f4283d05e6ab0c2ed19e1459b7213bf9d8f5ba1af33";
const QUEEN_RELEASE: &str = "7204b93a4c6637add93b08b8f4e5a3f9f4d79b2ec394774f9d56574ead3781eb";

/// Stock speech IDs in the order observed in yrpmMEqgcL4. A panel response
/// continues a conversation; only the final response is an opening interaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobCenterDialogue {
    Offer,
    Talk(&'static [u32]),
    TurnIn,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn valid_position(position: [f32; 3]) -> bool {
    position
        .iter()
        .all(|v| v.is_finite() && v.abs() <= 1_000_000.0)
}

fn within(a: [f32; 3], b: [f32; 3], radius: f32) -> bool {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() <= radius * radius
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningProgress {
    pub accepted: bool,
    pub counts: Vec<u32>,
    pub completed: bool,
    pub rewarded: bool,
    /// Stock already owned at each credited pick, only until Mae's exchange.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mae_stock: Option<[(u64, u64); 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningState {
    pub version: u32,
    pub content_sha256: String,
    pub stages: BTreeMap<u32, OpeningProgress>,
    pub discoveries: BTreeSet<u32>,
}

impl OpeningProgress {
    fn validate(
        &self,
        eligible: bool,
        stage: Option<&OpeningStage>,
        requirements: impl ExactSizeIterator<Item = u32>,
    ) -> io::Result<()> {
        if self.counts.len() != requirements.len()
            || (self.accepted && !eligible)
            || self.rewarded != self.completed
        {
            return Err(invalid("inconsistent opening progression save"));
        }
        // Legacy split stages were strictly ordered. Mae's two picks can arrive in either order.
        let mut first = None;
        for (i, (&count, required)) in self.counts.iter().zip(requirements).enumerate() {
            let blocked = first.is_some_and(|n| !stage.is_some_and(|s| s.allows(n, i)));
            if count > required || (count != 0 && (!self.accepted || blocked)) {
                return Err(invalid("inconsistent opening progression save"));
            }
            if count < required {
                first.get_or_insert(i);
            }
        }
        let holding = stage.is_some_and(|s| s.id == 910004) && self.counts.len() == 7
            && self.counts[5] == 0 && self.counts[3..5] != [0, 0];
        if self.mae_stock.is_some() != holding || (self.completed && (!self.accepted || first.is_some())) {
            return Err(invalid("inconsistent opening progression save"));
        }
        Ok(())
    }
}

impl OpeningState {
    fn validate_and_migrate(&mut self, content: &OpeningContent, hash: &str) -> io::Result<()> {
        // Both payout corrections apply only to future hand-ins. Never replay a grant.
        let split = self.content_sha256 == SPLIT_RELEASE
            && matches!(hash, UNIFIED_RELEASE | SHOWDOWN_RELEASE | QUEEN_RELEASE);
        let prior = matches!((self.content_sha256.as_str(), hash),
            (UNIFIED_RELEASE, SHOWDOWN_RELEASE | QUEEN_RELEASE) | (SHOWDOWN_RELEASE, QUEEN_RELEASE));
        if self.version != 1
            || (!split && !prior && self.content_sha256 != hash)
            || self.stages.len() != content.stages.len() + usize::from(split)
        {
            return Err(invalid("opening save does not match this content version"));
        }
        if self.discoveries.iter().any(|id| !content.discoveries.iter().any(|d| d.id == *id)) {
            return Err(invalid("opening save contains an unknown discovery"));
        }
        let mut story_complete = true;
        let mut all_complete = true;
        for stage in &content.stages {
            let progress = self.stages.get(&stage.id)
                .ok_or_else(|| invalid("opening save has unknown stages"))?;
            if split && stage.id == JOB_CENTER {
                // Old saves had a single linear chain, including all three bonuses.
                progress.validate(all_complete, None, [1; 4].into_iter())?;
                self.stages.get(&910017)
                    .ok_or_else(|| invalid("opening save missing the old epilogue"))?
                    .validate(progress.completed, None, [1; 5].into_iter())?;
            } else {
                progress.validate(
                    if stage.optional { all_complete } else { story_complete },
                    Some(stage),
                    stage.objectives.iter().map(|goal| goal.required),
                )?;
            }
            all_complete &= progress.completed;
            story_complete &= stage.optional || progress.completed;
        }
        if split {
            // In-memory cutover only, before journal snapshots. The old wallet, gear
            // and profile unlocks are independent: never revoke or reissue them.
            let tail = self.stages.remove(&910017).expect("validated epilogue");
            let job = self.stages.get_mut(&JOB_CENTER).expect("validated Job Center");
            job.completed = tail.completed;
            job.rewarded = tail.rewarded;
            // Only a turned-in epilogue is grandfathered. Other job/hat checks
            // cannot establish a Hide cast or a second conversation.
            job.counts.extend([tail.counts[0], u32::from(tail.completed), u32::from(tail.completed)]);
        }
        if split || prior {
            self.content_sha256 = hash.to_owned();
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningReward {
    pub stage_id: u32,
    pub coins: u32,
    pub items: Vec<(i32, u32)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpeningOutcome {
    pub changed: bool,
    pub messages: Vec<String>,
    pub rewards: Vec<OpeningReward>,
    pub unlock_profiles: Vec<i32>,
    pub completed_opening: bool,
    /// Client title of each stage this event completed; its regional quest twin is settled.
    pub completed_title_ids: Vec<u32>,
    /// True only when [`OpeningEngine::on_interaction`] passed its range and job gates and
    /// dispatched the actor's trigger. A refusal leaves it false, so callers withhold the
    /// quest progress an accepted interaction emits.
    pub accepted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OpeningTrigger {
    Talk {
        actor_guid: u64,
    },
    Interact {
        actor_guid: u64,
    },
    Gather {
        resource_id: u32,
    },
    Craft {
        recipe_id: u32,
    },
    Visit {
        zone_id: u32,
        position: [f32; 3],
        radius: f32,
    },
    Defeat {
        definition_id: i32,
    },
    ClassSelected {
        profile_id: i32,
    },
    CosmeticEquipped {
        definition_id: i32,
    },
    DungeonCompleted {
        encounter_id: u32,
    },
    AbilityUsed {
        ability_id: i32,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningObjective {
    pub id: u32,
    pub name_id: u32,
    pub description_id: u32,
    pub description: String,
    pub required: u32,
    pub trigger: OpeningTrigger,
    pub recovery: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningActor {
    pub guid: u64,
    pub definition_id: i32,
    pub name_id: u32,
    pub name: String,
    pub model_id: i32,
    pub model_file_name: String,
    pub zone_id: u32,
    pub position: [f32; 3],
    pub heading: f32,
    pub interaction_radius: f32,
    pub kind: String,
    pub action: Option<OpeningTrigger>,
    pub required_profile: Option<i32>,
    pub provenance: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningStage {
    pub id: u32,
    pub original_quest_id: Option<u32>,
    pub title_id: u32,
    pub description_id: u32,
    pub title: String,
    pub description: String,
    pub giver_guid: u64,
    pub turnin_guid: u64,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub separate_turnin: bool,
    pub ordered: bool,
    pub objectives: Vec<OpeningObjective>,
    pub reward: OpeningReward,
    pub unlock_profiles: Vec<i32>,
    pub provenance: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningDiscovery {
    pub id: u32,
    pub name_id: u32,
    pub name: String,
    pub zone_id: u32,
    pub position: [f32; 3],
    pub radius: f32,
    pub reward: OpeningReward,
    pub provenance: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OpeningContent {
    schema_version: u32,
    scope: String,
    reconstruction_notice: String,
    initial_profiles: Vec<i32>,
    actors: Vec<OpeningActor>,
    discoveries: Vec<OpeningDiscovery>,
    stages: Vec<OpeningStage>,
    provenance: serde_json::Value,
}

impl OpeningContent {
    /// Ordered bonus work keeps its own place alongside the main story. Give
    /// an accepted farm job priority for the existing crafting and gather UI;
    /// otherwise show the story first. Both routes receive gameplay events.
    fn available(&self, state: &OpeningState) -> [Option<&OpeningStage>; 2] {
        let mut unfinished = self.stages.iter().filter(|s| !state.stages[&s.id].completed);
        let first = unfinished.next();
        let Some(bonus) = first.filter(|s| s.optional) else {
            return [first, None];
        };
        let story = unfinished.find(|s| !s.optional);
        if story.is_some() && !state.stages[&bonus.id].accepted {
            [story, first]
        } else {
            [first, story]
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum OpeningEvent {
    Talk { actor_id: u64 },
    Interact { actor_id: u64 },
    Gather { resource_id: u32, quantity: u32 },
    Craft { recipe_id: u32, quantity: u32 },
    Visit { zone_id: u32, position: [f32; 3] },
    Defeat { definition_id: i32 },
    ClassSelected { profile_id: i32 },
    CosmeticEquipped { definition_id: i32 },
    DungeonCompleted { encounter_id: u32 },
    AbilityUsed { ability_id: i32 },
}

#[derive(Clone, Debug)]
pub struct OpeningJournalObjective {
    pub id: u32,
    pub name_id: u32,
    pub description_id: u32,
    pub description: String,
    pub required: u32,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct OpeningJournalEntry {
    pub quest_id: u32,
    pub title_id: u32,
    pub description_id: u32,
    pub title: String,
    pub description: String,
    pub accepted: bool,
    pub completed: bool,
    pub rewarded: bool,
    pub objectives: Vec<OpeningJournalObjective>,
}

#[derive(Clone, Debug)]
pub struct OpeningEngine {
    content: std::sync::Arc<OpeningContent>,
    state: OpeningState,
    location: Option<(u32, [f32; 3])>,
    selected_profile: Option<i32>,
}

fn reward_valid(reward: &OpeningReward) -> bool {
    reward.coins <= i32::MAX as u32
        && reward.items.len() <= 16
        && reward
            .items
            .iter()
            .all(|(id, n)| *id > 0 && *n > 0 && *n <= i32::MAX as u32)
}

impl OpeningStage {
    // The direct-plant recording (3caQP-As968, 588–638s) shows both picks
    // open together, then Return to Mae before the cooking table.
    fn allows(&self, first: usize, index: usize) -> bool {
        !self.ordered || index == first
            || (self.id == 910004 && self.objectives.len() == 7 && first == 3 && index == 4)
    }

    fn add_mae_handoff(&mut self) -> io::Result<()> {
        let [_, _, _, leaf, fruit, cook] = self.objectives.as_mut_slice() else {
            return Err(invalid("unexpected Cooking 101 stage"));
        };
        if !self.ordered
            || !matches!(leaf.trigger, OpeningTrigger::Gather { resource_id: 1001 })
            || !matches!(fruit.trigger, OpeningTrigger::Gather { resource_id: 1002 })
            || !matches!(cook.trigger, OpeningTrigger::Craft { recipe_id: 2001 })
        {
            return Err(invalid("unexpected Cooking 101 objectives"));
        }
        // New keys leave the six-goal checkpoint's journal-text bindings intact.
        let goal = |id, text, description: &str, trigger| OpeningObjective {
            id, name_id: text, description_id: text, description: description.into(),
            required: 1, trigger, recovery: "Cooking 101 direct plant handoff".into(),
        };
        *leaf = goal(91000407, 5101005, "Collect a Bundle of Rainleaf", leaf.trigger.clone());
        *fruit = goal(91000408, 5101007, "Collect a Bundle of Gummy Fruit", fruit.trigger.clone());
        self.objectives.insert(5, goal(91000409, 5100037, "Return to Mae Farnum",
            OpeningTrigger::Talk { actor_guid: self.giver_guid }));
        Ok(())
    }
}

impl OpeningEngine {
    pub fn load(content_directory: &Path, state: Option<OpeningState>) -> io::Result<Self> {
        let path = content_directory.join("opening.json");
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || metadata.file_type().is_symlink() || metadata.len() > 524_288 {
            return Err(invalid("opening content must be a bounded regular file"));
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(524_289)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 524_288 {
            return Err(invalid("opening content exceeds size bound"));
        }
        let mut content: OpeningContent =
            serde_json::from_slice(&bytes).map_err(|_| invalid("invalid opening content JSON"))?;
        if state.as_ref().and_then(|s| s.stages.get(&910004)).is_some_and(|p| p.counts.len() == 7) {
            content.stages.iter_mut().find(|s| s.id == 910004)
                .ok_or_else(|| invalid("missing Cooking 101 stage"))?.add_mae_handoff()?;
        }
        Self::validate_content(&content)?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        let mut state = state.unwrap_or_else(|| OpeningState {
            version: 1,
            content_sha256: hash.clone(),
            discoveries: BTreeSet::new(),
            stages: content
                .stages
                .iter()
                .map(|stage| {
                    (
                        stage.id,
                        OpeningProgress {
                            accepted: false,
                            counts: vec![0; stage.objectives.len()],
                            mae_stock: None,
                            completed: false,
                            rewarded: false,
                        },
                    )
                })
                .collect(),
        });
        state.validate_and_migrate(&content, &hash)?;
        Ok(Self {
            content: std::sync::Arc::new(content),
            state,
            location: None,
            selected_profile: None,
        })
    }

    fn validate_content(content: &OpeningContent) -> io::Result<()> {
        if content.schema_version != 1
            || content.stages.is_empty()
            || content.stages.len() > 32
            || content.actors.is_empty()
            || content.actors.len() > 128
            || content.discoveries.len() > 64
            || content.scope.len() > 2048
            || content.reconstruction_notice.len() > 2048
        {
            return Err(invalid("unsupported or oversized opening content"));
        }
        let actor_ids: BTreeSet<u64> = content.actors.iter().map(|a| a.guid).collect();
        let stage_ids: BTreeSet<u32> = content.stages.iter().map(|s| s.id).collect();
        let discovery_ids: BTreeSet<u32> = content.discoveries.iter().map(|d| d.id).collect();
        if actor_ids.len() != content.actors.len()
            || actor_ids.contains(&0)
            || stage_ids.len() != content.stages.len()
            || stage_ids.contains(&0)
            || discovery_ids.len() != content.discoveries.len()
            || discovery_ids.contains(&0)
        {
            return Err(invalid("duplicate or zero opening content identity"));
        }
        for actor in &content.actors {
            if !valid_position(actor.position)
                || !actor.heading.is_finite()
                || !actor.interaction_radius.is_finite()
                || !(0.1..=100.0).contains(&actor.interaction_radius)
                || actor.name.len() > 256
                || actor.definition_id <= 0
                || actor.model_id <= 0
                || actor.model_file_name.len() > 256
            {
                return Err(invalid("invalid opening actor"));
            }
        }
        for stage in &content.stages {
            if !actor_ids.contains(&stage.giver_guid)
                || !actor_ids.contains(&stage.turnin_guid)
                || stage.objectives.is_empty()
                || stage.objectives.len() > 32
                || stage.title.len() > 256
                || stage.description.len() > 4096
                || !reward_valid(&stage.reward)
                || stage.reward.stage_id != stage.id
                || stage.unlock_profiles.len() > 16
                || stage.unlock_profiles.iter().any(|id| *id <= 0)
            {
                return Err(invalid("invalid opening stage"));
            }
            let ids: BTreeSet<u32> = stage.objectives.iter().map(|o| o.id).collect();
            if ids.len() != stage.objectives.len() || ids.contains(&0) {
                return Err(invalid("invalid opening objective identity"));
            }
            for goal in &stage.objectives {
                if goal.required == 0 || goal.required > 10_000 || goal.description.len() > 4096 {
                    return Err(invalid("invalid opening objective"));
                }
                match goal.trigger {
                    OpeningTrigger::Talk { actor_guid }
                    | OpeningTrigger::Interact { actor_guid }
                        if !actor_ids.contains(&actor_guid) =>
                    {
                        return Err(invalid("opening objective actor missing"));
                    }
                    OpeningTrigger::Visit {
                        position, radius, ..
                    } if !valid_position(position)
                        || !radius.is_finite()
                        || !(0.1..=1000.0).contains(&radius) =>
                    {
                        return Err(invalid("invalid opening objective position"));
                    }
                    _ => {}
                }
            }
        }
        for discovery in &content.discoveries {
            if !valid_position(discovery.position)
                || !discovery.radius.is_finite()
                || !(0.1..=1000.0).contains(&discovery.radius)
                || discovery.name.len() > 256
                || !reward_valid(&discovery.reward)
            {
                return Err(invalid("invalid opening discovery"));
            }
        }
        Ok(())
    }

    /// Bind before the first journal snapshot. Never reinterpret a six-goal
    /// accepted save: it has already received the old acceptance supplies.
    pub(crate) fn bind_mae_handoff(&mut self) -> io::Result<()> {
        let Some(p) = self.state.stages.get_mut(&910004) else { return Ok(()) };
        if !p.accepted && p.counts.len() == 6 {
            let stage = std::sync::Arc::make_mut(&mut self.content).stages.iter_mut()
                .find(|s| s.id == 910004).unwrap();
            if stage.ordered {
                stage.add_mae_handoff()?;
                p.counts.insert(5, 0);
            }
        }
        Ok(())
    }

    pub(crate) fn mae_progress(&self) -> Option<&OpeningProgress> {
        self.state.stages.get(&910004).filter(|p| p.counts.len() == 7 && !p.completed)
    }

    pub(crate) fn set_mae_stock(&mut self, stock: Option<[(u64, u64); 2]>) {
        self.state.stages.get_mut(&910004).unwrap().mae_stock = stock;
    }

    pub fn state(&self) -> &OpeningState {
        &self.state
    }
    pub fn actors(&self) -> &[OpeningActor] {
        &self.content.actors
    }
    pub fn discoveries(&self) -> &[OpeningDiscovery] {
        &self.content.discoveries
    }
    pub fn initial_profiles(&self) -> &[i32] {
        &self.content.initial_profiles
    }
    /// Moves an actor onto a world NPC's GUID, everywhere the campaign names it. In memory only:
    /// saves pin `opening.json`'s hash and hold no actor GUIDs.
    pub fn rebind_actor(&mut self, from: u64, to: u64) {
        let swap = |guid: &mut u64| {
            if *guid == from {
                *guid = to;
            }
        };
        let swap_trigger = |trigger: &mut OpeningTrigger| {
            if let OpeningTrigger::Talk { actor_guid } | OpeningTrigger::Interact { actor_guid } =
                trigger
            {
                swap(actor_guid);
            }
        };
        let content = std::sync::Arc::make_mut(&mut self.content);
        for actor in &mut content.actors {
            swap(&mut actor.guid);
            actor.action.as_mut().map(swap_trigger);
        }
        for stage in &mut content.stages {
            swap(&mut stage.giver_guid);
            swap(&mut stage.turnin_guid);
            for goal in &mut stage.objectives {
                swap_trigger(&mut goal.trigger);
            }
        }
    }

    /// Check both current routes, including a bonus the player hasn't taken yet.
    pub fn wants_actor(&self, guid: u64) -> bool {
        self.content.available(&self.state).into_iter().flatten()
            .any(|stage| self.stage_wants_actor(stage, guid))
    }

    fn stage_wants_actor(&self, stage: &OpeningStage, guid: u64) -> bool {
        let progress = &self.state.stages[&stage.id];
        if !progress.accepted {
            return stage.giver_guid == guid;
        }
        let mut open = stage.objectives.iter().zip(&progress.counts).enumerate()
            .filter(|(_, (goal, count))| **count < goal.required);
        let wanted = |goal: &OpeningObjective| {
            match goal.trigger {
                OpeningTrigger::Talk { actor_guid } | OpeningTrigger::Interact { actor_guid } => {
                    actor_guid == guid
                }
                OpeningTrigger::Gather { resource_id } => self.actors().iter().any(|actor| {
                    actor.guid == guid && matches!(actor.action,
                        Some(OpeningTrigger::Gather { resource_id: id }) if id == resource_id)
                }),
                OpeningTrigger::Craft { recipe_id } => self.actors().iter().any(|actor| {
                    actor.guid == guid && matches!(actor.action,
                        Some(OpeningTrigger::Craft { recipe_id: id }) if id == recipe_id)
                }),
                _ => false,
            }
        };
        let Some((first, (goal, _))) = open.next() else {
            return stage.turnin_guid == guid;
        };
        wanted(goal) || open.any(|(i, (goal, _))| stage.allows(first, i) && wanted(goal))
    }

    pub(crate) fn tracking(&self, id: u32) -> bool {
        self.state.stages.get(&id).is_some_and(|p| p.accepted && !p.completed)
    }

    /// Use the rebound world GUID. Job switches and self actions have no
    /// physical destination; the previous speaker's pin must then clear.
    pub(crate) fn tracked_actor(&self, id: u32) -> Option<crate::quest_journal::Pin> {
        let stage = self.stages().iter().find(|stage| stage.id == id)?;
        let counts = &self.state.stages.get(&id)?.counts;
        let next = stage.objectives.iter().zip(counts).find(|(g, n)| **n < g.required);
        let (objective_id, guid) = match next {
            Some((goal, _)) => match goal.trigger {
                OpeningTrigger::Talk { actor_guid } | OpeningTrigger::Interact { actor_guid } => (goal.id, actor_guid),
                _ => return None,
            },
            None => (stage.objectives.last()?.id, stage.turnin_guid),
        };
        let actor = self.actors().iter().find(|actor| actor.guid == guid)?;
        Some(crate::quest_journal::Pin {
            quest_id: id, objective_id, guid, zone_id: actor.zone_id, position: actor.position,
        })
    }

    pub fn active_stage(&self) -> Option<&OpeningStage> {
        self.content.available(&self.state)[0]
    }

    /// Not the old four-talk checkpoint, and not merely all objectives checked.
    pub fn job_center_complete(&self) -> bool {
        self.state.stages.get(&JOB_CENTER).is_some_and(|p| p.rewarded && p.counts.len() == 7)
    }

    /// Derive the next screen from the live actor binding and the ordered
    /// checkpoint. Merely displaying it never accepts or advances anything.
    pub fn job_center_dialogue(&self, guid: u64) -> Option<JobCenterDialogue> {
        let stage = self.content.available(&self.state).into_iter().flatten()
            .find(|s| s.id == JOB_CENTER && s.separate_turnin)?;
        if !self.stage_wants_actor(stage, guid) {
            return None;
        }
        let progress = &self.state.stages[&JOB_CENTER];
        if !progress.accepted {
            return Some(JobCenterDialogue::Offer);
        }
        let lines: &'static [u32] = match progress.counts.iter().position(|&n| n == 0) {
            Some(0) => &[5100564, 5100566],
            Some(1) => &[5100568, 5100574],
            Some(2) => &[5100576, 5100578],
            Some(3) => &[5100617],
            Some(6) => &[5100619],
            None => return Some(JobCenterDialogue::TurnIn),
            _ => return None,
        };
        Some(JobCenterDialogue::Talk(lines))
    }

    /// Read-only view of every content stage, including completed ones. Callers
    /// that must reason about stages which are no longer active (for example
    /// the completed-cave replay gate) use this instead of re-reading
    /// `opening.json`.
    pub fn stages(&self) -> &[OpeningStage] {
        &self.content.stages
    }

    pub fn objectives(&self) -> &[OpeningObjective] {
        self.active_stage()
            .map(|s| s.objectives.as_slice())
            .unwrap_or(&[])
    }
    pub fn reset_session(&mut self) {
        self.location = None;
        self.selected_profile = None;
    }
    pub fn story_complete(&self) -> bool {
        self.stages().iter().all(|s| s.optional || self.state.stages[&s.id].rewarded)
    }
    pub fn complete(&self) -> bool {
        self.state.discoveries.len() == self.content.discoveries.len() && self.story_complete()
    }

    pub fn journal_entries(&self) -> Vec<OpeningJournalEntry> {
        self.content
            .stages
            .iter()
            .filter_map(|stage| {
                let progress = self.state.stages.get(&stage.id)?;
                Some(OpeningJournalEntry {
                    quest_id: stage.id,
                    title_id: stage.title_id,
                    description_id: stage.description_id,
                    title: stage.title.clone(),
                    description: stage.description.clone(),
                    accepted: progress.accepted,
                    completed: progress.completed,
                    rewarded: progress.rewarded,
                    objectives: stage
                        .objectives
                        .iter()
                        .zip(&progress.counts)
                        .map(|(goal, count)| OpeningJournalObjective {
                            id: goal.id,
                            name_id: goal.name_id,
                            description_id: goal.description_id,
                            description: goal.description.clone(),
                            required: goal.required,
                            count: *count,
                        })
                        .collect(),
                })
            })
            .collect()
    }

    /// The login batch. Its lines (the reconstruction notice, the step counter, the guide's
    /// coordinates) are lab scaffolding no player saw in the original: only a session with dev
    /// tools reads them (KNOWN-BUGS A30, native run 2026-11-13). Steps still report as they
    /// change.
    pub fn initialization(&self, dev_tools: bool) -> OpeningOutcome {
        let mut outcome = self.status();
        outcome
            .messages
            .insert(0, self.content.reconstruction_notice.clone());
        outcome.messages.retain(|_| dev_tools);
        outcome
    }

    pub fn status(&self) -> OpeningOutcome {
        let mut outcome = OpeningOutcome::default();
        let completed = self.state.stages.values().filter(|s| s.completed).count();
        outcome.messages.push(format!(
            "Opening: {completed}/{} steps, {}/{} discoveries.",
            self.content.stages.len(),
            self.state.discoveries.len(),
            self.content.discoveries.len()
        ));
        if let Some(stage) = self.active_stage()
            && let Some(progress) = self.state.stages.get(&stage.id)
        {
            outcome.messages.push(format!(
                "{}{}: {}",
                if stage.optional { "Optional: " } else { "" },
                stage.title,
                if progress.accepted {
                    "active"
                } else {
                    "talk to its guide to accept"
                }
            ));
            let guid = if let Some((goal, count)) = stage
                .objectives
                .iter()
                .zip(&progress.counts)
                .find(|(g, n)| **n < g.required)
            {
                outcome
                    .messages
                    .push(format!("{} ({count}/{})", goal.description, goal.required));
                // After the cave, the next conversation is at the farm, not the entrance.
                match goal.trigger {
                    OpeningTrigger::Talk { actor_guid } if progress.accepted => actor_guid,
                    _ => stage.giver_guid,
                }
            } else {
                outcome
                    .messages
                    .push("Objectives complete. Return to the guide to turn in this step.".into());
                stage.turnin_guid
            };
            if let Some(actor) = self.content.actors.iter().find(|a| a.guid == guid) {
                outcome.messages.push(format!(
                    "Guide: {} at {:.1}, {:.1}, {:.1}.",
                    actor.name, actor.position[0], actor.position[1], actor.position[2]
                ));
            }
        } else {
            outcome
                .messages
                .push("Opening story complete. Your progress and rewards are saved.".into());
        }
        outcome.completed_opening = self.complete();
        outcome
    }

    pub fn handle_command(&mut self, command: &str) -> OpeningOutcome {
        let normalized = command.trim().to_ascii_lowercase();
        let words: Vec<&str> = normalized.split_whitespace().collect();
        let command = words.last().copied().unwrap_or("status");
        if matches!(command, "accept" | "turnin") {
            if let Some(stage) = self.active_stage() {
                // Do not bypass the native Yes / Thanks responses with a chat command.
                if stage.id == 910012 || (stage.id == 910011 && command == "turnin")
                    || (stage.id == JOB_CENTER && stage.separate_turnin)
                {
                    return self.status();
                }
                let accepted = self.state.stages.get(&stage.id).is_some_and(|p| p.accepted);
                if command == "accept" && accepted {
                    return self.status();
                }
                if command == "turnin" && !accepted {
                    return OpeningOutcome {
                        messages: vec!["Accept the current step from its guide first.".into()],
                        ..OpeningOutcome::default()
                    };
                }
                let actor = if command == "accept" {
                    stage.giver_guid
                } else {
                    stage.turnin_guid
                };
                return self
                    .on_interaction(actor)
                    .unwrap_or_else(|_| OpeningOutcome {
                        messages: vec![
                            "Move within talking distance of the current guide first.".into(),
                        ],
                        ..OpeningOutcome::default()
                    });
            }
        }
        let mut outcome = self.status();
        if command == "help" {
            outcome.messages.push("Talk to nearby guides to accept and turn in steps. Use real resource objects, equipment, classes and combat; chat cannot complete objectives.".into());
            // A84: the same line as the world's `realm help` (`gameplay.rs`), here before the opening ends.
            outcome.messages.push("Host and testers: realm sc <amount> / realm coins <amount> / realm give <item id> [count] / realm level <1-20> / realm god / realm goto <x> <y> <z>.".into());
        }
        outcome
    }

    fn near_actor(&self, guid: u64) -> bool {
        let Some((zone, position)) = self.location else {
            return false;
        };
        self.content.actors.iter().any(|a| {
            a.guid == guid
                && a.zone_id == zone
                && within(position, a.position, a.interaction_radius)
        })
    }

    /// The first position after a session reset is where the player loaded in. Arriving is not
    /// discovering (R, owner playtest 2026-11-02: a fresh character spawning inside Briarwood
    /// Caverns got its reward and a quarter of the XP bar on load), so a discovery there counts as
    /// found without a message or reward. Walking into any other one still rewards it.
    pub fn on_position(&mut self, zone_id: u32, position: [f32; 3]) -> io::Result<OpeningOutcome> {
        if !valid_position(position) {
            return Err(invalid("invalid opening player position"));
        }
        let arrived = self.location.is_none();
        self.location = Some((zone_id, position));
        let mut found = false;
        if arrived {
            for discovery in &self.content.discoveries {
                if zone_id == discovery.zone_id
                    && within(position, discovery.position, discovery.radius)
                {
                    found |= self.state.discoveries.insert(discovery.id);
                }
            }
        }
        let mut outcome = self.on_event(OpeningEvent::Visit { zone_id, position })?;
        outcome.changed |= found;
        Ok(outcome)
    }

    /// Move the remembered interaction origin without evaluating position
    /// events. Developer relocation uses this so a teleport cannot grant
    /// quests, discoveries or rewards by itself; later real client movement
    /// still follows the normal rules.
    pub fn set_location_without_events(
        &mut self,
        zone_id: u32,
        position: [f32; 3],
    ) -> io::Result<()> {
        if !valid_position(position) {
            return Err(invalid("invalid opening player position"));
        }
        self.location = Some((zone_id, position));
        Ok(())
    }

    pub fn on_interaction(&mut self, actor_guid: u64) -> io::Result<OpeningOutcome> {
        if !self.near_actor(actor_guid) {
            return Ok(OpeningOutcome {
                messages: vec!["Move closer to that opening guide or resource.".into()],
                ..OpeningOutcome::default()
            });
        }
        let actor = self
            .content
            .actors
            .iter()
            .find(|a| a.guid == actor_guid)
            .cloned()
            .ok_or_else(|| invalid("unknown opening actor"))?;
        if let Some(required) = actor.required_profile
            && actor.required_profile != self.selected_profile
        {
            let job = crate::profiles::job_name(required).unwrap_or("the required job");
            return Ok(OpeningOutcome {
                messages: vec![format!("Switch to {job} before using {}.", actor.name)],
                ..OpeningOutcome::default()
            });
        }
        let mut outcome = if let Some(action) = actor.action {
            let event = match action {
                OpeningTrigger::Gather { resource_id } => OpeningEvent::Gather {
                    resource_id,
                    quantity: 1,
                },
                OpeningTrigger::Craft { recipe_id } => OpeningEvent::Craft {
                    recipe_id,
                    quantity: 1,
                },
                _ => OpeningEvent::Interact {
                    actor_id: actor_guid,
                },
            };
            self.on_event(event)?
        } else {
            self.on_event(OpeningEvent::Talk {
                actor_id: actor_guid,
            })?
        };
        outcome.accepted = true;
        Ok(outcome)
    }

    /// Restore equipment/job context on login or after an interaction. An
    /// already equipped Adventurer is not a deliberate Jobs menu selection.
    pub fn sync_profile(&mut self, profile_id: i32) -> io::Result<OpeningOutcome> {
        if profile_id == 1
            && self.state.stages.get(&JOB_CENTER).is_some_and(|p| p.accepted && !p.completed)
        {
            self.selected_profile = Some(profile_id);
            return Ok(OpeningOutcome::default());
        }
        self.on_event(OpeningEvent::ClassSelected { profile_id })
    }

    pub fn on_event(&mut self, event: OpeningEvent) -> io::Result<OpeningOutcome> {
        match event {
            OpeningEvent::Gather {
                resource_id,
                quantity,
            } if resource_id == 0 || !(1..=10_000).contains(&quantity) => {
                return Err(invalid("invalid opening resource event"));
            }
            OpeningEvent::Craft {
                recipe_id,
                quantity,
            } if recipe_id == 0 || !(1..=10_000).contains(&quantity) => {
                return Err(invalid("invalid opening craft event"));
            }
            OpeningEvent::ClassSelected { profile_id } if profile_id <= 0 => {
                return Err(invalid("invalid opening profile event"));
            }
            OpeningEvent::CosmeticEquipped { definition_id }
            | OpeningEvent::Defeat { definition_id }
                if definition_id <= 0 =>
            {
                return Err(invalid("invalid opening definition event"));
            }
            _ => {}
        }
        let mut outcome = OpeningOutcome::default();
        if matches!(
            event,
            OpeningEvent::Gather { .. } | OpeningEvent::Craft { .. }
        ) {
            let authorized = self.content.actors.iter().any(|actor| {
                self.near_actor(actor.guid)
                    && (actor.required_profile.is_none() || actor.required_profile == self.selected_profile)
                    && matches!((&actor.action, &event),
                        (Some(OpeningTrigger::Gather { resource_id: a }), OpeningEvent::Gather { resource_id: b, .. }) if a == b)
                    || self.near_actor(actor.guid)
                        && (actor.required_profile.is_none() || actor.required_profile == self.selected_profile)
                        && matches!((&actor.action, &event),
                            (Some(OpeningTrigger::Craft { recipe_id: a }), OpeningEvent::Craft { recipe_id: b, .. }) if a == b)
            });
            if !authorized {
                return Ok(outcome);
            }
        }
        if let OpeningEvent::Visit { zone_id, position } = event {
            if !valid_position(position) {
                return Err(invalid("invalid opening visit position"));
            }
            self.location = Some((zone_id, position));
            for discovery in &self.content.discoveries {
                if zone_id == discovery.zone_id
                    && within(position, discovery.position, discovery.radius)
                    && self.state.discoveries.insert(discovery.id)
                {
                    outcome.changed = true;
                    outcome
                        .messages
                        .push(format!("Discovered: {}.", discovery.name));
                    if discovery.reward.coins != 0 || !discovery.reward.items.is_empty() {
                        outcome.rewards.push(discovery.reward.clone());
                    }
                }
            }
        }
        if let OpeningEvent::ClassSelected { profile_id } = event {
            self.selected_profile = Some(profile_id);
        }
        let talking_guid = match event {
            OpeningEvent::Talk { actor_id } => Some(actor_id),
            _ => None,
        };
        if talking_guid.is_some_and(|guid| !self.near_actor(guid)) {
            return Ok(outcome);
        }
        if let OpeningEvent::Interact { actor_id } = event {
            if !self.near_actor(actor_id) {
                return Ok(outcome);
            }
        }
        let mut suggest_next = false;
        for stage in self.content.available(&self.state).into_iter().flatten() {
            if stage.id == JOB_CENTER && matches!(event, OpeningEvent::AbilityUsed { .. })
                && self.selected_profile != Some(1)
            {
                continue;
            }
            let progress = self.state.stages.get_mut(&stage.id).expect("validated opening stage");
            Self::advance(stage, progress, event, talking_guid, &mut outcome);
            // Sunspark hands straight into The Way of the Wilds. Don't steer
            // the player away to an unrelated optional task in chat.
            suggest_next |= progress.completed && !(stage.id == JOB_CENTER && stage.separate_turnin);
        }
        if suggest_next {
            if let Some(next) = self.active_stage() {
                let label = if next.optional { "Optional" } else { "Next" };
                outcome.messages.push(format!("{label}: {}. Talk to its guide.", next.title));
            } else {
                outcome.messages.push(
                    "Opening story complete. Explore your discoveries and return safely.".into(),
                );
            }
        }
        outcome.completed_opening = self.complete();
        Ok(outcome)
    }

    fn advance(
        stage: &OpeningStage,
        progress: &mut OpeningProgress,
        event: OpeningEvent,
        talking_guid: Option<u64>,
        outcome: &mut OpeningOutcome,
    ) {
        let native = stage.id == JOB_CENTER && stage.separate_turnin;
        let newly_accepted = !progress.accepted && talking_guid == Some(stage.giver_guid);
        if newly_accepted {
            progress.accepted = true;
            outcome.changed = true;
            outcome.unlock_profiles = stage.unlock_profiles.clone();
            if !native {
                outcome.messages.push(format!("Accepted: {}. {}", stage.title, stage.description));
            }
        }
        if !progress.accepted {
            return;
        }
        let next = progress
            .counts
            .iter()
            .zip(&stage.objectives)
            .position(|(n, g)| *n < g.required);
        for (i, goal) in stage.objectives.iter().enumerate() {
            if progress.counts[i] >= goal.required || !next.is_some_and(|n| stage.allows(n, i)) {
                continue;
            }
            let quantity = match (&goal.trigger, &event) {
                (OpeningTrigger::Talk { actor_guid }, OpeningEvent::Talk { actor_id })
                    if actor_guid == actor_id =>
                {
                    1
                }
                (OpeningTrigger::Interact { actor_guid }, OpeningEvent::Interact { actor_id })
                    if actor_guid == actor_id =>
                {
                    1
                }
                (
                    OpeningTrigger::Gather { resource_id: a },
                    OpeningEvent::Gather {
                        resource_id: b,
                        quantity,
                    },
                ) if a == b => *quantity,
                (
                    OpeningTrigger::Craft { recipe_id: a },
                    OpeningEvent::Craft {
                        recipe_id: b,
                        quantity,
                    },
                ) if a == b => *quantity,
                (
                    OpeningTrigger::Visit {
                        zone_id: a,
                        position: target,
                        radius,
                    },
                    OpeningEvent::Visit {
                        zone_id: b,
                        position,
                    },
                ) if a == b && within(*target, *position, *radius) => 1,
                (
                    OpeningTrigger::Defeat { definition_id: a },
                    OpeningEvent::Defeat { definition_id: b },
                ) if a == b => 1,
                (
                    OpeningTrigger::ClassSelected { profile_id: a },
                    OpeningEvent::ClassSelected { profile_id: b },
                ) if a == b => 1,
                (
                    OpeningTrigger::CosmeticEquipped { definition_id: a },
                    OpeningEvent::CosmeticEquipped { definition_id: b },
                ) if a == b => 1,
                (
                    OpeningTrigger::DungeonCompleted { encounter_id: a },
                    OpeningEvent::DungeonCompleted { encounter_id: b },
                ) if a == b => 1,
                (
                    OpeningTrigger::AbilityUsed { ability_id: a },
                    OpeningEvent::AbilityUsed { ability_id: b },
                ) if a == b => 1,
                _ => 0,
            };
            if quantity > 0 {
                progress.counts[i] = progress.counts[i]
                    .saturating_add(quantity)
                    .min(goal.required);
                outcome.changed = true;
                if !native {
                    outcome.messages.push(format!(
                        "{}: {}/{}.", goal.description, progress.counts[i], goal.required
                    ));
                }
            }
        }
        let done = progress
            .counts
            .iter()
            .zip(&stage.objectives)
            .all(|(n, g)| *n == g.required);
        if done && stage.separate_turnin && next.is_some() {
            return;
        }
        if done && talking_guid == Some(stage.turnin_guid) && !newly_accepted {
            progress.completed = true;
            progress.rewarded = true;
            outcome.changed = true;
            if stage.reward.coins != 0 || !stage.reward.items.is_empty() {
                outcome.rewards.push(stage.reward.clone());
            }
            outcome.completed_title_ids.push(stage.title_id);
            if !native {
                outcome.messages.push(format!("Completed: {}.", stage.title));
            }
        }
    }
}
