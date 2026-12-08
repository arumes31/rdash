# rust-anything analyze --whole-app: Heimdall

Output of `rust-anything analyze <Heimdall> --whole-app` (rust-anything 5.2.0) on
linuxserver/Heimdall commit `1d1f324b`, run in the `compat/tool.Dockerfile` container:

```sh
docker run --rm -v "<path to Heimdall>:/src:ro" rdash-compat-tool analyze /src --whole-app
```

How rdash answers its decisions (see `docs/PLAN.md`):

| Decision | rdash |
|---|---|
| D1 shape: server, entered through `public/index.php` | ADR-001: one axum server. No front door or unit-by-unit PHP bridge: the Laravel app is rewritten whole and held to the recorded HTTP cases (ADR-009). |
| D2 / D20 Laravel Rust vs plain axum | ADR-004: plain axum + sqlx + askama, not the beta `laravel-rust`. |
| D3 `public/` blocked (dynamic code) | `public/` is the compiled frontend plus `index.php`; the assets are vendored and embedded (ADR-003), nothing in it is ported. |
| D4 / D11 `enshrined/svg-sanitize` | ADR-008: uploads are served with `Content-Security-Policy: sandbox` and `nosniff` instead of sanitising SVG. |
| D5 / D6 / D13 / D14 / D16 / D18 / D19 Spatie, Barryvdh, tinker, laravel/ui, collision, ignition | Framework and dev tooling: not needed (askama templates, no REPL). |
| D7 / D9 / D17 Phrity/WebSocket, D12 graham-campbell/github | Used by enhanced-app classes and release tooling; out of scope apart from the four native enhanced apps (ADR-006). |
| D15 flysystem S3 | Out of scope (PLAN: S3 storage backend). |
| guzzle -> reqwest, symfony/yaml -> serde YAML crate | ADR-004 (reqwest with rustls). |

The per-unit "bridge: PHP FFI" and readiness columns are rust-anything's defaults for a
unit-by-unit port and do not apply to this whole rewrite; the risk guide does (insertion-ordered
JSON maps, PHP number semantics, string offsets).

---

# Rust migration plan: src (PHP)

1 package, 228 source files (19309 lines), 39 test files, 0 UI files, grouped into 66 units.

| Ready | Caution | Blocked | Keep in source language |
| ---: | ---: | ---: | ---: |
| 57 | 8 | 1 | 0 |

## Start here

Best first ports: safe to port (readiness) and worth porting (loops and string work, tests, size).

| # | Unit | Lines | Priority | Readiness | Tests | Bridge | Main risks |
| ---: | --- | ---: | ---: | ---: | ---: | --- | --- |
| 1 | `app/Helper.php` | 89 | 54 | 69 | 0 | PHP FFI (C ABI) | String offsets and slicing (6); Integer width and overflow (6); Dynamic typing (4) |

### `app/Helper.php`

89 lines in 1 file, wave 0, priority 54, readiness 69, bridge **PHP FFI (C ABI)**.

- 1 Composer dependency not in the crate table: check it by hand.
- Leaf: imports no other unit.
- String offsets and slicing x6: `app/Helper.php:31`, `app/Helper.php:78`, `app/Helper.php:82`
- Integer width and overflow x6: `app/Helper.php:34`, `app/Helper.php:35`, `app/Helper.php:86`
- Dynamic typing x4: `app/Helper.php:19`, `app/Helper.php:21`, `app/Helper.php:23`
- Insertion-ordered maps and object keys x2: `app/Helper.php:16`, `app/Helper.php:132`
- Reflection and prototypes x1: `app/Helper.php:52`
- Number semantics x1: `app/Helper.php:86`

## Order by package

Packages come after the workspace packages they use. Inside a package, port by wave: a unit's imports are in earlier waves.

### 1. laravel/laravel (`.`, portable, 39 test files)

