//! From text in the registry to something that may be started, or to a refusal.
//!
//! An uninstall string is text that any program could have written. Nothing of it is ever
//! handed to a shell or joined into a command line as it stands. It is read into one program
//! and separated arguments, the program is checked against a strict form, and everything that
//! does not fit is refused. A refused entry is listed read-only.
//!
//! Plain code: it builds and is tested on every system.

use crate::ports::Launch;

/// Why an uninstall string is not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRefusal {
    /// Nothing but white space.
    Empty,
    TooLong,
    /// A control character: a line break, a tab, a NUL.
    ControlCharacter,
    /// A `%`: an environment variable would decide what is started.
    Variable,
    /// A double quote that is never closed, or text glued to a closing quote.
    BadQuoting,
    /// Not a full path on a drive: a bare name, a relative path, `C:name`.
    NotAbsolute,
    /// A network path or a device path (`\\server\share`, `\\?\`, `\\.\`).
    NetworkPath,
    /// A path with a part that Windows would read differently from how it is written: `..`,
    /// a wildcard, a colon, a name that ends in a dot or a space, a device name.
    BadPath,
    /// The program is not an `.exe`.
    NotAnExe,
    /// A shell, a script host or another program of the system that runs what its arguments
    /// say.
    ShellOrScriptHost,
    /// A program below the folder of Windows itself, on any drive.
    SystemFolder,
    /// `msiexec` without a product code.
    MsiWithoutProductCode,
    TooManyArguments,
}

/// The longest uninstall string that is read.
pub const MAX_UNINSTALL_STRING: usize = 2048;
/// The most arguments an uninstaller is started with.
pub const MAX_ARGUMENTS: usize = 32;

/// Programs that are never started as an uninstaller, by file name without `.exe`, in lower
/// case. Each of them runs what its arguments say, so the entry would decide what happens and
/// not an uninstaller. (`msiexec` is not here: it is always started by SpiderCleaner's own
/// fixed command, see [`Launch::Msi`].)
///
/// **The list is best effort.** A name list cannot know every interpreter, and a copy under
/// another name passes it. It is one of three barriers. The others: nothing below the folder
/// of Windows is started at all, and the confirmation shows the program and its arguments
/// before anything runs. What really bounds the damage is that an entry of the current user
/// is started only with the user's own rights (never while SpiderCleaner is elevated).
pub const REFUSED_PROGRAMS: &[&str] = &[
    "at",
    "attrib",
    "bash",
    "bitsadmin",
    "bun",
    "busybox",
    "cacls",
    "certutil",
    "cmd",
    "cmstp",
    "conhost",
    "control",
    "csc",
    "cscript",
    "curl",
    "deno",
    "diskpart",
    "dotnet",
    "explorer",
    "forfiles",
    "format",
    "ftp",
    "git",
    "git-bash",
    "git-cmd",
    "hh",
    "icacls",
    "installutil",
    "java",
    "javaw",
    "lua",
    "mintty",
    "msbuild",
    "msdt",
    "mshta",
    "net",
    "net1",
    "node",
    "odbcconf",
    "pcalua",
    "perl",
    "php",
    "powershell",
    "powershell_ise",
    "pwsh",
    "py",
    "pyw",
    "reg",
    "regasm",
    "regedit",
    "regedt32",
    "regsvcs",
    "regsvr32",
    "robocopy",
    "ruby",
    "runas",
    "rundll32",
    "sc",
    "schtasks",
    "sh",
    "shutdown",
    "ssh",
    "takeown",
    "taskkill",
    "tclsh",
    "tftp",
    "wish",
    "wmic",
    "wscript",
    "wsl",
    "wt",
    "xcopy",
];

/// Whether a program name (without `.exe`, lower case) is refused: a name of the list, or any
/// Python by its usual names (`python`, `pythonw`, `python3`, `python3.13`).
fn refused_program(stem: &str) -> bool {
    REFUSED_PROGRAMS.contains(&stem) || stem.starts_with("python")
}

const RESERVED_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "conin$",
    "conout$",
];

/// Whether `text` is a product code of Windows Installer: `{8-4-4-4-12}` hexadecimal digits.
pub fn is_product_code(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 38 || bytes[0] != b'{' || bytes[37] != b'}' {
        return false;
    }
    bytes[1..37].iter().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => *b == b'-',
        _ => b.is_ascii_hexdigit(),
    })
}

