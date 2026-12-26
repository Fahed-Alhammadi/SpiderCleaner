//! Where the picture of an application can be: from the `Icon=` of a desktop file, or the ID
//! of a Flatpak application, to a short list of file paths. Pure functions over text: nothing
//! is read here. The adapter asks its [`IconFiles`](crate::ports::IconFiles) for each path in
//! order and takes the first file that is a picture.
//!
//! This is a small, fixed part of the icon theme rules of freedesktop.org: the `hicolor`
//! theme only (the one every application installs into), five sizes and the scalable folder,
//! then `/usr/share/pixmaps`. The desktop's own theme is not looked at. A data folder moved
//! with `XDG_DATA_HOME` or `XDG_DATA_DIRS` is not followed in this step: the user's folders
//! are taken to be below `~/.local/share`.

/// The folders that hold icon themes, in the order they are asked. The first two are below
/// the user's home folder.
const HOME_BASES: [&str; 2] = [
    ".local/share/icons",
    ".local/share/flatpak/exports/share/icons",
];
const SYSTEM_BASES: [&str; 2] = ["/var/lib/flatpak/exports/share/icons", "/usr/share/icons"];
/// The sizes asked, in this order: the nearest to what the window shows first.
const SIZES: [&str; 5] = ["128x128", "256x256", "96x96", "64x64", "48x48"];
/// Where applications without a theme folder put their picture.
const PIXMAPS: &str = "/usr/share/pixmaps";
/// The longest name of an icon, in bytes: with its ending it must still be a file name.
const MAX_NAME_BYTES: usize = 251;
/// The longest path taken from a desktop file, in bytes.
const MAX_PATH_BYTES: usize = 4096;

/// The files that may hold the picture called `icon`, best first. Empty when `icon` is
/// neither a path nor a name this adapter takes.
///
/// - A path (it starts with `/`) is the only candidate, and only when it ends in `.png` or
///   `.svg` and has no `..` in it.
/// - A name has no `/` and no `..`. It is looked for in the `hicolor` theme of each folder:
///   the user's own icons, the Flatpak exports of the user and of all users, `/usr/share/icons`.
///   In each: the PNG of 128, 256, 96, 64 and 48 pixels, then the scalable SVG. Last
///   `/usr/share/pixmaps`, PNG then SVG.
///
/// `home` is the user's home folder as an absolute path. With anything else the folders below
/// it are left out.
pub fn candidates(icon: &str, home: &str) -> Vec<String> {
    if icon.is_empty() || icon.chars().any(char::is_control) || icon.contains("..") {
        return Vec::new();
    }
    if icon.starts_with('/') {
        let picture = icon.ends_with(".png") || icon.ends_with(".svg");
        return if picture && icon.len() <= MAX_PATH_BYTES {
            vec![icon.to_owned()]
        } else {
            Vec::new()
        };
    }
    if icon.contains('/') || icon.len() > MAX_NAME_BYTES {
        return Vec::new();
    }

    let home = home.trim_end_matches('/');
    let home_is_usable = home.starts_with('/') && !home.chars().any(char::is_control);
    let bases = HOME_BASES
        .iter()
        .filter(|_| home_is_usable)
        .map(|base| format!("{home}/{base}"))
        .chain(SYSTEM_BASES.iter().map(|base| (*base).to_owned()));

    let mut out = Vec::new();
    for base in bases {
        for size in SIZES {
            out.push(format!("{base}/hicolor/{size}/apps/{icon}.png"));
        }
        out.push(format!("{base}/hicolor/scalable/apps/{icon}.svg"));
    }
    out.push(format!("{PIXMAPS}/{icon}.png"));
    out.push(format!("{PIXMAPS}/{icon}.svg"));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_looked_for_in_this_order() {
        let mut expected = Vec::new();
        for base in [
            "/home/sam/.local/share/icons",
            "/home/sam/.local/share/flatpak/exports/share/icons",
            "/var/lib/flatpak/exports/share/icons",
            "/usr/share/icons",
        ] {
            for size in ["128x128", "256x256", "96x96", "64x64", "48x48"] {
                expected.push(format!("{base}/hicolor/{size}/apps/org.example.Notes.png"));
            }
            expected.push(format!(
                "{base}/hicolor/scalable/apps/org.example.Notes.svg"
            ));
        }
        expected.push("/usr/share/pixmaps/org.example.Notes.png".to_owned());
        expected.push("/usr/share/pixmaps/org.example.Notes.svg".to_owned());
        assert_eq!(candidates("org.example.Notes", "/home/sam"), expected);
        assert_eq!(expected.len(), 26);
        // The same with a home folder written with a slash at the end.
        assert_eq!(candidates("org.example.Notes", "/home/sam/"), expected);
    }

    #[test]
    fn a_path_is_the_only_candidate_and_must_be_a_png_or_an_svg() {
        assert_eq!(
            candidates("/opt/notes/share/notes.png", "/home/sam"),
            ["/opt/notes/share/notes.png"]
        );
        assert_eq!(
            candidates("/opt/notes/notes.svg", "/home/sam"),
            ["/opt/notes/notes.svg"]
        );
        for refused in [
            "/opt/notes/notes.xpm",
            "/opt/notes/notes",
            "/opt/notes/notes.png.exe",
            "/opt/notes/../../etc/shadow.png",
            "/opt/notes/\nnotes.png",
            "/",
        ] {
            assert!(candidates(refused, "/home/sam").is_empty(), "{refused:?}");
        }
        let long = format!("/{}.png", "x".repeat(4096));
        assert!(candidates(&long, "/home/sam").is_empty());
    }

    #[test]
    fn a_name_that_could_leave_the_icon_folders_is_refused() {
        for refused in [
            "",
            "../x",
            "..",
            "a/b",
            "a/../b",
            "notes..png",
            "icons/notes",
            "notes\0",
            "no\ttes",
            "./notes",
        ] {
            assert!(candidates(refused, "/home/sam").is_empty(), "{refused:?}");
        }
        assert!(candidates(&"x".repeat(252), "/home/sam").is_empty());
        assert_eq!(candidates(&"x".repeat(251), "/home/sam").len(), 26);
    }

    #[test]
    fn without_a_home_folder_only_the_folders_of_the_system_are_asked() {
        for home in ["", "relative/home", "/home/s\nam"] {
            let found = candidates("notes", home);
            assert_eq!(found.len(), 14, "{home:?}");
            assert_eq!(
                found[0],
                "/var/lib/flatpak/exports/share/icons/hicolor/128x128/apps/notes.png"
            );
            assert!(found.iter().all(|path| path.starts_with('/')));
        }
    }
}