| Wave | Unit | Status | Lines | Readiness | Bridge | Main risks |
| ---: | --- | --- | ---: | ---: | --- | --- |
| 0 | `app/EnhancedApps.php` | ready | 8 | 100 | PHP FFI (C ABI) | - |
| 0 | `app/Exceptions/` | ready | 6 | 100 | PHP FFI (C ABI) | Class inheritance (1) |
| 0 | `app/Facades/` | ready | 10 | 100 | PHP FFI (C ABI) | Class inheritance (1) |
| 0 | `app/ItemTag.php` | ready | 8 | 100 | PHP FFI (C ABI) | Class inheritance (2) |
| 0 | `app/SearchInterface.php` | ready | 6 | 100 | PHP FFI (C ABI) | - |
| 0 | `app/SettingUser.php` | ready | 6 | 100 | PHP FFI (C ABI) | Class inheritance (1) |
| 0 | `resources/views/` | ready | 117 | 100 | PHP FFI (C ABI) | - |
| 0 | `resources/views/auth/` | ready | 94 | 100 | PHP FFI (C ABI) | - |
| 0 | `resources/views/auth/passwords/` | ready | 98 | 100 | PHP FFI (C ABI) | - |
| 0 | `resources/views/partials/` | ready | 40 | 100 | PHP FFI (C ABI) | - |
| 0 | `resources/views/settings/` | ready | 109 | 100 | PHP FFI (C ABI) | - |
| 0 | `app/SettingGroup.php` | ready | 13 | 99 | PHP FFI (C ABI) | Class inheritance (1) |
| 0 | `lang/br/` | ready | 111 | 99 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (1) |
| 0 | `lang/lmo/` | ready | 105 | 99 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (1) |
| 0 | `lang/rs/` | ready | 116 | 99 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (1) |
| 0 | `resources/views/tags/` | ready | 207 | 99 | PHP FFI (C ABI) | - |
| 0 | `lang/az/` | ready | 128 | 98 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (2) |
| 0 | `resources/views/users/` | ready | 250 | 98 | PHP FFI (C ABI) | - |
| 0 | `lang/en/` | ready | 134 | 97 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (2) |
| 0 | `app/Search.php` | ready | 97 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (3) |
| 0 | `lang/da/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/de/` | ready | 139 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/es/` | ready | 134 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/fi/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/fr/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/hu/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/it/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/no/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/sv/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `lang/zh_TW/` | ready | 125 | 96 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4) |
| 0 | `resources/views/layouts/` | ready | 211 | 95 | PHP FFI (C ABI) | Dynamic typing (1); State outside the arguments (globals, environment) (1) |
| 0 | `app/User.php` | caution | 52 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (3); Class inheritance (3) |
| 0 | `config/` | ready | 120 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (29) |
| 0 | `lang/cs/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/el/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/jp/` | ready | 218 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/ko/` | ready | 213 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/nl/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/pl/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/pt/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/ru/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/sl/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/tr/` | ready | 208 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/uk/` | ready | 213 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `lang/zh/` | ready | 214 | 91 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (12) |
| 0 | `resources/views/items/` | ready | 523 | 91 | PHP FFI (C ABI) | - |
| 0 | `app/Services/` | ready | 54 | 85 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (8); Null references (6) |
| 0 | `app/SupportedApps.php` | ready | 158 | 79 | PHP FFI (C ABI) | Null references (11); Insertion-ordered maps and object keys (9) |
| 0 | `app/Application.php` | caution | 110 | 76 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (5); Null references (3) |
| 0 | `app/Setting.php` | caution | 202 | 75 | PHP FFI (C ABI) | String offsets and slicing (1); Insertion-ordered maps and object keys (4) |
| 0 | `database/migrations/` | ready | 422 | 75 | PHP FFI (C ABI) | Callback-shaped APIs (27); Insertion-ordered maps and object keys (7) |
| 0 | `app/Helper.php` | ready | 89 | 69 | PHP FFI (C ABI) | String offsets and slicing (6); Integer width and overflow (6) |
| 0 | `app/Item.php` | caution | 264 | 69 | PHP FFI (C ABI) | Null references (9); Callback-shaped APIs (7) |
| 0 | `_ide_helper.php` | caution | 9193 | 0 | PHP FFI (C ABI) | Null references (574); Insertion-ordered maps and object keys (243) |
| 1 | `app/Console/Commands/` | ready | 62 | 96 | PHP FFI (C ABI) | Dynamic typing (3); Class inheritance (1) |
| 1 | `app/Jobs/` | ready | 94 | 92 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (2); Class inheritance (2) |
| 1 | `bootstrap/` | ready | 41 | 92 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4); Callback-shaped APIs (3) |
| 1 | `database/factories/` | ready | 54 | 90 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (4); Class inheritance (3) |
| 1 | `app/Http/Middleware/` | ready | 98 | 87 | PHP FFI (C ABI) | Regexes built at runtime (1); Insertion-ordered maps and object keys (4) |
| 1 | `database/seeders/` | caution | 372 | 69 | PHP FFI (C ABI) | String offsets and slicing (1); Insertion-ordered maps and object keys (7) |
| 1 | `app/Helpers/` | caution | 249 | 64 | PHP FFI (C ABI) | String offsets and slicing (3); Insertion-ordered maps and object keys (23) |
| 2 | `public/` | blocked | 9 | 99 | PHP FFI (C ABI) | Dynamic code (eval, code built at runtime, computed import) (1); Clock and random numbers (1) |
| 2 | `app/Providers/` | ready | 184 | 52 | PHP FFI (C ABI) | String offsets and slicing (1); State outside the arguments (globals, environment) (9) |
| 2 | `app/Http/Controllers/` | caution | 1082 | 11 | PHP FFI (C ABI) | String offsets and slicing (7); Insertion-ordered maps and object keys (85) |
| 3 | `app/Http/Controllers/Auth/` | ready | 132 | 87 | PHP FFI (C ABI) | Class inheritance (8); Insertion-ordered maps and object keys (6) |
| 4 | `routes/` | ready | 76 | 85 | PHP FFI (C ABI) | Insertion-ordered maps and object keys (27); Callback-shaped APIs (7) |

