use pixel_core::{Clip, Color};
use std::borrow::Cow;

/// The system clipboard, with a private copy for when that is out of reach.
pub struct Clipboard {
    system: Option<arboard::Clipboard>,
    own: Option<Clip>,
    /// The last copy did not reach the system, so ours is the newer one.
    prefer_own: bool,
}

impl Clipboard {
    pub fn system() -> Self {
        Clipboard { system: arboard::Clipboard::new().ok(), own: None, prefer_own: false }
    }

    #[cfg(test)]
    pub fn private() -> Self {
        Clipboard { system: None, own: None, prefer_own: false }
    }

    pub fn copy(&mut self, clip: Clip) {
        let bytes: Vec<u8> = clip.colors.iter().flat_map(|c| c.to_array()).collect();
        let image = arboard::ImageData { width: clip.width, height: clip.height, bytes: Cow::Owned(bytes) };
        self.prefer_own = self.system.as_mut().is_none_or(|s| s.set_image(image).is_err());
        self.own = Some(clip);
    }

    pub fn paste(&mut self) -> Option<Clip> {
        if !self.prefer_own
            && let Some(image) = self.system.as_mut().and_then(|s| s.get_image().ok())
        {
            let colors = image.bytes.as_chunks().0.iter().map(|&[r, g, b, a]| Color::rgba(r, g, b, a)).collect();
            return Some(Clip { width: image.width, height: image.height, colors });
        }
        self.own.clone()
    }

    pub fn text(&mut self) -> Option<String> {
        self.system.as_mut()?.get_text().ok()
    }
}
