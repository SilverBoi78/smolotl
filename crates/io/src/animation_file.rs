use crate::image_file::{MAX_EXPORT_SIZE, encode_png, enlarge};
use crate::{Result, invalid};
use pixel_core::{Color, Direction, Document, FrameId, flatten};
use serde::Serialize;
use std::collections::{HashMap, hash_map};

fn check(doc: &Document, frames: &[FrameId], scale: usize) -> Result<()> {
    if frames.is_empty() || frames.iter().any(|&f| doc.frame_index(f).is_none()) {
        return Err(invalid("there are no frames to export"));
    }
    let longest = doc.width.max(doc.height).saturating_mul(scale);
    if scale == 0 || longest > MAX_EXPORT_SIZE {
        return Err(too_large());
    }
    Ok(())
}

fn too_large() -> crate::Error {
    invalid(format!("an export can be at most {MAX_EXPORT_SIZE} pixels wide or high"))
}

/// An endlessly repeating GIF of `frames`, in the order given.
///
/// GIFs have no partial transparency, so pixels become either solid or clear.
/// Up to 255 colours stay exact; beyond that each frame is reduced to its best 255.
pub fn export_gif(doc: &Document, frames: &[FrameId], scale: usize) -> Result<Vec<u8>> {
    check(doc, frames, scale)?;
    let (w, h) = ((doc.width * scale) as u16, (doc.height * scale) as u16);
    let pictures: HashMap<FrameId, Vec<Color>> = frames.iter().map(|&f| (f, solid(flatten(doc, f)))).collect();

    // Index 0 is transparent.
    let mut palette: Vec<Color> = vec![Color::CLEAR];
    let mut index = HashMap::from([(Color::CLEAR, 0u8)]);
    let mut exact = true;
    'all: for &c in frames.iter().flat_map(|f| &pictures[f]) {
        if let hash_map::Entry::Vacant(e) = index.entry(c) {
            if palette.len() == 256 {
                exact = false;
                break 'all;
            }
            e.insert(palette.len() as u8);
            palette.push(c);
        }
    }

    let mut out = Vec::new();
    let table: Vec<u8> = if exact { palette.iter().flat_map(|c| [c.r, c.g, c.b]).collect() } else { vec![] };
    let mut encoder = gif::Encoder::new(&mut out, w, h, &table).map_err(invalid)?;
    encoder.set_repeat(gif::Repeat::Infinite).map_err(invalid)?;
    // Rounding each frame alone would drift, so round the running time instead.
    let (mut elapsed, mut written) = (0u64, 0u64);
    for f in frames {
        let picture = enlarge(&pictures[f], doc.width, scale);
        let mut frame = if exact {
            let pixels: Vec<u8> = picture.iter().map(|c| index[c]).collect();
            gif::Frame { width: w, height: h, buffer: pixels.into(), transparent: Some(0), ..Default::default() }
        } else {
            let mut bytes: Vec<u8> = picture.iter().flat_map(|c| c.to_array()).collect();
            gif::Frame::from_rgba_speed(w, h, &mut bytes, 10)
        };
        elapsed += doc.duration(*f) as u64;
        // Viewers play delays under 2 hundredths of a second far too slowly.
        let delay = ((elapsed + 5) / 10).saturating_sub(written).clamp(2, u16::MAX as u64);
        written += delay;
        frame.delay = delay as u16;
        frame.dispose = gif::DisposalMethod::Background;
        encoder.write_frame(&frame).map_err(invalid)?;
    }
    drop(encoder);
    Ok(out)
}

fn solid(mut colors: Vec<Color>) -> Vec<Color> {
    for c in &mut colors {
        *c = if c.a < 128 { Color::CLEAR } else { Color { a: 255, ..*c } };
    }
    colors
}

/// All frames in one picture, with a description of where each one is.
pub struct SpriteSheet {
    pub png: Vec<u8>,
    /// Laid out like Aseprite's, which many game engines can already read.
    pub json: Vec<u8>,
}

