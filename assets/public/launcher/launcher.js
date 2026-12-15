// Launcher dashboard (RDASH_LAYOUT=launcher, the default): the pinned apps as large icons under their category,
// in the Darkroom material (launcher.css). Status from /uptime.json (ruptime), live stats from /get_stats/<id>.
(function () {
  'use strict';
  var root = document.getElementById('rd-launcher');
  var island = document.getElementById('rd-hive-data');
  if (!root || !island) return;
  var data = JSON.parse(island.textContent);
  var NAMES = { up: 'Up', down: 'Down', pending: 'Pending', maintenance: 'Maintenance' };
  var monitored = root.dataset.uptime === 'true';

  // A category colour that fits its name (media purple, security red, network teal ...), else a hue wheel.
  var HUES = [[/media|plex|stream|movie|music/i, 305], [/secur|auth|vault|pass|firewall|forti/i, 25], [/net|dns|proxy|vpn|unifi/i, 185],
    [/monitor|uptime|status|observ|log/i, 130], [/infra|server|host|proxmox|docker|node/i, -1], [/backup|storage|storj|nas|disk/i, 75],
    [/fun|game|tool|util/i, 350], [/npm/i, 50], [/app|doc|office|cloud|mail|int/i, 255]];
  function colour(name, i) {
    for (var k = 0; k < HUES.length; k++) if (HUES[k][0].test(name)) return HUES[k][1] < 0 ? 'oklch(68% 0.02 250)' : 'oklch(68% 0.105 ' + HUES[k][1] + ')';
    return 'oklch(68% 0.105 ' + ((200 + i * 47) % 360) + ')';
  }
  function h(tag, cls, parent, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }

  var apps = data.apps, status = {}, live = {}, tiles = {};
  var head = h('header', 'rdl-head', root);
  var time = h('h1', null, head), sub = h('p', null, head);
  var date = h('span', null, sub), sum = h('span', 'rdl-sum', sub);
  data.cats.forEach(function (name, i) {
    var list = apps.filter(function (a) { return a.cat === i; });
    if (!list.length) return;
    var sec = h('section', 'rdl-grp', root), t = h('h2', null, sec);
    h('i', 'rdl-sw', t).style.background = colour(name, i);
    h('span', null, t, name);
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
      var pct = Math.floor(s.uptime * 1000) / 10;
      c.link.title = a.title + ', ' + (NAMES[s.status] || s.status) + ', ' + pct + '% over 24h' + (s.ping != null ? ', ' + Math.round(s.ping) + ' ms' : '') + ' (ruptime: ' + s.monitor + ')';
    } else c.link.title = a.title;
    if (live[a.id] != null) c.live.innerHTML = live[a.id];
  }
  function summary() {
    var n = { up: 0, down: 0, other: 0, none: 0 };
    apps.forEach(function (a) { var s = status[a.id]; n[s ? (s.status in n ? s.status : 'other') : 'none']++; });
    var t = apps.length + ' apps';
    if (monitored) t += ', ' + n.up + ' up' + (n.down ? ', ' + n.down + ' down' : '') + (n.other ? ', ' + n.other + ' pending or in maintenance' : '') + (n.none ? ', ' + n.none + ' not monitored' : '');
    sum.textContent = t;
  }
  function tick() {
    var d = new Date();
    time.textContent = d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    date.textContent = d.toLocaleDateString([], { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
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
  function stats() {
    apps.forEach(function (a) {
      if (!a.live) return;
      fetch('/get_stats/' + a.id, { credentials: 'same-origin', headers: { Accept: 'application/json' } })
        .then(function (r) { return r.ok ? r.json() : null; })
        .then(function (j) { if (j && j.html != null) { live[a.id] = j.html; detail(a); } })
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
  tick();
  summary();
  filter();
  poll();
  stats();
  setInterval(tick, 10000);
  setInterval(poll, 30000);
  setInterval(stats, 30000);
})();
