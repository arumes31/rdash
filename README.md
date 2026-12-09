<h1 align="center">
  <picture>
    <source type="image/svg+xml" media="(prefers-color-scheme: dark)" srcset="docs/assets/rdash-hero-dark.svg?v=1">
    <source type="image/svg+xml" media="(prefers-color-scheme: light)" srcset="docs/assets/rdash-hero-light.svg?v=1">
    <img src="docs/assets/rdash-hero-dark.png?v=1" width="100%" alt="rdash: the Heimdall application dashboard as one static Rust binary, shown next to a grid of Heimdall-style app tiles">
  </picture>
</h1>

<p align="center">
  <a href="https://github.com/arumes31/rdash/actions/workflows/ci.yml"><img src="https://github.com/arumes31/rdash/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/arumes31/rdash/actions/workflows/docker.yml"><img src="https://github.com/arumes31/rdash/actions/workflows/docker.yml/badge.svg?branch=main" alt="Docker build status"></a>
  <a href="https://github.com/arumes31/rdash/pkgs/container/rdash"><img src="https://img.shields.io/badge/image-ghcr.io%2Farumes31%2Frdash-2f313a?logo=docker&logoColor=white" alt="Container image on GHCR"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-ce422b" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/assets/screenshots/dashboard.webp" width="100%" alt="rdash dashboard with sixteen app tiles on Heimdall's night-sky background; the Tautulli and Speedtest Tracker tiles show live stats">
</p>

