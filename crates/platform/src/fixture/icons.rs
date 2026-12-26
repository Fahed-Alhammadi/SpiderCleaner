//! The icons of the made-up system.
//!
//! Each is drawn from the application's identifier when it is asked for: a rounded square in
//! one of eight colours with one of four white shapes. No file holds one, and none is the
//! picture of a real product.

use super::sample;
use crate::AppIcon;
use spidercleaner_core::Platform;

/// The colours of the square. All are dark enough for a white shape.
const COLOURS: [&str; 8] = [
    "#2563a8", "#0f766e", "#b45309", "#7c3aed", "#be123c", "#3f6212", "#475569", "#a21caf",
];

/// The shapes: a circle, three bars, a diamond, a ring.
const SHAPES: [&str; 4] = [
    r##"<circle cx="32" cy="32" r="14" fill="#fff"/>"##,
    r##"<path fill="#fff" d="M16 18h32v6H16zM16 29h32v6H16zM16 40h32v6H16z"/>"##,
    r##"<path fill="#fff" d="M32 14 50 32 32 50 14 32z"/>"##,
    r##"<circle cx="32" cy="32" r="13" fill="none" stroke="#fff" stroke-width="6"/>"##,
];

/// The icon of the installed application `id` on `platform`. `None` for the one sample
/// application that has none: the last listed that is not SpiderCleaner itself.
pub(super) fn icon_for(platform: Platform, id: &str) -> Option<AppIcon> {
    if id == sample::without_icon(platform) {
        return None;
    }
    AppIcon::from_bytes(svg(id).into_bytes())
}

/// Which colour and which shape an identifier gets. The hash is FNV-1a with 32 bits, written
/// out here so that it is the same in every build and on every system.
fn choice(id: &str) -> (usize, usize) {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in id.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    ((hash % 8) as usize, ((hash / 8) % 4) as usize)
}

fn svg(id: &str) -> String {
    let (colour, shape) = choice(id);
    format!(
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#,
            r#"<rect width="64" height="64" rx="14" fill="{}"/>{}</svg>"#
        ),
        COLOURS[colour], SHAPES[shape]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::IconFormat;
    use std::collections::BTreeSet;

    #[test]
    fn the_drawing_is_a_small_svg_that_passes_the_check() {
        let text = svg("com.example.lumavane.notes");
        assert!(
            text.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#)
        );
        assert!(text.contains(r##"<rect width="64" height="64" rx="14" fill="#"##));
        assert!(text.ends_with("</svg>"));
        // Nothing that loads or runs: no address but the namespace, no script, no handler.
        assert_eq!(text.matches("http").count(), 1);
        for word in [
            "<script",
            "href",
            "url(",
            " on",
            "<image",
            "<use",
            "<foreignObject",
        ] {
            assert!(!text.contains(word), "{word}");
        }
        assert!(text.len() < 400);
        let icon = AppIcon::from_bytes(text.clone().into_bytes()).unwrap();
        assert_eq!(icon.format(), IconFormat::Svg);
        assert_eq!(icon.bytes(), text.as_bytes());
    }

    #[test]
    fn the_choice_is_fixed_for_an_identifier() {
        // Written down, so that a change of the hash is seen: the pictures of the README and
        // the contract file of the window follow these.
        assert_eq!(choice(""), (5, 0));
        assert_eq!(
            choice("com.example.lumavane.notes"),
            choice("com.example.lumavane.notes")
        );
        assert_eq!(svg("quillmoor-writer"), svg("quillmoor-writer"));
        assert_ne!(svg("quillmoor-writer"), svg("fennick-terminal"));
    }

    #[test]
    fn every_colour_and_every_shape_is_used() {
        let mut colours = BTreeSet::new();
        let mut shapes = BTreeSet::new();
        for n in 0..200 {
            let (colour, shape) = choice(&format!("com.example.app{n}"));
            assert!(colour < COLOURS.len() && shape < SHAPES.len());
            colours.insert(colour);
            shapes.insert(shape);
        }
        assert_eq!(colours.len(), 8);
        assert_eq!(shapes.len(), 4);
    }

    #[test]
    fn one_sample_on_each_system_has_no_icon() {
        for (platform, none, own) in [
            (
                Platform::Macos,
                "com.example.maplewick.printdriver",
                "io.spidercleaner.desktop",
            ),
            (Platform::Linux, "maplewick-printdriver", "spidercleaner"),
            (
                Platform::Windows,
                "{91D3E6B7-0A5C-4C28-8F4E-D7B2A6193E05}",
                "io.spidercleaner.desktop",
            ),
        ] {
            assert_eq!(sample::without_icon(platform), none);
            assert_eq!(icon_for(platform, none), None);
            assert!(icon_for(platform, "com.example.other").is_some());
            // SpiderCleaner itself is the last of the list and is not the one: the made-up
            // system has a drawing for it, and the app shows its own icon instead.
            assert!(icon_for(platform, own).is_some());
        }
        // The name alone decides nothing on another system.
        assert!(icon_for(Platform::Macos, "maplewick-printdriver").is_some());
    }
}
