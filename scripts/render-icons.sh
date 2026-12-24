#!/bin/sh
# Renders the app icons in assets/public and docs/assets/rdash-logo-static.png from the SVG masters
# docs/assets/rdash-logo.svg and rdash-icon.svg (head only, for sizes where the name is unreadable).
# Usage: scripts/render-icons.sh   (needs Docker)
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
MSYS_NO_PATHCONV=1 docker run --rm -i -v "$root:/w" -w /w alpine:3.22 sh -eu <<'IN'
apk add -q --no-cache rsvg-convert imagemagick >/dev/null
png() { # <file> <size> [background]
  src=docs/assets/rdash-logo.svg; [ "$2" -gt 76 ] || src=docs/assets/rdash-icon.svg
  if [ -n "${3:-}" ]; then # iOS paints transparency black: give it the page colour and a margin
    rsvg-convert -w $(($2 * 88 / 100)) -h $(($2 * 88 / 100)) "$src" |
      magick - -background "$3" -gravity center -extent "$2x$2" -alpha remove -strip "$1"
  else
    rsvg-convert -w "$2" -h "$2" "$src" | magick - -strip "$1"
  fi
}
cd assets/public; set -- *-icon-*x*.png favicon-*x*.png; cd ../..
for f; do
  size=${f##*x}; size=${size%.png}
  case $f in apple-*) png "assets/public/$f" "$size" '#0b1020' ;; *) png "assets/public/$f" "$size" ;; esac
done
png assets/public/apple-icon.png 192 '#0b1020'
cp assets/public/apple-icon.png assets/public/apple-icon-precomposed.png
png docs/assets/rdash-logo-static.png 256
magick assets/public/favicon-16x16.png assets/public/favicon-32x32.png assets/public/favicon.ico
IN
