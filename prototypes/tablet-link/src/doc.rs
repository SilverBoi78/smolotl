//! The shared picture. The mouse and the tablet both edit it through `apply_stroke`.

use std::sync::Arc;
use tokio::sync::broadcast;

pub const W: i32 = 128;
pub const H: i32 = 128;
pub const MAX_BRUSH: i32 = 16;
const MAX_UNDO: usize = 200;

pub type Rgba = [u8; 4];
/// Canvas x, canvas y, brush size.
pub type Point = [i32; 3];

pub const PALETTE: [[u8; 3]; 16] = [
    [0x1a, 0x1c, 0x2c], [0x5d, 0x27, 0x5d], [0xb1, 0x3e, 0x53], [0xef, 0x7d, 0x57],
    [0xff, 0xcd, 0x75], [0xa7, 0xf0, 0x70], [0x38, 0xb7, 0x64], [0x25, 0x71, 0x79],
    [0x29, 0x36, 0x6f], [0x3b, 0x5d, 0xc9], [0x41, 0xa6, 0xf6], [0x73, 0xef, 0xf7],
    [0xf4, 0xf4, 0xf4], [0x94, 0xb0, 0xc2], [0x56, 0x6c, 0x86], [0x33, 0x3c, 0x57],
];

/// Half-open rectangle of changed pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x0: i32, pub y0: i32, pub x1: i32, pub y1: i32 }

impl Rect {
    pub const EMPTY: Rect = Rect { x0: i32::MAX, y0: i32::MAX, x1: i32::MIN, y1: i32::MIN };
    pub const FULL: Rect = Rect { x0: 0, y0: 0, x1: W, y1: H };
    fn is_empty(&self) -> bool { self.x0 >= self.x1 || self.y0 >= self.y1 }
    fn add(&mut self, x: i32, y: i32) {
        self.x0 = self.x0.min(x); self.y0 = self.y0.min(y);
        self.x1 = self.x1.max(x + 1); self.y1 = self.y1.max(y + 1);
    }
}

pub struct Doc {
    pub pixels: Vec<Rgba>,
    pub version: u64,
    /// Last tablet command applied. Sent with every patch so the tablet knows
    /// which of its predicted strokes are confirmed.
    pub tablet_seq: u32,
    undo: Vec<Vec<Rgba>>,
    redo: Vec<Vec<Rgba>>,
    patches: broadcast::Sender<Arc<Vec<u8>>>,
}

impl Doc {
    pub fn new() -> Self {
        Doc {
            pixels: vec![[0; 4]; (W * H) as usize],
            version: 1, tablet_seq: 0, undo: vec![], redo: vec![],
            patches: broadcast::channel(1024).0,
        }
    }

    pub fn begin_stroke(&mut self) {
        if self.undo.len() == MAX_UNDO { self.undo.remove(0); }
        self.undo.push(self.pixels.clone());
        self.redo.clear();
    }

    /// Draws through `points`. `None` erases.
    pub fn apply_stroke(&mut self, points: &[Point], color: Option<[u8; 3]>) {
        let c = color.map_or([0; 4], |[r, g, b]| [r, g, b, 255]);
        let mut dirty = Rect::EMPTY;
        if let Some(&p) = points.first() { self.stamp(p[0], p[1], p[2], c, &mut dirty); }
        for pair in points.windows(2) { self.line(pair[0], pair[1], c, &mut dirty); }
        self.changed(dirty);
    }

    pub fn undo(&mut self) { self.swap_history(true) }
    pub fn redo(&mut self) { self.swap_history(false) }

