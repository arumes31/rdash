# Migrating from linuxserver/heimdall

[Back to the README](../README.md)

rdash is a drop-in replacement for the `lscr.io/linuxserver/heimdall` container. It reads the
config directory Heimdall already has (`/config/www/app.sqlite`, `/config/www/icons`,
`/config/www/backgrounds`, and so on) and does not change the database schema. Users and passwords
stay as they are.

## Steps

1. **Stop Heimdall and back up its config directory:**

   ```sh
   docker compose down
   (umask 077; tar czf heimdall-config-$(date +%F).tar.gz ./config)   # holds passwords and API keys
   ```

2. **Make the directory writable for rdash.** linuxserver's `PUID` and `PGID` are not used. Set
   `user:` to the same IDs instead (`PUID=1000`, `PGID=1000` becomes `user: "1000:1000"`), and
   check that they own the files:

   ```sh
   sudo chown -R 1000:1000 ./config
   ```

3. **Change the Compose file.** Keep the volume. Map your port to container port 80. rdash serves
   plain HTTP only, so drop the `443` mapping and terminate TLS in your
   [reverse proxy](configuration.md#reverse-proxy).

   ```yaml
   services:
     heimdall:
       image: ghcr.io/arumes31/rdash:latest
       user: "1000:1000"
       ports:
         - "8080:80"
       volumes:
         - ./config:/config
       restart: unless-stopped
   ```

4. **Start it:** `docker compose up -d`

## What to check afterwards

- **Users without a password.** Heimdall's default admin has none, and then everyone who can reach
  rdash can use that account. Start once with `RDASH_ADMIN_PASSWORD` set, then remove it from the
  environment. It never replaces an existing password.
- **Live stats** stay empty until you list the apps' origins in `RDASH_INTEGRATION_ORIGINS` and
  sign in with a password. See [enhanced apps](configuration.md#enhanced-apps-live-stats).
- **Custom JavaScript** does not run until you set `RDASH_ALLOW_ADMIN_JS=true`. Review the saved
  script first. Custom CSS works as before.
- **The dashboard looks different.** The default is rdash's launcher. Set `RDASH_LAYOUT=tiles` for
  Heimdall's tiles.
- **Behind a proxy**, set `RDASH_TRUSTED_PROXIES`, or every visitor shares one login limit.

## Rolling back

Stop rdash and change the image back to `lscr.io/linuxserver/heimdall`. Restore the backup if you
want to undo changes made while rdash ran, then start it again.

## Not supported

- Heimdall's ~120 other enhanced-app integrations (the apps work as tiles; live stats do not)
- Sub-path deployments (`APP_URL`)
- Roles mode
- HTTP Basic / `REMOTE_USER` login
- Password reset by email
- The S3 storage backend
