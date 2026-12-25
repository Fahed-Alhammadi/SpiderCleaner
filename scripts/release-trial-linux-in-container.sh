#!/bin/sh
# Runs INSIDE a throwaway container of scripts/release-trial-linux.sh, as root. Never run it on a computer
# you use: it installs and removes packages.
#
#   sh /trial.sh deb|appimage
#
# /pkg holds the packages ($DEB, $APPIMAGE), /policy is the polkit action from the sources, /out takes
# the pictures. Every check that passed prints a line that starts with "ok".
set -eu

[ -f /.dockerenv ] || { echo "not a container: refusing" >&2; exit 2; }
mode=${1:?deb or appimage}
export DEBIAN_FRONTEND=noninteractive LC_ALL=C.UTF-8
policy=/usr/share/polkit-1/actions/io.spidercleaner.desktop.policy

fail() {
    echo "FAILED: $*" >&2
    exit 1
}

# shellcheck disable=SC1091 # a file of the system under test
. /etc/os-release
echo "note: $PRETTY_NAME, glibc $(ldd --version | head -1 | awk '{ print $NF }')"
apt-get update -qq

# Starts the given command as the normal user "tester" on a virtual display, waits for the app's window
# (1120 wide, as tauri.conf.json sets it), takes a picture and stops the app again.
window_and_picture() {
    picture=$1
    shift
    apt-get install -y -qq --no-install-recommends xvfb xdotool imagemagick x11-utils fonts-dejavu-core \
        dbus-x11 libgl1-mesa-dri >/dev/null
    id tester >/dev/null 2>&1 || useradd -m -s /bin/sh tester
    Xvfb :99 -screen 0 1280x900x24 -ac >/tmp/xvfb.log 2>&1 &
    xvfb=$!
    sleep 2
    {
        echo '#!/bin/sh'
        # shellcheck disable=SC2016 # $HOME is for the shell of the test user, not for this one
        echo 'cd "$HOME"'
        # Software drawing: the container has no graphics card.
        echo 'export DISPLAY=:99 LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1'
        echo "exec dbus-run-session -- $* >/tmp/app.log 2>&1"
    } > /tmp/run-app.sh
    chmod 0755 /tmp/run-app.sh
    su tester -c /tmp/run-app.sh &
    export DISPLAY=:99
    main=""
    for _ in $(seq 1 90); do
        for id in $(xdotool search --name '^SpiderCleaner$' 2>/dev/null || true); do
            if xwininfo -id "$id" | grep -q 'Width: 1120'; then main=$id; fi
        done
        [ -n "$main" ] && break
        sleep 1
    done
    if [ -z "$main" ]; then
        tail -20 /tmp/app.log >&2 || true
        kill "$xvfb" 2>/dev/null || true
        fail "the window did not open"
    fi
    # Time for the web view to draw the list.
    sleep 10
    import -window "$main" "/out/$picture"
    alive=no
    if pgrep -u tester -f spidercleaner >/dev/null; then alive=yes; fi
    pkill -u tester -f spidercleaner 2>/dev/null || true
    sleep 1
    kill "$xvfb" 2>/dev/null || true
    [ "$alive" = yes ] || fail "the app ended by itself: $(tail -5 /tmp/app.log)"
    # A window that stayed empty gives a picture of one colour.
    colours=$(identify -format '%k' "/out/$picture")
    [ "$colours" -gt 50 ] || fail "the picture has only $colours colours: the window is empty"
    echo "ok: the window opened and drew ($colours colours), picture $picture"
}

