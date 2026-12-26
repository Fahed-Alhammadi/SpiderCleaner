#!/bin/sh
# Runs INSIDE a throwaway container, as root. Never run this on a computer you use.
#
# It makes the container a test machine for tests/real_linux.rs: dummy packages built here, a
# normal user, a stand-in for pkexec, a dummy Flatpak, and the marker the test asks for. Then
# it runs the test binary as the normal user.
#
#   in-container.sh <path of the test binary> [arguments for the test binary ...]
#
# The arguments must be plain words (a test name, --exact): they are passed through a shell.
#
# SPIDERCLEANER_REAL_EXTRAS=1 (run.sh sets it) adds what only the adapter's own test looks at:
#   - a dummy Flatpak whose name has letters outside ASCII,
#   - a dummy Flatpak that exports an icon,
#   - three more dummy packages, and after the first run a second one with the REAL pkexec:
#     the stand-in is removed, polkitd and pkexec are installed from the distribution, the
#     action file of SpiderCleaner (mounted at /policy) is installed where the .deb puts it,
#     and a rule that exists only in this container answers for the tester. The test then
#     runs `pkexec dpkg` through the adapter with the answers yes and no, with no agent, with
#     an agent that presses Cancel, and with a terminal agent that types a password.
#     pkexec is setuid: the container must not run with no-new-privileges.
set -eu

BINARY=${1:?path of the test binary}
shift
TEST_ARGS="$*"
EXTRAS=${SPIDERCLEANER_REAL_EXTRAS:-0}
case "$TEST_ARGS" in *[!A-Za-z0-9_:\ -]*) echo "only plain words as test arguments" >&2; exit 2 ;; esac
[ -f /.dockerenv ] || { echo "not a container: refusing" >&2; exit 2; }
[ "$(id -u)" = 0 ] || { echo "must be root inside the container" >&2; exit 2; }

export DEBIAN_FRONTEND=noninteractive LC_ALL=C
apt-get update -qq >/dev/null
apt-get install -y -qq --no-install-recommends sudo flatpak ostree dbus >/dev/null

WORK=/opt/spidercleaner-dummies
mkdir -p "$WORK"

# A picture for the dummies: a PNG of 16 by 16 pixels in one colour, as base64 (82 bytes).
DUMMY_PNG=iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGUlEQVR42mPQztnwnxLMMGrAqAGjBgwXAwAZQ0YfuVnp+QAAAABJRU5ErkJggg==

# One dummy package: name, version, shown name, extra control lines, "conf" for a settings
# file, "prerm" for a script that writes down how it was started, "icon" for a picture in the
# icon theme and the line in the desktop file that names it.
build() {
    name=$1; version=$2; shown=$3; extra=$4; conf=${5:-}; prerm=${6:-}; icon=${7:-}
    dir="$WORK/$name"
    mkdir -p "$dir/DEBIAN" "$dir/usr/share/applications"
    {
        echo "Package: $name"
        echo "Version: $version"
        echo "Architecture: all"
        echo "Maintainer: SpiderCleaner Tests <tests@example.org>"
        echo "Description: dummy package for the tests of SpiderCleaner"
        [ -z "$extra" ] || printf '%s\n' "$extra"
    } > "$dir/DEBIAN/control"
    printf '[Desktop Entry]\nType=Application\nName=%s\nExec=/bin/true\n' "$shown" \
        > "$dir/usr/share/applications/$name.desktop"
    if [ -n "$icon" ]; then
        mkdir -p "$dir/usr/share/icons/hicolor/128x128/apps"
        printf '%s' "$DUMMY_PNG" | base64 -d > "$dir/usr/share/icons/hicolor/128x128/apps/$name.png"
        printf 'Icon=%s\n' "$name" >> "$dir/usr/share/applications/$name.desktop"
    fi
    if [ -n "$conf" ]; then
        mkdir -p "$dir/etc"
        echo "setting=1" > "$dir/etc/$name.conf"
        echo "/etc/$name.conf" > "$dir/DEBIAN/conffiles"
    fi
    if [ -n "$prerm" ]; then
        # What a maintainer script sees when the real pkexec started dpkg: who it runs as, its
        # environment and its standard input. It also needs a program of /usr/sbin by its bare
        # name, as real maintainer scripts do: with a PATH without it the removal fails.
        cat > "$dir/DEBIAN/prerm" <<PRERM
#!/bin/sh
{
    echo "uid=\$(id -u)"
    echo "stdin=\$(readlink /proc/self/fd/0)"
    env | sort
} > /var/lib/$name.started
command -v start-stop-daemon >/dev/null || { echo "start-stop-daemon is not in PATH=\$PATH" >&2; exit 1; }
exit 0
PRERM
        chmod 0755 "$dir/DEBIAN/prerm"
    fi
    dpkg-deb --build --root-owner-group "$dir" "$WORK/$name.deb" >/dev/null
}

