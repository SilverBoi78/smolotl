use pixel_core::{Document, FrameId};

/// A running preview. Editing stays on the frame it was on.
pub struct Playback {
    /// The tag being played, or everything.
    tag: Option<usize>,
    /// Position in the play order.
    at: usize,
    /// When the current frame appeared, in seconds.
    since: f64,
}

impl Playback {
    /// Starts at `frame`, playing the tag around it if there is one.
    pub fn start(doc: &Document, frame: FrameId, now: f64) -> Self {
        let tag = doc.tag_at(frame);
        let at = doc.play_order(tag).iter().position(|&f| f == frame).unwrap_or(0);
        Playback { tag, at, since: now }
    }

    /// The frame to show, and how many seconds are left before the next one.
    pub fn advance(&mut self, doc: &Document, now: f64) -> (FrameId, f64) {
        let order = doc.play_order(self.tag);
        self.at %= order.len();
        if now - self.since > 2.0 + doc.duration(order[self.at]) as f64 / 1000.0 {
            // The window was hidden or busy. Carry on from here instead of racing to catch up.
            self.since = now;
        }
        loop {
            let end = self.since + doc.duration(order[self.at]) as f64 / 1000.0;
            // Counting from the planned time, not from now, keeps the rhythm exact.
            if now < end {
                return (order[self.at], end - now);
            }
            self.since = end;
            self.at = (self.at + 1) % order.len();
        }
    }
}

#[test]
fn keeps_time_and_survives_pauses() {
    use pixel_core::{Command, Editor};
    let mut e = Editor::new(Document::new(1, 1));
    e.run(Command::AddFrame { copy: false });
    e.run(Command::SetDuration(300));
    let (a, b) = (e.doc().frames[0].id, e.doc().frames[1].id);
    let mut p = Playback::start(e.doc(), a, 10.0);
    assert_eq!(p.advance(e.doc(), 10.05).0, a);
    assert_eq!(p.advance(e.doc(), 10.15).0, b);
    assert_eq!(p.advance(e.doc(), 10.45).0, a);
    let (frame, left) = p.advance(e.doc(), 10.85);
    assert!(frame == a && left < 0.051, "10.4 + 0.1 + 0.3 = 10.8: {left}");
    assert_eq!(p.advance(e.doc(), 5000.0).0, a);
}
