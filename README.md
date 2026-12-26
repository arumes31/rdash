<h1 align="center">
  <picture>
    <source type="image/svg+xml" media="(prefers-color-scheme: dark)" srcset=".github/assets/banner-dark.svg">
    <source type="image/svg+xml" media="(prefers-color-scheme: light)" srcset=".github/assets/banner-light.svg">
    <img src=".github/assets/banner-dark.png" width="100%" alt="rdash logo, a stag in a Rust-orange gear: the Heimdall application dashboard as one static Rust binary, shown next to its dashboard of apps with their uptime">
  </picture>
</h1>

<div align="center">

**Swap the Heimdall container image. Keep your dashboard and your data.**

[Quick start](#quick-start) · [Migrate from Heimdall](#migrating-from-linuxserverheimdall) · [Docs](#documentation) · [Changelog](CHANGELOG.md) · [Container image][ghcr] · [Issues][issues]

[![MSRV][badge-msrv]](Cargo.toml) [![CI status][badge-ci]][ci] [![MIT license][badge-license]](LICENSE) [![Container image on GHCR][badge-ghcr]][ghcr] [![GitHub stars][badge-stars]](#star-history)

<img src="docs/assets/screenshots/launcher.webp" width="100%" alt="rdash launcher dashboard: 35 demo apps as glass cards in seven categories over two columns, a head with clock, 99.25% online and the up, down and unmonitored counts, two cards marked down in red">

<sub>Screenshots use synthetic demo data: `example.com` hosts, a mocked ruptime and icons from Heimdall's app list.</sub>

</div>

<details>
<summary>Contents</summary>

[Features](#features) · [How it works](#how-it-works) · [Quick start](#quick-start) · [Installation](#installation) · [Migrating from linuxserver/heimdall](#migrating-from-linuxserverheimdall) · [Configuration](#configuration) · [Documentation](#documentation) · [Contributing](#contributing) · [Community and support](#community-and-support) · [License](#license)

</details>

## Features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/features-dark.svg">
  <img src=".github/assets/features-light.svg" width="100%" alt="Six features. Drop-in swap: keeps your Heimdall data. Live uptime: up or down, from ruptime. Live stats: five apps have them built in. Quick search: filter apps or search the web. Safe defaults: admin password from the start. One binary: no PHP, nginx or s6 inside.">
</picture>

<table>
  <tr>
    <td colspan="2"><img src="docs/assets/screenshots/dashboard.webp" width="100%" alt="Classic layout: Heimdall-style app tiles on a night-sky background; the Tautulli and Speedtest Tracker tiles show live stats"><br>Heimdall's own tiles, with <code>RDASH_LAYOUT=tiles</code></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><img src="docs/assets/screenshots/item-form-enhanced.webp" alt="Item edit form for Speedtest Tracker with its enhanced-app config: URL, stats to show and a test button"><br>Live stats, set up per app</td>
    <td width="50%" valign="top"><img src="docs/assets/screenshots/settings.webp" alt="Settings page with system, appearance and miscellaneous sections"><br>Settings, as in Heimdall</td>
  </tr>
</table>

Tags, pinning, drag-and-drop order, search providers, backgrounds, custom CSS, several users, a public front page, import and export, and all languages work as in Heimdall.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/how-it-works-dark.svg">
  <img src=".github/assets/how-it-works-light.svg" width="100%" alt="Three steps. One: mount /config, a Heimdall folder or an empty one. Two: start one binary, it reads the data as Heimdall left it. Three: open your apps with status and stats, live.">
</picture>

rdash reads and writes [Heimdall](https://github.com/linuxserver/Heimdall)'s SQLite database and icons without changing the schema.
It serves the dashboard on port 80 of the container.
With [ruptime](https://github.com/arumes31/ruptime) connected, apps with a monitor show if they are up.

## Quick start

```sh
curl -fsSLO https://raw.githubusercontent.com/arumes31/rdash/main/docker-compose.yml
docker compose up -d --wait
docker compose cp rdash:/config/initial-admin-password .
```

Open <http://localhost:8080> and log in as `admin` with the password in that file. Then change it under *Users*.

## Installation

<details open>
<summary><b>Docker (GHCR)</b></summary>

[`docker-compose.yml`](docker-compose.yml):

```yaml
services:
  rdash:
    image: ghcr.io/arumes31/rdash:latest
    container_name: rdash
    ports:
      - "8080:80"
    volumes:
      - rdash-config:/config
    env_file:
      - path: .env
        required: false
    healthcheck:
      test: ["CMD", "/rdash", "healthcheck"]
    restart: unless-stopped

volumes:
  rdash-config:
```

Start it with `docker compose up -d`. Settings go into an optional `.env` next to it: copy [`.env.example`](.env.example).

Without Compose:

```sh
docker run -d --name rdash --restart unless-stopped \
  -p 8080:80 -v rdash-config:/config ghcr.io/arumes31/rdash:latest
docker cp rdash:/config/initial-admin-password .   # a few seconds after the start
```

| Tag | What you get |
|---|---|
| `latest`, `edge` | The newest commit on `main`. There is no release yet, so both are the same |
| `sha-<short>` | One commit of `main`, for example `sha-6685b9e`. Use it to pin a version |
| `X.Y.Z`, `X.Y` | Releases, from the first `v*` tag on |

Every tag has `linux/amd64` and `linux/arm64`.

**Update**, after a backup of `/config` into the current directory:

```sh
docker compose stop
docker run --rm --volumes-from rdash -v "$PWD:/backup" alpine \
  sh -c 'umask 077; tar czf /backup/rdash-config.tar.gz /config'   # holds passwords and keys
docker compose pull && docker compose up -d
```

<details>
<summary>Troubleshooting</summary>

- **`denied` or `unauthorized` on pull:** the image is public, so this is an old login. Run `docker logout ghcr.io` and pull again.
- **Apple Silicon:** Docker picks the arm64 image. Remove any `platform: linux/amd64` line.
- **`Permission denied` under `/config`:** rdash runs as UID and GID 1000. For a bind mount, run `sudo chown -R 1000:1000 ./config`, or set `user:` to the owner of the directory.
- **Logs:** `docker compose logs -f rdash`. Set `RUST_LOG=debug` for more. The image has no shell, so `docker exec` cannot open one.

</details>

</details>

<details>
<summary><b>From source</b></summary>

You need Rust 1.94 or newer and a C compiler.

```sh
git clone https://github.com/arumes31/rdash.git && cd rdash
cargo build --release --locked
RDASH_LISTEN=127.0.0.1:8080 RDASH_CONFIG=./dev-config ./target/release/rdash
```

`docker build -t rdash .` builds the container image instead.

</details>

### Migrating from linuxserver/heimdall

rdash uses the config directory Heimdall already has. Users, passwords, apps and icons stay as they are.

First stop Heimdall, back up, and give the directory to the user rdash runs as:

```sh
docker compose down
(umask 077; tar czf heimdall-config.tar.gz ./config)   # holds passwords and API keys
sudo chown -R 1000:1000 ./config
```

Then change the image and run `docker compose up -d`:

```diff
-    image: lscr.io/linuxserver/heimdall:latest
+    image: ghcr.io/arumes31/rdash:latest
+    user: "1000:1000"
     volumes:
       - ./config:/config
     ports:
-      - "443:443"
       - "8080:80"
```

`user:` replaces `PUID` and `PGID`, so use the same IDs. Live stats and saved custom JavaScript stay off until you allow them with `RDASH_INTEGRATION_ORIGINS` and `RDASH_ALLOW_ADMIN_JS`.
To go back, change the image again. The [migration guide](docs/migration.md) has the details and what rdash does not support.

## Configuration

> [!WARNING]
> - **A user without a password is open to everyone who can reach rdash.** Give every user a password unless the network is trusted.
> - **rdash speaks plain HTTP.** Put a reverse proxy with TLS in front of it and send `X-Forwarded-Proto: https`.

| Variable | Default | Required | Description |
|---|---|---|---|
| `RDASH_ADMIN_PASSWORD` | random | No | First password of an admin that has none. Never replaces one |
| `RDASH_LAYOUT` | `launcher` | No | `tiles` shows Heimdall's tiles |
| `RDASH_RUPTIME_URL` | unset | For uptime | Base URL of [ruptime](https://github.com/arumes31/ruptime), like `http://ruptime:3001` |
| `RDASH_RUPTIME_API_KEY` | unset | For uptime | ruptime API key. Never sent to the browser |
| `RDASH_INTEGRATION_ORIGINS` | unset | For live stats | Origins that live stats may call, like `http://portainer:9000`, separated by commas |
| `RDASH_TRUSTED_PROXIES` | unset | Behind a proxy | IPs or CIDRs of your proxies, or `*`. If unset, all visitors share one login limit |
| `RDASH_ALLOW_ADMIN_JS` | `false` | No | `true` lets a signed-in admin edit and run custom JavaScript |
| `ALLOW_INTERNAL_REQUESTS` | `false` | No | `true` lets website lookup and icon downloads reach private addresses |
| `RDASH_LISTEN` | `0.0.0.0:80` | No | Address and port to listen on |
| `RDASH_CONFIG` | `/config` | No | Data directory, with the database in `www/app.sqlite` |
| `RUST_LOG` | `info` | No | Log level, like `debug` |

Everything else is set in the app. [docs/configuration.md](docs/configuration.md) explains the launcher, ruptime, live stats and reverse proxies.

<!-- anchors of the old README -->
<a name="getting-started"></a><a name="launcher-dashboard-default"></a><a name="availability-from-ruptime"></a><a name="enhanced-apps"></a><a name="not-supported"></a><a name="testing"></a>

## Documentation

- [Configuration, launcher, live stats and security notes](docs/configuration.md)
- [Migration from linuxserver/heimdall](docs/migration.md)
- [Development, architecture and tests](docs/development.md)
- [Design decisions](docs/PLAN.md) and [Heimdall compatibility tests](compat/README.md)
- [README visuals](.github/assets/README.md) and [logo](docs/assets/rdash-logo-motion.md)

## Contributing

Issues and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) has the workflow, and [good first issues][good-first] are a place to start.

<a href="https://github.com/arumes31/rdash/graphs/contributors"><img src="https://contrib.rocks/image?repo=arumes31/rdash" alt="Contributors to rdash"></a>

## Community and support

- Questions, bugs and ideas: [open an issue][issues].
- Security problems: report them in private, as [SECURITY.md](SECURITY.md) describes.
- Everyone here follows the [code of conduct](CODE_OF_CONDUCT.md).

## Star history

<a href="https://www.star-history.com/#arumes31/rdash&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=arumes31/rdash&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=arumes31/rdash&type=Date" width="100%" alt="Star history of arumes31/rdash">
  </picture>
</a>

## License

rdash is MIT licensed, see [LICENSE](LICENSE). It is a rebuild of [Heimdall](https://github.com/linuxserver/Heimdall) by Chris Hunt and contributors (MIT).
The frontend assets and translations come from Heimdall, see [NOTICE](NOTICE).

[ghcr]: https://github.com/arumes31/rdash/pkgs/container/rdash
[issues]: https://github.com/arumes31/rdash/issues
[ci]: https://github.com/arumes31/rdash/actions/workflows/ci.yml
[good-first]: https://github.com/arumes31/rdash/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22
[badge-msrv]: https://img.shields.io/badge/dynamic/toml?url=https%3A%2F%2Fraw.githubusercontent.com%2Farumes31%2Frdash%2Fmain%2FCargo.toml&query=%24.package%5B%27rust-version%27%5D&label=MSRV&suffix=%2B&style=flat-square&labelColor=black&logo=rust&logoColor=white&color=ce422b
[badge-ci]: https://img.shields.io/github/actions/workflow/status/arumes31/rdash/ci.yml?branch=main&label=CI&style=flat-square&labelColor=black&logo=githubactions&logoColor=white
[badge-license]: https://img.shields.io/github/license/arumes31/rdash?style=flat-square&labelColor=black&logo=opensourceinitiative&logoColor=white
[badge-ghcr]: https://img.shields.io/badge/ghcr.io-amd64%20%7C%20arm64-2496ed?style=flat-square&labelColor=black&logo=docker&logoColor=white
[badge-stars]: https://img.shields.io/github/stars/arumes31/rdash?style=flat-square&labelColor=black&logo=github&logoColor=white
