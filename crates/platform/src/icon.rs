//! The picture of an application, as it crosses from an adapter to the window.
//!
//! Only two formats cross: PNG and SVG. Everything else is "no icon", and so is a picture
//! above [`ICON_MAX_BYTES`], a PNG whose header names a side above 1024 pixels and an SVG
//! that does not pass the screen of [`AppIcon::from_bytes`]. An adapter that gets plain pixels from its system (macOS,
//! Windows) hands them to [`AppIcon::from_rgba`]. An adapter that reads a file (Linux) hands
//! the bytes to [`AppIcon::from_bytes`]. There is no other way to make an [`AppIcon`], so
//! whatever holds one holds checked bytes.

/// One icon is at most this large: 256 KiB.
pub const ICON_MAX_BYTES: usize = 262_144;

/// The longest side [`AppIcon::from_rgba`] takes, in pixels.
const MAX_SIDE: u32 = 1024;

/// The eight bytes every PNG file starts with.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// An SVG is at most this large: 128 KiB.
pub const SVG_MAX_BYTES: usize = 131_072;

/// Text an SVG must not contain, in small letters. Each one loads, embeds or declares
/// something a plain drawing does not need.
const SVG_REFUSED: [&[u8]; 6] = [
    b"<!doctype",
    b"<!entity",
    b"<foreignobject",
    b"<script",
    b"<iframe",
    b"<image",
];

/// How often an SVG may contain each of these, in small letters. They repeat or redraw other
/// parts, so many of them make a small file slow to draw.
const SVG_COUNTED: [(&[u8], usize); 3] = [(b"<use", 16), (b"<filter", 8), (b"<pattern", 4)];

/// What the bytes of an icon are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconFormat {
    Png,
    Svg,
}

/// The checked picture of one application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIcon {
    format: IconFormat,
    bytes: Vec<u8>,
}

/// True when the first chunk of a PNG is its header and names a width and a height from 1 to
/// 1024. The picture itself is not decoded.
fn png_header_fits(bytes: &[u8]) -> bool {
    let side = |at: usize| -> Option<u32> {
        let four: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(four))
    };
    let fits = |side: Option<u32>| side.is_some_and(|side| (1..=MAX_SIDE).contains(&side));
    bytes.get(12..16) == Some(b"IHDR") && fits(side(16)) && fits(side(20))
}

/// How often `needle` stands in `text`.
fn count(text: &[u8], needle: &[u8]) -> usize {
    text.windows(needle.len())
        .filter(|window| *window == needle)
        .count()
}

/// A screen against drawings that exhaust the web view: too large, with parts that load or
/// embed something, or with too many parts that repeat others. It is a heuristic, not a
/// proof. It reads the text as bytes and does not parse it, so it also refuses a harmless
/// drawing that only mentions one of the words.
fn svg_is_plain(bytes: &[u8]) -> bool {
    if bytes.len() > SVG_MAX_BYTES {
        return false;
    }
    let small = bytes.to_ascii_lowercase();
    SVG_REFUSED.iter().all(|word| count(&small, word) == 0)
        && SVG_COUNTED
            .iter()
            .all(|(word, most)| count(&small, word) <= *most)
}

impl AppIcon {
    /// Takes the bytes of a picture file. `None` for anything that is not a PNG or an SVG,
    /// for nothing at all and for more than [`ICON_MAX_BYTES`].
    ///
    /// A PNG is known by its eight signature bytes. Its first chunk must be `IHDR` with a
    /// width and a height from 1 to 1024.
    ///
    /// An SVG must be UTF-8 text that contains `<svg`, of at most [`SVG_MAX_BYTES`]. It is
    /// refused when it contains `<!doctype`, `<!entity`, `<foreignobject`, `<script`,
    /// `<iframe` or `<image` in any case of letters, and when it has more than 16 `<use`,
    /// 8 `<filter` or 4 `<pattern`. This is a screen against pictures that exhaust the web
    /// view. It is a heuristic, not a proof.
    pub fn from_bytes(bytes: Vec<u8>) -> Option<AppIcon> {
        if bytes.is_empty() || bytes.len() > ICON_MAX_BYTES {
            return None;
        }
        let format = if bytes.starts_with(&PNG_SIGNATURE) {
            if !png_header_fits(&bytes) {
                return None;
            }
            IconFormat::Png
        } else if std::str::from_utf8(&bytes).is_ok_and(|text| text.contains("<svg")) {
            if !svg_is_plain(&bytes) {
                return None;
            }
            IconFormat::Svg
        } else {
            return None;
        };
        Some(AppIcon { format, bytes })
    }

