#!/bin/sh
# Runs INSIDE the throwaway container of scripts/real-linux-app.sh (GUI=1), as root, after the
# container was made a test machine. Never run this on a computer you use.
#
# It starts the released build of the app on a virtual display with a window manager, as the
# normal test user, and drives its window with mouse clicks:
#   1. the dummy package "Dummy Paint": search, panel, "Uninstall...", "Uninstall" in the native
#      confirmation. Then it asks dpkg whether the package is gone and reads which command
#      reached the stand-in for pkexec.
#   2. the dummy Flatpak of the test user (when the container has one): uninstall, "Look for
#      leftovers", choose its data folder ~/.var/app/<id>, move it to the recovery folder,
#      open Recovery and restore it. After each step it looks at the folder itself.
#
# On the way it presses the keys a web view could reload or go back on (F5 alone, with Ctrl and
# with Shift, Ctrl+Shift+R, Ctrl+R, Alt+Left) and clicks the right mouse button: once while the
# panel of the dummy package is open, and once while its uninstall runs. A reload would empty the
# search field and close the panel, so the window must look the same afterwards, and no menu may
# open outside a text field. The keys are real key events (xdotool), not calls into the page.
#
# What decides is what the system says afterwards, not what a picture shows. The pictures go to
# /out (on the host: _vm/real-linux-app/) for a person to look at. They are what
# screenshots/linux/ holds: each is a capture of the virtual screen, cut to the window with the
# frame the window manager drew, so a native dialog is in it as it stood on the screen.
#
# The clicks go to fixed places inside the window (1120 x 760, as tauri.conf.json sets it, and
# the Ubuntu font at the size set below). When the layout of a screen changes, the places below
# must follow: look at the pictures of a run to find them.
# Since the icons of 0.2: the panel's title has the icon beside it (64 px high, 40 more than the
# name alone), the result's name 48 px (28 more) and the heading of the leftovers 48 px (24 more).
# The six places below these were moved down by as much, from a measurement of the same pages in
# Chromium. A run of this script on Ubuntu 24.04 confirmed all six on 2026-12-26.
# Since the sizes of 0.2: the details have a "Size" line (50 px), and for the Flatpak "Data it
# keeps" with its one folder and a note (141 px more, 18 less if the folder's path fits on one
# line). The two "Uninstall..." places were moved down by as much, from a measurement of the
# same pages in Chromium. A run of this script on Ubuntu 24.04 confirmed both on 2026-12-26: the
# button of the package has its centre at 716, the one of the Flatpak at 660 (one line).
set -eu

[ -f /.dockerenv ] || { echo "not a container: refusing" >&2; exit 2; }
[ -f /etc/spidercleaner-throwaway ] || { echo "not a prepared test container: refusing" >&2; exit 2; }
PACKAGE=spidercleaner-dummy-paint
FLATPAK=org.example.SpiderDummy
DATA=/home/tester/.var/app/$FLATPAK
LOG=/tmp/spidercleaner-pkexec.log

export DEBIAN_FRONTEND=noninteractive
# The font is the one of the Ubuntu desktop, so the pictures do not show a fallback font. Where the
# package is missing (Debian) the letters are DejaVu's.
apt-get install -y -qq --no-install-recommends xvfb xdotool imagemagick x11-utils x11-xserver-utils \
    fonts-dejavu-core dbus-x11 at-spi2-core libgl1-mesa-dri metacity >/dev/null
apt-get install -y -qq --no-install-recommends fonts-ubuntu >/dev/null 2>&1 \
    || echo "NOTE: no Ubuntu font here. The pictures show a fallback font."
mkdir -p /home/tester/.config/gtk-3.0
printf '[Settings]\ngtk-font-name=Ubuntu 11\n' > /home/tester/.config/gtk-3.0/settings.ini
chown -R tester:tester /home/tester/.config

