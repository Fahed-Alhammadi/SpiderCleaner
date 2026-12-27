//! Reads what the system's tools print. Pure functions over text: nothing here starts a
//! program or opens a file.
//!
//! Every value that later becomes an argument of a command (a package name, a Flatpak
//! reference) is checked against a strict form here. What does not fit is left out, so it can
//! never reach a command line.

use spidercleaner_platform::QueryError;

/// The longest name, version or publisher kept for showing.
const MAX_TEXT_CHARS: usize = 200;

/// Text for showing: no control characters, no white space around it, not longer than
/// [`MAX_TEXT_CHARS`]. `None` when nothing is left.
pub(crate) fn shown_text(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let text: String = cleaned.trim().chars().take(MAX_TEXT_CHARS).collect();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

/// A message from a program's error output: no control characters but line ends, at most 2000
/// characters.
pub(crate) fn shown_message(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    cleaned.trim().chars().take(2000).collect()
}

fn lower_or_digit(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit()
}

/// A Debian package name as dpkg and apt write it: `[a-z0-9][a-z0-9+.-]+`, with an optional
/// `:architecture`. Nothing that fits can start with `-`, so it can never be read as an option.
pub(crate) fn valid_package(name: &str) -> bool {
    let (base, arch) = match name.split_once(':') {
        Some((base, arch)) => (base, Some(arch)),
        None => (name, None),
    };
    let base_ok = (2..=128).contains(&base.len())
        && lower_or_digit(base.as_bytes()[0])
        && base
            .bytes()
            .all(|b| lower_or_digit(b) || matches!(b, b'+' | b'.' | b'-'));
    let arch_ok = arch.is_none_or(|arch| {
        (1..=32).contains(&arch.len())
            && lower_or_digit(arch.as_bytes()[0])
            && arch.bytes().all(|b| lower_or_digit(b) || b == b'-')
    });
    base_ok && arch_ok
}

/// The name without its architecture.
pub(crate) fn bare_package(name: &str) -> &str {
    name.split_once(':').map_or(name, |(base, _)| base)
}

/// One row of `dpkg-query -W` for a package that is on the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DpkgRow {
    pub package: String,
    pub version: String,
    /// The version exactly as dpkg wrote it, for comparing two answers of dpkg.
    pub raw_version: String,
    /// The status letters as dpkg wrote them (`ii `, `hi `, `ri `, `iHR` ...), without the
    /// space at the end. Kept whole so that a later answer can be compared with this one.
    /// A first letter `r` or `p` is what a refused `dpkg --remove` or `--purge` leaves.
    pub status: String,
    /// The package is on hold (`apt-mark hold`): the first letter of its status is `h`.
    pub held: bool,
    pub essential: bool,
    pub protected: bool,
    pub priority: String,
    pub maintainer: Option<String>,
    /// What the package says it takes on the disk, in bytes: its `Installed-Size` (dpkg
    /// writes it in units of 1024 bytes) times 1024. It is the estimate of whoever built the
    /// package, not a count of the files. `None` when the field is empty, is not a plain
    /// number, is 0 or does not fit.
    pub installed_bytes: Option<u64>,
}

/// The format the list is asked in. dpkg-query itself turns `\t` and `\n` into a tab and a line
/// end: the text is passed as one argument, not through a shell.
pub(crate) const DPKG_LIST_FORMAT: &str = "${binary:Package}\\t${Version}\\t${db:Status-Abbrev}\\t${Essential}\\t${Protected}\\t${Priority}\\t${Maintainer}\\t${Installed-Size}\\n";

/// The packages that are on the system. The status has three letters: what is wanted (`i`
/// install, `h` hold, `r` remove, `p` purge), what is there, and an error mark. Only the
/// second letter says whether the package is there: `n` (not installed) and `c` (removed,
/// settings kept) are left out, everything else is on the system. So a package on hold (`hi`)
/// and one whose removal was asked for and refused (`ri`) are listed. A row whose name does
/// not fit [`valid_package`] is left out too. A row that does not have the eight fields, or
/// has no status, is an answer that cannot be understood. The last field, the size, is the one
/// that may say nothing: see [`installed_bytes`].
pub(crate) fn dpkg_list(text: &str) -> Result<Vec<DpkgRow>, QueryError> {
    let mut rows = Vec::new();
    for line in text.lines().filter(|l| !l.is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [
            package,
            version,
            status,
            essential,
            protected,
            priority,
            maintainer,
            installed_size,
        ] = fields[..]
        else {
            return Err(QueryError::BadAnswer(
                "a row of dpkg-query does not have eight fields".to_owned(),
            ));
        };
        let [wanted, present, ..] = status.as_bytes() else {
            return Err(QueryError::BadAnswer(
                "a row of dpkg-query has no status".to_owned(),
            ));
        };
        if matches!(present, b'n' | b'c') || !valid_package(package) {
            continue;
        }
        let raw_version = version;
        let Some(version) = shown_text(raw_version) else {
            continue;
        };
        rows.push(DpkgRow {
            package: package.to_owned(),
            version,
            raw_version: raw_version.to_owned(),
            status: status.trim_end().to_owned(),
            held: *wanted == b'h',
            essential: essential.trim() == "yes",
            protected: protected.trim() == "yes",
            priority: priority.trim().to_ascii_lowercase(),
            // "Name <address>": the address is not shown.
            maintainer: shown_text(maintainer.split('<').next().unwrap_or("")),
            installed_bytes: installed_bytes(installed_size),
        });
    }
    Ok(rows)
}

/// A number written with the digits 0 to 9 only, at most `max_digits` of them, without a
/// zero in front (but `0` itself). No sign, no space, no other kind of digit.
fn plain_number(text: &str, max_digits: usize) -> Option<u64> {
    let plain = (1..=max_digits).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text.len() == 1 || !text.starts_with('0'));
    plain.then(|| text.parse().ok()).flatten()
}