## Composer dependencies

| Package | Units | Rust | Fit | Note |
| --- | ---: | --- | --- | --- |
| `enshrined` | 3 | ? | unknown |  |
| `Spatie` | 2 | ? | unknown |  |
| `Barryvdh` | 1 | ? | unknown |  |
| `Phrity` | 1 | ? | unknown |  |
| `Psr` | 1 | ? | unknown |  |
| `WebSocket` | 1 | ? | unknown |  |
| `symfony/class-loader` | 1 | ? | unknown |  |
| `laravel/framework` | 26 | laravel-rust | partial | Laravel Rust (beta, 0.x: the API may change before 1.0) has routes, middleware, models, validation, queues, mail and auth; moving to it is still a whole-app rewrite |
| `psr/http-message` | 3 | http, axum | partial |  |
| `symfony/http-foundation` | 2 | http, axum | partial |  |
| `guzzlehttp/guzzle` | 5 | reqwest | good |  |

## Blocked

- `public/`: Uses dynamic code (eval, code built at runtime or computed imports).

## Risk guide

- **String offsets and slicing** (High): Rust slices strings at UTF-8 byte offsets that fall on character boundaries. Convert offsets from the source's indexing units as needed and test with non-ASCII text.
- **Regexes built at runtime** (High): Patterns come from data or config, in the original language's regex syntax. Rust regex syntax differs, so user-visible behavior can change. Pin it with tests on real patterns.
- **Dynamic code (eval, code built at runtime, computed import)** (High): eval, code built and run at runtime, and computed imports have no Rust equivalent. Keep this part in the original language or replace it with an explicit registry.
- **Dynamic typing** (Medium): Values whose shape is checked at runtime need an explicit Rust enum or `serde_json::Value`.
- **Insertion-ordered maps and object keys** (Medium): PHP arrays keep insertion order. `HashMap` does not: use `indexmap` wherever order reaches output. With serde_json's `preserve_order`, `Map::remove` swaps the last key into the hole: use `shift_remove` for `unset($a[$k])`, so the keys after it keep their order.
- **Exceptions** (Low): Represent source exceptions with `Result`. Preserve the original exception type and message when errors cross the bridge.
- **Class inheritance** (Medium): Class hierarchies become traits plus composition; `instanceof` checks become enums.
- **Reflection and prototypes** (Medium): Proxy, Reflect, Symbol and prototype tricks need a redesign, not a translation.
- **Callback-shaped APIs** (Medium): Function-typed parameters and methods cross the bridge on every call. Keep boundaries coarse: pass data in, get data out.
- **Number semantics** (Low): PHP `/` gives an int when both operands are ints, or numeric strings that read as ints, and divide exactly (`6 / 3` and `"6" / "3"` are `2`), and a float otherwise (`7 / 2` is `3.5`), where Rust's `/` on two integers truncates. Decide the result type per call, and record exact and inexact divisions. `PHP_INT_MIN / -1` is a float, and a zero divisor throws DivisionByZeroError.
- **JSON round-trips** (Low): JSON.stringify key order and number formatting must match `serde_json` output if the result is user-visible.
- **Integer width and overflow** (Medium): Python ints never overflow; C, Go and Java ints wrap or are undefined on overflow. Pick i64, i128 or a bignum crate deliberately, and use wrapping_* where the source wraps.
- **Null references** (Medium): Any reference may be null in the source: decide per parameter whether it is `Option` and what null means, instead of mapping every value to `Option`.
- **Clock and random numbers** (Low): Results that depend on the time or on random numbers differ on every run, so a recording cannot pin them down, and `record` cannot fix the clock or the seed of a PHP original. `bridge` keeps a function that takes nothing and reads the clock or randomness in PHP, since its one recorded case is one moment. For the others, pass the time and the seed in as parameters, so the same arguments give the same result in the original and in the port.
- **State outside the arguments (globals, environment)** (Medium): A function that reads or changes a module, package or global variable, or reads the environment, does not depend on its arguments alone: a port owns a second copy of the variable (other code of the source module no longer sees its changes) and a recording holds this machine's value. `bridge` keeps such an export in the source language; port it together with the state, or pass the state in as a parameter.

