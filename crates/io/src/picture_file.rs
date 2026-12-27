//! Photos and drawings to look at while working, from PNG or JPEG files.

use crate::image_file::decode_png_within;
use crate::{Result, invalid};
use pixel_core::{Clip, Color};
use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};

/// Extensions of the files that `open_picture` reads.
pub const PICTURE_EXTENSIONS: [&str; 3] = ["png", "jpg", "jpeg"];

const LONGEST: usize = 16384;
const MOST_PIXELS: usize = 1 << 27;
/// Larger pictures are shrunk to this, because more is hard to see and makes
/// project files large.
const KEPT: usize = 2048;

pub fn open_picture(bytes: &[u8]) -> Result<Clip> {
    let clip = if bytes.starts_with(b"\x89PNG") {
        decode_png_within(bytes, LONGEST, MOST_PIXELS)?
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        decode_jpeg(bytes)?
    } else {
        return Err(invalid("it is neither a PNG nor a JPEG picture"));
    };
    Ok(shrink_picture(clip))
}

fn decode_jpeg(bytes: &[u8]) -> Result<Clip> {
    let options = DecoderOptions::default()
        .set_max_width(LONGEST)
        .set_max_height(LONGEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| invalid(format!("{e:?}")))?;
    let (width, height) = decoder.dimensions().ok_or_else(|| invalid("it has no size"))?;
    if width * height > MOST_PIXELS {
        return Err(invalid(format!("it is {width} × {height} pixels, which is too large")));
    }
    let data = decoder.decode().map_err(|e| invalid(format!("{e:?}")))?;
    let colors: Vec<Color> = data.as_chunks().0.iter().map(|&[r, g, b]| Color::rgb(r, g, b)).collect();
    if colors.len() != width * height {
        return Err(invalid("it is damaged"));
    }
    let turn = decoder.exif().and_then(|e| orientation(e)).unwrap_or(1);
    Ok(oriented(Clip { width, height, colors }, turn))
}

