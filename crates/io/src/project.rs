//! Project files are zips holding `manifest.json` and one PNG per image, so
//! the artwork can be recovered with ordinary tools.

use crate::image_file::{decode_png, encode_png};
use crate::{Error, Result, invalid};
use pixel_core::{
    Blend, Color, ColorMode, Direction, Document, Frame, FrameId, Image, ImageId, Layer, LayerId, MAX_PALETTE,
    MAX_SIZE, Pixel, Reference, Tag,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, Write};
use std::sync::Arc;

const FORMAT: &str = "pixel-art-project";
/// 2 added groups, blending, clipping and reference pictures.
const VERSION: u32 = 2;
const MAX_MANIFEST: u64 = 64 << 20;
const REFERENCE: &str = "reference.png";
/// More than an incompressible image of the largest size needs.
const MAX_IMAGE: u64 = 80 << 20;

/// Read first, so that a newer file gives a clear message.
#[derive(Deserialize)]
struct Header {
    format: String,
    version: u32,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u32,
    width: usize,
    height: usize,
    mode: Mode,
    palette: Vec<String>,
    layers: Vec<LayerEntry>,
    frames: Vec<FrameEntry>,
    #[serde(default)]
    tags: Vec<TagEntry>,
    cels: Vec<CelEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reference: Option<ReferenceEntry>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Rgba,
    Indexed,
}

#[derive(Serialize, Deserialize)]
struct LayerEntry {
    id: u32,
    name: String,
    visible: bool,
    opacity: u8,
    #[serde(default)]
    blend: Mix,
    #[serde(default)]
    clip: bool,
    #[serde(default)]
    group: bool,
    #[serde(default)]
    parent: Option<u32>,
}

/// The names in the file, which must not change.
#[derive(Serialize, Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "lowercase")]
enum Mix {
    #[default]
    Normal,
    Darken,
    Multiply,
    Subtract,
    Lighten,
    Screen,
    Add,
    Overlay,
    Difference,
}

const MIXES: [(Mix, Blend); 9] = [
    (Mix::Normal, Blend::Normal),
    (Mix::Darken, Blend::Darken),
    (Mix::Multiply, Blend::Multiply),
    (Mix::Subtract, Blend::Subtract),
    (Mix::Lighten, Blend::Lighten),
    (Mix::Screen, Blend::Screen),
    (Mix::Add, Blend::Add),
    (Mix::Overlay, Blend::Overlay),
    (Mix::Difference, Blend::Difference),
];

/// Its picture is `reference.png`.
#[derive(Serialize, Deserialize)]
struct ReferenceEntry {
    x: f32,
    y: f32,
    scale: f32,
    opacity: u8,
    front: bool,
    visible: bool,
}

#[derive(Serialize, Deserialize)]
struct FrameEntry {
    id: u32,
    duration_ms: u32,
}

#[derive(Serialize, Deserialize)]
struct TagEntry {
    name: String,
    from: u32,
    to: u32,
    direction: Way,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Way {
    Forward,
    Reverse,
    PingPong,
}

#[derive(Serialize, Deserialize)]
struct CelEntry {
    layer: u32,
    frame: u32,
    /// Names `images/<image>.png`. Cels may share one.
    image: u32,
}

pub fn write_project(doc: &Document, out: impl Write + Seek) -> Result<()> {
    let manifest = Manifest {
        format: FORMAT.into(),
        version: VERSION,
        width: doc.width,
        height: doc.height,
        mode: match doc.mode {
            ColorMode::Rgba => Mode::Rgba,
            ColorMode::Indexed => Mode::Indexed,
        },
        palette: doc.palette.iter().map(|c| c.to_hex()).collect(),
        layers: doc
            .layers
            .iter()
            .map(|l| LayerEntry {
                id: l.id.0,
                name: l.name.clone(),
                visible: l.visible,
                opacity: l.opacity,
                blend: MIXES.iter().find(|m| m.1 == l.blend).expect("every blend mode has a name").0,
                clip: l.clip,
                group: l.group,
                parent: l.parent.map(|p| p.0),
            })
            .collect(),
        frames: doc.frames.iter().map(|f| FrameEntry { id: f.id.0, duration_ms: f.duration_ms }).collect(),
        tags: doc.tags.iter().map(tag_entry).collect(),
        cels: doc.cels.iter().map(|(&(l, f), i)| CelEntry { layer: l.0, frame: f.0, image: i.0 }).collect(),
        reference: doc.reference.as_ref().map(|r| ReferenceEntry {
            x: r.x,
            y: r.y,
            scale: r.scale,
            opacity: r.opacity,
            front: r.front,
            visible: r.visible,
        }),
    };
    let mut zip = zip::ZipWriter::new(out);
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("manifest.json", options).map_err(zip_error)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest).map_err(invalid)?)?;
    for id in doc.cels.values().collect::<BTreeSet<_>>() {
        zip.start_file(image_name(id.0), options).map_err(zip_error)?;
        zip.write_all(&encode_image(doc, &doc.images[id])?)?;
    }
    if let Some(r) = &doc.reference {
        zip.start_file(REFERENCE, options).map_err(zip_error)?;
        zip.write_all(&encode_png(r.image.width, r.image.height, &r.image.colors)?)?;
    }
    zip.finish().map_err(zip_error)?;
    Ok(())
}