## Whole app

Shape: **server**.

| Entry point | Kind | Found from |
| --- | --- | --- |
| `public/index.php` | server | `public/index.php`, a front controller: serve it with `php -S` |

### Every dependency

| Dependency | Declared | Used by | Rust | Fit | Note |
| --- | --- | --- | --- | --- | --- |
| `enshrined` | no | 3 | ? | unknown |  |
| `Spatie` | no | 2 | ? | unknown |  |
| `Barryvdh` | no | 1 | ? | unknown |  |
| `Phrity` | no | 1 | ? | unknown |  |
| `Psr` | no | 1 | ? | unknown |  |
| `WebSocket` | no | 1 | ? | unknown |  |
| `symfony/class-loader` | no | 1 | ? | unknown |  |
| `enshrined/svg-sanitize` | yes | 0 | ? | unknown |  |
| `graham-campbell/github` | yes | 0 | ? | unknown |  |
| `laravel/tinker` | yes | 0 | ? | unknown |  |
| `laravel/ui` | yes | 0 | ? | unknown |  |
| `league/flysystem-aws-s3-v3` | yes | 0 | ? | unknown |  |
| `nunomaduro/collision` | yes | 0 | ? | unknown |  |
| `phrity/websocket` | yes | 0 | ? | unknown |  |
| `spatie/laravel-html` | yes | 0 | ? | unknown |  |
| `spatie/laravel-ignition` | yes | 0 | ? | unknown |  |
| `laravel/framework` | yes | 26 | laravel-rust | partial | Laravel Rust (beta, 0.x: the API may change before 1.0) has routes, middleware, models, validation, queues, mail and auth; moving to it is still a whole-app rewrite |
| `psr/http-message` (also `symfony/http-foundation`) | no | 5 | http, axum | partial |  |
| `guzzlehttp/guzzle` | yes | 5 | reqwest | good |  |
| `symfony/yaml` | yes | 0 | serde_yaml_ng | good |  |