# The app as a release is built: the Tauri CLI embeds the web UI. A plain "cargo build" would
# leave it out, and the window would stay empty.
( export PATH="/cargo/bin:/opt/node/bin:$PATH"; cd /work/desktop && npx tauri build --no-bundle >/tmp/tauri-build.log 2>&1 ) \
    || { tail -20 /tmp/tauri-build.log; exit 1; }

state() { dpkg-query -W -f '${db:Status-Abbrev}' "$PACKAGE" 2>/dev/null || true; }
case "$(state)" in ii*) ;; *) echo "$PACKAGE is not installed: nothing to drive" >&2; exit 1 ;; esac

# Pictures for the dummies the window shows, so that a picture of the window can tell an icon
# from the tile with a letter: a PNG for the dummy package, an SVG for a second dummy package
# of the list, and further down a PNG for the dummy Flatpak. Each dummy package is built again
# with its picture in the hicolor theme and the line in its desktop file that names it, and
# installed over itself, as in-container.sh does it for the dummy notes. The dummy package the
# window uninstalls also gets the line that names its size, as real packages have it (dpkg-deb
# adds none by itself): the list and the details then show a size for it, and the other dummies
# without the line show the dash.
PICTURES=/opt/spidercleaner-dummies/pictures
mkdir -p "$PICTURES"
convert -size 128x128 xc:'#1d4ed8' -fill '#f59e0b' -draw 'circle 64,64 64,20' \
    -fill '#ffffff' -draw 'rectangle 50,50 78,78' "PNG32:$PICTURES/package.png"
convert -size 128x128 xc:'#7c3aed' -fill '#22c55e' -draw 'polygon 64,14 114,64 64,114 14,64' \
    -fill '#ffffff' -draw 'circle 64,64 64,46' "PNG32:$PICTURES/flatpak.png"
cat > "$PICTURES/package.svg" <<'SVG'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#0f766e"/><circle cx="32" cy="32" r="20" fill="#fde047"/><path d="M32 17 46 42H18z" fill="#be123c"/></svg>
SVG
chmod -R a+rX "$PICTURES"
PACKAGE_KIB=1830
# with_picture <package> <the picture> <its place below the hicolor theme> [<its size in KiB>]
with_picture() {
    dir="/opt/spidercleaner-dummies/$1"
    grep -q '^Icon=' "$dir/usr/share/applications/$1.desktop" && return 0
    mkdir -p "$dir/usr/share/icons/hicolor/$(dirname "$3")"
    cp "$2" "$dir/usr/share/icons/hicolor/$3"
    printf 'Icon=%s\n' "$1" >> "$dir/usr/share/applications/$1.desktop"
    if [ -n "${4:-}" ] && ! grep -q '^Installed-Size:' "$dir/DEBIAN/control"; then
        printf 'Installed-Size: %s\n' "$4" >> "$dir/DEBIAN/control"
    fi
    dpkg-deb --build --root-owner-group "$dir" "$dir.deb" >/dev/null
    dpkg -i "$dir.deb" >/dev/null
}
with_picture "$PACKAGE" "$PICTURES/package.png" "128x128/apps/$PACKAGE.png" "$PACKAGE_KIB"
with_picture spidercleaner-dummy-ink "$PICTURES/package.svg" "scalable/apps/spidercleaner-dummy-ink.svg"

# The dummy Flatpak of the test user, installed again (the tests before this script uninstalled
# it), with a data folder as a real application leaves one.
has_flatpak=no
if grep -q 'flatpak-user' /etc/spidercleaner-throwaway; then
    cat > /tmp/flatpak-again.sh <<FLATPAK
