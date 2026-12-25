# Changelog

All notable changes to rdash are listed here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions will follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

There is no release yet. This is everything since the first commit on 2026-12-08.

### Added

- Heimdall's application dashboard as one static Rust binary in a distroless image for
  linux/amd64 and linux/arm64. It uses Heimdall's database, icons, routes and page markup
  ([#1](https://github.com/arumes31/rdash/pull/1)).
- Live stats for Tautulli, Speedtest Tracker, Nginx Proxy Manager and Portainer
  ([#1](https://github.com/arumes31/rdash/pull/1)) and for rdockr
  ([#27](https://github.com/arumes31/rdash/pull/27)).
- Up and down status and uptime from ruptime, with `RDASH_RUPTIME_URL` and
  `RDASH_RUPTIME_API_KEY` ([#4](https://github.com/arumes31/rdash/pull/4)).
- The launcher, now the default dashboard: apps as glass cards by category, with status dots and
  a search box in the head ([#12](https://github.com/arumes31/rdash/pull/12),
  [#14](https://github.com/arumes31/rdash/pull/14),
  [#20](https://github.com/arumes31/rdash/pull/20)). `RDASH_LAYOUT=tiles` keeps Heimdall's tiles.
- The rdash logo and app icons ([#28](https://github.com/arumes31/rdash/pull/28)).
- `docker-compose.yml`, an `.env.example`, a configuration and a migration guide, and
  contribution, security and conduct policies.

### Changed

- The page title and the app manifest say rdash ([#21](https://github.com/arumes31/rdash/pull/21)).

### Fixed

- Apps that share a host match a ruptime monitor by name only
  ([#17](https://github.com/arumes31/rdash/pull/17)).
- Uploads are removed once nothing uses them, and an old edit form no longer loses the icon
  ([#17](https://github.com/arumes31/rdash/pull/17),
  [#18](https://github.com/arumes31/rdash/pull/18)).

### Security

- A new database gets an admin password, logins expire on the server, logout ends them in every
  browser, and new passwords need 8 characters ([#8](https://github.com/arumes31/rdash/pull/8)).
- Stored app credentials are never sent to the browser and stay with the host they were saved for
  ([#8](https://github.com/arumes31/rdash/pull/8)).
- Live stats and configuration tests only reach origins listed in `RDASH_INTEGRATION_ORIGINS`,
  and need a password sign-in ([#24](https://github.com/arumes31/rdash/pull/24)).
- Only a signed-in admin can change shared items. Custom JavaScript is off unless
  `RDASH_ALLOW_ADMIN_JS=true` ([#24](https://github.com/arumes31/rdash/pull/24)).
- `RDASH_TRUSTED_PROXIES=*` trusts only the proxy that connects. Before, clients could write their
  own address and avoid the login limit.
- Requests that other sites start are refused on plain HTTP too, an invalid autologin link no
  longer logs you out, and a new database file is readable by its owner only.
- Visitors who may not use the dashboard cannot block uploads, and large forms cannot fill the
  memory.
- Stricter session, upload and outgoing-request checks
  ([#26](https://github.com/arumes31/rdash/pull/26)).

[Unreleased]: https://github.com/arumes31/rdash/commits/main
