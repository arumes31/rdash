# Contributing to rdash

Thank you for helping. Issues and pull requests are welcome, and small ones are the easiest to
review. By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md).

- **Bug or idea:** [open an issue](https://github.com/arumes31/rdash/issues/new/choose). For a
  larger change, do that before you write code.
- **Security problem:** report it in private, see [SECURITY.md](SECURITY.md).
- **First contribution:** look at the
  [good first issues](https://github.com/arumes31/rdash/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22).

## Set up

You need Rust 1.94 or newer and a C compiler. Docker is only needed for the image and the
compatibility tests.

```sh
git clone https://github.com/arumes31/rdash.git && cd rdash
RDASH_LISTEN=127.0.0.1:8080 RDASH_CONFIG=./dev-config cargo run
```

The admin password is then in `dev-config/initial-admin-password`. Git ignores that directory.

## Make a change

1. Read [architecture](docs/development.md#project-architecture) and
   [coding standards](docs/development.md#coding-standards). The most important rule: the
   database schema, routes, form field names and page markup stay Heimdall's.
2. Branch from `main` and keep the pull request to one change, with a test that fails without it.
3. Run the checks from [testing](docs/development.md#testing). CI runs the same ones.
4. If users will notice the change, update the README or `docs/`, and add a line under
   *Unreleased* in [CHANGELOG.md](CHANGELOG.md).

What happens to a pull request after that is in the
[development workflow](docs/development.md#development-workflow).

Good code to model a change on:

- `src/enhanced/tautulli.rs`: a complete enhanced app in about 60 lines.
- `src/uptime.rs`: an external integration with a cached client, matching rules and unit tests.
- `tests/enhanced.rs`: end-to-end tests against a mock upstream.

## Add an enhanced app

Implement `EnhancedApp` in a new module in `src/enhanced/` and add it to `APPS` in
`src/enhanced/mod.rs`. Declare secrets with `Field::Password`, so they are never sent back to the
browser. Test it against a mock upstream, never with real credentials.
