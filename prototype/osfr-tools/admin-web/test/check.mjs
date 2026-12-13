// Checks for the admin panel, no browser needed: `node prototype/osfr-tools/admin-web/test/check.mjs`.
// 1. every module under js/ loads; 2. api.js has exactly the contract's routes (PLAN section 7, plus the login
// challenge and logout the gateway added); 3. the mock answers every route with the served fields; 4. the Ed25519
// sign-in matches Node's own signer; 5. the command bar reads commands back; 6. permission greying;
// 7. no HTML parsing of data and no requests to other hosts.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, dirname, relative, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createPrivateKey, createPublicKey, sign, randomBytes } from 'node:crypto';
import assert from 'node:assert/strict';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const walk = (d) => readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? walk(join(d, f)) : [join(d, f)]));
const files = walk(root).filter((f) => !relative(root, f).startsWith(`test${sep}`));
const load = (rel) => import(pathToFileURL(join(root, rel)));
let checks = 0;
const ok = (cond, msg) => { assert.ok(cond, msg); checks++; };

// 1. Every module loads.
for (const f of files.filter((f) => f.endsWith('.js'))) await import(pathToFileURL(f));
checks++;

// 2. Routes match the contract exactly (path parameter names normalised to {id}); job edits, undo by key, id names
// and the powers' state came with the integration (api-served.md).
const CONTRACT = `
POST /admin/api/login/challenge
POST /admin/api/login
POST /admin/api/logout
GET /admin/api/me
GET /admin/api/status
GET /admin/api/players/online
GET /admin/api/players
GET /admin/api/players/{character_id}
GET /admin/api/players/{id}/inventory
POST /admin/api/players/{id}/inventory/add
POST /admin/api/players/{id}/inventory/remove
POST /admin/api/players/{id}/coins
POST /admin/api/players/{id}/quests
POST /admin/api/players/{id}/jobs
POST /admin/api/undo
GET /admin/api/names
GET /admin/api/powers
POST /admin/api/players/{id}/moderate
POST /admin/api/players/{id}/notes
POST /admin/api/players/{id}/move
POST /admin/api/powers
GET /admin/api/items
GET /admin/icon/{item_id}
GET /admin/api/mail/jobs
POST /admin/api/mail
GET /admin/api/players/{id}/mail
POST /admin/api/announce
GET /admin/api/audit
GET /admin/api/map/{zone}
GET /admin/api/events
GET /admin/api/gifts
POST /admin/api/gifts/send
GET /admin/api/gifts/codes
POST /admin/api/gifts/codes
POST /admin/api/gifts/codes/revoke
POST /admin/api/gifts/offers`.trim().split('\n').map((l) => l.replace('{character_id}', '{id}'));
const { ROUTES, MOCK_FILES, api, signChallenge, detectMode, isMock } = await load('js/api.js');
assert.deepEqual(Object.values(ROUTES).map(([m, p]) => `${m} ${p}`).sort(), [...CONTRACT].sort(), 'api.js routes differ from the contract');
ok(Object.keys(ROUTES).length === CONTRACT.length, 'one name per route');
for (const name of Object.keys(ROUTES)) ok(name in api || ['loginChallenge', 'login', 'logout', 'icon', 'events'].includes(name), `api.${name} is missing`);

// A static host, a gateway outage and an HTML fallback must never turn real edits into preview successes.
const originalFetch = globalThis.fetch;
try {
  globalThis.location = { search: '' };
  for (const reply of [() => new Response('', { status: 404 }), () => new Response('<html>offline</html>'),
    () => { throw new TypeError('offline'); }]) {
    globalThis.fetch = async (url) => url instanceof URL ? new Response('{}') : reply();
    await detectMode();
    ok(!isMock(), 'unreachable gateway must stay live');
    await assert.rejects(api.me(), /404|Invalid admin API response|did not answer/);
    await assert.rejects(api.coins(1, 'give', 10), /404|Invalid admin API response|did not answer/);
  }
} finally {
  globalThis.fetch = originalFetch;
  delete globalThis.location;
}

