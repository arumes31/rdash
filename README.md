# rdash

[Heimdall](https://github.com/linuxserver/Heimdall), the application dashboard, rebuilt in Rust.
rdash is a drop-in replacement for the `lscr.io/linuxserver/heimdall` container: it uses the same
`/config` volume, the same SQLite database, the same uploaded icons and backgrounds, the same
routes and the same page markup, so existing custom CSS and JavaScript keep working.

One static binary in a small distroless image: no PHP, no nginx, no s6.

## Features

- Everything Heimdall's dashboard does: tiles, tags (folders, tags or categories), pinning and
  drag-and-drop order, search providers, background images, custom CSS/JS, multiple users with
  optional passwords, public front page, autologin links, import/export, all of Heimdall's
  languages
- Reads and writes an existing Heimdall `app.sqlite` as is: no schema changes, no migrations
- Live stats for the [enhanced apps](#enhanced-apps) below
- Multi-arch images (amd64, arm64) with SBOM and provenance attestations
- Runs as an unprivileged user (UID 1000 by default) with a built-in healthcheck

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

rdash uses root-relative URLs and has no `APP_URL` or sub-path setting: serve it at the root of
its own host name (`dash.example.com`, not `example.com/dash`). Heimdall's `APP_URL` in
`/config/www/.env` is ignored. Inside the container rdash listens on port 80 as UID 1000, which
Docker allows by default; on runtimes that do not, set `RDASH_LISTEN=0.0.0.0:8080` and map that.

Everything else (language, search provider, background, custom CSS/JS, users) is set in the app,
as in Heimdall.

Behind a reverse proxy, send `X-Forwarded-Proto: https` so the session cookie is marked
`Secure`. rdash sends no `Strict-Transport-Security` header (plain-HTTP LAN access keeps working;
set HSTS in the proxy) and, unlike Heimdall, no `Access-Control-Allow-Origin: *` on `/api/item`,
so other websites cannot read your item list through your browser. The application list ships
with the binary (Heimdall's bundled copy) and is refreshed from `appslist.heimdall.site` on start
and by "Update app list"; offline, the bundled list is used.

## Enhanced apps

Heimdall downloads PHP classes for live tile stats; rdash implements them natively. Supported:

- Tautulli
- Speedtest Tracker
- Nginx Proxy Manager
- Portainer

Every other application still works as a normal tile (icon, colour, link). Item configuration
is stored in the same format as Heimdall's, so switching back keeps it.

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
the Docker build.

**Compatibility with Heimdall.** `compat/` holds HTTP cases recorded from the original Heimdall
container with [rust-anything](https://github.com/erkamyaman/rust-anything) on synthetic fixture
databases. Replay them against an rdash image (needs only Docker):

```sh
scripts/compat-replay.sh                       # builds the image from this checkout
RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh
```

See [compat/README.md](compat/README.md) for what is covered and how to re-record.

## Credits and license

rdash is MIT licensed (see [LICENSE](LICENSE)). It is a rebuild of
[Heimdall](https://github.com/linuxserver/Heimdall) by Chris Hunt and contributors (MIT); the
frontend assets and translations come from Heimdall. See [NOTICE](NOTICE).