set -eu
cd "\$HOME"
# The picture of the dummy Flatpak: exported with it, as real applications do. flatpak checks an
# exported picture in a sandbox of its own, which a container may not allow: then without that
# sandbox, and when that fails too, without the picture.
exported=fp/app/export/share/icons/hicolor/128x128/apps
if [ ! -e "\$exported/$FLATPAK.png" ]; then
    mkdir -p "\$exported"
    cp $PICTURES/flatpak.png "\$exported/$FLATPAK.png"
    flatpak build-export fp/repo fp/app stable >/dev/null 2>&1 \\
        || flatpak build-export --disable-sandbox fp/repo fp/app stable >/dev/null 2>&1 \\
        || { rm -f "\$exported/$FLATPAK.png"; flatpak build-export fp/repo fp/app stable >/dev/null; }
fi
flatpak list --app --user --columns=application | grep -qx $FLATPAK \\
    || flatpak --user install --noninteractive -y spidercleaner-dummy $FLATPAK >/dev/null 2>&1
flatpak list --app --user --columns=application | grep -qx $FLATPAK
mkdir -p "$DATA/config" "$DATA/data" "$DATA/cache"
printf 'theme=light\n' > "$DATA/config/settings.ini"
head -c 24000 /dev/zero | tr '\\0' 'n' > "$DATA/data/notes.db"
head -c 6000 /dev/zero | tr '\\0' 'c' > "$DATA/cache/thumbnails.bin"
FLATPAK
    if su tester -c 'dbus-run-session -- sh /tmp/flatpak-again.sh'; then
        has_flatpak=yes
    else
        echo "NOTE: the dummy Flatpak could not be installed again. Its steps will not run."
    fi
fi
flatpak_installed() { su tester -c "flatpak list --app --user --columns=application" 2>/dev/null | grep -qx "$FLATPAK"; }

# The stand-in for pkexec answers at once. A person needs a while for the password, and in that
# while the uninstall runs. "slowly" puts that wait in front of the stand-in, "at_once" takes it
# away again. The stand-in itself is not changed: it still writes down what it was asked.
slowly() {
    [ -e /usr/bin/pkexec-at-once ] || mv /usr/bin/pkexec /usr/bin/pkexec-at-once
    printf '#!/bin/sh\nsleep %s\nexec /usr/bin/pkexec-at-once "$@"\n' "$1" > /usr/bin/pkexec
    chmod 0755 /usr/bin/pkexec
}
at_once() {
    if [ -e /usr/bin/pkexec-at-once ]; then mv -f /usr/bin/pkexec-at-once /usr/bin/pkexec; fi
}

export DISPLAY=:99
Xvfb :99 -screen 0 1280x900x24 -ac >/tmp/xvfb.log 2>&1 &
XVFB=$!
sleep 2
xsetroot -solid '#d9dde4'
# A window manager, so the window and each native dialog have the frame and the title bar a
# desktop gives them.
su tester -c 'DISPLAY=:99 dbus-run-session -- metacity >/tmp/wm.log 2>&1' &
sleep 3
cat > /tmp/run-app.sh <<'RUN'
#!/bin/sh
cd "$HOME"
# Software drawing: the container has no graphics card.
export DISPLAY=:99 LC_ALL=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
exec dbus-run-session -- /target/release/spidercleaner >/tmp/app.log 2>&1
RUN
chmod 0755 /tmp/run-app.sh
su tester -c /tmp/run-app.sh &
finish() {
    at_once
    pkill -u tester -x spidercleaner 2>/dev/null || true
    pkill -u tester -x metacity 2>/dev/null || true
    kill "$XVFB" 2>/dev/null || true
}
trap finish EXIT

# The window is there when its size is the one of tauri.conf.json.
main=""
for _ in $(seq 1 60); do
    for id in $(xdotool search --name '^SpiderCleaner$' 2>/dev/null || true); do
        if xwininfo -id "$id" | grep -q 'Width: 1120'; then main=$id; fi
    done
    [ -n "$main" ] && break
    sleep 1
done
[ -n "$main" ] || { echo "the window did not open" >&2; tail -5 /tmp/app.log >&2; exit 1; }
sleep 6