# The notes name their size, as real packages do (dpkg-deb adds none by itself): the test
# compares what the adapter says with this line. The other dummies name none.
build spidercleaner-dummy-notes 1.2.3 "Dummy Notes" "Installed-Size: 42" conf "" icon
build spidercleaner-dummy-addon 0.5 "Dummy Addon" "Depends: spidercleaner-dummy-notes"
build spidercleaner-dummy-solo 2.0-1 "Dummy Solo" "" conf
build spidercleaner-dummy-paint 3.1 "Dummy Paint" ""
build spidercleaner-dummy-late 1.0 "Dummy Late" "Depends: spidercleaner-dummy-paint"
build spidercleaner-dummy-core 1.0 "Dummy Core" "Priority: required"
build spidercleaner-dummy-held 1.0 "Dummy Held" ""
build spidercleaner-dummy-vital 1.0 "Dummy Vital" "Important: yes"
build spidercleaner-dummy-ink 1.0 "Dummy Ink" ""
build spidercleaner-dummy-quill 1.0 "Dummy Quill" "Depends: spidercleaner-dummy-ink"
# A dummy under the name of a real security product, to see the deny list on a real system.
build gufw 0.0.1+dummy "Dummy Firewall" ""

dpkg -i "$WORK/spidercleaner-dummy-notes.deb" "$WORK/spidercleaner-dummy-addon.deb" \
    "$WORK/spidercleaner-dummy-solo.deb" "$WORK/spidercleaner-dummy-paint.deb" \
    "$WORK/spidercleaner-dummy-core.deb" "$WORK/gufw.deb" \
    "$WORK/spidercleaner-dummy-held.deb" "$WORK/spidercleaner-dummy-vital.deb" \
    "$WORK/spidercleaner-dummy-ink.deb" >/dev/null
apt-mark hold spidercleaner-dummy-held >/dev/null
if [ "$EXTRAS" = 1 ]; then
    # For the run with the real pkexec. The first run never touches them.
    build spidercleaner-dummy-pk-keep 1.0 "Dummy Keep" "" conf
    build spidercleaner-dummy-pk-purge 1.0 "Dummy Purge" "" conf prerm
    build spidercleaner-dummy-pk-typed 1.0 "Dummy Typed" ""
    dpkg -i "$WORK/spidercleaner-dummy-pk-keep.deb" "$WORK/spidercleaner-dummy-pk-purge.deb" \
        "$WORK/spidercleaner-dummy-pk-typed.deb" >/dev/null
fi
# spidercleaner-dummy-late.deb stays uninstalled: the test installs it in the middle.
# spidercleaner-dummy-quill.deb too: the stand-in for pkexec installs it in its "race" mode.

id tester >/dev/null 2>&1 || useradd -m -s /bin/sh tester
echo 'tester ALL=(root) NOPASSWD: ALL' > /etc/sudoers.d/spidercleaner-tester
chmod 0440 /etc/sudoers.d/spidercleaner-tester