pub fn read_project(input: impl Read + Seek) -> Result<Document> {
    let mut zip = zip::ZipArchive::new(input).map_err(zip_error)?;
    let json = read_entry(&mut zip, "manifest.json", MAX_MANIFEST)?;
    let header: Header = serde_json::from_slice(&json).map_err(invalid)?;
    if header.format != FORMAT {
        return Err(invalid("it is not a pixel-art project"));
    }
    if header.version > VERSION {
        return Err(Error::TooNew(header.version));
    }
    let m: Manifest = serde_json::from_slice(&json).map_err(invalid)?;
    if !(1..=MAX_SIZE).contains(&m.width) || !(1..=MAX_SIZE).contains(&m.height) {
        return Err(invalid("its canvas size is not supported"));
    }
    if m.layers.is_empty() || m.frames.is_empty() {
        return Err(invalid("it has no layers or frames"));
    }
    if m.palette.len() > MAX_PALETTE {
        return Err(invalid("its palette is too large"));
    }

    let mut doc = Document::new(m.width, m.height);
    doc.mode = match m.mode {
        Mode::Rgba => ColorMode::Rgba,
        Mode::Indexed => ColorMode::Indexed,
    };
    let colors = m.palette.iter().map(|hex| Color::from_hex(hex));
    doc.palette = colors.collect::<Option<_>>().ok_or_else(|| invalid("its palette has a bad colour"))?;
    doc.layers = m
        .layers
        .into_iter()
        .map(|l| Layer {
            visible: l.visible,
            opacity: l.opacity,
            blend: MIXES.iter().find(|m| m.0 as u8 == l.blend as u8).expect("every name has a blend mode").1,
            clip: l.clip,
            group: l.group,
            parent: l.parent.map(LayerId),
            ..Layer::new(LayerId(l.id), l.name)
        })
        .collect();
    doc.frames = m.frames.into_iter().map(|f| Frame { id: FrameId(f.id), duration_ms: f.duration_ms.max(1) }).collect();
    let layers: BTreeSet<_> = doc.layers.iter().map(|l| l.id).collect();
    let frames: BTreeSet<_> = doc.frames.iter().map(|f| f.id).collect();
    if layers.len() != doc.layers.len() || frames.len() != doc.frames.len() {
        return Err(invalid("it has two layers or frames with the same number"));
    }

    if !doc.layers_are_sound() || doc.layers.iter().all(|l| l.group) {
        return Err(invalid("its layer groups are mixed up"));
    }

    for t in m.tags {
        let direction = match t.direction {
            Way::Forward => Direction::Forward,
            Way::Reverse => Direction::Reverse,
            Way::PingPong => Direction::PingPong,
        };
        let (from, to) = (FrameId(t.from), FrameId(t.to));
        if !frames.contains(&from) || !frames.contains(&to) {
            return Err(invalid("it has a tag for a missing frame"));
        }
        doc.tags.push(Tag { name: t.name, from, to, direction });
    }

    let drawable: BTreeSet<_> = doc.layers.iter().filter(|l| !l.group).map(|l| l.id).collect();
    let mut images = BTreeMap::new();
    for cel in m.cels {
        let place = (LayerId(cel.layer), FrameId(cel.frame));
        if !drawable.contains(&place.0) || !frames.contains(&place.1) {
            return Err(invalid("it has artwork for a missing layer or frame"));
        }
        let id = ImageId(cel.image);
        if let std::collections::btree_map::Entry::Vacant(slot) = images.entry(id) {
            let png = read_entry(&mut zip, &image_name(id.0), MAX_IMAGE)?;
            slot.insert(Arc::new(decode_image(&doc, &png)?));
        }
        doc.cels.insert(place, id);
    }
    doc.images = images;
    if let Some(r) = m.reference {
        let image = Arc::new(decode_png(&read_entry(&mut zip, REFERENCE, MAX_IMAGE)?)?);
        let sizes = [r.x, r.y, r.scale];
        if r.scale <= 0.0 || sizes.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err(invalid("its reference picture is out of place"));
        }
        let ReferenceEntry { x, y, scale, opacity, front, visible } = r;
        doc.reference = Some(Reference { image, x, y, scale, opacity, front, visible });
    }
    Ok(doc)
}