# One number of a window's place on the screen, as xwininfo names it.
place() { xwininfo -id "$1" | sed -n "s/.*$2: *//p"; }
# A capture of the screen, cut to the window with the frame of the window manager around it.
shot() {
    extents=$(xprop -id "$main" _NET_FRAME_EXTENTS | sed -n 's/.*= *//p' | tr -d ' ')
    left=$(printf '%s' "$extents" | cut -d, -f1); right=$(printf '%s' "$extents" | cut -d, -f2)
    top=$(printf '%s' "$extents" | cut -d, -f3); bottom=$(printf '%s' "$extents" | cut -d, -f4)
    x=$(place "$main" 'Absolute upper-left X'); y=$(place "$main" 'Absolute upper-left Y')
    w=$(place "$main" 'Width'); h=$(place "$main" 'Height')
    # The pointer rests at the top of the page, away from every button.
    xdotool mousemove --window "$main" 600 20
    sleep 1
    import -window root \
        -crop "$((w + ${left:-0} + ${right:-0}))x$((h + ${top:-0} + ${bottom:-0}))+$((x - ${left:-0}))+$((y - ${top:-0}))" \
        +repage "/out/$1.png"
}
# A click at a place inside the window. A third word names another mouse button (3: the right one).
click() { xdotool mousemove --window "$main" "$1" "$2" click "${3:-1}"; }
# Types into the search field, in the place of what it held.
search() {
    click 420 156
    xdotool key ctrl+a
    xdotool type --delay 40 "$1"
    sleep 2
}
# The native confirmation is a second window of the app. Its confirming button is the right one
# of two at the bottom. Return would press Cancel, so the button is clicked.
confirm() {
    dialog=""
    for id in $(xdotool search --name '^SpiderCleaner$' 2>/dev/null || true); do
        [ "$id" = "$main" ] && continue
        xwininfo -id "$id" | grep -q 'IsViewable' || continue
        [ "$(place "$id" 'Width')" -gt 50 ] || continue
        dialog=$id
    done
    [ -n "$dialog" ] || { echo "the confirmation did not open" >&2; exit 1; }
    dx=$(place "$dialog" 'Absolute upper-left X'); dy=$(place "$dialog" 'Absolute upper-left Y')
    dw=$(place "$dialog" 'Width'); dh=$(place "$dialog" 'Height')
    xdotool mousemove $((dx + dw * 3 / 4)) $((dy + dh - 18)) click 1
}
# How many points differ between two pictures, or between the same part of them. A reload
# changes about 400000 points of the window; a focus ring changes fewer than 2000.
differ() {
    if [ $# -eq 3 ]; then
        convert "/out/$1.png" -crop "$3" +repage /tmp/differ-a.png
        convert "/out/$2.png" -crop "$3" +repage /tmp/differ-b.png
        count=$(compare -metric AE /tmp/differ-a.png /tmp/differ-b.png null: 2>&1) || true
    else
        count=$(compare -metric AE "/out/$1.png" "/out/$2.png" null: 2>&1) || true
    fi
    case "$count" in '' | *[!0-9]*) echo 99999999 ;; *) echo "$count" ;; esac
}
# The window must look as it did in the first picture: nothing was loaded again.
unchanged() {
    points=$(differ "$1" "$2")
    [ "$points" -le 5000 ] || { echo "GUI: $3: the window changed ($points points differ, $1 and $2)" >&2; exit 1; }
}
# The search field with what was typed into it, as a part of a picture. A page that was loaded
# again has an empty field. "shot" has set the frame of the window manager.
field_kept() {
    points=$(differ "$1" "$2" "300x24+$((${left:-0} + 270))+$((${top:-0} + 144))")
    [ "$points" -le 40 ] || { echo "GUI: $3: the search field lost its text ($points points differ, $1 and $2)" >&2; exit 1; }
}
# How many windows the screen shows. A menu is one more.
windows() { xdotool search --onlyvisible --name '' 2>/dev/null | wc -l; }
# The keys a web view could load the page again on, or go back on. Ctrl+R is the app's own
# "Refresh": it reads the list again and must not load the page.
RELOAD_KEYS='F5 ctrl+F5 shift+F5 ctrl+shift+r ctrl+r alt+Left'
press_reload_keys() {
    for key in $RELOAD_KEYS; do
        xdotool key "$key"
        sleep 1
    done
}