/// Reads an uninstall string into what is started, or says why it is not.
pub fn parse_uninstall_string(text: &str) -> Result<Launch, CommandRefusal> {
    let text = text.trim_matches(' ');
    if text.is_empty() {
        return Err(CommandRefusal::Empty);
    }
    if text.chars().count() > MAX_UNINSTALL_STRING {
        return Err(CommandRefusal::TooLong);
    }
    if text.chars().any(char::is_control) {
        return Err(CommandRefusal::ControlCharacter);
    }
    if text.trim().is_empty() {
        return Err(CommandRefusal::Empty);
    }
    let (program, rest) = split_program(text)?;
    let stem = program_stem(&program);
    if stem == "msiexec" {
        // Whatever path and switches the entry wrote: the installer is started by its fixed
        // path with `/x` and this one product code, and with its own windows.
        return msi_product_code(rest)
            .map(|product_code| Launch::Msi { product_code })
            .ok_or(CommandRefusal::MsiWithoutProductCode);
    }
    if text.contains('%') {
        return Err(CommandRefusal::Variable);
    }
    if refused_program(&stem) {
        return Err(CommandRefusal::ShellOrScriptHost);
    }
    let program = check_program(&program)?;
    let args = split_args(rest)?;
    if args.len() > MAX_ARGUMENTS {
        return Err(CommandRefusal::TooManyArguments);
    }
    Ok(Launch::Program { program, args })
}

/// The program at the start of the text and what follows it.
///
/// A quoted program ends at its closing quote. An unquoted one ends at the first `.exe` that
/// is followed by a space or by nothing, because real entries write paths with spaces and no
/// quotes. Without such an `.exe` it is the first word.
fn split_program(text: &str) -> Result<(String, &str), CommandRefusal> {
    if let Some(after_quote) = text.strip_prefix('"') {
        let end = after_quote.find('"').ok_or(CommandRefusal::BadQuoting)?;
        let rest = &after_quote[end + 1..];
        if !rest.is_empty() && !rest.starts_with(' ') {
            return Err(CommandRefusal::BadQuoting);
        }
        return Ok((after_quote[..end].to_owned(), rest));
    }
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(".exe") {
        let end = from + found + 4;
        if lower[end..].is_empty() || lower[end..].starts_with(' ') {
            return Ok((text[..end].to_owned(), &text[end..]));
        }
        from = end;
    }
    let end = text.find(' ').unwrap_or(text.len());
    Ok((text[..end].to_owned(), &text[end..]))
}

