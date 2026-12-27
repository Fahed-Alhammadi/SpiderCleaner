//! The picture of an application, from the form in which macOS hands it out.
//!
//! The system has the icon of a bundle in several sizes (19 for its general application icon
//! on macOS 27, up to 2048 pixels) and writes pictures as TIFF files, one page for each size.
//! This module says which size to take ([`order`]) and turns a TIFF into plain pixels
//! ([`from_tiff`]). It is plain code: it reads the bytes it is given and nothing else, and it
//! is tested on every system. The calls that ask macOS are in `real`.

use std::io::Cursor;
use tiff::ColorType;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::tags::Tag;

/// A TIFF above this size is not read. One size of 1024 pixels, not compressed, has 4 MiB.
/// (All sizes of one icon together have about 35 MiB. The binding never asks for that.)
pub const TIFF_MAX_BYTES: usize = 8 * 1024 * 1024;

/// The longest side of a page that is read. A larger page is passed over.
const MAX_SIDE: u32 = 1024;

/// No more pages than this are looked at. An icon of the system has about ten.
const MAX_PAGES: usize = 64;

/// What `ExtraSamples` says when the colours were multiplied with the alpha value already.
const ASSOCIATED_ALPHA: u16 = 1;

/// What `PlanarConfiguration` says when the samples of one pixel lie next to each other.
const CHUNKY: u16 = 1;

/// Picks one page of a TIFF and returns it as width, height and pixels: four bytes for each,
/// red, green, blue, alpha (not multiplied into the colours), row by row from the top.
///
/// The page is the first of [`order`]: the smallest one whose longer side is at least
/// `pixels`, and without such a page the largest. A page that cannot be read (more than 8 bits, another colour model, a
/// compression this build does not know, cut off) is passed over and the next best is taken.
/// `None`: no page could be read.
pub fn from_tiff(tiff: &[u8], pixels: u32) -> Option<(u32, u32, Vec<u8>)> {
    if tiff.len() > TIFF_MAX_BYTES {
        return None;
    }
    let mut limits = Limits::default();
    // One page of 1024 by 1024 with four bytes for each pixel.
    limits.decoding_buffer_size = 4 * 1024 * 1024;
    limits.intermediate_buffer_size = 4 * 1024 * 1024;
    limits.ifd_value_size = 64 * 1024;
    let mut decoder = Decoder::new(Cursor::new(tiff)).ok()?.with_limits(limits);

    // The size of every page, in the order of the file.
    let mut sizes: Vec<(u32, u32)> = Vec::new();
    for _ in 0..MAX_PAGES {
        // A page whose size cannot be read stays in the list, so that the numbers fit. With a
        // side of 0 it is never picked.
        sizes.push(decoder.dimensions().unwrap_or((0, 0)));
        if !decoder.more_images() || decoder.next_image().is_err() {
            break;
        }
    }
    order(&sizes, pixels)
        .into_iter()
        .find_map(|index| page(&mut decoder, index))
}

/// In which order the sizes of one icon are tried, as their numbers in `sizes` (width and
/// height in pixels): first every size whose longer side is at least `pixels`, the smallest in
/// front, then the others, the largest in front. Of two with the same longer side the earlier
/// one comes first. A size with a side of 0 or above 1024 is left out: it is never read.
pub fn order(sizes: &[(u32, u32)], pixels: u32) -> Vec<usize> {
    let mut usable: Vec<(usize, u32)> = sizes
        .iter()
        .enumerate()
        .filter(|&(_, &(width, height))| width > 0 && height > 0)
        .map(|(index, &(width, height))| (index, width.max(height)))
        .filter(|&(_, side)| side <= MAX_SIDE)
        .collect();
    // The sort keeps the order for equal keys.
    usable.sort_by_key(|&(_, side)| {
        if side >= pixels {
            (0, side)
        } else {
            (1, MAX_SIDE - side)
        }
    });
    usable.into_iter().map(|(index, _)| index).collect()
}

