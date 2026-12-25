#!/bin/sh
# Runs inside a fresh ubuntu:24.04 container, started by scripts/update-trial-linux.sh. Installs the OLD trial
# build, serves the feed of the NEW one on 127.0.0.1:8787, and watches the app update itself: first the .deb,
# then the AppImage. /out holds old/, new/ and feed/ and gets the pictures.
#
# The window is driven by positions on a virtual display of a fixed size. They follow the layout: when the
# sidebar or the Settings screen changes, look at the pictures this script writes and correct them here.
set -eu

OLD=$(cat /out/old/VERSION)
NEW=$(cat /out/new/VERSION)
DEB_OLD=$(ls /out/old/*.deb)
APPIMAGE_OLD=$(ls /out/old/*.AppImage)
APPIMAGE_NEW=$(ls /out/new/*.AppImage)
LOG=/tmp/spidercleaner-pkexec.log
# Where the row "Settings" of the sidebar is, and the button of the update row on the Settings screen.
SETTINGS_X=${SETTINGS_X:-80}
SETTINGS_Y=${SETTINGS_Y:-234}
BUTTON_X=${BUTTON_X:-867}
BUTTON_Y=${BUTTON_Y:-253}
# How long the app may take to check (30 seconds after its start) and to download.
READY_AFTER=${READY_AFTER:-75}

fail() { echo "FAILED: $*" >&2; exit 1; }

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq --no-install-recommends xvfb xdotool imagemagick x11-utils fonts-dejavu-core \
    dbus-x11 at-spi2-core libgl1-mesa-dri python3 ca-certificates >/dev/null

# The stand-in for pkexec: no polkit and nobody to type a password in a container. It writes down what it
# was asked to run and runs it as root, as pkexec would after a yes.
[ ! -e /usr/bin/pkexec ] || fail "a real pkexec is installed: refusing to replace it"
# The app runs as a normal user, so the stand-in hands the command to sudo, which is set up here to ask
# for no password. Only inside this throwaway container.
apt-get install -y -qq --no-install-recommends sudo >/dev/null
cat > /usr/bin/pkexec <<'PKEXEC'
#!/bin/sh
printf '%s\n' "$*" >> /tmp/spidercleaner-pkexec.log
exec sudo -n -- "$@"
PKEXEC
chmod 0755 /usr/bin/pkexec
touch "$LOG"; chmod 0666 "$LOG"
echo 'ALL ALL=(root) NOPASSWD: ALL' > /etc/sudoers.d/trial

python3 -m http.server 8787 --bind 127.0.0.1 --directory /out/feed >/tmp/feed.log 2>&1 &
FEED=$!
export DISPLAY=:99
Xvfb :99 -screen 0 1280x900x24 -ac >/tmp/xvfb.log 2>&1 &
XVFB=$!
sleep 2
finish() {
    pkill -x spidercleaner 2>/dev/null || true
    kill "$FEED" "$XVFB" 2>/dev/null || true
}
trap finish EXIT

# Starts the app as `user` with `command`, waits for its window, for the update to be ready, opens Settings
# and presses the button of the update row. `name` names the pictures.
drive() {
    user=$1 name=$2 command=$3
    cat > "/tmp/run-$name.sh" <<RUN
#!/bin/sh
cd "\$HOME"
export DISPLAY=:99 LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
exec dbus-run-session -- $command >/tmp/app-$name.log 2>&1
RUN
    chmod 0755 "/tmp/run-$name.sh"
    su "$user" -c "/tmp/run-$name.sh" &
    main=""
    for _ in $(seq 1 90); do
        for id in $(xdotool search --name '^SpiderCleaner$' 2>/dev/null || true); do
            if xwininfo -id "$id" | grep -q 'Width: 1120'; then main=$id; fi
        done
        [ -n "$main" ] && break
        sleep 1
    done
    [ -n "$main" ] || { tail -5 "/tmp/app-$name.log" >&2; fail "$name: the window did not open"; }
    sleep "$READY_AFTER"
    xdotool mousemove "$SETTINGS_X" "$SETTINGS_Y" click 1
    sleep 3
    import -window "$main" "/out/update-$name-1-ready.png"
    xdotool mousemove "$BUTTON_X" "$BUTTON_Y" click 1
}

# The window of the app after it came back, with About open or not: a picture for a person to look at.
after_picture() {
    name=$1
    main=""
    for _ in $(seq 1 60); do
        for id in $(xdotool search --name '^SpiderCleaner$' 2>/dev/null || true); do
            if xwininfo -id "$id" | grep -q 'Width: 1120'; then main=$id; fi
        done
        [ -n "$main" ] && break
        sleep 1
    done
    [ -n "$main" ] || fail "$name: the app did not come back after the update"
    sleep 6
    xdotool mousemove "$SETTINGS_X" "$SETTINGS_Y" click 1
    sleep 3
    import -window "$main" "/out/update-$name-2-after.png"
}

# ---- the .deb ----
# Without what the package only recommends: that is pkexec, and the stand-in above is in its place.
apt-get install -y -qq --no-install-recommends "$DEB_OLD" >/tmp/install.log 2>&1 || { tail -20 /tmp/install.log >&2; fail "apt could not install the old .deb"; }
installed() { dpkg-query -W -f '${Version}' spider-cleaner 2>/dev/null || true; }
[ "$(installed)" = "$OLD" ] || fail "the .deb is version '$(installed)', expected $OLD"
useradd -m deb-tester
drive deb-tester deb /usr/bin/spidercleaner
for _ in $(seq 1 90); do
    [ "$(installed)" = "$NEW" ] && break
    sleep 1
done
echo "deb: pkexec was asked: $(tail -1 "$LOG")"
grep -q "\"GET /latest.json" /tmp/feed.log || fail "deb: the app never asked the feed"
[ "$(installed)" = "$NEW" ] || { tail -20 /tmp/app-deb.log >&2; cat /tmp/feed.log >&2; fail "deb: still version '$(installed)' after the update"; }
[ "$(wc -l < "$LOG")" = 1 ] || fail "deb: pkexec was asked $(wc -l < "$LOG") times, expected once"
case "$(tail -1 "$LOG")" in "dpkg -i "*) ;; *) fail "deb: pkexec was asked for something else than dpkg -i" ;; esac
after_picture deb
echo "ok deb: $OLD updated itself to $NEW through \"Restart to update\" and started again"
pkill -x spidercleaner 2>/dev/null || true
sleep 2
apt-get purge -y -qq spider-cleaner >/dev/null

# ---- the AppImage ----
apt-get install -y -qq --no-install-recommends libgtk-3-0 libegl1 libgl1 libgpg-error0 >/dev/null
useradd -m appimage-tester
install -o appimage-tester -g appimage-tester -m 0755 "$APPIMAGE_OLD" /home/appimage-tester/SpiderCleaner.AppImage
sum() { sha256sum "$1" | cut -d' ' -f1; }
[ "$(sum /home/appimage-tester/SpiderCleaner.AppImage)" != "$(sum "$APPIMAGE_NEW")" ] || fail "the two AppImages are the same file"
: > /tmp/feed.log
drive appimage-tester appimage "env APPIMAGE_EXTRACT_AND_RUN=1 /home/appimage-tester/SpiderCleaner.AppImage"
for _ in $(seq 1 90); do
    [ "$(sum /home/appimage-tester/SpiderCleaner.AppImage)" = "$(sum "$APPIMAGE_NEW")" ] && break
    sleep 1
done
grep -q "\"GET /latest.json" /tmp/feed.log || fail "appimage: the app never asked the feed"
[ "$(sum /home/appimage-tester/SpiderCleaner.AppImage)" = "$(sum "$APPIMAGE_NEW")" ] \
    || { tail -20 /tmp/app-appimage.log >&2; cat /tmp/feed.log >&2; fail "appimage: the file is not the new version after the update"; }
[ "$(wc -l < "$LOG")" = 1 ] || fail "appimage: pkexec was asked, and an AppImage needs no rights"
after_picture appimage
echo "ok appimage: $OLD replaced its own file by $NEW through \"Restart to update\" and started again"
chown -R "$(stat -c %u:%g /out)" /out
echo "Update trial passed: .deb and AppImage, $OLD to $NEW"
