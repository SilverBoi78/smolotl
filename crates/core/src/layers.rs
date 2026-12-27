//! How layers are stacked, grouped and merged.
//!
//! The list runs from bottom to top. A group is an entry of its own, right
//! above everything it holds, just as a list on screen shows it.

use crate::color::{Color, Pixel};
use crate::composite::Picture;
use crate::document::{Document, FrameId, ImageId, Layer, LayerId};
use crate::image::Image;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

/// How a layer mixes with what is below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Blend {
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

impl Blend {
    pub const ALL: [Blend; 9] = [
        Blend::Normal,
        Blend::Darken,
        Blend::Multiply,
        Blend::Subtract,
        Blend::Lighten,
        Blend::Screen,
        Blend::Add,
        Blend::Overlay,
        Blend::Difference,
    ];

    /// One channel of an opaque pixel over another.
    pub(crate) fn channel(self, top: u8, below: u8) -> u8 {
        let (t, b) = (top as u32, below as u32);
        let multiply = |t: u32, b: u32| (t * b + 127) / 255;
        let screen = |t: u32, b: u32| 255 - multiply(255 - t, 255 - b);
        let mixed = match self {
            Blend::Normal => t,
            Blend::Darken => t.min(b),
            Blend::Multiply => multiply(t, b),
            Blend::Subtract => b.saturating_sub(t),
            Blend::Lighten => t.max(b),
            Blend::Screen => screen(t, b),
            Blend::Add => t + b,
            Blend::Overlay if b < 128 => multiply(t, 2 * b),
            Blend::Overlay => screen(t, 2 * b - 255),
            Blend::Difference => t.abs_diff(b),
        };
        mixed.min(255) as u8
    }
}

impl Layer {
    pub fn new(id: LayerId, name: impl Into<String>) -> Self {
        Layer {
            id,
            name: name.into(),
            visible: true,
            opacity: 255,
            blend: Blend::Normal,
            clip: false,
            group: false,
            parent: None,
        }
    }
}

impl Document {
    pub fn layer_index(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    /// How many groups the layer at `index` is in.
    pub fn layer_depth(&self, index: usize) -> usize {
        self.ancestors(index).count()
    }

    /// Whether neither the layer nor a group around it is hidden.
    pub fn is_layer_shown(&self, index: usize) -> bool {
        let shown = |id| self.layer_index(id).is_none_or(|i| self.layers[i].visible);
        self.layers[index].visible && self.ancestors(index).all(shown)
    }

    fn ancestors(&self, index: usize) -> impl Iterator<Item = LayerId> + '_ {
        std::iter::successors(self.layers[index].parent, |&id| self.layers[self.layer_index(id)?].parent)
    }

    /// The layer at `index` with everything in it, if it is a group.
    pub fn layer_block(&self, index: usize) -> Range<usize> {
        let id = self.layers[index].id;
        let inside = (0..index).rev().take_while(|&i| self.ancestors(i).any(|a| a == id)).count();
        index - inside..index + 1
    }