# The stand-in for pkexec. A container has no polkit and nobody to type a password, so this
# runs its arguments as root the way pkexec does: with a small fixed environment. The test
# proves the exact command that reaches it. It does not prove the password prompt.
if [ -e /usr/bin/pkexec ]; then echo "a real pkexec is installed: refusing to replace it" >&2; exit 2; fi
cat > /usr/bin/pkexec <<'PKEXEC'
#!/bin/sh
PATH=/usr/sbin:/usr/bin:/sbin:/bin; export PATH
printf '%s\n' "$*" >> /tmp/spidercleaner-pkexec.log
case "$(cat /tmp/spidercleaner-pkexec-mode 2>/dev/null)" in
    dismiss) echo "Error executing command as another user: Request dismissed" >&2; exit 126 ;;
    noagent) echo "Error getting authority: Error initializing authority" >&2; exit 127 ;;
    # Another package tool gets in while the password prompt is open: a package that needs
    # the one being removed is installed right before the command starts.
    race) sudo -n /usr/bin/dpkg -i /opt/spidercleaner-dummies/spidercleaner-dummy-quill.deb >/dev/null 2>&1 ;;
esac
exec sudo -n env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin LC_ALL=C "$@"
PKEXEC
chmod 0755 /usr/bin/pkexec

# Flatpak wants a system bus (it asks about parental controls) and a session bus.
mkdir -p /run/dbus
dbus-daemon --system --fork 2>/dev/null || true

FEATURES=""
cat > /tmp/flatpak-setup.sh <<'FLATPAK'
set -eu
cd "$HOME"
arch=$(flatpak --default-arch)
mkdir -p fp/rt/usr fp/rt/files fp/app/files/bin fp/app/export/share/applications
printf '[Runtime]\nname=org.example.Platform\nruntime=org.example.Platform/%s/1\nsdk=org.example.Platform/%s/1\n' "$arch" "$arch" > fp/rt/metadata
echo hello > fp/rt/usr/hello
flatpak build-export --runtime fp/repo fp/rt 1 >/dev/null
printf '[Application]\nname=org.example.SpiderDummy\nruntime=org.example.Platform/%s/1\nsdk=org.example.Platform/%s/1\ncommand=dummy\n' "$arch" "$arch" > fp/app/metadata
printf '#!/bin/sh\necho dummy\n' > fp/app/files/bin/dummy
chmod +x fp/app/files/bin/dummy
printf '[Desktop Entry]\nType=Application\nName=Spider Dummy\nExec=dummy\n' > fp/app/export/share/applications/org.example.SpiderDummy.desktop
flatpak build-export fp/repo fp/app stable >/dev/null
# A second one with another ID, for the installation of all users.
mkdir -p fp/shared/files/bin fp/shared/export
printf '[Application]\nname=org.example.SpiderShared\nruntime=org.example.Platform/%s/1\nsdk=org.example.Platform/%s/1\ncommand=dummy\n' "$arch" "$arch" > fp/shared/metadata
cp fp/app/files/bin/dummy fp/shared/files/bin/dummy
flatpak build-export fp/repo fp/shared stable >/dev/null
flatpak --user remote-add --no-gpg-verify spidercleaner-dummy "$HOME/fp/repo"
flatpak --user install --noninteractive -y spidercleaner-dummy org.example.SpiderDummy >/dev/null 2>&1
flatpak list --app --user --columns=application | grep -qx org.example.SpiderDummy
[ "${EXTRAS:-0}" = 1 ] || exit 0
# A third one whose name and version have letters outside ASCII (written as bytes here, so that
# this file stays ASCII). flatpak takes the shown name from the application's catalogue entry.
shown=$(printf 'Sp\303\257der D\303\274mmy \346\227\245\346\234\254')
mkdir -p fp/umlaut/files/bin fp/umlaut/export fp/umlaut/files/share/app-info/xmls
printf '[Application]\nname=org.example.SpiderUmlaut\nruntime=org.example.Platform/%s/1\nsdk=org.example.Platform/%s/1\ncommand=dummy\n' "$arch" "$arch" > fp/umlaut/metadata
cp fp/app/files/bin/dummy fp/umlaut/files/bin/dummy
printf '<?xml version="1.0" encoding="UTF-8"?>\n<components version="0.8">\n<component type="desktop">\n<id>org.example.SpiderUmlaut.desktop</id>\n<name>%s</name>\n<summary>A dummy</summary>\n<releases><release version="1.0-\303\251" timestamp="1700000000"/></releases>\n</component>\n</components>\n' "$shown" \
    | gzip > fp/umlaut/files/share/app-info/xmls/org.example.SpiderUmlaut.xml.gz
