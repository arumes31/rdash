# rdash development and architecture

[Back to the README](../README.md)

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
| CI | GitHub Actions: fmt, clippy, tests, docs, MSRV, cargo-deny, cargo-machete, CodeQL, multi-arch Docker with Trivy and build attestation |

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

The design decisions are recorded as ADRs in [docs/PLAN.md](PLAN.md).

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
docs/                 configuration, migration, PLAN.md (ADRs), logo and screenshots
.github/assets/       README banner and diagrams
```

## Development workflow

1. Branch from `main`. Changes reach `main` only through pull requests, which are squash-merged.
2. Every PR runs CI: rustfmt, clippy with warnings as errors, tests, docs, an MSRV build,
   cargo-deny (advisories, licences, bans), cargo-machete (unused dependencies), CodeQL and the
   Docker build for both architectures.
3. PRs are reviewed by CodeRabbit (or an equivalent independent review). Blocking findings are
   fixed before merging.
4. A merge to `main` publishes `ghcr.io/arumes31/rdash:latest` and `edge`; `v*` tags publish
   versioned images and move `latest`, so remove the `type=raw,value=latest` line from
   `.github/workflows/docker.yml` with the first release. Trivy scans each image first, and a critical vulnerability stops the publish.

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
  databases. rdash matches 43 of them; the other three differ on purpose
  (`RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh` for a published image).
  See [compat/README.md](../compat/README.md).
