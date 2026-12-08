# Bakes a fixture database into a server image, so every start is a fresh copy.
# BASE is lscr.io/linuxserver/heimdall:<tag> when recording, the rdash image when replaying.
ARG BASE
FROM ${BASE}
COPY --chown=1000:1000 app.sqlite /config/www/app.sqlite
