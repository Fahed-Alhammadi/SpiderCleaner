# spidercleaner-adapter-linux

SpiderCleaner's adapter for Linux. It lists applications and starts the system's own uninstall for one of
them. It never deletes, moves or writes a file itself.

The design is in `docs/architecture.md`, section 13. This file says what is built, what was tested how, and
what is not.

## What it does

| Found | Listed as | Uninstall |
| --- | --- | --- |
| A Debian package that owns a shown desktop file in `/usr/share/applications` | `Deb`, for all users, ID = package name | apt is asked what a removal takes along, then `dpkg --remove` or `--purge` runs through the system's password prompt |
| The same, but essential, protected, or of priority `required`, `important` or `standard`, or apt warns that the system needs it (`Important: yes`) | read-only | no |
| The same, but on hold (`apt-mark hold`, status `hi`) | read-only | no |
| The same, but on the deny list (`deny.rs`) | read-only | no |
| The same, but apt says a removal would take anything else along | read-only | no |
| A Flatpak of the user's own installation | `Flatpak`, for this user | `flatpak uninstall --user`, no password |
| A Flatpak for all users, or two branches of one ID | read-only | no |
| A snap | read-only | no |

The commands, exactly:

```
/usr/bin/dpkg-query -W -f '${binary:Package}\t${Version}\t${db:Status-Abbrev}\t${Essential}\t${Protected}\t${Priority}\t${Maintainer}\t${Installed-Size}\n'
/usr/bin/dpkg-query -S '/usr/share/applications/*.desktop'
/usr/bin/dpkg-query -W -f '${db:Status-Abbrev}\t${Version}\n' <package>  (the look after an uninstall)
/usr/bin/apt-get -s -o APT::Get::AutomaticRemove=false -o APT::Get::Purge=false remove <package>   (simulation, no rights)
/usr/bin/apt-get -s -o APT::Get::AutomaticRemove=false purge <package>                             (the same for a purge)
/usr/bin/flatpak list --app --columns=application,name,version,branch,arch,installation,size
/usr/bin/snap list --color=never --unicode=never

/usr/bin/pkexec /usr/bin/dpkg --remove|--purge <package>
/usr/bin/flatpak uninstall --user --noninteractive -y <id>/<arch>/<branch>
```

**apt answers, dpkg acts.** apt knows what a removal would take along, so it is asked, without rights. The
removal itself is done by dpkg, because `dpkg --remove` removes the one named package or nothing: when another
package needs it, dpkg refuses. `apt-get -y remove` would take that other package along. This matters because
the password prompt sits between the last question and the run, and can stay open for any length of time.

Only the last two change anything. No shell, no `PATH`, and the environment is `LC_ALL=C`. `flatpak` and
`snap` also get `HOME`, `XDG_DATA_HOME`, `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS`, so they find the
user's own installation. `pkexec` gets none of these. `flatpak` alone runs with `LC_ALL=C.UTF-8`: in the
plain C locale it prints every letter outside ASCII as `?` (a real run showed "Sp?der D?mmy" for
"Spïder Dümmy").

What the real `pkexec` ends with, and what the adapter answers (real runs with polkit 124, 126 and 127):

| pkexec | When | Answer |
| --- | --- | --- |
| 126 | An agent answered as a pressed Cancel | cancelled |
| 127, "Not authorized" | A wrong password, a closed terminal prompt, or a rule of the administrator that says no | failed: "the password was not accepted, or this account may not act as an administrator" |
| 127, "authentication agent" | No polkit agent in the session and no terminal | failed: "no polkit agent is running in this session" |
| 127, anything else | | failed: "could not show its password prompt, or it refused the request" |

In all four pkexec says that dpkg was not started. The adapter does not take its word for it: it asks
`dpkg-query` for the state of the package once more and compares it with the list it read at the start.