### Pieces, in port order

- wave 0: `_ide_helper.php` (9193 lines)
- wave 0: `app/Application.php` (110 lines)
- wave 0: `app/EnhancedApps.php` (8 lines)
- wave 0: `app/Exceptions/` (6 lines)
- wave 0: `app/Facades/` (10 lines)
- wave 0: `app/Helper.php` (89 lines)
- wave 0: `app/Item.php` (264 lines)
- wave 0: `app/ItemTag.php` (8 lines)
- wave 0: `app/Search.php` (97 lines)
- wave 0: `app/SearchInterface.php` (6 lines)
- wave 0: `app/Services/` (54 lines)
- wave 0: `app/Setting.php` (202 lines)
- wave 0: `app/SettingGroup.php` (13 lines)
- wave 0: `app/SettingUser.php` (6 lines)
- wave 0: `app/SupportedApps.php` (158 lines)
- wave 0: `app/User.php` (52 lines)
- wave 0: `config/` (120 lines)
- wave 0: `database/migrations/` (422 lines)
- wave 0: `lang/az/` (128 lines)
- wave 0: `lang/br/` (111 lines)
- wave 0: `lang/cs/` (208 lines)
- wave 0: `lang/da/` (125 lines)
- wave 0: `lang/de/` (139 lines)
- wave 0: `lang/el/` (208 lines)
- wave 0: `lang/en/` (134 lines)
- wave 0: `lang/es/` (134 lines)
- wave 0: `lang/fi/` (125 lines)
- wave 0: `lang/fr/` (125 lines)
- wave 0: `lang/hu/` (125 lines)
- wave 0: `lang/it/` (125 lines)
- wave 0: `lang/jp/` (218 lines)
- wave 0: `lang/ko/` (213 lines)
- wave 0: `lang/lmo/` (105 lines)
- wave 0: `lang/nl/` (208 lines)
- wave 0: `lang/no/` (125 lines)
- wave 0: `lang/pl/` (208 lines)
- wave 0: `lang/pt/` (208 lines)
- wave 0: `lang/rs/` (116 lines)
- wave 0: `lang/ru/` (208 lines)
- wave 0: `lang/sl/` (208 lines)
- wave 0: `lang/sv/` (125 lines)
- wave 0: `lang/tr/` (208 lines)
- wave 0: `lang/uk/` (213 lines)
- wave 0: `lang/zh/` (214 lines)
- wave 0: `lang/zh_TW/` (125 lines)
- wave 0: `resources/views/` (117 lines)
- wave 0: `resources/views/auth/` (94 lines)
- wave 0: `resources/views/auth/passwords/` (98 lines)
- wave 0: `resources/views/items/` (523 lines)
- wave 0: `resources/views/layouts/` (211 lines)
- wave 0: `resources/views/partials/` (40 lines)
- wave 0: `resources/views/settings/` (109 lines)
- wave 0: `resources/views/tags/` (207 lines)
- wave 0: `resources/views/users/` (250 lines)
- wave 1: `app/Console/Commands/` (62 lines)
- wave 1: `app/Helpers/` (249 lines)
- wave 1: `app/Http/Middleware/` (98 lines)
- wave 1: `app/Jobs/` (94 lines)
- wave 1: `bootstrap/` (41 lines)
- wave 1: `database/factories/` (54 lines)
- wave 1: `database/seeders/` (372 lines)
- wave 2: `app/Http/Controllers/` (1082 lines)
- wave 2: `app/Providers/` (184 lines)
- wave 2: `public/` (9 lines)
- wave 3: `app/Http/Controllers/Auth/` (132 lines)
- wave 4: `routes/` (76 lines)

### Decisions for the user

**D1** (shape): The app is a server, entered through public/index.php. Port every entry point, in that shape?

> Yes: an axum front door (`app front-door`) takes the server over first

**D2** (framework): This is a Laravel app. Laravel Rust (the `laravel-rust` crate, beta) keeps its routes, middleware, models, validation, jobs and mail in Laravel's shape, on axum. Port to Laravel Rust, or to a plain axum app?

