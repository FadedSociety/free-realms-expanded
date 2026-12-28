//! T892: camp enemies. The Legacy overworld spawns that `npc_spawns_extra.json` draws as friendly
//! NPC actors although they are enemies (Sandscale, Skullz, cultists, crays, widows, ...) fight
//! through the field enemy system instead: hostile name, fightable, respawning.
//!
//! `field_camps.json` lists camps. A camp names an `enemies.json` definition (stats and the
//! kill-credit definition id), a level, the field policy (respawn, aggro, leash, behaviour,
//! drop table) and the `spawn_guid` of every body it takes over. Each body keeps its position,
//! heading and name from `npc_spawns_extra.json`, so there is one placement store, and wears the
//! definition's model (and texture) when its own differs: the catalogue is the kind's look
//! (rc-0136: a body bound to the wolf-den prop drew a 'dog house' that bit). The
//! field GUID is the body's GUID, so the passive copy is hidden by the same exclusion that hides
//! `field_enemies.json` rows (`Gameplay` excludes `field_guids`). Rows are expanded into the
//! rows `field_enemies.json` produces and then validated by the same code
//! (`build_field_enemy`), so level scaling, the combat marker and the GUID checks are shared.
use super::field_content::check_sources;
use super::*;

const FILE: &str = "field_camps.json";
const MAX_CAMPS: usize = 256;
const MAX_MEMBERS: usize = 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CampFile {
    schema_version: u32,
    camps: Vec<Camp>,
    nekark: Option<Reef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reef {
    sites: [Site; 11],
    source: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Site {
    original: u64,
    definition_id: i32,
    name: String,
    name_id: i32,
    at: [f32; 3],
    heading: f32,
    reach: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::encounter) enum CampView {
    Ordinary,
    Visitor,
    Shore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShoreFight {
    definition_id: i32,
    quests: Vec<u32>,
    behaviour: String,
    #[serde(default)]
    passive_outside: bool,
    revealed: Option<Revealed>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revealed {
    quest: u32,
    definition_id: i32,
    behaviour: String,
}

#[derive(Clone)]
pub(in crate::encounter) struct StoryCamp {
    bubbles: bool,
    members: Vec<u64>,
    quests: Vec<u32>,
    reveal_quest: Option<u32>,
}

// Distinct shared health and target identities. Keep both exact in the Lua client.
fn story_guid(guid: u64) -> u64 {
    guid | (1 << 48)
}

fn revealed_guid(guid: u64) -> u64 {
    guid | (1 << 49)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Camp {
    id: String,
    /// `enemies.json` definition `id`.
    definition: String,
    level: u32,
    respawn_seconds: u32,
    aggro_range: f32,
    leash_radius: f32,
    /// A `behaviours.json` preset name.
    behaviour: String,
    shore_fight: Option<ShoreFight>,
    /// A `power_ups.json` drop table id; absent drops nothing.
    #[serde(default)]
    power_up_table: Option<String>,
    members: Vec<u64>,
    /// EV: an `event_calendar.json` key for the whole camp; absent follows each member's body.
    #[serde(default)]
    live_event: Option<String>,
    source: Vec<serde_json::Value>,
    /// Owner 2026-11-12 (`FieldActor`): every member's click opens `instance`'s start card.
    #[serde(default)]
    instance_enemy: bool,
    /// Owner 2026-11-12: whether the camp's members notice and chase players in the overworld.
    #[serde(default = "super::attacks_in_overworld")]
    attacks_in_overworld: bool,
    #[serde(default)]
    instance: Option<u64>,
}

/// The slice of `enemies.json` a camp needs (the catalogue loader in `enemies.rs` is stricter and
/// private to that module).
#[derive(Deserialize)]
struct DefinitionFile {
    definitions: Vec<Definition>,
}

#[derive(Deserialize)]
struct Definition {
    id: String,
    kind: String,
    definition_id: i32,
    model_id: i32,
    #[serde(default)]
    texture_alias: String,
    name_string_id: i32,
    level: Option<u32>,
    max_health: u32,
    damage: u32,
    boss: bool,
}

/// The slice of `npc_spawns_extra.json` a camp needs: the body that becomes the enemy.
#[derive(Deserialize)]
struct BodyFile {
    records: Vec<Body>,
}

#[derive(Deserialize)]
struct Body {
    spawn_guid: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    model_id: i32,
    #[serde(default)]
    name_string_id: Option<i32>,
    #[serde(default)]
    texture_alias: String,
    position: [f32; 3],
    #[serde(default)]
    heading: Option<f32>,
    #[serde(default)]
    capture_match: Option<serde_json::Value>,
    /// EV: the body's event: an event camp's enemies stand only while it runs.
    #[serde(default)]
    live_event: Option<String>,
}

/// The shared combat marker row of `field_enemies.json`.
#[derive(Deserialize)]
struct SharedMarker {
    #[serde(default)]
    combat_marker: Option<Notification>,
}

fn read<T: for<'a> Deserialize<'a>>(path: &Path, max_bytes: u64) -> io::Result<T> {
    let refuse = |why: &dyn std::fmt::Display| invalid(&format!("{}: {why}", path.display()));
    if fs::metadata(path).map_err(|e| refuse(&e))?.len() > max_bytes {
        return Err(refuse(&"file too large"));
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| refuse(&e))?).map_err(|e| refuse(&e))
}

impl EncounterEngine {
    pub(crate) fn hide_other_camp_view(
        &self,
        journal: Option<&crate::quest_engine::QuestEngine>,
        hidden: &mut BTreeSet<u64>,
    ) {
        nekark::filter(journal, hidden);
        for camp in &self.content.story_camps {
            let active = |id: u32| journal.and_then(|q| q.progress(id)).is_some_and(|p| p.field_active(id));
            let eligible = camp.quests.iter().any(|&id| active(id));
            let revealed = camp.reveal_quest.is_some_and(active);
            for &guid in &camp.members {
                if eligible || revealed { hidden.insert(guid); }
                if !eligible || revealed { hidden.insert(story_guid(guid)); }
                if camp.reveal_quest.is_some() && !revealed { hidden.insert(revealed_guid(guid)); }
                if !eligible && camp.bubbles {
                    hidden.extend(CrayBubble::ids(story_guid(guid)));
                }
            }
        }
    }

    /// Add the camp enemies of `directory/field_camps.json` to the loaded field enemies. A content
    /// directory without the file has no camps. Load after [`Self::load_field_enemies`] (which
    /// replaces the field rows) and [`Self::load_behaviours`]; every refusal leaves the engine as
    /// it was, and loading the same camps twice is refused by the duplicate-GUID check.
    pub fn load_field_camps(&mut self, directory: &Path) -> io::Result<()> {
        let path = directory.join(FILE);
        if !path.is_file() {
            return Ok(());
        }
        let file: CampFile = read(&path, 256 * 1024)?;
        if file.schema_version != 1
            || file.camps.len() > MAX_CAMPS
            || file.camps.iter().map(|c| c.members.len()).sum::<usize>() > MAX_MEMBERS
        {
            return Err(invalid("unsupported field camp content"));
        }
        let definitions: DefinitionFile = read(&directory.join("enemies.json"), 1 << 20)?;
        let bodies: BodyFile = read(&directory.join("npc_spawns_extra.json"), 16 << 20)?;
        let marker: SharedMarker = read(&directory.join("field_enemies.json"), 1 << 20)?;
        let bodies: BTreeMap<u64, Body> = bodies
            .records
            .into_iter()
            .map(|body| (body.spawn_guid, body))
            .collect();
        let mut guids = self.claimed_guids();
        guids.extend(self.field_sim.enemies.iter().map(|f| f.actor.guid));
        let mut areas = BTreeSet::new();
        let mut ids = BTreeSet::new();
        let mut field = Vec::new();
        let mut story_camps = Vec::new();
        for camp in file.camps {
            if camp.id.is_empty()
                || camp.id.len() > 120
                || camp.id.chars().any(char::is_control)
                || !ids.insert(camp.id.clone())
                || camp.members.is_empty()
            {
                return Err(invalid("invalid field camp"));
            }
            check_sources("field camp", &camp.source)?;
            let definition = definitions
                .definitions
                .iter()
                .find(|d| d.id == camp.definition)
                .filter(|d| !d.boss)
                .ok_or_else(|| invalid("field camp needs a non-boss enemy definition"))?;
            if let Some(shore) = &camp.shore_fight
                && (shore.quests.is_empty() || shore.quests.contains(&0)
                    || shore.revealed.as_ref().is_some_and(|r| r.quest == 0 || shore.quests.contains(&r.quest)))
            {
                return Err(invalid("a shore fight needs a story quest"));
            }
            for &guid in &camp.members {
                let body = bodies
                    .get(&guid)
                    .filter(|body| body.capture_match.is_none())
                    .ok_or_else(|| invalid("field camp member is not a drawn extras body"))?;
                let (model_id, texture_alias) = if body.model_id == definition.model_id {
                    (body.model_id, &body.texture_alias)
                } else {
                    (definition.model_id, &definition.texture_alias)
                };
                let actor = FieldActor {
                    actor: Actor {
                        guid,
                        definition_id: definition.definition_id,
                        model_id,
                        name_id: body.name_string_id.unwrap_or(definition.name_string_id),
                        name: body.name.clone().unwrap_or_else(|| definition.kind.clone()),
                        texture_alias: texture_alias.clone(),
                        position: body.position,
                        heading: body.heading,
                        max_health: definition.max_health,
                        damage: definition.damage,
                        level: camp.level,
                        boss: false,
                        stages: Vec::new(),
                        summon_below_percent: None,
                        skittish: false,
                        scale: self.scale.catalogue().by_kind(definition.definition_id)
                            .and_then(|kind| kind.scale),
                        behaviour: Some(camp.behaviour.clone().into()),
                        power_up_table: camp.power_up_table.clone(),
                        live_event: camp.live_event.clone().or_else(|| body.live_event.clone()),
                        ..Default::default()
                    },
                    respawn_seconds: Some(camp.respawn_seconds),
                    aggro_range: Some(camp.aggro_range),
                    level_band: None,
                    spawn_area: None,
                    leash_radius: Some(camp.leash_radius),
                    region: None,
                    zone_id: self.content.world.zone_id,
                    quest_ids: Vec::new(),
                    combat_marker: MarkerSetting::Shared,
                    source: serde_json::Value::Null,
                    instance_enemy: camp.instance_enemy,
                    attacks_in_overworld: camp.attacks_in_overworld,
                    instance: camp.instance,
                };
                if let Some(shore) = &camp.shore_fight {
                    // A revealed disguise needs its own shared life. The two investigators
                    // and a visitor may all stand at the same camp at the same time.
                    let first = (story_guid(guid), shore.definition_id, shore.quests.as_slice(), &shore.behaviour);
                    let revealed = shore.revealed.as_ref().map(|r| {
                        (revealed_guid(guid), r.definition_id, std::slice::from_ref(&r.quest), &r.behaviour)
                    });
                    for (id, kind, quests, behaviour) in std::iter::once(first).chain(revealed) {
                        let stats = definitions.definitions.iter().find(|d| d.definition_id == kind && !d.boss)
                            .ok_or_else(|| invalid("shore fight needs creature stats"))?;
                        let mut story = actor.clone();
                        story.actor.max_health = stats.max_health;
                        story.actor.damage = stats.damage;
                        story.actor.guid = id;
                        story.actor.definition_id = kind;
                        story.actor.level = stats.level.unwrap_or(camp.level);
                        story.actor.model_id = stats.model_id;
                        story.actor.name.clone_from(&stats.kind);
                        story.actor.name_id = stats.name_string_id;
                        story.actor.texture_alias.clone_from(&stats.texture_alias);
                        story.actor.scale = self.scale.catalogue().by_kind(kind).and_then(|k| k.scale);
                        story.actor.behaviour = Some(behaviour.clone().into());
                        story.quest_ids.extend_from_slice(quests);
                        story.attacks_in_overworld = true;
                        story.instance_enemy = false;
                        story.instance = None;
                        story.leash_radius = Some(32.0);
                        let mut enemy = self.build_field_enemy(story, &mut guids, &mut areas, marker.combat_marker)?;
                        enemy.camp_view = CampView::Shore;
                        field.push(enemy);
                    }
                    if shore.passive_outside { continue; }

                }
                let mut enemy = self.build_field_enemy(actor, &mut guids, &mut areas, marker.combat_marker)?;
                if let Some(shore) = &camp.shore_fight {
                    enemy.camp_view = CampView::Visitor;
                    enemy.quest_ids.clone_from(&shore.quests);
                    if let Some(r) = &shore.revealed { enemy.quest_ids.push(r.quest); }
                }
                field.push(enemy);
            }
            if let Some(shore) = camp.shore_fight {
                story_camps.push(StoryCamp {
                    members: camp.members, quests: shore.quests, bubbles: shore.definition_id == 944_731,
                    reveal_quest: shore.revealed.map(|r| r.quest),
                });
            }
        }
        if let Some(reef) = file.nekark {
            check_sources("Western Shores", &reef.source)?;
            let first = self.field_sim.enemies.len() + field.len();
            for (i, site) in reef.sites.into_iter().enumerate() {
                let number = [8, 9, 10, 7, 6, 4, 5, 1, 3, 2, 0][i];
                let stats = definitions.definitions.iter().find(|d| d.definition_id == site.definition_id && !d.boss)
                    .ok_or_else(|| invalid("missing Western Shores definition"))?;
                if site.name_id != 5_101_119 + number || (number == 0) != (site.definition_id == 944_740)
                    || !bodies.get(&site.original).is_some_and(|b| b.model_id == stats.model_id)
                {
                    return Err(invalid("invalid Western Shores site"));
                }
                let actor = FieldActor {
                    actor: Actor {
                        guid: nekark::BODY + (i as u64 + 1) % 11,
                        definition_id: site.definition_id, model_id: stats.model_id,
                        name: site.name, name_id: site.name_id, texture_alias: stats.texture_alias.clone(),
                        position: site.at, heading: Some(site.heading), scale: Some(1.),
                        max_health: stats.max_health, damage: stats.damage,
                        level: stats.level.ok_or_else(|| invalid("missing Western Shores level"))?,
                        behaviour: Some(stats.id.clone().into()), ..Default::default()
                    },
                    respawn_seconds: Some(90), aggro_range: Some(site.reach),
                    level_band: None, spawn_area: None, leash_radius: Some(32.), region: None,
                    zone_id: self.content.world.zone_id, quest_ids: vec![nekark::QUEST],
                    combat_marker: MarkerSetting::Shared, source: serde_json::Value::Null,
                    instance_enemy: false, attacks_in_overworld: true, instance: None,
                };
                let mut f = self.build_field_enemy(actor, &mut guids, &mut areas, marker.combat_marker)?;
                f.camp_view = CampView::Shore;
                field.push(f);
            }
            self.field_sim.nekark = Some(nekark::Run { first, watching: false, ready_at: 0 });
        }
        Arc::make_mut(&mut self.content).story_camps.extend(story_camps);
        Arc::make_mut(&mut self.content).field_sites.extend(
            field
                .iter()
                .map(|f| (f.actor.definition_id, f.actor.guid, f.actor.position, f.instance)),
        );
        self.field_sim.enemies.extend(field);
        self.bind_skirmishes()?;
        self.rebuild_behaviours()
    }
}
