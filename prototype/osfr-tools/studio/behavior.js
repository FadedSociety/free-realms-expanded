// Fight scripts and actor programs have different triggers and delay locations.
const behaviorEditor = (() => {
  'use strict';
  const root = $('behavior-editor');
  const el = id => $('be-' + id);
  root.innerHTML = `
    <style>
      #behavior-editor :is(article,aside,section,label,fieldset) { min-width:0; overflow-wrap:anywhere }
      #behavior-editor section { padding:11px; margin-bottom:10px }
      #behavior-editor :is(input,select,button) { max-width:100%; font-size:13px }
      #behavior-editor button { padding:5px 8px }
      #behavior-editor button:disabled { opacity:.48; cursor:default }
      #behavior-editor .author-fields { margin:7px 0 }
      #behavior-editor .author-fields :is(input:not([type=checkbox]),select,textarea) { display:block; width:100% }
      #behavior-editor textarea { min-height:64px }
      #behavior-editor .be-node { border-left:3px solid var(--line); padding:6px 0 6px 9px; margin:6px 0 }
      #behavior-editor .be-node.on { border-color:var(--accent); background:var(--chip); padding-right:8px }
      #behavior-editor .be-title { margin-right:auto; font-weight:600; text-align:left }
      #behavior-editor .be-nested { grid-column:1/-1; border:1px solid var(--line); border-radius:5px }
      #be-work { padding:0; margin:0; border:0 }
      #be-search { width:100%; margin-bottom:8px }
      #be-tree button { overflow-wrap:anywhere; padding:4px 6px }
      #be-tree .be-scope { font-weight:600; margin-top:5px; border-top:1px solid var(--line) }
      #be-tree .be-rule { padding-left:14px }
      #be-tree .be-child { padding-left:25px; color:var(--muted); font-size:12px }
      #be-tree button:hover { background:var(--chip) }
      #be-tree .on { color:var(--accent) }
      #be-status { margin-top:6px }
    </style>
    <fieldset id="be-work">
      <section>
        <div class="row">
          <label>Fight <select id="be-file" aria-label="Fight file"></select></label>
          <button id="be-open">Open</button><button id="be-reload" class="ghost">Refresh list</button>
          <button id="be-import" class="ghost">Import JSON</button><input type="file" id="be-local" accept=".json,application/json" hidden>
          <button id="be-export" class="ghost">Export JSON</button>
          <strong id="be-name"></strong>
        </div>
        <div class="author-actions">
          <button id="be-undo" class="ghost">Undo</button><button id="be-redo" class="ghost">Redo</button>
          <button id="be-check" class="ghost">Validate</button><button id="be-save">Save</button>
          <button id="be-rehearse" title="Save changes and reset the solo encounter at the fight arrival point">Save + rehearse</button>
          <button id="be-leave" class="ghost">Leave rehearsal</button>
        </div>
        <div id="be-status" class="muted" role="status"></div>
      </section>
      <div class="author-grid">
        <aside><section><h2>Programs</h2>
          <input id="be-search" type="search" aria-label="Search programs" placeholder="Kind, rule, action, tag…">
          <div id="be-tree" class="files"></div>
        </section></aside>
        <article id="be-inspector"></article>
      </div>
      <div id="be-options"></div>
    </fieldset>`;

  const past = [], future = [], saved = new Map(), changed = new Set();
  let fight, path, base, rehearsing, refs, connected = false;
  let kind = '', rule = -1, action = -1, typing = null;
  // Placed actors can override their type (e.g. each Deep Mines apartment
  // releases a different crew). Keep these programs separate through undo.
  const scopes = () => ['', ...Object.keys(fight.kinds), ...Object.entries(fight.actors || {})
    .filter(([,a]) => a.behaviour != null).map(([name]) => 'actor:' + name)];
  const ownerOf = key => key.startsWith('actor:') ? fight.actors[key.slice(6)] : fight.kinds[key];
  const branch = key => key ? ownerOf(key).behaviour : fight.script;
  const rules = (key = kind) => (key ? branch(key)?.rules : fight.script) ?? [];
  const record = value => value && typeof value === 'object' && !Array.isArray(value);
  const pack = () => JSON.stringify(fight, null, 2) + '\n';
  // Fight data can contain u64 NPC GUIDs, including outside the edited program.
  function parse(text) {
    return JSON.parse(text, (key, value, context) => {
      if (typeof value !== 'number' || (Number.isFinite(value) && Math.abs(value) <= Number.MAX_SAFE_INTEGER)) return value;
      if (!context?.source || !JSON.rawJSON) throw new Error('This browser cannot preserve large numeric IDs. Open the fight in a current browser.');
      return JSON.rawJSON(context.source);
    });
  }
  function program() {
    const row = ownerOf(kind);
    if (typeof row.behaviour === 'string') row.behaviour = {preset:row.behaviour};
    return row.behaviour ??= {};
  }
  function message(text, type = 'muted') {
    el('status').textContent = text;
    el('status').className = type;
  }
  function preview() {
    if (fight && !root.closest('[hidden]')) studioPreview.update('behavior', {fight,kind,rule,action});
  }
  function buttons() {
    el('name').textContent = fight ? `${fight.id} · ${fight.place.arena || fight.kind}${path ? '' : ' · local'}${changed.size ? ' · edited' : ''}` : 'No fight loaded';
    el('open').disabled = !el('file').value;
    el('undo').disabled = !past.length;
    el('redo').disabled = !future.length;
    el('export').disabled = !fight;
    el('check').disabled = el('rehearse').disabled = !path;
    el('save').disabled = !path || !changed.size;
    el('rehearse').textContent = rehearsing === fight?.id && path ? 'Save + restart rehearsal' : 'Save + rehearse';
    el('leave').disabled = rehearsing == null;
  }
  function snapshot(key = kind) {
    return {kind:key, rule, action, value:JSON.stringify(branch(key))};
  }
  function updateDirty() {
    if (JSON.stringify(branch(kind)) === saved.get(kind)) changed.delete(kind);
    else changed.add(kind);
    message(changed.size ? (path ? 'Draft changed. Validate before saving.' : 'Local draft changed. Export JSON to keep it.') : 'Draft restored. Live state is unchanged.');
  }
  function change(edit, input = null) {
    if (!input || typing !== input) {
      past.push(snapshot());
      if (past.length > 40) past.shift();
    }
    typing = input;
    future.length = 0;
    edit();
    updateDirty();
    draw(!input);
  }
  function restore(from, to) {
    const previous = from.pop();
    // Capture the same program, even when the author has since selected another kind.
    to.push(snapshot(previous.kind));
    ({kind, rule, action} = previous);
    const owner = kind ? ownerOf(kind) : fight, key = kind ? 'behaviour' : 'script';
    if (previous.value === undefined) delete owner[key];
    else owner[key] = parse(previous.value);
    typing = null;
    updateDirty();
    select(kind, rule, action);
  }
  el('undo').onclick = () => restore(past, future);
  el('redo').onclick = () => restore(future, past);
  window.addEventListener('beforeunload', e => {
    if (changed.size) { e.preventDefault(); e.returnValue = ''; }
  });

  // Keep the exact bytes used for the optimistic revision separate from the draft.
  async function digest(bytes) {
    const hash = await crypto.subtle.digest('SHA-256', bytes);
    return Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, '0')).join('');
  }
  async function request(fn) {
    if (el('work').disabled) return;
    el('work').disabled = true;
    try { await fn(); }
    catch (e) { message(e.message,'bad'); }
    finally { el('work').disabled = false; buttons(); }
  }
  function checkShape(next) {
    const list = rows => Array.isArray(rows) && rows.every(r => record(r) && (record(r.when) || typeof r.when === 'string') &&
      (r.if === undefined || Array.isArray(r.if) && r.if.every(record)) && Array.isArray(r.do) && r.do.every(a => record(a) || typeof a === 'string'));
    if (!Number.isSafeInteger(next?.id) || !Array.isArray(next.place?.arrive) || next.place.arrive.length !== 3 || !next.place.arrive.every(Number.isFinite) ||
        !record(next.kinds) || !Array.isArray(next.source) || (next.script !== undefined && !list(next.script)) ||
        Object.keys(next.kinds).some(k => k.startsWith('actor:')) ||
        [...Object.entries(next.kinds), ...Object.entries(next.actors || {})].some(([key,row]) => !key || !record(row) || (row.behaviour != null && typeof row.behaviour !== 'string' &&
          (!record(row.behaviour) || (row.behaviour.rules !== undefined && !list(row.behaviour.rules)))))) {
      throw new Error('Choose a fight from content/fights with valid script and behavior rule lists.');
    }
  }
  async function open(local) {
    if (changed.size && !confirm('Discard unsaved behavior edits to fight ' + fight.id + '?')) return;
    const url = local ? null : '/api/content/' + el('file').value;
    message('Opening fight…');
    const source = local || await studioFetch(url, {cache:'no-store'});
    if (!local && !source.ok) throw new Error('Cannot open this fight. Check the Studio connection and refresh the list.');
    const bytes = await source.arrayBuffer();
    const next = parse(new TextDecoder('utf-8', {fatal:true}).decode(bytes));
    checkShape(next);
    if (url && url !== `/api/content/fights/${next.id}.json`) throw new Error('Fight ID differs from its file name.');
    const revision = url ? await digest(bytes) : null;
    const options = references(next);
    fight = next; refs = options; path = url; base = revision;
    saved.clear(); changed.clear(); past.length = future.length = 0;
    for (const key of scopes()) saved.set(key, JSON.stringify(branch(key)));
    el('search').value = '';
    el('options').replaceChildren();
    for (const [id, names] of Object.entries(refs)) {
      const list = node(el('options'),'datalist'); list.id = 'be-' + id;
      for (const name of names) list.append(new Option(name,name));
    }
    select(scopes().find(key => rules(key).length) || '', 0);
    message(path ? 'Editing a draft. Save + rehearse resets the solo encounter at arrival.' : 'Local fight. Export JSON to keep changes; server writes and rehearsal are disabled.');
  }
  async function catalog() {
    connected = false;
    const result = await api('/api/content');
    if (!result.ok || !Array.isArray(result.body?.files)) throw new Error('Studio unavailable. Import a local fight or refresh the list when connected.');
    const files = result.body.files.filter(n => /^fights\/\d+\.json$/.test(n));
    const select = el('file'), old = select.value;
    select.replaceChildren(...files.map(name => new Option(name.slice(7,-5), name)));
    if (files.includes(old)) select.value = old;
    if (!files.length) return message('No fight files listed. Import a local fight or refresh the list.');
    if (!fight) await open();
    else message('Fight list refreshed. Your draft is unchanged.');
    connected = true;
  }
  el('open').onclick = () => request(() => open());
  el('reload').onclick = () => request(catalog);
  el('import').onclick = () => el('local').click();
  el('local').onchange = e => {
    const file = e.target.files[0]; e.target.value = '';
    if (file) request(() => open(file));
  };
  el('export').onclick = () => {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([pack()], {type:'application/json'}));
    link.download = fight.id + '.json'; link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 10000);
  };
  async function post(url, body) {
    const result = await api(url, {method:'POST', headers:{'Content-Type':'application/json'}, body});
    if (!result.ok || !result.body?.ok) throw new Error(result.body?.error || 'Studio refused the request.');
  }
  async function apply(mode) {
    const write = mode !== 'check' && changed.size > 0;
    const body = pack();
    const revision = write ? await digest(new TextEncoder().encode(body)) : base;
    await post(`${path}?base=${base}&validate=${write ? 0 : 1}`, body);
    if (write) {
      base = revision;
      for (const key of changed) saved.set(key, JSON.stringify(branch(key)));
      changed.clear();
    }
    if (mode === 'rehearse') {
      // The running director indexes rules by slot; only a restart can apply behavior edits.
      const text = `rehearsal ${fight.id} ${fight.place.arrive.join(' ')}`;
      try { await post('/api/command', JSON.stringify({text})); }
      catch (e) { throw new Error((write ? 'Fight saved. ' : '') + e.message); }
      rehearsing = fight.id;
      message('Rehearsal request accepted. Check the private game window.', 'good');
    } else message(write ? 'Fight saved. Start a new rehearsal to apply behavior changes.' : 'Director validation passed. Nothing written.', 'good');
  }
  for (const id of ['check','save','rehearse']) el(id).onclick = () => request(() => apply(id));
  el('leave').onclick = () => request(async () => {
    await post('/api/command', JSON.stringify({text:'exit',rehearsal_only:true}));
    rehearsing = null;
    message('Leave requested. Check the private game window.');
  });

  function references(f) {
    const actors = Object.entries(f.actors || {}), kinds = Object.keys(f.kinds);
    const tags = new Set(actors.map(([key]) => 'actor:' + key)), attacks = new Set(['melee']);
    const waves = f.waves || [];
    for (const w of waves) tags.add('wave:' + w.id);
    for (const row of [...Object.values(f.kinds), ...Object.values(f.actors || {}), ...waves.flatMap(w => w.spawn || [])]) {
      if (row.definition) tags.add('kind:' + row.definition);
      if (row.room) tags.add('room:' + row.room);
      for (const tag of row.tags || []) tags.add(tag);
      if (row.boss) tags.add('boss');
      const b = row.behaviour;
      if (b?.stance?.attack) attacks.add(b.stance.attack);
      for (const r of b?.rules || []) for (const step of r.do) {
        const id = step.attack?.id || step.telegraph?.attack || step.stance?.attack;
        if (id) attacks.add(id);
      }
    }
    const points = Object.keys(f.points || {});
    return {tags:[...tags], attacks:[...attacks], kinds, points, waves:waves.map(w => w.id), goals:(f.objectives || []).map(o => o.id),
      rooms:(f.place.rooms || []).map(r => r.id), places:['self','target','away','points','ring','behind_allies',...points.map(p => 'point:' + p)]};
  }
  function templates() {
    const tag = refs.tags[0], point = refs.points[0], wave = refs.waves[0], goal = refs.goals[0], room = refs.rooms[0];
    const helper = Object.entries(fight.actors || {}).find(([,row]) => row.dormant);
    const actor = helper?.[1].definition || refs.kinds[0];
    const summon = helper ? helper[1].tags?.[0] || 'actor:' + helper[0] : actor;
    const when = kind ? {engaged:{}, spawned:{after_ms:0}, hit:{count:1}, health_below:{pct:50}, player_within:{m:10},
      player_beyond:{m:15}, ally_engaged:{m:6}, target_down:{}, died:{}, talked:{}} : {
      fight_started:{after_ms:0}, clock:{ms:5000}, ...(wave && {wave_left:{wave,left:0,after_ms:0}}),
      ...(goal && {objective_done:{id:goal}}), ...(room && {room_entered:{id:room}}), ...(point && {player_within:{point,m:10}}),
      ...(tag && {health_below:{tag,pct:50,stop:false},died:{tag},talked:{tag}})};
    Object.assign(when,{every:{ms:5000,first_ms:1000}, signal:{name:'next_phase'}});
    if (tag) when.tag_dead = {tag,left:0};
    const conditions = {chance:0.5, phase:1, ...(tag && {tag_alive:{tag,min:1,max:255}}), ...(kind ?
      {health_below:50,health_above:0,target_within:10,target_beyond:10,pair_within:5,night:true} : {player_health_below:50,full_energy:true})};
    const actions = {say:{text:'Watch out!',how:kind ? 'bubble' : 'system'},
      'say · text ID':{text_id:fight.title_id || 1,how:kind ? 'bubble' : 'notice_yellow'},
      signal:{name:'next_phase'}, phase:{n:1},
      ...(tag && {wake:{tag}}), stance:{move:'chase',attack:'melee'}, attack:{id:'melee'},
      telegraph:{say:{text:'Stand back!',how:'bubble'},ms:1500,attack:'melee'}, heal:{who:'self',pct:25},
      status:{id:'poison',to:'target',ms:3000}, target:{rule:'nearest'}, set:{invulnerable:true},
      relocate:{to:point ? 'point:' + point : 'away',min:0,max:10},
      ...(actor && {summon:{kind:summon,count:1,at:'target',radius:4}, become:{definition:actor,health_pct:100}}),
      drop:{table:'healing'}, revive:{pct:50,after_ms:3000}, leave:{ms:0}, yield:{}};
    if (!kind) Object.assign(actions, {...(wave && {spawn_wave:{id:wave}}), ...(goal && {set_objective:{id:goal,state:'active'},credit:{id:goal,n:1}}),
      drop_power_ups:{table:'healing',...(point && {at:point})}, ...(tag && {animation:{id:1001},effect:{id:5622,attach:false},withdraw:{},rescue:{}}),
      open_exit:{}, win:{}, fail:{}});
    return {when, conditions, actions};
  }
  function newAction(name, body) {
    if (name === 'say · text ID') name = 'say';
    const step = {[name]:body};
    if (!kind && refs.tags.length && ['stance','attack','telegraph','heal','status','target','set','relocate','summon','become','drop','revive','leave','yield','animation','effect','withdraw','rescue'].includes(name)) {
      step.on = refs.tags[0];
    }
    return step;
  }
  function uniqueId(stem) {
    const used = new Set(rules().map((r,i) => r.id ?? `rule${i+1}`));
    for (let n = 1; ; n++) {
      const id = stem.slice(0,59) + '_' + n;
      if (!used.has(id)) return id;
    }
  }
  function addRule() {
    const list = kind ? (program().rules ??= []) : (fight.script ??= []);
    const id = uniqueId('rule');
    rule = list.length; action = 0;
    list.push({id, when:kind ? {engaged:{}} : {fight_started:{after_ms:0}}, once:true,
      do:kind ? [{attack:{id:'melee'}}] : [{say:{text:'Get ready!',how:'system'}}]});
  }

  function node(parent, tag, text, cls) {
    const item = document.createElement(tag);
    if (text != null) item.textContent = text;
    if (cls) item.className = cls;
    parent.append(item);
    return item;
  }
  function button(parent, text, fn, cls = 'ghost', disabled = false) {
    const b = node(parent,'button',text,cls);
    b.type = 'button'; b.onclick = fn; b.disabled = disabled;
    return b;
  }
  function pick(parent, label, names, value) {
    const select = node(parent,'select'); select.setAttribute('aria-label',label);
    for (const name of names) select.add(new Option(name,name));
    if (value !== undefined) {
      if (!names.includes(value)) select.add(new Option(value,value));
      select.value = value;
    }
    return select;
  }
  const title = key => !key ? 'Director script' : key.startsWith('actor:') ? `Spawn · ${key.slice(6)}` : ownerOf(key).name || key;
  const verb = step => typeof step === 'string' ? step : Object.keys(step).find(k => k !== 'wait_ms' && k !== 'on') || '';
  function select(key, index, step = -1, anchor) {
    kind = key; rule = Math.min(index, rules().length - 1); action = Math.min(step, (rules()[rule]?.do.length || 0) - 1);
    typing = null;
    draw();
    if (anchor) el(anchor)?.scrollIntoView({block:'nearest'});
  }
  function tree() {
    const list = el('tree'), scroll = list.scrollTop;
    const q = el('search').value.trim().toLowerCase();
    list.replaceChildren();
    for (const key of scopes()) {
      const rows = rules(key), active = kind === key;
      const matches = !q || `${title(key)} ${key} ${JSON.stringify(branch(key)?.stance)}`.toLowerCase().includes(q);
      const indexes = rows.map((r,i) => i).filter(i => matches || JSON.stringify(rows[i]).toLowerCase().includes(q));
      if (!matches && !indexes.length) continue;
      button(list,`${title(key)} · ${rows.length}${changed.has(key) ? ' *' : ''}`, () => select(key, key ? -1 : 0), 'be-scope' + (active ? ' on' : ''));
      for (const i of indexes) {
        const r = rows[i], here = active && rule === i;
        button(list,`${i+1}. ${r.id ?? 'rule' + (i+1)} · ${verb(r.when)}`, () => select(key,i), 'be-rule' + (here ? ' on' : ''));
        if (!here && !q) continue;
        button(list,'When · ' + verb(r.when), () => select(key,i,-1,'when'), 'be-child');
        (r.if || []).forEach((c,j) => button(list,'If · ' + verb(c), () => select(key,i,-1,'if-' + j), 'be-child'));
        r.do.forEach((a,j) => button(list,`Do ${j+1} · ${verb(a)}`, () => select(key,i,j,'do-' + j), 'be-child' + (here && action === j ? ' on' : '')));
      }
    }
    if (!list.childElementCount) node(list,'small','No matching programs.','muted');
    list.scrollTop = scroll;
  }
  el('search').oninput = tree;

  const enums = {
    how:['bubble','red','white','green','system','notice_red','notice_green','notice_yellow'],
    state:['waiting','active','done','failed'], rule:['attacker','nearest','lowest_health','taunter'], mode:['melee','stationary','skittish']
  };
  function field(parent, label, value, write, options = {}) {
    const wrapper = node(parent,'label',label);
    if (options.choices) {
      const input = pick(wrapper,label,options.choices,value);
      input.onchange = () => change(() => write(input.value));
      return;
    }
    if (JSON.isRawJSON?.(value)) { node(wrapper,'code',value.rawJSON); return; }
    const input = node(wrapper,typeof value === 'string' && value.includes('\n') ? 'textarea' : 'input');
    if (typeof value === 'boolean') {
      input.type = 'checkbox'; input.checked = value;
      input.onchange = () => change(() => write(input.checked), input);
    } else {
      const number = options.number || typeof value === 'number';
      if (number) { input.type = 'number'; input.step = 'any'; }
      input.value = value ?? '';
      if (options.hint) input.placeholder = options.hint;
      if (options.list) input.setAttribute('list','be-' + options.list);
      input.oninput = () => {
        if (number && (input.validity.badInput || (input.value === '' && !options.optional))) return;
        const next = !input.value && options.optional ? undefined : number ? input.valueAsNumber : input.value;
        if (next === value || (number && next !== undefined && !Number.isFinite(next))) return;
        change(() => write(next), input);
        value = next;
      };
    }
    input.onblur = () => {
      typing = null;
      if (input.type === 'number' && !input.value && value != null) {
        input.value = value; message('Number required. The last valid value was retained.','warn');
      }
    };
  }
  function optionsFor(context,key) {
    if (Object.hasOwn(enums,key)) return {choices:enums[key]};
    if (key === 'on' || key === 'tag') return {list:'tags'};
    if (key === 'point' || key === 'points' || (key === 'at' && context === 'drop_power_ups')) return {list:'points'};
    if (key === 'kind' && context === 'summon') return {list:'tags'};
    if (key === 'kind' || key === 'definition') return {list:'kinds'};
    if (key === 'attack') return {list:'attacks'};
    if (key === 'wave') return {list:'waves'};
    if (key === 'id') return {list:({attack:'attacks',spawn_wave:'waves',objective_done:'goals',set_objective:'goals',credit:'goals',room_entered:'rooms',route:'points'})[context]};
    if (key === 'at' || key === 'to' && context === 'relocate') return {list:'places'};
    return {};
  }
  function fields(parent, data, context, skip = []) {
    for (const [key, value] of Object.entries(data)) {
      if (skip.includes(key)) continue;
      if (value && typeof value === 'object' && !JSON.isRawJSON?.(value)) {
        const nested = node(parent,'fieldset',null,'be-nested');
        node(nested,'legend',key);
        const grid = node(nested,'div',null,'author-fields');
        if (key === 'stance') stance(grid,value);
        else fields(grid,value,key);
        if (key === 'text_ids' && Array.isArray(value)) {
          const row = node(nested,'div',null,'author-actions');
          button(row,'Add text ID',() => change(() => value.push(value.at(-1) ?? 1)),'ghost',value.length >= 16);
          button(row,'Remove last',() => change(() => value.pop()),'ghost',!value.length);
        }
      } else {
        field(parent,Array.isArray(data) ? `${context} ${+key + 1}` : key,value,v => { data[key] = v; },optionsFor(context,key));
      }
    }
  }
  function optional(grid, obj, key, number, hint, list) {
    field(grid,key,obj[key],v => { if (v === undefined) delete obj[key]; else obj[key] = v; },{optional:true,number,hint,list});
  }
  function stance(grid, s) {
    const moves = {hold:null,chase:null,home:null,keep_away:{min:5,max:12},flee:{ms:4000,speed:3.5},roam:{m:4}};
    if (refs.tags.length) moves.behind = {tag:refs.tags[0],m:6};
    if (refs.points.length) { moves.route = {id:refs.points[0]}; moves.perch = {points:refs.points[0]}; }
    const move = typeof s.move === 'object' && s.move ? verb(s.move) : s.move || 'chase';
    field(grid,'move',move,v => {
      const params = moves[v];
      s.move = kind || !params ? v : {[v]:params};
      if (kind && params) for (const [key,value] of Object.entries(params)) s[key] ??= value;
    },{choices:Object.keys(moves)});
    field(grid,'attack',s.attack,v => { s.attack = v ?? null; },{optional:true,hint:'No attack',list:'attacks'});
    field(grid,'leash',s.leash ?? !!kind,v => { s.leash = v; });
    fields(grid,s,'stance',['attack','leash','wait_ms',...(typeof s.move === 'object' ? [] : ['move'])]);
  }
  function kindPanel(parent) {
    const b = branch(kind), preset = typeof b === 'string' ? b : b?.preset ?? b?.use;
    const panel = node(parent,'details'); panel.open = rule < 0;
    node(panel,'summary',`Stance & notice${preset ? ' · preset: ' + preset : ''}`);
    const grid = node(panel,'div',null,'author-fields');
    field(grid,'Notice (m)',b?.notice,v => { if (v === undefined) delete program().notice; else program().notice = v; },
      {optional:true,number:true,hint:'Inherited'});
    for (const key of ['mode','move_speed','reach','attack_ms','chase_limit','spacing','leash']) {
      if (b?.[key] != null) field(grid,key,b[key],v => { b[key] = v; },optionsFor('behaviour',key));
    }
    if (b?.stance) {
      stance(grid,b.stance);
      button(panel,'Inherit stance',() => change(() => { delete program().stance; }));
    } else button(panel,'Override stance',() => change(() => { program().stance = {move:'chase',attack:'melee'}; }));
    node(panel,'p','Only inline rules are listed. Preset rules remain inherited.','muted');
  }

  // The same operations apply to the ordered rule, condition and action lists.
  function controls(row, list, index, group) {
    const limit = group === 'rules' ? 32 : group === 'if' && !kind ? Infinity : 8;
    function modify(op) {
      change(() => {
        let next = index;
        if (op === 'copy') {
          const copy = parse(JSON.stringify(list[index]));
          if (group === 'rules') copy.id = uniqueId((copy.id || 'rule') + '_copy');
          list.splice(++next,0,copy);
        } else if (op === 'remove') {
          list.splice(index,1); next = Math.min(index,list.length-1);
        } else {
          next += op;
          [list[index],list[next]] = [list[next],list[index]];
        }
        if (group === 'rules') { rule = next; action = -1; }
        else action = group === 'do' ? next : -1;
      });
    }
    button(row,'↑',() => modify(-1),'ghost',index === 0).setAttribute('aria-label','Move up');
    button(row,'↓',() => modify(1),'ghost',index === list.length-1).setAttribute('aria-label','Move down');
    button(row,'Duplicate',() => modify('copy'),'ghost',list.length >= limit);
    button(row,'Remove',() => modify('remove'));
  }
  function focusAction(index) {
    if (action === index) return;
    el('do-' + action)?.classList.remove('on');
    action = index;
    el('do-' + action)?.classList.add('on');
    tree(); preview();
  }
  function children(parent, r, group, choices) {
    const acts = group === 'do', list = r[group] || [], label = acts ? 'action' : 'condition';
    const panel = node(parent,'section');
    const row = node(panel,'div',null,'author-actions');
    node(row,'strong',`${acts ? 'Do' : 'If'} · ${list.length}`,'be-title');
    const menu = pick(row,`New ${label} template`,Object.keys(choices));
    button(row,'Add ' + label,() => {
      change(() => {
        const name = menu.value;
        (r[group] ??= []).push(acts ? newAction(name,choices[name]) : {[name]:choices[name]});
        action = acts ? r.do.length - 1 : -1;
      });
      el(group + '-' + (r[group].length-1))?.scrollIntoView({block:'nearest'});
    },'',(acts || !!kind) && list.length >= 8);
    if (!list.length) node(panel,'small',acts ? 'At least one action is required.' : 'No additional conditions. All added conditions must hold.',acts ? 'bad' : 'muted');
    list.forEach((step,i) => {
      const name = verb(step), item = node(panel,'div',null,'be-node' + (acts && action === i ? ' on' : ''));
      item.id = 'be-' + group + '-' + i;
      item.onfocusin = () => focusAction(acts ? i : -1);
      const head = node(item,'div',null,'author-actions');
      if (acts) button(head,`${i+1}. ${name}`,() => focusAction(i),'be-title ghost');
      else node(head,'strong',`${i+1}. ${name}`,'be-title');
      controls(head,list,i,group);
      const grid = node(item,'div',null,'author-fields');
      if (!acts) return fields(grid,step,'if');
      const body = step[name];
      if (typeof step === 'string' || (kind && body == null)) {
        button(item,'Add delay',() => change(() => { list[i] = {[name]:{wait_ms:500}}; action = i; }));
        return;
      }
      if (!kind) optional(grid,step,'on',false,'Fight (no actor tag)','tags');
      optional(grid,kind ? body : step,'wait_ms',true,'0');
      if (name === 'stance') stance(grid,body);
      else if (record(body)) fields(grid,body,name,['wait_ms']);
      else field(grid,name,body,v => { step[name] = v; });
    });
  }
  function inspect() {
    const panel = el('inspector'); panel.replaceChildren();
    const top = node(panel,'section'), row = node(top,'div',null,'author-actions');
    node(row,'strong',kind ? `${title(kind)} · ${kind}` : 'Director script','be-title');
    button(row,'Add rule',() => change(addRule),'',rules().length >= 32);
    if (kind) kindPanel(top);
    const r = rules()[rule];
    if (!r) {
      node(top,'p',rules().length ? 'Select a rule to edit its trigger, conditions and actions.' : 'No inline rules. Add a rule to start this program.','muted');
      return;
    }
    const props = node(panel,'section'), bar = node(props,'div',null,'author-actions');
    node(bar,'strong',`Rule ${rule+1} of ${rules().length}`,'be-title');
    controls(bar,rules(),rule,'rules');
    const grid = node(props,'div',null,'author-fields');
    field(grid,'Rule ID',r.id ?? 'rule' + (rule+1),v => { r.id = v; });
    field(grid,'Once',r.once ?? false,v => { r.once = v; });
    optional(grid,r,'cooldown_ms',true,'0'); optional(grid,r,'max',true,'0 · unlimited');
    if (r.note !== undefined) field(grid,'note',r.note,v => { r.note = v; });
    const {when, conditions, actions} = templates();
    const trigger = node(props,'div',null,'be-node'); trigger.id = 'be-when';
    const line = node(trigger,'div',null,'author-actions');
    node(line,'strong','When');
    const name = verb(r.when), menu = pick(line,'Trigger',Object.keys(when),name);
    menu.onchange = () => change(() => { r.when = {[menu.value]:when[menu.value]}; action = -1; });
    if (record(r.when[name])) {
      const values = node(trigger,'div',null,'author-fields');
      const body = r.when[name];
      fields(values,body,name);
      for (const [key,value] of Object.entries(when[name] || {})) {
        if (body[key] !== undefined) continue;
        if (typeof value === 'number') optional(values,body,key,true,key === 'count' ? '1' : 'Default');
        else if (typeof value === 'boolean') field(values,key,value,v => { body[key] = v; });
        else optional(values,body,key,false,'Optional',optionsFor(name,key).list);
      }
    }
    children(panel,r,'if',conditions);
    children(panel,r,'do',actions);
  }
  function draw(rebuild = true) {
    buttons(); tree();
    if (rebuild) inspect();
    preview();
  }
  async function show() {
    buttons(); preview();
    if (!connected) await request(catalog);
  }
  return {show};
})();