fn tag_entry(t: &Tag) -> TagEntry {
    let direction = match t.direction {
        Direction::Forward => Way::Forward,
        Direction::Reverse => Way::Reverse,
        Direction::PingPong => Way::PingPong,
    };
    TagEntry { name: t.name.clone(), from: t.from.0, to: t.to.0, direction }
}

fn image_name(id: u32) -> String {
    format!("images/{id}.png")
}

fn zip_error(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) => Error::Io(e),
        other => invalid(other),
    }
}

/// Reads at most `limit` bytes, whatever size the zip claims.
fn read_entry<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, name: &str, limit: u64) -> Result<Vec<u8>> {
    let entry = zip.by_name(name).map_err(zip_error)?;
    let mut data = Vec::new();
    // A bad checksum also arrives as an I/O error, but means the file is damaged.
    entry.take(limit + 1).read_to_end(&mut data).map_err(invalid)?;
    if data.len() as u64 > limit {
        return Err(invalid(format!("{name} is too large")));
    }
    Ok(data)
}

fn encode_image(doc: &Document, image: &Image) -> Result<Vec<u8>> {
    let pixels = image.to_pixels();
    if doc.mode == ColorMode::Rgba {
        let colors: Vec<Color> = pixels.iter().map(|p| p.decode(doc.mode, &doc.palette)).collect();
        return encode_png(image.width(), image.height(), &colors);
    }
    // Entry 0 is transparent, as in memory.
    let table: Vec<Color> = std::iter::once(Color::CLEAR).chain(doc.palette.iter().copied()).collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Indexed);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_palette(table.iter().flat_map(|c| [c.r, c.g, c.b]).collect::<Vec<u8>>());
    encoder.set_trns(table.iter().map(|c| c.a).collect::<Vec<u8>>());
    let data: Vec<u8> = pixels.iter().map(|p| if (p.0 as usize) < table.len() { p.0 as u8 } else { 0 }).collect();
    encoder.write_header().and_then(|mut w| w.write_image_data(&data)).map_err(invalid)?;
    Ok(out)
}

