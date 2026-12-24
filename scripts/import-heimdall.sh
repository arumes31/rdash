#!/bin/sh
# Vendors Heimdall's compiled frontend and converts its translations to JSON.
# Usage: scripts/import-heimdall.sh <path-to-Heimdall-checkout>
# Needs Docker (php:cli) for the lang conversion. Re-run when bumping Heimdall.
set -eu
src=${1:?usage: $0 <heimdall-src>}
root=$(cd "$(dirname "$0")/.." && pwd)
pub="$root/assets/public"

rm -rf "$pub" "$root/assets/lang"
mkdir -p "$pub" "$root/assets/lang"
cp -R "$src/public/build" "$src/public/css" "$src/public/js" "$src/public/img" "$src/public/webfonts" "$pub/"
find "$pub" -name '._*' -delete
cp "$src/public/manifest.json" "$src/public/browserconfig.xml" "$src/public/robots.txt" "$pub/"
cp "$src/storage/app/searchproviders.yaml" "$root/assets/searchproviders.yaml"

MSYS_NO_PATHCONV=1 docker run --rm -v "$src/lang:/lang:ro" -v "$root/assets/lang:/out" php:cli php -r '
foreach (glob("/lang/*/app.php") as $f) {
    $code = basename(dirname($f));
    $json = json_encode(include $f, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES);
    file_put_contents("/out/$code.json", $json . "\n");
}'

# rdash's own files under assets/public (the launcher and the icons) are not Heimdall's: restore them.
git -C "$root" checkout -- assets/public/launcher assets/public/favicon.ico ':(glob)assets/public/*.png'
# The installed app is named rdash, not Heimdall.
sed -i 's|"name": "Heimdall"|"name": "rdash"|' "$pub/manifest.json"
echo "Re-apply rdash's bundle patches: itemImport updateStatus (textContent, no console.log) and" >&2
echo "live-stats polling that retries after an error (createUpdateJob catch), and the pin list" >&2
echo "reload on #sortable[data-reload-on-pin] (launcher):" >&2
echo "  see git log -- 'assets/public/build/assets/index-*.js'" >&2
