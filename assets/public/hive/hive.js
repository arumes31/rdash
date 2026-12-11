// Honeycomb dashboard (RDASH_LAYOUT=hive): lightning dragon · Uptime rings · Mono.
// One honeycomb of the pinned apps; each category is a connected region (serpentine fill) filled with its colour.
// The rim of each region is outlined, lightning arcs where two categories meet, and a lightning dragon flies
// along every category border, taking the colour of the category it passes. Hovering a hex opens it sideways
// with status, uptime and live stats. Status comes from /uptime.json (ruptime), live stats from /get_stats/<id>.
(function () {
  'use strict';
  var root = document.getElementById('rd-hive');
  var island = document.getElementById('rd-hive-data');
  if (!root || !island) return;
  var data = JSON.parse(island.textContent);
  var SVG = 'http://www.w3.org/2000/svg';
  var MOTION = !(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);
  var NAMES = { up: 'Up', down: 'Down', pending: 'Pending', maintenance: 'Maintenance' };

  // A fitting colour per category name, else a hue wheel.
  var KNOWN = [[/media|plex|stream|movie|music/i, '#a855f7'], [/secur|auth|vault|pass|firewall|forti/i, '#ef4444'], [/net|dns|proxy|vpn|unifi/i, '#14b8a6'],
    [/monitor|uptime|status|observ|log/i, '#84cc16'], [/infra|server|host|proxmox|docker|node/i, '#94a3b8'], [/backup|storage|storj|nas|disk/i, '#f59e0b'],
    [/fun|game|tool|util/i, '#ec4899'], [/npm/i, '#f97316'], [/app|doc|office|cloud|mail|int/i, '#3b82f6']];
  function catColour(name, i) {
    for (var k = 0; k < KNOWN.length; k++) if (KNOWN[k][0].test(name)) return KNOWN[k][1];
    return 'hsl(' + ((200 + i * 47) % 360) + ', 70%, 60%)';
  }
  function hex2(c) { var n = parseInt(c.slice(1), 16); return [n >> 16 & 255, n >> 8 & 255, n & 255]; }
  function rgba(c, a) { if (c.charAt(0) !== '#') return c; var v = hex2(c); return 'rgba(' + v[0] + ', ' + v[1] + ', ' + v[2] + ', ' + a + ')'; }
  function mix(a, b) {
    if (a.charAt(0) !== '#' || b.charAt(0) !== '#') return a;
    var x = hex2(a), y = hex2(b);
    return '#' + [0, 1, 2].map(function (i) { return ('0' + Math.round((x[i] + y[i]) / 2).toString(16)).slice(-2); }).join('');
  }
  function el(tag, attrs, parent, ns) {
    var e = ns ? document.createElementNS(SVG, tag) : document.createElement(tag);
    for (var k in attrs) if (attrs[k] != null) e.setAttribute(k, attrs[k]);
    if (parent) parent.appendChild(e);
    return e;
  }

  var cats = data.cats.map(function (name, i) { return { name: name, col: catColour(name, i) }; });
  var apps = data.apps.slice().sort(function (a, b) { return a.cat - b.cat; });
  var status = {}, live = {};

  // Outer edges of a set of hexes (integer coordinates, so shared edges cancel exactly), chained into loops.
  function edges(pos, W, Q) {
    var V = [[W / 2, 0], [W, Q], [W, 3 * Q], [W / 2, 4 * Q], [0, 3 * Q], [0, Q]], seen = {}, order = [];
    pos.forEach(function (p) {
      var x0 = (p[0] % 2 ? W / 2 : 0) + p[1] * W, y0 = p[0] * 3 * Q;
      for (var k = 0; k < 6; k++) {
        var a = (x0 + V[k][0]) + ',' + (y0 + V[k][1]), b = (x0 + V[(k + 1) % 6][0]) + ',' + (y0 + V[(k + 1) % 6][1]);
        if (seen[b + '>' + a]) delete seen[b + '>' + a]; else { seen[a + '>' + b] = [a, b]; order.push(a + '>' + b); }
      }
    });
    var next = {};
    order.forEach(function (k) { if (seen[k]) next[seen[k][0]] = seen[k][1]; });
    var loops = [];
    Object.keys(next).forEach(function (start) {
      if (!next[start]) return;
      var cur = start, pts = [];
      while (cur && next[cur]) { pts.push(cur); var nx = next[cur]; delete next[cur]; cur = nx; }
      if (pts.length > 2) loops.push(pts.map(function (s) { return s.split(',').map(Number); }));
    });
    return loops;
  }
  function loopPath(loops) { return loops.map(function (l) { return 'M' + l.map(function (p) { return p.join(','); }).join('L') + 'Z'; }).join(''); }

  // One route over every category outline in turn; marks say where each category's part starts (0..1).
  function tour(regions) {
    var d = '', last = null, len = 0, marks = [];
    regions.forEach(function (r) {
      if (!r.loops.length) return;
      var P = r.loops[0];
      if (last) {
        var bi = 0, bd = Infinity;
        P.forEach(function (q, i) { var dd = Math.hypot(q[0] - last[0], q[1] - last[1]); if (dd < bd) { bd = dd; bi = i; } });
        P = P.slice(bi).concat(P.slice(0, bi));
        len += bd;
      }
      var start = len;
      P.concat([P[0]]).forEach(function (q, i) { if (i) len += Math.hypot(q[0] - P[i - 1][0], q[1] - P[i - 1][1]); d += (d ? 'L' : 'M') + q[0] + ',' + q[1]; });
      marks.push([start, r.col]);
      last = P[0];
    });
    return { d: d, len: len || 1, marks: marks.map(function (m) { return [m[0] / (len || 1), m[1]]; }) };
  }
  function track(T, rev, light) {
    var m = T.marks.map(function (x, i) { return [rev ? 1 - (i + 1 < T.marks.length ? T.marks[i + 1][0] : 1) : x[0], light ? mix(x[1], '#ffffff') : x[1]]; });
    if (rev) m.reverse();
    if (m.length) m[0][0] = 0;
    return { v: m.map(function (x) { return x[1]; }).join(';'), k: m.map(function (x) { return x[0].toFixed(4); }).join(';') };
  }

  // A lightning dragon: tapering glowing body, crackling spine ribs and a horned head, all following the tour.
  function dragon(svg, T, k, rev, phase) {
    var g = el('g', { filter: 'url(#rdh-glow)' }, svg, true);
    var n = 28, speed = 260 * k, dur = T.len / speed, gap = 9 * k / T.len * dur, kp = rev ? '1;0' : '0;1';
    var A = track(T, rev, false), B = track(T, rev, true);
    function motion(node, begin, rotate) {
      el('animateMotion', { dur: dur.toFixed(2) + 's', begin: begin, repeatCount: 'indefinite', path: T.d, keyPoints: kp, keyTimes: '0;1', calcMode: 'linear', rotate: rotate ? 'auto' : null }, node, true);
    }
    function colour(node, tk, begin) {
      el('animate', { attributeName: 'fill', values: tk.v, keyTimes: tk.k, calcMode: 'discrete', dur: dur.toFixed(2) + 's', begin: begin, repeatCount: 'indefinite' }, node, true);
    }
    for (var i = 0; i < n; i++) {
      var t = i / n, r = (5.2 - 4 * t) * k, b = (-(n - i) * gap - phase * dur).toFixed(3) + 's';
      var c = el('circle', { r: r.toFixed(2), opacity: (1 - t * 0.55).toFixed(2), fill: '#fff' }, g, true);
      motion(c, b);
      colour(c, i % 2 ? A : B, b);
      el('animate', { attributeName: 'r', values: (r * 0.85).toFixed(2) + ';' + (r * 1.12).toFixed(2) + ';' + (r * 0.85).toFixed(2), dur: '1.4s', begin: b, repeatCount: 'indefinite' }, c, true);
      if (i % 4 === 2) {
        var R = r * 2.3;
        var rib = el('path', { d: 'M0,' + (-R).toFixed(1) + 'L' + (R * 0.35).toFixed(1) + ',' + (-R * 0.3).toFixed(1) + 'L' + (-R * 0.35).toFixed(1) + ',' + (R * 0.3).toFixed(1) + 'L0,' + R.toFixed(1), fill: 'none', stroke: '#fff', 'stroke-width': (1 * k).toFixed(2), opacity: (1 - t * 0.55).toFixed(2) }, g, true);
        motion(rib, b, true);
      }
    }
    var H = 6.8 * k, hb = (-(n + 1) * gap - phase * dur).toFixed(3) + 's';
    var head = el('path', { d: ['M' + 2 * H + ',0', 'L' + H * 0.4 + ',' + -H * 0.7, 'L' + H * 0.7 + ',' + -H * 0.25, 'L' + -H * 0.4 + ',' + -H * 0.9, 'L' + -H * 0.1 + ',0', 'L' + -H * 0.4 + ',' + H * 0.9, 'L' + H * 0.7 + ',' + H * 0.25, 'L' + H * 0.4 + ',' + H * 0.7, 'Z'].join(''), stroke: '#fff', 'stroke-width': (1 * k).toFixed(2), 'stroke-linejoin': 'round', fill: '#fff' }, g, true);
    motion(head, hb, true);
    colour(head, A, hb);
  }

  // A jagged bolt along shared edges (fixed jitter so it does not jump).
  function bolt(segs, seed, J) {
    var d = '', r = seed;
    function rnd() { r = (r * 9301 + 49297) % 233280; return r / 233280 - 0.5; }
    segs.forEach(function (s) {
      var x1 = s[0][0], y1 = s[0][1], x2 = s[1][0], y2 = s[1][1], len = Math.hypot(x2 - x1, y2 - y1) || 1, nx = -(y2 - y1) / len, ny = (x2 - x1) / len;
      d += 'M' + x1 + ',' + y1;
      for (var k = 1; k < 5; k++) { var j = rnd() * J; d += 'L' + Math.round(x1 + (x2 - x1) * k / 5 + nx * j) + ',' + Math.round(y1 + (y2 - y1) * k / 5 + ny * j); }
      d += 'L' + x2 + ',' + y2;
    });
    return d;
  }

  function ring(pct) {
    var C = 2 * Math.PI * 8, s = el('svg', { width: 22, height: 22, viewBox: '0 0 22 22', class: 'rdh-ring', 'aria-hidden': 'true' }, null, true);
    el('circle', { cx: 11, cy: 11, r: 8, fill: 'none', stroke: 'rgba(255,255,255,0.25)', 'stroke-width': 3 }, s, true);
    el('circle', { cx: 11, cy: 11, r: 8, fill: 'none', stroke: '#fff', 'stroke-width': 3, 'stroke-linecap': 'round', 'stroke-dasharray': (C * pct).toFixed(1) + ' ' + C.toFixed(1), transform: 'rotate(-90 11 11)' }, s, true);
    return s;
  }

  // Hex ring (outer hex minus the hex inset by 3px) as a clip path, for a box w x h with corner width hw.
  function rimPath(w, h, hw) {
    function hex(x, y, ww, hh, k) {
      return 'M' + [[x + k, y], [x + ww - k, y], [x + ww, y + hh / 4], [x + ww, y + hh * 3 / 4], [x + ww - k, y + hh], [x + k, y + hh], [x, y + hh * 3 / 4], [x, y + hh / 4]]
        .map(function (p) { return p[0].toFixed(1) + ' ' + p[1].toFixed(1); }).join(' L') + ' Z';
    }
    return 'path(evenodd, "' + hex(0, 0, w, h, hw) + ' ' + hex(3, 3, w - 6, h - 6, hw - 3) + '")';
  }
  var cells = {};
  function detail(a) {
    var c = cells[a.id];
    if (!c) return;
    var s = status[a.id];
    c.dot.className = 'rdh-dot' + (s ? ' ' + s.status : '');
    c.info.textContent = '';
    c.up.setAttribute('stroke-dasharray', s ? Math.max(0, Math.min(1, s.uptime)) * 100 + ' 100' : '0 100');
    c.up.setAttribute('class', s ? s.status : '');
    if (s) {
      var pct = Math.floor(s.uptime * 1000) / 10;
      c.info.appendChild(ring(Math.max(0, Math.min(1, s.uptime))));
      var t = document.createElement('span');
      t.textContent = (NAMES[s.status] || s.status) + ' · ' + pct + '% 24h' + (s.ping != null ? ' · ' + Math.round(s.ping) + ' ms' : '');
      c.info.appendChild(t);
      c.link.title = a.title + ' · ' + t.textContent + ' · ruptime: ' + s.monitor;
    } else {
      var u = document.createElement('span');
      var host = ''; try { host = new URL(a.link, location.href).host; } catch (e) {}
      u.textContent = root.dataset.uptime === 'true' ? 'not monitored' : host;
      c.info.appendChild(u);
      c.link.title = a.title;
    }
    if (live[a.id] != null) c.live.innerHTML = live[a.id];
  }

  var built = 0;
  function build() {
    var avail = Math.max(320, root.clientWidth - 36), n = apps.length || 1;
    var W = Math.round(Math.max(66, Math.min(112, avail / (Math.min(n, 15) + 0.5))) / 2) * 2;
    var per = Math.max(3, Math.min(n, Math.floor((avail - W / 2) / W)));
    var Q = Math.round(W * 1.1547 / 4), H = 4 * Q, EW = Math.max(W * 3.6, 300);
    root.textContent = '';
    var stage = el('div', { class: 'rdh-stage' }, root);
    var rows = Math.ceil(n / per), SW = per * W + W / 2, SH = (3 * rows + 1) * Q;
    stage.style.width = SW + 'px'; stage.style.height = SH + 'px';
    var glow = el('div', { class: 'rdh-glow' }, stage);
    glow.style.background = cats.slice(0, 3).map(function (c, i) {
      // Sized to fade out well inside the box, so no hard edge shows on the plain page.
      return 'radial-gradient(' + ['24% 28% at 26% 40%', '22% 28% at 74% 60%', '20% 26% at 50% 36%'][i] + ', ' + rgba(c.col, 0.3) + ', transparent)';
    }).join(', ') || 'none';
    // Serpentine fill keeps every category one connected region.
    var at = [];
    apps.forEach(function (a, i) {
      var ri = Math.floor(i / per), k = i % per, cnt = Math.min(per, n - ri * per), back = ri % 2 === 1;
      var ci = back ? (per - cnt) + (cnt - 1 - k) : k;
      at.push([a, ri, ci]);
    });
    cells = {};
    at.forEach(function (x) {
      var a = x[0], ri = x[1], ci = x[2], col = cats[a.cat] ? cats[a.cat].col : '#888888', right = ci >= per / 2;
      var cell = el('div', { class: 'rdh-c ' + (right ? 'r' : 'l') }, stage);
      cell.style.cssText = 'left:' + ((ri % 2 ? W / 2 : 0) + ci * W) + 'px;top:' + ri * 3 * Q + 'px;width:' + W + 'px;height:' + H + 'px;--ew:' + EW + 'px;--hw:' + W / 2 + 'px;--hw2:' + (W / 2 - 3) + 'px';
      var link = el('a', { class: 'rdh-i', href: a.link, target: a.target || null, rel: a.target ? 'noopener noreferrer' : null }, cell);
      link.style.width = W + 'px';
      // The rim is only a ring, so the glass stays see-through instead of sitting on a solid hex.
      var rim = el('span', { class: 'rdh-rim' }, link);
      rim.style.background = 'linear-gradient(160deg, ' + mix(col, '#ffffff') + ', ' + col + ' 55%, ' + mix(col, '#000000') + ')';
      cell.style.setProperty('--ring', rimPath(W, H, W / 2));
      cell.style.setProperty('--ringe', rimPath(EW, H, W / 2));
      var glass = el('div', { class: 'rdh-g' }, link);
      glass.style.background = 'linear-gradient(155deg, rgba(255,255,255,0.34), rgba(255,255,255,0.06) 40%, rgba(255,255,255,0) 58%), linear-gradient(160deg, ' + rgba(col, 0.62) + ', ' + rgba(col, 0.26) + ')';
      var ico = el('div', { class: 'rdh-ico' }, glass);
      ico.style.width = (W - 6) + 'px';
      var plate = el('span', { class: 'rdh-plate' }, ico);
      if (a.icon) el('img', { src: a.icon, alt: '', loading: 'lazy' }, plate);
      else el('b', {}, plate).textContent = (a.title || '?').charAt(0).toUpperCase();
      var dot = el('span', { class: 'rdh-dot' }, ico);
      var d = el('div', { class: 'rdh-d' }, glass);
      el('strong', {}, d).textContent = a.title;
      var info = el('div', { class: 'rdh-row' }, d);
      var lv = el('div', { class: 'rdh-live' }, d);
      // Uptime ring: the hex outline fills clockwise from the top with the 24h uptime.
      var up = el('svg', { class: 'rdh-up', width: W, height: H, viewBox: '0 0 ' + W + ' ' + H }, cell, true);
      var upl = el('polygon', { points: [[W / 2, 1.5], [W - 1.5, H / 4], [W - 1.5, H * 3 / 4], [W / 2, H - 1.5], [1.5, H * 3 / 4], [1.5, H / 4]].join(' '),
        pathLength: 100, 'stroke-dasharray': '0 100' }, up, true);
      cells[a.id] = { cell: cell, link: link, dot: dot, info: info, live: lv, up: upl };
      detail(a);
    });

    // Margin M around the board and a filter region in board coordinates, so the dragon is never cut at the edge.
    var M = Math.round(W * 0.6);
    var svg = el('svg', { class: 'rdh-fx', width: SW + 2 * M, height: SH + 2 * M, viewBox: [-M, -M, SW + 2 * M, SH + 2 * M].join(' '), 'aria-hidden': 'true' }, stage, true);
    svg.style.left = svg.style.top = -M + 'px';
    var f = el('filter', { id: 'rdh-glow', filterUnits: 'userSpaceOnUse', x: -M, y: -M, width: SW + 2 * M, height: SH + 2 * M }, el('defs', {}, svg, true), true);
    el('feGaussianBlur', { stdDeviation: (W / 40).toFixed(1), result: 'b' }, f, true);
    var fm = el('feMerge', {}, f, true);
    el('feMergeNode', { in: 'b' }, fm, true); el('feMergeNode', { in: 'b' }, fm, true); el('feMergeNode', { in: 'SourceGraphic' }, fm, true);

    var regions = cats.map(function (c, i) {
      var pos = at.filter(function (x) { return x[0].cat === i; }).map(function (x) { return [x[1], x[2]]; });
      return { col: c.col, loops: pos.length ? edges(pos, W, Q) : [] };
    });
    regions.forEach(function (r) {
      if (r.loops.length) el('path', { d: loopPath(r.loops), fill: 'none', stroke: r.col, 'stroke-width': 1.6, 'stroke-linejoin': 'round', opacity: 0.55 }, svg, true);
    });
    // Seams: edges shared by two categories, one arcing bolt per pair.
    var V = [[W / 2, 0], [W, Q], [W, 3 * Q], [W / 2, 4 * Q], [0, 3 * Q], [0, Q]], owner = {}, pairs = {};
    at.forEach(function (x) {
      var x0 = (x[1] % 2 ? W / 2 : 0) + x[2] * W, y0 = x[1] * 3 * Q;
      for (var k = 0; k < 6; k++) {
        var p = [x0 + V[k][0], y0 + V[k][1]], q = [x0 + V[(k + 1) % 6][0], y0 + V[(k + 1) % 6][1]], o = owner[q + '>' + p];
        if (o === undefined) owner[p + '>' + q] = x[0].cat;
        else if (o !== x[0].cat) { var key = Math.min(o, x[0].cat) + '-' + Math.max(o, x[0].cat); (pairs[key] = pairs[key] || []).push([p, q]); }
      }
    });
    Object.keys(pairs).forEach(function (key, si) {
      var ij = key.split('-').map(Number), ca = cats[ij[0]].col, cb = cats[ij[1]].col, d = bolt(pairs[key], 17 + si * 31, W / 22);
      var g = el('g', { class: 'rdh-zap', filter: 'url(#rdh-glow)' }, svg, true);
      g.style.animationDelay = (-(si * 2.3) % 9).toFixed(1) + 's';
      g.style.animationDuration = (5 + (si * 1.7) % 4).toFixed(1) + 's';
      el('path', { d: d, fill: 'none', stroke: mix(ca, cb), 'stroke-width': 4, opacity: 0.6, 'stroke-linejoin': 'round' }, g, true);
      el('path', { d: d, fill: 'none', stroke: ca, 'stroke-width': 1.8, 'stroke-dasharray': '6 6', 'stroke-linejoin': 'round' }, g, true);
      el('path', { d: d, fill: 'none', stroke: cb, 'stroke-width': 1.8, 'stroke-dasharray': '6 6', 'stroke-dashoffset': 6, 'stroke-linejoin': 'round' }, g, true);
      el('path', { d: d, fill: 'none', stroke: '#fff', 'stroke-width': 0.8, 'stroke-linejoin': 'round' }, g, true);
    });
    if (MOTION && regions.some(function (r) { return r.loops.length; })) {
      var T = tour(regions), k = W / 62;
      dragon(svg, T, k, false, 0);
    }

    var legend = el('div', { class: 'rdh-legend' }, root);
    cats.forEach(function (c, i) {
      var cnt = apps.filter(function (a) { return a.cat === i; }).length;
      if (!cnt) return;
      var s = el('span', {}, legend);
      el('i', {}, s).style.background = c.col;
      el('b', {}, s).textContent = c.name;
      el('em', {}, s).textContent = String(cnt);
    });
    built = root.clientWidth;
  }

  // ruptime status every 30 s; a late answer never overwrites a newer one.
  var sent = 0, shown = 0;
  function poll() {
    if (root.dataset.uptime !== 'true') return;
    var nr = ++sent;
    fetch('/uptime.json', { credentials: 'same-origin', headers: { Accept: 'application/json' } })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (map) { if (!map || nr <= shown) return; shown = nr; status = map; apps.forEach(detail); })
      .catch(function () {});
  }
  function stats() {
    apps.forEach(function (a) {
      if (!a.live) return;
      fetch('/get_stats/' + a.id, { credentials: 'same-origin', headers: { Accept: 'application/json' } })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) { if (j && j.html != null) { live[a.id] = j.html; detail(a); } })
        .catch(function () {});
    });
  }
  // Homepage search with the "tiles" provider filters apps, as it filters Heimdall's tiles: hexes
  // that do not match fade out, so the honeycomb keeps its shape.
  function filter() {
    var q = document.querySelector('#search-container input[name=q]');
    var p = document.querySelector('#search-container select[name=provider], #search-container input[name=provider]');
    var s = q && p && p.value === 'tiles' ? q.value.toLowerCase() : '';
    apps.forEach(function (a) {
      var c = cells[a.id];
      if (c) c.cell.classList.toggle('rdh-off', s !== '' && (a.title || '').toLowerCase().indexOf(s) < 0);
    });
  }
  ['input', 'change'].forEach(function (ev) {
    document.addEventListener(ev, function (e) {
      if (e.target.closest && e.target.closest('#search-container')) filter();
    });
  });
  build();
  filter();
  poll();
  stats();
  setInterval(poll, 30000);
  setInterval(stats, 30000);
  // Clock in the top left corner, in the browser's locale.
  var clock = document.createElement('div'), tm = document.createElement('b'), dt = document.createElement('span');
  clock.className = 'rdh-clock'; clock.setAttribute('aria-hidden', 'true');
  clock.appendChild(tm); clock.appendChild(dt); document.body.insertBefore(clock, document.body.firstChild);
  function tick() {
    var d = new Date();
    tm.textContent = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    dt.textContent = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  }
  tick();
  setInterval(tick, 1000);
  var rt;
  window.addEventListener('resize', function () { clearTimeout(rt); rt = setTimeout(function () { if (Math.abs(root.clientWidth - built) > 40) { build(); filter(); } }, 250); });
})();