// 3. The mock answers every route with the served fields.
const { createMock } = await load('js/mock.js');
const data = Object.fromEntries(MOCK_FILES.map((f) => [f, JSON.parse(readFileSync(join(root, 'mock', `${f}.json`), 'utf8'))]));
const mock = createMock(data);
const has = (obj, keys, what) => keys.forEach((k) => ok(obj && k in obj, `${what} lacks ${k}`));
const call = (name, params = {}, query = {}, body) => mock.handle(name, params, query, body);
const online = await call('online');
const pip = online.find((p) => p.name === 'Pip Mossberry');
ok(pip, 'Pip Mossberry is online in the mock');
const id = { id: pip.character_id };
const ch = await call('loginChallenge', {}, {}, { account: 'marigold' });
has(ch, ['nonce', 'server_id', 'expires_s'], 'login challenge');
has(await call('login', {}, {}, { account: 'marigold', nonce: ch.nonce, public_key: '', signature: '' }), ['token', 'csrf', 'staff', 'expires'], 'login');
has(await call('me'), ['name', 'role', 'permissions', 'csrf'], 'me');
const st = await call('status');
has(st, ['online', 'uptime_s', 'tick_ms', 'memory_mb', 'content', 'saves_ok'], 'status');
has(st.tick_ms, ['mean', 'max'], 'status.tick_ms');
has(pip, ['character_id', 'name', 'account', 'role', 'zone', 'zone_name', 'position', 'job', 'level', 'session_s', 'client'], 'online row');
const list = await call('players', {}, { q: 'pip' });
has(list, ['total', 'page', 'page_size', 'rows'], 'players');
has(list.rows[0], ['character_id', 'name', 'account', 'role', 'online', 'last_seen', 'created', 'muted', 'banned'], 'players row');
ok(list.rows[0].name === 'Pip Mossberry' && list.total === 2, 'search "pip" finds Pip and Pippa, Pip first');
ok((await call('players', {}, { q: 'pmsb' })).rows.some((p) => p.name === 'Pip Mossberry'), 'fuzzy search matches letters in order');
ok((await call('players', {}, { q: String(pip.character_id) })).rows[0]?.name === 'Pip Mossberry', 'a number finds the character id');
const muted = await call('players', {}, { muted: 1 });
ok(muted.total > 0 && muted.total < data.players.length && muted.rows.every((p) => p.muted), 'muted=1 lists only muted players');
const prof = await call('profile', id);
has(prof, ['identity', 'location', 'coins', 'jobs', 'quests', 'mounts', 'pets', 'collections_n', 'sanctions', 'moderation', 'notes'], 'profile');
has(prof.sanctions, ['muted', 'muted_until', 'banned', 'banned_until'], 'profile.sanctions');
const inv = await call('inventory', id);
has(inv, ['bags', 'equipped'], 'inventory');
has(inv.bags[0], ['slot', 'item_id', 'name', 'count', 'icon'], 'inventory row');
const items = await call('items', {}, { q: 'ore' });
has(items[0], ['item_id', 'name', 'icon'], 'items row');
const added = await call('addItem', id, {}, { item_id: items[0].item_id, count: 3 });
ok(added.bags.some((b) => b.item_id === items[0].item_id), 'add puts the item in the bags');
ok(typeof added.undo === 'string', 'an edit answers with its undo key');
ok(!(await call('undo', {}, {}, { undo: added.undo })).bags.some((b) => b.item_id === items[0].item_id && b.count >= 3), 'undo takes the add back');
await assert.rejects(call('undo', {}, {}, { undo: added.undo }), (e) => e.status === 409);
await call('addItem', id, {}, { item_id: items[0].item_id, count: 3 });
ok(!(await call('removeItems', id, {}, { items: [{ item_id: items[0].item_id, count: 'all' }] })).bags.some((b) => b.item_id === items[0].item_id), 'remove all takes it out');
ok((await call('coins', id, {}, { op: 'set', amount: 10 })).coins === 10, 'coins set');
await assert.rejects(call('coins', id, {}, { op: 'take', amount: 11 }), /only 10 coins/);
const fresh = data.quests.find((q) => ![...prof.quests.active, ...prof.quests.done].includes(q.quest_id)).quest_id;
has(await call('quests', id, {}, { op: 'grant', quest_id: fresh }), ['active', 'done'], 'quests');
const warned = await call('moderate', id, {}, { op: 'warn', reason: 'test' });
has(warned, ['op', 'row', 'moderation'], 'moderate');
ok(warned.row.after.delivered === true && warned.moderation[0].action === 'warn', 'a warning reaches an online player and heads the history');
await assert.rejects(call('moderate', id, {}, { op: 'warn' }), /reason/);
await assert.rejects(call('moderate', id, {}, { op: 'unmute' }), (e) => e.status === 409);
const forever = await call('moderate', id, {}, { op: 'mute' });
ok(forever.row.after.sanctions.muted_until >= 1e15, 'a mute without minutes lasts until lifted');
ok((await call('moderate', id, {}, { op: 'jail', reason: 'x' })).row.after.jailed === true, 'jail holds the player');
ok((await call('powerState')).state.jailed.includes(pip.character_id), 'the powers state lists the jailed');
ok((await call('moderate', id, {}, { op: 'release' })).row.action === 'release', 'release lets go');
const marigold = data.players.find((p) => p.name === 'Marigold Sunvale');
await assert.rejects(call('moderate', { id: marigold.character_id }, {}, { op: 'kick' }), (e) => e.status === 403);
const notes = await call('notes', id, {}, { text: 'hello' });
ok(notes[0].after.text === 'hello', 'notes come back newest first');
has(await call('move', id, {}, { op: 'goto' }), ['zone', 'zone_name', 'position'], 'move');
const froze = await call('powers', {}, {}, { op: 'freeze', target: pip.character_id });
has(froze, ['state', 'message'], 'powers');
has(froze.state, ['character_id', 'invisible', 'spectating', 'following', 'flying', 'frozen', 'jailed'], 'powers state');
ok(froze.state.frozen.includes(pip.character_id), 'freeze lists the player');
has(await call('names'), ['jobs', 'quests'], 'names');
has(await call('jobs', id, {}, { job_id: prof.jobs[0].job, xp: 100 }), ['jobs', 'undo'], 'jobs');
// rc-0136: the panel gives a job as its trainer does and switches to it; Complete is not Grant.
const newJob = [43, 48, 120].find((j) => !prof.jobs.some((x) => x.job === j));
const learned = await call('jobs', id, {}, { job_id: newJob, op: 'learn', active: true });
ok(learned.jobs.some((j) => j.job === newJob && j.active) && typeof learned.undo === 'string', 'learn with active gives the job and switches to it');
await assert.rejects(call('jobs', id, {}, { job_id: newJob, op: 'learn' }), /already/);
const back = prof.jobs[0].job;
ok((await call('jobs', id, {}, { job_id: back, op: 'activate' })).jobs.find((j) => j.job === back).active, 'activate switches back');
await assert.rejects(call('jobs', id, {}, { job_id: 999, op: 'activate' }), /not learned/);
const untouched = data.quests.find((q) => ![...prof.quests.active, ...prof.quests.done].includes(q.quest_id) && q.quest_id !== fresh).quest_id;
ok((await call('quests', id, {}, { op: 'complete', quest_id: untouched })).done.includes(untouched), 'complete works on a quest never granted');
await assert.rejects(call('quests', id, {}, { op: 'complete', quest_id: untouched }), /already done/);
const drawerSrc = readFileSync(join(root, 'js', 'drawer.js'), 'utf8');
ok(/Grant: start it/.test(drawerSrc) && /Complete: mark it done/.test(drawerSrc), 'the quest form names Grant and Complete apart');
ok(/act\.job\(p, 'learn'/.test(drawerSrc) && /act\.job\(p, 'activate'/.test(drawerSrc), 'the jobs section gives and switches jobs');
const job = await call('sendMail', {}, {}, { to: { everyone: true }, subject: 'Hi', body: 'Hello' });
has(job, ['job_id', 'recipients'], 'mail send');
ok(job.recipients === data.players.length, 'everyone means every character, online or not');
has((await call('mailJobs'))[0], ['job_id', 'to_summary', 'total', 'done', 'state'], 'mail job');
has((await call('playerMail', id))[0], ['mail_id', 'from', 'subject', 'sent', 'read', 'attachments'], 'player mail');
has(await call('announce', {}, {}, { to: 'all', text: 'Hi', style: 'chat' }), ['delivered'], 'announce');
await assert.rejects(call('announce', {}, {}, { to: 'all', text: 'x'.repeat(201) }), /200/);
const aud = await call('audit', {}, { player: pip.character_id });
has(aud, ['total', 'page', 'page_size', 'rows'], 'audit');
has(aud.rows[0], ['time', 'staff', 'action', 'target', 'before', 'after', 'via'], 'audit row');
ok(aud.rows.every((r) => r.target.character_id === pip.character_id), 'audit filters by player id');
ok((await call('audit', {}, { since: Math.floor(Date.now() / 1000) - 60 })).rows.every((r) => r.time >= Math.floor(Date.now() / 1000) - 60), 'audit since is unix seconds');
const map = await call('map', { zone: pip.zone });
has(map, ['image', 'bounds', 'players'], 'map');
has(map.players[0], ['character_id', 'name', 'position'], 'map player');
// gifts-codes: the Gifts & Codes routes in the shapes admin_gifts.rs serves.
const catalogPage = await call('giftCatalog', {}, { q: 'witch' });
has(catalogPage, ['total', 'page', 'page_size', 'rows', 'unresolved'], 'gift catalog');
has(catalogPage.rows[0], ['key', 'name', 'items', 'source', 'code', 'per', 'repeatable', 'repeat_hours', 'live_event', 'tradeable', 'enabled', 'stock_per_event', 'per_player', 'stock_group', 'enabled_now'], 'gift row');
ok(catalogPage.rows.length === 1 && catalogPage.rows[0].live_event === 'halloween', 'search finds the Halloween offer');
has(await call('giftSend', {}, {}, { character_id: pip.character_id, key: 'promo-domo-hat', note: 'winner' }), ['account', 'gift_id', 'key'], 'gift send');
await assert.rejects(call('giftSend', {}, {}, { character_id: pip.character_id, key: 'no-such' }), (e) => e.status === 404);
const madeCode = await call('giftMakeCode', {}, {}, { keys: ['promo-domo-hat', 'code-getspooky'], uses: 1, expires_days: 7, character_id: pip.character_id });
has(madeCode, ['code', 'row'], 'gift code');
has(madeCode.row, ['code', 'enabled', 'uses', 'max_uses', 'expires', 'bound_account', 'note', 'items'], 'code row');
ok(/^FR-[0-9A-F]{4}-[0-9A-F]{4}$/.test(madeCode.code) && madeCode.row.items.length === 2, 'a bundle code');
ok((await call('giftCodes')).some((c) => c.code === madeCode.code), 'the codes list has it');
ok((await call('giftRevoke', {}, {}, { code: madeCode.code })).row.enabled === false, 'revoke turns it off');
await assert.rejects(call('giftRevoke', {}, {}, { code: madeCode.code }), (e) => e.status === 422);
const offer = await call('giftOffer', {}, {}, { key: 'profile-turtle', enabled: false });
ok(offer.was === true && offer.enabled === false, 'an offer turns off');
ok((await call('giftCatalog', {}, { q: 'turtle' })).rows[0].enabled_now === false, 'and the catalog shows it off');
for (const action of ['gift_send', 'gift_code', 'gift_code_revoke', 'gift_offer']) {
  ok((await call('audit', {}, { action })).total === 1, `${action} leaves one audit row`);
}
await call('logout', {}, {}, {});
await assert.rejects(call('me'), (e) => e.status === 401);

// 4. The Ed25519 sign-in signs exactly what api-served.md section 2 describes, the same as Node's own signer.
const seed = randomBytes(32);
const serverId = randomBytes(32).toString('hex');
const nonce = randomBytes(32).toString('hex');
const mine = await signChallenge(new Uint8Array(seed), 'ada_admin', serverId, nonce);
const der = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]);
const key = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' });
const message = Buffer.concat([Buffer.from('osfr-login-v1'), Buffer.from(serverId, 'hex'), Buffer.from(nonce, 'hex'), Buffer.from('ada_admin')]);
ok(mine.signature === sign(null, message, key).toString('hex'), 'signature matches');
ok(mine.public_key === Buffer.from(createPublicKey(key).export({ format: 'jwk' }).x, 'base64url').toString('hex'), 'public key matches');
await assert.rejects(signChallenge(new Uint8Array(31), 'a', serverId, nonce), /32 bytes/);