fn decode_image(doc: &Document, bytes: &[u8]) -> Result<Image> {
    let wrong_size = || invalid("an image does not match the canvas size");
    if doc.mode == ColorMode::Rgba {
        let clip = decode_png(bytes)?;
        if (clip.width, clip.height) != (doc.width, doc.height) {
            return Err(wrong_size());
        }
        let pixels: Vec<Pixel> = clip.colors.iter().map(|&c| Pixel::encode(c, doc.mode, &[])).collect();
        return Ok(Image::from_pixels(doc.width, doc.height, &pixels));
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::IDENTITY);
    let info = decoder.read_header_info().map_err(invalid)?;
    if (info.width as usize, info.height as usize) != (doc.width, doc.height) {
        return Err(wrong_size());
    }
    if (info.color_type, info.bit_depth) != (png::ColorType::Indexed, png::BitDepth::Eight) {
        return Err(invalid("an image does not use the palette"));
    }
    let mut data = vec![0; doc.width * doc.height];
    decoder.read_info().and_then(|mut r| r.next_frame(&mut data)).map_err(invalid)?;
    let pixels: Vec<Pixel> =
        data.iter().map(|&i| if i as usize <= doc.palette.len() { Pixel(i as u32) } else { Pixel::CLEAR }).collect();
    Ok(Image::from_pixels(doc.width, doc.height, &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Two layers, two frames, one image shared between frames.
    fn sample(mode: ColorMode) -> Document {
        let mut doc = Document::new(70, 3);
        doc.mode = mode;
        doc.palette = vec![Color::rgb(1, 2, 3), Color::rgba(200, 100, 50, 128)];
        let group = Some(LayerId(9));
        let odd = Layer {
            visible: false,
            opacity: 40,
            blend: Blend::Screen,
            clip: true,
            parent: group,
            ..doc.layers[0].clone()
        };
        doc.layers.push(Layer { id: LayerId(7), name: "Ünï \"quoted\"".into(), ..odd });
        doc.layers.push(Layer { group: true, ..Layer::new(LayerId(9), "Group") });
        let photo = pixel_core::Clip { width: 2, height: 1, colors: vec![Color::rgb(7, 8, 9); 2] };
        doc.reference = Some(Reference { x: -1.5, front: true, ..Reference::new(photo, 70, 3) });
        doc.frames.push(Frame { id: FrameId(5), duration_ms: 250 });
        doc.tags.push(Tag { name: "walk".into(), from: FrameId(1), to: FrameId(5), direction: Direction::PingPong });
        for (l, f, x, c) in [(1, 1, 0, 0), (1, 1, 69, 1), (7, 5, 30, 1)] {
            let pixel = Pixel::encode(doc.palette[c], doc.mode, &doc.palette);
            doc.image_mut(LayerId(l), FrameId(f)).set(pixel_core::Point { x, y: 2 }, pixel);
        }
        let shared = doc.cels[&(LayerId(1), FrameId(1))];
        doc.cels.insert((LayerId(1), FrameId(5)), shared);
        doc
    }

    fn bytes(doc: &Document) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        write_project(doc, &mut out).unwrap();
        out.into_inner()
    }

    /// Rewrites the manifest of a good file.
    fn with_manifest(change: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
        let mut old = zip::ZipArchive::new(Cursor::new(bytes(&sample(ColorMode::Rgba)))).unwrap();
        let mut new = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in old.file_names().map(|n| n.unwrap().into_owned()).collect::<Vec<_>>() {
            let mut data = read_entry(&mut old, &name, MAX_IMAGE).unwrap();
            if name == "manifest.json" {
                let mut json = serde_json::from_slice(&data).unwrap();
                change(&mut json);
                data = serde_json::to_vec(&json).unwrap();
            }
            new.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            new.write_all(&data).unwrap();
        }
        new.finish().unwrap().into_inner()
    }

    #[test]
    fn round_trip_is_exact() {
        for mode in [ColorMode::Rgba, ColorMode::Indexed] {
            let doc = sample(mode);
            assert_eq!(read_project(Cursor::new(bytes(&doc))).unwrap(), doc);
        }
    }

    #[test]
    fn bad_manifests_are_refused() {
        assert!(read_project(Cursor::new(with_manifest(|_| ()))).is_ok(), "re-zipped files open");
        let cases: [fn(&mut serde_json::Value); 15] = [
            |m| m["layers"][1]["parent"] = 1.into(),
            |m| m["layers"][2]["parent"] = 9.into(),
            |m| m["cels"][0]["layer"] = 9.into(),
            |m| m["layers"][1]["blend"] = "sparkle".into(),
            |m| m["reference"]["scale"] = 0.into(),
            |m| m["tags"][0]["to"] = 99.into(),
            |m| m["format"] = "other".into(),
            |m| m["width"] = 0.into(),
            |m| m["width"] = 5.into(),
            |m| m["height"] = 1_000_000.into(),
            |m| m["layers"] = serde_json::json!([]),
            |m| m["layers"][1]["id"] = 1.into(),
            |m| m["cels"][0]["layer"] = 99.into(),
            |m| m["cels"][0]["image"] = 99.into(),
            |m| m["palette"][0] = "nope".into(),
        ];
        for (i, case) in cases.iter().enumerate() {
            assert!(matches!(read_project(Cursor::new(with_manifest(case))), Err(Error::Invalid(_))), "case {i}");
        }
        let newer = with_manifest(|m| *m = serde_json::json!({ "format": FORMAT, "version": 3, "surprise": true }));
        assert!(matches!(read_project(Cursor::new(newer)), Err(Error::TooNew(3))));
    }

    #[test]
    fn the_first_version_still_opens() {
        let old = with_manifest(|m| {
            m["version"] = 1.into();
            m["layers"].as_array_mut().unwrap().pop();
            for gone in ["tags", "reference"] {
                m.as_object_mut().unwrap().remove(gone);
            }
            for l in m["layers"].as_array_mut().unwrap() {
                ["blend", "clip", "group", "parent"].iter().for_each(|k| drop(l.as_object_mut().unwrap().remove(*k)));
            }
        });
        let doc = read_project(Cursor::new(old)).unwrap();
        assert!(doc.tags.is_empty() && doc.reference.is_none() && !doc.has_groups_or_effects());
    }

    /// Damaged files must give an error or a document, never a crash.
    #[test]
    fn damaged_files_never_panic() {
        let mut seed = 88172645463325252u64;
        let mut rnd = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for mode in [ColorMode::Rgba, ColorMode::Indexed] {
            let good = bytes(&sample(mode));
            for _ in 0..3000 {
                let mut bad = good.clone();
                for _ in 0..1 + rnd(4) {
                    let at = rnd(bad.len());
                    bad[at] = rnd(256) as u8;
                }
                if rnd(4) == 0 {
                    bad.truncate(rnd(good.len()));
                }
                let _ = read_project(Cursor::new(&bad));
            }
        }
    }
}