    /// Positions of the layers directly in a group, or outside all groups.
    pub fn layers_in(&self, parent: Option<LayerId>) -> impl Iterator<Item = usize> + '_ {
        self.layers.iter().enumerate().filter(move |(_, l)| l.parent == parent).map(|(i, _)| i)
    }

    /// Whether every group lies right above what it holds.
    pub fn layers_are_sound(&self) -> bool {
        // Parents further up the list also rule out a group inside itself.
        let parents = self.layers.iter().enumerate().all(|(i, l)| {
            let Some(p) = l.parent else { return true };
            self.layer_index(p).is_some_and(|at| at > i && self.layers[at].group)
        });
        parents
            && self.layers.iter().enumerate().all(|(i, l)| {
                let Some(p) = l.parent else { return true };
                self.layers[i + 1].id == p || self.ancestors(i + 1).any(|a| a == p)
            })
    }

    fn next_layer(&self) -> LayerId {
        LayerId(self.layers.iter().map(|l| l.id.0).max().unwrap_or(0) + 1)
    }

    /// The nearest layer in the same group, above or below.
    pub fn layer_sibling(&self, index: usize, above: bool) -> Option<usize> {
        let mut all = self.layers_in(self.layers[index].parent);
        if above { all.find(|&i| i > index) } else { all.take_while(|&i| i < index).last() }
    }

    /// An empty layer above the one at `index`, or in it if that is a group.
    pub(crate) fn add_layer(&mut self, index: usize) -> LayerId {
        let id = self.next_layer();
        let mut new = Layer::new(id, format!("Layer {}", id.0));
        let near = &self.layers[index];
        let at = if near.group {
            new.parent = Some(near.id);
            index
        } else {
            new.parent = near.parent;
            // Between a layer and what is clipped to it, join those.
            new.clip = self.layer_sibling(index, true).is_some_and(|i| self.layers[i].clip);
            index + 1
        };
        self.layers.insert(at, new);
        id
    }

    pub(crate) fn duplicate_layer(&mut self, index: usize) -> LayerId {
        let block = self.layer_block(index);
        let first = self.next_layer().0;
        let ids: BTreeMap<LayerId, LayerId> =
            block.clone().map(|i| (self.layers[i].id, LayerId(first + (i - block.start) as u32))).collect();
        let mut new = self.layers[block.clone()].to_vec();
        for l in &mut new {
            for f in self.frames.clone() {
                self.copy_cel((l.id, f.id), (ids[&l.id], f.id));
            }
            l.id = ids[&l.id];
            l.parent = l.parent.map(|p| *ids.get(&p).unwrap_or(&p));
        }
        let top = new.last_mut().expect("a block is never empty");
        top.name += " copy";
        let id = top.id;
        self.layers.splice(block.end..block.end, new);
        id
    }

    /// Removes a layer with everything in it. Something to draw on must stay.
    /// Returns the layer to go to.
    pub(crate) fn remove_layer(&mut self, index: usize) -> Option<LayerId> {
        let block = self.layer_block(index);
        if !self.layers.iter().enumerate().any(|(i, l)| !l.group && !block.contains(&i)) {
            return None;
        }
        self.layers.drain(block.clone());
        self.tidy();
        Some(self.layers[block.start.saturating_sub(1)].id)
    }

    /// `to` counts from the bottom, without the layers being moved.
    pub(crate) fn move_layer(&mut self, index: usize, to: usize, parent: Option<LayerId>) {
        let before = self.layers.clone();
        let mut moved: Vec<Layer> = self.layers.drain(self.layer_block(index)).collect();
        moved.last_mut().expect("a block is never empty").parent = parent;
        let to = to.min(self.layers.len());
        self.layers.splice(to..to, moved);
        if !self.layers_are_sound() {
            self.layers = before;
        }
    }

    /// One place up or down, within the same group.
    pub(crate) fn step_layer(&mut self, index: usize, up: bool) {
        let Some(other) = self.layer_sibling(index, up) else { return };
        let (own, other) = (self.layer_block(index), self.layer_block(other));
        let to = if up { own.start + other.len() } else { other.start };
        self.move_layer(index, to, self.layers[index].parent);
    }

    /// Puts a layer into a new group.
    pub(crate) fn group_layer(&mut self, index: usize) {
        let id = self.next_layer();
        let count = self.layers.iter().filter(|l| l.group).count();
        let layer = &mut self.layers[index];
        let mut group = Layer { group: true, ..Layer::new(id, format!("Group {}", count + 1)) };
        group.parent = layer.parent.replace(id);
        // What it was clipped to now shapes the whole group.
        group.clip = std::mem::take(&mut layer.clip);
        self.layers.insert(index + 1, group);
    }

    /// Dissolves a group. What it held stays.
    pub(crate) fn ungroup(&mut self, index: usize) -> LayerId {
        let group = self.layers.remove(index);
        self.layers.iter_mut().filter(|l| l.parent == Some(group.id)).for_each(|l| l.parent = group.parent);
        self.layers[index.saturating_sub(1)].id
    }

    /// The layer that the one at `index` could be merged into.
    pub fn merge_target(&self, index: usize) -> Option<usize> {
        let below = self.layer_sibling(index, false)?;
        let (top, under) = (&self.layers[index], &self.layers[below]);
        // Merging into something clipped would clip the merged part too.
        (top.visible && under.visible && (top.clip || !under.clip)).then_some(below)
    }

    /// Turns the layer at `index` and the one below into one. Without `below`,
    /// turns a group into a layer.
    pub(crate) fn merge_layers(&mut self, index: usize, below: Option<usize>) -> LayerId {
        let lowest = below.unwrap_or(index);
        let range = self.layer_block(lowest).start..self.layer_block(index).end;
        let id = self.next_layer();
        let kept = &self.layers[lowest];
        // Its opacity is part of the merged picture, except for a lone group.
        let opacity = if below.is_some() { 255 } else { kept.opacity };
        let new = Layer { id, group: false, opacity, ..kept.clone() };

        let mut done: HashMap<Vec<Option<ImageId>>, ImageId> = HashMap::new();
        let mut cels = vec![];
        for f in self.frames.iter().map(|f| f.id) {
            let sources: Vec<_> = range.clone().map(|i| self.cels.get(&(self.layers[i].id, f)).copied()).collect();
            if sources.iter().all(|s| s.is_none()) {
                continue;
            }
            // Frames that shared their drawings still do.
            let next = self.next_image();
            let image = *done.entry(sources).or_insert(next);
            if image == next {
                let colors = Picture::of_merge(self, f, below, index).colors();
                let pixels: Vec<Pixel> =
                    colors.into_iter().map(|c: Color| Pixel::encode(c, self.mode, &self.palette)).collect();
                self.images.insert(image, Arc::new(Image::from_pixels(self.width, self.height, &pixels)));
            }
            cels.push(((id, f), image));
        }
        self.layers.splice(range, [new]);
        self.cels.extend(cels);
        self.tidy();
        id
    }

    /// Every layer with drawings in the layer at `index`, which may be just itself.
    pub(crate) fn drawable_in(&self, index: usize, hidden: bool) -> Vec<LayerId> {
        let shown = |i: &usize| {
            let l = &self.layers[*i];
            !l.group && (hidden || *i == index || l.visible)
        };
        self.layer_block(index).rev().filter(shown).map(|i| self.layers[i].id).collect()
    }

    pub fn has_groups_or_effects(&self) -> bool {
        self.layers.iter().any(|l| l.group || l.clip || l.blend != Blend::Normal)
    }
}

