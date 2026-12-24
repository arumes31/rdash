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

## Contents

[Key features](#key-features) · [Getting started](#getting-started) · [Configuration](#configuration) ·
[Technology stack](#technology-stack) · [Architecture](#project-architecture) ·
[Project structure](#project-structure) · [Development workflow](#development-workflow) ·
[Coding standards](#coding-standards) · [Testing](#testing) · [Contributing](#contributing) ·
[License](#license)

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

**You need:** Docker (or any OCI runtime), and a directory for `/config` that UID 1000 can write.

```sh
mkdir -p config && sudo chown -R 1000:1000 config
docker run -d --name rdash \
  -p 8080:80 \
  -v ./config:/config \
  --user 1000:1000 \
  --restart unless-stopped \
  ghcr.io/arumes31/rdash:latest
```

Open <http://localhost:8080> and log in as `admin` with the password from
`config/initial-admin-password`, or set your own with `RDASH_ADMIN_PASSWORD` on the first start.
Change it under *Users* afterwards. To use Docker Compose instead:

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

## Technology stack

| Layer | Choice |
|---|---|
| Language | Rust stable, edition 2024, MSRV 1.94 |
| HTTP | [axum](https://github.com/tokio-rs/axum) 0.8 on [tokio](https://tokio.rs) 1.x, tower-http |
| Templates | [askama](https://github.com/askama-rs/askama) 0.16, ports of Heimdall's Blade views |
| Database | SQLite via [sqlx](https://github.com/launchbadge/sqlx) 0.9 (Heimdall's schema, rollback journal) |
| Sessions | axum-extra private (encrypted) cookies, bcrypt password hashes (Laravel `$2y$`) |
| Outbound HTTP | reqwest 0.13 with rustls (ring), SSRF-guarded fetches for lookups |
| Frontend | Heimdall's compiled Vite bundle and translations, embedded with rust-embed; the launcher is plain JS and CSS (`assets/public/launcher`) |
| Container | Static musl build (cargo-chef), `gcr.io/distroless/static-debian13:nonroot` |
| CI | GitHub Actions: fmt, clippy, tests, docs, MSRV, cargo-deny, cargo-machete, CodeQL, multi-arch Docker |

## Project architecture

```mermaid
flowchart LR
    B[Browser] -->|HTTP| P[Reverse proxy<br/>TLS, HSTS]
    P --> R
    subgraph rdash [rdash: one binary]
        R[axum router] --> A[Embedded assets<br/>/build /launcher /css ...]
        R --> S[Session middleware<br/>cookie, CSRF, method spoofing]
        S --> H[Route handlers<br/>dash · items · tags · users · settings]
        H --> T[askama templates]
        H --> D[(SQLite<br/>Heimdall schema)]
        H --> E[Enhanced apps<br/>Tautulli · Speedtest · NPM · Portainer · rdockr]
        H --> U[ruptime client<br/>30 s cache]
    end
    D --- V[/config volume/]
    E -->|live stats| X[Your apps]
    U -->|GET /api/uptime| Y[ruptime]
```

- **Requests** go through one session middleware. It decrypts the cookie, applies Laravel's
  `_method` spoofing, checks the CSRF token and refuses cross-site requests to data-changing
  links, all before routing.
- **Data** stays in Heimdall's `app.sqlite`. Every item query applies Heimdall's scopes itself:
  the soft-delete filter, and the current user plus shared items. rdash-only state (cookie key,
  logout revocations, first admin password) lives in separate files next to the database.
- **The dashboard** renders server-side. In launcher mode the page carries a JSON island that
  `launcher.js` draws; the script polls `/uptime.json` and `/get_stats/{id}` every 30 seconds.

The design decisions are recorded as ADRs in [docs/PLAN.md](docs/PLAN.md).

## Project structure

```text
src/
  main.rs, lib.rs     entry point (serve | healthcheck), state, router, first-run admin
  auth.rs             session cookie, CSRF, login throttle, logout revocation
  routes/             handlers: dash, items, tags, users, settings, enhanced apps
  db/                 Heimdall schema and queries (items, users, settings, applications)
  enhanced/           native live-stats apps and the Heimdall app list
  launcher.rs, uptime.rs launcher JSON island, ruptime client
  uploads.rs          form parsing, image sniffing, SSRF-guarded fetch
templates/            askama ports of Heimdall's Blade views
assets/public/        Heimdall's compiled frontend (vendored), launcher/ and app icons (rdash's own)
assets/lang/          Heimdall's translations as JSON
tests/                integration tests against a temp config dir (synthetic data only)
compat/               HTTP cases recorded from the original Heimdall container
scripts/              compat record/replay, Heimdall frontend import, app icon rendering
docs/                 PLAN.md (ADRs), logo, README assets and screenshots
```

## Development workflow

1. Branch from `main`. Changes reach `main` only through pull requests, which are squash-merged.
2. Every PR runs CI: rustfmt, clippy with warnings as errors, tests, docs, an MSRV build,
   cargo-deny (advisories, licences, bans), cargo-machete (unused dependencies), CodeQL and the
   Docker build for both architectures.
3. PRs are reviewed by CodeRabbit (or an equivalent independent review). Blocking findings are
   fixed before merging.
4. A merge to `main` publishes `ghcr.io/arumes31/rdash:latest`; `v*` tags publish versioned
   images.

```sh
cargo build --release                      # target/release/rdash
docker build -t rdash .                    # image for the host's architecture
docker buildx build --platform linux/amd64,linux/arm64 -t rdash .
```

## Coding standards

- **Heimdall compatibility comes first.** Keep the database schema, routes, form field names and
  page markup Heimdall's, so existing data, custom CSS/JS and Heimdall's bundled JS keep working.
  When rdash deliberately differs (security fixes, the launcher), say so in a comment.
- **Lean code.** Use the standard library, the existing helpers or an installed crate before
  writing new code, and add no dependency for a few lines. Comments explain *why*, not *what*.
- **Formatting and lints:** `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must be
  clean.
- **Security at the edges.** Bound every SQL parameter. Escape template output: use `|safe` only
  for HTML rdash built and escaped itself. Never send stored secrets to the browser, and never log
  URLs that can carry credentials.
- **Assets are served locally**, not from CDNs.
- **Synthetic data only** in tests, fixtures and screenshots.

## Testing

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test                                 # unit + integration tests
cargo deny check
scripts/compat-replay.sh                   # Heimdall HTTP equivalence (needs Docker)
```

- **Unit tests** sit next to the code (`#[cfg(test)]`): parsers, address checks, image sniffing,
  the launcher JSON, the ruptime matching.
- **Integration tests** (`tests/*.rs`) build the whole app on a temporary config directory and
  drive it over HTTP: logins and throttling, CSRF, logout revocation, uploads, enhanced apps
  against mock upstreams, import/export and credential handling.
- **Compatibility replay.** `compat/` holds 46 HTTP cases recorded from the original Heimdall
  container with [rust-anything](https://github.com/erkamyaman/rust-anything) on synthetic fixture
  databases. All of them replay against rdash
  (`RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh` for a published image).
  See [compat/README.md](compat/README.md).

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
