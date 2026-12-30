// Client area files are XML fragments. Keep the actual nodes, including unknown properties.
const areaEditor = (() => {
  'use strict';
  const pane = $('area-editor');
  const el = key => $('area-' + key);
  pane.innerHTML = `
    <style>
      #area-editor :is(aside,article,section,label) { min-width:0; overflow-wrap:anywhere }
      #area-editor .files button { overflow-wrap:anywhere; padding:6px }
      #area-editor .files button:hover { border-color:var(--accent) }
      #area-editor input[type=search] { width:100%; margin-bottom:8px }
      #area-editor .author-actions { align-items:center }
      #area-editor .author-fields { margin-block:8px }
      #area-editor :invalid { border-color:var(--bad) }
      #area-editor .area-prop { border-top:1px solid var(--line); padding-block:9px }
      #area-editor summary { cursor:pointer; font-weight:600 }
      #area-editor pre { white-space:pre-wrap; max-height:250px; overflow:auto }
      #area-editor .area-end { margin-left:auto }
    </style>
    <section>
      <div class="author-actions">
        <input type="file" id="area-file" accept=".xml,application/xml,text/xml" hidden>
        <button id="area-open">Open XML</button>
        <button class="ghost" id="area-download">Download XML</button>
        <button class="ghost" id="area-save" title="Choose the same file to allow writing it in place">Save original…</button>
        <button class="ghost" id="area-undo">Undo</button>
        <strong id="area-filename" class="area-end"></strong>
      </div>
      <div class="muted" id="area-message" role="status"></div>
    </section>
    <div class="author-grid">
      <aside><section>
        <h2>Areas <span id="area-count"></span></h2>
        <input id="area-search" type="search" placeholder="Search ID or name" aria-label="Search area ID or name">
        <div class="row">
          <button class="ghost" id="area-nearby" title="Sort by distance from the live character and select the nearest match">Nearby</button>
          <button class="ghost" id="area-order" hidden>File order</button>
        </div>
        <small id="area-origin" class="muted"></small>
        <div class="files scroll" id="area-list"></div>
      </section></aside>
      <article>
        <section>
          <div class="author-actions">
            <select id="area-shape" aria-label="New area shape"><option value="sphere">Sphere</option><option value="box">Box</option></select>
            <button id="area-new">New area</button>
            <button class="ghost" id="area-clone">Clone</button>
            <button class="ghost" id="area-child">Child</button>
            <button class="ghost" id="area-delete">Delete</button>
          </div>
        </section>
        <div id="area-inspector"></div>
      </article>
    </div>`;

  const xml = new XMLSerializer();
  const parser = new DOMParser();
  const axes = ['x', 'y', 'z'];
  const physics = ['JumpHeightScalar', 'GravityScalar', 'BounceScalar', 'BounceVelocityCap', 'AutoJump'];
  const properties = a => Array.from(a.children).filter(p => p.localName === 'Property');
  const definitions = node => Array.from(node.children).filter(a => a.localName === 'AreaDefinition');
  const past = [];
  let root = parser.parseFromString('<fragment/>', 'application/xml').documentElement;
  let parent = root, areas = [], area = null, origin = null;
  let filename = 'Areas.xml', source = null, handle = null, prefix = '', newline = '\n';
  let revision = 0, serial = 0, saved = 0, busy = false, editing = null;

  function message(text, type = 'muted') {
    el('message').className = type;
    el('message').textContent = text;
  }
  const invalid = () => el('inspector').querySelector(':invalid');
  const dirty = () => revision !== saved || !!invalid();
  function ready() {
    if (busy) return false;
    const field = invalid();
    if (field) field.reportValidity();
    return !field;
  }
  function buttons() {
    el('filename').textContent = `${filename}${dirty() ? ' · edited' : ''}`;
    el('undo').disabled = !past.length && !invalid();
    el('download').disabled = !areas.length;
    el('save').hidden = !window.showOpenFilePicker || source === null;
    el('save').disabled = !areas.length || !dirty();
    el('nearby').disabled = !areas.length;
    el('clone').disabled = el('delete').disabled = !area;
    el('child').disabled = !area || !area.hasAttribute('id');
  }
  function preview() {
    if (!pane.closest('[hidden]')) studioPreview.update('area', {area, areas, filename});
  }
  window.addEventListener('beforeunload', event => {
    if (dirty()) { event.preventDefault(); event.returnValue = ''; }
  });

  // The synthetic root is only for parsing. Never write it into the client's file.
  function parse(text) {
    const header = text.match(/^\uFEFF?(?:<\?xml\s[^?]*\?>)?/)[0];
    const encoding = header.match(/encoding\s*=\s*['"]([^'"]+)['"]/i)?.[1];
    if (encoding && !/^utf-?8$/i.test(encoding)) throw Error('Open a UTF-8 XML file to avoid changing its encoding.');
    const doc = parser.parseFromString(header.replace(/^\uFEFF/, '') + '<fragment>' + text.slice(header.length) + '</fragment>', 'application/xml');
    const error = doc.querySelector('parsererror');
    if (error) throw Error('Invalid XML: ' + error.textContent.trim().slice(0, 240));
    const fragment = doc.documentElement;
    for (const child of fragment.childNodes) {
      if (child.nodeType === Node.TEXT_NODE && child.data.trim()) throw Error('Unexpected text outside area definitions.');
    }
    let container = fragment;
    if (fragment.childElementCount === 1 && fragment.firstElementChild.localName !== 'AreaDefinition') {
      container = fragment.firstElementChild;
    }
    const items = definitions(container);
    if (!items.length) throw Error('No AreaDefinition elements found. Choose a client Areas.xml file.');
    return {fragment, container, items, header};
  }
  function output() {
    const body = Array.from(root.childNodes, node => xml.serializeToString(node)).join('');
    const text = prefix + (newline === '\r\n' ? body.replace(/\n/g, newline) : body);
    parse(text); // Reject illegal XML characters before writing anything.
    return text;
  }
  async function readFile(file) {
    return new TextDecoder('utf-8', {fatal:true, ignoreBOM:true}).decode(await file.arrayBuffer());
  }
  async function perform(fn) {
    if (busy) return;
    busy = pane.inert = true;
    try { await fn(); }
    catch (e) { if (e.name !== 'AbortError') message(e.message, 'bad'); }
    finally { busy = pane.inert = false; buttons(); }
  }
  el('open').onclick = () => el('file').click();
  el('file').onchange = event => {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    perform(async () => {
      const text = await readFile(file), parsed = parse(text);
      if (dirty() && !confirm(`Discard unsaved changes to ${filename} and open ${file.name}?`)) return;
      root = parsed.fragment;
      parent = parsed.container;
      areas = parsed.items;
      area = areas[0];
      prefix = parsed.header;
      newline = text.includes('\r\n') ? '\r\n' : '\n';
      filename = file.name;
      source = text;
      handle = origin = null;
      revision = saved = 0;
      past.length = 0;
      el('search').value = '';
      refresh();
      message('Local XML loaded. Editing does not change the running client.');
    });
  };
  el('download').onclick = () => {
    if (!ready()) return;
    perform(() => {
      const link = document.createElement('a');
      link.href = URL.createObjectURL(new Blob([output()], {type:'application/xml;charset=utf-8'}));
      link.download = filename;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 10000);
      message('Download requested. The original file is unchanged.');
    });
  };
  el('save').onclick = () => {
    if (!ready()) return;
    perform(async () => {
      const target = handle || (await window.showOpenFilePicker({multiple:false, types:[
        {description:`Original file: ${filename}`, accept:{'application/xml':['.xml']}}
      ]}))[0];
      if (target.name !== filename || await readFile(await target.getFile()) !== source) {
        throw Error(`Choose the unchanged original ${filename}. If it changed on disk, download a copy instead.`);
      }
      const text = output();
      const writer = await target.createWritable();
      await writer.write(text);
      await writer.close();
      handle = target;
      source = text;
      saved = revision;
      message(`Saved ${filename}. Running client data was not reloaded.`, 'good');
    });
  };

  // History retains only changed nodes or attributes, not copies of the entire zone.
  function record(undo) {
    past.push({area, revision, undo});
    if (past.length > 80) past.shift();
    revision = ++serial;
    message('Local draft changed. Download XML to keep a copy.');
  }
  el('undo').onclick = () => {
    if (invalid()) {
      inspect(); buttons(); message('Discarded invalid input.'); return;
    }
    const entry = past.pop();
    if (!entry) return;
    entry.undo();
    area = entry.area;
    revision = entry.revision;
    areas = definitions(parent);
    refresh();
    message('Last edit undone.');
  };
  function insert(container, node) {
    const tail = container.lastChild;
    const trailing = tail?.nodeType === Node.TEXT_NODE && !tail.data.trim() ? tail : null;
    const gap = container.ownerDocument.createTextNode(container === parent ? (container.firstChild ? '\n' : '') : '\n    ');
    container.insertBefore(gap, trailing);
    container.insertBefore(node, trailing);
    record(() => { node.remove(); gap.remove(); });
  }
  function remove(node) {
    const container = node.parentNode, next = node.nextSibling;
    record(() => container.insertBefore(node, next));
    node.remove();
  }
  function nextId(nodes) {
    let highest = 0;
    for (const node of nodes) {
      const n = Number(node.getAttribute('id'));
      if (Number.isSafeInteger(n)) highest = Math.max(highest, n);
    }
    return highest + 1;
  }
  function create(container, tag, attrs) {
    const node = container.ownerDocument.createElementNS(container.namespaceURI, tag);
    for (const [key, value] of Object.entries(attrs)) node.setAttribute(key, value);
    return node;
  }
  function addArea(clone, child = false) {
    if (!ready()) return;
    const id = nextId(areas), shape = el('shape').value;
    const node = clone ? area.cloneNode(true) : create(parent, 'AreaDefinition', {
      name:`Area${id}`, id, shape, ...(shape === 'box' ? {x1:-5,y1:-5,z1:-5,x2:5,y2:5,z2:5} : {x1:0,y1:0,z1:0,radius:5})
    });
    if (clone) {
      node.setAttribute('id', id);
      node.setAttribute('name', (area.getAttribute('name') || 'Area') + (child ? ' child' : ' copy'));
      if (child) {
        node.setAttribute('parentAreaId', area.getAttribute('id'));
        for (const prop of properties(node)) prop.remove();
      }
    }
    insert(parent, node);
    areas.push(node);
    area = node;
    el('search').value = '';
    refresh();
  }
  el('new').onclick = () => addArea(false);
  el('clone').onclick = () => addArea(true);
  el('child').onclick = () => addArea(true, true);
  const hasChildren = node => areas.some(a => a.hasAttribute('parentAreaId') && a.getAttribute('parentAreaId') === node.getAttribute('id'));
  el('delete').onclick = () => {
    if (!ready()) return;
    if (hasChildren(area)) return message('Move or detach child areas before deleting this parent.', 'bad');
    if (!confirm(`Delete area ${area.getAttribute('id')} and all its properties?`)) return;
    const index = areas.indexOf(area);
    remove(area);
    areas.splice(index, 1);
    area = areas[index] || areas[index - 1] || null;
    refresh();
  };

  function center(node) {
    const shape = node.getAttribute('shape');
    if (shape !== 'sphere' && shape !== 'box') return null;
    const coord = key => Number(node.getAttribute(key)?.trim() || NaN);
    const point = axes.map(k => shape === 'box' ? (coord(k+'1') + coord(k+'2')) / 2 : coord(k+'1'));
    return point.every(Number.isFinite) ? point : null;
  }
  function relocate(target) {
    const node = area, from = center(node);
    if (!from || !target.every(Number.isFinite)) { message('Select an area with valid sphere or box coordinates.', 'bad'); return false; }
    const old = {}, box = node.getAttribute('shape') === 'box';
    axes.forEach((k, i) => {
      if (target[i] === from[i]) return;
      for (const suffix of box ? ['1','2'] : ['1']) {
        const key = k + suffix;
        old[key] = node.getAttribute(key);
        node.setAttribute(key, box ? target[i] + (Number(old[key]) - from[i]) : target[i]);
      }
    });
    if (Object.keys(old).length) {
      record(() => { for (const key in old) node.setAttribute(key, old[key]); });
      for (const input of el('fields').querySelectorAll('input')) {
        if (Object.hasOwn(old, input.name)) input.value = node.getAttribute(input.name);
      }
      if (el('xml').open) el('source').textContent = xml.serializeToString(node);
      if (origin) catalog();
      buttons(); preview();
    }
    return true;
  }
  function move(x, z) {
    if (!area || !ready()) return false;
    return relocate([x, center(area)?.[1], z]);
  }
  function live(usePosition) {
    if (!ready()) return;
    perform(async () => {
      const {ok, body} = await api('/api/state');
      const character = body.character, point = character?.position;
      if (!ok || !Array.isArray(point) || point.length !== 3 || !point.every(Number.isFinite)) {
        throw Error(body.error || 'No live character position is available.');
      }
      if (usePosition) {
        if (relocate(point)) message(`Area centered on character position in zone ${character.zone_id}. Only the draft was moved.`);
      } else {
        origin = character;
        catalog(true);
        message('Sorted by distance to area centers. Click Nearby to refresh the snapshot.');
      }
    });
  }
  el('nearby').onclick = () => live(false);
  el('order').onclick = () => { origin = null; catalog(); reveal(); };
  el('search').oninput = () => catalog();
  el('search').onkeydown = event => {
    if (event.key === 'Enter') el('list').querySelector('button')?.click();
  };
  function catalog(nearest = false) {
    const query = el('search').value.trim().toLowerCase();
    const rows = [];
    areas.forEach((node, index) => {
      const id = node.getAttribute('id') || '', name = node.getAttribute('name') || '';
      if (query && !`${id} ${name}`.toLowerCase().includes(query)) return;
      const pos = origin && center(node);
      const distance = pos ? Math.hypot(...pos.map((n, i) => n - origin.position[i])) : Infinity;
      rows.push({node, index, id, name, distance});
    });
    if (origin) rows.sort((a,b) => a.distance - b.distance);
    el('origin').textContent = origin ? `Zone ${origin.zone_id} · ${origin.position.map(fmt).join(', ')}` : '';
    el('order').hidden = !origin;
    el('count').textContent = query ? `${rows.length} / ${areas.length}` : areas.length;
    if (nearest && Number.isFinite(rows[0]?.distance)) {
      area = rows[0].node;
      inspect(); buttons(); preview();
    }
    el('list').innerHTML = rows.map(({node,index,id,name,distance}) =>
      `<button data-index="${index}" class="${area === node ? 'on' : ''}">${esc(name || 'Unnamed')}<br>
        <small class="muted">#${esc(id)} · ${esc(node.getAttribute('shape'))}${Number.isFinite(distance) ? ' · ' + fmt(distance) + ' away' : ''}</small></button>`
    ).join('') || (areas.length ? '<span class="muted">No matching areas.</span>' : '');
    if (nearest) el('list').scrollTop = 0;
  }
  function reveal() {
    const list = el('list'), current = list.querySelector('.on');
    if (!current) return;
    const row = current.getBoundingClientRect(), frame = list.getBoundingClientRect();
    if (row.top < frame.top || row.bottom > frame.bottom) list.scrollTop += row.top - frame.top;
  }
  el('list').onclick = event => {
    const row = event.target.closest('button');
    if (!row || !ready()) return;
    el('list').querySelector('.on')?.classList.remove('on');
    row.classList.add('on');
    area = areas[Number(row.dataset.index)];
    inspect(); buttons(); preview();
  };

  function dimensions() {
    if (area.getAttribute('shape') !== 'box' || !center(area)) return '';
    const size = axes.map(k => Math.abs(area.getAttribute(k+'2') - area.getAttribute(k+'1')));
    return 'Box size (X × Y × Z): ' + size.map(fmt).join(' × ');
  }
  function setAttr(node, key, value) {
    if (value === null) node.removeAttribute(key);
    else node.setAttribute(key, value);
  }
  function field(grid, node, key, labelText = key, optional = false) {
    const value = node.getAttribute(key), label = document.createElement('label');
    label.textContent = labelText;
    const toggle = ['AutoJump','AreaEnabled'].includes(key) && [null, '0', '1'].includes(value);
    const input = document.createElement(toggle ? 'select' : 'input');
    const id = key === 'id' || key === 'CompositeEffectDefId';
    const numeric = id || /^(?:[xyz][12]|radius)$/.test(key) || physics.includes(key);
    if (toggle) {
      if (optional) input.add(new Option(key === 'AreaEnabled' ? 'Default · enabled' : 'Not set', ''));
      input.add(new Option('On · 1', '1'));
      input.add(new Option('Off · 0', '0'));
    } else if (numeric && (value === null || /^-?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(value))) {
      input.type = 'number';
      input.step = id ? '1' : 'any';
      if (id) input.min = '0';
      input.required = !optional;
    }
    if (optional) input.placeholder = 'Not set';
    input.name = key;
    if (node === area && key === 'id' && hasChildren(node)) {
      input.readOnly = true;
      input.title = 'Detach children before changing the parent ID.';
    }
    input.value = value ?? '';
    input.onblur = () => { editing = null; };
    input.oninput = () => {
      input.setCustomValidity('');
      const text = input.value;
      if (key === 'parentAreaId' && text) {
        const seen = new Set([area]);
        let id = text;
        while (id) {
          const parent = areas.find(a => a.getAttribute('id') === id);
          if (!parent || seen.has(parent)) {
            input.setCustomValidity('Choose an existing parent without creating a cycle.');
            break;
          }
          seen.add(parent);
          id = parent.getAttribute('parentAreaId');
        }
      }
      if (key === 'id' && text && (node === area ? areas : properties(area)).some(other =>
        other !== node && other.hasAttribute('id') && Number(other.getAttribute('id')) === Number(text))) {
        input.setCustomValidity('This ID is already in use.');
      }
      if (!input.validity.valid) { buttons(); message(input.validationMessage, 'bad'); return; }
      const old = node.getAttribute(key), next = optional && text === '' ? null : text;
      if (next !== old) {
        if (editing !== input) record(() => setAttr(node, key, old));
        editing = input;
        setAttr(node, key, next);
        if (node === area) {
          if (key === 'id' || key === 'name' || origin) catalog();
          el('dimensions').textContent = dimensions();
        }
        if (el('xml').open) el('source').textContent = xml.serializeToString(area);
        preview();
      }
      if (!invalid()) message('Local XML draft. Download a copy or save the original when finished.');
      buttons();
    };
    label.append(input);
    grid.append(label);
  }
  function addProperty(original) {
    if (!ready()) return;
    const id = nextId(properties(area)), type = el('type').value;
    const prop = original ? original.cloneNode(true) : create(area, 'Property', type === 'Physics'
      ? {type, id, JumpHeightScalar:50, GravityScalar:1, BounceScalar:1, AutoJump:1}
      : {type, id, CompositeEffectDefId:16339, effectLocOffsetX:0, effectLocOffsetY:0, effectLocOffsetZ:0,
         effectRotationH:0, effectRotationP:0, effectRotationR:0, effectScale:1});
    if (original) prop.setAttribute('id', id);
    insert(area, prop);
    refresh();
    const last = el('properties').lastElementChild;
    last.open = true;
    last.querySelector('input')?.focus();
  }
  function inspect() {
    editing = null;
    const inspector = el('inspector');
    if (!area) {
      inspector.innerHTML = `<section><h2>Client area definitions</h2>Open an Areas.xml file or create a sphere or box. Edits stay local until you save or download XML.</section>`;
      return;
    }
    const shape = area.getAttribute('shape'), props = properties(area);
    inspector.innerHTML = `
      <section>
        <div class="author-actions"><strong>${esc(shape || 'Area')} · ${shape === 'box' ? 'opposite corners' : 'coordinates'}</strong>
          <button id="area-position" class="ghost area-end">Use character position</button></div>
        <div class="author-fields" id="area-fields"></div>
        <small class="muted" id="area-dimensions"></small>
      </section>
      <section>
        <div class="author-actions">
          <strong>Properties · ${props.length}</strong>
          <select class="area-end" id="area-type" aria-label="Property type"><option>Physics</option><option>CompositeEffect</option></select>
          <button id="area-add">Add property</button>
        </div>
        <div id="area-properties"></div>
        <details id="area-xml" class="area-prop"><summary>Area XML</summary><pre class="mono" id="area-source"></pre></details>
      </section>`;
    el('position').onclick = () => live(true);
    el('add').onclick = () => addProperty(null);
    el('xml').ontoggle = () => {
      if (area && el('xml')?.open) el('source').textContent = xml.serializeToString(area);
    };
    const grid = el('fields');
    const names = {name:'Name', id:'Area ID', radius:'Radius', x1:'X1', y1:'Y1', z1:'Z1', x2:'X2', y2:'Y2', z2:'Z2'};
    const keys = area.getAttributeNames().filter(key => key !== 'shape' && !area.getAttributeNode(key).namespaceURI);
    for (const key of keys) {
      if (!['AreaEnabled','parentAreaId'].includes(key)) field(grid, area, key, Object.hasOwn(names, key) ? names[key] : key);
    }
    field(grid, area, 'AreaEnabled', 'Area enabled', true);
    field(grid, area, 'parentAreaId', 'Parent area ID', true);
    el('dimensions').textContent = dimensions();
    props.forEach((prop, index) => {
      const type = prop.getAttribute('type'), details = document.createElement('details');
      details.className = 'area-prop';
      details.open = index === 0 || type === 'Physics' || type === 'CompositeEffect';
      details.innerHTML = `<summary>${esc(type || 'Property')} · ${index + 1}</summary>
        <div class="author-fields"></div><div class="author-actions">
        <button class="ghost">Duplicate property</button><button class="ghost">Remove property</button></div>`;
      const fields = details.querySelector('.author-fields');
      const attrs = prop.getAttributeNames().filter(key => key !== 'type' && !prop.getAttributeNode(key).namespaceURI);
      if (type === 'Physics') for (const key of physics) if (!attrs.includes(key)) attrs.push(key);
      if (type === 'CompositeEffect' && !attrs.includes('CompositeEffectDefId')) attrs.push('CompositeEffectDefId');
      for (const key of attrs) {
        const optional = !prop.hasAttribute(key) || (type === 'Physics' && key === 'BounceVelocityCap');
        field(fields, prop, key, key === 'id' ? 'Property ID' : key, optional);
      }
      const [duplicate, drop] = details.querySelectorAll('button');
      duplicate.onclick = () => addProperty(prop);
      drop.onclick = () => { if (ready()) { remove(prop); refresh(); } };
      el('properties').append(details);
    });
  }
  function refresh() { inspect(); catalog(); reveal(); buttons(); preview(); }
  function show() {
    if (!el('inspector').firstChild) {
      message('Open a local area fragment or start a new file.');
      refresh();
    } else preview();
  }
  return {show, move};
})();
