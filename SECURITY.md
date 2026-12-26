# Security policy

## Supported versions

There is no versioned release yet. Fixes go to `main` and into the image
`ghcr.io/arumes31/rdash:latest`. Please check that the problem still exists there.

## Report a vulnerability

Do not open a public issue. Use
[GitHub's private vulnerability report](https://github.com/arumes31/rdash/security/advisories/new).
Only the maintainers can see it.

Please include:

- the image tag or commit, and how rdash is deployed (reverse proxy, environment variables)
- the steps to reproduce it, with made-up data
- what an attacker can do with it

You get the answer in the same report. rdash is maintained in spare time, so please allow a few
days. The fix is published with a security advisory that credits you, unless you prefer not to be
named.

## What to know before you report

- A user without a password is open to everyone who can reach rdash. That is how Heimdall works,
  and it is documented in the [security notes](docs/configuration.md#security-notes).
- rdash speaks plain HTTP. TLS and HSTS belong to the reverse proxy in front of it.
- Problems in Heimdall itself belong to [linuxserver/Heimdall](https://github.com/linuxserver/Heimdall),
  unless rdash has them too.
