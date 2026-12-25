# rdash: Heimdall rebuilt in Rust — plan and decisions

Source: [linuxserver/Heimdall](https://github.com/linuxserver/Heimdall) (MIT, Laravel 13 / PHP 8.4,
commit `1d1f324b`, 2026-12-01). Porting method: [rust-anything](https://github.com/erkamyaman/rust-anything)
(record the original's HTTP behaviour, hold the port to it).

## Goal

A single static Rust binary in a small container that is a **drop-in replacement** for the
`lscr.io/linuxserver/heimdall` container: same `/config` volume, same SQLite database, same
uploaded icons and backgrounds, same page DOM (so existing custom CSS/JS keeps working), same
routes. Rollback = switch the image back.

## Decisions (ADRs)

**ADR-001 Shape.** One axum HTTP server, port 80 in the container (`RDASH_LISTEN`, default
`0.0.0.0:80`). No PHP, no nginx, no s6.

**ADR-002 Data compatibility.** Read and write the existing Heimdall schema in
`/config/www/app.sqlite` as is. No schema changes, no new tables, no migrations on an existing
DB. On an empty `/config`, create the schema from Heimdall's migrations (final state) and seed
the same rows Heimdall seeds (settings, setting_groups, dashboard tag id 0, admin user without
password). Uploads stay in `/config/www/icons`, `/config/www/backgrounds`, `/config/www/avatars`,
served under `/storage/...` like Heimdall.

**ADR-003 DOM compatibility.** Templates are ports of Heimdall's Blade views with the same
element ids/classes (`#sortable`, `.item`, `.title`, `.details`, `.appheader`, `#search`, ...).
Heimdall's compiled frontend (`public/build`, `public/css`, `public/js`, `public/img`,
`public/webfonts`) is vendored into `assets/` and embedded in the binary. Custom CSS
and JS from settings are injected the same way Heimdall does. Languages come from Heimdall's
`lang/*/app.php`, converted once to JSON and embedded.

**ADR-004 Stack (latest stable of each).** Rust stable (edition 2024), tokio, axum,
tower-http, askama (compile-time templates), sqlx (sqlite, runtime queries — no compile-time DB),
reqwest (rustls), bcrypt (verifies Laravel `$2y$` hashes), serde/serde_json/serde_yaml-compatible
crate for `searchproviders.yaml`, tracing. No OpenSSL.

**ADR-005 Sessions and auth.** Stateless signed+encrypted cookie session (axum-extra private
cookies); key generated once into `/config/rdash.key` (0600). Same rules as Heimdall: users with
a password must log in unless `public_front` lets anonymous view the dashboard; users without a
password are selected via `/userselect`; `/autologin/{uuid}` works. CSRF: token bound to the
session, checked on every non-GET request (form `_token` or `X-CSRF-TOKEN` header, as Heimdall's
JS sends). The cookie is `Secure` when the request came over https (scheme or
`X-Forwarded-Proto: https`). Login attempts are counted before the password is checked (5 per
minute per user and address). No HSTS and no CORS header: those belong to the reverse proxy.
Amended: logins expire 30 days after they were made, checked on the server, and logout revokes
every login of that user through `/config/revoked-sessions.json` (the database stays untouched).
A new database gets an admin password (`RDASH_ADMIN_PASSWORD`, else a random one in
`/config/initial-admin-password`). GETs that change data refuse cross-site requests
(`Sec-Fetch-Site`, or a `SameSite=Strict` cookie on plain HTTP, where browsers do not send that
header), since the CSRF token cannot guard them.

**ADR-006 Enhanced apps.** Heimdall runs downloaded PHP classes for live stats; Rust cannot.
Implement a native `EnhancedApp` trait and port the apps in use: Tautulli, Speedtest Tracker,
Nginx Proxy Manager, Portainer. Item config JSON in `items.description` stays the same format.
Every other app is a plain tile (icon, colour from the `applications` table / app list). Adding
an app = one Rust module. Credentials in item config are never sent to the browser or logged:
the stored `password` is removed from the config JSON in `/appload` (`appvalue`) and in the
`/api/item` export; other keys (API keys, usernames) are kept, as in Heimdall, whose forms echo
them anyway. Upstream replies are read up to 4 MiB.
Amended: rdockr is the fifth app. Every key named like a secret (`password`, `token`, `secret`,
`*key`) is removed, not only `password`. Requests need a password sign-in and only reach origins in
`RDASH_INTEGRATION_ORIGINS`.

**ADR-007 App list.** Like Heimdall, rdash ships the list (`assets/supportedapps.json`,
Heimdall's bundled `storage/app/supportedapps.json`) and reads apps from it: the item form,
`/appload` and `/single/{appid}` work offline (`null` for unknown ids; private apps come from the
`applications` table). On boot and on `check_app_list` a background refresh fetches
`https://appslist.heimdall.site/list.json` (max 10 MiB), replaces the in-memory list, upserts
it into `applications` and downloads icons of apps in use: one refresh at a time, at most every
5 minutes. Failures are non-fatal.

**ADR-008 Uploads.** Icons/backgrounds accept png/jpg/gif/webp/svg/ico by content sniffing,
random file names, size limit. Everything under `/storage` is served with
`Content-Security-Policy: sandbox` and `X-Content-Type-Options: nosniff` so an uploaded SVG cannot
run script.

**ADR-009 Equivalence bar (rust-anything).** `compat/` holds HTTP cases recorded with
`rust-anything app record --http` against the original container on a fixture database:
status codes, redirects, JSON bodies (`/health`, `/api/item`, `/search/*`, `/titlecolour`,
`/single/*`, `/get_stats/*`). HTML pages are held to a DOM contract (ids/classes/structure) by
Rust integration tests instead of byte equality (Blade whitespace and asset hashes are noise).
The real hodus database is never committed; fixtures are synthetic.

**ADR-010 CI.** GitHub-hosted runners (public repo, so no self-hosted runners): `cargo fmt
--check`, `clippy -D warnings`, `cargo test`, `cargo deny check` (licenses, advisories, bans,
sources), `cargo machete`-style unused deps check, MSRV build, docs build; Docker build on PRs,
multi-arch (amd64, arm64) push to `ghcr.io/arumes31/rdash` on `main` and tags with SBOM and
provenance; Dependabot for cargo, actions, docker; CodeQL for Actions/Rust.

**ADR-011 Container.** Multi-stage: build static musl binary, final image distroless/static
(nonroot) or scratch with CA certs. Runs as UID 1000 by default (overridable with `user:`),
`HEALTHCHECK` via `rdash healthcheck` subcommand hitting `/health`.

**ADR-012 Cutover on hodus.** Back up `/proxy/heimdall/var/docker/heimdall/config` to a dated
tarball, stop the old container, start rdash with the same volume and port 8085, verify, keep
the old compose as `docker-compose.heimdall.yml` for rollback.

## Out of scope (named, skipped)

Heimdall's ~120 other enhanced-app integrations (tiles still work, live stats not), S3 storage
backend, Laravel queue/jobs tables (left untouched), password reset by email (Heimdall has no
mailer configured either).

## Work split

| Wave | Who | What |
|---|---|---|
| 1 | core agent | crate skeleton, DB layer + schema/seed, state, sessions/auth/CSRF, i18n, assets, layout, dashboard `/` |
| 1 | infra agent | CI workflows, Dockerfile, deny.toml, dependabot, README draft, rust-anything recording of the original in `compat/` |
| 2 | items agent | items CRUD, tags, pin/order, search, uploads, import/export, `api/item` |
| 2 | users/settings agent | users CRUD, settings pages, background/custom css/js, userselect/autologin |
| 2 | enhanced agent | EnhancedApp trait + 4 apps, `get_stats`, `appload`, `test_config`, app list sync, `/single`, `/health`, `/titlecolour` |
| 3 | lead | integrate, compat replay, review (Claude + independent reviewer), CodeRabbit CLI, ponytail review, fix, publish, deploy to hodus |
