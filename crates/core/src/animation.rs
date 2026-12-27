//! Which frames play, and in what order.

use crate::document::{Document, FrameId, LayerId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
    /// There and back again.
    PingPong,
}

/// A named run of frames, such as `walk`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub name: String,
    pub from: FrameId,
    pub to: FrameId,
    pub direction: Direction,
}

impl Document {
    pub fn frame_index(&self, id: FrameId) -> Option<usize> {
        self.frames.iter().position(|f| f.id == id)
    }

    /// First and last position of a tag's frames.
    pub fn tag_range(&self, tag: &Tag) -> (usize, usize) {
        let at = |id| self.frame_index(id).unwrap_or(0);
        let (a, b) = (at(tag.from), at(tag.to));
        (a.min(b), a.max(b))
    }

    /// The shortest tag around a frame: inside `walk`, a `step` plays by itself.
    pub fn tag_at(&self, frame: FrameId) -> Option<usize> {
        let at = self.frame_index(frame)?;
        let ranges = self.tags.iter().map(|t| self.tag_range(t)).enumerate();
        ranges.filter(|(_, (a, b))| (*a..=*b).contains(&at)).min_by_key(|(_, (a, b))| b - a).map(|(i, _)| i)
    }

    /// One round of a tag, or of everything. The next round follows seamlessly.
    pub fn play_order(&self, tag: Option<usize>) -> Vec<FrameId> {
        let tag = tag.and_then(|i| self.tags.get(i));
        let (a, b) = tag.map_or((0, self.frames.len() - 1), |t| self.tag_range(t));
        let ids = |range: &mut dyn Iterator<Item = usize>| range.map(|i| self.frames[i].id).collect();
        match tag.map_or(Direction::Forward, |t| t.direction) {
            Direction::Forward => ids(&mut (a..=b)),
            Direction::Reverse => ids(&mut (a..=b).rev()),
            Direction::PingPong => ids(&mut (a..=b).chain((a + 1..b).rev())),
        }
    }

    /// Tags that lose their first or last frame shrink. Cels stay until `tidy`.
    pub(crate) fn remove_frame(&mut self, index: usize) {
        let ranges: Vec<_> = self.tags.iter().map(|t| self.tag_range(t)).collect();
        let old = self.frames.clone();
        self.frames.remove(index);
        let mut kept = vec![];
        for (mut tag, (mut a, mut b)) in std::mem::take(&mut self.tags).into_iter().zip(ranges) {
            if a == index && b == index {
                continue;
            }
            if a == index {
                a += 1;
            } else if b == index {
                b -= 1;
            }
            (tag.from, tag.to) = (old[a].id, old[b].id);
            kept.push(tag);
        }
        self.tags = kept;
    }

    /// Whether another frame or layer shows the same image.
    pub fn is_shared(&self, layer: LayerId, frame: FrameId) -> bool {
        let image = self.cels.get(&(layer, frame));
        image.is_some_and(|i| self.cels.values().filter(|o| *o == i).count() > 1)
    }

    pub fn duration(&self, frame: FrameId) -> u32 {
        self.frame_index(frame).map_or(100, |i| self.frames[i].duration_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Frame;

    #[test]
    fn orders() {
        let mut doc = Document::new(1, 1);
        doc.frames = (1..=5).map(|i| Frame { id: FrameId(i), duration_ms: 100 }).collect();
        let tag = |from, to, direction| Tag { name: String::new(), from: FrameId(from), to: FrameId(to), direction };
        doc.tags = vec![
            tag(2, 4, Direction::PingPong),
            tag(4, 2, Direction::Reverse),
            tag(3, 3, Direction::PingPong),
            tag(1, 2, Direction::PingPong),
        ];
        let play = |i| doc.play_order(i).iter().map(|f| f.0).collect::<Vec<_>>();
        assert_eq!(play(None), [1, 2, 3, 4, 5]);
        assert_eq!(play(Some(0)), [2, 3, 4, 3]);
        assert_eq!(play(Some(1)), [4, 3, 2]);
        assert_eq!(play(Some(2)), [3]);
        assert_eq!(play(Some(3)), [1, 2]);
        assert_eq!((doc.tag_at(FrameId(3)), doc.tag_at(FrameId(5))), (Some(2), None));
    }
}
