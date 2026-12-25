#!/bin/sh
# Tries the Linux packages of a release on the systems SpiderCleaner supports, each in a throwaway
# container. Needs Docker. Run it on the machine that has the Docker engine (bind mounts).
#
#   scripts/release-trial-linux.sh DIR
#
# DIR holds exactly one SpiderCleaner_*_amd64.deb and one SpiderCleaner_*_amd64.AppImage. Pictures and logs
# go to DIR/trial/. For every image of IMAGES (default: ubuntu:24.04 ubuntu:26.04 debian:13) two containers
# run scripts/release-trial-linux-in-container.sh and are removed afterwards:
#   spidercleaner-trial-<image>-deb       installs the .deb with apt, checks its files, the desktop entry
#                                         and the polkit action in a running polkitd, starts the app on a
#                                         virtual display, takes a picture, removes the package again
#   spidercleaner-trial-<image>-appimage  starts the AppImage as a normal user on a system that has none
#                                         of the app's libraries installed, takes a picture
#
# IMAGES and MODES (deb, appimage) choose a part, for a second try: IMAGES=debian:13 MODES=appimage ...
#
# The app in these packages is a release build: it lists the packages of the system it runs on. That is why
# it is started only in a container. The trial presses nothing in its window.
set -eu

dir=${1:?usage: release-trial-linux.sh DIR}
dir=$(CDPATH='' cd -- "$dir" && pwd)
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
IMAGES=${IMAGES:-ubuntu:24.04 ubuntu:26.04 debian:13}
MODES=${MODES:-deb appimage}

one() {
    pattern=$1
    count=0
    found=
    for f in "$dir"/$pattern; do
        [ -f "$f" ] || continue
        count=$((count + 1))
        found=$f
    done
    [ "$count" = 1 ] || { echo "expected one $pattern in $dir, found $count" >&2; exit 2; }
    basename "$found"
}
deb=$(one 'SpiderCleaner_*_amd64.deb')
appimage=$(one 'SpiderCleaner_*_amd64.AppImage')
mkdir -p "$dir/trial"

failed=
for image in $IMAGES; do
    slug=$(printf '%s' "$image" | tr -c 'a-z0-9' '-')
    for mode in $MODES; do
        name="spidercleaner-trial-$slug-$mode"
        docker rm -fv "$name" >/dev/null 2>&1 || true
        echo "== $image, $mode"
        if docker run --rm --name "$name" \
            -v "$dir:/pkg:ro" -v "$dir/trial:/out" \
            -v "$here/release-trial-linux-in-container.sh:/trial.sh:ro" \
            -v "$here/../crates/adapter-linux/polkit/io.spidercleaner.desktop.policy:/policy:ro" \
            -e "DEB=$deb" -e "APPIMAGE=$appimage" -e "SLUG=$slug" \
            "$image" sh /trial.sh "$mode" > "$dir/trial/$slug-$mode.log" 2>&1; then
            grep '^ok\|^note' "$dir/trial/$slug-$mode.log" || true
        else
            failed="$failed $image/$mode"
            tail -15 "$dir/trial/$slug-$mode.log"
        fi
    done
done
[ -z "$failed" ] || { echo "FAILED:$failed" >&2; exit 1; }
echo "All trials passed. Pictures and logs: $dir/trial/"
