// One view of the selected draft, independent of live content and game input.
const studioPreview = (() => {
  'use strict';
  const map = $('preview-map'), ctx = map.getContext('2d');
  const drafts = {};
  const selected = '#ffcb72', player = '#61e2cc', neutral = '#87a4c4';
  const point = v => Array.isArray(v) && v.length === 3 && v.every(Number.isFinite);
  const position = p => p.map(fmt).join(', ');
  const text = (id, value) => { $('preview-' + id).textContent = value; };
  let mode, live, pending = false, session, drag, camera;

  // The standard Ego broker authenticates once, without a URL token. No mouse,
  // keyboard or general console access is requested by either editor.
  if (egoMode) window.connect = key => {
    delete window.connect;
    $('ego-panel').hidden = false;
    const view = $('preview-ego'), socket = new WebSocket(`ws://${location.host}/game`);
    let frames = 0, outstanding = false;
    function next() {
      if (session && !document.hidden && !outstanding && socket.readyState === WebSocket.OPEN) {
        outstanding = true;
        socket.send('frame');
      }
    }
    socket.onopen = () => socket.send(key);
    socket.onmessage = async ({data}) => {
      if (typeof data === 'string') {
        const info = JSON.parse(data);
        if (info.play || session) return socket.close();
        session = key;
        key = null;
        $('ego-session').textContent = `${info.lane} :${info.display} / ${info.run.slice(-8)}`;
        showTab('behavior');
      } else {
        let bitmap;
        try {
          bitmap = await createImageBitmap(data);
          if (socket.readyState !== WebSocket.OPEN) return;
          view.getContext('2d').drawImage(bitmap, 0, 0, view.width, view.height);
          view.dataset.frames = ++frames;
          $('ego-health').textContent = 'Live · View only · Changes stay in this run';
          outstanding = false;
        } catch { socket.close(); }
        finally { bitmap?.close(); }
      }
      next();
    };
    document.addEventListener('visibilitychange', next);
    socket.onclose = () => {
      session = key = live = null;
      document.removeEventListener('visibilitychange', next);
      view.hidden = true;
      $('ego-health').textContent = 'Session disconnected. Export unsaved drafts before leaving.';
      $('status').textContent = 'Ego offline';
      draw();
    };
  };
  function request(path, options = {}) {
    if (!session || !path.startsWith('/api/')) throw new Error('Ego session disconnected.');
    const headers = new Headers(options.headers);
    headers.set('Authorization', 'Bearer ' + session);
    return fetch(path, {...options, headers, mode:'same-origin', cache:'no-store', redirect:'error'});
  }
  async function sync() {
    if (!mode || pending || document.hidden || (egoMode && !session)) return;
    pending = true;
    try {
      const {ok, body} = await api('/api/state', {signal:AbortSignal.timeout(8000)});
      live = ok && point(body.character?.position) ? body : null;
    } catch { live = null; }
    finally { pending = false; }
    if (!mode || (egoMode && !session)) return;
    $('status').textContent = live ? `Live · Zone ${live.character.zone_id}` : 'No live character';
    draw();
  }

  function shape(a) {
    const type = a.getAttribute('shape');
    const at = n => ['x','y','z'].map(k => a.hasAttribute(k + n) ? Number(a.getAttribute(k + n)) : NaN);
    const lo = at(1);
    if (!point(lo)) return;
    if (type === 'sphere') {
      const r = Math.abs(Number(a.getAttribute('radius')));
      if (Number.isFinite(r)) return {at:lo, r};
    } else if (type === 'box') {
      const hi = at(2);
      if (point(hi)) return {at:lo.map((v,i) => (v + hi[i])/2), half:lo.map((v,i) => Math.abs(v - hi[i])/2)};
    }
  }
  function region({area, areas, filename}) {
    const s = shape(area);
    text('name', `${area.getAttribute('name')} · #${area.getAttribute('id')}`);
    if (!s) { text('hint', 'No footprint for this shape.'); return; }
    const properties = [];
    const seen = new Set();
    for (let node = area; node && !seen.has(node);) {
      seen.add(node);
      properties.push(...node.children);
      const parent = node.getAttribute('parentAreaId');
      node = parent && areas.find(a => a.getAttribute('id') === parent);
    }
    const physics = properties.find(p => p.getAttribute('type') === 'Physics');
    const fx = properties.filter(p => p.getAttribute('type') === 'CompositeEffect').map(p => p.getAttribute('CompositeEffectDefId'));
    const stats = [position(s.at), s.half ? s.half.map(h => fmt(h*2)).join(' × ') + ' m' : `r ${fmt(s.r)} m`];
    if (physics) {
      for (const k of ['JumpHeightScalar','GravityScalar','BounceScalar','BounceVelocityCap','AutoJump']) {
        if (physics.hasAttribute(k)) stats.push(k.replace('HeightScalar','').replace('Scalar','') + ' ' + fmt(+physics.getAttribute(k)));
      }
    }
    if (fx.length) stats.push('FX ' + fx.join(', '));
    text('params', stats.join(' · '));
    text('hint', 'Drag the gold center to move X/Z. This overlays draft geometry; XML physics load with the client zone.');
    const enabled = area.getAttribute('AreaEnabled') !== '0';
    text('badge', enabled ? area.getAttribute('shape') : 'Disabled');
    const c = live?.character, place = drafts.behavior?.fight?.place;
    const zone = c?.zone_id === 0 ? 'FabledRealms' : (c?.zone_id === place?.zone ? place?.arena : c?.zone_name);
    const same = c && zone && filename.toLowerCase() === (zone + 'Areas.xml').toLowerCase();
    if (same) {
      const offset = c.position.map((v,i) => Math.abs(v - s.at[i]));
      const inside = s.half ? offset.every((v,i) => v <= s.half[i]) : Math.hypot(...offset) <= s.r;
      text('live', `Player ${inside ? 'inside' : 'outside'} draft · ${Math.hypot(...offset).toFixed(1)} m from center${enabled ? '' : ' · Disabled'}`);
    } else if (c) text('live', `Player · ${position(c.position)} · Zone not matched to this XML`);
    return {center:s.at, range:Math.max(12, (s.half ? Math.max(s.half[0],s.half[2]) : s.r) * 1.65),
      focus:s, others:drafts.area.neighbors, me:same && c.position};
  }
  function encounter({fight, kind, rule, action}) {
    const spawn = kind.startsWith('actor:') && fight.actors[kind.slice(6)];
    const actor = spawn || (kind && fight.kinds[kind]), brain = actor && actor.behaviour;
    const branch = (kind ? brain?.rules : fight.script)?.[rule];
    const step = branch?.do?.[action];
    const trigger = branch?.when?.player_within;
    const resolve = v => point(v) ? v : fight.points?.[v]?.[0];
    const actors = [...Object.values(fight.actors || {}), ...(fight.waves || []).flatMap(w => w.spawn || [])];
    const tag = step?.on || Object.values(branch?.when || {})[0]?.tag;
    const target = typeof tag === 'string' && tag.startsWith('actor:') && fight.actors?.[tag.slice(6)];
    const focus = spawn || target || actors.find(a => a.definition === kind && point(resolve(a.at)));
    const center = resolve(trigger?.point) || resolve(focus?.at) || fight.place.arrive;
    const radius = trigger?.m ?? brain?.notice;
    const range = Number.isFinite(radius) && radius > 0 ? radius : 0;
    const match = live?.character.zone_id === fight.place.zone;
    text('badge', `Fight ${fight.id}`);
    text('name', [actor?.name || kind || 'Encounter script', branch?.id].filter(Boolean).join(' / '));
    text('params', [range && `${trigger ? 'Trigger' : 'Notice'} ${range} m`, branch && JSON.stringify(branch.when),
      branch?.if?.length && JSON.stringify(branch.if), step && JSON.stringify(step)].filter(Boolean).join(' · '));
    text('hint', 'Gold: authored focus and range. Blue: spawn positions, including waves. Teal: live player in this zone.');
    if (live) {
      const active = live.summary?.encounter?.active;
      text('live', `${active ? `Fight ${active.encounter_id} · ${active.phase}` : 'No active fight'} · Player ${position(live.character.position)}`);
    }
    if (!point(center)) return;
    return {center, range:Math.max(24, range * 1.3), focus:{at:center,r:range}, me:match && live.character.position,
      others:actors.map(a => resolve(a.at)).filter(point).map(at => ({at,r:0}))};
  }
  function draw() {
    if (!mode || drag) return;
    const draft = drafts[mode];
    const w = map.clientWidth, h = map.clientHeight;
    if (!w || !h) return;
    const dpr = window.devicePixelRatio || 1;
    if (map.width !== Math.round(w*dpr) || map.height !== Math.round(h*dpr)) {
      map.width = Math.round(w*dpr); map.height = Math.round(h*dpr);
    }
    ctx.setTransform(dpr,0,0,dpr,0,0);
    ctx.clearRect(0,0,w,h);
    for (const name of ['name','badge','params','hint']) text(name,'');
    text('live', live ? `Player · ${position(live.character.position)}` : 'No live position');
    const area = mode === 'area';
    const scene = area ? draft?.area && region(draft) : draft?.fight && encounter(draft);
    camera = null;
    map.style.cursor = area && scene ? 'grab' : 'default';
    if (!scene) {
      ctx.fillStyle = neutral; ctx.textAlign = 'center'; ctx.font = '13px system-ui';
      ctx.fillText(area ? 'Select or create an area' : 'Open a fight to see its actors', w/2,h/2);
      return;
    }
    const {center, range, focus, others, me} = scene;
    const scale = h / (2*range);
    if (!Number.isFinite(scale) || scale <= 0 || !Number.isFinite(38/scale)) return;
    camera = {center, scale};
    const grid = Math.pow(2, Math.round(Math.log2(38/scale)));
    if (!Number.isFinite(grid) || grid*scale < 1) return;
    ctx.strokeStyle = '#243b53'; ctx.lineWidth = 1; ctx.beginPath();
    for (let x=w/2%(grid*scale); x<w; x+=grid*scale) { ctx.moveTo(x,0); ctx.lineTo(x,h); }
    for (let y=h/2%(grid*scale); y<h; y+=grid*scale) { ctx.moveTo(0,y); ctx.lineTo(w,y); }
    ctx.stroke(); ctx.textAlign = 'left'; ctx.font = '11px system-ui'; ctx.fillStyle = '#bdcfe7';
    ctx.fillText(`+Z ↑   ${fmt(grid)} m / square`, 9, 16);
    function mark(s, color, size) {
      const x = w/2 + (s.at[0]-center[0])*scale, y = h/2 - (s.at[2]-center[2])*scale;
      if (![x,y].every(Number.isFinite)) return;
      const padding = Math.max(size, (s.r || (s.half && Math.max(s.half[0],s.half[2])) || 0) * scale);
      if (x < -padding || y < -padding || x > w+padding || y > h+padding) return;
      ctx.beginPath();
      if (s.half) {
        const dx = s.half[0]*scale, dz = s.half[2]*scale;
        ctx.rect(x-dx,y-dz,2*dx,2*dz);
      } else if (s.r) ctx.arc(x,y,s.r*scale,0,2*Math.PI);
      ctx.strokeStyle = color; ctx.stroke();
      if (color === selected) { ctx.fillStyle = color + '22'; ctx.fill(); }
      ctx.beginPath(); ctx.arc(x,y,size,0,2*Math.PI); ctx.fillStyle = color; ctx.fill();
    }
    for (const other of others) mark(other,neutral+'88',2);
    mark(focus,selected,5);
    if (me) mark({at:me},player,4);
  }
  map.onpointerdown = e => {
    if (!camera || mode !== 'area' || e.button !== 0 || Math.hypot(e.offsetX - map.clientWidth/2,e.offsetY - map.clientHeight/2)>14) return;
    drag = {id:e.pointerId,x:e.offsetX,y:e.offsetY, area:drafts.area.area};
    map.setPointerCapture(e.pointerId);
  };
  map.onpointermove = e => {
    if (drag?.id !== e.pointerId) return;
    const dx = e.offsetX - drag.x, dy = e.offsetY - drag.y;
    const save = drag; drag = null; draw(); drag = save;
    ctx.beginPath(); ctx.moveTo(map.clientWidth/2,map.clientHeight/2);
    ctx.lineTo(map.clientWidth/2+dx,map.clientHeight/2+dy); ctx.strokeStyle = selected; ctx.stroke();
  };
  map.onpointerup = e => {
    if (drag?.id !== e.pointerId) return;
    const {x,y,area} = drag; drag = null;
    if (mode === 'area' && area === drafts.area.area && Math.hypot(e.offsetX-x,e.offsetY-y)>2) {
      const {center,scale} = camera;
      areaEditor.move(+(center[0]+(e.offsetX-x)/scale).toFixed(3),+(center[2]-(e.offsetY-y)/scale).toFixed(3));
    }
    draw();
  };
  map.onlostpointercapture = () => { if (drag) { drag = null; draw(); } };
  new ResizeObserver(draw).observe(map);
  function show(name) {
    mode = ['behavior','area'].includes(name) ? name : null;
    $('authoring').hidden = !mode;
    drag = null;
    if (mode) { draw(); sync(); }
  }
  function update(name, draft) {
    if (name === 'area' && draft.area) {
      draft.neighbors = draft.areas.filter(a => a !== draft.area).map(shape).filter(Boolean);
    }
    drafts[name] = draft;
    if (name === mode) draw();
  }
  return {show, update, request, sync};
})();
