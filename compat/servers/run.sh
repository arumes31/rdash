#!/bin/sh
# Server command for rust-anything (record and replay), run inside the tool container.
# Starts a fresh container of the fixture image on the rdash-compat network and forwards
# 127.0.0.1:<port> (the port rust-anything picked) to its port 80.
# Usage: sh servers/run.sh <image> <port>
set -eu
image="$1"
port="$2"
name="rdash-compat-run-$(hostname)-$$"
docker run -d --rm --name "$name" --label "rdash-compat=${RDASH_COMPAT_RUN:-1}" --network rdash-compat \
  -e PUID=1000 -e PGID=1000 -e TZ=Etc/UTC "$image" >/dev/null
# rust-anything may SIGKILL this process group, so the container is removed by a watcher in
# its own session once this shell is gone.
parent=$$
setsid sh -c "while kill -0 $parent 2>/dev/null; do sleep 1; done; docker rm -f $name >/dev/null 2>&1" \
  </dev/null >/dev/null 2>&1 &
exec socat "TCP-LISTEN:$port,bind=127.0.0.1,fork,reuseaddr" "TCP:$name:80,retry=60,interval=1"