/// One page as RGBA with 8 bits. `None` for everything that is not RGB or RGBA with 8 bits
/// or with floats of 16 bits.
fn page(decoder: &mut Decoder<Cursor<&[u8]>>, index: usize) -> Option<(u32, u32, Vec<u8>)> {
    decoder.seek_to_image(index).ok()?;
    let (width, height) = decoder.dimensions().ok()?;
    // 8 bits is what the system's general icon has. The icon of a real application comes
    // with 16 bits; of those only floats are read (see below).
    let channels = match decoder.colortype().ok()? {
        ColorType::RGBA(8 | 16) => 4,
        ColorType::RGB(8 | 16) => 3,
        _ => return None,
    };
    let planar = decoder
        .find_tag_unsigned::<u16>(Tag::PlanarConfiguration)
        .ok()?;
    if planar.is_some_and(|planar| planar != CHUNKY) {
        return None;
    }
    let associated = channels == 4
        && decoder
            .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
            .ok()?
            .is_some_and(|extra| extra.first() == Some(&ASSOCIATED_ALPHA));
    let samples: Vec<u8> = match decoder.read_image().ok()? {
        DecodingResult::U8(samples) => samples,
        // Floats of 16 bits, 0 for nothing and 1 for full: what macOS writes for the icon
        // of a real application. They become the nearest of 256 steps.
        DecodingResult::F16(samples) => samples
            .iter()
            .map(|sample| step_of(sample.to_f32()))
            .collect(),
        _ => return None,
    };
    let count = usize::try_from(u64::from(width) * u64::from(height)).ok()?;
    if samples.len() != count.checked_mul(channels)? {
        return None;
    }
    let rgba = match channels {
        3 => samples
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[red, green, blue]| [red, green, blue, u8::MAX])
            .collect(),
        _ if associated => samples
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[red, green, blue, alpha]| {
                [
                    divide_out(red, alpha),
                    divide_out(green, alpha),
                    divide_out(blue, alpha),
                    alpha,
                ]
            })
            .collect(),
        _ => samples,
    };
    Some((width, height, rgba))
}

/// A sample from 0 to 1 as one of 256 steps. What lies outside is taken as the nearest end,
/// and what is no number as 0.
fn step_of(sample: f32) -> u8 {
    if sample.is_nan() {
        return 0;
    }
    let step = (sample.clamp(0.0, 1.0) * 255.0).round();
    // In 0 to 255 after the clamp, so the cast cannot cut anything off.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = step as u8;
    step
}

