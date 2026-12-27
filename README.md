# Smolotl

<img src="assets/mascot.gif" alt="Smolotl's mascot, a small pink axolotl" width="96" height="96">

A calm, open-source pixel-art editor for Linux and Windows, written in Rust. For sprites, animations and other game graphics.

**Early days.** You can draw and animate sprites, and export them for a game. See [the plan](PLAN.md) for what comes next.

## Run it

With [Rust](https://rustup.rs) installed:

```
cargo run --release
```

You can also give it a project or PNG to open: `cargo run --release -- picture.png`

## What works

- Pencil with pixel-perfect lines, eraser, fill, lines, rectangles, ellipses and colour picker
- Dithering, gradients, and a shading brush that follows your palette
- Mirrored drawing, automatic outlines, and brushes made from your own artwork
- Selecting by rectangle, by hand or by colour, then moving, stretching, turning and flipping
- Layers with opacity and blend modes, groups, clipping and merging
- Drawing, moving and erasing on several frames at once
- A reference picture (PNG or JPEG) to look at while you draw, never exported
- Several artworks open in tabs
- Animation: frames with their own timing, onion skin, playback, named tags, and drawings shared between frames
- Undo for everything that changes the artwork
- Copy and paste, also with other programs
- Editable palettes, and opening and saving palette files as found on [Lospec](https://lospec.com/palette-list)
- Resizing, cropping and scaling the canvas, and replacing a colour in the whole animation
- Repeating view for tiles, with drawing that wraps around the edges
- Projects, PNG import, and sprite sheets cut into frames
- Export as PNG, animated GIF, or sprite sheet with Aseprite-style JSON, at 1× or enlarged
- Automatic backups of unsaved work, offered again after a crash
- Dark and light themes

Press `Ctrl+K` to find any command by typing. All shortcuts are in the menu under *Keyboard and mouse*, where you can change them.

## Project files

A `.smolotl` file is a zip with a readable `manifest.json` and ordinary PNGs. If this program ever disappears, your art will not.

## Code

| Folder | What it does |
|---|---|
| `crates/core` | Artwork, tools and undo. Knows nothing about windows or files. |
| `crates/io` | Reads and writes projects, PNGs, GIFs, sprite sheets and palettes. |
| `crates/app` | The program you see. |
| `assets` | The mascot, drawn as an ordinary project you can open. |
| `prototypes` | Experiments that are not part of the program. |

Before sending a change: `cargo fmt --all`, `cargo clippy --workspace --all-targets` and `cargo test --workspace`.

To save pictures of the interface: `PIXEL_SHOTS=some/folder cargo test -p smolotl`

## Licence

The program (`crates/app`) is [GPL-3.0-or-later](LICENSE). `crates/core` and `crates/io` are [MIT](crates/core/LICENSE-MIT) or [Apache-2.0](crates/core/LICENSE-APACHE), whichever you prefer, so other tools and games can read the files.

The default palette is Sweetie 16 by GrafxKid.
