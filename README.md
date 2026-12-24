<h1 align="center">
  <picture>
    <source type="image/svg+xml" media="(prefers-color-scheme: dark)" srcset="docs/assets/rdash-hero-dark.svg?v=4">
    <source type="image/svg+xml" media="(prefers-color-scheme: light)" srcset="docs/assets/rdash-hero-light.svg?v=4">
    <img src="docs/assets/rdash-hero-dark.png?v=4" width="100%" alt="rdash logo, a stag in a Rust-orange gear: the Heimdall application dashboard as one static Rust binary, shown next to its dashboard of apps with their uptime">
  </picture>
</h1>

<p align="center">
  <a href="https://github.com/arumes31/rdash/actions/workflows/ci.yml"><img src="https://github.com/arumes31/rdash/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI status"></a>
  <a href="https://github.com/arumes31/rdash/actions/workflows/docker.yml"><img src="https://github.com/arumes31/rdash/actions/workflows/docker.yml/badge.svg?branch=main" alt="Docker build status"></a>
  <a href="https://github.com/arumes31/rdash/actions/workflows/codeql.yml"><img src="https://github.com/arumes31/rdash/actions/workflows/codeql.yml/badge.svg?branch=main" alt="CodeQL status"></a>
  <a href="https://github.com/arumes31/rdash/pkgs/container/rdash"><img src="https://img.shields.io/badge/image-ghcr.io%2Farumes31%2Frdash-2f313a?logo=docker&logoColor=white" alt="Container image on GHCR"></a>
  <img src="https://img.shields.io/badge/rust-1.94%2B%20·%20edition%202024-ce422b?logo=rust&logoColor=white" alt="Rust 1.94 or newer, edition 2024">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-ce422b" alt="MIT license"></a>
</p>

<p align="center">
  <img src="docs/assets/screenshots/launcher.webp" width="100%" alt="rdash launcher dashboard: 35 demo apps as glass cards in seven categories over two columns, a head with clock, 99.25% online and the up, down and unmonitored counts, two cards marked down in red">
</p>

