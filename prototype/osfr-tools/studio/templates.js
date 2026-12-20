// Studio only. Templates use fight rows verbatim; only placement changes names and positions.
const DungeonTemplates = (() => {
  'use strict';
  const entries = Object.entries;
  const keys = Object.keys;
  const values = Object.values;
  const has = Object.hasOwn;
  const maxActors = 104;
  function check(ok, message) {
    if (!ok) throw new Error(message);
  }
  function name(id) {
    check(typeof id === 'string' && /^[a-z0-9_]{1,64}$/.test(id) && id !== '__proto__', `Invalid fight key: ${id}`);
    return id;
  }
  function position(p) {
    check(Array.isArray(p) && p.length === 3 && p.every(v => Number.isFinite(v) && Math.abs(v) <= 100000),
      'Expected a finite [x, y, z] within the fight coordinate bounds.');
    return p;
  }

  // Fight::build_roster counts named actors once, even if a wave brings them in.
  function capacity(fight) {
    let left = maxActors - keys(fight.actors || {}).length;
    for (const wave of fight.waves || []) {
      const times = wave.repeat?.times ?? 1;
      for (const spawn of wave.spawn) {
        const count = spawn.count ?? 1;
        check(Number.isInteger(times) && times >= 1 && times <= 32 && Number.isInteger(count) && count >= 1 && count <= 32,
          `Wave ${wave.id}: counts and repetitions must be 1–32.`);
        if (!spawn.actor) left -= count * times;
      }
    }
    return left;
  }

  // The director generates actor:, kind: and wave: tags. A shared tag such as
  // "guards" does not belong to one actor just because that actor wears it.
  function roster(f) {
    const members = new Map();
    function add(row, owner, tags) {
      const kind = f.kinds?.[row.definition];
      if (row.definition) tags.push(`kind:${row.definition}`);
      if (row.boss || kind?.boss) tags.push('boss');
      for (const tag of [...tags, ...row.tags || [], ...kind?.tags || [], ...(row.behaviour ?? kind?.behaviour)?.tags || []]) {
        if (!members.has(tag)) members.set(tag, new Set());
        members.get(tag).add(owner);
      }
    }
    for (const [key, row] of entries(f.actors || {})) add(row, row, [`actor:${key}`]);
    for (const wave of f.waves || []) {
      for (const spawn of wave.spawn) add(spawn, wave, [`wave:${wave.id}`]);
    }
    return members;
  }

  // Walk outward from local triggers, never backwards from incidental targets
  // (e.g. a speaker in an objective_done scene). Only wake/summon own helpers.
  // Record typed references while walking so names in dialogue, evidence, preset
  // names, numeric definition IDs, etc. can never be rewritten by substitution.
  function select(f, primary) {
    const tags = roster(f), selected = new Set(), links = [], spots = new Set();
    const actors = {}, kinds = {}, points = {}, freeTags = new Set(), activated = new Set();
    const anchors = new Set();
    const waves = f.waves || [], script = f.script || [];
    const free = f.objectives?.filter(o => o.kind === 'free').map(o => o.target?.tag) ?? f.freeTags ?? [];
    const owns = tag => tags.has(tag) && [...tags.get(tag)].every(row => selected.has(row));
    const link = (obj, field, type = 'tag', prefix = '') => links.push({obj, field, type, prefix});
    function point(obj, field, prefix = '') {
      check(typeof obj[field] === 'string' && obj[field].startsWith(prefix), `Expected a local ${prefix}point for ${field}.`);
      const id = name(obj[field].slice(prefix.length));
      const list = f.points?.[id];
      check(Array.isArray(list) && list.length && list.length <= 64, `Missing or invalid point list: ${id}.`);
      if (!has(points, id)) {
        points[id] = list;
        for (const p of list) spots.add(position(p));
      }
      link(obj, field, 'point', prefix);
    }
    function spot(row) {
      if (typeof row.at === 'string') point(row, 'at');
      else spots.add(position(row.at));
    }
    function activate(obj, field) {
      const tag = obj[field];
      check(tags.has(tag) && tag !== 'boss', `Use an explicit local tag for dormant helpers: ${tag}.`);
      for (const row of tags.get(tag)) {
        check(row.dormant, `Tag ${tag} includes a live actor or wave. Give the dormant helpers their own tag.`);
        activated.add(row);
        actor(entries(f.actors).find(([, a]) => a === row)[0]);
      }
      link(obj, field);
    }
    function stance(s) {
      if (!s) return;
      const move = typeof s.move === 'object' ? s.move : {[s.move]: s};
      if (move.behind) link(move.behind, 'tag');
      if (move.route) point(move.route, 'id');
      if (move.perch) point(move.perch, 'points');
    }
    function trigger(when, brain) {
      check(keys(when).length === 1 && !when.signal, 'Use one local trigger, not a fight-wide signal.');
      const body = values(when)[0];
      if (body?.tag != null) link(body, 'tag');
      if (when.wave_left) link(body, 'wave', 'wave');
      if (when.player_within && !brain) point(body, 'point');
    }
    function rule(r, brain) {
      trigger(r.when, brain);
      for (const cond of r.if || []) {
        if (cond.tag_alive) link(cond.tag_alive, 'tag');
        else check(brain || has(cond, 'chance'), `Rule ${r.id} depends on a global condition.`);
      }
      check(Array.isArray(r.do) && r.do.length && (brain || r.do.length <= 8), `Rule ${r.id} needs 1–8 actions.`);
      for (const step of r.do) {
        if (brain && step === 'yield') continue;
        if (step.on != null) link(step, 'on');
        const actions = keys(step).filter(k => k !== 'on' && k !== 'wait_ms');
        check(actions.length === 1, `Rule ${r.id} needs one action per step.`);
        const action = actions[0], body = step[action];
        switch (action) {
          case 'spawn_wave': {
            const wave = waves.find(w => w.id === body.id);
            check(wave, `Missing wave ${body.id} in rule ${r.id}.`);
            link(body, 'id', 'wave');
            includeWave(wave);
            break;
          }
          case 'drop_power_ups':
            check(body.at, `Rule ${r.id} needs a local drop point.`);
            point(body, 'at');
            break;
          case 'wake': activate(body, 'tag'); break;
          case 'become': activate(body, 'definition'); break;
          case 'summon':
            activate(body, 'kind');
            if (body.tag) link(body, 'tag');
            // fall through: summons and relocations use the same place syntax
          case 'relocate': {
            const field = action === 'summon' ? 'at' : 'to';
            const at = body[field];
            if (at && !['self', 'own', 'target', 'away', 'points', 'ring', 'behind_allies'].includes(at)) {
              point(body, field, brain ? 'point:' : '');
            }
            break;
          }
          case 'heal': case 'status': {
            const field = action === 'heal' ? 'who' : 'to';
            if (body[field] && !['self', 'own', 'target'].includes(body[field])) link(body, field, 'tag', brain ? 'tag:' : '');
            break;
          }
          case 'stance': stance(body); break;
          case 'animation':
          case 'say': case 'set': case 'attack': case 'telegraph': case 'yield':
          case 'leave': case 'revive': case 'target': break;
          default: throw new Error(`Rule ${r.id}: separate global or unsupported action ${action} before copying.`);
        }
      }
    }
    function entity(row) {
      check(row.room == null && row.interact?.goal == null, 'Room or objective binding: choose a self-contained actor.');
      if (row.guarded_by) link(row, 'guarded_by');
      for (const list of [row.tags, row.behaviour?.tags]) {
        for (const [i, tag] of (list || []).entries()) {
          name(tag);
          if (free.includes(tag)) freeTags.add(tag);
          link(list, i, 'label');
        }
      }
      stance(row.behaviour?.stance);
      for (const r of row.behaviour?.rules || []) rule(r, true);
    }
    function definition(row) {
      const id = name(row.definition);
      check(has(f.kinds || {}, id), `Include the local kind ${id} before copying.`);
      link(row, 'definition', 'kind');
      if (!has(kinds, id)) {
        kinds[id] = f.kinds[id];
        entity(kinds[id]);
      }
    }
    function actor(id) {
      check(has(f.actors || {}, name(id)), `Unknown actor ${id}.`);
      if (has(actors, id)) return;
      const row = actors[id] = f.actors[id];
      selected.add(row);
      definition(row);
      entity(row);
      if (typeof row.at === 'string') anchors.add(row.at);
      if (row.at != null) spot(row);
    }
    function includeWave(wave) {
      if (selected.has(wave)) return;
      selected.add(wave);
      check(wave.spawn?.length, `Wave ${wave.id} needs spawns.`);
      for (const row of wave.spawn) {
        check(!!row.actor !== !!row.definition, `Wave ${wave.id} needs either an actor or a definition per spawn.`);
        if (row.actor) {
          check(!wave.repeat && (row.count ?? 1) === 1, `Wave ${wave.id}: a named actor can only enter once.`);
          actor(row.actor);
          link(row, 'actor', 'actor');
        } else definition(row);
        entity(row);
        spot(row);
      }
      if (wave.when && wave.when !== 'manual') trigger(wave.when, false);
    }
    function local(row) {
      const when = row.when || {};
      if (when.wave_left) return waves.some(w => w.id === when.wave_left.wave && selected.has(w));
      // A pickup or spawn point alone is not authority to copy other encounters there.
      if (when.player_within) return anchors.has(when.player_within.point) ||
        row.do?.some(s => owns(s.on) || owns(s.wake?.tag));
      const tag = (when.talked || when.died || when.tag_dead || when.health_below)?.tag;
      return tag && tag !== 'boss' && owns(tag);
    }
    actor(primary);
    let before;
    do {
      before = selected.size;
      for (const r of script) if (!selected.has(r) && local(r)) {
        selected.add(r);
        if (r.when.player_within) anchors.add(r.when.player_within.point);
        rule(r, false);
      }
      for (const w of waves) if (!selected.has(w) && local(w)) includeWave(w);
    } while (before !== selected.size);
    const bundle = {version:1, fightId:f.id ?? f.fightId, primary, actors, kinds, points, freeTags:[...freeTags],
      waves:waves.filter(w => selected.has(w)), script:script.filter(r => selected.has(r)), source:f.source || []};
    for (const w of bundle.waves) {
      check(!w.when || w.when === 'manual' || local(w), `Wave ${w.id} has a global trigger. Bind it to this actor first.`);
    }
    for (const {obj, field, type, prefix} of links) if (type === 'tag') {
      const tag = obj[field];
      check(typeof tag === 'string' && tag.startsWith(prefix) && owns(tag.slice(prefix.length)) &&
        tag !== 'boss' && !freeTags.has(tag.slice(prefix.length)),
        `External tag ${tag}: use a tag private to this bundle.`);
    }
    let origin;
    for (const [id, row] of entries(actors)) {
      const incoming = waves.filter(w => w.spawn.some(s => s.actor === id));
      check(incoming.every(w => selected.has(w)), `${id} belongs to another wave. Copy its trigger instead.`);
      const talk = bundle.script.some(r => tags.get(r.when.talked?.tag)?.has(row));
      if (talk && !(row.interact ?? kinds[row.definition].interact)) {
        check(row.tags?.some(tag => freeTags.has(tag)), `${id} needs a local interaction or a matching free goal.`);
      }
      check(!row.dormant || activated.has(row) || incoming.length, `${id} is dormant. Copy its wake trigger or summoner instead.`);
      const at = row.at ?? incoming[0]?.spawn.find(s => s.actor === id).at;
      check(typeof at !== 'string' || points[at].length === 1, `Actor ${id} needs a single anchor point, not a rotating list.`);
      const p = position(typeof at === 'string' ? points[at][0] : at);
      if (id === primary) origin = p;
    }
    return {bundle, links, spots, origin};
  }

  function capture(fight, actorKey) {
    return structuredClone(select(fight, actorKey).bundle);
  }

  function translate(fight, {spots, origin}, at) {
    const delta = position(at).map((v, i) => v - origin[i]);
    const moved = [];
    for (const p of spots) {
      const q = position(p.map((v, i) => v === origin[i] ? at[i] : +(v + delta[i]).toFixed(6)));
      check(fight.place?.fall_below == null || q[1] > fight.place.fall_below, 'Move higher: part of this bundle is below the fall limit.');
      moved.push(q);
    }
    let i = 0;
    for (const p of spots) p.splice(0, 3, ...moved[i++]);
  }

  function move(fight, actorKey, at) {
    const graph = select(fight, actorKey), b = graph.bundle;
    for (const id of keys(b.points)) {
      const shared = entries(fight.actors).some(([key, a]) => !has(b.actors, key) && a.at === id) ||
        fight.waves?.some(w => !b.waves.includes(w) && (w.when?.player_within?.point === id || w.spawn.some(s => s.at === id))) ||
        fight.script?.some(r => !b.script.includes(r) && (r.when.player_within?.point === id || r.do.some(s => s.drop_power_ups?.at === id))) ||
        fight.objectives?.some(o => o.target?.point === id || o.route === id) || fight.schedule?.route === id;
      check(!shared, `Point ${id} is shared. Give the bundle a private point before moving it.`);
    }
    translate(fight, graph, at);
    return actorKey;
  }

  function allocate(used) {
    const taken = new Set(used);
    return id => {
      let candidate = name(id);
      for (let n = 2; taken.has(candidate); n++) {
        const suffix = `_${n}`;
        candidate = id.slice(0, 64 - suffix.length) + suffix;
      }
      taken.add(candidate);
      return candidate;
    };
  }

  function place(fight, template, at) {
    check(template?.version === 1 && Number.isInteger(template.fightId) && template.fightId > 0 &&
      template.actors && template.kinds && template.points && Array.isArray(template.waves) &&
      Array.isArray(template.script) && Array.isArray(template.freeTags) && Array.isArray(template.source),
      'Expected a complete Studio encounter template (version 1).');
    const copy = structuredClone(template);
    const graph = select(copy, copy.primary), b = graph.bundle;
    check(keys(copy).every(k => has(b, k)) && ['actors','points','kinds','waves','script'].every(k =>
      keys(copy[k]).length === keys(b[k]).length), 'Remove disconnected rows or global encounter data from this template.');
    const remaining = capacity(fight), needed = maxActors - capacity(b);
    check(remaining >= needed, `Roster full: ${remaining} slots left of ${maxActors}; this bundle needs ${needed}. Remove actors or choose another fight.`);
    check((fight.script || []).length + b.script.length <= 32 && (fight.waves || []).length + b.waves.length <= 32,
      'A fight allows at most 32 script rules and 32 waves.');
    translate(fight, graph, at);

    const tags = roster(fight);
    check(!tags.has('boss') || !roster(b).has('boss'), 'This fight already has a boss. Choose a bundle without a boss.');
    if (fight.objectives?.some(o => o.target?.all)) {
      const members = roster(b);
      for (const row of values(b.actors)) {
        if (row.dormant && (row.side ?? b.kinds[row.definition].side) !== 'ally') {
          check(b.script.some(r => r.do.some(s => members.get(s.wake?.tag)?.has(row))),
            'A defeat-all goal cannot count dormant summons. Choose a fight with a scoped goal.');
        }
      }
    }
    // A brain also matches the slug of a model's display name as a tag.
    const slugs = [...values(fight.kinds || {}), ...values(b.kinds)].map(row =>
      (row.name || '').toLowerCase().replace(/[^a-z0-9]/g, '_'));
    const newTag = allocate([...tags.keys(), ...slugs]);
    const ids = {tag:new Map(), actor:new Map(), wave:new Map(), kind:new Map(), point:new Map()};
    for (const tag of b.freeTags) {
      check(fight.objectives?.some(o => o.kind === 'free' && o.target?.tag === tag),
        `Captive needs a matching free goal for tag ${tag}. Set up that goal before placing.`);
      ids.tag.set(tag, tag);
    }
    for (const {obj, field, type} of graph.links) if (type === 'label' && !ids.tag.has(obj[field])) {
      ids.tag.set(obj[field], newTag(obj[field]));
    }
    const waveName = allocate((fight.waves || []).map(w => w.id));
    const ruleName = allocate((fight.script || []).map(r => r.id));
    for (const w of b.waves) {
      check(!ids.wave.has(w.id), `Duplicate wave: ${w.id}`);
      ids.wave.set(w.id, waveName(w.id));
    }
    for (const row of b.script) row.id = ruleName(row.id);
    for (const type of ['actor', 'point', 'kind']) {
      const key = `${type}s`, original = fight[key] || {}, next = allocate(keys(original));
      for (const [id, row] of entries(b[key])) {
        // A definition with instance-local selectors or a goal must stay private.
        const reuse = type === 'kind' && has(original, id) && !row.tags && !row.behaviour?.rules &&
          !row.behaviour?.tags && !row.behaviour?.stance && !fight.objectives?.some(o => o.target?.definition === id) &&
          !graph.links.some(l => l.type === 'tag' && l.obj[l.field] === `${l.prefix}kind:${id}`) &&
          JSON.stringify(original[id]) === JSON.stringify(row);
        ids[type].set(id, reuse ? id : next(id));
      }
    }
    for (const type of ['actor', 'wave', 'kind']) {
      for (const [old, fresh] of ids[type]) ids.tag.set(`${type}:${old}`, `${type}:${fresh}`);
    }
    for (const {obj, field, type, prefix} of graph.links) {
      const id = obj[field].slice(prefix.length);
      const mapped = ids[type === 'label' ? 'tag' : type].get(id);
      check(mapped, `Unresolved ${type} reference ${id}.`);
      obj[field] = prefix + mapped;
    }
    for (const w of b.waves) w.id = ids.wave.get(w.id);
    const patch = {};
    for (const type of ['actor', 'point', 'kind']) {
      const key = `${type}s`;
      patch[key] = {...fight[key]};
      for (const [id, fresh] of ids[type]) if (!has(patch[key], fresh)) patch[key][fresh] = b[key][id];
    }
    const primary = ids.actor.get(b.primary);
    patch.waves = [...fight.waves || [], ...b.waves];
    patch.script = [...fight.script || [], ...b.script];
    patch.source = [...fight.source || [], {kind:'reconstructed',
      evidence:`(R) ${primary} placed from fight ${b.fightId}, actor ${b.primary}. See the original fight for evidence; placement is reconstructed.`}];
    Object.assign(fight, patch);
    return primary;
  }

  return {capture, place, move, capacity};
})();