/// The file name of the program without `.exe`, in lower case.
fn program_stem(program: &str) -> String {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

/// The product code that follows `/x`, `/i` or `/uninstall` in the arguments of `msiexec`.
fn msi_product_code(rest: &str) -> Option<String> {
    let mut words = rest.split(' ').filter(|w| !w.is_empty());
    while let Some(word) = words.next() {
        let lower = word.to_ascii_lowercase();
        let Some(switch) = lower.strip_prefix(['/', '-']) else {
            continue;
        };
        let glued = ["uninstall", "x", "i"]
            .iter()
            .find_map(|name| switch.strip_prefix(name).map(|after| (name.len(), after)));
        let Some((name_len, after)) = glued else {
            continue;
        };
        let candidate = if after.is_empty() {
            words.next()?.trim_matches('"').to_owned()
        } else {
            word[1 + name_len..].trim_matches('"').to_owned()
        };
        if is_product_code(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Checks the path of a program and writes it in one form: backslashes, no doubled ones.
fn check_program(program: &str) -> Result<String, CommandRefusal> {
    let path = program.replace('/', "\\");
    if path.starts_with("\\\\") {
        return Err(CommandRefusal::NetworkPath);
    }
    let bytes = path.as_bytes();
    let on_a_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !on_a_drive {
        return Err(CommandRefusal::NotAbsolute);
    }
    let parts: Vec<&str> = path[3..].split('\\').filter(|p| !p.is_empty()).collect();
    let Some(file) = parts.last() else {
        return Err(CommandRefusal::NotAnExe);
    };
    for part in &parts {
        let odd_character = part
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'));
        let device = part.split('.').next().unwrap_or(part).trim_end_matches(' ');
        if odd_character
            || *part == "."
            || *part == ".."
            || part.ends_with('.')
            || part.ends_with(' ')
            || part.starts_with(' ')
            || RESERVED_NAMES.contains(&device.to_ascii_lowercase().as_str())
        {
            return Err(CommandRefusal::BadPath);
        }
    }
    let lower = file.to_ascii_lowercase();
    match lower.strip_suffix(".exe") {
        Some(stem) if !stem.is_empty() => {}
        _ => return Err(CommandRefusal::NotAnExe),
    }
    // Nothing below the folder of Windows is an application's uninstaller: its tools, its
    // compilers (`Microsoft.NET`), its help viewer and the rest all do what their arguments
    // say. On any drive, because a second Windows on another drive is the same.
    if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("windows") {
        return Err(CommandRefusal::SystemFolder);
    }
    Ok(format!("{}\\{}", &path[..2], parts.join("\\")))
}

/// Separates arguments by the rules of the C runtime of Windows: spaces separate, double
/// quotes group, a backslash counts only in front of a double quote, and two double quotes
/// inside a quoted part are one.
pub fn split_args(rest: &str) -> Result<Vec<String>, CommandRefusal> {
    let mut args = Vec::new();
    let mut chars = rest.chars().peekable();
    loop {
        while chars.peek() == Some(&' ') {
            chars.next();
        }
        if chars.peek().is_none() {
            return Ok(args);
        }
        let mut arg = String::new();
        let mut quoted = false;
        loop {
            let mut backslashes = 0usize;
            while chars.peek() == Some(&'\\') {
                chars.next();
                backslashes += 1;
            }
            match chars.peek().copied() {
                Some('"') => {
                    chars.next();
                    arg.extend(std::iter::repeat_n('\\', backslashes / 2));
                    if backslashes % 2 == 1 {
                        arg.push('"');
                    } else if quoted && chars.peek() == Some(&'"') {
                        chars.next();
                        arg.push('"');
                    } else {
                        quoted = !quoted;
                    }
                }
                Some(' ') if !quoted => {
                    arg.extend(std::iter::repeat_n('\\', backslashes));
                    break;
                }
                Some(other) => {
                    chars.next();
                    arg.extend(std::iter::repeat_n('\\', backslashes));
                    arg.push(other);
                }
                None => {
                    arg.extend(std::iter::repeat_n('\\', backslashes));
                    break;
                }
            }
        }
        if quoted {
            return Err(CommandRefusal::BadQuoting);
        }
        args.push(arg);
    }
}

/// What would be started, as one line for the confirmation: the program in quotes and its
/// arguments, each in quotes when it holds a space. For showing only. Nothing is ever started
/// from this text.
pub fn shown_command(launch: &Launch) -> String {
    match launch {
        Launch::Msi { product_code } => format!("msiexec.exe /x {product_code}"),
        Launch::Program { program, args } => {
            let mut line = format!("\"{program}\"");
            for arg in args {
                line.push(' ');
                if arg.is_empty() || arg.contains(' ') {
                    line.push('"');
                    line.push_str(arg);
                    line.push('"');
                } else {
                    line.push_str(arg);
                }
            }
            line
        }
    }
}

/// What an entry's `InstallLocation` is good for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookPath {
    /// The entry names no folder.
    None,
    /// A folder that may be looked at after the uninstall: a full path below a drive.
    Folder(String),
    /// Text that is no usable folder path. It is never looked at, and never counts as gone.
    Unusable,
}

/// Reads `InstallLocation` into a path that may be looked at. The path is only ever read:
/// nothing the registry names is deleted, moved or written.
pub fn look_path(install_location: Option<&str>) -> LookPath {
    let Some(text) = install_location else {
        return LookPath::None;
    };
    let text = text.trim_matches(' ');
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text);
    if text.is_empty() {
        return LookPath::None;
    }
    if text.chars().count() > MAX_UNINSTALL_STRING
        || text.chars().any(char::is_control)
        || text.contains('%')
    {
        return LookPath::Unusable;
    }
    let path = text.replace('/', "\\");
    let bytes = path.as_bytes();
    let on_a_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !on_a_drive {
        return LookPath::Unusable;
    }
    let parts: Vec<&str> = path[3..].split('\\').filter(|p| !p.is_empty()).collect();
    // A whole drive is never "the folder of one application".
    if parts.is_empty() {
        return LookPath::Unusable;
    }
    for part in &parts {
        let odd_character = part
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'));
        if odd_character || *part == "." || *part == ".." {
            return LookPath::Unusable;
        }
    }
    LookPath::Folder(format!("{}\\{}", &path[..2], parts.join("\\")))
}

/// The file a value of an entry names at its start, as a full path on a drive: the program of
/// an uninstall string, or the file of a `DisplayIcon` (`path,index`). `None` when the text
/// does not start with such a path.
///
/// **Never for starting anything.** Unlike [`parse_uninstall_string`] this refuses no program
/// and no argument: it is only asked where an installed program has its files.
pub fn named_file(text: &str) -> Option<String> {
    let text = text.trim_matches(' ');
    if text.is_empty() || text.chars().count() > MAX_UNINSTALL_STRING {
        return None;
    }
    let (program, _) = split_program(text).ok()?;
    // An icon is written as `file,index`.
    let program = match program.rsplit_once(',') {
        Some((file, index))
            if !index.is_empty()
                && index
                    .trim_start_matches('-')
                    .chars()
                    .all(|c| c.is_ascii_digit()) =>
        {
            file.to_owned()
        }
        _ => program,
    };
    match look_path(Some(&program)) {
        LookPath::Folder(path) => Some(path),
        LookPath::None | LookPath::Unusable => None,
    }
}

/// The endings of a file Windows can read an icon from: a program, a library, an icon file,
/// an icon library, a Control Panel item. In lower case.
pub const ICON_FILE_ENDINGS: &[&str] = &["exe", "dll", "ico", "icl", "cpl"];

/// Where an entry's `DisplayIcon` says its icon is: a file as a full path on a drive, and the
/// number of the icon in it (0 when none is written; a negative number is a resource
/// identifier, as Windows reads it).
///
/// The forms installers write: `C:\App\a.exe`, `C:\App\a.exe,0`, `"C:\My App\a.exe",0`,
/// `"C:\My App\a.exe,0"`, `C:\App\a.dll,-101`. What comes after the last comma is a number
/// only when it reads as one, so a comma in a folder name stays part of the path. The text is
/// never cut at a space.
///
/// `None` for everything else: a variable (`%`), a network or device path, a relative path, a
/// bare name, a control character, `..`, text after a closing quote that is no number, and a
/// file with another ending than [`ICON_FILE_ENDINGS`].
///
/// **Never for starting anything.** The file is only ever read for its picture.
pub fn icon_source(text: &str) -> Option<(String, i32)> {
    let text = text.trim_matches(' ');
    if text.is_empty()
        || text.chars().count() > MAX_UNINSTALL_STRING
        || text.chars().any(char::is_control)
        || text.contains('%')
    {
        return None;
    }
    let (file, index) = match text.strip_prefix('"') {
        Some(rest) => {
            let (inside, after) = rest.split_once('"')?;
            let after = after.trim_matches(' ');
            if after.is_empty() {
                // `"file,index"`, or a quoted file alone.
                split_icon_index(inside)
            } else {
                // `"file",index`. Anything else after the quote is not an icon.
                (
                    inside,
                    after.strip_prefix(',')?.trim_matches(' ').parse().ok()?,
                )
            }
        }
        None => split_icon_index(text),
    };
    if file.contains('"') {
        return None;
    }
    let LookPath::Folder(path) = look_path(Some(file)) else {
        return None;
    };
    let name = path.rsplit('\\').next()?;
    let (stem, ending) = name.rsplit_once('.')?;
    let ending = ending.to_ascii_lowercase();
    if stem.is_empty() || !ICON_FILE_ENDINGS.contains(&ending.as_str()) {
        return None;
    }
    Some((path, index))
}

/// `file,index` into its two parts. The whole text and 0 when nothing after the last comma
/// reads as a number.
fn split_icon_index(text: &str) -> (&str, i32) {
    match text.rsplit_once(',') {
        Some((file, index)) => match index.trim_matches(' ').parse() {
            Ok(index) => (file.trim_end_matches(' '), index),
            Err(_) => (text, 0),
        },
        None => (text, 0),
    }
}

/// Whether `text`, any value of an entry, names the folder that ends in `needle` or something
/// in it. `needle` is the end of a folder's path in lower case with a backslash in front
/// (`\programs\example notes`). A plain search in the text: it also finds a path behind a
/// variable (`%LOCALAPPDATA%\Programs\Example Notes\x.exe`), inside an argument, or under
/// another spelling of the folders above. A hit only ever protects a folder.
///
/// The name must end where the needle ends: at a backslash, a quote, a comma or the end of
/// the text. A space does not end it, or `Example Notes Pro` would count as `Example Notes`.
/// So a folder written without quotes and followed by an argument is not found this way.
pub fn text_names_folder(text: &str, needle: &str) -> bool {
    if needle.len() < 2 {
        return false;
    }
    let mut hay = text.to_lowercase().replace('/', "\\");
    while hay.contains("\\\\") {
        hay = hay.replace("\\\\", "\\");
    }
    let mut from = 0;
    while let Some(found) = hay[from..].find(needle) {
        let end = from + found + needle.len();
        if matches!(
            hay[end..].chars().next(),
            None | Some('\\' | '"' | ',' | '\'')
        ) {
            return true;
        }
        // The needle starts with a backslash, one byte, so this stays on a character.
        from += found + 1;
    }
    false
}

#[cfg(test)]
mod tests;
