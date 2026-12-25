//! Reads what the adapter needs from a bundle's `Info.plist`: the identifier, a name and a
//! version. Pure code over bytes.
//!
//! The file is parsed by the crate `plist`, which reads the XML and the binary form and
//! refuses nesting deeper than 128 levels, so a hostile file costs no stack. Only the entries
//! directly in the top dictionary are looked at.

use spidercleaner_core::AppId;
use std::io::Cursor;

/// The most bytes of an `Info.plist` that are read. A larger file makes the bundle unreadable.
pub const MAX_INFO_PLIST_BYTES: u64 = 1024 * 1024;
/// The longest name and version that are kept, in characters.
pub const MAX_NAME_CHARS: usize = 200;
pub const MAX_VERSION_CHARS: usize = 64;

/// What one `Info.plist` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleInfo {
    pub id: AppId,
    /// `CFBundleDisplayName`, else `CFBundleName`. `None`: the caller uses the file name.
    pub name: Option<String>,
    /// `CFBundleShortVersionString`, else `CFBundleVersion`.
    pub version: Option<String>,
}

/// `None`: the bytes are not a property list, the list is damaged anywhere, its top is not a
/// dictionary, or it has no usable `CFBundleIdentifier`. Such a bundle is not listed.
pub fn parse_info_plist(bytes: &[u8]) -> Option<BundleInfo> {
    let value = plist::Value::from_reader(Cursor::new(bytes)).ok()?;
    let top = value.as_dictionary()?;
    let text = |key: &str| top.get(key).and_then(plist::Value::as_string);
    let id = AppId::new(text("CFBundleIdentifier")?.trim()).ok()?;
    if !usable_identifier(id.as_str()) {
        return None;
    }
    Some(BundleInfo {
        id,
        name: [text("CFBundleDisplayName"), text("CFBundleName")]
            .into_iter()
            .flatten()
            .find_map(|text| clean(text, MAX_NAME_CHARS)),
        version: [text("CFBundleShortVersionString"), text("CFBundleVersion")]
            .into_iter()
            .flatten()
            .find_map(|text| clean(text, MAX_VERSION_CHARS)),
    })
}

/// A bundle identifier that can stand for an application: no white space, no separator of
/// paths, no control character, and not a build variable that was never filled in
/// (`$(PRODUCT_BUNDLE_IDENTIFIER)`).
fn usable_identifier(id: &str) -> bool {
    !id.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | ':' | '$'))
}