| State of the package after 126 or 127 | Answer |
| --- | --- |
| As before | 126: cancelled. 127: failed, with "Nothing was changed". |
| Not installed any more | failed: "the package is not installed any more ... another program may have removed it. Not verified." |
| Still installed, but a status letter or the version differs (`ii` to `ri` or `hi`, `1.0` to `1.1`, for example) | failed: "dpkg's record of the package changed meanwhile (its state is ... now and was ..., its version is ... now and was ...) ... Not verified." |
| Could not be read | failed: "The system could not be asked whether the package is unchanged ... Not verified." Never a cancel, never "Nothing was changed". |

The last three were seen only with scripted tools (`tests/logic.rs`). In the real runs the state was always
as before.

The same question is asked when pkexec is not installed or may not be started. The answer is then a failure
without an exit code, and it says "Nothing was changed" only when dpkg names the package as before.
"As before" means the three status letters and the version, letter for letter, as dpkg wrote them in the
list (`Reading.states`) and in its answer now. A hold, a removal note, a half-done state, the mark
"reinstall required" and another version are each a change. An answer without both fields is not readable.
The files of the package are not compared.

Rules that the tests hold:

- A package name must fit `[a-z0-9][a-z0-9+.-]+` with an optional `:architecture`. Anything else is not
  listed, so no argument can start with `-`.
- An uninstall needs a preview from `prepare_uninstall` that is at most five minutes old. It is used once.
- Right before the real run apt is asked again. If the answer is not the same, nothing is started.
- A package is on the system by the second letter of its dpkg status. `hi` (on hold) and `ri` (removal
  wanted, still installed) are listed. Only `n` and `c` are not.
- apt's own warnings in the simulation count: "essential packages will be removed" and "held packages will
  be changed" make the package read-only.
- A simulation in which apt printed an error, or could not read one of its settings files, is not relied on:
  no preview, with a sentence that says why.
- After a removal the whole list of packages is read again. If anything but the one package went away since
  the list before the prompt, the answer is not `Succeeded`: it names the others and says "Not verified".
- Unused dependencies stay. `--auto-remove` is never passed, `APT::Get::AutomaticRemove=false` is set for the
  simulation, and dpkg never takes a dependency along.
- Flatpak never gets `--delete-data`. What the application left in `~/.var/app/<id>` is for the engine.
- `Succeeded` is answered only when the tool ended with 0 and dpkg or flatpak, asked again, no longer has
  the application. The engine's new list still decides.
- A tool that is missing means "none of that kind". A tool that fails makes the list incomplete.

## Icons

`icon()` answers with the picture of an application of the last list, as PNG or SVG, or with none. It starts
no tool and changes nothing.

- A package: the `Icon=` line of its desktop file. A Flatpak: its application ID. A snap: no picture.
- A name (no `/`, no `..`) is looked for in the `hicolor` theme of `~/.local/share/icons`,
  `~/.local/share/flatpak/exports/share/icons`, `/var/lib/flatpak/exports/share/icons` and
  `/usr/share/icons`, in this order. In each: the PNG of 128, 256, 96, 64 and 48 pixels, then the scalable
  SVG. Last `/usr/share/pixmaps`, PNG then SVG. That is 26 files at most.
- An `Icon=` with a path is read only when it ends in `.png` or `.svg` and has no `..`.
- The first file that is a PNG or an SVG of at most 256 KiB is the answer. A larger file, another format
  (XPM, for example) or a file that cannot be read is passed over.
- The reader (`real::RealIconFiles`) follows links, because icon themes are full of them. It reads plain
  files only, never more than the limit and one byte, and never waits for a pipe or a device.

## Sizes

`size()` answers with how much room an application of the last list takes, or with none. It starts no tool
and reads no file: the two list commands above already carry the number, and the adapter remembers it at
every `inventory()`.

- A package: its `Installed-Size`, the eighth field of the dpkg list, in units of 1024 bytes. That is the
  estimate of whoever built the package, not a count of the files on the disk. An empty field, 0, anything
  but a plain number and a number too large to be bytes are "not known".
