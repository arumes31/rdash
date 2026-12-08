#!/usr/bin/env bash
# Replay the compat cases (ADR-009) against rdash with `rust-anything app replay`. Needs only Docker.
#   scripts/compat-replay.sh                                   # build rdash from this checkout
#   RDASH_IMAGE=ghcr.io/arumes31/rdash:latest scripts/compat-replay.sh
#   SETS=open scripts/compat-replay.sh --case api-item         # one set; args go to app replay
#   TARGET=original scripts/compat-replay.sh                   # replay the original Heimdall
# Exits non-zero on any mismatch; the diff per case is in compat/<set>/rust/app-cases/replay-report.md.
set -euo pipefail
export MSYS_NO_PATHCONV=1
cd "$(dirname "$0")/.."
ROOT=$(pwd -W 2>/dev/null || pwd)   # Git Bash on Windows: Docker needs the Windows path
TOOL=rdash-compat-tool
SETS=${SETS:-open locked}
TARGET=${TARGET:-rdash}

# Containers of this invocation only: an overlapping run keeps its own.
RUN_ID=${RUN_ID:-$$-$RANDOM}
cleanup() { docker ps -aq --filter "label=rdash-compat=$RUN_ID" | xargs -r docker rm -f >/dev/null; }
trap cleanup EXIT

tool() {
  docker run --rm --network rdash-compat -v "$ROOT:/repo" -v /var/run/docker.sock:/var/run/docker.sock \
    -w /repo/compat -e RDASH_COMPAT_RUN="$RUN_ID" "$@"
}

docker network inspect rdash-compat >/dev/null 2>&1 || docker network create rdash-compat >/dev/null
docker build -q -t "$TOOL" -f compat/tool.Dockerfile compat >/dev/null

if [ "$TARGET" = original ]; then
  BASE=${HEIMDALL_IMAGE:-lscr.io/linuxserver/heimdall:latest}
else
  BASE=${RDASH_IMAGE:-}
  if [ -z "$BASE" ]; then
    BASE=rdash:compat
    docker build -t "$BASE" .
  fi
fi

# Fixture databases from the committed dumps, baked into one image per set. The work
# directory is made here first, so it belongs to the host user, not the container's root.
mkdir -p compat/.work
tool --entrypoint sh "$TOOL" fixture/build.sh dbs
for f in $SETS; do
  mkdir -p "compat/.work/ctx-$f"
  cp "compat/.work/$f.sqlite" "compat/.work/ctx-$f/app.sqlite"
  docker build -q -t "rdash-compat-$TARGET-$f" --build-arg BASE="$BASE" \
    -f compat/fixture.Dockerfile "compat/.work/ctx-$f" >/dev/null
done

status=0
for f in $SETS; do
  echo "== $f ($TARGET: $BASE)"
  tool "$TOOL" app replay "$f" --build "sh /repo/compat/servers/run.sh rdash-compat-$TARGET-$f {port}" "$@" \
    || status=1
done
exit "$status"