/// `frames` must be a run of neighbours in playing order. They fill rows of
/// `columns` from the top left. `image_name` is the file the picture will be in.
pub fn export_sheet(
    doc: &Document,
    frames: &[FrameId],
    columns: usize,
    scale: usize,
    image_name: &str,
) -> Result<SpriteSheet> {
    check(doc, frames, scale)?;
    let columns = columns.clamp(1, frames.len());
    let (w, h) = (doc.width * scale, doc.height * scale);
    let (sheet_w, sheet_h) = (w * columns, h * frames.len().div_ceil(columns));
    if sheet_w > MAX_EXPORT_SIZE || sheet_h > MAX_EXPORT_SIZE {
        return Err(too_large());
    }
    let mut sheet = vec![Color::CLEAR; sheet_w * sheet_h];
    let mut entries = vec![];
    let stem = image_name.rsplit_once('.').map_or(image_name, |(stem, _)| stem);
    for (i, &f) in frames.iter().enumerate() {
        let (x, y) = (i % columns * w, i / columns * h);
        for (row, line) in enlarge(&flatten(doc, f), doc.width, scale).chunks(w).enumerate() {
            let start = (y + row) * sheet_w + x;
            sheet[start..start + w].copy_from_slice(line);
        }
        entries.push(Entry {
            filename: format!("{stem} {i}"),
            frame: Area { x, y, w, h },
            rotated: false,
            trimmed: false,
            sprite_source_size: Area { x: 0, y: 0, w, h },
            source_size: Size { w, h },
            duration: doc.duration(f),
        });
    }
    let first = doc.frame_index(frames[0]).unwrap();
    let last = first + frames.len() - 1;
    let tags = doc.tags.iter().filter_map(|t| {
        let (a, b) = doc.tag_range(t);
        let direction = match t.direction {
            Direction::Forward => "forward",
            Direction::Reverse => "reverse",
            Direction::PingPong => "pingpong",
        };
        (a >= first && b <= last).then(|| TagEntry { name: t.name.clone(), from: a - first, to: b - first, direction })
    });
    let data = Data {
        frames: entries,
        meta: Meta {
            app: "Pixel Art Tool",
            version: env!("CARGO_PKG_VERSION"),
            image: image_name.to_owned(),
            format: "RGBA8888",
            size: Size { w: sheet_w, h: sheet_h },
            scale: scale.to_string(),
            frame_tags: tags.collect(),
        },
    };
    Ok(SpriteSheet {
        png: encode_png(sheet_w, sheet_h, &sheet)?,
        json: serde_json::to_vec_pretty(&data).map_err(invalid)?,
    })
}

#[derive(Serialize)]
struct Data {
    frames: Vec<Entry>,
    meta: Meta,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    filename: String,
    frame: Area,
    rotated: bool,
    trimmed: bool,
    sprite_source_size: Area,
    source_size: Size,
    duration: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    app: &'static str,
    version: &'static str,
    image: String,
    format: &'static str,
    size: Size,
    scale: String,
    frame_tags: Vec<TagEntry>,
}

#[derive(Serialize)]
struct TagEntry {
    name: String,
    from: usize,
    to: usize,
    direction: &'static str,
}

#[derive(Serialize)]
struct Area {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

#[derive(Serialize)]
struct Size {
    w: usize,
    h: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode_png;
    use pixel_core::{Command, Editor, Point, Tag, Tool};

    const RED: Color = Color::rgb(255, 0, 0);

    /// A red dot walking right and starting over after four steps.
    fn walk(frames: i32) -> Document {
        let mut e = Editor::new(Document::new(4, 2));
        e.settings.color = RED;
        for i in 0..frames {
            if i > 0 {
                e.run(Command::AddFrame { copy: false });
            }
            e.press(Tool::Pencil, Point { x: i % 4, y: 1 }, false);
            e.release();
        }
        e.run(Command::SetAllDurations(125));
        e.doc().clone()
    }

    fn ids(doc: &Document) -> Vec<FrameId> {
        doc.play_order(None)
    }

    fn read_gif(bytes: &[u8]) -> Vec<(u16, Vec<u8>)> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut reader = options.read_info(bytes).unwrap();
        assert_eq!(reader.repeat(), gif::Repeat::Infinite);
        let mut out = vec![];
        while let Some(f) = reader.read_next_frame().unwrap() {
            assert_eq!(f.dispose, gif::DisposalMethod::Background);
            out.push((f.delay, f.buffer.to_vec()));
        }
        out
    }

