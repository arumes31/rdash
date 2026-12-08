#!/usr/bin/env bash
# Record the compat cases (ADR-009) against the original Heimdall container.
# Needs only Docker. Uses a fresh, throwaway Heimdall and synthetic fixtures; never real data.
#   scripts/compat-record.sh            # capture schema + fixtures, record, replay the original
#   PREPARE_ONLY=1 scripts/compat-record.sh   # stop after building the fixture images
set -euo pipefail
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/.."
ROOT=$(pwd -W 2>/dev/null || pwd)   # Git Bash on Windows: Docker needs the Windows path
HEIMDALL_IMAGE=${HEIMDALL_IMAGE:-lscr.io/linuxserver/heimdall:latest}
TOOL=rdash-compat-tool

cleanup() { docker ps -aq --filter label=rdash-compat=1 | xargs -r docker rm -f >/dev/null; }
trap cleanup EXIT

tool() {
  docker run --rm --network rdash-compat -v "$ROOT:/repo" -v /var/run/docker.sock:/var/run/docker.sock \
    -w /repo/compat -e HEIMDALL_VERSION="${HEIMDALL_VERSION:-}" "$@"
}

docker network inspect rdash-compat >/dev/null 2>&1 || docker network create rdash-compat >/dev/null
docker build -q -t "$TOOL" -f compat/tool.Dockerfile compat >/dev/null
docker pull -q "$HEIMDALL_IMAGE" >/dev/null
HEIMDALL_VERSION="lscr.io/linuxserver/heimdall:$(docker image inspect "$HEIMDALL_IMAGE" \
  --format '{{index .Config.Labels "org.opencontainers.image.version"}}')"
echo "original: $HEIMDALL_VERSION"

# 1. A fresh install: let Heimdall create and seed its own database, then copy it out.
mkdir -p compat/.work
docker run -d --name rdash-compat-fresh --label rdash-compat=1 \
  -e PUID=1000 -e PGID=1000 -e TZ=Etc/UTC "$HEIMDALL_IMAGE" >/dev/null
until docker exec rdash-compat-fresh curl -fsS -o /dev/null http://127.0.0.1/health 2>/dev/null; do sleep 2; done
docker cp rdash-compat-fresh:/config/www/app.sqlite compat/.work/fresh.sqlite
docker rm -f rdash-compat-fresh >/dev/null

# 2. Schema/seed dumps and the two fixture databases.
tool --entrypoint sh "$TOOL" fixture/build.sh capture

# 3. One image per fixture, so every server start is a fresh copy.
for f in open locked; do
  mkdir -p "compat/.work/ctx-$f"
  cp "compat/.work/$f.sqlite" "compat/.work/ctx-$f/app.sqlite"
  docker build -q -t "rdash-compat-heimdall-$f" --build-arg BASE="$HEIMDALL_IMAGE" \
    -f compat/fixture.Dockerfile "compat/.work/ctx-$f" >/dev/null
done
[ -n "${PREPARE_ONLY:-}" ] && { trap - EXIT; echo "images: rdash-compat-heimdall-{open,locked}"; exit 0; }

# 4. Record (each case runs twice; values that differ become [..]), then replay the original:
#    it must pass 100% on a third, independent start.
for f in open locked; do
  tool "$TOOL" app record "$f" --http --port 0 --inputs "$f/inputs.jsonl" --no-traps \
    --ready "GET /health" --ready-timeout 180 --timeout 300 \
    --normalize timestamps \
    --normalize 'cookie=(XSRF-TOKEN|heimdall_session)=[^;]+' \
    -- sh /repo/compat/servers/run.sh "rdash-compat-heimdall-$f" '{port}'
  # Laravel's cookies (XSRF-TOKEN, heimdall_session) are session mechanics, not the bar:
  # rdash keeps its own session cookie (ADR-005). Set-Cookie becomes allowed-but-not-compared.
  tool --entrypoint sh "$TOOL" -c '
    for t in "$1"/rust/app-cases/http/*.toml; do
      grep -q "^optional_headers = \[\]$" "$t" || { echo "unexpected optional_headers in $t" >&2; exit 1; }
      sed -i -e "/^set-cookie = /d" -e "s/^optional_headers = \[\]$/optional_headers = [\"set-cookie\"]/" "$t"
    done' sh "$f"
  tool "$TOOL" app replay "$f"
done
