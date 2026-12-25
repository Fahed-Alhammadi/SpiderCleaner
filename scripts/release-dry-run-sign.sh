#!/bin/sh
# Signs trial packages with a THROWAWAY key and checks the update list, as the release workflow's dry run does.
# Needs Node.js and the Tauri CLI (desktop/node_modules, after `npm ci --ignore-scripts` in desktop/).
#
#   scripts/release-dry-run-sign.sh DIR X.Y.Z
#
# DIR holds the four packages of version X.Y.Z:
#   SpiderCleaner_X.Y.Z_x64-setup.exe  SpiderCleaner_X.Y.Z_amd64.AppImage
#   SpiderCleaner_X.Y.Z_amd64.deb      SpiderCleaner_X.Y.Z_universal.app.tar.gz
# It writes DIR/latest.json, checks it with scripts/verify-update.mjs against the throwaway public key, then
# changes one byte of a copy of one package and sees the check refuse it. The key is made in a temporary
# folder and deleted at the end, also after a failure. The .sig files are deleted too.
#
# This never reads the project's update key. Packages signed here are refused by every installed app.
set -eu

dir=${1:?usage: release-dry-run-sign.sh DIR X.Y.Z}
version=${2:?usage: release-dry-run-sign.sh DIR X.Y.Z}
dir=$(CDPATH='' cd -- "$dir" && pwd)
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
tauri=$root/desktop/node_modules/.bin/tauri
[ -x "$tauri" ] || { echo "no Tauri CLI: run 'npm ci --ignore-scripts' in desktop/ first" >&2; exit 2; }

work=$(mktemp -d)
cleanup() {
    rm -rf "$work"
    rm -f "$dir"/*.sig
}
trap cleanup EXIT
key=$work/throwaway.key

"$tauri" signer generate --ci --password "" --write-keys "$key" >/dev/null
PUB=$(cat "$key.pub") node -e \
    'process.stdout.write(JSON.stringify({ plugins: { updater: { pubkey: process.env.PUB.trim() } } }))' \
    > "$work/pubkey.conf.json"

count=0
for f in "$dir"/*.exe "$dir"/*.AppImage "$dir"/*.deb "$dir"/*.app.tar.gz; do
    [ -f "$f" ] || continue
    "$tauri" signer sign --private-key-path "$key" --password "" --app-version "$version" "$f" >/dev/null
    [ -s "$f.sig" ] || { echo "no signature for $f" >&2; exit 1; }
    count=$((count + 1))
    echo "signed $(basename "$f")"
done
[ "$count" = 4 ] || { echo "expected 4 packages in $dir, found $count" >&2; exit 1; }
rm -f "$key"

node "$root/scripts/latest-json.mjs" --dir "$dir" --version "$version" \
    --changelog "$root/CHANGELOG.md" --out "$dir/latest.json"
node "$root/scripts/verify-update.mjs" --dir "$dir" --latest "$dir/latest.json" --version "$version" \
    --config "$work/pubkey.conf.json"

# The other direction: the project's real public key did not sign these, so the check must refuse all of them.
if node "$root/scripts/verify-update.mjs" --dir "$dir" --latest "$dir/latest.json" --version "$version" \
    >"$work/real.txt" 2>&1; then
    echo "the check accepted packages that the key in the app did not sign" >&2
    exit 1
fi
echo "refused with the key that is in the app, as it must: $(grep -c 'another key' "$work/real.txt") keys"

# A package changed after signing must be refused.
mkdir "$work/changed"
cp "$dir"/SpiderCleaner_* "$dir/latest.json" "$work/changed/"
rm -f "$work/changed"/*.sig
printf 'x' >> "$work/changed/SpiderCleaner_${version}_amd64.deb"
if node "$root/scripts/verify-update.mjs" --dir "$work/changed" --latest "$work/changed/latest.json" \
    --version "$version" --config "$work/pubkey.conf.json" >"$work/changed.txt" 2>&1; then
    echo "the check accepted a changed package" >&2
    exit 1
fi
grep -q 'linux-x86_64-deb: .*does not fit the file' "$work/changed.txt" \
    || { cat "$work/changed.txt" >&2; echo "the changed package was refused for another reason" >&2; exit 1; }
echo "refused a package that was changed after signing, as it must"
echo "Dry run passed: $dir/latest.json (signed with a throwaway key, of no use for a release)"
