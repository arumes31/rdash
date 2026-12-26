# Configuration

[Back to the README](../README.md)

The [table of environment variables](../README.md#configuration) is in the README. Everything else
(language, search provider, background, custom CSS and JS, users) is set in the app, as in
Heimdall. This page explains the parts that need more than one line.

- [Security notes](#security-notes)
- [Reverse proxy](#reverse-proxy)
- [Launcher dashboard](#launcher-dashboard-default)
- [Availability from ruptime](#availability-from-ruptime)
- [Enhanced apps (live stats)](#enhanced-apps-live-stats)
- [Search providers](#search-providers)
- [Outgoing connections](#outgoing-connections)
- [Files in /config](#files-in-config)

## Security notes

- **A user without a password is open to everyone who can reach rdash**, as in Heimdall: visitors
  can add, change and delete that user's own apps or edit their non-admin settings. The same holds
  for *public front* while the user has no password. Give every user a password unless rdash sits
  on a trusted network only.
- **The first admin:** a new database gets an admin password, from `RDASH_ADMIN_PASSWORD` or a
  random one in `/config/initial-admin-password` (readable by the owner only, never logged).
  Change it under *Users* and delete the file. If an imported admin still has no password, start
  once with `RDASH_ADMIN_PASSWORD` set and then remove it from the environment.
- **Admin and shared items:** only a signed-in admin can manage accounts, change global or shared
  items, or run custom JavaScript. Shared items stay visible to everyone. Admin autologin URLs are
  not accepted.
- **Custom JavaScript** is off until `RDASH_ALLOW_ADMIN_JS=true`. Review the saved script before
  you turn it on. Only an admin who signed in with a password can edit or run it.
- **Logins** expire on the server after 30 days, and logout ends them in every browser. New
  passwords need at least 8 characters. Five login attempts per minute are allowed for each user
  and address.
- **Stored app credentials** (any `password`, `token`, `secret` or `*key` field) are never sent to
  the browser and stay with the host they were saved for.
- **Other sites** cannot start data-changing requests, also when rdash runs on plain HTTP. Calls
  that reach your apps are rate limited, and every response is protected against framing.
- **`ALLOW_INTERNAL_REQUESTS=true`** lets website lookup and icon downloads fetch private and LAN
  addresses, also with self-signed certificates. It does not give enhanced apps network access.
  With a passwordless user, every visitor can use both to reach your network.
- **The container** runs as UID 1000 in an image without a shell. The published images carry an
  SBOM and provenance attestations.

## Reverse proxy

rdash speaks plain HTTP only, so terminate TLS in the proxy.

- **Use a host name of its own** (`dash.example.com`, not `example.com/dash`). There is no
  `APP_URL` or sub-path setting.
- **Send `X-Forwarded-Proto: https`** so the session cookie is marked `Secure`, and set HSTS in the
  proxy. rdash itself sends `X-Frame-Options`, `frame-ancestors`, `nosniff` and `Referrer-Policy`,
  but no CORS header.
- **Set `RDASH_TRUSTED_PROXIES`** to the proxy's address, for example `172.16.0.0/12` for a proxy
  in another Docker network. Its `X-Forwarded-For` then names the client for the login and
  autocomplete limits. Without it, every visitor shares one login limit. `*` trusts whoever
  connects, but only the last address in the header: use it only if nothing but the proxy can
  reach rdash, and list the addresses instead when there are several proxies in a row.

## Launcher dashboard (default)

- App cards sit under their category (the first tag of each app, in tag order; apps without a tag
  go to *Other*), in two columns of glass panels on a dark navy page.
- With ruptime, the head shows the average uptime and counts the apps that are up, down and not
  monitored. Every card has a status dot, a card that is down turns red, and its tooltip has the
  uptime and ping. Enhanced apps show their live stats under the name.
- The head always has a search box. It filters the apps. With the homepage search on in the
  settings it is Heimdall's search form, so the other providers work too (*tiles* fades out apps
  that do not match).

`RDASH_LAYOUT=tiles` keeps Heimdall's tile layout instead.

## Availability from ruptime

With `RDASH_RUPTIME_URL` and `RDASH_RUPTIME_API_KEY` set, rdash calls `GET /api/uptime` of
[ruptime](https://github.com/arumes31/ruptime) at most every 30 seconds. The API key needs "API
and MCP" enabled in ruptime. It is only sent to ruptime, never to the browser.

- A monitor belongs to an app when the host of the app's URL matches (a same-named monitor first),
  otherwise when the name matches. Paused monitors are ignored.
- Apps that share a host (the same IP with different ports) are matched by name only, so name such
  monitors like the app.
- Status colours: green is up, red is down, amber is pending and blue is maintenance.
- This needs a ruptime that includes [ruptime#19](https://github.com/arumes31/ruptime/pull/19).

## Enhanced apps (live stats)

These apps get live stats: **Tautulli**, **Speedtest Tracker**, **Nginx Proxy Manager**,
**Portainer** and **rdockr**. Every other app works as a normal tile or card.

Live stats and configuration tests need two things:

1. **A password sign-in.** Visitors of a public dashboard and passwordless users do not get stats.
2. **An approved origin.** List the exact HTTP(S) origins in `RDASH_INTEGRATION_ORIGINS`, for
   example `http://portainer:9000,https://tautulli.example.com`. Paths, credentials, wildcards and
   redirects are not accepted. List only hosts you control or trust, including any LAN service
   you need.

Links and tiles still work when these requests are off. Keep TLS verification enabled unless you
trust the endpoint without it.

Item configuration is stored in Heimdall's format. Passwords and API keys are kept on save, but
only while the app's URL stays the same.

The list of known applications ships with the binary. It is refreshed from
`appslist.heimdall.site` on start and by "Update app list".

## Search providers

rdash uses Heimdall's default list. To change it, put your own `searchproviders.yaml` in
`/config/www/`. Edits apply without a restart.

## Outgoing connections

rdash calls these services outside your network:

- `appslist.heimdall.site` for the application list and app icons. The item form also loads icon
  previews from there, straight from your browser.
- The search provider's suggestion service, while someone types in the search form and the
  provider has suggestions. rdash sends the text, not the visitor's address.

`HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` work as usual, except for enhanced apps,
which are always called directly, and for website lookup and icon downloads, which use a proxy only
with `ALLOW_INTERNAL_REQUESTS=true`. To trust a private CA, put its certificate in a directory and
name that in `SSL_CERT_DIR`. [`.env.example`](../.env.example) lists every variable.

To check that a published image was built by this repository:

```sh
gh attestation verify oci://ghcr.io/arumes31/rdash:latest --repo arumes31/rdash
```

## Files in /config

| Path | What |
|---|---|
| `www/app.sqlite` | Heimdall's database. It holds password hashes and, in plain text, app credentials. A new one is readable by its owner only; for an older one, run `chmod 600` on it |
| `www/icons`, `www/backgrounds`, `www/avatars` | Uploads |
| `www/searchproviders.yaml` | Optional list of search providers |
| `rdash.key` | Key of the session cookies. Deleting it ends all logins |
| `revoked-sessions.json` | Logins ended by logout |
| `initial-admin-password` | First admin password, only for a new database |