    #[test]
    fn gif_frames_are_exact_and_keep_time() {
        let doc = walk(4);
        let frames = read_gif(&export_gif(&doc, &ids(&doc), 1).unwrap());
        assert_eq!(frames.iter().map(|f| f.0).sum::<u16>(), 50, "4 × 125 ms");
        for (i, (_, pixels)) in frames.iter().enumerate() {
            let expected: Vec<u8> = (0..8).flat_map(|p| if p == 4 + i { [255, 0, 0, 255] } else { [0; 4] }).collect();
            // Colour does not matter where the picture is transparent.
            let seen: Vec<u8> =
                pixels.chunks(4).flat_map(|p| if p[3] == 0 { [0; 4] } else { [p[0], p[1], p[2], p[3]] }).collect();
            assert_eq!(seen, expected, "frame {i}");
        }
        assert_eq!(read_gif(&export_gif(&doc, &ids(&doc), 3).unwrap())[0].1.len(), 12 * 6 * 4);
    }

    #[test]
    fn gif_copes_with_too_many_colours_and_partial_transparency() {
        let mut doc = Document::new(64, 64);
        let (layer, frame) = (doc.layers[0].id, doc.frames[0].id);
        let image = doc.image_mut(layer, frame);
        for p in image.bounds().points() {
            let c = Color::rgba(p.x as u8 * 4, p.y as u8 * 4, 90, if p.x < 32 { 100 } else { 200 });
            image.set(p, pixel_core::Pixel::encode(c, pixel_core::ColorMode::Rgba, &[]));
        }
        let frames = read_gif(&export_gif(&doc, &[frame], 1).unwrap());
        assert_eq!((frames[0].1[3], frames[0].1[63 * 4 + 3]), (0, 255));
    }

    #[test]
    fn sheet_places_frames_and_describes_them() {
        let mut doc = walk(5);
        let f = ids(&doc);
        let tag = |name: &str, a: usize, b: usize| Tag {
            name: name.into(),
            from: f[a],
            to: f[b],
            direction: Direction::PingPong,
        };
        doc.tags = vec![tag("walk", 1, 3), tag("all", 0, 4)];
        let sheet = export_sheet(&doc, &f, 3, 2, "hero.png").unwrap();
        let png = decode_png(&sheet.png).unwrap();
        assert_eq!((png.width, png.height), (24, 8));
        for i in 0..5 {
            let (x, y) = (i % 3 * 8 + i % 4 * 2, i / 3 * 4 + 2);
            assert_eq!(png.colors[y * 24 + x], RED, "frame {i}");
        }
        assert_eq!(png.colors.iter().filter(|c| c.a != 0).count(), 5 * 4);

        let json: serde_json::Value = serde_json::from_slice(&sheet.json).unwrap();
        assert_eq!(json["frames"][4]["frame"], serde_json::json!({ "x": 8, "y": 4, "w": 8, "h": 4 }));
        assert_eq!(json["frames"][0]["duration"], 125);
        assert_eq!(json["frames"][0]["spriteSourceSize"]["w"], 8);
        assert_eq!(json["meta"]["image"], "hero.png");
        assert_eq!(
            json["meta"]["frameTags"][0],
            serde_json::json!({ "name": "walk", "from": 1, "to": 3, "direction": "pingpong" })
        );

        // Only part of the animation: tags are counted from the first frame shown.
        let part = export_sheet(&doc, &f[1..4], 99, 1, "walk.png").unwrap();
        let json: serde_json::Value = serde_json::from_slice(&part.json).unwrap();
        assert_eq!(
            json["meta"]["frameTags"],
            serde_json::json!([{ "name": "walk", "from": 0, "to": 2, "direction": "pingpong" }])
        );
    }

    #[test]
    fn impossible_exports_are_refused() {
        let doc = walk(2);
        assert!(export_gif(&doc, &[], 1).is_err());
        assert!(export_gif(&doc, &ids(&doc), usize::MAX).is_err());
        assert!(export_sheet(&doc, &ids(&doc), 2, 4000, "x.png").is_err());
    }
}
