use crate::{Result, invalid};
use pixel_core::{Clip, Color, ColorMode, Document, FrameId, MAX_SIZE, Pixel, flatten};
use std::io::Cursor;

/// Largest side of an exported image.
pub const MAX_EXPORT_SIZE: usize = 16384;

pub fn encode_png(width: usize, height: usize, colors: &[Color]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let data: Vec<u8> = colors.iter().flat_map(|c| c.to_array()).collect();
    encoder.write_header().and_then(|mut w| w.write_image_data(&data)).map_err(invalid)?;
    Ok(out)
}

/// Any still PNG, up to the largest canvas size.
pub fn decode_png(bytes: &[u8]) -> Result<Clip> {
    decode_png_within(bytes, MAX_SIZE, MAX_SIZE * MAX_SIZE)
}

pub(crate) fn decode_png_within(bytes: &[u8], longest: usize, most_pixels: usize) -> Result<Clip> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let header = decoder.read_header_info().map_err(invalid)?;
    let (width, height) = (header.width as usize, header.height as usize);
    if width > longest || height > longest || width * height > most_pixels {
        return Err(invalid(format!("it is {width} × {height} pixels, which is too large")));
    }
    let mut reader = decoder.read_info().map_err(invalid)?;
    let size = reader.output_buffer_size().ok_or_else(|| invalid("it is too large"))?;
    let mut data = vec![0; size];
    let info = reader.next_frame(&mut data).map_err(invalid)?;
    let data = &data[..info.buffer_size()];
    let colors: Vec<Color> = match info.color_type {
        png::ColorType::Rgba => data.as_chunks().0.iter().map(|&[r, g, b, a]| Color::rgba(r, g, b, a)).collect(),
        png::ColorType::GrayscaleAlpha => data.as_chunks().0.iter().map(|&[g, a]| Color::rgba(g, g, g, a)).collect(),
        other => return Err(invalid(format!("unexpected colour type {other:?}"))),
    };
    Ok(Clip { width, height, colors })
}

/// The visible picture, each pixel enlarged to `scale` × `scale`.
pub fn export_png(doc: &Document, frame: FrameId, scale: usize) -> Result<Vec<u8>> {
    let (w, h) = (doc.width.saturating_mul(scale), doc.height.saturating_mul(scale));
    if scale == 0 || w > MAX_EXPORT_SIZE || h > MAX_EXPORT_SIZE {
        return Err(invalid(format!("an export can be at most {MAX_EXPORT_SIZE} pixels wide or high")));
    }
    encode_png(w, h, &enlarge(&flatten(doc, frame), doc.width, scale))
}

/// Turns each pixel into a block of `scale` × `scale`.
pub(crate) fn enlarge(small: &[Color], width: usize, scale: usize) -> Vec<Color> {
    let mut colors = Vec::with_capacity(small.len() * scale * scale);
    for row in small.chunks(width) {
        let start = colors.len();
        colors.extend(row.iter().flat_map(|&c| std::iter::repeat_n(c, scale)));
        for _ in 1..scale {
            colors.extend_from_within(start..start + width * scale);
        }
    }
    colors
}

/// A new document holding a picture. Its palette comes from the picture if
/// that has few enough colours to be a palette.
pub fn document_from_clip(clip: &Clip) -> Result<Document> {
    if clip.width == 0 || clip.height == 0 || clip.width > MAX_SIZE || clip.height > MAX_SIZE {
        return Err(invalid("its size is not supported"));
    }
    let mut doc = Document::new(clip.width, clip.height);
    take_palette(&mut doc, &clip.colors);
    let image = doc.image_mut(doc.layers[0].id, doc.frames[0].id);
    for (p, &c) in image.bounds().points().zip(&clip.colors) {
        image.set(p, Pixel::encode(c, ColorMode::Rgba, &[]));
    }
    Ok(doc)
}

/// Makes the picture's own colours the palette, if there are few enough.
pub(crate) fn take_palette(doc: &mut Document, colors: &[Color]) {
    const MOST: usize = 64;
    let mut palette: Vec<Color> = Vec::new();
    for &c in colors.iter().filter(|c| c.a != 0) {
        if !palette.contains(&c) {
            palette.push(c);
            if palette.len() > MOST {
                return;
            }
        }
    }
    if !palette.is_empty() {
        doc.palette = palette;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> Clip {
        let colors = vec![
            Color::rgb(1, 2, 3),
            Color::rgba(4, 5, 6, 7),
            Color::CLEAR,
            Color::rgb(1, 2, 3),
            Color::CLEAR,
            Color::rgb(9, 9, 9),
        ];
        Clip { width: 3, height: 2, colors }
    }

    #[test]
    fn png_round_trip_is_exact() {
        let c = clip();
        assert_eq!(decode_png(&encode_png(3, 2, &c.colors).unwrap()).unwrap(), c);
    }

    #[test]
    fn opening_a_picture_takes_its_palette() {
        let doc = document_from_clip(&clip()).unwrap();
        assert_eq!(doc.palette, [Color::rgb(1, 2, 3), Color::rgba(4, 5, 6, 7), Color::rgb(9, 9, 9)]);
        assert_eq!(flatten(&doc, doc.frames[0].id), clip().colors);
    }

    #[test]
    fn export_enlarges_without_blur() {
        let doc = document_from_clip(&clip()).unwrap();
        let big = decode_png(&export_png(&doc, doc.frames[0].id, 3).unwrap()).unwrap();
        assert_eq!((big.width, big.height), (9, 6));
        for (i, c) in big.colors.iter().enumerate() {
            assert_eq!(*c, clip().colors[i / 9 / 3 * 3 + i % 9 / 3]);
        }
        assert!(export_png(&doc, doc.frames[0].id, 99999).is_err());
        assert!(export_png(&doc, doc.frames[0].id, 0).is_err());
    }

    #[test]
    fn other_png_kinds_open() {
        for (kind, depth, data, expected) in [
            (
                png::ColorType::Grayscale,
                png::BitDepth::One,
                vec![0b1000_0000],
                [Color::rgb(255, 255, 255), Color::rgb(0, 0, 0)],
            ),
            (
                png::ColorType::Rgb,
                png::BitDepth::Eight,
                vec![1, 2, 3, 4, 5, 6],
                [Color::rgb(1, 2, 3), Color::rgb(4, 5, 6)],
            ),
            (png::ColorType::Indexed, png::BitDepth::Eight, vec![1, 0], [Color::rgb(4, 5, 6), Color::rgb(1, 2, 3)]),
            (
                png::ColorType::GrayscaleAlpha,
                png::BitDepth::Sixteen,
                vec![7, 0, 8, 0, 9, 0, 10, 0],
                [Color::rgba(7, 7, 7, 8), Color::rgba(9, 9, 9, 10)],
            ),
        ] {
            let mut out = Vec::new();
            let mut e = png::Encoder::new(&mut out, 2, 1);
            e.set_color(kind);
            e.set_depth(depth);
            if kind == png::ColorType::Indexed {
                e.set_palette(vec![1, 2, 3, 4, 5, 6]);
            }
            e.write_header().unwrap().write_image_data(&data).unwrap();
            assert_eq!(decode_png(&out).unwrap().colors, expected, "{kind:?}");
        }
    }
}