if flatpak build-export fp/repo fp/umlaut stable >/dev/null \
    && flatpak --user install --noninteractive -y spidercleaner-dummy org.example.SpiderUmlaut >/dev/null 2>&1; then
    touch fp/umlaut-installed
fi
# A fourth one that exports an icon, as real applications do. flatpak checks an exported
# picture in a sandbox of its own, which a container may not allow: then without it.
mkdir -p fp/icon/files/bin fp/icon/export/share/icons/hicolor/128x128/apps
printf '[Application]\nname=org.example.SpiderIcon\nruntime=org.example.Platform/%s/1\nsdk=org.example.Platform/%s/1\ncommand=dummy\n' "$arch" "$arch" > fp/icon/metadata
cp fp/app/files/bin/dummy fp/icon/files/bin/dummy
printf '%s' iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAAGUlEQVR42mPQztnwnxLMMGrAqAGjBgwXAwAZQ0YfuVnp+QAAAABJRU5ErkJggg== \
    | base64 -d > fp/icon/export/share/icons/hicolor/128x128/apps/org.example.SpiderIcon.png
if { flatpak build-export fp/repo fp/icon stable >/dev/null 2>&1 \
        || flatpak build-export --disable-sandbox fp/repo fp/icon stable >/dev/null; } \
    && flatpak --user install --noninteractive -y spidercleaner-dummy org.example.SpiderIcon >/dev/null 2>&1; then
    touch fp/icon-installed
fi
FLATPAK
if su tester -c "EXTRAS=$EXTRAS dbus-run-session -- sh /tmp/flatpak-setup.sh"; then
    FEATURES="$FEATURES flatpak-user"
    [ ! -e /home/tester/fp/umlaut-installed ] || FEATURES="$FEATURES flatpak-umlaut"
    [ ! -e /home/tester/fp/icon-installed ] || FEATURES="$FEATURES flatpak-icon"
    # A second dummy for all users, to see a read-only row.
    if flatpak --system remote-add --no-gpg-verify spidercleaner-dummy /home/tester/fp/repo 2>/dev/null \
        && flatpak --system install --noninteractive -y spidercleaner-dummy org.example.SpiderShared >/dev/null 2>&1; then
        FEATURES="$FEATURES flatpak-system"
    fi
else
    echo "NOTE: the dummy Flatpak could not be installed here. The Flatpak steps will not run."
fi

# What the test asks for before it does anything.
echo "throwaway test container for SpiderCleaner:$FEATURES" > /etc/spidercleaner-throwaway

cp "$BINARY" /usr/local/bin/spidercleaner-real-test
chmod 0755 /usr/local/bin/spidercleaner-real-test
# shellcheck disable=SC1091
. /etc/os-release
echo "=== $PRETTY_NAME, features:$FEATURES"
run_tests() {
    # The user's own shell expands HOME.
    # shellcheck disable=SC2016
    su tester -c 'cd "$HOME" && SPIDERCLEANER_REAL_TESTS=throwaway-machine dbus-run-session -- /usr/local/bin/spidercleaner-real-test --nocapture --test-threads=1 '"$TEST_ARGS"
}
run_tests
[ "$EXTRAS" = 1 ] || exit 0

# ---- The second run: the real pkexec, a real polkitd, the shipped action. ----
echo "=== $PRETTY_NAME, the real pkexec"
[ -f /policy ] || { echo "the action file is not mounted at /policy" >&2; exit 2; }
rm -f /usr/bin/pkexec /tmp/spidercleaner-pkexec.log /tmp/spidercleaner-pkexec-mode
apt-get install -y -qq --no-install-recommends polkitd pkexec python3 python3-dbus python3-gi >/dev/null
dpkg -S /usr/bin/pkexec
dpkg-query -W polkitd pkexec
ls -l /usr/bin/pkexec
# The action, where the Debian package of SpiderCleaner installs it.
install -m 0644 /policy /usr/share/polkit-1/actions/io.spidercleaner.desktop.policy

