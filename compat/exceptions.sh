#!/bin/sh
# Deliberate exceptions, applied once to freshly recorded cases (compat/README.md, "What is
# compared"). Usage: sh exceptions.sh <set>   (run in compat/)
#  - Set-Cookie: allowed, not compared (Laravel's session cookies; rdash has its own, ADR-005).
#  - Strict-Transport-Security (linuxserver's nginx) and Access-Control-Allow-Origin (Laravel's
#    CORS default on api/*): allowed, not compared; rdash sends neither.
#  - X-Frame-Options, Content-Security-Policy, X-Content-Type-Options and Referrer-Policy: rdash
#    adds them to every response (Heimdall sent none); allowed, not compared.
#  - /health: rdash reports item and user counts only to loopback callers, so everything after
#    the status is `[..]` (matches Heimdall's counts and rdash's bare `{"status":"ok"}`).
#  - Absolute URLs built from the request's Host (`http://127.0.0.1:<port>`): the host part
#    becomes `[..]`, so rdash's relative URLs match too.
set -eu
for t in "$1"/rust/app-cases/http/*.toml; do
  grep -q '^optional_headers = \[\]$' "$t" || { echo "unexpected optional_headers in $t" >&2; exit 1; }
  opt='"set-cookie", "x-frame-options", "content-security-policy", "x-content-type-options", "referrer-policy"'
  for h in strict-transport-security access-control-allow-origin; do
    if grep -q "^$h = " "$t"; then opt="$opt, \"$h\""; fi
  done
  sed -i -e '/^set-cookie = /d' -e '/^strict-transport-security = /d' \
    -e '/^access-control-allow-origin = /d' \
    -e "s/^optional_headers = \[\]$/optional_headers = [$opt]/" \
    -e 's|http://127\.0\.0\.1:\[\.\.\]|[..]|g' "$t"
  b="${t%.toml}.body"
  if [ -f "$b" ]; then
    sed -i -e 's|http://127\.0\.0\.1:\[\.\.\]|[..]|g' \
      -e 's|http:\\/\\/127\.0\.0\.1:\[\.\.\]|[..]|g' "$b"
  fi
done
sed -i 's/^{"status":"ok",.*}$/{"status":"ok"[..]}/' "$1"/rust/app-cases/http/health.body