    fn swap_history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let dirty = match from.pop() {
            Some(old) => { to.push(std::mem::replace(&mut self.pixels, old)); Rect::FULL }
            None => Rect::EMPTY,
        };
        self.changed(dirty);
    }

    /// Current picture plus every later patch, with nothing lost in between.
    pub fn subscribe(&self) -> (Vec<u8>, broadcast::Receiver<Arc<Vec<u8>>>) {
        (self.encode(Rect::FULL), self.patches.subscribe())
    }

    fn changed(&mut self, dirty: Rect) {
        self.version += 1;
        // Empty patches still go out: they confirm the command to the tablet.
        let _ = self.patches.send(Arc::new(self.encode(dirty)));
    }

    /// Little endian: ack u32, x u16, y u16, w u16, h u16, then RGBA rows.
    fn encode(&self, r: Rect) -> Vec<u8> {
        let r = if r.is_empty() { Rect { x0: 0, y0: 0, x1: 0, y1: 0 } } else { r };
        let mut out = Vec::with_capacity(12 + ((r.x1 - r.x0) * (r.y1 - r.y0) * 4) as usize);
        out.extend(self.tablet_seq.to_le_bytes());
        for v in [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0] { out.extend((v as u16).to_le_bytes()); }
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 { out.extend(self.pixels[(y * W + x) as usize]); }
        }
        out
    }

    fn stamp(&mut self, cx: i32, cy: i32, size: i32, c: Rgba, dirty: &mut Rect) {
        let half = (size - 1) >> 1;
        for y in cy - half..cy - half + size {
            for x in cx - half..cx - half + size {
                if (0..W).contains(&x) && (0..H).contains(&y) {
                    self.pixels[(y * W + x) as usize] = c;
                    dirty.add(x, y);
                }
            }
        }
    }

    /// Bresenham. page.html has the same algorithm so its prediction matches.
    fn line(&mut self, a: Point, b: Point, c: Rgba, dirty: &mut Rect) {
        let (mut x, mut y) = (a[0], a[1]);
        let (dx, dy) = ((b[0] - x).abs(), -(b[1] - y).abs());
        let (sx, sy) = ((b[0] - x).signum(), (b[1] - y).signum());
        let mut err = dx + dy;
        loop {
            self.stamp(x, y, b[2], c, dirty);
            if x == b[0] && y == b[1] { break; }
            let e2 = 2 * err;
            if e2 >= dy { err += dy; x += sx; }
            if e2 <= dx { err += dx; y += sy; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_connected_and_reaches_both_ends() {
        for end in [[20, 3, 1], [3, 20, 1], [0, 0, 1], [9, 17, 1], [10, 10, 1]] {
            let mut d = Doc::new();
            d.apply_stroke(&[[10, 10, 1], end], Some([1, 2, 3]));
            let n = d.pixels.iter().filter(|p| p[3] != 0).count() as i32;
            assert_eq!(n, (end[0] - 10).abs().max((end[1] - 10).abs()) + 1);
            assert_eq!(d.pixels[(end[1] * W + end[0]) as usize], [1, 2, 3, 255]);
        }
    }

    #[test]
    fn undo_and_redo_restore_exactly() {
        let mut d = Doc::new();
        let mut states = vec![d.pixels.clone()];
        for i in 0..10 {
            d.begin_stroke();
            d.apply_stroke(&[[i * 9, 5, 3], [60, i * 11, 5]], (i % 3 != 0).then_some([i as u8, 9, 9]));
            states.push(d.pixels.clone());
        }
        for s in states.iter().rev().skip(1) { d.undo(); assert_eq!(&d.pixels, s); }
        for s in states.iter().skip(1) { d.redo(); assert_eq!(&d.pixels, s); }
    }

    #[test]
    fn off_canvas_strokes_are_clipped_and_still_acknowledged() {
        let mut d = Doc::new();
        let (_, mut rx) = d.subscribe();
        d.tablet_seq = 7;
        d.apply_stroke(&[[-50, -50, 4], [-20, -20, 4]], Some([1, 1, 1]));
        let patch = rx.try_recv().unwrap();
        assert_eq!(patch.len(), 12);
        assert_eq!(patch[0], 7);
        d.apply_stroke(&[[-5, 5, 16], [W + 5, 5, 16]], Some([1, 1, 1]));
    }
}
