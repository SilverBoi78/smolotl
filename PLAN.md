# Smolotl: plan

Status: feature work before the first release (2026-12-27). Next: game features. The mascot is an axolotl, kept in `assets/mascot.smolotl`. The name is set in `crates/io/src/lib.rs`; the package in `crates/app`, CI, the mascot file, README and MIT licences follow it.

## 1. What we are building

A native pixel-art and 2D animation editor for Linux and Windows, written in Rust and open source. It makes sprites, animations, tilesets and general game graphics.

**Why it should exist.** Good open-source options are already out there: [Pixelorama](https://github.com/Orama-Interactive/Pixelorama) (MIT, active) and [LibreSprite](https://github.com/LibreSprite/LibreSprite) (GPL-2.0, active). [Aseprite](https://github.com/aseprite/aseprite) is the paid standard; its source is public but its licence forbids redistribution. Matching their feature lists is not a reason to switch. These are:

1. **Calm by default.** A beginner can draw and export something without reading anything. Depth appears when you reach for it.
2. **Your tablet is a drawing surface.** Scan a QR code and draw from an Android tablet with nothing to install.
3. **Small, fast and game-ready.** One native binary, instant start, and exports that engines can load directly.

When a feature request conflicts with these three, these three win.

**Not planned:** macOS, photo editing, vector art, skeletal animation, cloud accounts, AI generation.

## 2. Look and feel

The interface should look like it was made with the tool.

- **Drawn on a pixel grid.** Icons are 16×16 sprites made in the app itself and scaled only by whole numbers. Hard edges, no gradients, no blur, no drop shadows.
- **A small fixed palette.** About 8 UI colours: neutrals plus one accent. Neutral greys surround the canvas so the UI does not change how the art's colours look. Dark and light themes.
- **Readable text.** Pixel font for titles and numbers, a normal clean font for labels and settings. Pixel fonts get tiring, and are hard to read on high-DPI screens.

```
┌──────────────────────────────────────────────────────────┐
│ ≡  hero.png*                       ↶ ↷    100%   Export   │
├───┬──────────────────────────────────────────────┬───────┤
│ ✎ │  Size 1   Pixel-perfect ☑                     │ ■ ■ ■ │
│ ◻ │                                              │ ■ ■ ■ │
│ ▨ │                                              │ ■ ■ ■ │
│ ╱ │                  canvas                      │ ■ ■ ■ │
│ ⬚ │                                              │       │
│ ⌖ │                                              │ Layers│
│   │                                              │ ▸ …   │
├───┴──────────────────────────────────────────────┴───────┤
│ ▶  [1][2][3][4] +                       onion ☐   12 fps  │
└──────────────────────────────────────────────────────────┘
```

**One interface for every skill level.** There is no beginner/pro switch, because that forces people to relearn the app. Instead:

| Level | What they meet |
|---|---|
| First hour | Six tools: pencil, eraser, fill, line/shape, select, colour picker. A palette. Undo. Export. |
| Comfortable | Layers and timeline expand from collapsed strips. The options bar shows only what the current tool uses. |
| Experienced | `Ctrl+K` searches every command and shows its shortcut. Rebindable keys, panel layout, tilemaps, command-line export. |

Rules that keep it calm: a new feature must live in an existing place or behind `Ctrl+K`; no pop-ups on launch; at most six tools visible in the toolbar, with variants grouped under them.

## 3. Drawing tablets and Android

There are three separate features here.

### A. Pen tablets plugged into the PC (Wacom, XP-Pen, Huion)

Must work well in v1. **This is the main technical risk.** From reading the current library source:

| Platform | winit 0.30 (what egui 0.38 uses) | winit 0.31 beta |
|---|---|---|
| Windows | Pressure works, but the pen is reported as touch | Full pen events |
| Linux, Wayland | No pen support | Full pen events |
| Linux, X11 | No pen pressure | Events from devices it identifies as pens are discarded |

Milestone 0 resolves this before anything is built on top.

### B. Android tablet as a drawing surface for the PC (chosen)

The desktop app runs a small local server and shows a QR code. The tablet opens the page in its browser and shows the canvas; strokes go back to the PC.

- **Nothing to install.** Browser [Pointer Events](https://www.w3.org/TR/pointerevents/) provide pressure and tell pen from finger, so the pen draws while fingers pan and zoom.
- **Suited to pixel art.** We send changed canvas tiles, not video, and the tablet draws the stroke immediately while the PC confirms it. [Weylus](https://github.com/H-M-H/Weylus) proves the browser approach, but works by mirroring the screen.
- **Tablet UI is minimal:** canvas, palette, undo, and a few large tool buttons.
- **Security:** off by default, local network only, a one-time pairing token in the QR code, one tablet at a time, and strict limits on what messages can do. Plain HTTP on the LAN is readable by others on that network, so the pairing screen says so.
- **To verify:** `getCoalescedEvents()` needs HTTPS, so fast strokes over plain HTTP may have fewer sample points. We interpolate between points anyway; test on a real tablet.

### C. Full Android app (later, only if wanted)

The Rust core could be reused, but it needs a separate touch layout, Android file access and store distribution. Pixelorama's experimental Android version is a useful warning: its developer called the outlook ["rather bleak"](https://orama-interactive.itch.io/pixelorama/devlog/1128716/pixelorama-v117-is-out-with-an-experimental-android-version). Google is also introducing [developer verification](https://f-droid.org/en/2026/02/24/open-letter-opposing-developer-verification.html) that affects apps installed outside the Play Store; check its current state before committing.

We keep this possible by keeping the core free of UI and desktop code.

## 4. Technology

| Part | Choice | Why |
|---|---|---|
| UI | [egui](https://github.com/emilk/egui) with a fully custom theme | Mature, active, easy to draw custom widgets such as a timeline. Its default look must be replaced. |
| Window and input | `eframe` for now | Quickest way to a working app. Pen pressure on Linux will need newer winit or our own input code; tools only see `press`, `drag` and `release`, so that change stays in `app`. |
| Canvas | wgpu | Crisp scaling at any zoom, smooth on large canvases. |
| Drawing and compositing | Our own CPU code | Pixel-exact, identical on every machine, easy to test. |
| Files | `png`, `gif`, `zip`, `serde` | Well-used crates. |
| `.aseprite` import | Evaluate `asefile`, otherwise write our own | `asefile` was last released in March 2024. The format is [publicly documented](https://github.com/aseprite/aseprite/blob/main/docs/ase-file-specs.md). |
| Tablet link | WebSocket server plus one embedded page | No separate app to maintain. |

Alternatives considered: **Slint** suits form-style apps and has more complex licensing; **iced** makes custom canvas widgets more work; **Tauri** is not native drawing; **Godot** is what Pixelorama uses and is not a Rust-first stack.

### Code layout

```
crates/
  core/    document, drawing, undo, animation. No UI, no file dialogs, no GPU
  io/      project format, PNG, GIF, sprite sheets, .aseprite
  app/     window, UI, canvas rendering, pen input
  remote/  tablet server and web page
  cli/     export from scripts and game builds
```

### Decisions that are expensive to change later

- **Document:** a grid of layers × frames. Each cell ("cel") holds an image, and cels can be linked so several frames share one image. Frames have their own durations. Tags name ranges such as `walk`.
- **Colour:** RGBA and indexed (palette-based) sprites are both in the core from the start, even though the indexed UI comes later. Adding indexed colour afterwards would touch every tool.
- **Undo:** images are stored in 64×64 tiles shared between versions. A stroke copies only the tiles it changes, so an undo step is just the previous document. Every operation is undoable by default.
- **All edits are commands.** Mouse, pen, shortcuts, the tablet and tests all go through the same path.
- **Project file:** a zip with a versioned JSON manifest and a PNG per cel. If the app disappeared, the art would still be recoverable. Saves are atomic, with autosave and crash recovery.

## 5. Milestones

Each one ends with something usable. Decided 2026-12-27: the first public release waits until milestones 1 to 6 are done, so that it is rich in features.

### 0. Prove the risky parts (pen work moved to Milestone 6)

Decided 2026-12-27: pens and tablets are an extra and come later. The theme and speed questions are answered by the app itself.

Throwaway prototypes answering four questions:
- Pen pressure on KDE/GNOME Wayland, X11 and Windows. Options: egui on winit 0.31; or winit 0.30 plus [`octotablet`](https://github.com/Fuzzyzilla/octotablet) (covers Wayland and Windows, small project) or our own input code.
- Does a custom egui theme achieve the look in section 2?
- Is drawing from a real Android tablet's browser responsive enough?
- Does a 1024×1024, 20-layer canvas stay smooth while drawing?

The Android question has a working prototype in [`prototypes/tablet-link`](prototypes/tablet-link/README.md), which also gives a first look at the theme. It passes tests with a simulated pen; it still needs a try on a real tablet.

**Done when:** a pressure-sensitive line can be drawn on both systems, and the UI and input choices are written down.

### 1. Draw a sprite (built)

Built: everything below, in `crates/`. Still to do: try it by hand on Linux and Windows, and watch a new user use it.

Canvas, zoom and pan; the six tools with pixel-perfect lines; palette; undo/redo; project save and load; PNG import and export; autosave; theme and icons; Linux and Windows builds from CI.

**Done when:** a new user draws and exports a 32×32 sprite without help.

### 2. Animate (built)

Built: everything below. An exported sprite sheet plays correctly in Godot 4.8 through a small script that reads its JSON (checked 2026-12-27). Still to do: the same in Bevy, and use it by hand on Linux and Windows.

Layers with opacity and visibility; timeline, onion skin, playback, tags, linked cels, per-frame timing; selection move, flip and rotate; canvas resizing, cropping and scaling; replacing a colour; palette files; sprite-sheet import; repeating view; GIF export; sprite sheet with Aseprite-style JSON so existing engine importers can work.

**Done when:** a walk cycle made here plays in Godot and Bevy.

### 3. Drawing tools and commands (built)
Mirrored drawing; selecting freely and by colour, adding and taking away; stretching and turning a selection; dithering, gradients and a shading brush that follows the palette; brushes made from artwork; automatic outlines; `Ctrl+K` and changeable shortcuts.

Still to do: use it by hand.

### 4. Layers and animation (built)
Layer groups, clipping masks, merging and nine blend modes; editing several frames at once; reference images; several files in tabs.

Still to do: use it by hand.

### 5. Game features
Tilesets and tilemaps, later with edges that join by themselves; palette swaps and indexed colour; hitboxes and pivots, exported with the sheet; `.aseprite` import; command-line export.

### 6. Tablet drawing → first public release (0.1)
QR pairing, pen drawing, finger pan/zoom, reconnect after dropouts, and pen settings for both plugged-in and Android tablets.

**Done when:** a full sprite can be drawn from the tablet without touching the mouse.

### 7. Version 1.0
Accessibility pass, translations, user guide, file format frozen with a compatibility promise, performance and crash fixes.

**After 1.0, by demand:** Android app, scripting/plugins, `.aseprite` export, normal maps.

## 6. Quality

- **Drawing:** golden-image tests for each tool; recorded strokes replayed in CI.
- **Undo:** randomised tests that any sequence of edits, fully undone, restores the original exactly.
- **Files:** save/load round-trip tests, fuzzing on every importer, sample files kept from every released format version.
- **People:** watch 3–5 people of mixed skill use each release. "Not overwhelming" cannot be unit-tested.

## 7. Open source and releases

- **Licence:** GPL-3.0-or-later for the app, so improved versions that are distributed stay open; MIT/Apache-2.0 for `core` and `io`, so game engines can read our files.
- **No Aseprite code.** Its licence does not allow reuse. Its file-format document may be used as a reference.
- **From day one:** README with a screenshot, contributing guide, this plan, issue templates, "good first issue" labels.
- **Linux:** Flatpak, AppImage, AUR. **Windows:** installer and portable zip. Unsigned Windows builds trigger a SmartScreen warning, so look into code signing for open-source projects before 0.1.

## 8. Main risks

| Risk | Response |
|---|---|
| Pen input on Linux | Its own milestone, before the first release. X11 pressure may ship later than Wayland. |
| Feature creep makes it overwhelming | The placement rules in section 2; not-planned list in section 1. |
| egui looks like egui | Test the theme in Milestone 0, before building the full UI. |
| Lost artwork | Atomic saves, autosave and format tests from Milestone 1. |
| Too similar to Pixelorama | Tablet drawing is part of the first release. |

## 9. Decisions (2026-12-27)

- **Android:** the tablet draws into the PC app (B). A standalone app stays out of scope until after 1.0.
- **Licence:** GPL-3.0-or-later for the app, MIT/Apache-2.0 for `core` and `io`.
- **Audience:** the public, from day one.
- **Test hardware:** Samsung Android tablets.

Still open: access to a plug-in pen tablet and a Windows PC for testing.
