#!/usr/bin/env bash
# Installs and opens the Mac files of a release before they are published. For a hosted runner only: the app
# has the released identifier and would open the real data of whoever uses the computer.
#
#   scripts/release-files-macos.sh NEW OLD VERSION signed|unsigned
#
# NEW holds the .dmg and the .app.tar.gz about to be published, OLD the .dmg of the release before. The release
# workflow runs this (job check-macos of .github/workflows/release.yml); "unsigned" is for a dry run, whose app
# has no Developer ID. The version before is installed from its dmg and opened with settings that are not the
# defaults. Then the new one takes its place and is opened: its window must come and stay, and settings and
# data must be as they were. A second start must not make a second copy. The app of the .app.tar.gz, which
# the updater installs, must be the same as the one in the dmg.
# The window is only looked at. Nothing is pressed in it.
set -euo pipefail

[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] \
  || { echo "for a hosted runner only: this installs the real SpiderCleaner" >&2; exit 64; }
new="${1:?NEW}" old="${2:?OLD}" version="${3:?VERSION}" signed="${4:?signed or unsigned}"
app=/Applications/SpiderCleaner.app
config="$HOME/Library/Application Support/io.spidercleaner.desktop"
work="$(mktemp -d)"
out="${RUNNER_TEMP:?}/pictures"
mkdir -p "$out"
fail() { echo "::error::$*" >&2; exit 1; }
[ ! -e "$app" ] && [ ! -e "$config" ] || fail "SpiderCleaner is already on this computer"

one() { # FOLDER PATTERN: the one file that fits
  local found
  # shellcheck disable=SC2206 # the pattern must be filled in
  found=("$1"/$2)
  if [ "${#found[@]}" != 1 ] || [ ! -f "${found[0]}" ]; then fail "expected one $2 in $1"; fi
  printf '%s\n' "${found[0]}"
}

# The list of windows needs no permission as long as nobody asks for their titles.
cat > "$work/window.swift" <<'SWIFT'
import CoreGraphics
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
let mine = all.first { w in
    let b = w[kCGWindowBounds as String] as? [String: Double] ?? [:]
    return w[kCGWindowOwnerName as String] as? String == "SpiderCleaner" && w[kCGWindowLayer as String] as? Int == 0 && (b["Width"] ?? 0) >= 880
}
print(mine.flatMap { $0[kCGWindowNumber as String] as? Int } ?? 0)
SWIFT
swiftc -o "$work/window" "$work/window.swift"

install() { # FOLDER: the app from the dmg, as a person drags it
  local dmg mount
  dmg="$(one "$1" 'SpiderCleaner_*_universal.dmg')"
  mount="$work/mount"
  mkdir -p "$mount"
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" "$dmg"
  [ "$(readlink "$mount/Applications")" = /Applications ] || fail "$dmg has no link to the Applications folder"
  rm -rf "$app"
  ditto "$mount/SpiderCleaner.app" "$app"
  hdiutil detach -quiet "$mount" || { sleep 5; hdiutil detach -quiet -force "$mount"; }
}
gatekeeper() { # As a download: Gatekeeper must accept it.
  xattr -w com.apple.quarantine "0083;00000000;check;" "$app"
  spctl --assess --type execute --verbose=2 "$app"
  xcrun stapler validate -q "$app"
  xattr -d com.apple.quarantine "$app"
}
shown() { /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist"; }
copies() { pgrep -x spidercleaner | wc -l | tr -d ' '; }
opens() { # NAME: starts the app; its window must come within a minute and stay
  local id=0
  open "$app"
  for _ in $(seq 30); do
    sleep 2
    id="$("$work/window")"
    [ "$id" = 0 ] || break
  done
  [ "$id" != 0 ] || fail "$1 has no window ($(copies) running)"
  for _ in 1 2 3 4 5; do
    sleep 3
    [ "$("$work/window")" != 0 ] && [ "$(copies)" = 1 ] || fail "$1 did not stay open ($(copies) running)"
  done
  # A picture of the whole screen, for a person to look at. It decides nothing.
  screencapture -x "$out/$1.png" || echo "note: no picture"
  echo "ok: $1 ($(shown)) opened a window and stayed"
}
ends() {
  pkill -x spidercleaner || true
  for _ in $(seq 20); do [ "$(copies)" = 0 ] && return 0; sleep 1; done
  fail "the app did not end"
}

install "$old"
before="$(shown)"
mkdir -p "$config"
printf '{"v":1,"automaticUpdates":false,"appearance":"dark"}\n' > "$config/settings.json"
cp "$config/settings.json" "$work/settings.json"
opens old
ends
(cd "$config" && find . -type f | sort) > "$work/files-before.txt"
echo "note: the version before made: $(tr '\n' ' ' < "$work/files-before.txt")"
[ -d "$config/data" ] || fail "the version before made no data folder"

install "$new"
[ "$(shown)" = "$version" ] || fail "installed $(shown), expected $version"
if [ "$signed" = signed ]; then gatekeeper; else echo "note: a dry run, not signed: Gatekeeper is not asked"; fi
opens new
cmp "$config/settings.json" "$work/settings.json" || fail "the update changed the settings"
# Open files of the database come and go with the app; everything else must still be there.
while IFS= read -r file; do
  case "$file" in *-wal | *-shm | *.lock) continue ;; esac
  [ -e "$config/$file" ] || fail "the update took $file away"
done < "$work/files-before.txt"
echo "ok: $version keeps the settings and the data of $before"
open "$app"
sleep 5
[ "$(copies)" = 1 ] || fail "a second start made a second copy"
echo "ok: a second start makes no second copy"
ends

# What the updater installs is the app of the dmg.
mkdir "$work/tar"
tar -xzf "$(one "$new" 'SpiderCleaner_*_universal.app.tar.gz')" -C "$work/tar"
diff -r "$app" "$work/tar/SpiderCleaner.app" || fail "the .app.tar.gz holds another app than the dmg"
[ "$signed" != signed ] || codesign --verify --deep --strict "$work/tar/SpiderCleaner.app"
echo "ok: the .app.tar.gz holds the same app as the dmg"
echo "RELEASE FILES macOS: passed ($before, then $version over it)"