**rdash** is [Heimdall](https://github.com/linuxserver/Heimdall), the application dashboard,
rebuilt in Rust. It is a drop-in replacement for the `lscr.io/linuxserver/heimdall` container: it
uses the same `/config` volume, the same SQLite database, the same uploaded icons and the same
routes and page markup. On top of that it draws your apps as a live launcher of glass cards, with
up/down status and uptime from [ruptime](https://github.com/arumes31/ruptime).

It ships as one static binary in a distroless image of about 23 MB (amd64 and arm64), with no PHP,
nginx or s6.

<sub>Screenshots use synthetic demo data: `example.com` hosts, a mocked ruptime and app icons from
Heimdall's app list.</sub>

<details>
<summary>Contents</summary>

[Features](#key-features) · [Getting started](#getting-started) · [Migrate from Heimdall](#migrating-from-linuxserverheimdall) · [Configuration](#configuration) · [Documentation](#documentation) · [License](#license)

</details>

## Key features

- **Everything Heimdall's dashboard does.** Tiles, tags (as folders, tags or categories),
  pinning and drag-and-drop order, search providers, background images, custom CSS/JS, multiple
  users with optional passwords, a public front page, autologin links, import/export and all of
  Heimdall's languages. The default dashboard is a launcher; set `RDASH_LAYOUT=tiles` for
  Heimdall's original tile layout.
- **Your existing data, untouched.** rdash reads and writes Heimdall's `app.sqlite` as it is: no
  schema changes, no migrations. You can switch back at any time.
- **Live stats** for the [enhanced apps](#enhanced-apps), built into rdash instead of downloaded
  as PHP classes.
- **Hardened defaults:**
  - A new install gets an admin password.
  - Logins expire on the server, and logout ends them in every browser.
  - New passwords need at least 8 characters.
  - Stored app credentials (any `password`, `token`, `secret` or `*key` field) are never sent to
    the browser and stay with the host they were saved for.
  - Data-changing links and token-free posts refuse requests started by other sites, calls that
    reach your apps are rate limited, and every response is protected against framing.
- **A small, locked-down container.** Multi-arch images with SBOM and provenance attestations,
  an unprivileged user (UID 1000) and a built-in healthcheck.

<table>
  <tr>
    <td width="33%"><img src="docs/assets/screenshots/dashboard.webp" alt="Classic layout: Heimdall-style app tiles on a night-sky background; the Tautulli and Speedtest Tracker tiles show live stats"></td>
    <td width="33%"><img src="docs/assets/screenshots/item-form-enhanced.webp" alt="Item edit form for Speedtest Tracker with its enhanced-app config: URL, stats to show and a test button"></td>
    <td width="33%"><img src="docs/assets/screenshots/settings.webp" alt="Settings page with system, appearance and miscellaneous sections"></td>
  </tr>
  <tr>
    <td align="center"><code>RDASH_LAYOUT=tiles</code>: Heimdall's tiles</td>
    <td align="center">Item form with an enhanced-app config</td>
    <td align="center">Settings, as in Heimdall</td>
  </tr>
</table>

## Getting started

**You need:** Docker with Compose and a `config` directory writable by UID 1000.
Save this file as `compose.yaml`:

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
    # Optional: up/down status and uptime rings from ruptime
    # environment:
    #   RDASH_RUPTIME_URL: http://ruptime:3001
    #   RDASH_RUPTIME_API_KEY: <ruptime API key>
    restart: unless-stopped
```

Then start the dashboard:

```sh
mkdir -p config && sudo chown 1000:1000 config
docker compose up -d
```

Open <http://localhost:8080> and log in as `admin` with the password in
`config/initial-admin-password`. You can instead set `RDASH_ADMIN_PASSWORD` before
the first start. Change the password under *Users*. The public GHCR image
`ghcr.io/arumes31/rdash:latest` is published for `linux/amd64` and `linux/arm64`.

<details>
<summary>Use docker run instead</summary>

```sh
mkdir -p config && sudo chown -R 1000:1000 config
docker run -d --name rdash \
  -p 8080:80 \
  -v ./config:/config \
  --user 1000:1000 \
  --restart unless-stopped \
  ghcr.io/arumes31/rdash:latest
```

</details>

### Migrating from linuxserver/heimdall

rdash reads the config directory Heimdall already has (`/config/www/app.sqlite`,
`/config/www/icons`, `/config/www/backgrounds`, and so on). An existing database keeps its users
and passwords as they are.

1. Stop Heimdall and back up its config directory:
   `tar czf heimdall-config-$(date +%F).tar.gz ./config`
2. Make the directory owned by the user rdash runs as. linuxserver's `PUID`/`PGID` are not used:
   set `user:` to the same IDs instead (`PUID=1000`, `PGID=1000` becomes `user: "1000:1000"`).
3. Replace `image: lscr.io/linuxserver/heimdall` with `image: ghcr.io/arumes31/rdash:latest` and
   keep the same volume. Map your port to container port 80; rdash serves plain HTTP only, so drop
   the `443` mapping and terminate TLS in your reverse proxy. Then start it.

To roll back, stop rdash and switch the image back to `lscr.io/linuxserver/heimdall`. Restore the
backup if you want to undo changes made while rdash ran, then start it again.

## Configuration

| Variable | Default | Meaning |
|---|---|---|
| `RDASH_LISTEN` | `0.0.0.0:80` | Address and port to listen on |
| `RDASH_CONFIG` | `/config` | Data directory; the database is `$RDASH_CONFIG/www/app.sqlite` |
| `RDASH_LAYOUT` | launcher | `tiles` keeps Heimdall's tile layout |
| `RDASH_ALLOW_ADMIN_JS` | `false` | Set `true` only after reviewing saved Custom JavaScript. Only a password-authenticated admin can edit or run it |
| `RDASH_ADMIN_PASSWORD` | unset | Password for a new or imported **passwordless** admin. Does not replace an existing password. New DB + unset: a random one is written to `$RDASH_CONFIG/initial-admin-password` (owner-only) |
| `RDASH_RUPTIME_URL` | unset | Base URL of a [ruptime](https://github.com/arumes31/ruptime) instance (e.g. `http://ruptime:3001`) |
| `RDASH_RUPTIME_API_KEY` | unset | A ruptime API key ("API and MCP" enabled). Only sent to ruptime, never to the browser |
| `RDASH_TRUSTED_PROXIES` | unset | Comma-separated IPs/CIDRs (or `*`) of reverse proxies whose `X-Forwarded-For` names the client, for the login and autocomplete limits. Unset: the peer address is used. Set it behind a proxy, or every visitor shares one login limit |
| `ALLOW_INTERNAL_REQUESTS` | `false` | Let website lookup and icon downloads fetch private/LAN addresses (with self-signed certificates). Does not grant enhanced-app network access |
| `RDASH_INTEGRATION_ORIGINS` | unset | Exact comma-separated HTTP(S) origins approved for enhanced-app tests and live stats, e.g. `http://portainer:9000,https://tautulli.example.com`. No paths, credentials, wildcards or redirects |
| `RUST_LOG` | `info` | Log level (`debug`, `rdash=debug,tower_http=info`, ...) |

Everything else (language, search provider, background, custom CSS/JS, users) is set in the app,
as in Heimdall.

- **Host rdash at the root of its own host name** (`dash.example.com`, not `example.com/dash`).
  There is no `APP_URL` or sub-path setting.
- **Behind a reverse proxy**, send `X-Forwarded-Proto: https` so the session cookie is marked
  `Secure`, and set HSTS in the proxy. rdash itself sends `X-Frame-Options`, `frame-ancestors`,
  `nosniff` and `Referrer-Policy`, but no CORS header.
- **A user without a password is open to everyone who can reach rdash**, as in Heimdall: visitors
  can add, change and delete that user's own apps or edit their non-admin settings. The same holds for *public front* while the user has no
  password. Give every user a password unless rdash sits on a trusted network only.
- **Admin and shared items:** only a signed-in admin can manage accounts or change global/shared
  items or run custom JavaScript. Shared items stay visible. Admin autologin URLs are not accepted. If an imported admin
  still has no password, start once with `RDASH_ADMIN_PASSWORD` set and then remove it from the
  environment.
- **Enhanced apps:** password sign-in and an explicitly approved origin are required for live statistics
  and configuration tests. List only hosts you control or trust, including any needed LAN service,
  in `RDASH_INTEGRATION_ORIGINS`. Links and tiles still render when enhanced requests are disabled.
  Keep TLS verification enabled unless you intentionally trust the endpoint without it.
- **The application list** ships with the binary and is refreshed from `appslist.heimdall.site`
  on start and by "Update app list".

### Launcher dashboard (default)

- App cards under their category (the first tag of each app, in tag order; apps without a tag go
  to *Other*), in two columns of glass panels on a dark navy page.
- With ruptime, the head shows the average uptime and counts the apps that are up, down and not
  monitored; every card has a status dot, a card that is down turns red, and its tooltip has the
  uptime and ping. Enhanced apps show their live stats under the name.
- The head always has a search box. It filters the apps; with the homepage search on in the
  settings it is Heimdall's search form, so the other providers work too (*tiles* fades out apps
  that do not match).

### Availability from ruptime

With `RDASH_RUPTIME_URL` and `RDASH_RUPTIME_API_KEY` set, rdash calls ruptime's `GET /api/uptime`
at most every 30 seconds. It matches each monitor to an app by the host of the app's URL (a
same-named monitor first), otherwise by name, and ignores paused monitors. Apps that share a host
(the same IP with different ports) are matched by name only, so name such monitors like the app. Status colours are green
for up, red for down, amber for pending and blue for maintenance. This needs a ruptime that
includes [ruptime#19](https://github.com/arumes31/ruptime/pull/19).

### Enhanced apps

These apps get live stats: **Tautulli**, **Speedtest Tracker**, **Nginx Proxy Manager**,
**Portainer** and **rdockr**. Every other app works as a normal tile or card. Item configuration
is stored in Heimdall's format. Passwords and API keys are kept on save, but only while the app's
URL stays the same.

### Not supported

- Heimdall's ~120 other enhanced-app integrations (the apps work as tiles; live stats do not)
- Sub-path deployments (`APP_URL`)
- Roles mode
- HTTP Basic / `REMOTE_USER` login
- Password reset by email
- The S3 storage backend

<a name="technology-stack"></a>
<a name="project-architecture"></a>
<a name="project-structure"></a>
<a name="development-workflow"></a>
<a name="coding-standards"></a>
<a name="testing"></a>

## Documentation

- [Development, architecture and tests](docs/development.md)
- [Design and roadmap](docs/PLAN.md)
- [Logo animation and regeneration](docs/assets/rdash-logo-motion.md)

## Contributing

Issues and pull requests are welcome.

- Follow the [development workflow](#development-workflow) and [coding standards](#coding-standards)
  above. Keep a PR to one change, with a test that fails without it.
- Good examples to model changes on:
  - `src/enhanced/tautulli.rs`: a complete enhanced app in about 60 lines.
  - `src/uptime.rs`: an external integration with a cached client, matching rules and unit
    tests.
  - `tests/enhanced.rs`: end-to-end tests against a mock upstream.
- New enhanced apps implement `EnhancedApp` in `src/enhanced/`. Declare secrets with
  `Field::Password` so they are never echoed back.
- Update this README when a change is user-visible.

## License

rdash is MIT licensed (see [LICENSE](LICENSE)). It is a rebuild of
[Heimdall](https://github.com/linuxserver/Heimdall) by Chris Hunt and contributors (MIT); the
frontend assets and translations come from Heimdall. See [NOTICE](NOTICE).