# The rule of this container. It answers only for the tester and only for SpiderCleaner's
# action: "yes" and "no" decide, anything else leaves the action's own auth_admin in force,
# and then an agent must answer. It also writes down every question polkit put to it for the
# tester, with the command line, so the test can see which action polkit chose.
mkdir -p /var/lib/spidercleaner-polkit
chown polkitd /var/lib/spidercleaner-polkit
echo ask > /etc/spidercleaner-polkit-answer
cat > /etc/polkit-1/rules.d/00-spidercleaner-test.rules <<'RULE'
polkit.addRule(function(action, subject) {
    if (subject.user != "tester") {
        return polkit.Result.NOT_HANDLED;
    }
    var answer = "ask";
    if (action.id == "io.spidercleaner.desktop.run-dpkg") {
        answer = polkit.spawn(["/bin/cat", "/etc/spidercleaner-polkit-answer"]).replace(/\s+$/, "");
    }
    polkit.spawn(["/bin/sh", "-c", "printf '%s\\n' \"$1\" >> /var/lib/spidercleaner-polkit/asked.log", "sh",
        action.id + "\t" + action.lookup("command_line") + "\t" + answer]);
    if (action.id == "io.spidercleaner.desktop.run-dpkg" && answer == "yes") {
        return polkit.Result.YES;
    }
    if (action.id == "io.spidercleaner.desktop.run-dpkg" && answer == "no") {
        return polkit.Result.NO;
    }
    return polkit.Result.NOT_HANDLED;
});
RULE
chmod 0644 /etc/polkit-1/rules.d/00-spidercleaner-test.rules

# An administrator with a password, as polkit's auth_admin wants one. The password is made
# here, lives only in this container and is typed by the terminal agent of the test.
usermod -aG sudo tester
password=$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')
echo "tester:$password" | chpasswd
printf '%s\n' "$password" > /home/tester/.spidercleaner-test-password
chown tester /home/tester/.spidercleaner-test-password
chmod 0600 /home/tester/.spidercleaner-test-password

# The two agents of the test. "cancel" answers every request the way a dialog does when the
# person presses Cancel. "typed" and "wrong" run polkit's own terminal agent (pkttyagent) on a
# terminal of their own and type the password, or a wrong one.
mkdir -p /usr/local/lib/spidercleaner
cat > /usr/local/lib/spidercleaner/agent.py <<'AGENT'
import os
import re
import signal
import sys
import time

mode, pid = sys.argv[1], int(sys.argv[2])
# An agent that got stuck must not hold the test for ever: after this time it ends, polkit
# sees it go, and pkexec ends with "Not authorized".
signal.alarm(120)


def say(text):
    print("    agent (" + mode + "): " + text, file=sys.stderr, flush=True)


if mode == "cancel":
    import dbus
    import dbus.mainloop.glib
    import dbus.service
    from gi.repository import GLib

    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SystemBus()
    AGENT_INTERFACE = "org.freedesktop.PolicyKit1.AuthenticationAgent"
    PATH = "/org/spidercleaner/TestAgent"

    class Cancelled(dbus.DBusException):
        _dbus_error_name = "org.freedesktop.PolicyKit1.Error.Cancelled"

    class Agent(dbus.service.Object):
        @dbus.service.method(AGENT_INTERFACE, in_signature="sssa{ss}sa(sa{sv})", out_signature="")
        def BeginAuthentication(self, action_id, message, icon, details, cookie, identities):
            say("asked for " + action_id + ": " + message)
            raise Cancelled("dismissed by the test agent")

        @dbus.service.method(AGENT_INTERFACE, in_signature="s", out_signature="")
        def CancelAuthentication(self, cookie):
            pass

    agent = Agent(bus, PATH)
    with open("/proc/%d/stat" % pid) as stat:
        start = int(stat.read().rsplit(")", 1)[1].split()[19])
    authority = dbus.Interface(
        bus.get_object("org.freedesktop.PolicyKit1", "/org/freedesktop/PolicyKit1/Authority"),
        "org.freedesktop.PolicyKit1.Authority",
    )
    subject = ("unix-process", {"pid": dbus.UInt32(pid), "start-time": dbus.UInt64(start)})
    authority.RegisterAuthenticationAgent(subject, "C", PATH)
    print("registered", flush=True)
    GLib.MainLoop().run()
