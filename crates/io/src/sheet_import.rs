use crate::image_file::{MAX_EXPORT_SIZE, decode_png_within, take_palette};
use crate::{Result, invalid};
use pixel_core::{Clip, Color, ColorMode, Document, Frame, FrameId, MAX_SIZE, Pixel, Rect};

/// A sheet may be as wide as the ones we export, but not that in both directions.
const MAX_PIXELS: usize = 1 << 26;
const MAX_FRAMES: usize = 4096;

/// How a sprite sheet is divided. Frames run left to right, then down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Size of one frame.
    pub width: usize,
    pub height: usize,
    /// Empty pixels around the whole sheet.
    pub border: usize,
    /// Empty pixels between frames.
    pub gap: usize,
}

impl Grid {
    /// A likely frame size: the largest square that fits evenly.
    pub fn guess(width: usize, height: usize) -> Self {
        let (mut a, mut b) = (width, height);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        let (width, height) = if a >= 8 { (a, a) } else { (width, height) };
        Grid { width: width.min(MAX_SIZE), height: height.min(MAX_SIZE), border: 0, gap: 0 }
    }

    /// Whole frames that fit across and down.
    pub fn counts(&self, width: usize, height: usize) -> (usize, usize) {
        let fit = |room: usize, one: usize| {
            let room = room.saturating_sub(2 * self.border);
            if one == 0 { 0 } else { (room + self.gap) / (one + self.gap) }
        };
        (fit(width, self.width), fit(height, self.height))
    }

    pub fn cells(&self, width: usize, height: usize) -> impl Iterator<Item = Rect> {
        let (across, down) = self.counts(width, height);
        let g = *self;
        (0..across * down).map(move |i| {
            let x = g.border + i % across * (g.width + g.gap);
            let y = g.border + i / across * (g.height + g.gap);
            Rect::new(x as i32, y as i32, g.width as i32, g.height as i32)
        })
    }
}

pub fn decode_sheet(bytes: &[u8]) -> Result<Clip> {
    decode_png_within(bytes, MAX_EXPORT_SIZE, MAX_PIXELS)
}

/// A new document with one frame per part of the sheet. Empty parts are left
/// out if `skip_empty` is set.
pub fn cut_sheet(sheet: &Clip, grid: Grid, skip_empty: bool) -> Result<Document> {
    if !(1..=MAX_SIZE).contains(&grid.width) || !(1..=MAX_SIZE).contains(&grid.height) {
        return Err(invalid("the frame size is not supported"));
    }
    let row = |cell: Rect, y: i32| {
        let start = (cell.y + y) as usize * sheet.width + cell.x as usize;
        &sheet.colors[start..start + cell.w as usize]
    };
    let drawn = |cell: &Rect| (0..cell.h).any(|y| row(*cell, y).iter().any(|c| c.a != 0));
    let cells: Vec<Rect> = grid.cells(sheet.width, sheet.height).filter(|c| !skip_empty || drawn(c)).collect();
    if cells.is_empty() {
        return Err(invalid("there is no frame of that size in it"));
    }
    if cells.len() > MAX_FRAMES {
        return Err(invalid(format!("it would give {} frames, and the most is {MAX_FRAMES}", cells.len())));
    }
    let mut doc = Document::new(grid.width, grid.height);
    doc.frames = (1..=cells.len()).map(|i| Frame { id: FrameId(i as u32), duration_ms: 100 }).collect();
    let layer = doc.layers[0].id;
    for (i, &cell) in cells.iter().enumerate().filter(|(_, c)| drawn(c)) {
        let image = doc.image_mut(layer, FrameId(i as u32 + 1));
        for (p, &c) in image.bounds().points().zip((0..cell.h).flat_map(|y| row(cell, y))) {
            image.set(p, Pixel::encode(c, ColorMode::Rgba, &[]));
        }
    }
    let colors: Vec<Color> = cells.iter().flat_map(|&c| (0..c.h).flat_map(move |y| row(c, y))).copied().collect();
    take_palette(&mut doc, &colors);
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{export_sheet, open_palette};
    use pixel_core::{Command, Editor, Point, Tool, flatten};

    #[test]
    fn our_own_sheets_come_back() {
        let mut e = Editor::new(Document::new(16, 16));
        for i in 0..5 {
            if i > 0 {
                e.run(Command::AddFrame { copy: false });
            }
            e.press(Tool::Pencil, Point { x: i, y: 2 * i }, false);
            e.release();
        }
        let doc = e.doc();
        let frames: Vec<_> = doc.frames.iter().map(|f| f.id).collect();
        let sheet = export_sheet(doc, &frames, 3, 1, "a.png").unwrap();
        let clip = decode_sheet(&sheet.png).unwrap();
        let grid = Grid::guess(clip.width, clip.height);
        assert_eq!((grid.width, grid.height, grid.counts(48, 32)), (16, 16, (3, 2)));
        let back = cut_sheet(&clip, grid, true).unwrap();
        assert_eq!(back.frames.len(), 5, "the unused place is left out");
        for (a, b) in doc.frames.iter().zip(&back.frames) {
            assert_eq!(flatten(doc, a.id), flatten(&back, b.id));
        }
        assert_eq!(cut_sheet(&clip, grid, false).unwrap().frames.len(), 6);
        assert_eq!(back.palette, open_palette(&sheet.png).unwrap());
    }

    #[test]
    fn borders_gaps_and_leftovers() {
        let grid = Grid { width: 2, height: 2, border: 1, gap: 1 };
        // 1 + 2 + 1 + 2 + 1 = 7 across; one column too few for a third frame.
        assert_eq!(grid.counts(9, 4), (2, 1));
        assert_eq!(grid.counts(10, 4), (3, 1));
        let mut colors = vec![Color::CLEAR; 7 * 4];
        colors[7 + 4] = Color::rgb(1, 2, 3);
        let doc = cut_sheet(&Clip { width: 7, height: 4, colors }, grid, false).unwrap();
        assert_eq!(flatten(&doc, doc.frames[1].id)[0], Color::rgb(1, 2, 3));
        let clip = Clip { width: 7, height: 4, colors: vec![Color::CLEAR; 28] };
        for (width, height, border) in [(0, 1, 0), (8, 1, 0), (1, 1, 9)] {
            assert!(cut_sheet(&clip, Grid { width, height, border, gap: 0 }, false).is_err());
        }
        assert!(cut_sheet(&clip, grid, true).is_err());
    }
}
