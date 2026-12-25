#!/bin/sh
# The update trial for Linux: does an installed SpiderCleaner find a newer version, download it, check its
# signature, install it and come back as the new version? The release workflow cannot show that. It proves
# that latest.json and the signatures are right, not that the app acts on them. Run this before the first
# release and before every release that touches the updater. Needs Docker, on the machine with the engine:
#
#   scripts/update-trial-linux.sh OUT
#   SKIP_BUILD=1 scripts/update-trial-linux.sh OUT     only the second half, with the packages OUT already holds
#
# What it does, all in throwaway containers:
# 1. Builds the app twice from a copy of the sources: as the version in the sources (OLD) and as the next
#    patch version (NEW). Both get a trial configuration (tauri build --config): a public key made for this
#    run only, and a feed address on the container itself (http://127.0.0.1:8787). NEW is signed with the
#    private half, which never leaves the build container and is deleted there.
# 2. In a fresh ubuntu:24.04: installs the OLD .deb with apt, serves the feed, starts the app on a virtual
#    display, waits for "Restart to update", presses it and waits for dpkg to report NEW. Then the same with
#    the OLD AppImage, whose file must become the NEW one.
#
# The trial packages cannot update from GitHub and a released app cannot update from them: the key and the
# address are their own. They hold a release build with the released identifier: start them in a container
# only, never on a computer you use. A container has no polkit, so pkexec is a stand-in that writes down what
# it was asked to run and runs it (the real prompt is for a person: docs/releasing.md).
#
# OUT gets old/, new/, feed/, build.log, trial.log and pictures. It makes the image
# spidercleaner-release-build and the volumes spidercleaner-release-target and spidercleaner-release-cargo
# like scripts/release-build-linux.sh; remove them when the disk is short.
set -eu

out=${1:?usage: update-trial-linux.sh OUT}
mkdir -p "$out"
out=$(CDPATH='' cd -- "$out" && pwd)
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
if [ -z "${SKIP_BUILD:-}" ]; then
rm -rf "$out/old" "$out/new" "$out/feed"
mkdir -p "$out/old" "$out/new" "$out/feed"

sh "$root/scripts/release-build-linux.sh" --image-only

docker rm -fv spidercleaner-update-build >/dev/null 2>&1 || true
status=0
docker run --rm --name spidercleaner-update-build \
    -e APPIMAGE_EXTRACT_AND_RUN=1 -e CARGO_TARGET_DIR=/target \
    -v spidercleaner-release-target:/target -v spidercleaner-release-cargo:/opt/cargo/registry \
    -v "$root:/src:ro" -v "$out:/out" \
    spidercleaner-release-build sh /src/scripts/update-trial-linux-build.sh || status=$?
if [ "$status" != 0 ]; then
    tail -30 "$out/build.log" >&2 || true
    exit "$status"
fi
fi

docker rm -fv spidercleaner-update-trial >/dev/null 2>&1 || true
docker run --rm --name spidercleaner-update-trial \
    -v "$root/scripts:/scripts:ro" -v "$out:/out" \
    ubuntu:24.04 sh /scripts/update-trial-linux-in-container.sh 2>&1 | tee "$out/trial.log"
grep -q '^Update trial passed' "$out/trial.log" || { echo "The update trial did not pass" >&2; exit 1; }