- A Flatpak: the `size` column, the seventh. flatpak prints it for people with GLib's `g_format_size`:
  `512 bytes`, then one decimal and a decimal unit, `4.1 kB`, `1.5 MB`, `3.2 GB`, up to `EB`, with a no-break
  space before the unit. Only these forms are read. A decimal comma, `MiB`, a `?` for the space (what the
  plain C locale prints) or any other text is "not known". **The number is rounded by flatpak**: `1.5 MB`
  is read as 1500000 bytes and can be 50000 bytes off.
- Two branches or architectures of one Flatpak ID are added up. If one of them has no readable size, the
  answer is the sum of the others and says that it is not complete.
- A snap: no size.
- The parsers stay strict about the number of fields: a dpkg row needs eight, a Flatpak row seven. A size
  that cannot be read never takes an application out of the list.

## Files

- `src/icons.rs`: the list of files an icon can be in. Pure functions.

- `src/parse.rs`: reads what the tools print. Pure functions.
- `src/adapter.rs`: `LinuxAdapter`, the logic over `LinuxPorts`.
- `src/deny.rs`: the deny list.
- `src/real.rs`: the binding to the real system. Release builds for Linux only.
- `tests/logic.rs`: the logic against scripted output and made-up folders. Every build.
- `tests/polkit.rs`: keeps the polkit action from getting weaker.
- `tests/real_linux.rs`, `tests/real/`: the real tests. Throwaway containers only.
- `polkit/io.spidercleaner.desktop.policy`: the polkit action. The Debian package installs it; an AppImage cannot.

## Tests

```bash
cargo test -p spidercleaner-adapter-linux            # logic, any system, starts no program
sh crates/adapter-linux/tests/real/run.sh            # real tests, needs Docker
```

`run.sh` builds the release test binary in an `ubuntu:24.04` container (or takes one built before:
`PREBUILT=<path>`) and runs it in one container each of `ubuntu:26.04`, `ubuntu:24.04` and `debian:13`,
named `spidercleaner-real-<image>`, removed afterwards. In the container `in-container.sh` builds dummy
packages with `dpkg-deb`, makes a normal user, and builds and installs dummy Flatpaks from a local
repository (one has a name with letters outside ASCII, one exports an icon). One dummy package ships a
picture in `/usr/share/icons/hicolor/128x128/apps` and names its size (`Installed-Size: 42`). The test runs as the normal user, twice:

1. **With a stand-in for `pkexec`**, a script that runs its arguments as root. It can play another package
   tool that gets in while the prompt is open.