[Heimdall](https://github.com/linuxserver/Heimdall), the application dashboard, rebuilt in Rust.
rdash is a drop-in replacement for the `lscr.io/linuxserver/heimdall` container: same `/config`
volume, same SQLite database, same uploaded icons and backgrounds, same routes and the same page
markup, so existing custom CSS and JavaScript keep working.

One static binary in a small distroless image (about 23 MB, amd64 and arm64): no PHP, no nginx,
no s6.

## What you get

- **Everything Heimdall's dashboard does**: tiles, tags (folders, tags or categories), pinning
  and drag-and-drop order, search providers, background images, custom CSS/JS, multiple users
  with optional passwords, public front page, autologin links, import/export, all of Heimdall's
  languages.
- **Your existing data, untouched**: reads and writes Heimdall's `app.sqlite` as is. No schema
  changes, no migrations, and you can switch back at any time.
- **Live stats** for the [enhanced apps](#enhanced-apps), implemented natively instead of
  downloaded PHP classes.
- **A small, locked-down container**: multi-arch images (amd64, arm64) with SBOM and
  provenance attestations, running as an unprivileged user (UID 1000 by default) with a
  built-in healthcheck.

<table>
  <tr>
    <td width="50%"><img src="docs/assets/screenshots/item-form-enhanced.webp" alt="Item edit form for Speedtest Tracker with its enhanced-app config: URL, stats to show and a test button"></td>
    <td width="50%"><img src="docs/assets/screenshots/settings.webp" alt="Settings page with system, appearance and miscellaneous sections"></td>
  </tr>
  <tr>
    <td align="center">Item form with an enhanced-app config</td>
    <td align="center">Settings, as in Heimdall</td>
  </tr>
</table>

<sub>Screenshots use synthetic demo data (`example.com` / `home.arpa` hosts, mocked upstream
stats). App icons come from Heimdall's app list.</sub>

## How it stays compatible

`compat/` holds HTTP cases recorded from the original Heimdall container with
[rust-anything](https://github.com/erkamyaman/rust-anything) on synthetic fixture databases.
All 46 cases replay against rdash; around 80 unit and integration tests cover the rest. Replay
them yourself (needs only Docker):

```sh
scripts/compat-replay.sh                       # builds the image from this checkout
RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh
```

See [compat/README.md](compat/README.md) for what is covered and how to re-record.

## Quick start

```sh
docker run -d --name rdash \
  -p 8080:80 \
  -v ./config:/config \
  --user 1000:1000 \
  --restart unless-stopped \
  ghcr.io/arumes31/rdash:latest
```

Open <http://localhost:8080>. With Docker Compose:

```yaml
services:
  rdash:
    image: ghcr.io/arumes31/rdash:latest
    container_name: rdash
    user: "1000:1000"
    ports:
      - "8080:80"
    volumes:
      - ./config:/config
    restart: unless-stopped
```

The config directory must be writable by the user the container runs as
(`sudo chown -R 1000:1000 ./config`).

## Migrating from linuxserver/heimdall

rdash reads the config directory Heimdall already has (`/config/www/app.sqlite`,
`/config/www/icons`, `/config/www/backgrounds`, ...).

1. Stop Heimdall and back up its config directory:
   `tar czf heimdall-config-$(date +%F).tar.gz ./config`
2. Make it owned by the user rdash runs as. linuxserver's `PUID`/`PGID` are not used; set
   `user:` to the same IDs instead (`PUID=1000`, `PGID=1000` becomes `user: "1000:1000"`).
3. Replace `image: lscr.io/linuxserver/heimdall` with `image: ghcr.io/arumes31/rdash:latest`,
   keep the same volume, map your port to container port 80 (rdash serves plain HTTP only; drop
   the `443` mapping and terminate TLS in your reverse proxy) and start it.

Rollback: stop rdash, switch the image back to `lscr.io/linuxserver/heimdall` (restore the backup
if you want to undo changes made while rdash ran) and start it again.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `RDASH_LISTEN` | `0.0.0.0:80` | Address and port to listen on |
| `RDASH_CONFIG` | `/config` | Data directory; the database is `$RDASH_CONFIG/www/app.sqlite` |
| `RUST_LOG` | `info` | Log level (`debug`, `rdash=debug,tower_http=info`, ...) |
| `ALLOW_INTERNAL_REQUESTS` | `false` | As in Heimdall: let website lookup and icon downloads fetch private/LAN addresses (enhanced-app stats always may). While `false`, those fetches connect directly to the checked address and ignore `HTTP(S)_PROXY` |
| `RDASH_TRUSTED_PROXIES` | unset | Comma-separated IPs/CIDRs (or `*`) of reverse proxies whose `X-Forwarded-For` names the client for the login throttle. Unset: the peer address is used |
| `RDASH_RUPTIME_URL` | unset | Base URL of a [ruptime](https://github.com/arumes31/ruptime) instance (e.g. `http://ruptime:3001`). With the API key below, tiles show each app's availability |
| `RDASH_RUPTIME_API_KEY` | unset | A ruptime API key ("API and MCP" enabled in ruptime). Only sent to ruptime, never to the browser |
| `RDASH_LAYOUT` | unset | `hive` draws the dashboard as a honeycomb (see below); unset keeps Heimdall's tiles |

Everything else (language, search provider, background, custom CSS/JS, users) is set in the app,
as in Heimdall.

- **Host it at the root of its own host name** (`dash.example.com`, not `example.com/dash`).
  rdash uses root-relative URLs and has no `APP_URL` or sub-path setting; Heimdall's `APP_URL`
  in `/config/www/.env` is ignored.
- **Port 80 inside the container** as UID 1000 works on Docker by default. On runtimes that do
  not allow it, set `RDASH_LISTEN=0.0.0.0:8080` and map that.
- **Behind a reverse proxy**, send `X-Forwarded-Proto: https` so the session cookie is marked
  `Secure`. rdash sends no `Strict-Transport-Security` header (plain-HTTP LAN access keeps
  working; set HSTS in the proxy) and, unlike Heimdall, no `Access-Control-Allow-Origin: *` on
  `/api/item`, so other websites cannot read your item list through your browser.
- **The application list** ships with the binary (Heimdall's bundled copy) and is refreshed from
  `appslist.heimdall.site` on start and by "Update app list"; offline, the bundled list is used.

## Enhanced apps

Heimdall downloads PHP classes for live tile stats; rdash implements them natively. Supported:

- Tautulli
- Speedtest Tracker
- Nginx Proxy Manager
- Portainer

Every other application still works as a normal tile (icon, colour, link). Item configuration
is stored in the same format as Heimdall's, so switching back keeps it.

## Honeycomb dashboard

With `RDASH_LAYOUT=hive` the dashboard shows the pinned apps as one honeycomb instead of tiles.

![Honeycomb dashboard with demo apps](docs/hive.png)

- Each app belongs to the category of its first tag (in tag order); apps without a tag go to *Other*. Every
  category is one connected region of the honeycomb, in a colour that fits its name (media purple, security
  red, network teal, monitoring lime, backup amber …).
- A thin outline marks each category, lightning arcs along the seams where two categories meet, and a
  lightning dragon flies along every category border, taking the colour of the category it passes.
- A pulsing red dot marks an app that ruptime reports down (see below); other apps show no dot. Each hex's outline fills
  clockwise with its 24-hour uptime, like a progress ring. Hover or focus a hex to open it sideways:
  status, 24-hour uptime ring, response time and the live stats of enhanced apps (Tautulli streams and so on).
- Animations stop when the system asks for reduced motion. Reordering and the pin list stay on the classic
  layout; manage apps under *Items* and categories under *Tags*. The page behind the honeycomb is plain
  black, whatever background image is set, with a clock and the date in the top left corner.

## Availability from ruptime

With `RDASH_RUPTIME_URL` and `RDASH_RUPTIME_API_KEY` set, every tile whose app is monitored in
ruptime shows a status dot (green up, red down and pulsing, amber pending, blue maintenance) and
its 24-hour uptime; hover the tile for the response time and the monitor's name. rdash asks ruptime's
`GET /api/uptime` at most every 30 seconds and matches monitors to tiles by the host of the tile
URL (a same-named monitor first when several check that host), otherwise by name. Paused
monitors are ignored. Without the variables nothing changes. The endpoint needs a ruptime that
includes [ruptime#19](https://github.com/arumes31/ruptime/pull/19) (the `{ok, uptime}` response for
API keys); older versions leave every indicator blank.

## Not supported

Heimdall's ~120 other enhanced-app integrations (tiles work, live stats do not), sub-path
deployments (`APP_URL`), roles mode, HTTP Basic / `REMOTE_USER` login, password reset by email
and the S3 storage backend.

## Building from source

```sh
cargo build --release          # target/release/rdash
docker build -t rdash .        # image for the host's architecture
docker buildx build --platform linux/amd64,linux/arm64 -t rdash .   # both (QEMU for the other)
```

Requires a current stable Rust toolchain (`rust-toolchain.toml`).

## Development

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo deny check
```

CI runs the same checks plus an MSRV build, `cargo doc`, an unused-dependency check, CodeQL and
the Docker build. The compatibility replay is described [above](#how-it-stays-compatible).

## Credits and license

rdash is MIT licensed (see [LICENSE](LICENSE)). It is a rebuild of
[Heimdall](https://github.com/linuxserver/Heimdall) by Chris Hunt and contributors (MIT); the
frontend assets and translations come from Heimdall. See [NOTICE](NOTICE).