/// The colour value before it was multiplied with `alpha`. Nothing shows through a pixel with
/// alpha 0: its colour is 0.
fn divide_out(value: u8, alpha: u8) -> u8 {
    if alpha == 0 {
        return 0;
    }
    let (value, alpha) = (u32::from(value), u32::from(alpha));
    u8::try_from((value * 255 + alpha / 2) / alpha).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiff::encoder::{TiffEncoder, colortype};
    use tiff::tags::ExtraSamples;

    /// What kind of page a test writes.
    #[derive(Clone, Copy)]
    enum Kind {
        /// RGBA, the colours not multiplied.
        Plain,
        /// RGBA, the colours multiplied with alpha: what macOS writes.
        Associated,
        Rgb,
        /// RGBA with 16 bits for each sample: not read.
        Deep,
    }

    /// A TIFF with one square page for each entry. Every pixel of a page has the colour
    /// `[side, 2, 3, alpha]` (the side as far as it fits into a byte), so a test sees which
    /// page it got.
    fn tiff_of(pages: &[(u32, Kind)], alpha: u8) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        {
            let mut encoder = TiffEncoder::new(&mut bytes).unwrap();
            for &(side, kind) in pages {
                let count = usize::try_from(side * side).unwrap();
                let mark = u8::try_from(side % 251).unwrap();
                match kind {
                    Kind::Plain => {
                        let data = [mark, 2, 3, alpha].repeat(count);
                        encoder
                            .write_image::<colortype::RGBA8>(side, side, &data)
                            .unwrap();
                    }
                    Kind::Associated => {
                        let data = [mark, 2, 3, alpha].repeat(count);
                        // Three colours and one sample more, named as alpha that is multiplied in.
                        let mut image = encoder.new_image::<colortype::RGB8>(side, side).unwrap();
                        image
                            .extra_samples(&[ExtraSamples::AssociatedAlpha])
                            .unwrap();
                        image.write_data(&data).unwrap();
                    }
                    Kind::Rgb => {
                        let data = [mark, 2, 3].repeat(count);
                        encoder
                            .write_image::<colortype::RGB8>(side, side, &data)
                            .unwrap();
                    }
                    Kind::Deep => {
                        let data = [u16::from(mark), 2, 3, u16::from(alpha)].repeat(count);
                        encoder
                            .write_image::<colortype::RGBA16>(side, side, &data)
                            .unwrap();
                    }
                }
            }
        }
        bytes.into_inner()
    }

    fn side_of(tiff: &[u8], pixels: u32) -> Option<u32> {
        from_tiff(tiff, pixels).map(|(width, height, rgba)| {
            assert_eq!(width, height);
            assert_eq!(rgba.len(), usize::try_from(width * height * 4).unwrap());
            width
        })
    }

    #[test]
    fn the_smallest_page_that_is_large_enough_is_taken() {
        let sizes = [16, 32, 512, 128, 256, 64].map(|side| (side, Kind::Plain));
        let tiff = tiff_of(&sizes, 255);
        assert_eq!(side_of(&tiff, 128), Some(128));
        assert_eq!(side_of(&tiff, 100), Some(128));
        assert_eq!(side_of(&tiff, 129), Some(256));
        assert_eq!(side_of(&tiff, 1), Some(16));
        let (_, _, rgba) = from_tiff(&tiff, 128).unwrap();
        assert_eq!(rgba[..8], [128, 2, 3, 255, 128, 2, 3, 255]);
    }

    #[test]
    fn the_order_in_which_sizes_are_tried() {
        // The sizes the system has for its general application icon, shortened.
        let sizes = [
            (24, 24),
            (48, 48),
            (128, 128),
            (128, 128),
            (256, 256),
            (2048, 2048),
            (1024, 1024),
            (0, 512),
            (64, 512),
        ];
        // From 128 up, the earlier of two equal ones first, then down. Never 2048 or 0.
        assert_eq!(order(&sizes, 128), [2, 3, 4, 8, 6, 1, 0]);
        assert_eq!(order(&sizes, 2000), [6, 8, 4, 2, 3, 1, 0]);
        assert_eq!(order(&sizes, 0), [0, 1, 2, 3, 4, 8, 6]);
        assert_eq!(order(&[], 128), [0_usize; 0]);
        assert_eq!(order(&[(4096, 4096)], 128), [0_usize; 0]);
    }

    #[test]
    fn without_a_large_enough_page_the_largest_is_taken() {
        let tiff = tiff_of(
            &[(16, Kind::Plain), (64, Kind::Plain), (32, Kind::Plain)],
            255,
        );
        assert_eq!(side_of(&tiff, 128), Some(64));
    }

    #[test]
    fn a_page_above_1024_is_passed_over() {
        let tiff = tiff_of(&[(1025, Kind::Rgb), (64, Kind::Plain)], 255);
        assert_eq!(side_of(&tiff, 128), Some(64));
        assert_eq!(side_of(&tiff_of(&[(1025, Kind::Rgb)], 255), 128), None);
        assert_eq!(
            side_of(&tiff_of(&[(1024, Kind::Rgb)], 255), 128),
            Some(1024)
        );
    }

    #[test]
    fn a_page_that_cannot_be_read_is_passed_over() {
        // The page of 128 has 16 bits: the next larger one is taken, then the smaller ones.
        let tiff = tiff_of(
            &[(64, Kind::Plain), (128, Kind::Deep), (256, Kind::Plain)],
            255,
        );
        assert_eq!(side_of(&tiff, 128), Some(256));
        let tiff = tiff_of(&[(64, Kind::Plain), (128, Kind::Deep)], 255);
        assert_eq!(side_of(&tiff, 128), Some(64));
        assert_eq!(side_of(&tiff_of(&[(128, Kind::Deep)], 255), 128), None);
    }

    /// A TIFF with one square page as macOS writes the icon of a real application: four
    /// samples for each pixel, each a float of 16 bits, the colours multiplied with alpha,
    /// not compressed, most significant byte first. Every pixel has the four `samples`.
    fn float_tiff_of(side: u16, samples: [u16; 4]) -> Vec<u8> {
        let pixels = usize::from(side) * usize::from(side);
        let data_len = u32::try_from(pixels * 8).unwrap();
        // Header (8), the four bit counts (8), the four sample formats (8), then the pixels.
        let (bits_at, formats_at, data_at) = (8_u32, 16_u32, 24_u32);
        let directory_at = data_at + data_len;
        let mut out = Vec::new();
        out.extend_from_slice(b"MM\0\x2a");
        out.extend_from_slice(&directory_at.to_be_bytes());
        for value in [16_u16, 16, 16, 16, 3, 3, 3, 3] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        for _ in 0..pixels {
            for sample in samples {
                out.extend_from_slice(&sample.to_be_bytes());
            }
        }
        const SHORT: u16 = 3;
        const LONG: u16 = 4;
        let short = |value: u16| u32::from(value) << 16;
        let entries: [(u16, u16, u32, u32); 12] = [
            (256, SHORT, 1, short(side)), // ImageWidth
            (257, SHORT, 1, short(side)), // ImageLength
            (258, SHORT, 4, bits_at),     // BitsPerSample
            (259, SHORT, 1, short(1)),    // Compression: none
            (262, SHORT, 1, short(2)),    // PhotometricInterpretation: RGB
            (273, LONG, 1, data_at),      // StripOffsets
            (277, SHORT, 1, short(4)),    // SamplesPerPixel
            (278, SHORT, 1, short(side)), // RowsPerStrip
            (279, LONG, 1, data_len),     // StripByteCounts
            (284, SHORT, 1, short(1)),    // PlanarConfiguration: chunky
            (338, SHORT, 1, short(1)),    // ExtraSamples: associated alpha
            (339, SHORT, 4, formats_at),  // SampleFormat: IEEE float
        ];
        out.extend_from_slice(&u16::try_from(entries.len()).unwrap().to_be_bytes());
        for (tag, kind, count, value) in entries {
            out.extend_from_slice(&tag.to_be_bytes());
            out.extend_from_slice(&kind.to_be_bytes());
            out.extend_from_slice(&count.to_be_bytes());
            out.extend_from_slice(&value.to_be_bytes());
        }
        out.extend_from_slice(&0_u32.to_be_bytes());
        out
    }

    /// The icon of a real application comes with floats of 16 bits (seen on macOS 27 for
    /// every bundle with an icon of its own; the system's general icon has 8 bits).
    #[test]
    fn a_page_of_16_bit_floats_is_read() {
        // Halves as bits: 0.0, 0.25, 0.5 and 1.0.
        const ZERO: u16 = 0x0000;
        const QUARTER: u16 = 0x3400;
        const HALF: u16 = 0x3800;
        const ONE: u16 = 0x3c00;
        let (width, height, rgba) =
            from_tiff(&float_tiff_of(4, [ONE, HALF, ZERO, ONE]), 128).unwrap();
        assert_eq!((width, height), (4, 4));
        assert_eq!(rgba, [255, 128, 0, 255].repeat(16));
        // The colours are multiplied with alpha: a quarter of a half is a half.
        let (_, _, rgba) = from_tiff(&float_tiff_of(2, [HALF, QUARTER, ZERO, HALF]), 128).unwrap();
        assert_eq!(rgba, [255, 128, 0, 128].repeat(4));
        // Values outside 0 to 1 and what is no number do not wrap around: 2.0, -1.0, NaN.
        let (_, _, rgba) =
            from_tiff(&float_tiff_of(1, [0x4000, 0xbc00, 0x7e00, ONE]), 128).unwrap();
        assert_eq!(rgba, [255, 0, 0, 255]);
    }

    #[test]
    fn rgb_gets_a_full_alpha() {
        let (width, height, rgba) = from_tiff(&tiff_of(&[(2, Kind::Rgb)], 0), 128).unwrap();
        assert_eq!((width, height), (2, 2));
        assert_eq!(rgba, [2, 2, 3, 255].repeat(4));
    }

    #[test]
    fn colours_multiplied_with_alpha_are_divided_out() {
        // 100 of 128 is 199 of 255. A plain page is left as it is.
        let tiff = tiff_of(&[(100, Kind::Associated)], 128);
        let (_, _, rgba) = from_tiff(&tiff, 128).unwrap();
        assert_eq!(rgba[..4], [199, 4, 6, 128]);
        let tiff = tiff_of(&[(100, Kind::Plain)], 128);
        let (_, _, rgba) = from_tiff(&tiff, 128).unwrap();
        assert_eq!(rgba[..4], [100, 2, 3, 128]);
        // Nothing shows through alpha 0, and a value above its alpha does not wrap around.
        let tiff = tiff_of(&[(100, Kind::Associated)], 0);
        let (_, _, rgba) = from_tiff(&tiff, 128).unwrap();
        assert_eq!(rgba[..4], [0, 0, 0, 0]);
        assert_eq!(divide_out(200, 100), 255);
        assert_eq!(divide_out(255, 255), 255);
        assert_eq!(divide_out(7, 255), 7);
    }

    #[test]
    fn what_is_no_tiff_gives_nothing() {
        assert_eq!(from_tiff(&[], 128), None);
        assert_eq!(from_tiff(b"not a picture", 128), None);
        assert_eq!(from_tiff(&[0x89, b'P', b'N', b'G'], 128), None);
        // Cut off in the middle: no panic, and no picture unless a whole page is left.
        let whole = tiff_of(&[(64, Kind::Plain)], 255);
        for cut in [1, 8, whole.len() / 2, whole.len() - 1] {
            let _ = from_tiff(&whole[..cut], 128);
        }
        assert_eq!(from_tiff(&whole[..8], 128), None);
    }

    #[test]
    fn a_tiff_above_the_limit_is_not_read() {
        let mut tiff = tiff_of(&[(64, Kind::Plain)], 255);
        assert!(from_tiff(&tiff, 128).is_some());
        // Bytes after the end do not disturb a TIFF. Only the size decides here.
        tiff.resize(TIFF_MAX_BYTES, 0);
        assert!(from_tiff(&tiff, 128).is_some());
        tiff.push(0);
        assert_eq!(from_tiff(&tiff, 128), None);
    }
}