2. **With the real `pkexec`.** The stand-in is removed, `polkitd` and `pkexec` are installed from the
   distribution, the action file of this crate is installed where the Debian package puts it, and
   `polkitd` is started. A rule that exists only in the container answers for the tester and for
   SpiderCleaner's action: yes, no, or nothing. With "nothing" the action's own `auth_admin` is in force and
   an agent must answer. The test has two: one that answers every request as a pressed Cancel, and polkit's
   own terminal agent (`pkttyagent`) on a terminal of its own, which types the password of the tester.
   `pkexec` is setuid: the container must not run with no-new-privileges (Docker's default is fine).

**Never run the real test binary on a computer you use.** It returns at once unless
`SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set and `/etc/spidercleaner-throwaway` exists, and it stops
when `/.dockerenv` is missing.

What the real test shows on each of the three systems:

- The list from the real `dpkg-query` and the real desktop files, with the dummy that has priority
  `required` and the dummy named like a firewall product read-only.
- A package that another one depends on is refused by the real simulation.
- A removal through the engine: preview, plan, run, verified by a new list. Settings in `/etc` stay.
- A package installed between the preview and the run stops the uninstall (`PreviewChanged`).
- A package on hold is listed and refused. A package marked `Important: yes` is refused by apt's own warning.
- A settings file of apt that only root can read: no preview while it is there.
- A package that needs the target is installed by the stand-in for `pkexec` right before the command starts
  (what another tool could do while a person types the password): dpkg refuses with exit code 1, both
  packages stay, and the answer is a failure with dpkg's own sentence.
- A purge removes the settings in `/etc` too.
- After dpkg's refusal the package is in the state `ri`, the answer says so, and `apt-get -s upgrade`,
  `dist-upgrade` and `autoremove` would not remove it.
- A Flatpak named "Spïder Dümmy 日本" with the version "1.0-é" is listed with exactly these letters.
- Sizes: the dummy package that names `Installed-Size: 42` has 43008 bytes, a dummy without the field has
  none. The size of each dummy Flatpak is compared with the plain number of `flatpak info --show-size`:
  the two differ by the rounding only.
- **The real `pkexec`** (second run): the adapter's remove and purge of a dummy package through the setuid
  `/usr/bin/pkexec` with the rule saying yes; refused with 127 when the rule says no; 127 with no agent;
  cancelled (126) with the agent that presses Cancel; and, on Debian 13 and Ubuntu 24.04, a wrong password
  (127) and the right password typed into polkit's terminal agent (dpkg runs). The rule writes down every
  question polkit put to it: each one was for `io.spidercleaner.desktop.run-dpkg`, never for pkexec's
  general action, with the command line `/usr/bin/dpkg --remove|--purge <dummy>`. The dummy's own `prerm`
  script writes down how it was started: as root, standard input `/dev/null`, `LC_ALL=C`, `HOME=/root`,
  `PKEXEC_UID` of the tester, a `PATH` with `/usr/sbin`, nothing of the user's session.
- `flatpak uninstall --user` through the engine, the leftover `~/.var/app/<id>` found by the
  exact-identifier rule on a real home folder, moved to the recovery folder and restored.

What it does **not** show:

- **The graphical password dialog of a desktop** (GNOME Shell, KDE, polkit-gnome). A container has no
  desktop session. The Cancel answer comes from a test agent that answers the way such a dialog does when
  the person presses Cancel, not from a dialog.
- **A typed password on Ubuntu 26.04.** polkit 127 starts its password helper through a systemd socket, and
  the container has no systemd. The two password steps print "NOT RUN" there. The other steps run.
- **Snap in the containers.** There is no snapd in a container, so the real test only sees "no snap tool".
  The parser is tested with the real output of snap 2.78, recorded on 2026-12-25 from Ubuntu 26.04.1 and
  Ubuntu 24.04.5 in throwaway virtual machines (`src/parse.rs`, `REAL_SNAP_LIST`): eleven snaps from the
  store, one disabled, one in devmode, one classic, one installed from a file, one on a long branch, and
  the answer with no snap at all. A desktop's own set (Firefox, the app store) was not recorded.
- **Flatpak sandbox triggers.** `bwrap` cannot make a namespace in the container and prints a warning.
  Install and uninstall work all the same.
- **A multi-architecture package with a desktop file.** Scripted only.

## The polkit action

`pkexec` works without any file of ours. polkit then uses its own rule for every program
(`org.freedesktop.policykit.exec`): an administrator types a password, the answer is not kept, and the
prompt says that `/usr/bin/dpkg` is to be run as the super user.

`polkit/io.spidercleaner.desktop.policy` only changes the words of that prompt. It asks for the same thing
(`auth_admin` three times, never `auth_admin_keep`). `scripts/release-check-deb.sh` installs the package
in a container, starts a real `polkitd` and asks it with `pkaction --verbose`: see `docs/releasing.md` for
where that ran. An XML comment must not hold two hyphens in a row, or polkitd drops the whole file
silently. A test in `tests/polkit.rs` reads the file for that.

**What shipping it means.** polkit finds the action by the path of the program. Once the
file is installed, it is used for every `pkexec /usr/bin/dpkg` on that computer, also when another program
starts it. That is why its text describes dpkg and does not say "SpiderCleaner uninstalls an
application": such a sentence would be shown for other programs' requests too. If the prompt should name
SpiderCleaner and the application, the clean way is a small helper of our own that root owns, that takes
only `remove|purge <package>`, and that the action names instead of dpkg. That is a new program with
root rights and is not built. Taking the file out of the package again is one block in
`tauri.conf.json` (`bundle > linux > deb > files`): nothing is lost but the wording.

How a build gets the file:

- **Debian package:** it belongs in `/usr/share/polkit-1/actions/io.spidercleaner.desktop.policy`, owned by
  root, mode 0644. It is an entry in `bundle > linux > deb > files` of `desktop/src-tauri/tauri.conf.json`,
  and `scripts/release-check-deb.sh` checks the built package for it.
- **AppImage:** it cannot. An AppImage is one file that the user starts. It has no install step and no
  rights to write below `/usr/share`. Then polkit's own rule applies: the uninstall works the same, and the
  prompt names `/usr/bin/dpkg` in the system's own words.
- **No polkit agent** (a bare window manager, a remote shell): `pkexec` ends with 127. The adapter answers
  "failed, nothing was changed" with the reason. **No `pkexec` at all:** the same, without starting anything.
- **Started from a terminal, with no polkit agent in the session:** `pkexec` asks for the password in that
  terminal (its own text agent), and the window waits until it is answered there.

## Known limits

- The simulation and the run are two steps, and the password prompt lies between them. What closes that gap
  is the choice of dpkg for the run: it cannot take a second package. What stays open: dpkg does not know
  apt's own protection of a package (`Important: yes`), so a package that gets that mark while the prompt is
  open would still be removed.
- A removal that dpkg refused leaves the package in the state `ri` (`pi` after a refused purge): dpkg
  remembers that its removal was wanted. It stays installed and listed, and the result of the failed
  uninstall says so. SpiderCleaner cannot take the mark back without rights, and does not ask for a
  second password to do it.
- A package that is only unpacked or half configured (`iU`, `iF`) is listed like an installed one. Whether
  its removal works is up to dpkg.
- An application is a package with a desktop file directly in `/usr/share/applications`. Files in
  subfolders, links, and packages without a desktop file are not listed.
- A desktop file that is a link is not followed, so its package is not listed.
- Icons: only the `hicolor` theme and `/usr/share/pixmaps` are asked, not the theme of the desktop. A data
  folder moved with `XDG_DATA_HOME` or `XDG_DATA_DIRS` is not followed. An `Icon=` name with a file ending
  (`notes.png`), an XPM picture and a snap give no picture. For a package with several desktop
  files the icon of the first by name is used. On processors other than x86-64 and 64-bit ARM the reader opens
  a file after looking at it, without the flag that keeps an open from waiting: a pipe swapped in between
  the two steps could hold that one read.
- Sizes: a package's size is its own estimate and can be far from what is on the disk; data the
  application wrote later is never in it. A Flatpak's size is rounded to one decimal of its unit, and it
  is the application alone, without its runtime. The Flatpak forms for less than 1000 bytes and for `GB`
  and more are read as GLib's source writes them; the real runs showed `kB` and `MB` only.
- When `flatpak` or `snap` is installed and fails (snapd stopped, for example), the whole list is
  incomplete, and an uninstall then cannot be verified by the engine.
- A package that apt would only remove together with others shows as blocked in the list only after its
  detail or a preview was asked for. Before that the list does not know.
- The deny list names the session packages of GNOME, KDE Plasma, Xfce, Cinnamon, MATE, LXQt, LXDE, Budgie,
  Unity and UKUI, the login screens and the display servers (names looked up in the archives of Debian 13,
  Ubuntu 24.04 and Ubuntu 26.04). It is still best effort: tiling window managers (sway, labwc and the
  like) and products of other vendors are not named.
- `pkexec` exit code 126 is reported as "cancelled". In the real runs polkit used it only for a pressed
  Cancel. A person who is not allowed, or who types a wrong password in a terminal prompt, gets 127 and a
  failure. How many wrong passwords a graphical dialog takes before it gives up was not seen.