/// Which frame's drawings a set of edits reaches.
pub(crate) type Place = (LayerId, FrameId);

#[cfg(test)]
mod tests {
    use super::*;

    /// `G` is a group; `a` to `d` are layers. Written bottom to top.
    fn doc(layers: &[(&str, Option<&str>)]) -> Document {
        let mut doc = Document::new(2, 1);
        let id = |name: &str| LayerId(layers.iter().position(|l| l.0 == name).unwrap() as u32 + 1);
        doc.layers = layers
            .iter()
            .map(|(name, parent)| Layer {
                group: name.starts_with('G'),
                parent: parent.map(id),
                ..Layer::new(id(name), *name)
            })
            .collect();
        doc
    }

    fn show(d: &Document) -> String {
        let name = |i: usize| format!("{}{}", "-".repeat(d.layer_depth(i)), d.layers[i].name);
        (0..d.layers.len()).map(name).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn unsound_lists_are_noticed() {
        let nested = [("a", None), ("b", Some("G2")), ("G2", Some("G1")), ("c", Some("G1")), ("G1", None)];
        assert!(doc(&nested).layers_are_sound());
        assert!(doc(&[("G1", None), ("G2", None)]).layers_are_sound());
        for bad in [
            &[("G1", None), ("a", Some("G1"))][..],
            &[("a", Some("b")), ("b", None)],
            &[("a", Some("G1")), ("b", None), ("G1", None)],
            &[("G1", Some("G1"))],
            &[("a", Some("G2")), ("G2", Some("G1")), ("b", None), ("G1", None)],
        ] {
            assert!(!doc(bad).layers_are_sound(), "{bad:?}");
        }
    }

    #[test]
    fn groups_move_as_one() {
        let mut d = doc(&[("a", None), ("b", Some("G1")), ("c", Some("G1")), ("G1", None), ("d", None)]);
        assert_eq!(d.layer_block(3), 1..4);
        d.step_layer(3, false);
        assert_eq!(show(&d), "-b -c G1 a d");
        d.step_layer(2, true);
        d.step_layer(3, true);
        assert_eq!(show(&d), "a d -b -c G1");
        d.step_layer(4, true);
        d.move_layer(4, 3, Some(LayerId(4)));
        assert_eq!(show(&d), "a d -b -c G1", "a group cannot go into itself");
        d.move_layer(0, 1, Some(LayerId(4)));
        assert_eq!(show(&d), "d -a -b -c G1");
        d.move_layer(1, 0, Some(LayerId(4)));
        assert_eq!(show(&d), "d -a -b -c G1", "nor may members leave its side");
        let copy = d.duplicate_layer(4);
        assert_eq!(show(&d), "d -a -b -c G1 -a -b -c G1 copy");
        assert!(d.layers_are_sound());
        assert_eq!(d.remove_layer(d.layer_index(copy).unwrap()), Some(LayerId(4)));
        d.group_layer(2);
        assert_eq!(show(&d), "d -a --b -Group 2 -c G1");
        d.ungroup(5);
        assert_eq!(show(&d), "d a -b Group 2 c");
        d.ungroup(3);
        assert_eq!(show(&d), "d a b c");
    }

    #[test]
    fn something_to_draw_on_always_stays() {
        let mut d = doc(&[("a", Some("G1")), ("G1", None), ("G2", None)]);
        assert_eq!((d.remove_layer(0), d.remove_layer(1)), (None, None));
        assert!(d.remove_layer(2).is_some());
        let new = d.add_layer(1);
        assert_eq!(show(&d), "-a -Layer 3 G1");
        d.layers[1].clip = true;
        d.add_layer(0);
        assert!(d.layers[1].clip && d.layers[2].id == new, "joins the layers clipped to the one below");
    }
}
