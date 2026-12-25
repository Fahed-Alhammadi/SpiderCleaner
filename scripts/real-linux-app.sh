#!/bin/sh
# Runs the app layer of SpiderCleaner against a real Linux, in a throwaway container. Needs Docker.
#
#   scripts/real-linux-app.sh
#
# What it does, all inside one container that is removed afterwards:
#   1. Installs what Tauri needs, Rust (the version of rust-toolchain.toml) and Node.js.
#   2. Builds the web UI and a RELEASE build of the app's tests, with the released identifier.
#      Such a build passes the safety gate. That is why it is built in the container and never
#      copied out of it.
#   3. Makes the container a test machine (crates/adapter-linux/tests/real/in-container.sh: dummy
#      packages, a dummy Flatpak, a stand-in for pkexec) and runs the tests of
#      desktop/src-tauri/src/system_mode/tests.rs there, as a normal user. They uninstall a dummy
#      package and a dummy Flatpak through the app layer, as the window would.
#   4. With GUI=1: builds the app itself, starts it on a virtual display, uninstalls one more
#      dummy package by clicking through its window and the native confirmation, and saves
#      pictures to _vm/real-linux-app/. See scripts/real-linux-app-gui.sh.
#
# Nothing is installed on the host and nothing of the host is listed or changed.
#
# IMAGE         the system to test on. Default ubuntu:24.04. Also ubuntu:26.04 and debian:13.
# CARGO_CACHE   Docker volume for the crates. TARGET_CACHE: Docker volume for the build.
# KEEP=1        leaves the container running afterwards (name below), for a look by hand.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
IMAGE=${IMAGE:-ubuntu:24.04}
TAG=$(printf '%s' "$IMAGE" | tr -c 'a-z0-9' '-')
NAME=spidercleaner-real-app-$TAG
CARGO_CACHE=${CARGO_CACHE:-spidercleaner-cargo-cache}
TARGET_CACHE=${TARGET_CACHE:-spidercleaner-real-app-target-$TAG}
OUT="$ROOT/_vm/real-linux-app"
mkdir -p "$OUT"

docker rm -fv "$NAME" >/dev/null 2>&1 || true
docker run -d --name "$NAME" \
    -v "$ROOT":/src:ro -v "$CARGO_CACHE":/cargo/registry -v "$TARGET_CACHE":/target -v "$OUT":/out \
    -e CARGO_HOME=/cargo -e RUSTUP_HOME=/target/rustup -e CARGO_TARGET_DIR=/target \
    -e GUI="${GUI:-0}" \
    "$IMAGE" sleep 7200 >/dev/null

status=0
docker exec "$NAME" sh -euc '
    export DEBIAN_FRONTEND=noninteractive PATH=/cargo/bin:/opt/node/bin:$PATH
    apt-get update -qq >/dev/null
    apt-get install -y -qq --no-install-recommends ca-certificates curl xz-utils file pkg-config build-essential \
        libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev >/dev/null
    if ! command -v cargo >/dev/null; then
        curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none >/dev/null
    fi
    # Node.js 26, the line CI uses: the newest release of that line, checked against its list of sums.
    if ! [ -x /opt/node/bin/node ]; then
        base=https://nodejs.org/dist/latest-v26.x
        curl -sSfL -o /tmp/SHASUMS256.txt "$base/SHASUMS256.txt"
        file=$(sed -n "s/.*  \(node-v26[0-9.]*-linux-x64\.tar\.xz\)$/\1/p" /tmp/SHASUMS256.txt)
        curl -sSfL -o "/tmp/$file" "$base/$file"
        (cd /tmp && grep "  $file\$" SHASUMS256.txt | sha256sum --check >/dev/null)
        mkdir -p /opt/node && tar -xJf "/tmp/$file" -C /opt/node --strip-components=1
    fi
    # The source is mounted read-only. The build works on a copy.
    mkdir -p /work && cd /src
    tar --exclude ./_vm --exclude ./target --exclude node_modules --exclude ./.git --exclude ./desktop/dist -cf - . | tar -xf - -C /work
    cd /work/desktop && npm ci --no-audit --no-fund >/dev/null && npm run build >/dev/null
    cd /work
    cargo test --release --locked -p spidercleaner --lib --no-run --message-format=json \
        | sed -n "s/.*\"executable\":\"\([^\"]*\)\".*/\1/p" | tail -1 > /tmp/test-binary
    test -s /tmp/test-binary
    echo "BUILT: $(cat /tmp/test-binary)"
' || status=1

if [ "$status" = 0 ]; then
    docker exec "$NAME" sh -euc '
        sh /src/crates/adapter-linux/tests/real/in-container.sh "$(cat /tmp/test-binary)" system_mode
    ' || status=1
fi

if [ "$status" = 0 ] && [ "${GUI:-0}" = 1 ]; then
    docker exec "$NAME" sh /src/scripts/real-linux-app-gui.sh || status=1
fi

if [ "$status" = 0 ]; then
    echo "REAL-APP $IMAGE: passed"
else
    echo "REAL-APP $IMAGE: FAILED"
fi
if [ "${KEEP:-0}" = 1 ]; then
    echo "The container $NAME is left running. Remove it with: docker rm -fv $NAME"
else
    docker rm -fv "$NAME" >/dev/null
fi
exit $status
