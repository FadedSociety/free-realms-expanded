// Studio's dungeon editor works on the director's JSON, not a second map format.
const dungeon = (() => {
  'use strict';
  const el = key => $('d-' + key);
  const canvas = el('canvas'), ctx = canvas.getContext('2d');
  const video = el('video'), take = el('take'), still = el('still');
  const kits = [], past = [], future = [];
  const view = {x: 0, z: 0, scale: 1};
  const colors = {boss: '#ffac53', enemy: '#f47c82', object: '#a399ff', interact: '#73ceff', ally: '#79dda5', kit: '#62dbce'};
  const point = p => Array.isArray(p) && p.length === 3 && p.every(Number.isFinite);
  const round = n => Math.round(n * 100) / 100;
  const pack = value => JSON.stringify(value, null, 2) + '\n';
  const fps = () => Math.min(240, Math.max(1, el('fps').valueAsNumber || 30));
  let fight, path, base, saved, key, tool, drag, checkpoint, grid, relief, busy = false;
  let markers = [], checkpoints = [], samples = [], cues = [], sample, link = null, opened = false;
  let rehearsing = null;
  let width = 0, height = 0;

  function message(text, type = 'muted') {
    el('status').textContent = text;
    el('status').className = type;
  }
  function action(fn) {
    return async event => {
      try { await fn(event); } catch (e) { message(e.message, 'bad'); }
    };
  }
  function file(id, fn) {
    el(id).onchange = action(async e => {
      const f = e.target.files[0];
      e.target.value = '';
      if (f) await fn(f);
    });
  }
  function download(name, blob) {
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(a.href), 10000);
  }
  function jsonFile(name, value) { download(name, new Blob([pack(value)], {type: 'application/json'})); }
  function dirty() { return fight && JSON.stringify(fight) !== saved; }
  function buttons() {
    const changed = dirty();
    el('name').textContent = fight ? `${fight.id} · ${fight.place.arena || fight.kind}${path ? '' : ' · local'}${changed ? ' · edited' : ''}` : 'No fight loaded';
    el('undo').disabled = busy || !past.length;
    el('redo').disabled = busy || !future.length;
    el('export').disabled = !fight;
    el('check').disabled = busy || !path;
    el('save').disabled = busy || !path || !changed;
    el('rehearse').disabled = busy || !path || !checkpoint;
    el('refresh').disabled = busy || !path || rehearsing !== fight.id;
    el('leave').disabled = busy || rehearsing === null;
    el('pin').disabled = !fight;
    el('open').disabled = busy || !el('file').value;
    el('local').disabled = busy;
    el('space').textContent = fight ? DungeonTemplates.capacity(fight) + ' slots free' : '';
  }
  function change(fn) {
    if (busy || !fight) return;
    const previous = JSON.stringify(fight);
    try {
      fn();
      if (previous === JSON.stringify(fight)) return;
      past.push(previous);
      if (past.length > 40) past.shift();
      future.length = 0;
      refresh();
      message(path ? 'Draft changed. Validate before applying.' : 'Local draft changed. Export JSON to keep it.');
    } catch (e) {
      fight = JSON.parse(previous);
      refresh();
      message(e.message, 'bad');
    }
  }
  function restore(from, to) {
    if (!from.length || busy) return;
    to.push(JSON.stringify(fight));
    fight = JSON.parse(from.pop());
    refresh();
    message('Restored draft. Live state is unchanged.');
  }
  el('undo').onclick = () => restore(past, future);
  el('redo').onclick = () => restore(future, past);
  el('export').onclick = () => jsonFile(`${fight.id}.json`, fight);
  window.addEventListener('beforeunload', e => { if (dirty()) { e.preventDefault(); e.returnValue = ''; } });

  async function digest(bytes) {
    const hash = await crypto.subtle.digest('SHA-256', bytes);
    return Array.from(new Uint8Array(hash), b => b.toString(16).padStart(2, '0')).join('');
  }
  async function openFight(source, url) {
    if (busy || (dirty() && !confirm('Discard the unsaved dungeon draft?'))) return;
    busy = true; buttons();
    try {
      const bytes = await source.arrayBuffer();
      const next = JSON.parse(new TextDecoder().decode(bytes));
      if (!Number.isSafeInteger(next.id) || !point(next.place?.arrive) || !next.kinds || !Array.isArray(next.source)) {
        throw new Error('Select an authored fight from content/fights, not a dungeon guide or replay.');
      }
      if (url && url !== `/api/content/fights/${next.id}.json`) throw new Error('Fight ID differs from its file name.');
      DungeonTemplates.capacity(next);
      const revision = url ? await digest(bytes) : null;
      pause();
      samples = []; cues = []; sample = null; unlink();
      if (fight?.id !== next.id) {
        if (fight) {
          for (const target of [video,take,still]) clearMedia(target);
          still.hidden = true; take.hidden = false;
          el('time').textContent = '0.000 s · #0';
          el('sync').disabled = false;
        }
      }
      el('trace-pin').disabled = true;
      el('sample').textContent = 'Load a trace, route or Replay report. Dots are estimates, not a roster.';
      fight = next; saved = JSON.stringify(next); path = url; base = revision;
      key = tool = drag = grid = relief = null;
      past.length = future.length = 0;
      el('y').value = next.place.arrive[1];
      el('floor').checked = el('ground').checked = false;
      el('ground').disabled = true;
      checkpoint = null;
      refresh(); fit();
      message(path ? 'Editing a draft. Apply + rehearse saves validated changes and resets the solo encounter.' : 'Local draft · export to keep changes. Live writes and rehearsal are disabled.');
      if (path) {
        const zone = fight.place.zone;
        if (!map.grids[zone]) {
          const res = await fetch('/api/terrain/' + zone);
          if (res.ok) {
            map.grids[zone] = parseGrid(await res.arrayBuffer());
            map.relief[zone] = buildRelief(map.grids[zone]);
          }
        }
        grid = map.grids[zone]; relief = map.relief[zone];
        el('ground').disabled = !grid;
        draw();
      }
    } finally { busy = false; buttons(); }
  }
  el('file').onchange = buttons;
  el('open').onclick = action(async () => {
    const url = '/api/content/' + el('file').value;
    const response = await fetch(url, {cache: 'no-store'});
    if (!response.ok) throw new Error('Could not open this fight. Check the active Studio session.');
    await openFight(response, url);
  });
  file('local', f => openFight(f, null));
  async function post(url, body) {
    const result = await api(url, {method: 'POST', headers: {'Content-Type': 'application/json'}, body});
    if (!result.ok || !result.body.ok) throw new Error(result.body.error || 'Studio refused the request.');
  }
  async function apply(mode) {
    if (busy || !path) return;
    busy = true; buttons();
    try {
      const write = mode !== 'check' && dirty();
      const body = pack(fight);
      await post(`${path}?base=${base}&validate=${write ? 0 : 1}`, body);
      if (write) {
        base = await digest(new TextEncoder().encode(body));
        saved = JSON.stringify(fight);
      }
      if (mode === 'rehearse' || mode === 'refresh') {
        const live = mode === 'refresh';
        const text = live ? `rehearsal refresh ${fight.id}` : `rehearsal ${fight.id} ${checkpoint.at.join(' ')}`;
        try { await post('/api/command', JSON.stringify({text})); }
        catch (e) { throw new Error((write ? 'Fight saved. ' : '') + e.message); }
        rehearsing = fight.id;
        message(live ? 'Live update accepted. Combat continues.' : 'Rehearsal accepted at ' + checkpoint.name + '. Check the private game window.', 'good');
      } else message(write ? 'Fight saved. Rehearse to refresh the client.' : 'Director validation passed. Nothing written.', 'good');
    } finally { busy = false; buttons(); }
  }
  for (const id of ['check','save','rehearse','refresh']) el(id).onclick = action(() => apply(id));
  el('leave').onclick = action(async () => {
    await post('/api/command', JSON.stringify({text:'exit', rehearsal_only:true}));
    rehearsing = null; buttons();
    message('Leave requested. Check the game window.');
  });

  function category(kind, row = {}) {
    if (kind?.boss || row.boss || kind?.rank?.includes('boss')) return 'boss';
    if (kind?.interact || row.interact) return 'interact';
    if (kind?.rank === 'object') return 'object';
    if (['ally','friendly'].includes(row.side || kind?.side)) return 'ally';
    return 'enemy';
  }
  function palette() {
    const root = el('palette'); root.replaceChildren();
    const search = el('filter').value.trim().toLowerCase();
    function offer(id, label, note, tag) {
      if (!`${label} ${note}`.toLowerCase().includes(search)) return;
      const b = document.createElement('button');
      b.style.setProperty('--swatch', colors[tag]);
      const sub = document.createElement('small'); sub.textContent = note;
      b.append(label, sub); b.draggable = true;
      b.classList.toggle('on', tool === id);
      b.ondragstart = e => { e.dataTransfer.setData('application/x-studio-prop', id); e.dataTransfer.effectAllowed = 'copy'; };
      b.onclick = () => choose(tool === id ? null : id);
      root.append(b);
    }
    kits.forEach((kit, i) => offer('kit:' + i, kit.primary, `Template · ${kit.fightId} · ${Object.keys(kit.actors).length} actors`, 'kit'));
    for (const [id, kind] of Object.entries(fight?.kinds || {})) {
      const tag = category(kind);
      offer(id, kind.name || id, `${tag} · ${id}`, tag);
    }
  }
  function choose(id) {
    tool = id; palette(); draw();
    message(id ? 'Click the map to ' + (id === ':pin' ? 'set the rehearsal point.' : 'place the selection. Bare props do not add triggers; use a template for linked behavior.') : 'Selection tool active.');
  }
  el('filter').oninput = palette;
  el('pin').onclick = () => choose(tool === ':pin' ? null : ':pin');
  function addKit(kit) {
    if (!kit || kit.version !== 1 || !kit.actors || !Object.hasOwn(kit.actors,kit.primary)) throw new Error('Not a Studio encounter template.');
    tool = null;
    kits.unshift(kit); el('filter').value = ''; el('template-save').disabled = false;
    el('kit').textContent = `Latest kit: ${kit.primary} · ${kit.source?.length || 0} evidence rows. Export to reuse across sessions.`;
    palette(); message('Template added. Choose it in the palette to place a copy.');
  }
  el('copy').onclick = action(() => addKit(DungeonTemplates.capture(fight, key)));
  el('template-save').onclick = () => jsonFile(`${kits[0].primary}.template.json`, kits[0]);
  file('import', async f => addKit(JSON.parse(await f.text())));
  function place(id, at) {
    if (!fight || !id) return;
    tool = null;
    if (id === ':pin') return pin('Map pin', at);
    change(() => {
      if (id.startsWith('kit:')) key = DungeonTemplates.place(fight, kits[Number(id.slice(4))], at);
      else {
        if (!Object.hasOwn(fight.kinds, id)) throw new Error('Select a definition from this fight.');
        if (DungeonTemplates.capacity(fight) < 1) throw new Error('Roster full. Move an existing actor or remove an unused one.');
        fight.actors ||= {};
        let i = 1;
        do { key = `${id.slice(0,57)}_${i++}`; } while (Object.hasOwn(fight.actors,key));
        fight.actors[key] = {definition: id, at};
      }
    });
  }
  function selected() { return markers.find(m => m.key === key); }
  function move(m, at) {
    if (m.named && el('linked').checked) {
      try { DungeonTemplates.move(fight, m.key, at); }
      catch (e) { throw new Error(`${e.message} To move only ${m.key}, uncheck “Move linked actors”.`); }
    } else m.row.at = at;
  }
  function inspect() {
    const m = selected(), form = el('fields');
    form.replaceChildren();
    el('actor').value = m?.key || '';
    el('copy').disabled = !m?.named;
    el('delete').disabled = !m?.named;
    el('here').disabled = !m;
    el('selection').textContent = m ? `${m.row.definition || m.row.actor} · ${m.named ? 'Model and kind effects apply to all of this kind.' : 'Wave spawn'}` : 'Click a marker to inspect or drag it to move.';
    if (!m) return;
    function number(label, value, update, optional = false, integer = false) {
      const field = document.createElement('label'), input = document.createElement('input');
      input.type = 'number'; input.step = integer ? '1' : 'any'; input.required = !optional;
      if (integer) input.min = 1;
      input.value = value ?? '';
      input.onchange = () => {
        if (!input.reportValidity()) { input.value = value ?? ''; return; }
        change(() => update(input.value === '' ? undefined : input.valueAsNumber));
      };
      field.append(label,input); form.append(field);
    }
    for (const [i,label] of ['X','Y','Z'].entries()) number(label, m.row.at[i], n => {
      const at = m.row.at.slice(); at[i] = n; move(m, at);
    });
    const kind = fight.kinds[m.row.definition];
    const hunter = kind?.behaviour;
    if (kind && (kind.side ?? 'enemy') === 'enemy' && !m.row.behaviour &&
        (!hunter || typeof hunter === 'object') && (hunter?.mode ?? 'melee') === 'melee' &&
        (hunter?.flock_hit || Object.values(fight.actors || {}).some(a => a.interact?.gather_at))) {
      number('Stray damage · all ' + m.row.definition + ' (blank: players only)', hunter?.flock_hit, n => {
        if (n !== undefined) (kind.behaviour ||= {}).flock_hit = n;
        else if (hunter) {
          delete hunter.flock_hit;
          if (!Object.keys(hunter).length) delete kind.behaviour;
        }
      }, true, true);
    }
    if (!m.named) return;
    number('Heading · rad', m.row.heading ?? 0, n => { m.row.heading = n; });
    if (kind) {
      for (const [id,label] of [['model_id','Model'],['wake_effect_id','Wake effect'],['death_effect_id','Death effect'],['overhead_effect_id','Overhead effect']]) {
        number(label,kind[id],n => { if (n === undefined) delete kind[id]; else kind[id] = n; },id !== 'model_id',true);
      }
    }
    const behaviour = m.row.behaviour;
    if (behaviour?.mode === 'stationary' && (behaviour.summon_outlet ||
        behaviour.rules?.some(rule => rule.do?.some(a => a.summon && ['self','own'].includes(a.summon.at ?? 'self'))))) {
      const outlet = behaviour.summon_outlet;
      const group = document.createElement('fieldset');
      const title = document.createElement('legend');
      title.textContent = 'Summon from opening';
      group.append(title);
      function field(label, id, min, max, step) {
        const wrap = document.createElement('label'), input = document.createElement('input');
        Object.assign(input, {type:'number', min, max, step, value:outlet?.[id] ?? '', required:true});
        wrap.append(label,input); group.append(wrap);
        return input;
      }
      const animation = field('Cast animation','animation',1,2147483647,1);
      const effect = field('Cast effect','effect',1,2147483647,1);
      const forward = field('Forward · m','forward_m',0,behaviour.chase_limit ?? 40,'any');
      const up = field('Up · m','up_m',0,behaviour.chase_limit ?? 40,'any');
      up.required = false;
      up.placeholder = '0';
      const apply = document.createElement('button'), clear = document.createElement('button');
      apply.type = clear.type = 'button';
      apply.textContent = 'Set opening'; clear.textContent = 'Use ring';
      clear.disabled = !outlet;
      apply.onclick = () => {
        if (![animation,effect,forward,up].every(input => input.reportValidity())) return;
        change(() => { behaviour.summon_outlet = {
          animation:animation.valueAsNumber, effect:effect.valueAsNumber, forward_m:forward.valueAsNumber,
          ...(up.value === '' ? {} : {up_m:up.valueAsNumber})
        }; });
      };
      clear.onclick = () => change(() => { delete behaviour.summon_outlet; });
      group.append(apply,clear); form.append(group);
    }
    if (m.row.pose || m.row.interact || kind?.interact) {
      for (const id of ['animation','effect']) number('Pose ' + id,m.row.pose?.[id],n => {
        if (n === undefined) {
          if (m.row.pose) delete m.row.pose[id];
          if (!Object.keys(m.row.pose || {}).length) delete m.row.pose;
        } else (m.row.pose ||= {})[id] = n;
      },true,true);
    }
  }
  el('fields').onsubmit = e => e.preventDefault();
  el('delete').onclick = () => change(() => { delete fight.actors[key]; key = null; });
  el('actor').onchange = () => {
    key = el('actor').value; tool = null;
    const m = selected();
    if (m) { [view.x, el('y').value, view.z] = m.row.at; }
    inspect(); palette(); draw();
  };
  function refresh() {
    markers = [];
    function add(id,row,named) {
      if (point(row.at)) markers.push({key:id,row,named,tag:category(fight.kinds[row.definition],row)});
      else if (typeof row.at === 'string') {
        // Named point lists are shared by waves. Edit the source point, never flatten the list.
        const points = fight.points?.[row.at] || [];
        points.forEach((at,i) => {
          const slot = {definition:row.definition, get at() { return points[i]; }, set at(v) { points[i] = v; }};
          markers.push({key:`${id} · ${row.at}[${i}]`,row:slot,named:false,tag:category(fight.kinds[row.definition],row)});
        });
      }
    }
    for (const [id,row] of Object.entries(fight.actors || {})) add(id,row,true);
    for (const wave of fight.waves || []) wave.spawn.forEach((row,i) => add(`${wave.id} #${i+1}`,row,false));
    el('actor').replaceChildren(new Option('Select actor…',''), ...markers.map(m => new Option(m.key,m.key)));
    const pinned = checkpoint?.custom ? checkpoint : null;
    checkpoints = [{name:'Entrance',at:fight.place.arrive}];
    for (const room of fight.place.rooms || []) {
      const at = room.box.slice(0,3).map((v,i) => (v+room.box[i+3])/2);
      checkpoints.push({name:`Room · ${room.id}`, at});
    }
    for (const [name, spots] of Object.entries(fight.points || {})) {
      spots.forEach((at,i) => { if (point(at)) checkpoints.push({name:`${name} ${i+1}`,at}); });
    }
    for (const m of markers) if (m.tag === 'boss') checkpoints.push({name:'Boss · ' + m.key,at:m.row.at});
    for (const row of cues) if (row.name && point(row.at)) checkpoints.push({name:row.name, at:row.at, frame:row.frame, take:row.take});
    if (pinned) checkpoints.push(pinned);
    checkpoint = checkpoints.find(p => p.name === checkpoint?.name) || checkpoints[0];
    jumpList(); inspect(); palette(); buttons(); draw();
    const evidence = el('source'); evidence.replaceChildren();
    for (const row of fight.source) {
      const p = document.createElement('p'); p.textContent = `${row.kind}: ${row.evidence}`; evidence.append(p);
    }
    const pre = document.createElement('pre'); pre.textContent = pack(fight.script || []); evidence.append(pre);
  }
  function jumpList() {
    el('jump').replaceChildren(...checkpoints.map((p,i) => new Option(p.name,String(i))));
    el('jump').value = String(checkpoints.indexOf(checkpoint));
  }
  function pin(name, at) {
    if (!point(at) || busy) return;
    checkpoint = {name, at:at.slice(), custom:true};
    checkpoints = checkpoints.filter(p => !p.custom); checkpoints.push(checkpoint);
    tool = null; palette(); jumpList(); buttons(); draw();
    message(`${name} · ${at.join(', ')}. Check the floor and clearance before rehearsing.`);
  }
  el('here').onclick = () => pin('Pin · ' + key,selected().row.at);
  el('jump').onchange = () => {
    checkpoint = checkpoints[el('jump').selectedIndex];
    [view.x, el('y').value, view.z] = checkpoint.at;
    if (Number.isFinite(checkpoint.frame)) seek(checkpoint.frame,checkpoint.take);
    draw();
  };

  // North is +Z, as in Studio's world map. Keep separate floors distinct even on a flat grid.
  function screen(x,z) { return [width/2 + (x-view.x)*view.scale, height/2 - (z-view.z)*view.scale]; }
  function world(x,y) { return [view.x + (x-width/2)/view.scale,view.z - (y-height/2)/view.scale]; }
  function spot(x,z,y) {
    const h = el('ground').checked && grid ? gridHeight(grid,x,z) : null;
    const floor = h ?? y ?? el('y').valueAsNumber;
    if (!Number.isFinite(floor)) throw new Error('Set the floor height first.');
    if (fight.place.fall_below != null && floor <= fight.place.fall_below) throw new Error('Point is below the playable floor.');
    return [round(x),floor,round(z)];
  }
  function fit() {
    if (!fight) return;
    const points = [...markers.map(m => m.row.at),fight.place.arrive,...checkpoints.map(p => p.at)];
    const xs = points.map(p => p[0]), zs = points.map(p => p[2]);
    const x0 = Math.min(...xs), x1 = Math.max(...xs), z0 = Math.min(...zs), z1 = Math.max(...zs);
    view.x = (x0+x1)/2; view.z = (z0+z1)/2;
    view.scale = Math.min(canvas.clientWidth/(x1-x0+24), canvas.clientHeight/(z1-z0+24));
    draw();
  }
  function zoom(k,x=width/2,y=height/2) {
    const [a,b] = world(x,y);
    view.scale = Math.max(.02,Math.min(120,view.scale*k));
    const [c,d] = world(x,y); view.x += a-c; view.z += b-d; draw();
  }
  el('fit').onclick = fit;
  el('out').onclick = () => zoom(.7);
  el('in').onclick = () => zoom(1/.7);
  for (const id of ['floor','y','dots','path']) el(id).oninput = draw;
  function visible(at) { return !el('floor').checked || Math.abs(at[1]-el('y').valueAsNumber) <= 3; }
  function disc(x,y,r,color,stroke) {
    ctx.beginPath(); ctx.arc(x,y,r,0,Math.PI*2);
    if (color) { ctx.fillStyle = color; ctx.fill(); }
    if (stroke) { ctx.strokeStyle = stroke; ctx.stroke(); }
  }
  function caption(text,x,y) {
    ctx.fillStyle='#101b2ce6'; ctx.fillRect(x-3,y-12,ctx.measureText(text).width+6,17);
    ctx.fillStyle = '#f2f7ff'; ctx.fillText(text,x,y);
  }
  function draw() {
    if (el('board').offsetWidth === 0) return;
    const ratio = devicePixelRatio || 1;
    width = canvas.clientWidth; height = canvas.clientHeight;
    if (canvas.width !== Math.round(width*ratio) || canvas.height !== Math.round(height*ratio)) {
      canvas.width = Math.round(width*ratio); canvas.height = Math.round(height*ratio);
    }
    ctx.setTransform(ratio,0,0,ratio,0,0); ctx.clearRect(0,0,width,height);
    ctx.font = '12px system-ui';
    if (!fight) { caption('Open a fight to view the encounter map',20,height/2); return; }
    if (relief) {
      ctx.globalAlpha = .58;
      ctx.drawImage(relief,...screen(grid.minX-grid.cell/2,grid.minZ+(grid.rows-.5)*grid.cell),grid.cols*grid.cell*view.scale,grid.rows*grid.cell*view.scale);
      ctx.globalAlpha = 1;
    }
    const step = 10 ** Math.ceil(Math.log10(25/view.scale));
    const [left,top] = world(0,0);
    ctx.beginPath();
    for (let x = Math.ceil(left/step)*step; x <= left+width/view.scale; x+=step) {
      const [sx] = screen(x,0); ctx.moveTo(sx,0); ctx.lineTo(sx,height);
    }
    for (let z = Math.floor(top/step)*step; z >= top-height/view.scale; z-=step) {
      const sy = screen(0,z)[1]; ctx.moveTo(0,sy); ctx.lineTo(width,sy);
    }
    ctx.strokeStyle = '#8db1d72e'; ctx.lineWidth = 1; ctx.stroke();
    if (samples.length && el('path').checked) {
      ctx.beginPath();
      let gap = true;
      for (const p of samples) {
        if (p.confidence === 0) { gap = true; continue; }
        const [x,y] = screen(p.x,p.z);
        if (gap) ctx.moveTo(x,y); else ctx.lineTo(x,y);
        gap = false;
      }
      ctx.strokeStyle = '#66dfd3a6'; ctx.lineWidth = 2; ctx.stroke();
    }
    for (const room of fight.place.rooms || []) {
      const [x,y,z,x1,y1,z1] = room.box;
      if (el('floor').checked && (el('y').valueAsNumber < y || el('y').valueAsNumber > y1)) continue;
      const [a,b] = screen(x,z1);
      ctx.strokeStyle = '#82afd5'; ctx.strokeRect(a,b,(x1-x)*view.scale,(z1-z)*view.scale);
      caption(room.id,a+6,b+16);
    }
    for (const [label,p] of [['Entry',fight.place.arrive],['Exit',fight.place.exit_door]]) {
      if (!point(p) || !visible(p)) continue;
      const [x,y] = screen(p[0],p[2]); disc(x,y,4,'#ffffff'); caption(label,x+9,y+5);
    }
    for (const rule of [...(fight.script || []),...(fight.waves || [])]) {
      const area = rule.when?.player_within;
      for (const at of fight.points?.[area?.point] || []) if (area && visible(at)) {
        ctx.setLineDash([4,4]); disc(...screen(at[0],at[2]),area.m*view.scale,'#ffcd7320','#ffcd73'); ctx.setLineDash([]);
      }
    }
    let n = 0;
    for (const m of markers) {
      if (!visible(m.row.at)) continue;
      const [x,y] = drag?.m === m ? drag.to : screen(m.row.at[0],m.row.at[2]);
      n++;
      ctx.lineWidth = m.key === key ? 3 : 1.5;
      const color = colors[m.tag];
      disc(x,y,m.tag === 'boss' ? 7 : 4.5,m.row.dormant ? '#101b2c' : color,m.key === key ? 'white' : m.row.dormant ? color : '#101b2c');
      if (m.key === key && Number.isFinite(m.row.heading)) {
        const h = m.row.heading;
        ctx.beginPath(); ctx.moveTo(x,y); ctx.lineTo(x+18*Math.sin(h),y-18*Math.cos(h)); ctx.stroke();
      }
    }
    if (sample) {
      ctx.lineWidth = 1.6;
      if (el('dots').checked) for (const [x,z] of sample.dots) disc(...screen(x,z),7,null,'#ffcc73');
      disc(...screen(sample.x,sample.z),6,'#66dfd3','white');
    }
    const [cx,cy] = screen(checkpoint.at[0],checkpoint.at[2]);
    ctx.lineWidth = 2; ctx.strokeStyle = '#fff'; ctx.strokeRect(cx-8,cy-8,16,16);
    const m = selected();
    if (m && visible(m.row.at)) {
      const [x,y] = drag?.m === m ? drag.to : screen(m.row.at[0],m.row.at[2]);
      caption(`${key} · Y ${m.row.at[1]}`,x+9,y-8);
    }
    el('overlay').textContent = `${tool ? 'Placing · ' + tool : `${n}/${markers.length} markers`} · ${step} m grid · +Z ↑`;
    el('map-info').textContent = `${grid ? 'Terrain' : 'Schematic · no terrain grid'} · Square: checkpoint · Outlined: dormant · Gold rings: estimates · Teal: filmed path`;
  }
  new ResizeObserver(draw).observe(canvas);
  function cursor(e) { const r = canvas.getBoundingClientRect(); return [e.clientX-r.left,e.clientY-r.top]; }
  function hit(x,y) {
    let best, dist = 11;
    for (const m of markers) {
      if (!visible(m.row.at)) continue;
      const [a,b] = screen(m.row.at[0],m.row.at[2]);
      const d = Math.hypot(a-x,b-y);
      if (d < dist || (d === dist && m.key === key)) { dist = d; best = m; }
    }
    return best;
  }
  canvas.onwheel = e => { e.preventDefault(); zoom(Math.exp(-e.deltaY*.0015),...cursor(e)); };
  canvas.ondragover = e => { if (e.dataTransfer.types.includes('application/x-studio-prop')) e.preventDefault(); };
  canvas.ondrop = action(e => {
    e.preventDefault(); if (fight) place(e.dataTransfer.getData('application/x-studio-prop'),spot(...world(...cursor(e))));
  });
  canvas.onpointerdown = e => {
    if (!fight || busy || e.button !== 0) return;
    const from = cursor(e);
    drag = {from,to:from,m:tool ? null : hit(...from),x:view.x,z:view.z};
    canvas.setPointerCapture(e.pointerId);
  };
  canvas.onpointermove = e => {
    const at = cursor(e), [x,z] = world(...at), m = hit(...at);
    el('pos').textContent = `X ${x.toFixed(2)} · Z ${z.toFixed(2)}${m ? ' · ' + m.key : ''}`;
    if (!drag) return;
    drag.to = at;
    if (!drag.m && !tool) {
      view.x = drag.x - (at[0]-drag.from[0])/view.scale;
      view.z = drag.z + (at[1]-drag.from[1])/view.scale;
    }
    draw();
  };
  canvas.onpointercancel = () => { drag = null; draw(); };
  canvas.onpointerup = action(e => {
    if (!drag) return;
    const {m,from} = drag; drag = null;
    const [a,b] = cursor(e), [x,z] = world(a,b);
    if (tool) return place(tool,spot(x,z));
    const moved = Math.hypot(a-from[0],b-from[1]) > 3;
    if (m) {
      key = m.key;
      if (moved) change(() => move(m,spot(x,z,m.row.at[1])));
      else el('y').value = m.row.at[1];
    } else if (!moved) {
      key = null;
      let nearest, best = 10/view.scale;
      if (el('path').checked) for (const p of samples) {
        if (p.confidence === 0) continue;
        const delta = Math.hypot(p.x-x,p.z-z);
        if (delta < best) { best = delta; nearest = p; }
      }
      if (nearest) seek(nearest.frame,nearest.take);
    }
    inspect(); draw();
  });
  document.addEventListener('keydown', e => {
    if (tab === 'dungeon' && e.key === 'Escape') { drag = null; choose(null); }
  });

  // Both media inputs remain local. The timeline uses actual cue pairs, never a time stretch.
  function pause() { video.pause(); take.pause(); }
  function unlink() {
    link = null; el('sync').textContent = 'Link at current frames';
    el('align').textContent = 'Independent frames · use a report checkpoint or link by hand.';
  }
  function sync() {
    if (link === null || !take.readyState) return;
    take.currentTime = Math.max(0,Math.min(take.duration,video.currentTime+link));
  }
  function seek(frame, nativeTime) {
    pause();
    if (!video.readyState) return message('Open the original video to seek.','warn');
    if (Number.isFinite(nativeTime)) {
      unlink(); if (take.readyState && !take.hidden) take.currentTime = nativeTime;
      el('align').textContent = `Recorded cue · take ${nativeTime.toFixed(3)} s`;
    }
    video.currentTime = Math.max(0,Math.min(video.duration,frame/fps()));
    sync();
  }
  function clearMedia(target) {
    if (!target.hasAttribute('src')) return;
    target.onerror = null;
    URL.revokeObjectURL(target.src);
    target.removeAttribute('src');
    target.title = '';
    if (target !== still) target.load();
    el('pair').disabled = true;
  }
  function media(target, f) {
    pause(); unlink();
    clearMedia(target);
    if (target !== video) clearMedia(target === take ? still : take);
    target.src = URL.createObjectURL(f);
    target.title = f.name;
    target.onerror = () => message('Cannot decode ' + f.name,'bad');
  }
  file('video-file', f => media(video,f));
  file('take-file', f => {
    take.hidden = f.type.startsWith('image/'); still.hidden = !take.hidden;
    el('sync').disabled = take.hidden;
    media(take.hidden ? still : take,f);
  });
  function update() {
    const frame = Math.round(video.currentTime*fps());
    el('time').textContent = `${video.currentTime.toFixed(3)} s · #${frame}`;
    el('pair').disabled = !video.readyState || video.seeking || (take.hidden ? !still.naturalWidth : !take.readyState || take.seeking);
    if (!samples.length) return;
    let lo = 0, hi = samples.length;
    while (lo < hi) { const mid = (lo+hi)>>1; if (samples[mid].frame <= frame) lo = mid+1; else hi = mid; }
    sample = samples[Math.max(0,lo-1)];
    if (lo < samples.length && samples[lo].frame-frame < frame-sample.frame) sample = samples[lo];
    const error = Math.abs(sample.frame-frame);
    if (sample.confidence === 0 || (error > fps() && !sample.name)) sample = null;
    el('trace-pin').disabled = !sample;
    el('sample').textContent = sample ? `${sample.name || 'Estimate'} #${sample.frame} · X ${round(sample.x)} Z ${round(sample.z)} · ${sample.dots.length} dots${Number.isFinite(sample.confidence) ? ' · confidence ' + sample.confidence.toFixed(2) : ''}` : 'Outside trace coverage';
    draw();
  }
  file('track', async f => {
    if (!fight) throw new Error('Open the corresponding fight first.');
    const data = JSON.parse(await f.text());
    if (data.fight !== fight.id || !(data.fps >= 1 && data.fps <= 240)) throw new Error('Trace fight ID or frame rate does not match.');
    const rows = data.samples || data.legs || data.steps || data.events;
    if (!Array.isArray(rows) || !rows.length) throw new Error('Expected a trace, Studio route or Replay report.');
    const next = rows.map(r => ({frame:r.frame ?? Math.round(r.t*data.fps), x:r.x ?? r.at?.[0], z:r.z ?? r.at?.[2],
      dots:r.dots || [], confidence:r.confidence, name:r.name, at:r.at, take:r.take}));
    if (next.some((r,i) => !Number.isSafeInteger(r.frame) || r.frame < 0 || (i && r.frame <= next[i-1].frame) ||
      !Number.isFinite(r.x) || !Number.isFinite(r.z) || !Array.isArray(r.dots) || r.dots.some(p => !Array.isArray(p) || p.length !== 2 || !p.every(Number.isFinite)))) {
      throw new Error('Trace needs ascending frame numbers and finite X/Z coordinates.');
    }
    if (samples.length && fps() !== Number(data.fps)) throw new Error('Frame rate differs from the loaded track. Reopen the fight before changing recordings.');
    if (data.samples) samples = next;
    else {
      if (!samples.length || samples === cues) samples = next;
      cues = next;
    }
    el('fps').value = data.fps; unlink(); update(); refresh();
    message(`${data.video || f.name} · ${samples.length} samples · ${cues.length} cues. Compare the same recording; never treat dots as confirmed actors.`);
  });
  el('trace-pin').onclick = action(() => pin(`Frame ${sample.frame}`,spot(sample.x,sample.z,sample.at?.[1])));
  el('fps').onchange = update;
  for (const [id,delta] of [['prev',-1],['next',1]]) el(id).onclick = () => seek(Math.round(video.currentTime*fps())+delta);
  el('sync').onclick = () => {
    if (link !== null) return unlink();
    if (!video.readyState || !take.readyState) return message('Open both videos to link them.','warn');
    pause(); link = take.currentTime-video.currentTime;
    el('sync').textContent = 'Unlink frames'; el('align').textContent = `Take offset ${link.toFixed(3)} s · scrub reference to compare`;
  };
  video.ontimeupdate = () => { update(); if (!video.paused) sync(); };
  video.onseeked = () => { sync(); update(); };
  video.onloadeddata = video.onseeking = take.onloadeddata = take.onseeking = take.onseeked = still.onload = update;
  el('pair').onclick = action(() => {
    pause();
    const image = document.createElement('canvas'); image.width = 1920; image.height = 762;
    const c = image.getContext('2d'); c.fillStyle='#101b2c'; c.fillRect(0,0,image.width,image.height);
    c.fillStyle='white'; c.font='20px system-ui';
    for (const [i,src] of [video,take.hidden ? still : take].entries()) {
      const w = src.videoWidth || src.naturalWidth, h = src.videoHeight || src.naturalHeight;
      const k = Math.min(960/w,720/h);
      c.drawImage(src,i*960+(960-w*k)/2,42+(720-h*k)/2,w*k,h*k);
      c.fillText(`${i ? 'Studio' : 'Reference'} · ${src.title} ${src === still ? '' : src.currentTime.toFixed(3)+' s'}`,i*960+12,28,930);
    }
    image.toBlob(blob => download(`${fight?.id || 'comparison'}-frame-${Math.round(video.currentTime*fps())}.png`,blob));
  });
  async function show() {
    draw(); buttons();
    if (opened) return;
    try {
      const result = await api('/api/content');
      if (!result.ok || !result.body.files) return;
      for (const name of result.body.files.filter(n => /^fights\/\d+\.json$/.test(n))) {
        el('file').add(new Option(name.slice(7,-5),name));
      }
      opened = true;
    } catch { message('Studio server unavailable. Open a local fight to work offline.'); }
  }
  return {show,pause};
})();