// 5. The command bar reads names with spaces, item ids, counts and durations.
const { parse, remember, parseMinutes } = await load('js/cmd.js');
remember(online);
const give = parse('give Pip Mossberry 12345 5', true);
ok(give.cmd.name === 'give' && give.args[0].name === 'Pip Mossberry' && give.args[1].item_id === 12345 && give.args[2] === 5, 'give parses');
ok(parse('goto pip', true).args[0].name === 'Pip Mossberry', 'a unique first name resolves');
ok(parse('goto Pip Mo').stage === 0, 'a half-typed full name is still being typed');
const mute = parse('mute Pip 30m spamming trade', true);
ok(mute.args[1] === 30 && mute.args[2] === 'spamming trade', 'mute reads minutes and reason');
ok(parse('ban Pip perm cheating', true).args[1] === '', 'perm is a ban until lifted');
ok(parseMinutes('2h') === 120 && parseMinutes('1d') === 1440 && parseMinutes('x') === null, 'durations');
ok(parse('mail all Hello there', true).args[0].kind === 'everyone', 'mail all');
ok(parse('mail role:Tester Patch', true).args[0].role === 'tester', 'roles are the lowercase names the gateway uses');
ok(parse('give Pip', true).error, 'a missing item is an error');

// 6. Permission greying follows /me's list.
const act = await load('js/actions.js');
act.me.permissions = ['view', 'mute', 'unmute', 'kick', 'ban', 'unban', 'warn', 'jail', 'release', 'note', 'mail'];
ok(act.can('mute') && act.can('mail') && !act.can('inventory') && !act.can('announce'), 'a moderator list greys out item edits and announcements');
act.me.permissions = ['view', 'mail', 'gifts'];
ok(act.can('gifts') && !act.can('gift_codes'), 'a moderator sends gifts; codes and offers are greyed out');
act.me.permissions = ['players.write'];
ok(act.can('inventory'), 'unknown permission names grey out nothing');

// 7. No HTML parsing of data, no external requests.
for (const f of files.filter((f) => /\.(js|html|css)$/.test(f))) {
  const src = readFileSync(f, 'utf8');
  const rel = relative(root, f);
  ok(!/innerHTML|outerHTML|insertAdjacentHTML|document\.write|\beval\(|new Function/.test(src), `${rel} parses HTML or code`);
  const urls = (src.match(/https?:\/\/[^\s'")]+/g) || []).filter((u) => u !== 'http://www.w3.org/2000/svg');
  ok(!urls.length, `${rel} reaches outside: ${urls.join(' ')}`);
  ok(!/@import|url\(\s*['"]?\/\//.test(src), `${rel} loads remote CSS`);
  ok(!/<script(?![^>]*\bsrc=)[^>]*>|\son[a-z]+=/i.test(src) || !rel.endsWith('.html'), `${rel} has inline script, which the gateway's CSP blocks`);
}
console.log(`admin-web: ${checks} checks passed`);
