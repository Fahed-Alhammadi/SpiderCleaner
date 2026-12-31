#!/bin/sh
# Installs and opens the Linux files of a release before they are published, on one system. Needs Docker.
#
#   IMAGE=ubuntu:24.04 scripts/release-files-linux.sh NEW OLD
#
# NEW holds the .deb and the AppImage about to be published, OLD the .deb of the release before. The release
# workflow runs this for each supported system (job check-linux of .github/workflows/release.yml). It is run
# by hand the same way.
#   1. scripts/release-trial-linux.sh: apt installs the .deb, the app opens, apt removes it, the AppImage opens.
#   2. In a throwaway container with dummy packages and a dummy Flatpak: OLD moves a leftover into the recovery
#      folder, NEW is installed over it, keeps the settings, restores that leftover and uninstalls a dummy
#      package, all through the window (scripts/real-linux-app-gui.sh).
# Pictures go to NEW/trial/ and to _vm/release-files/<system>/.
set -eu

new=${1:?usage: release-files-linux.sh NEW OLD}
old=${2:?usage: release-files-linux.sh NEW OLD}
new=$(CDPATH='' cd -- "$new" && pwd)
old=$(CDPATH='' cd -- "$old" && pwd)
IMAGE=${IMAGE:-ubuntu:24.04}
HERE=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
ROOT=$(CDPATH='' cd -- "$HERE/.." && pwd)
TAG=$(printf '%s' "$IMAGE" | tr -c 'a-z0-9' '-')
NAME=spidercleaner-release-files-$TAG
OUT=$ROOT/_vm/release-files/$TAG

package() {
    set -- "$1"/SpiderCleaner_*_amd64.deb
    [ "$#" = 1 ] && [ -f "$1" ] || { echo "expected one .deb in $(dirname "$1")" >&2; exit 2; }
    basename "$1"
}
new_deb=$(package "$new")
old_deb=$(package "$old")

IMAGES=$IMAGE sh "$HERE/release-trial-linux.sh" "$new"

mkdir -p "$OUT"
docker rm -fv "$NAME" >/dev/null 2>&1 || true
status=0
# /bin/true stands where in-container.sh takes a test program: here it only prepares the container.
docker run --rm --name "$NAME" -v "$ROOT":/src:ro -v "$new":/new:ro -v "$old":/old:ro -v "$OUT":/out \
    -e "OLD_DEB=/old/$old_deb" -e "NEW_DEB=/new/$new_deb" "$IMAGE" sh -euc '
        sh /src/crates/adapter-linux/tests/real/in-container.sh /bin/true
        sh /src/scripts/real-linux-app-gui.sh
    ' || status=$?
[ "$status" = 0 ] || { echo "RELEASE FILES $IMAGE: FAILED" >&2; exit 1; }
echo "RELEASE FILES $IMAGE: passed ($old_deb, then $new_deb over it)"
