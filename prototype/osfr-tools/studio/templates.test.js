const test = require('node:test');
const assert = require('node:assert/strict');
const {readFileSync} = require('node:fs');
const {join} = require('node:path');
const {runInThisContext} = require('node:vm');
const templates = readFileSync(join(__dirname, 'templates.js'), 'utf8');
const {capture, place, move, capacity} = runInThisContext(`${templates}\nDungeonTemplates`);
const fight = id => JSON.parse(readFileSync(join(__dirname, '../data/content/fights', `${id}.json`)));
const saved = value => JSON.parse(JSON.stringify(value));

test('bone piles retain the wisp, warning, timed emergence and private actor links on repeated import', () => {
  const cave = fight(14007), hive = fight(13003);
  const bundle = saved(capture(cave, 'bones_1'));
  assert.deepEqual(bundle.source, cave.source);
  assert.deepEqual(Object.keys(bundle.actors).sort(), ['bones_1', 'spirit_1']);
  assert.deepEqual(bundle.script.map(r => r.id), ['release_1']);
  const before = saved(hive);
  const first = place(hive, bundle, [111, 82, 356]);
  const second = place(hive, bundle, [125, 77, 399]);
  const [a, b] = hive.script.slice(-2);
  assert.notEqual(first, second);
  assert.notEqual(a.id, b.id);
  assert.notEqual(a.do[1].wake.tag, b.do[1].wake.tag);
  assert.equal(hive.actors[second].pose.effect, 16);
  assert.equal(b.when.talked.tag, `actor:${second}`);
  assert.equal(b.do[0].on, b.when.talked.tag);
  assert.equal(b.do[1].wait_ms, 2300);
  const spirit = hive.actors[b.do[1].wake.tag.slice(6)];
  assert.deepEqual(spirit.at, [125, 77, 399]);
  assert.equal(spirit.dormant, true);
  assert.deepEqual(hive.kinds[spirit.definition], cave.kinds.lost_explorer);
  assert.deepEqual(hive.objectives, before.objectives);
  assert.deepEqual(hive.rewards, before.rewards);
  assert.deepEqual(hive.source.slice(0, before.source.length), before.source);
  assert.match(hive.source.at(-1).evidence, /^\(R\).*14007.*bones_1/);
  assert.deepEqual(bundle, capture(cave, 'bones_1'));
});

test('summons and tag_alive use a distinct pool of four helpers, including on tag and kind collisions', () => {
  const hive = fight(13003), cave = fight(14007);
  const original = saved(hive.actors.tunnel_1);
  const tunnel = place(hive, capture(hive, 'tunnel_1'), [110, 81, 357]);
  const brood = hive.actors[tunnel].behaviour.rules[1];
  const tag = brood.do[0].summon.kind;
  assert.equal(brood.if[0].tag_alive.tag, tag);
  assert.notEqual(tag, 'brood_1');
  const drones = Object.values(hive.actors).filter(a => a.tags?.includes(tag));
  assert.equal(drones.length, 4);
  assert.ok(drones.every(a => a.dormant));
  assert.deepEqual(drones[0].at, [110, 81, 358.5]);
  assert.deepEqual(hive.actors.tunnel_1, original);
  hive.kinds.frog_log = hive.kinds.bixie_tunnel;
  const log = place(hive, capture(cave, 'tunnel'), [120, 81, 357]);
  const frog = hive.actors[log];
  assert.notEqual(frog.behaviour.rules[1].do[0].summon.kind, tag);
  assert.equal(hive.kinds[frog.definition].death_effect_id, 16297);
  assert.equal(hive.kinds.frog_log.death_effect_id, 16302);
});

test('moving a full roster translates linked actors without duplicating rules or stranding the spirit', () => {
  const cave = fight(14007), before = saved(cave);
  assert.equal(capacity(cave), 0);
  assert.throws(() => place(cave, capture(cave, 'bones_1'), [100, 35, 200]), /0 slots left/);
  assert.throws(() => move(cave, 'bones_1', [100, 26, 200]), /fall limit/);
  assert.deepEqual(cave, before);
  assert.equal(move(cave, 'bones_1', [231, 32, 291]), 'bones_1');
  before.actors.bones_1.at = before.actors.spirit_1.at = [231, 32, 291];
  assert.deepEqual(cave, before);
});