/// The `Installed-Size` of a package as bytes. dpkg writes a whole number of units of 1024
/// bytes, and nothing at all for a package that does not name its size. Empty, anything that
/// is not a plain number, 0 and a number too large to be bytes are all "not known": `None`.
pub(crate) fn installed_bytes(field: &str) -> Option<u64> {
    plain_number(field.trim(), 20)?
        .checked_mul(1024)
        .filter(|bytes| *bytes > 0)
}

/// The format of the question about when each package's files were last written. dpkg keeps
/// no install date. `db-fsys:Last-Modified` (dpkg 1.19.3 and later) is the time, in seconds
/// since 1970, at which dpkg last wrote the package's list of files: the install or the last
/// update. An older dpkg prints nothing for the field.
pub(crate) const DPKG_DATES_FORMAT: &str = "${binary:Package}\\t${db-fsys:Last-Modified}\\n";

/// The answer to [`DPKG_DATES_FORMAT`] as (package, milliseconds since 1970). This is for
/// showing only, so it is read leniently: a row that is not a name, a tab and a plain number
/// of seconds is left out, and never makes the answer an error.
pub(crate) fn dpkg_dates(text: &str) -> Vec<(String, u64)> {
    text.lines()
        .filter_map(|line| {
            let (package, seconds) = line.split_once('\t')?;
            let ms = plain_number(seconds.trim_end(), 11)?.checked_mul(1000)?;
            valid_package(package).then(|| (package.to_owned(), ms))
        })
        .collect()
}

/// The folder whose desktop files make a package an application.
pub(crate) const DESKTOP_DIR: &str = "/usr/share/applications/";
pub(crate) const DESKTOP_PATTERN: &str = "/usr/share/applications/*.desktop";

/// The lines of `dpkg-query -S '/usr/share/applications/*.desktop'` as (package, file name).
/// Left out: a diversion, a file that more than one package owns, a file in a folder below, a
/// name that is not a package name.
pub(crate) fn desktop_owners(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((owner, path)) = line.split_once(": /") else {
            continue;
        };
        if owner.starts_with("diversion ") || owner.contains(',') || !valid_package(owner) {
            continue;
        }
        let path = format!("/{path}");
        let Some(file) = path.strip_prefix(DESKTOP_DIR) else {
            continue;
        };
        let plain = !file.contains('/')
            && file.len() > ".desktop".len()
            && file.len() <= 255
            && file.ends_with(".desktop")
            && !file.starts_with('.')
            && !file.chars().any(char::is_control);
        if plain {
            out.push((owner.to_owned(), file.to_owned()));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// What a desktop file says, as far as the list needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DesktopEntry {
    /// `Type=Application`, and neither `NoDisplay=true` nor `Hidden=true`.
    pub shown_application: bool,
    /// The `Name=` without a language.
    pub name: Option<String>,
    /// The `Icon=` as written: the name of an icon or the path of a picture file. Not
    /// checked here: `icons::candidates` decides what it may stand for. `None` when it is
    /// empty or longer than [`MAX_ICON_BYTES`].
    pub icon: Option<String>,
}

/// The longest `Icon=` that is kept, in bytes: the longest file name Linux has.
const MAX_ICON_BYTES: usize = 255;

/// Reads the `[Desktop Entry]` group. `None` when the file has none.
pub(crate) fn desktop_entry(bytes: &[u8]) -> Option<DesktopEntry> {
    let text = String::from_utf8_lossy(bytes);
    let mut in_group = false;
    let mut seen = false;
    let (mut kind, mut no_display, mut hidden, mut name, mut icon) = (None, None, None, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            seen |= in_group;
            continue;
        }
        if !in_group || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let slot = match key.trim() {
            "Type" => &mut kind,
            "NoDisplay" => &mut no_display,
            "Hidden" => &mut hidden,
            "Name" => &mut name,
            "Icon" => &mut icon,
            _ => continue,
        };
        // The first one counts.
        slot.get_or_insert_with(|| value.trim().to_owned());
    }
    if !seen {
        return None;
    }
    let yes = |v: &Option<String>| v.as_deref() == Some("true");
    Some(DesktopEntry {
        shown_application: kind.as_deref() == Some("Application")
            && !yes(&no_display)
            && !yes(&hidden),
        name: name.as_deref().and_then(|n| shown_text(&unescape(n))),
        icon: icon.filter(|i| !i.is_empty() && i.len() <= MAX_ICON_BYTES),
    })
}

/// The escapes of a desktop file's text: `\s`, `\n`, `\t`, `\r` and `\\`.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s' | 'n' | 't') => out.push(' '),
            Some('r') | None => {}
            Some(other) => out.push(other),
        }
    }
    out
}

/// What `apt-get -s remove` (or `purge`) says it would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Simulation {
    /// The `Remv` lines of a remove, the `Purg` lines of a purge: (package, version).
    pub removes: Vec<(String, String)>,
    /// True when it would also do anything else: install, configure, or the other verb.
    pub does_more: bool,
    /// apt's own warning that a package the system needs would go (essential, protected, or
    /// marked `Important: yes`, which no field of dpkg shows).
    pub warns_essential: bool,
    /// apt's own note that a package on hold would be changed.
    pub warns_held: bool,
}

/// True when what apt printed as errors says that its answer cannot be relied on: an error,
/// or a settings file it could not read. A simulation runs without rights, the real removal
/// with them, and a file only root can read may hold settings the simulation never saw.
pub(crate) fn simulation_untrusted(stderr: &str) -> bool {
    stderr.lines().map(str::trim_start).any(|line| {
        line.starts_with("E:") || (line.starts_with("W:") && line.contains("Unable to read"))
    })
}

