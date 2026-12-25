#!/bin/sh
# Builds the Linux packages of SpiderCleaner as the release workflow does, in a container. Needs Docker. Run it
# on the machine that has the Docker engine (bind mounts), from a copy of the sources:
#
#   scripts/release-build-linux.sh OUT
#   scripts/release-build-linux.sh --image-only     only makes the image with the build tools
#
# OUT gets SpiderCleaner_<version>_amd64.deb, SpiderCleaner_<version>_amd64.AppImage and build.log.
# The base is ubuntu:24.04, the oldest system the app supports, like the runner of the release (ubuntu-24.04):
# a package runs on the system it was built on and on newer ones.
#
# It makes and keeps: the image spidercleaner-release-build (the build tools) and the volumes
# spidercleaner-release-target and spidercleaner-release-cargo (the build cache). Remove them when the disk
# is short:  docker volume rm spidercleaner-release-target spidercleaner-release-cargo
#            docker image rm spidercleaner-release-build
# The container spidercleaner-release-build is removed at the end.
#
# The packages hold a release build with the released identifier. Start them in a container only
# (scripts/release-trial-linux.sh), never on a computer you use.
set -eu

out=${1:?usage: release-build-linux.sh OUT | --image-only}
if [ "$out" != --image-only ]; then
    mkdir -p "$out"
    out=$(CDPATH='' cd -- "$out" && pwd)
fi
root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
rust=$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$root/rust-toolchain.toml")
[ -n "$rust" ] || { echo "no channel in rust-toolchain.toml" >&2; exit 2; }
# The newest Node.js 26 at the time of writing (nodejs.org/dist/index.json, 2026-12-25). The release workflow
# takes the newest 26.x by itself.
node=${NODE_VERSION:-26.15.1}

docker build -q -t spidercleaner-release-build --build-arg "RUST=$rust" --build-arg "NODE=$node" - <<'DOCKERFILE'
FROM ubuntu:24.04
ARG RUST
ARG NODE
ENV DEBIAN_FRONTEND=noninteractive RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo \
    PATH=/opt/cargo/bin:/opt/node/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates build-essential curl wget file \
    xz-utils libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf \
    xdg-utils desktop-file-utils && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$RUST" \
    && curl -sSfL "https://nodejs.org/dist/v$NODE/node-v$NODE-linux-x64.tar.xz" | tar -xJ -C /opt \
    && mv "/opt/node-v$NODE-linux-x64" /opt/node
DOCKERFILE
[ "$out" != --image-only ] || exit 0

docker rm -fv spidercleaner-release-build >/dev/null 2>&1 || true
# The sources are mounted read-only and copied inside, so nothing of the build lands in them.
# APPIMAGE_EXTRACT_AND_RUN: a container has no FUSE, and the AppImage tools are AppImages themselves.
status=0
docker run --rm --name spidercleaner-release-build \
    -e APPIMAGE_EXTRACT_AND_RUN=1 -e CARGO_TARGET_DIR=/target \
    -v spidercleaner-release-target:/target -v spidercleaner-release-cargo:/opt/cargo/registry \
    -v "$root:/src:ro" -v "$out:/out" \
    spidercleaner-release-build sh -c '
        set -eu
        mkdir /work
        tar -C /src --exclude ./target --exclude node_modules --exclude ./_vm --exclude ./.git -cf - . | tar -C /work -xf -
        cd /work/desktop
        rm -rf /target/release/bundle
        { npm ci && npm run tauri -- build --ci --bundles appimage,deb; } > /out/build.log 2>&1
        cp /target/release/bundle/deb/*.deb /target/release/bundle/appimage/*.AppImage /out/
        chown -R "$(stat -c %u:%g /out)" /out
    ' || status=$?
if [ "$status" != 0 ]; then
    tail -30 "$out/build.log" >&2 || true
    exit "$status"
fi
ls -l "$out"