/// Cameras often store a picture on its side, with a note of how to turn it.
fn orientation(exif: &[u8]) -> Option<u16> {
    let little = exif.starts_with(b"II");
    let short = |at: usize| {
        let b = exif.get(at..at + 2)?.try_into().ok()?;
        Some(if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    };
    let long = |at: usize| {
        let b = exif.get(at..at + 4)?.try_into().ok()?;
        Some(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize)
    };
    let list = long(4)?;
    let count = short(list)? as usize;
    let entry = (0..count).map(|i| list + 2 + i * 12).find(|&at| short(at) == Some(0x0112))?;
    short(entry + 8)
}

fn oriented(clip: Clip, turn: u16) -> Clip {
    let (w, h) = (clip.width, clip.height);
    let (width, height) = if (5..=8).contains(&turn) { (h, w) } else { (w, h) };
    // Where the pixel at x, y of the result comes from.
    let from = |x: usize, y: usize| match turn {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        8 => (w - 1 - y, x),
        _ => (x, y),
    };
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    let colors = places.map(|(x, y)| from(x, y)).map(|(x, y)| clip.colors[y * w + x]).collect();
    Clip { width, height, colors }
}

/// Averages neighbouring pixels until the picture is a reasonable size.
pub fn shrink_picture(clip: Clip) -> Clip {
    let by = clip.width.max(clip.height).div_ceil(KEPT);
    if by <= 1 {
        return clip;
    }
    let (width, height) = (clip.width.div_ceil(by), clip.height.div_ceil(by));
    let mut colors = Vec::with_capacity(width * height);
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        // Red, green and blue count as much as a pixel is solid.
        let mut sum = [0u32; 4];
        let mut count = 0;
        for row in y * by..((y + 1) * by).min(clip.height) {
            for c in &clip.colors[row * clip.width + x * by..][..by.min(clip.width - x * by)] {
                let a = c.a as u32;
                [c.r as u32 * a, c.g as u32 * a, c.b as u32 * a, a].iter().zip(&mut sum).for_each(|(v, s)| *s += v);
                count += 1;
            }
        }
        let [r, g, b, a] = sum;
        let part = |v: u32| (v / a.max(1)) as u8;
        colors.push(Color { r: part(r), g: part(g), b: part(b), a: (a / count) as u8 });
    }
    Clip { width, height, colors }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JPEG: &[u8] = include_bytes!("../testdata/red-blue.jpg");

    #[test]
    fn jpegs_open_the_right_way_up() {
        let flat = open_picture(JPEG).unwrap();
        assert_eq!((flat.width, flat.height), (32, 16));
        let red = |c: Color| c.r > 200 && c.b < 60;
        assert!(red(flat.colors[0]) && !red(flat.colors[31]));

        // The same with a note to turn it clockwise, in both byte orders.
        for (order, tag) in [
            (b"MM\0*\0\0\0\x08", [1, 18, 0, 3, 0, 0, 0, 1, 0, 6]),
            (b"II*\0\x08\0\0\0", [18, 1, 3, 0, 1, 0, 0, 0, 6, 0]),
        ] {
            let count: &[u8] = if order[0] == b'M' { &[0, 1] } else { &[1, 0] };
            let exif = [&b"Exif\0\0"[..], order, count, &tag, &[0; 6]].concat();
            let size = (exif.len() as u16 + 2).to_be_bytes();
            let turned = [&JPEG[..2], &[0xff, 0xe1], &size, &exif, &JPEG[2..]].concat();
            let clip = open_picture(&turned).unwrap();
            assert_eq!((clip.width, clip.height), (16, 32));
            assert!(red(clip.colors[0]) && red(clip.colors[15]) && !red(clip.colors[31 * 16]));
        }
    }

    #[test]
    fn every_orientation_keeps_all_pixels() {
        let colors: Vec<Color> = (0..6).map(|i| Color::rgb(i, 0, 0)).collect();
        let clip = Clip { width: 3, height: 2, colors };
        let see = |turn| oriented(clip.clone(), turn).colors.iter().map(|c| c.r).collect::<Vec<_>>();
        assert_eq!(see(1), [0, 1, 2, 3, 4, 5]);
        assert_eq!(see(3), [5, 4, 3, 2, 1, 0]);
        assert_eq!(see(6), [3, 0, 4, 1, 5, 2], "a quarter clockwise");
        assert_eq!(see(8), [2, 5, 1, 4, 0, 3], "a quarter back");
        for turn in 0..10 {
            let mut all = see(turn);
            all.sort();
            assert_eq!(all, [0, 1, 2, 3, 4, 5]);
        }
    }

    #[test]
    fn large_pictures_shrink() {
        let mut clip = Clip { width: 5000, height: 7, colors: vec![Color::rgb(90, 90, 90); 35000] };
        clip.colors[0] = Color::CLEAR;
        let small = shrink_picture(clip);
        assert_eq!((small.width, small.height, small.colors.len()), (1667, 3, 5001));
        assert_eq!((small.colors[0].r, small.colors[0].a), (90, 226));
        assert_eq!(small.colors[5000], Color::rgb(90, 90, 90));
    }

    #[test]
    fn damaged_pictures_never_panic() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..3000 {
            let mut bad = JPEG.to_vec();
            for _ in 0..1 + rnd(4) {
                let at = 2 + rnd(bad.len() - 2);
                bad[at] = rnd(256) as u8;
            }
            if rnd(4) == 0 {
                bad.truncate(rnd(JPEG.len()));
            }
            let _ = open_picture(&bad);
        }
        for text in ["", "II", "II*\0\u{8}\0\0\0\u{1}", "MM\0*\u{7f}\u{7f}\u{7f}\u{7f}"] {
            assert_eq!(orientation(text.as_bytes()), None);
        }
    }
}