test('proximity owns local wave chain and pickups, not objective dialogue; wave and point collisions are isolated', () => {
  const source = fight(13003), target = fight(13035);
  const b = saved(capture(source, 'speaker'));
  assert.ok(!b.script.some(r => r.when.objective_done));
  assert.deepEqual(b.waves.map(w => w.id), ['w1', 'w2', 'w3']);
  target.points.speaker = [[8, 9, 10]];
  const remaining = capacity(target);
  place(target, b, [123.1, 82.48, 377.1]);
  const [first, second, third] = target.waves.slice(-3);
  assert.notEqual(first.id, 'w1');
  assert.equal(second.when.wave_left.wave, first.id);
  assert.equal(third.when.wave_left.wave, second.id);
  assert.deepEqual(target.points.speaker, [[8, 9, 10]]);
  assert.deepEqual(target.points[first.when.player_within.point], [[123.1, 82.48, 377.1]]);
  assert.deepEqual(first.spawn[0].at, [121.1, 82.13, 383.1]);
  const drops = target.script.find(r => r.id === 'power_ups');
  assert.equal(drops.when.wave_left.wave, first.id);
  assert.deepEqual(target.points[drops.do[1].drop_power_ups.at][0], [126.61, 82.13, 376.62]);
  assert.equal(capacity(target), remaining - 12);
  assert.deepEqual(capture(fight(13002), 'g1').waves, []); // shared guards do not own the encounter
});

test('manual waves remap named actors, while an unrelated proximity trigger at a spawn point stays outside', () => {
  const source = fight(14007), target = fight(13003);
  source.points.pool = [[237, 31, 291]];
  source.actors.helper = {definition:'giant_toad'};
  source.script.find(r => r.id === 'release_1').do.push(
    {animation:{id:5021}, on:'actor:bones_1'}, {spawn_wave:{id:'w1'}, wait_ms:4600});
  source.waves = [
    {id:'w1', spawn:[{actor:'helper', at:'pool'}]},
    {id:'other', when:{player_within:{point:'pool'}}, spawn:[{definition:'swamp_cray', at:'pool'}]}
  ];
  target.actors.helper = target.actors.g1;
  const bundle = capture(source, 'bones_1');
  assert.deepEqual(bundle.waves.map(w => w.id), ['w1']);
  assert.throws(() => move(source, 'bones_1', [100, 40, 200]), /shared/);
  const before = capacity(target);
  place(target, bundle, [100, 40, 200]);
  const wave = target.waves.at(-1);
  assert.notEqual(wave.id, 'w1');
  const copied = target.script.at(-1);
  assert.equal(copied.do.at(-2).on, copied.when.talked.tag);
  assert.equal(copied.do.at(-2).animation.id, 5021);
  assert.equal(copied.do.at(-1).wait_ms, 4600);
  assert.equal(target.script.at(-1).do.at(-1).spawn_wave.id, wave.id);
  assert.notEqual(wave.spawn[0].actor, 'helper');
  assert.equal(target.actors[wave.spawn[0].actor].definition, 'giant_toad');
  assert.deepEqual(target.points[wave.spawn[0].at], [[101, 40.96, 202]]);
  assert.equal(capacity(target), before - 3);
});

test('captives preserve rise animation and private thank-you, but cannot invent a free goal', () => {
  const hive = fight(13003), bundle = capture(hive, 'captive_1');
  assert.throws(() => place(fight(13002), bundle, [100, 32, 200]), /free goal/);
  const key = place(hive, bundle, [114, 81, 352]);
  const thanks = hive.script.at(-1);
  assert.deepEqual(hive.actors[key].pose, {animation:1152, effect:2, rise_animation:1403});
  assert.ok(hive.actors[key].tags.includes('captive'));
  assert.ok(hive.actors[key].tags.includes(thanks.when.talked.tag));
  assert.notEqual(thanks.when.talked.tag, 'captive_1');
  assert.equal(thanks.do[0].on, thanks.when.talked.tag);
});

test('imports cannot bind to unrelated destination actors, smuggle global actions, or partially mutate a fight', () => {
  const target = fight(13003), before = saved(target), cave = fight(14007);
  const b = capture(cave, 'bones_1');
  const reject = (mutate, reason) => {
    const bad = saved(b);
    mutate(bad);
    assert.throws(() => place(target, bad, [110, 81, 357]), reason);
    assert.deepEqual(target, before);
  };
  reject(b => b.script[0].do[0].on = 'speaker', /External tag speaker/);
  reject(b => b.script[0].do.push({credit:{id:'main'}}), /action credit/);
  reject(b => b.actors.spirit_1.at[0] = null, /finite/);
  reject(b => delete b.kinds.lost_explorer, /kind lost_explorer/);
  reject(b => b.script.push({id:'cross', when:{fight_started:{}}, do:[{win:{}}]}), /disconnected/);
  assert.throws(() => capture(cave, 'spirit_1'), /wake trigger/);
});
