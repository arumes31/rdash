#!/bin/sh
# Runs inside the tool container, in /repo/compat.
#   build.sh capture  - from .work/fresh.sqlite (a fresh Heimdall DB): write heimdall-schema.sql,
#                       heimdall-seed.sql, fixture/open.sql and fixture/locked.sql
#   build.sh dbs      - from fixture/open.sql and fixture/locked.sql: write .work/{open,locked}.sqlite
set -eu
cd /repo/compat
mkdir -p .work

case "${1:-}" in
capture)
  sqlite3 .work/fresh.sqlite .schema > heimdall-schema.sql
  {
    echo "-- Rows a fresh ${HEIMDALL_VERSION:-Heimdall} install seeds into /config/www/app.sqlite."
    echo "-- Captured by scripts/compat-record.sh; created_at/updated_at are from the capture run."
    for t in migrations setting_groups settings items users sqlite_sequence; do
      echo
      echo "-- $t"
      sqlite3 .work/fresh.sqlite ".mode insert $t" "SELECT * FROM $t ORDER BY rowid"
    done
  } > heimdall-seed.sql
  rm -f .work/open.sqlite .work/locked.sqlite
  cp .work/fresh.sqlite .work/open.sqlite
  sqlite3 .work/open.sqlite < fixture/items.sql
  cp .work/open.sqlite .work/locked.sqlite
  sqlite3 .work/locked.sqlite < fixture/lock.sql
  sqlite3 .work/open.sqlite .dump > fixture/open.sql
  sqlite3 .work/locked.sqlite .dump > fixture/locked.sql
  ;;
dbs)
  for f in open locked; do
    rm -f ".work/$f.sqlite"
    sqlite3 ".work/$f.sqlite" < "fixture/$f.sql"
  done
  ;;
*)
  echo "usage: build.sh capture|dbs" >&2
  exit 2
  ;;
esac