# ---- 1. The dummy package ----
before=$(wc -l < "$LOG" 2>/dev/null || echo 0)

# What the system says about the sizes the window is about to show, for a person who compares
# the pictures with it: dpkg in KiB (the window shows it times 1024), Flatpak in its own words.
echo "dpkg says: $PACKAGE has Installed-Size '$(dpkg-query -W -f '${Installed-Size}' "$PACKAGE" 2>/dev/null || true)' KiB"
if [ "$has_flatpak" = yes ]; then
    echo "flatpak says: $FLATPAK has the size '$(su tester -c "flatpak list --app --user --columns=application,size" 2>/dev/null | sed -n "s/^${FLATPAK}[[:space:]]*//p")'"
    echo "the data folder $DATA holds $(find "$DATA" -type f -exec cat {} + | wc -c) bytes in files"
fi

# The list, narrowed to the dummy packages by their publisher: no package of the container shows.
search 'SpiderCleaner Tests'
# A click on the empty part of the page takes the focus ring off the search field.
click 650 735
shot 01-applications
search 'Dummy Paint'
click 400 249
# The panel asks apt what a removal would take along. That is a real simulation.
sleep 6
shot 02-application-detail

# ---- The keys and the menu of the web view, while nothing runs ----
shown=$(windows)
press_reload_keys
# Ctrl+R was the last but one: the list was read again, and the panel asked apt again.
sleep 6
shot keys-01-after-reload-keys
unchanged 02-application-detail keys-01-after-reload-keys "after $RELOAD_KEYS"
# The right mouse button on the page, on the text of the panel and on the side bar.
for at in 500:600 900:330 110:400; do
    click "${at%:*}" "${at#*:}" 3
    sleep 2
    [ "$(windows)" -eq "$shown" ] || { echo "GUI: the right mouse button opened a menu at $at" >&2; exit 1; }
done
shot keys-02-after-right-click
unchanged 02-application-detail keys-02-after-right-click "after the right mouse button"
# Two checks of the check itself. Ctrl+F is a key of the app: it puts the focus into the search
# field. That shows that a key pressed here reaches the page.
xdotool key ctrl+f
sleep 1
shot keys-03-ctrl-f-reached-the-page
[ "$(differ 02-application-detail keys-03-ctrl-f-reached-the-page)" -ge 300 ] \
    || { echo "GUI: Ctrl+F did not reach the page: the key checks prove nothing" >&2; exit 1; }
# And in a text field the menu stays (copy, paste): that shows that a menu would have been seen.
click 420 156 3
sleep 2
shot keys-04-menu-in-the-search-field
[ "$(windows)" -gt "$shown" ] || { echo "GUI: no menu in a text field: the menu check proves nothing" >&2; exit 1; }
xdotool key Escape
sleep 1
[ "$(windows)" -eq "$shown" ] || { echo "GUI: the menu of the search field did not close" >&2; exit 1; }
# Back to the row, as before the checks. The panel is open, so the search has a line of its own and the
# rows stand 40 points lower than in the list without a panel.
click 400 289
sleep 6
shot keys-05-back-to-the-panel
unchanged 02-application-detail keys-05-back-to-the-panel "after the checks"

# ---- The uninstall, with the same keys while it runs ----
slowly 25
click 850 732
sleep 4
shot 03-uninstall-confirmation
confirm
sleep 3
shot keys-06-uninstall-running
click 500 600
press_reload_keys
click 500 600 3
sleep 1
menus=$(windows)
shot keys-07-uninstall-running-after-keys
running=$(state)
[ "$menus" -eq "$shown" ] || { echo "GUI: the right mouse button opened a menu while the uninstall ran" >&2; exit 1; }
case "$running" in
    ii*) ;;
    *) echo "GUI: the uninstall had ended before the keys were pressed: nothing was proven" >&2; exit 1 ;;
