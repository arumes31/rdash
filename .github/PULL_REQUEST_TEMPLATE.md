## What and why

<!-- One change per pull request. Link the issue: Fixes #123 -->

## How it was tested

<!-- Commands you ran and what you saw. Add a screenshot (synthetic data only) for UI changes. -->

## Checklist

- [ ] `cargo fmt --all --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass
- [ ] A test fails without this change, or the change needs none
- [ ] Heimdall's database schema, routes, form fields and page markup stay compatible
- [ ] No real credentials, hosts or dashboard data
- [ ] README, `docs/` and `CHANGELOG.md` are updated if users will notice the change