case "$mode" in
deb)
    # As a person would: apt resolves what the package depends on and recommends.
    apt-get install -y -qq "/pkg/$DEB" >/tmp/install.log 2>&1 || { tail -20 /tmp/install.log >&2; fail "apt could not install $DEB"; }
    [ "$(dpkg-query -W -f '${db:Status-Abbrev}' spider-cleaner)" = "ii " ] || fail "spider-cleaner is not installed"
    echo "ok: installed spider-cleaner $(dpkg-query -W -f '${Version}' spider-cleaner) with apt"
    echo "note: webkit $(dpkg-query -W -f '${Version}' libwebkit2gtk-4.1-0), pkexec $(dpkg-query -W -f '${db:Status-Abbrev}' pkexec 2>/dev/null || echo 'not installed')"

    for f in /usr/bin/spidercleaner /usr/share/applications/SpiderCleaner.desktop "$policy" \
        /usr/share/icons/hicolor/32x32/apps/spidercleaner.png /usr/share/icons/hicolor/128x128/apps/spidercleaner.png; do
        [ -f "$f" ] || fail "$f is missing"
        [ "$(stat -c '%U:%G' "$f")" = root:root ] || fail "$f is not owned by root"
    done
    [ "$(stat -c '%a' "$policy")" = 644 ] || fail "the polkit action has mode $(stat -c '%a' "$policy")"
    [ "$(stat -c '%a' /usr/bin/spidercleaner)" = 755 ] || fail "the program has mode $(stat -c '%a' /usr/bin/spidercleaner)"
    cmp -s "$policy" /policy || fail "the installed polkit action differs from the one in the sources"
    echo "ok: program, desktop entry, icons and polkit action are in place, owned by root"

    missing=$(ldd /usr/bin/spidercleaner | grep 'not found' || true)
    [ -z "$missing" ] || fail "libraries not found: $missing"
    echo "ok: every library the program links to is there"

    apt-get install -y -qq --no-install-recommends desktop-file-utils >/dev/null
    desktop-file-validate /usr/share/applications/SpiderCleaner.desktop || fail "desktop-file-validate refused the desktop entry"
    exec_line=$(sed -n 's/^Exec=//p' /usr/share/applications/SpiderCleaner.desktop)
    command -v "$exec_line" >/dev/null || fail "Exec=$exec_line is not a program"
    echo "ok: the desktop entry is valid and starts $(command -v "$exec_line")"

    # The action in a running polkitd. A container has no desktop session, so no password dialog can be
    # shown here: this proves that polkit reads the file and what it asks for, not the dialog.
    apt-get install -y -qq --no-install-recommends dbus polkitd pkexec >/dev/null
    mkdir -p /run/dbus
    dbus-daemon --system --fork
    polkitd=/usr/lib/polkit-1/polkitd
    [ -x "$polkitd" ] || polkitd=/usr/libexec/polkitd
    "$polkitd" --no-debug >/tmp/polkitd.log 2>&1 &
    sleep 3
    pkaction --verbose --action-id io.spidercleaner.desktop.run-dpkg > /tmp/pkaction.txt 2>&1 \
        || { cat /tmp/pkaction.txt /tmp/polkitd.log >&2; fail "polkit does not know the action"; }
    cat /tmp/pkaction.txt
    for line in 'implicit any:      auth_admin' 'implicit inactive: auth_admin' 'implicit active:   auth_admin'; do
        grep -qxF "  $line" /tmp/pkaction.txt || fail "pkaction does not say '$line'"
    done
    grep -q 'org.freedesktop.policykit.exec.path -> /usr/bin/dpkg' /tmp/pkaction.txt || fail "the action is not bound to /usr/bin/dpkg"
    echo "ok: polkitd knows io.spidercleaner.desktop.run-dpkg: auth_admin three times, bound to /usr/bin/dpkg"

    window_and_picture "$SLUG-deb.png" /usr/bin/spidercleaner

    apt-get remove -y -qq spider-cleaner >/tmp/remove.log 2>&1 || { tail -20 /tmp/remove.log >&2; fail "apt could not remove the package"; }
    for f in /usr/bin/spidercleaner /usr/share/applications/SpiderCleaner.desktop "$policy" /usr/lib/SpiderCleaner; do
        [ ! -e "$f" ] || fail "$f is still there after the removal"
    done
    sleep 2
    if pkaction --action-id io.spidercleaner.desktop.run-dpkg >/dev/null 2>&1; then fail "polkit still knows the action after the removal"; fi
    echo "ok: apt removed the package, its files and the polkit action"
    ;;
appimage)
    [ ! -e /usr/bin/spidercleaner ] || fail "this container already has SpiderCleaner"
    if dpkg-query -W libwebkit2gtk-4.1-0 >/dev/null 2>&1; then fail "this container already has WebKitGTK"; fi
    # An AppImage brings WebKitGTK and GTK along, but not the libraries every Linux desktop has (fonts, text
    # layout, OpenGL, X11: the "excludelist" of the AppImage tools). A bare container has none of them, so
    # GTK's package, the OpenGL libraries and libgpg-error are installed here to stand in for a desktop. WebKitGTK stays
    # away.
    apt-get install -y -qq --no-install-recommends libgtk-3-0 libegl1 libgl1 libgpg-error0 >/dev/null
    if dpkg-query -W libwebkit2gtk-4.1-0 >/dev/null 2>&1; then fail "GTK pulled in WebKitGTK"; fi
    cp "/pkg/$APPIMAGE" /opt/SpiderCleaner.AppImage
    chmod 0755 /opt/SpiderCleaner.AppImage
    # A container has no FUSE, so the AppImage unpacks itself to a temporary folder and runs from there.
    window_and_picture "$SLUG-appimage.png" env APPIMAGE_EXTRACT_AND_RUN=1 /opt/SpiderCleaner.AppImage
    [ ! -e "$policy" ] || fail "an AppImage must not install a polkit action"
    echo "ok: the AppImage ran without WebKitGTK installed, and installed nothing"
    ;;
*)
    fail "unknown mode $mode"
    ;;
esac
