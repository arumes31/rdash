# compat: the equivalence bar (ADR-009)

HTTP cases recorded from the original `lscr.io/linuxserver/heimdall` container with
[rust-anything](https://github.com/erkamyaman/rust-anything) `app record --http`, and replayed
against rdash with `app replay`. Everything here is synthetic; no real dashboard data.

## Layout

| Path | What |
|---|---|
| `heimdall-schema.sql` | `sqlite3 .schema` of a fresh Heimdall install. rdash's schema must match it. |
| `heimdall-seed.sql` | Rows a fresh install seeds: `migrations`, `setting_groups`, `settings`, the dashboard tag (`items` id 0), the passwordless `admin` user, `sqlite_sequence`. |
| `fixture/items.sql` | Synthetic tiles and tags added on top of the fresh database. |
| `fixture/lock.sql` | Gives `admin` a password (`compat-password`), for the logged-out cases. |
| `fixture/open.sql`, `fixture/locked.sql` | Full `.dump` of the two fixture databases (fresh + items, fresh + items + lock). |
| `open/` | Cases on the open fixture (admin without password, as most installs run): the JSON surface. |
| `locked/` | Cases on the locked fixture: what a logged-out visitor gets. |
| `<set>/inputs.jsonl` | The requests (`{"name","method","path"}`). |
| `<set>/rust/app-cases/http/` | The recorded cases: `<case>.toml` (request, status, headers) and `<case>.body`. |
| `<set>/rust/app-cases/rust-anything.json` | Saved record settings (server command, timeouts, ready probe, normalizers). |
| `<set>/rust/app-cases/replay-report.md` | Report of the last replay against rdash. |
| `ANALYZE.md` | `rust-anything analyze --whole-app` on the Heimdall source. |
| `tool.Dockerfile` | rust-anything + Docker CLI + sqlite3 + socat; all of this runs in it. |
| `fixture.Dockerfile` | Bakes a fixture database into a server image (Heimdall or rdash). |
| `exceptions.sh` | The deliberate exceptions below, applied to freshly recorded cases. |
| `servers/run.sh` | The server command rust-anything starts: a fresh fixture container on the `rdash-compat` network, forwarded to the port rust-anything picked. |

Recorded from `lscr.io/linuxserver/heimdall:v2.8.5-ls376` (2026-12-08).

## Replay against rdash

Needs only Docker (Git Bash on Windows works).

```sh
scripts/compat-replay.sh                                  # builds rdash from this checkout
RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh
SETS=open scripts/compat-replay.sh --case api-item        # one set, one case
TARGET=original scripts/compat-replay.sh                  # the original must pass 100%
```

It prints `passed/total` per set, writes `<set>/rust/app-cases/replay-report.md` with a diff per
failing case and exits non-zero on any mismatch. rdash runs from its normal image with the fixture
database at `/config/www/app.sqlite`, listening on port 80, exactly as a user runs it.

## What is compared

Per case: status, every response header the original sent (except `Date`, `Server`,
`Connection`, framing, `X-Powered-By`, which rust-anything never compares), no extra headers, and
the body byte for byte. `[..]` marks a value that differed between the original's own two runs
(the random port in absolute URLs, cookie expiry times); it matches anything.

Deliberate exceptions, applied by `compat/exceptions.sh` (called from
`scripts/compat-record.sh`) after recording:

- `Set-Cookie` is listed in `optional_headers` instead of being compared: Laravel's
  `XSRF-TOKEN` + `heimdall_session` cookies are session mechanics; rdash has its own session
  cookie (ADR-005). Auth behaviour is still held by the statuses and redirects.
- `Strict-Transport-Security: max-age=63072000` (every response, from linuxserver's nginx) is
  optional: rdash does not send it. It usually runs behind a reverse proxy, which owns HSTS, and
  plain-HTTP LAN access must keep working.
- `Access-Control-Allow-Origin: *` on `/api/item` (Laravel's CORS default for `api/*`) is
  optional: rdash does not send it, so another website cannot read the item list (URLs, API
  keys in item config) through a visitor's browser on an install without a password.
- `X-Frame-Options`, `Content-Security-Policy`, `X-Content-Type-Options` and `Referrer-Policy`
  are optional: rdash adds them to every response (framing and sniffing protection), Heimdall
  sent none.
- `/health` compares only `{"status":"ok"`; the rest is `[..]`: rdash reports item and user
  counts only to loopback callers, and the replay reaches it from another container.
- Absolute URLs Laravel builds from the request's `Host` (`http://127.0.0.1:<port>/login` in
  `Location`, redirect bodies and `/search/items` icons) keep only their path: the host part is
  `[..]`. rdash answers with root-relative URLs, which keep working behind proxies that rewrite
  `Host`.

Recorded as the original does it, so rdash has to match (or the lead edits the case on purpose):

- `Cache-Control: no-cache, private` (Laravel) on every dynamic response.
- Redirects carry Laravel's small HTML body (`Redirecting to ...`) as `text/html`.
- `/titlecolour` answers `text/html` with a leading space: `" white"`, `" black"`, and an empty
  body without `color`.
- `/single/{appid}` answers `null` (as `text/html`) for an unknown id and the app's JSON from the
  bundled app list (`storage/app/supportedapps.json`) otherwise: rdash needs that list embedded.
- `/health` is `{"status":"ok","items":N,"users":N}`; items counts only live type-0 items.
- HTML pages (`/`, `/tags`, `/settings`, ...) are recorded with `HEAD`: status and headers only.
  Their markup is held by the DOM-contract integration tests (ADR-009), not by bytes.

Known differences: rdash passes 43 of the 46 cases (open 26/29, locked 17/17), so the replay exits
with 1. Three cases fail on purpose; any other failure is a regression:

- `get-stats-plain-item`: live stats need a password sign-in
  ([#24](https://github.com/arumes31/rdash/pull/24)), so a visitor is sent to `/login`.
- `head-users`: `/users` needs a signed-in admin (#24), also while the admin has no password.
- `single-speedtest-tracker`: rdash escapes `'` as `\u0027`
  ([#17](https://github.com/arumes31/rdash/pull/17)). The parsed JSON is the same.

Not covered, and why:

- Logged-in pages and every write (`POST`/`PUT`/`DELETE`): they need Laravel's CSRF token from
  an HTML form and the session cookie of the previous response; rust-anything's flows capture
  values from JSON bodies only and do not carry cookies. These are integration tests in the crate.
- `/search/autocomplete` with a real provider and `/items/websitelookup`: they call the internet.
- Laravel's 404/405/419 error pages: framework HTML, not a contract.
- `/get_stats/{id}` of the enhanced apps: needs the live services; the plain-tile answer
  (`{"status":"inactive","html":""}`) is recorded.
- rust-anything's generated traps (`--no-traps`): they mostly hit framework error pages.
- `/health` is rate limited to 30 requests a minute; replay sends far fewer.

## Re-record

```sh
scripts/compat-record.sh
```

Starts a throwaway Heimdall with an empty config, copies its fresh database out, regenerates
`heimdall-schema.sql`, `heimdall-seed.sql` and `fixture/{open,locked}.sql`, builds one fixture
image per set, records each set (two runs per case; differences become `[..]`), applies the
exceptions above and replays the original once more, which must pass 100%. Add a case by adding a
line to `<set>/inputs.jsonl` and re-recording. `HEIMDALL_IMAGE` picks another original tag.