esac
field_kept 02-application-detail keys-07-uninstall-running-after-keys "while the uninstall ran"

gone=no
for _ in $(seq 1 60); do
    case "$(state)" in ?i*) sleep 1 ;; *) gone=yes; break ;; esac
done
at_once
sleep 4
shot 04-verified-removed
# The page that started the uninstall is the one that shows its result.
field_kept 02-application-detail 04-verified-removed "after the uninstall"

after=$(wc -l < "$LOG" 2>/dev/null || echo 0)
last=$(tail -1 "$LOG" 2>/dev/null || true)
want="/usr/bin/dpkg --remove $PACKAGE"
echo "dpkg says: '$(state)' (empty or rc: removed)"
echo "pkexec was asked: $last"
[ "$gone" = yes ] || { echo "GUI: the package is still installed" >&2; exit 1; }
[ "$after" -eq $((before + 1)) ] || { echo "GUI: not exactly one command reached pkexec" >&2; exit 1; }
[ "$last" = "$want" ] || { echo "GUI: not the expected command" >&2; exit 1; }
echo "GUI: the dummy package was uninstalled through the window and the native confirmation"
echo "GUI: $RELOAD_KEYS and the right mouse button did not load the page again, before and during the uninstall"

# ---- 2. The dummy Flatpak, its leftover, the move and the restore ----
if [ "$has_flatpak" != yes ]; then
    echo "GUI: no dummy Flatpak here: leftovers, move and restore were not driven"
    exit 0
fi

# "Done" closes the result of the package.
click 980 180
sleep 1
# Flatpak shows the name of the application as its metadata has it: the last part of the ID.
search 'SpiderDummy'
click 400 249
sleep 5
shot 05-flatpak-detail
# The Uninstall button of the Flatpak's details. Its centre is at about 710 since the details name the
# install date (one more row; before that it was at 661 or 679, by the lines of the data folder's path).
click 846 710
sleep 4
shot 06-flatpak-confirmation
confirm
for _ in $(seq 1 30); do
    if flatpak_installed; then sleep 1; else break; fi
done
sleep 4
shot 07-flatpak-removed
if flatpak_installed; then echo "GUI: the Flatpak is still installed" >&2; exit 1; fi
[ -d "$DATA" ] || { echo "GUI: the uninstall took the data folder away: nothing to look for" >&2; exit 1; }
[ "$(wc -l < "$LOG" 2>/dev/null || echo 0)" -eq "$after" ] || { echo "GUI: a Flatpak of the user reached pkexec" >&2; exit 1; }

# "Look for leftovers", then the one row, then "Move to recovery folder...".
click 871 180
sleep 5
shot 08-leftovers
click 529 204
sleep 1
shot 09-leftover-chosen
click 1001 312
sleep 4
shot 10-move-confirmation
confirm
sleep 6
shot 11-moved-to-recovery
if [ -e "$DATA" ]; then echo "GUI: the data folder was not moved" >&2; exit 1; fi

# "Open Recovery", the row, "Restore...".
click 603 251
sleep 4
shot 12-recovery
click 265 157
sleep 1
click 907 233
sleep 4
shot 13-restore-confirmation
confirm
sleep 6
shot 14-restored
for file in config/settings.ini data/notes.db cache/thumbnails.bin; do
    [ -f "$DATA/$file" ] || { echo "GUI: $file did not come back" >&2; exit 1; }
done
[ "$(wc -c < "$DATA/data/notes.db")" -eq 24000 ] || { echo "GUI: a restored file has another size" >&2; exit 1; }
echo "GUI: the dummy Flatpak was uninstalled, and its data folder was moved to the recovery folder and restored, all through the window"