/// A text for showing: no control characters, no white space at the ends, not longer than
/// `max` characters. `None` when nothing is left.
pub fn clean(text: &str, max: usize) -> Option<String> {
    let kept: String = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(max)
        .collect();
    let kept = kept.trim_end().to_owned();
    (!kept.is_empty()).then_some(kept)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An XML `Info.plist` with the given string entries, in order.
    pub(crate) fn xml(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n",
        );
        for (key, value) in entries {
            out.push_str(&format!("\t<key>{key}</key>\n\t<string>{value}</string>\n"));
        }
        out.push_str("</dict>\n</plist>\n");
        out.into_bytes()
    }

    #[test]
    fn an_xml_file_gives_identifier_name_and_version() {
        let info = parse_info_plist(&xml(&[
            ("CFBundleName", "Notes"),
            ("CFBundleIdentifier", "com.example.lumavane.notes"),
            ("CFBundleDisplayName", "Lumavane Notes"),
            ("CFBundleVersion", "412"),
            ("CFBundleShortVersionString", "2.4.1"),
        ]))
        .unwrap();
        assert_eq!(info.id.as_str(), "com.example.lumavane.notes");
        assert_eq!(info.name.as_deref(), Some("Lumavane Notes"));
        assert_eq!(info.version.as_deref(), Some("2.4.1"));
    }

    #[test]
    fn a_binary_file_is_read_too() {
        let info = parse_info_plist(&binary(&[
            ("CFBundleIdentifier", "com.example.tides"),
            ("CFBundleName", "Tides"),
            ("CFBundleVersion", "7"),
        ]))
        .unwrap();
        assert_eq!(info.id.as_str(), "com.example.tides");
        assert_eq!(info.name.as_deref(), Some("Tides"));
        assert_eq!(info.version.as_deref(), Some("7"));
        // No identifier in it: not listed.
        assert_eq!(
            parse_info_plist(&binary(&[("CFBundleName", "Tides")])),
            None
        );
    }

    /// A binary property list: one dictionary of ASCII strings of at most 255 bytes. Written by
    /// hand after Apple's format (`bplist00`), so the test does not depend on the crate's own
    /// writer.
    pub(crate) fn binary(entries: &[(&str, &str)]) -> Vec<u8> {
        let n = entries.len();
        assert!(n < 15);
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        offsets.push(out.len());
        out.push(0xD0 | n as u8);
        out.extend((1..=2 * n).map(|i| i as u8));
        for text in entries
            .iter()
            .map(|(k, _)| k)
            .chain(entries.iter().map(|(_, v)| v))
        {
            offsets.push(out.len());
            if text.len() < 15 {
                out.push(0x50 | text.len() as u8);
            } else {
                assert!(text.len() < 256);
                out.extend_from_slice(&[0x5F, 0x10, text.len() as u8]);
            }
            out.extend_from_slice(text.as_bytes());
        }
        let table = out.len();
        let wide = table >= 256;
        for offset in &offsets {
            if wide {
                out.extend_from_slice(&(*offset as u16).to_be_bytes());
            } else {
                out.push(*offset as u8);
            }
        }
        out.extend_from_slice(&[0; 6]);
        out.push(if wide { 2 } else { 1 });
        out.push(1);
        out.extend_from_slice(&(offsets.len() as u64).to_be_bytes());
        out.extend_from_slice(&0_u64.to_be_bytes());
        out.extend_from_slice(&(table as u64).to_be_bytes());
        out
    }

    #[test]
    fn the_names_fall_back_in_order() {
        let base = ("CFBundleIdentifier", "com.example.a");
        let info = parse_info_plist(&xml(&[base, ("CFBundleName", "Short")])).unwrap();
        assert_eq!(info.name.as_deref(), Some("Short"));
        assert_eq!(info.version, None);
        let info = parse_info_plist(&xml(&[base, ("CFBundleVersion", "9")])).unwrap();
        assert_eq!(info.name, None);
        assert_eq!(info.version.as_deref(), Some("9"));
        // An empty display name does not hide the bundle name.
        let info = parse_info_plist(&xml(&[
            base,
            ("CFBundleDisplayName", "  "),
            ("CFBundleName", "Short"),
        ]))
        .unwrap();
        assert_eq!(info.name.as_deref(), Some("Short"));
    }

    #[test]
    fn a_file_without_a_usable_identifier_is_not_an_application() {
        assert_eq!(
            parse_info_plist(&xml(&[("CFBundleName", "Nameless")])),
            None
        );
        for bad in [
            "",
            "   ",
            "com.example.two words",
            "$(PRODUCT_BUNDLE_IDENTIFIER)",
            "com.example/../x",
            "com.example\\x",
        ] {
            assert_eq!(
                parse_info_plist(&xml(&[("CFBundleIdentifier", bad)])),
                None,
                "{bad:?}"
            );
        }
        // White space around an identifier is dropped, as the system does.
        let info = parse_info_plist(&xml(&[("CFBundleIdentifier", " com.example.a\n")])).unwrap();
        assert_eq!(info.id.as_str(), "com.example.a");
    }

    #[test]
    fn a_damaged_file_is_not_an_application() {
        let good = xml(&[("CFBundleIdentifier", "com.example.a")]);
        // Cut anywhere before the end of the dictionary: never an application, never a panic.
        // (A file that only lacks its last line still says everything, and the parser reads it.)
        let end_of_dictionary = good.windows(7).position(|w| w == b"</dict>").unwrap() + 7;
        for cut in 0..end_of_dictionary {
            assert_eq!(parse_info_plist(&good[..cut]), None, "cut at {cut}");
        }
        assert_eq!(parse_info_plist(b""), None);
        assert_eq!(parse_info_plist(b"not a property list"), None);
        assert_eq!(parse_info_plist(b"bplist00"), None);
        assert_eq!(parse_info_plist(&[0xFF; 64]), None);
        // The top is an array or a string.
        assert_eq!(
            parse_info_plist(b"<plist version=\"1.0\"><array><string>CFBundleIdentifier</string><string>a.b</string></array></plist>"),
            None
        );
        assert_eq!(
            parse_info_plist(b"<plist version=\"1.0\"><string>a.b</string></plist>"),
            None
        );
    }

    #[test]
    fn only_the_top_dictionary_counts() {
        let nested = b"<plist version=\"1.0\"><dict>\
            <key>Inner</key><dict><key>CFBundleIdentifier</key><string>com.example.inner</string></dict>\
            <key>List</key><array><string>CFBundleIdentifier</string><string>com.example.list</string></array>\
            <key>Flag</key><true/>\
            <key>Number</key><integer>3</integer>\
            <key>CFBundleIdentifier</key><string>com.example.outer</string>\
            </dict></plist>";
        let info = parse_info_plist(nested).unwrap();
        assert_eq!(info.id.as_str(), "com.example.outer");
        // An identifier that is not a string is no identifier.
        let number = b"<plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><integer>3</integer></dict></plist>";
        assert_eq!(parse_info_plist(number), None);
    }

    #[test]
    fn very_deep_nesting_is_refused_and_does_not_cost_the_stack() {
        let mut deep = String::from("<plist version=\"1.0\"><dict><key>Deep</key>");
        deep.push_str(&"<array>".repeat(50_000));
        deep.push_str(&"</array>".repeat(50_000));
        deep.push_str(
            "<key>CFBundleIdentifier</key><string>com.example.deep</string></dict></plist>",
        );
        // Deeper than the parser allows: refused, and it returns.
        assert_eq!(parse_info_plist(deep.as_bytes()), None);
    }

    #[test]
    fn texts_for_showing_are_cleaned_and_cut() {
        assert_eq!(clean("  Notes\u{7}\n ", 10).as_deref(), Some("Notes"));
        assert_eq!(clean("\u{0}\t ", 10), None);
        assert_eq!(clean(&"x".repeat(500), MAX_NAME_CHARS).unwrap().len(), 200);
        assert_eq!(clean("ab cd", 3).as_deref(), Some("ab"));
        let info = parse_info_plist(&xml(&[
            ("CFBundleIdentifier", "com.example.a"),
            ("CFBundleShortVersionString", &"9".repeat(100)),
        ]))
        .unwrap();
        assert_eq!(info.version.unwrap().len(), MAX_VERSION_CHARS);
    }
}
