#!/bin/sh
# Runs inside the build container of scripts/update-trial-linux.sh. Builds the trial packages of two
# versions and the feed for the newer one. See that script for what this is for.
set -eu

mkdir /work
tar -C /src --exclude ./target --exclude node_modules --exclude ./_vm --exclude ./.git -cf - . | tar -C /work -xf -
cd /work/desktop
{
    npm ci
    tauri=/work/desktop/node_modules/.bin/tauri

    # A key for this run only. The private half stays in this container and is removed below.
    keys=$(mktemp -d)
    "$tauri" signer generate --ci --password "" --write-keys "$keys/trial.key" >/dev/null
    PUB=$(cat "$keys/trial.key.pub") node -e '
        process.stdout.write(JSON.stringify({ plugins: { updater: {
            pubkey: process.env.PUB.trim(),
            endpoints: ["http://127.0.0.1:8787/latest.json"],
            dangerousInsecureTransportProtocol: true,
        } } }))' > "$keys/trial.conf.json"

    old=$(node /work/scripts/release-version.mjs)
    new=$(node -e 'const [a, b, c] = process.argv[1].split("-")[0].split(".").map(Number); console.log([a, b, c + 1].join("."))' "$old")
    echo "trial: $old -> $new"

    build() {
        rm -rf /target/release/bundle
        npm run tauri -- build --ci --bundles appimage,deb --config "$keys/trial.conf.json"
        cp /target/release/bundle/deb/*.deb /target/release/bundle/appimage/*.AppImage "$1/"
    }
    build /out/old

    # The same sources as the next patch version: the three places a version is written, and the lock file.
    sed -i "s/^version = \"$old\"\$/version = \"$new\"/" /work/Cargo.toml
    node -e '
        const fs = require("fs");
        for (const file of ["package.json", "package-lock.json"]) {
            const json = JSON.parse(fs.readFileSync(file, "utf8"));
            json.version = process.argv[1];
            if (json.packages?.[""]) json.packages[""].version = process.argv[1];
            fs.writeFileSync(file, JSON.stringify(json, null, 2) + "\n");
        }' "$new"
    printf '\n## %s (trial)\n\n**A trial version for the update test.** It is never released.\n' "$new" >> /work/CHANGELOG.md
    (cd /work && cargo update --workspace --offline)
    [ "$(node /work/scripts/release-version.mjs)" = "$new" ]
    build /out/new

    # Signed for the updater, bound to the version, as the release workflow does.
    for f in /out/new/*.deb /out/new/*.AppImage; do
        "$tauri" signer sign --private-key-path "$keys/trial.key" --password "" --app-version "$new" "$f" >/dev/null
        [ -s "$f.sig" ]
    done
    cp /out/new/*.deb /out/new/*.AppImage /out/feed/
    NEW=$new node -e '
        const fs = require("fs");
        const dir = "/out/new";
        const one = (end) => fs.readdirSync(dir).find((f) => f.endsWith(end));
        const entry = (file) => ({
            signature: fs.readFileSync(dir + "/" + file + ".sig", "utf8").trim(),
            url: "http://127.0.0.1:8787/" + file,
        });
        const deb = one(".deb"), appimage = one(".AppImage");
        fs.writeFileSync("/out/feed/latest.json", JSON.stringify({
            version: process.env.NEW,
            notes: "A trial version for the update test.",
            pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
            platforms: {
                "linux-x86_64": entry(appimage),
                "linux-x86_64-appimage": entry(appimage),
                "linux-x86_64-deb": entry(deb),
            },
        }, null, 2) + "\n");'
    rm -rf "$keys" /out/new/*.sig
    printf '%s\n' "$old" > /out/old/VERSION
    printf '%s\n' "$new" > /out/new/VERSION
} > /out/build.log 2>&1
chown -R "$(stat -c %u:%g /out)" /out