    /// Writes a PNG from plain pixels: four bytes for each, red, green, blue, alpha, row by
    /// row from the top. `None` when a side is 0 or above 1024, when `rgba` is not exactly
    /// `width * height * 4` bytes long, and when the PNG is larger than [`ICON_MAX_BYTES`].
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Option<AppIcon> {
        if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
            return None;
        }
        // Both sides are at most 1024, so the count fits.
        let expected = usize::try_from(u64::from(width) * u64::from(height) * 4).ok()?;
        if rgba.len() != expected {
            return None;
        }
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
        writer.finish().ok()?;
        // The same check as for a file: the limit holds for both ways in.
        AppIcon::from_bytes(bytes)
    }

    pub fn format(&self) -> IconFormat {
        self.format
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"/>"#;

    /// Pixels that do not compress: a small generator with a fixed start.
    fn noise(len: usize) -> Vec<u8> {
        let mut state: u32 = 0x1234_5678;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state.to_be_bytes()[0]
            })
            .collect()
    }

    #[test]
    fn a_png_of_one_pixel_is_taken() {
        let made = AppIcon::from_rgba(1, 1, &[10, 20, 30, 255]).unwrap();
        assert_eq!(made.format(), IconFormat::Png);
        assert_eq!(made.bytes()[..8], PNG_SIGNATURE);
        let read = AppIcon::from_bytes(made.bytes().to_vec()).unwrap();
        assert_eq!(read, made);
    }

    #[test]
    fn an_svg_is_taken() {
        let icon = AppIcon::from_bytes(SVG.as_bytes().to_vec()).unwrap();
        assert_eq!(icon.format(), IconFormat::Svg);
        assert_eq!(icon.bytes(), SVG.as_bytes());
        // With the XML line in front as well.
        let long = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{SVG}");
        assert_eq!(
            AppIcon::from_bytes(long.into_bytes()).unwrap().format(),
            IconFormat::Svg
        );
    }

    #[test]
    fn other_formats_are_no_icon() {
        let refused: [&[u8]; 8] = [
            b"",
            b"GIF89a\x01\x00\x01\x00\x00\x00\x00;",
            b"/* XPM */\nstatic char *icon[] = {\"1 1 1 1\", \"a c #000000\", \"a\"};",
            b"<!DOCTYPE html><html><body><img src=x></body></html>",
            // Not UTF-8 and not a PNG, although the text names an SVG.
            b"\xff\xfe<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
            // The first bytes of a PNG, but not all eight.
            b"\x89PNG\r\n\x1a",
            // An ICO file and a JPEG.
            b"\x00\x00\x01\x00\x01\x00\x10\x10",
            b"\xff\xd8\xff\xe0\x00\x10JFIF",
        ];
        for bytes in refused {
            assert_eq!(AppIcon::from_bytes(bytes.to_vec()), None, "{bytes:?}");
        }
    }

    /// The start of a PNG file: signature, then the header chunk with these sides.
    fn png_start(width: u32, height: u32) -> Vec<u8> {
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn the_limit_is_exact() {
        assert_eq!(ICON_MAX_BYTES, 256 * 1024);
        let mut png = png_start(64, 64);
        png.resize(ICON_MAX_BYTES, 0);
        assert!(AppIcon::from_bytes(png.clone()).is_some());
        png.push(0);
        assert_eq!(png.len(), 262_145);
        assert_eq!(AppIcon::from_bytes(png), None);

        // An SVG has the smaller limit.
        assert_eq!(SVG_MAX_BYTES, 128 * 1024);
        let mut svg = SVG.as_bytes().to_vec();
        svg.resize(SVG_MAX_BYTES, b' ');
        assert!(AppIcon::from_bytes(svg.clone()).is_some());
        svg.push(b' ');
        assert_eq!(svg.len(), 131_073);
        assert_eq!(AppIcon::from_bytes(svg), None);
    }

    #[test]
    fn a_png_must_start_with_a_header_of_1_to_1024_pixels() {
        for (width, height) in [(1, 1), (1024, 1024), (1, 1024), (128, 128)] {
            let icon = AppIcon::from_bytes(png_start(width, height)).unwrap();
            assert_eq!(icon.format(), IconFormat::Png, "{width} x {height}");
        }
        for (width, height) in [
            (0, 1),
            (1, 0),
            (1025, 1),
            (1, 1025),
            (65_535, 65_535),
            (u32::MAX, 1),
            (0x8000_0000, 0x8000_0000),
        ] {
            assert_eq!(
                AppIcon::from_bytes(png_start(width, height)),
                None,
                "{width} x {height}"
            );
        }
        // The signature alone, and a header that is cut off before the height ends.
        assert_eq!(AppIcon::from_bytes(PNG_SIGNATURE.to_vec()), None);
        let whole = png_start(16, 16);
        for len in 8..24 {
            assert_eq!(AppIcon::from_bytes(whole[..len].to_vec()), None, "{len}");
        }
        assert!(AppIcon::from_bytes(whole[..24].to_vec()).is_some());
        // Another chunk first, with good sides where the header would have them.
        for name in [b"IDAT", b"ihdr", b"CgBI", b"IHDX"] {
            let mut other = png_start(16, 16);
            other[12..16].copy_from_slice(name);
            assert_eq!(AppIcon::from_bytes(other), None, "{name:?}");
        }
    }

    fn svg_with(inside: &str) -> Option<AppIcon> {
        AppIcon::from_bytes(
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg">{inside}</svg>"#).into_bytes(),
        )
    }

    #[test]
    fn an_svg_that_loads_embeds_or_declares_is_no_icon() {
        for inside in [
            "<script>1</script>",
            "<SCRIPT>1</SCRIPT>",
            "<sCrIpT href=\"x\"/>",
            "<foreignObject><p/></foreignObject>",
            "<FOREIGNOBJECT/>",
            "<iframe src=\"x\"/>",
            "<IFrame/>",
            "<image href=\"data:image/png;base64,AAAA\"/>",
            "<Image xlink:href=\"/etc/hostname\"/>",
            "<!-- <script -->",
        ] {
            assert_eq!(svg_with(inside), None, "{inside}");
        }
        for before in [
            "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\">",
            "<!doctype svg>",
            "<!DOCTYPE svg [<!ENTITY a \"aaaaaaaaaa\">]>",
            "<!DocType svg [<!Entity b \"&a;&a;&a;&a;\">]>",
        ] {
            let text = format!("{before}{SVG}");
            assert_eq!(AppIcon::from_bytes(text.into_bytes()), None, "{before}");
        }
        // An entity without a document type is refused for itself.
        assert_eq!(svg_with("<!ENTITY a \"b\">"), None);
        // Plain shapes pass, and so does a word that only looks alike.
        for inside in [
            "<path d=\"M0 0h1v1z\"/><circle r=\"1\"/><g><rect width=\"1\" height=\"1\"/></g>",
            "<defs><linearGradient id=\"g\"><stop offset=\"0\"/></linearGradient></defs>",
            "<title>script, image and iframe</title>",
            "<text>&lt;script</text>",
        ] {
            assert!(svg_with(inside).is_some(), "{inside}");
        }
    }

    #[test]
    fn an_svg_with_too_many_repeating_parts_is_no_icon() {
        for (part, most) in [
            ("<use href=\"#a\"/>", 16),
            ("<USE href=\"#a\"/>", 16),
            ("<filter id=\"f\"/>", 8),
            ("<Filter id=\"f\"/>", 8),
            ("<pattern id=\"p\"/>", 4),
            ("<PATTERN id=\"p\"/>", 4),
        ] {
            assert!(svg_with(&part.repeat(most)).is_some(), "{most} of {part}");
            assert_eq!(svg_with(&part.repeat(most + 1)), None, "{part}");
        }
        // Each kind is counted for itself.
        let mixed = [
            "<use href=\"#a\"/>".repeat(16),
            "<filter id=\"f\"/>".repeat(8),
            "<pattern id=\"p\"/>".repeat(4),
        ]
        .concat();
        assert!(svg_with(&mixed).is_some());
    }

    #[test]
    fn pixels_become_a_png_that_reads_back() {
        let rgba: Vec<u8> = (0..2 * 3 * 4).map(|n| (n * 9) as u8).collect();
        let icon = AppIcon::from_rgba(2, 3, &rgba).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(icon.bytes()))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (2, 3));
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        assert_eq!(frame.bit_depth, png::BitDepth::Eight);
        assert_eq!(pixels[..frame.buffer_size()], rgba[..]);
    }

    #[test]
    fn pixels_of_a_wrong_count_are_no_icon() {
        assert_eq!(AppIcon::from_rgba(2, 2, &[0; 15]), None);
        assert_eq!(AppIcon::from_rgba(2, 2, &[0; 17]), None);
        assert_eq!(AppIcon::from_rgba(2, 2, &[]), None);
        // Three bytes for each pixel is not what is asked for.
        assert_eq!(AppIcon::from_rgba(2, 2, &[0; 12]), None);
        assert!(AppIcon::from_rgba(2, 2, &[0; 16]).is_some());
    }

    #[test]
    fn sides_of_nothing_or_above_1024_are_no_icon() {
        assert_eq!(AppIcon::from_rgba(0, 0, &[]), None);
        assert_eq!(AppIcon::from_rgba(0, 4, &[]), None);
        assert_eq!(AppIcon::from_rgba(4, 0, &[]), None);
        assert_eq!(AppIcon::from_rgba(1025, 1, &[0; 1025 * 4]), None);
        assert_eq!(AppIcon::from_rgba(1, 1025, &[0; 1025 * 4]), None);
        // A width times a height that does not fit the count of a small machine.
        assert_eq!(AppIcon::from_rgba(u32::MAX, u32::MAX, &[0; 4]), None);
        assert!(AppIcon::from_rgba(1024, 1, &[0; 1024 * 4]).is_some());
        // One plain colour at the largest size is small as a PNG.
        let plain = vec![255; 1024 * 1024 * 4];
        let icon = AppIcon::from_rgba(1024, 1024, &plain).unwrap();
        assert!(icon.bytes().len() <= ICON_MAX_BYTES);
    }

    #[test]
    fn a_png_above_the_limit_is_no_icon() {
        let rgba = noise(512 * 512 * 4);
        assert_eq!(AppIcon::from_rgba(512, 512, &rgba), None);
    }
}
