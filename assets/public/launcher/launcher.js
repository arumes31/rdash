// Launcher dashboard (RDASH_LAYOUT=launcher, the default): the pinned apps as large icons under their category,
// as glass cards in two columns (launcher.css). Status from /uptime.json (ruptime), live stats from /get_stats/<id>.
(function () {
  'use strict';
  var root = document.getElementById('rd-launcher');
  var island = document.getElementById('rd-launcher-data');
  if (!root || !island) return;
  var data = JSON.parse(island.textContent);
  var NAMES = { up: 'Up', down: 'Down', pending: 'Pending', maintenance: 'Maintenance' };
  var monitored = root.dataset.uptime === 'true';

  function h(tag, cls, parent, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }

  var apps = data.apps, status = {}, live = {}, tiles = {};
  var head = h('header', 'rdl-head', root);
  var intro = h('div', null, head), when = h('p', 'rdl-when', intro), line = h('div', 'rdl-title', intro);
  h('h1', null, line, document.title || 'Dashboard');
  var online = h('span', 'rdl-pill ok', line), sum = h('span', 'rdl-pill', line);
  // Heimdall's homepage search moves into the head, on the right.
  // With homepage search off in the settings there is no form: the launcher then
  // brings its own box, which only filters the apps.
  var search = document.querySelector('.searchform'), own = !search;
  if (own) {
    search = h('div', 'searchform');
    var box = h('div', 'input-container', search);
    box.id = 'search-container';
    var prov = h('input', null, box);
    prov.type = 'hidden'; prov.name = 'provider'; prov.value = 'tiles';
    var q = h('input', 'homesearch', box);
    q.type = 'text'; q.name = 'q'; q.setAttribute('aria-label', 'Search apps');
  }
  head.appendChild(search);
  var field = document.querySelector('#search-container input[name=q]');
  if (field) field.placeholder = own ? 'Search apps\u2026' : 'Search apps or the web\u2026';
  var cols = h('div', 'rdl-cols', root);
  data.cats.forEach(function (name, i) {
    var list = apps.filter(function (a) { return a.cat === i; });
    if (!list.length) return;
    var sec = h('section', 'rdl-grp', cols);
    h('h2', null, sec, name);
    var grid = h('div', 'rdl-tiles', sec);
    list.forEach(function (a) {
      var link = h('a', 'rdl-tile', grid);
      link.href = a.link;
      if (a.target) { link.target = a.target; link.rel = 'noopener noreferrer'; }
      var ico = h('span', 'rdl-ico', link);
      if (a.icon) { var img = h('img', null, ico); img.src = a.icon; img.alt = ''; img.loading = 'lazy'; }
      else h('b', null, ico, (a.title || '?').charAt(0).toUpperCase());
      h('span', 'rdl-name', link, a.title);
      tiles[a.id] = { link: link, flag: h('span', 'rdl-flag', link), live: h('span', 'rdl-live', link) };
      detail(a);
    });
  });

  function detail(a) {
    var c = tiles[a.id], s = status[a.id];
    if (!c) return;
    c.link.classList.remove('up', 'down', 'pending', 'maintenance');
    if (s) c.link.classList.add(s.status);
    // Only what needs a look gets a word on the tile; the rest is in the tooltip.
    c.flag.textContent = s && s.status !== 'up' ? (NAMES[s.status] || s.status) : '';
    if (s) {
      var pct = Math.floor(s.uptime * 1000 + 1e-9) / 10;
      c.link.title = a.title + ', ' + (NAMES[s.status] || s.status) + ', ' + pct + '% over 24h' + (s.ping != null ? ', ' + Math.round(s.ping) + ' ms' : '') + ' (ruptime: ' + s.monitor + ')';
    } else c.link.title = a.title;
  }
  function summary() {
    var n = { up: 0, down: 0, maintenance: 0, other: 0, none: 0 }, total = 0, seen = 0;
    apps.forEach(function (a) {
      var s = status[a.id];
      n[s ? (s.status in n ? s.status : 'other') : 'none']++;
      if (s && typeof s.uptime === 'number') { total += s.uptime; seen++; }
    });
    sum.textContent = '';
    var parts = [[apps.length + ' Total']];
    if (monitored) {
      parts.push([n.up + ' Up', 'up']);
      if (n.down) parts.push([n.down + ' Down', 'down']);
      if (n.maintenance) parts.push([n.maintenance + ' Maintenance']);
      if (n.other) parts.push([n.other + ' Pending']);
      if (n.none) parts.push([n.none + ' Unmonitored']);
    }
    parts.forEach(function (p, k) {
      if (k) sum.appendChild(document.createTextNode(' \u2022 '));
      h('span', p[1], sum, p[0]);
    });
    online.textContent = seen ? Math.floor(total / seen * 10000 + 1e-9) / 100 + '% Online' : '';
  }
  function tick() {
    var d = new Date();
    when.textContent = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }) + ' \u2022 ' +
      d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  }

  // ruptime status every 30 s; a late answer never overwrites a newer one.
  var sent = 0, shown = 0;
  function poll() {
    if (!monitored) return;
    var nr = ++sent;
    fetch('/uptime.json', { credentials: 'same-origin', headers: { Accept: 'application/json' } })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (map) { if (!map || nr <= shown) return; shown = nr; status = map; apps.forEach(detail); summary(); })
      .catch(function () {});
  }
  var statSeq = {}, statShown = {};
  function stats() {
    apps.forEach(function (a) {
      if (!a.live) return;
      var nr = statSeq[a.id] = (statSeq[a.id] || 0) + 1;
      fetch('/get_stats/' + a.id, { credentials: 'same-origin', headers: { Accept: 'application/json' } })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) {
          if (!j || j.html == null || nr <= (statShown[a.id] || 0)) return;
          statShown[a.id] = nr;
          if (live[a.id] === j.html) return;
          live[a.id] = j.html;
          if (tiles[a.id]) tiles[a.id].live.innerHTML = j.html;
        })
        .catch(function () {});
    });
  }
  // Homepage search with the "tiles" provider filters apps, as it filters Heimdall's tiles.
  function filter() {
    var q = document.querySelector('#search-container input[name=q]');
    var p = document.querySelector('#search-container select[name=provider], #search-container input[name=provider]');
    var s = q && p && p.value === 'tiles' ? q.value.toLowerCase() : '';
    apps.forEach(function (a) {
      var c = tiles[a.id];
      if (c) c.link.classList.toggle('rdl-off', s !== '' && (a.title || '').toLowerCase().indexOf(s) < 0);
    });
  }
  ['input', 'change'].forEach(function (ev) {
    document.addEventListener(ev, function (e) {
      if (e.target.closest && e.target.closest('#search-container')) filter();
    });
  });
  // Enter in the launcher's own box opens the first app that matches.
  if (own) field.addEventListener('keydown', function (e) {
    if (e.key !== 'Enter' || field.value === '') return;
    var hit = apps.filter(function (a) { return tiles[a.id] && !tiles[a.id].link.classList.contains('rdl-off'); })[0];
    if (hit) tiles[hit.id].link.click();
  });
  tick();
  summary();
  filter();
  poll();
  stats();
  setInterval(tick, 10000);
  setInterval(poll, 30000);
  setInterval(stats, 30000);
})();