pub(crate) fn simulation(text: &str, purge: bool) -> Result<Simulation, QueryError> {
    let (wanted, other) = if purge {
        ("Purg", "Remv")
    } else {
        ("Remv", "Purg")
    };
    let mut sim = Simulation {
        removes: Vec::new(),
        does_more: false,
        warns_essential: false,
        warns_held: false,
    };
    for line in text.lines() {
        let said = line.trim_start();
        if said.starts_with("WARNING: The following essential packages will be removed") {
            sim.warns_essential = true;
        }
        if said.starts_with("The following held packages will be changed") {
            sim.warns_held = true;
        }
        let mut words = line.split_whitespace();
        let verb = words.next().unwrap_or("");
        if verb == "Inst" || verb == "Conf" || verb == other {
            sim.does_more = true;
        } else if verb == wanted {
            let name = words.next().filter(|n| valid_package(n));
            let version = words
                .next()
                .and_then(|v| v.strip_prefix('[')?.strip_suffix(']'))
                .and_then(shown_text);
            let (Some(name), Some(version)) = (name, version) else {
                return Err(QueryError::BadAnswer(
                    "a line of the apt simulation could not be read".to_owned(),
                ));
            };
            sim.removes.push((name.to_owned(), version));
        }
    }
    Ok(sim)
}

/// One installed Flatpak application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FlatpakRow {
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub branch: String,
    pub arch: String,
    /// The installation `user`. Everything else is for all users.
    pub user: bool,
    /// The installed size in bytes, as far as flatpak's rounded text says it: see
    /// [`flatpak_size`]. `None` when the text could not be read.
    pub size: Option<u64>,
}

impl FlatpakRow {
    /// `id/arch/branch`: what names exactly this installed application to `flatpak`.
    pub fn reference(&self) -> String {
        format!("{}/{}/{}", self.id, self.arch, self.branch)
    }
}

pub(crate) const FLATPAK_COLUMNS: &str =
    "--columns=application,name,version,branch,arch,installation,size";

fn word(text: &str, max: usize, extra: &[u8]) -> bool {
    (1..=max).contains(&text.len())
        && (text.as_bytes()[0].is_ascii_alphanumeric() || text.as_bytes()[0] == b'_')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

/// A Flatpak application ID: at least two parts with a dot between, letters, digits, `_` and
/// `-`. It cannot start with `-`.
pub(crate) fn valid_flatpak_id(id: &str) -> bool {
    id.len() <= 255 && id.split('.').count() >= 2 && id.split('.').all(|p| word(p, 255, b"_-"))
}

/// The size flatpak prints for an installed application, as bytes.
///
/// flatpak writes the size for people, with GLib's `g_format_size`: below 1000 bytes as
/// `512 bytes` (`1 byte`), from there on as a number with exactly one decimal and a decimal
/// unit: `4.1 kB`, `1.5 MB`, `250.0 MB`, then `GB`, `TB`, `PB`, `EB`. Between the number and
/// the unit stands a no-break space (U+00A0) in the GLib of every system we support, and a
/// plain space in older ones and before `bytes`: both are taken, exactly one of them. In the
/// locale the adapter runs flatpak in (`C.UTF-8`) the decimal sign is a point and the words
/// are English. Seen on 2026-12-26 with flatpak 1.16.6 on Ubuntu 26.04 and Debian 13 and with
/// 1.14.6 on Ubuntu 24.04, each with the no-break space: `1.0 kB`, `5.1 kB`, `1.5 MB`,
/// `250.0 MB`. The forms for bytes and for `GB` and above are from GLib's source, not seen.
///
/// **The answer is an approximation**: flatpak rounded it to one decimal of its unit, so
/// `1.5 MB` stands for anything from 1450000 to 1549999 bytes and is read as 1500000.
///
/// Every other form is "not known" and `None`: a decimal comma, more or fewer decimals, a
/// binary unit (`KiB`), another word, a sign, a question mark where the space should be (what
/// the plain C locale makes of it), nothing at all, 0, and a number too large to be bytes.
/// Nothing is guessed.
pub(crate) fn flatpak_size(text: &str) -> Option<u64> {
    let (number, unit) = text.trim().split_once([' ', '\u{a0}'])?;
    let bytes = match unit {
        "byte" => plain_number(number, 3).filter(|n| *n == 1)?,
        "bytes" => plain_number(number, 3).filter(|n| *n != 1)?,
        _ => {
            // A tenth of the unit, so that the one decimal needs no fraction.
            let tenth_of_unit: u64 = match unit {
                "kB" => 100,
                "MB" => 100_000,
                "GB" => 100_000_000,
                "TB" => 100_000_000_000,
                "PB" => 100_000_000_000_000,
                "EB" => 100_000_000_000_000_000,
                _ => return None,
            };
            let (whole, decimal) = number.split_once('.')?;
            // 999.96 of a unit is printed as "1000.0": four digits at most.
            let tenths = plain_number(whole, 4)?
                .checked_mul(10)?
                .checked_add(plain_number(decimal, 1)?)?;
            tenths.checked_mul(tenth_of_unit)?
        }
    };
    (bytes > 0).then_some(bytes)
}

/// The rows of `flatpak list --app --columns=...`: seven fields with a tab between. A row with
/// another number of fields cannot be understood. A row whose ID, branch or architecture does
/// not have the strict form is left out. A size that cannot be read does not leave the row
/// out: the application is listed, and its size is not known.
pub(crate) fn flatpak_list(text: &str) -> Result<Vec<FlatpakRow>, QueryError> {
    let mut rows = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        let [id, name, version, branch, arch, installation, size] = fields[..] else {
            return Err(QueryError::BadAnswer(
                "a row of flatpak list does not have seven fields".to_owned(),
            ));
        };
        let (id, branch, arch) = (id.trim(), branch.trim(), arch.trim());
        if !valid_flatpak_id(id) || !word(branch, 128, b"_-.") || !word(arch, 32, b"_") {
            continue;
        }
        rows.push(FlatpakRow {
            id: id.to_owned(),
            name: shown_text(name),
            version: shown_text(version),
            branch: branch.to_owned(),
            arch: arch.to_owned(),
            user: installation.trim() == "user",
            size: flatpak_size(size),
        });
    }
    Ok(rows)
}

