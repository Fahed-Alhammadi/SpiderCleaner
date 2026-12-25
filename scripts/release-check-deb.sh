#!/bin/sh
# Looks into a SpiderCleaner .deb without installing it. Needs dpkg-deb. Used by the release workflow and by
# hand:
#
#   scripts/release-check-deb.sh SpiderCleaner_X.Y.Z_amd64.deb X.Y.Z
#
# It fails when the package is not the one the release should carry:
#   - name, version and architecture in the control file,
#   - the program, the desktop entry, the icons and the polkit action are there, owned by root, and the
#     polkit action is byte for byte the file in crates/adapter-linux/polkit, is XML that polkitd can
#     read, and asks for an administrator's password every time,
#   - no file outside /usr, no setuid or setgid file, no install script (the package only puts files down).
set -eu

deb=${1:?usage: release-check-deb.sh FILE.deb VERSION}
version=${2:?usage: release-check-deb.sh FILE.deb VERSION}
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
policy_source=$here/../crates/adapter-linux/polkit/io.spidercleaner.desktop.policy
policy=usr/share/polkit-1/actions/io.spidercleaner.desktop.policy

fail() {
    echo "release-check-deb: $*" >&2
    exit 1
}

field() { dpkg-deb -f "$deb" "$1"; }
[ "$(field Package)" = spider-cleaner ] || fail "the package is named $(field Package), not spider-cleaner"
[ "$(field Version)" = "$version" ] || fail "the package is version $(field Version), not $version"
[ "$(field Architecture)" = amd64 ] || fail "the package is for $(field Architecture), not amd64"
case "$(field Depends)" in
    *libwebkit2gtk-4.1-0*) ;;
    *) fail "the package does not depend on libwebkit2gtk-4.1-0" ;;
esac
[ "$(field Recommends)" = pkexec ] || fail "the package recommends '$(field Recommends)', not pkexec"

# Only the list of files and their checksums. A maintainer script would run as root at install time.
for script in preinst postinst prerm postrm config triggers; do
    if dpkg-deb -I "$deb" "$script" >/dev/null 2>&1; then fail "the package has a $script script"; fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dpkg-deb --fsys-tarfile "$deb" > "$work/data.tar"
# One line per entry: permissions, owner/group, size, date, time, name.
tar -tvf "$work/data.tar" > "$work/list"

has() {
    awk -v name="$1" -v mode="$2" '
        { n = $6; sub(/^\.\//, "", n) }
        n == name { found = 1; if ($1 != mode) { print "mode " $1; bad = 1 } if ($2 != "0/0" && $2 != "root/root") { print "owner " $2; bad = 1 } }
        END { if (!found) { print "missing"; exit 1 } exit bad }
    ' "$work/list" > "$work/why" || fail "$1: $(cat "$work/why") (expected $2, owned by root)"
}
has usr/bin/spidercleaner -rwxr-xr-x
has usr/share/applications/SpiderCleaner.desktop -rw-r--r--
has "$policy" -rw-r--r--
has usr/share/icons/hicolor/32x32/apps/spidercleaner.png -rw-r--r--
has usr/share/icons/hicolor/128x128/apps/spidercleaner.png -rw-r--r--

outside=$(awk '{ n = $6; sub(/^\.\//, "", n) } n != "" && n != "usr" && n !~ /^usr\// { print n }' "$work/list")
[ -z "$outside" ] || fail "files outside /usr: $outside"
# polkit reads rules from /usr/share/polkit-1/rules.d too. A rule can answer yes without a password
# (the real tests use one, in a container only). The package may hold the one action and nothing else.
polkit_extra=$(awk -v policy="$policy" '
    { n = $6; sub(/^\.\//, "", n); sub(/\/$/, "", n) }
    n ~ /^usr\/share\/polkit-1\// && n != "usr/share/polkit-1/actions" && n != policy { print n }
' "$work/list")
[ -z "$polkit_extra" ] || fail "more for polkit than the one action: $polkit_extra"
special=$(awk '$1 ~ /[sStT]/ || $1 ~ /^[^-d]/ { print $1, $6 }' "$work/list")
[ -z "$special" ] || fail "setuid, setgid, sticky, link or device entries: $special"

tar -xOf "$work/data.tar" "$policy" > "$work/policy" 2>/dev/null \
    || tar -xOf "$work/data.tar" "./$policy" > "$work/policy"
cmp -s "$work/policy" "$policy_source" || fail "the polkit action in the package differs from $policy_source"
# polkitd reads the file with an XML parser and drops the whole file at the first error, without telling
# the person. (Seen 2026-12-25: two hyphens inside the comment were enough.)
if command -v xmllint >/dev/null 2>&1; then
    xmllint --noout "$work/policy" 2> "$work/xml" || fail "the polkit action is not well-formed XML: $(head -1 "$work/xml")"
elif command -v python3 >/dev/null 2>&1; then
    python3 -I -c 'import sys, xml.dom.minidom; xml.dom.minidom.parse(sys.argv[1])' "$work/policy" 2> "$work/xml" \
        || fail "the polkit action is not well-formed XML: $(tail -1 "$work/xml")"
else
    fail "neither xmllint nor python3 is here to check the polkit action"
fi
# The action must never ask for less than the system's own rule for pkexec does.
# (The lines with a rule, not the comment, which names what is never used.)
if grep -E '<allow_[a-z]+>' "$work/policy" | grep -qv '>auth_admin</allow_'; then
    fail "the polkit action asks for less than an administrator's password every time"
fi
[ "$(grep -c '<allow_[a-z]*>auth_admin</allow_' "$work/policy")" = 3 ] || fail "the polkit action does not say auth_admin three times"

tar -xOf "$work/data.tar" usr/share/applications/SpiderCleaner.desktop > "$work/desktop" 2>/dev/null \
    || tar -xOf "$work/data.tar" ./usr/share/applications/SpiderCleaner.desktop > "$work/desktop"
for line in 'Type=Application' 'Name=SpiderCleaner' 'Exec=spidercleaner' 'Icon=spidercleaner' 'Terminal=false' 'Categories=Utility;'; do
    grep -qxF "$line" "$work/desktop" || fail "the desktop entry has no line '$line'"
done
if command -v desktop-file-validate >/dev/null 2>&1; then
    cp "$work/desktop" "$work/SpiderCleaner.desktop"
    desktop-file-validate "$work/SpiderCleaner.desktop" || fail "desktop-file-validate refused the desktop entry"
fi

echo "release-check-deb: $(basename "$deb") is in order ($(wc -l < "$work/list" | tr -d ' ') entries)"