else:
    import pty

    if mode == "typed":
        with open(sys.argv[3]) as secret:
            password = secret.read().strip()
    else:
        password = "not-the-password"
    registered, notify = os.pipe()
    child, terminal = pty.fork()
    if child == 0:
        os.close(registered)
        os.set_inheritable(notify, True)
        os.execv("/usr/bin/pkttyagent", ["pkttyagent", "--process", str(pid), "--notify-fd", str(notify)])
    os.close(notify)
    os.read(registered, 1)  # pkttyagent closes its end when it is registered
    print("registered", flush=True)
    seen = b""
    chosen = False
    typed = False
    while True:
        try:
            data = os.read(terminal, 4096)
        except OSError:
            break
        if not data:
            break
        seen += data
        for line in data.decode(errors="replace").replace("\r", "").split("\n"):
            if line.strip() and password not in line:
                say("terminal: " + "".join(c for c in line if c.isprintable()))
        if not chosen and b"Choose identity" in seen:
            # More than one administrator on this system (Ubuntu's image has the user "ubuntu"):
            # the agent lists them, and the tester is the one whose password we know.
            line = re.search(rb"(\d+)\.\s+(?:[^\r\n]*\()?tester\)?\s*[\r\n]", seen)
            time.sleep(1)
            os.write(terminal, (line.group(1) if line else b"1") + b"\n")
            chosen = True
            say("chose the tester")
        if not typed and b"Password:" in seen:
            # The agent prints the prompt first and then stops the echo and throws away what
            # was typed before that. A person is slower than that, and so is this.
            time.sleep(1)
            os.write(terminal, password.encode() + b"\n")
            typed = True
            say("typed the password" if mode == "typed" else "typed a wrong password")
AGENT

# The system bus has been running since before polkit was installed: it reads its settings again.
kill -HUP "$(cat /run/dbus/pid)"
polkitd=/usr/lib/polkit-1/polkitd
[ -x "$polkitd" ] || polkitd=/usr/libexec/polkitd
"$polkitd" --no-debug >/tmp/polkitd.log 2>&1 &
tries=0
until pkaction --verbose --action-id io.spidercleaner.desktop.run-dpkg >/tmp/pkaction.txt 2>&1; do
    tries=$((tries + 1))
    [ "$tries" -lt 30 ] || { cat /tmp/pkaction.txt /tmp/polkitd.log >&2; echo "polkitd does not know the action" >&2; exit 1; }
    sleep 1
done
cat /tmp/pkaction.txt
grep -q 'org.freedesktop.policykit.exec.path -> /usr/bin/dpkg' /tmp/pkaction.txt

# A password can only be checked here when polkit's helper is setuid root (polkit 124 and 126:
# Ubuntu 24.04, Debian 13). polkit 127 (Ubuntu 26.04) starts the helper through a systemd
# socket, and this container has no systemd: there the two steps that type a password do not
# run, and the test says so.
helper=/usr/lib/polkit-1/polkit-agent-helper-1
[ -e "$helper" ] || helper=/usr/libexec/polkit-agent-helper-1
ls -l "$helper"
if [ -u "$helper" ]; then
    FEATURES="$FEATURES polkit-password"
else
    echo "NOTE: polkit's password helper is not setuid here (it needs systemd). The steps that type a password will not run."
fi

echo "throwaway test container for SpiderCleaner:$FEATURES real-pkexec" > /etc/spidercleaner-throwaway
status=0
run_tests || status=$?
echo "--- what polkit asked the rule of this container:"
cat /var/lib/spidercleaner-polkit/asked.log 2>/dev/null || echo "(nothing)"
[ "$status" = 0 ] || { echo "--- polkitd said:"; cat /tmp/polkitd.log; }
exit "$status"