/// One installed snap that is an application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SnapRow {
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
}

/// Notes that mark a part of snap itself or of the system.
const SNAP_PART_NOTES: &[&str] = &["base", "core", "snapd", "os", "kernel", "gadget"];

/// Snaps that only carry files for other snaps.
fn snap_is_content(name: &str) -> bool {
    let numbered = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    matches!(name, "bare" | "snapd" | "gtk-common-themes")
        || numbered("core")
        || numbered("gnome-")
        || numbered("kf5-")
        || numbered("kf6-")
        || numbered("mesa-")
}

/// The rows of `snap list`. The first line is the header. Parts of snap itself are left out.
pub(crate) fn snap_list(text: &str) -> Result<Vec<SnapRow>, QueryError> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(header) = lines.next() else {
        return Ok(Vec::new());
    };
    let bad = || QueryError::BadAnswer("the list of snap could not be read".to_owned());
    let titles: Vec<&str> = header.split_whitespace().collect();
    if titles != ["Name", "Version", "Rev", "Tracking", "Publisher", "Notes"] {
        return Err(bad());
    }
    let mut rows = Vec::new();
    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let [name, version, _rev, _tracking, publisher, notes] = fields[..] else {
            return Err(bad());
        };
        let name_ok = (1..=40).contains(&name.len())
            && lower_or_digit(name.as_bytes()[0])
            && name.bytes().all(|b| lower_or_digit(b) || b == b'-');
        if !name_ok
            || snap_is_content(name)
            || notes.split(',').any(|n| SNAP_PART_NOTES.contains(&n))
        {
            continue;
        }
        let publisher = publisher.trim_end_matches(['*', '\u{2713}', '\u{272a}']);
        rows.push(SnapRow {
            name: name.to_owned(),
            version: shown_text(version),
            publisher: (publisher != "-").then(|| shown_text(publisher)).flatten(),
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_name_has_the_strict_form() {
        for good in [
            "gnome-calculator",
            "libc6:amd64",
            "g++",
            "0ad",
            "libgtk-3-0t64",
            "foo.bar+baz",
            "x2",
        ] {
            assert!(valid_package(good), "{good}");
        }
        for bad in [
            "",
            "a",
            "-rf",
            "--auto-remove",
            "-o",
            "Foo",
            "foo bar",
            "foo/bar",
            "foo:",
            ":amd64",
            "foo:AMD64",
            "foo:a:b",
            "foo=1.0",
            "foo*",
            "foo\n",
            ".hidden",
            "+plus",
            "f\u{f6}\u{f6}",
        ] {
            assert!(!valid_package(bad), "{bad:?}");
        }
        assert!(!valid_package(&"a".repeat(129)));
        assert_eq!(bare_package("libc6:amd64"), "libc6");
        assert_eq!(bare_package("apt"), "apt");
    }

    #[test]
    fn rows_of_packages_on_the_system_with_a_valid_name_are_kept() {
        let text = "apt\t3.0.4\tii \tno\tno\trequired\tAPT Development Team <deity@lists.debian.org>\t4188\n\
                    bash\t5.2.37-2+b10\tii \tyes\tno\trequired\tMatthias Klose <doko@debian.org>\t7273\n\
                    libc6:amd64\t2.41-12\tii \tno\tno\toptional\tGNU Libc Maintainers <x@example.org>\t13364\n\
                    old-notes\t1.0\trc \tno\tno\toptional\tSomeone <s@example.org>\t\n\
                    never\t\tun \t\t\t\t\t\n\
                    -rf\t1.0\tii \tno\tno\toptional\tEvil <e@example.org>\t1\n\
                    guard\t2\tii \tno\tyes\tImportant\t\t\n\
                    half\t1.0\tiU \tno\tno\toptional\tSomeone <s@example.org>\t0\n\
                    pinned\t1.0\thi \tno\tno\toptional\tSomeone <s@example.org>\t12 kB\n\
                    refused\t1.0\tri \tno\tno\toptional\tSomeone <s@example.org>\t18014398509481984\n\
                    going\t1.0\tpi \tno\tno\toptional\tSomeone <s@example.org>\t18014398509481983\n\
                    held-and-gone\t1.0\thn \tno\tno\toptional\tSomeone <s@example.org>\t5\n\
                    purged-settings\t1.0\tpc \tno\tno\toptional\tSomeone <s@example.org>\t5\n";
        let rows = dpkg_list(text).unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.package.as_str()).collect();
        // The second letter decides. A package on hold, one whose removal was asked for and
        // one that is only unpacked are all on the system.
        assert_eq!(
            names,
            [
                "apt",
                "bash",
                "libc6:amd64",
                "guard",
                "half",
                "pinned",
                "refused",
                "going"
            ]
        );
        let held: Vec<&str> = rows
            .iter()
            .filter(|r| r.held)
            .map(|r| r.package.as_str())
            .collect();
        assert_eq!(held, ["pinned"]);
        assert_eq!(rows[0].maintainer.as_deref(), Some("APT Development Team"));
        assert!(rows[1].essential && !rows[1].protected);
        assert!(rows[3].protected && !rows[3].essential);
        assert_eq!(rows[3].priority, "important");
        assert_eq!(rows[3].maintainer, None);
        assert_eq!(rows[2].version, "2.41-12");
        // The size is in units of 1024 bytes. Nothing, 0, anything but a plain number and a
        // number that would not fit are "not known". The package is listed all the same.
        let sizes: Vec<Option<u64>> = rows.iter().map(|r| r.installed_bytes).collect();
        assert_eq!(
            sizes,
            [
                Some(4188 * 1024),
                Some(7273 * 1024),
                Some(13364 * 1024),
                None,
                None,
                None,
                None,
                Some(18_014_398_509_481_983 * 1024),
            ]
        );
        assert!(dpkg_list("").unwrap().is_empty());
    }

    #[test]
    fn the_installed_size_is_a_plain_number_of_units_of_1024_bytes() {
        assert_eq!(installed_bytes("1"), Some(1024));
        assert_eq!(installed_bytes(" 42 "), Some(42 * 1024));
        assert_eq!(installed_bytes("18014398509481983"), Some(u64::MAX - 1023));
        for unknown in [
            "",
            " ",
            "0",
            "00",
            "042",
            "-1",
            "+1",
            "1.5",
            "1,5",
            "12 kB",
            "1e3",
            "0x10",
            "\u{663}",
            "18014398509481984",
            "18446744073709551615",
            "18446744073709551616",
            "99999999999999999999999",
        ] {
            assert_eq!(installed_bytes(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn the_dates_of_packages_are_read_leniently() {
        let text = "example-notes\t1798100000\nlibexample:amd64\t1700000000\nno-date\t\n\
                    bad\tyesterday\nsigned\t-5\nzero\t0123\n-option\t1798100000\nalone\n\t1798100000\n\
                    two\t1798100000\t7\n";
        assert_eq!(
            dpkg_dates(text),
            vec![
                ("example-notes".to_owned(), 1_798_100_000_000),
                ("libexample:amd64".to_owned(), 1_700_000_000_000),
            ]
        );
        assert!(dpkg_dates("").is_empty());
    }

    #[test]
    fn a_row_with_the_wrong_number_of_fields_is_not_understood() {
        assert!(matches!(
            dpkg_list("apt\t3.0.4\tii \n"),
            Err(QueryError::BadAnswer(_))
        ));
        assert!(matches!(
            dpkg_list("a\tb\tc\td\te\tf\tg\th\ti\n"),
            Err(QueryError::BadAnswer(_))
        ));
        // The list as it was asked before the size: seven fields are one too few.
        assert!(matches!(
            dpkg_list("apt\t3.0.4\tii \tno\tno\trequired\tX\n"),
            Err(QueryError::BadAnswer(_))
        ));
        assert_eq!(
            dpkg_list("apt\t3.0.4\tii \tno\tno\trequired\tX\t\n")
                .unwrap()
                .len(),
            1
        );
        // A status of less than two letters says nothing about the package.
        for status in ["", "i"] {
            assert!(matches!(
                dpkg_list(&format!("apt\t3.0.4\t{status}\tno\tno\trequired\tX\t1\n")),
                Err(QueryError::BadAnswer(_))
            ));
        }
    }

    #[test]
    fn owners_of_desktop_files_are_read_strictly() {
        let text = "gnome-calculator: /usr/share/applications/org.gnome.Calculator.desktop\n\
                    viewer:amd64: /usr/share/applications/viewer.desktop\n\
                    one, two: /usr/share/applications/shared.desktop\n\
                    diversion by other from: /usr/share/applications/moved.desktop\n\
                    diversion by other to: /usr/share/applications/moved.desktop.distrib\n\
                    kde-thing: /usr/share/applications/kde4/thing.desktop\n\
                    elsewhere: /usr/share/other/x.desktop\n\
                    -rf: /usr/share/applications/evil.desktop\n\
                    dotfile: /usr/share/applications/.desktop\n\
                    notdesktop: /usr/share/applications/readme.txt\n\
                    garbage line\n";
        assert_eq!(
            desktop_owners(text),
            [
                (
                    "gnome-calculator".to_owned(),
                    "org.gnome.Calculator.desktop".to_owned()
                ),
                ("viewer:amd64".to_owned(), "viewer.desktop".to_owned()),
            ]
        );
        assert!(desktop_owners("").is_empty());
    }

    #[test]
    fn a_desktop_file_counts_when_it_is_a_shown_application() {
        let entry = desktop_entry(
            b"# comment\n[Desktop Entry]\nName[de]=Rechner\nName=Calculator\nName=Second\nType=Application\nExec=calc\n\n[Desktop Action new]\nName=New Window\nNoDisplay=true\n",
        )
        .unwrap();
        assert!(entry.shown_application);
        assert_eq!(entry.name.as_deref(), Some("Calculator"));

        let hidden = desktop_entry(b"[Desktop Entry]\nType=Application\nNoDisplay=true\nName=X\n");
        assert!(!hidden.unwrap().shown_application);
        let deleted = desktop_entry(b"[Desktop Entry]\nType=Application\nHidden=true\nName=X\n");
        assert!(!deleted.unwrap().shown_application);
        let link = desktop_entry(b"[Desktop Entry]\nType=Link\nName=X\n").unwrap();
        assert!(!link.shown_application);
        let untyped = desktop_entry(b"[Desktop Entry]\nName=X\n").unwrap();
        assert!(!untyped.shown_application);
        assert_eq!(desktop_entry(b"[Other]\nType=Application\n"), None);
        assert_eq!(desktop_entry(b""), None);
    }

    #[test]
    fn the_icon_of_a_desktop_file_is_its_first_icon_line() {
        let entry = desktop_entry(
            b"[Desktop Entry]\nType=Application\nIcon[de]=german\nIcon =  org.example.Notes \nIcon=second\n\n[Desktop Action new]\nIcon=action\n",
        )
        .unwrap();
        assert_eq!(entry.icon.as_deref(), Some("org.example.Notes"));
        let path = desktop_entry(b"[Desktop Entry]\nIcon=/opt/notes/notes.png\n").unwrap();
        assert_eq!(path.icon.as_deref(), Some("/opt/notes/notes.png"));
        let none = desktop_entry(b"[Desktop Entry]\nType=Application\nName=X\n").unwrap();
        assert_eq!(none.icon, None);
        let empty = desktop_entry(b"[Desktop Entry]\nIcon=  \n").unwrap();
        assert_eq!(empty.icon, None);
        let longest = format!("[Desktop Entry]\nIcon={}\n", "x".repeat(255));
        assert_eq!(
            desktop_entry(longest.as_bytes())
                .unwrap()
                .icon
                .map(|i| i.len()),
            Some(255)
        );
        let too_long = format!("[Desktop Entry]\nIcon={}\n", "x".repeat(256));
        assert_eq!(desktop_entry(too_long.as_bytes()).unwrap().icon, None);
    }

    #[test]
    fn a_name_is_cleaned_for_showing() {
        let entry = desktop_entry(
            b"[Desktop Entry]\nType = Application\nName =  Tab\\tand\\\\slash\\s\x07bell \xff \n",
        )
        .unwrap();
        assert!(entry.shown_application);
        assert_eq!(entry.name.as_deref(), Some("Tab and\\slash bell \u{fffd}"));
        let long = format!(
            "[Desktop Entry]\nType=Application\nName={}\n",
            "x".repeat(500)
        );
        let entry = desktop_entry(long.as_bytes()).unwrap();
        assert_eq!(entry.name.unwrap().chars().count(), 200);
        let empty = desktop_entry(b"[Desktop Entry]\nType=Application\nName=\\r\n").unwrap();
        assert_eq!(empty.name, None);
        assert_eq!(shown_text("  \u{1b}[31m "), Some("[31m".to_owned()));
        assert_eq!(shown_message("a\u{7}\nb\r\n"), "a\nb");
        assert_eq!(shown_message(&"e".repeat(5000)).len(), 2000);
    }

    #[test]
    fn a_simulation_is_read_line_by_line() {
        let text = "NOTE: This is only a simulation!\n\
                    Reading package lists...\n\
                    The following packages will be REMOVED:\n  gnome-calculator\n\
                    0 upgraded, 0 newly installed, 1 to remove and 0 not upgraded.\n\
                    Remv gnome-calculator [1:48.1-2+b1]\n";
        let sim = simulation(text, false).unwrap();
        assert_eq!(
            sim.removes,
            [("gnome-calculator".to_owned(), "1:48.1-2+b1".to_owned())]
        );
        assert!(!sim.does_more);

        let purge = simulation("Purg gnome-calculator [1:48.1-2+b1]\n", true).unwrap();
        assert_eq!(purge.removes.len(), 1);
        assert!(!purge.does_more);

        // The other verb, an install or a configure step is "more".
        assert!(simulation("Purg a-b [1]\n", false).unwrap().does_more);
        assert!(simulation("Remv a-b [1]\n", true).unwrap().does_more);
        let more = simulation(
            "Remv a-b [1]\nInst other [1] (2 Debian:13 [amd64])\nConf other (2)\n",
            false,
        )
        .unwrap();
        assert!(more.does_more);
        assert_eq!(more.removes.len(), 1);

        let two = simulation("Remv a-b [1]\nRemv libfoo:i386 [2.0] [x:y ]\n", false).unwrap();
        assert_eq!(two.removes[1], ("libfoo:i386".to_owned(), "2.0".to_owned()));
        assert!(simulation("", false).unwrap().removes.is_empty());
    }

    #[test]
    fn the_warnings_of_apt_are_read() {
        // As apt prints them for a package marked `Important: yes` and for one on hold.
        let needed = "Reading package lists...\nBuilding dependency tree...\n\
                      The following packages will be REMOVED:\n  rv-important\n\
                      WARNING: The following essential packages will be removed.\n\
                      This should NOT be done unless you know exactly what you are doing!\n  rv-important\n\
                      0 upgraded, 0 newly installed, 1 to remove and 0 not upgraded.\n\
                      Remv rv-important [1.0]\n";
        let sim = simulation(needed, false).unwrap();
        assert!(sim.warns_essential && !sim.warns_held);
        assert_eq!(sim.removes.len(), 1);
        let held = "The following packages will be REMOVED:\n  rv-held\n\
                    The following held packages will be changed:\n  rv-held\n\
                    Remv rv-held [1.0]\n";
        let sim = simulation(held, false).unwrap();
        assert!(sim.warns_held && !sim.warns_essential);
        let plain = simulation("Remv a-b [1]\n", false).unwrap();
        assert!(!plain.warns_held && !plain.warns_essential);
    }

    #[test]
    fn what_apt_prints_as_an_error_decides_whether_its_answer_counts() {
        for untrusted in [
            "W: Unable to read /etc/apt/apt.conf.d/99secret - open (13: Permission denied)\n",
            "E: Could not open lock file\n",
            "  E: indented\n",
            "W: fine\nW: Unable to read /etc/apt/preferences.d/x - open (13: Permission denied)\n",
        ] {
            assert!(simulation_untrusted(untrusted), "{untrusted:?}");
        }
        for fine in [
            "",
            "W: Target Packages (main/binary-amd64/Packages) is configured multiple times\n",
            "N: Ignoring file 'x.bak' in directory '/etc/apt/sources.list.d/'\n",
            "debconf: unable to initialize frontend\n",
        ] {
            assert!(!simulation_untrusted(fine), "{fine:?}");
        }
    }

    #[test]
    fn a_simulation_line_that_cannot_be_read_is_an_error() {
        for bad in [
            "Remv\n",
            "Remv --evil [1]\n",
            "Remv a-b\n",
            "Remv a-b 1.0\n",
        ] {
            assert!(
                matches!(simulation(bad, false), Err(QueryError::BadAnswer(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn flatpak_rows_are_read_strictly() {
        let text = "org.example.Notes\tExample Notes\t2.1\tstable\tx86_64\tuser\t1.5\u{a0}MB\n\
                    org.example.Draw\tDraw\t\tbeta\taarch64\tsystem\t\n\
                    org.example.Extra\tExtra\t1\tstable\tx86_64\textra-disk\tabout 3 MB\n\
                    -evil.App\tEvil\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\n\
                    org.example.Bad\tBad\t1\t-branch\tx86_64\tuser\t1.0\u{a0}kB\n\
                    org.example.Bad2\tBad\t1\tstable\tx86/64\tuser\t1.0\u{a0}kB\n\
                    nodots\tBad\t1\tstable\tx86_64\tuser\t1.0\u{a0}kB\n";
        let rows = flatpak_list(text).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].reference(), "org.example.Notes/x86_64/stable");
        assert!(rows[0].user);
        assert_eq!(rows[1].version, None);
        assert!(!rows[1].user && !rows[2].user);
        // A size that says nothing, or something else, leaves the application in the list.
        assert_eq!(
            rows.iter().map(|r| r.size).collect::<Vec<_>>(),
            [Some(1_500_000), None, None]
        );
        assert!(flatpak_list("").unwrap().is_empty());
        assert!(matches!(
            flatpak_list("org.example.Notes\tExample Notes\n"),
            Err(QueryError::BadAnswer(_))
        ));
        // The list as it was asked before the size, and one field too many.
        for other in [
            "org.example.Notes\tExample Notes\t2.1\tstable\tx86_64\tuser\n",
            "org.example.Notes\tExample Notes\t2.1\tstable\tx86_64\tuser\t1.5\u{a0}MB\tmore\n",
        ] {
            assert!(matches!(flatpak_list(other), Err(QueryError::BadAnswer(_))));
        }
        for bad in ["a..b", ".a.b", "a.b.", "a.b c", "a.b/c", "a.-b"] {
            assert!(!valid_flatpak_id(bad), "{bad}");
        }
        assert!(valid_flatpak_id("io.github.some_one.App-2"));
    }

    #[test]
    fn the_size_flatpak_prints_is_read_in_the_forms_of_its_formatter_only() {
        // Seen with flatpak 1.14.6 and 1.16.6 in the locale C.UTF-8: a no-break space.
        for (text, bytes) in [
            ("1.0\u{a0}kB", 1_000),
            ("2.0\u{a0}kB", 2_000),
            ("5.1\u{a0}kB", 5_100),
            ("1.0\u{a0}MB", 1_000_000),
            ("1.5\u{a0}MB", 1_500_000),
            ("250.0\u{a0}MB", 250_000_000),
        ] {
            assert_eq!(flatpak_size(text), Some(bytes), "{text:?}");
        }
        // What the same formatter writes for other sizes and in an older GLib.
        for (text, bytes) in [
            ("1 byte", 1),
            ("2 bytes", 2),
            ("512 bytes", 512),
            ("999 bytes", 999),
            ("999\u{a0}bytes", 999),
            ("1.5 MB", 1_500_000),
            ("0.1\u{a0}kB", 100),
            ("1000.0\u{a0}kB", 1_000_000),
            ("3.2\u{a0}GB", 3_200_000_000),
            ("1.0\u{a0}TB", 1_000_000_000_000),
            ("1.0\u{a0}PB", 1_000_000_000_000_000),
            ("18.4\u{a0}EB", 18_400_000_000_000_000_000),
            (" 1.5\u{a0}MB ", 1_500_000),
        ] {
            assert_eq!(flatpak_size(text), Some(bytes), "{text:?}");
        }
        for unknown in [
            "",
            " ",
            "0 bytes",
            "0.0\u{a0}kB",
            // What the plain C locale makes of the no-break space (seen on Ubuntu 24.04).
            "1.5?MB",
            "1.5MB",
            "1.5  MB",
            "1.5\u{a0}\u{a0}MB",
            "1.5\u{202f}MB",
            "1,5\u{a0}MB",
            "1.50\u{a0}MB",
            "1.\u{a0}MB",
            ".5\u{a0}MB",
            "2\u{a0}MB",
            "01.5\u{a0}MB",
            "-1.5\u{a0}MB",
            "+1.5\u{a0}MB",
            "1.5e3\u{a0}MB",
            "10000.0\u{a0}kB",
            "1.5\u{a0}KB",
            "1.5\u{a0}mb",
            "1.5\u{a0}MiB",
            "1.5\u{a0}KiB",
            "1.5\u{a0}Mb",
            "1.5\u{a0}MB (1500000 bytes)",
            "1.5\u{a0}B",
            "1 bytes",
            "2 byte",
            "1000 bytes",
            "1.0 bytes",
            "007 bytes",
            "bytes",
            "MB",
            "1500000",
            "18.5\u{a0}EB",
            "9999.9\u{a0}EB",
            "\u{661}.\u{665}\u{a0}MB",
        ] {
            assert_eq!(flatpak_size(unknown), None, "{unknown:?}");
        }
    }

    #[test]
    fn snap_rows_leave_out_the_parts_of_snap_itself() {
        let text = "Name               Version        Rev    Tracking         Publisher   Notes\n\
                    bare               1.0            5      latest/stable    canonical** base\n\
                    core22             20240111       1122   latest/stable    canonical** base\n\
                    firefox            121.0-2        3626   latest/stable/…  mozilla**   -\n\
                    gnome-42-2204      0+git.ff35a85  141    latest/stable/…  canonical** -\n\
                    gtk-common-themes  0.1-81-g442e511 1535  latest/stable/…  canonical** -\n\
                    snapd              2.60.4         20290  latest/stable    canonical** snapd\n\
                    code               1.85           148    latest/stable    vscode*     classic\n\
                    hello              2.10           42     latest/stable    -           disabled,devmode\n";
        let rows = snap_list(text).unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["firefox", "code", "hello"]);
        assert_eq!(rows[0].publisher.as_deref(), Some("mozilla"));
        assert_eq!(rows[1].publisher.as_deref(), Some("vscode"));
        assert_eq!(rows[2].publisher, None);
        assert_eq!(rows[0].version.as_deref(), Some("121.0-2"));
        assert!(snap_list("").unwrap().is_empty());
        assert!(matches!(
            snap_list("error: something\n"),
            Err(QueryError::BadAnswer(_))
        ));
        assert!(matches!(
            snap_list("Name Version Rev Tracking Publisher Notes\nshort row\n"),
            Err(QueryError::BadAnswer(_))
        ));
    }

    /// What `snap list --color=never --unicode=never` printed with `LC_ALL=C` on real systems
    /// on 2026-12-25, byte for byte: snap 2.78 on Ubuntu 26.04.1 and on Ubuntu 24.04.5 (cloud
    /// images in throwaway virtual machines, snaps installed from the store). The two systems
    /// printed the same bytes.
    const REAL_SNAP_LIST: &str = "\
Name              Version             Rev    Tracking       Publisher             Notes
bare              1.0                 5      latest/stable  canonical**           base
btop              1.4.8               1097   latest/stable  kz6fittycent          -
core              16-2.61.4-20260225  17292  latest/stable  canonical**           core
core20            20261023            3015   latest/stable  canonical**           base
core24            20261106            2322   latest/stable  canonical**           base
hello             2.10                42     latest/stable  canonical**           -
hello-world       6.4                 29     latest/stable  canonical**           -
jq                1.8.2               26     latest/stable  xypron                -
micro             2.0.15              4304   latest/stable  zy                    classic
snapd             2.78                28332  latest/stable  canonical**           snapd
test-snapd-tools  1.0+fake1           5      latest/edge    test-snaps-canonical  devmode
";

    /// The same Ubuntu 24.04.5 system later: `hello-world` follows a branch with a long name
    /// (snap shortens it with the one character U+2026, also with `--unicode=never`), and
    /// `hello` was installed from a file, so it has no channel and no publisher.
    const REAL_SNAP_LIST_BRANCH_AND_LOCAL: &str = "\
Name              Version             Rev    Tracking         Publisher             Notes
bare              1.0                 5      latest/stable    canonical**           base
btop              1.4.8               1097   latest/stable    kz6fittycent          -
core              16-2.61.4-20260225  17292  latest/stable    canonical**           core
core20            20261023            3015   latest/stable    canonical**           base
core24            20261106            2322   latest/stable    canonical**           base
hello             2.10                x1     -                -                     -
hello-world       6.4                 29     latest/stable/…  canonical**           -
jq                1.8.2               26     latest/stable    xypron                -
micro             2.0.15              4304   latest/stable    zy                    classic
snapd             2.78                28332  latest/stable    canonical**           snapd
test-snapd-tools  1.0+fake1           5      latest/edge      test-snaps-canonical  devmode
";

    /// Ubuntu 26.04.1 with `hello-world` disabled.
    const REAL_SNAP_LIST_DISABLED: &str = "\
Name              Version             Rev    Tracking       Publisher             Notes
bare              1.0                 5      latest/stable  canonical**           base
btop              1.4.8               1097   latest/stable  kz6fittycent          -
core              16-2.61.4-20260225  17292  latest/stable  canonical**           core
core20            20261023            3015   latest/stable  canonical**           base
core24            20261106            2322   latest/stable  canonical**           base
hello             2.10                42     latest/stable  canonical**           -
hello-world       6.4                 29     latest/stable  canonical**           disabled
jq                1.8.2               26     latest/stable  xypron                -
micro             2.0.15              4304   latest/stable  zy                    classic
snapd             2.78                28332  latest/stable  canonical**           snapd
test-snapd-tools  1.0+fake1           5      latest/edge    test-snaps-canonical  devmode
";

    #[test]
    fn the_real_answers_of_snap_are_read() {
        let rows = snap_list(REAL_SNAP_LIST).unwrap();
        let seen: Vec<(&str, Option<&str>, Option<&str>)> = rows
            .iter()
            .map(|r| {
                (
                    r.name.as_str(),
                    r.version.as_deref(),
                    r.publisher.as_deref(),
                )
            })
            .collect();
        // bare, core, core20, core24 and snapd are parts of snap itself.
        assert_eq!(
            seen,
            [
                ("btop", Some("1.4.8"), Some("kz6fittycent")),
                ("hello", Some("2.10"), Some("canonical")),
                ("hello-world", Some("6.4"), Some("canonical")),
                ("jq", Some("1.8.2"), Some("xypron")),
                ("micro", Some("2.0.15"), Some("zy")),
                (
                    "test-snapd-tools",
                    Some("1.0+fake1"),
                    Some("test-snaps-canonical")
                ),
            ]
        );

        let rows = snap_list(REAL_SNAP_LIST_BRANCH_AND_LOCAL).unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "btop",
                "hello",
                "hello-world",
                "jq",
                "micro",
                "test-snapd-tools"
            ]
        );
        // Installed from a file: no publisher.
        assert_eq!(rows[1].publisher, None);
        assert_eq!(rows[1].version.as_deref(), Some("2.10"));
        assert_eq!(rows[2].publisher.as_deref(), Some("canonical"));

        // A disabled snap is still installed and still listed.
        let rows = snap_list(REAL_SNAP_LIST_DISABLED).unwrap();
        assert_eq!(rows.len(), 6);
        assert!(rows.iter().any(|r| r.name == "hello-world"));

        // No snap installed: snap 2.78 ends with 0, prints nothing on its standard output and
        // "No snaps are installed yet. Try 'snap install hello-world'." on its error output
        // (seen on both systems and on a third Ubuntu 26.04).
        assert!(snap_list("").unwrap().is_empty());
    }
}
