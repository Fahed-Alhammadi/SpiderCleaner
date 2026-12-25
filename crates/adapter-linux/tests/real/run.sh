#!/bin/sh
# Runs the real tests of the Linux adapter in throwaway containers. Needs Docker.
#
#   tests/real/run.sh [image ...]        default: ubuntu:26.04 ubuntu:24.04 debian:13
#
# It builds the release test binary in a container of the oldest system (so it runs on all
# three), then starts one container per image, named spidercleaner-real-<image>, runs
# in-container.sh in it and removes it with its volumes. Nothing is installed on the host.
#
# In each container the test runs twice: first with a stand-in for pkexec (it can play another
# package tool that gets in while the prompt is open), then with the real pkexec, a real polkitd
# and the action file of SpiderCleaner (crates/adapter-linux/polkit). pkexec is setuid, so the
# containers must not be started with no-new-privileges (Docker's default is fine).
#
# BUILD_IMAGE: the image to build in (default ubuntu:24.04, with rustup installed on the fly).
# CARGO_CACHE and TARGET_CACHE: Docker volumes for the registry and the build folder.
# PREBUILT: the path of a test binary built before (cargo test --release -p
#   spidercleaner-adapter-linux --test real_linux --no-run). Then nothing is built here.
set -eu

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../../../.." && pwd)
[ $# -gt 0 ] || set -- ubuntu:26.04 ubuntu:24.04 debian:13
BUILD_IMAGE=${BUILD_IMAGE:-ubuntu:24.04}
CARGO_CACHE=${CARGO_CACHE:-spidercleaner-cargo-cache}
TARGET_CACHE=${TARGET_CACHE:-spidercleaner-real-target}
OUT="$ROOT/_vm/real-linux"
mkdir -p "$OUT"

if [ -n "${PREBUILT:-}" ]; then
    cp "$PREBUILT" "$OUT/real_linux"
else
docker run --rm --name spidercleaner-real-build \
    -v "$ROOT":/work -v "$CARGO_CACHE":/cargo/registry -v "$TARGET_CACHE":/target \
    -v "$OUT":/out -w /work \
    -e CARGO_HOME=/cargo -e RUSTUP_HOME=/target/rustup -e CARGO_TARGET_DIR=/target \
    "$BUILD_IMAGE" sh -euc '
        export DEBIAN_FRONTEND=noninteractive PATH=/cargo/bin:$PATH
        apt-get update -qq >/dev/null
        apt-get install -y -qq --no-install-recommends ca-certificates curl gcc libc6-dev >/dev/null
        if ! command -v cargo >/dev/null; then
            curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none >/dev/null
        fi
        cargo test --release -p spidercleaner-adapter-linux --test real_linux --no-run --message-format=json \
            | sed -n "s/.*\"executable\":\"\([^\"]*real_linux[^\"]*\)\".*/\1/p" | tail -1 > /tmp/binary
        test -s /tmp/binary
        cp "$(cat /tmp/binary)" /out/real_linux
    '
fi

status=0
for image in "$@"; do
    name=spidercleaner-real-$(printf '%s' "$image" | tr -c 'a-z0-9' '-')
    docker rm -fv "$name" >/dev/null 2>&1 || true
    if docker run --name "$name" \
        -v "$HERE/in-container.sh":/in-container.sh:ro -v "$OUT/real_linux":/real_linux:ro \
        -v "$HERE/../../polkit/io.spidercleaner.desktop.policy":/policy:ro \
        -e SPIDERCLEANER_REAL_EXTRAS=1 \
        "$image" sh /in-container.sh /real_linux; then
        echo "REAL-TESTS $image: passed"
    else
        echo "REAL-TESTS $image: FAILED"
        status=1
    fi
    docker rm -fv "$name" >/dev/null
done
exit $status