> Laravel Rust, pinned to an exact 0.x version, since its API may change before 1.0. Record every route of the PHP app first (`app record --http`), so each route the Rust app serves is checked against the original

**D3** (blocked public/): public/ is blocked: Uses dynamic code (eval, code built at runtime or computed imports). Rework that part in Rust, or keep the unit outside?

> Research the blocker first; then port it with the piece that uses it

**D4** (dependency enshrined): Which crate replaces enshrined (used by 3 units)?

> Research it against primary sources into rust/research/enshrined.md before porting what uses it

**D5** (dependency Spatie): Which crate replaces Spatie (used by 2 units)?

> Research it against primary sources into rust/research/Spatie.md before porting what uses it

**D6** (dependency Barryvdh): Which crate replaces Barryvdh (used by 1 unit)?

> Research it against primary sources into rust/research/Barryvdh.md before porting what uses it

**D7** (dependency Phrity): Which crate replaces Phrity (used by 1 unit)?

> Research it against primary sources into rust/research/Phrity.md before porting what uses it

**D8** (dependency Psr): Which crate replaces Psr (used by 1 unit)?

> Research it against primary sources into rust/research/Psr.md before porting what uses it

**D9** (dependency WebSocket): Which crate replaces WebSocket (used by 1 unit)?

> Research it against primary sources into rust/research/WebSocket.md before porting what uses it

**D10** (dependency symfony/class-loader): Which crate replaces symfony/class-loader (used by 1 unit)?

> Research it against primary sources into rust/research/symfony-class-loader.md before porting what uses it

**D11** (dependency enshrined/svg-sanitize): Which crate replaces enshrined/svg-sanitize (declared, no unit imports it)?

> Research it against primary sources into rust/research/enshrined-svg-sanitize.md before porting what uses it

**D12** (dependency graham-campbell/github): Which crate replaces graham-campbell/github (declared, no unit imports it)?

> Research it against primary sources into rust/research/graham-campbell-github.md before porting what uses it

**D13** (dependency laravel/tinker): Which crate replaces laravel/tinker (declared, no unit imports it)?

> Research it against primary sources into rust/research/laravel-tinker.md before porting what uses it

**D14** (dependency laravel/ui): Which crate replaces laravel/ui (declared, no unit imports it)?

> Research it against primary sources into rust/research/laravel-ui.md before porting what uses it

**D15** (dependency league/flysystem-aws-s3-v3): Which crate replaces league/flysystem-aws-s3-v3 (declared, no unit imports it)?

> Research it against primary sources into rust/research/league-flysystem-aws-s3-v3.md before porting what uses it

**D16** (dependency nunomaduro/collision): Which crate replaces nunomaduro/collision (declared, no unit imports it)?

> Research it against primary sources into rust/research/nunomaduro-collision.md before porting what uses it

**D17** (dependency phrity/websocket): Which crate replaces phrity/websocket (declared, no unit imports it)?

> Research it against primary sources into rust/research/phrity-websocket.md before porting what uses it

**D18** (dependency spatie/laravel-html): Which crate replaces spatie/laravel-html (declared, no unit imports it)?

> Research it against primary sources into rust/research/spatie-laravel-html.md before porting what uses it

**D19** (dependency spatie/laravel-ignition): Which crate replaces spatie/laravel-ignition (declared, no unit imports it)?

> Research it against primary sources into rust/research/spatie-laravel-ignition.md before porting what uses it

**D20** (dependency laravel/framework): laravel/framework maps to laravel-rust only in part (used by 26 units; Laravel Rust (beta, 0.x: the API may change before 1.0) has routes, middleware, models, validation, queues, mail and auth; moving to it is still a whole-app rewrite). Use it?

> Use laravel-rust, and record cases for the behavior it does not cover

**D21** (dependency psr/http-message): psr/http-message maps to http, axum only in part (used by 5 units). Use it?

> Use http, axum, and record cases for the behavior it does not cover

