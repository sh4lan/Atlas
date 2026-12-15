# Atlas

A native infinite-canvas note-taking app for Windows and Linux, built with Rust + egui (no webview, no HTML/JS).

![Atlas screenshot](docs/screenshot.png)

## Features

- **Infinite canvas** — dot grid, cursor-anchored zoom, pan by dragging empty space, middle mouse, or holding `Space` and dragging anywhere.
- **Markdown text blocks** — double-click empty canvas to create; edit raw markdown; render on commit. Supports headings, bold/italic, inline code, fenced code blocks, lists, blockquotes, and clickable links.
- **Images** — paste from clipboard (image data, copied files, or `file://` / path text) or drag files in from the file manager. Select and drag edges/corners to resize with aspect ratio locked; multi-select several images to resize them together.
- **Layering** — clicking or dragging a block raises it (or the selected group) to the top. Box-selection never reorders. Right-click the canvas to toggle **Lock layers** (z-order lock, per canvas).
- **Selection** — click, `Shift+click` to add/remove, `Shift+drag` for marquee box selection; drag any selected block to move the group.
- **Checkpoints** — save the current camera view as a named checkpoint in the sidebar; click to snap instantly; double-click to rename; hover `×` to delete.
- **Multiple canvases** — switch from the canvas dropdown, fuzzy jump (`Space Space` or magnifier), `Ctrl+N` new canvas. Each canvas has independent blocks, checkpoints, assets, and in-memory undo/redo history. Rename and delete are supported; deleted canvases go to `<workspace>/.trash/`.
- **Wiki links** — `[[Canvas]]`, `[[Canvas#Checkpoint]]`, and `[[#Checkpoint]]` (current canvas) render as clickable links; missing targets render red. Typing `[[` while editing opens an autocomplete list; `↑↓` navigate, `Enter`/`Tab` insert, `Esc` closes. Renaming a canvas or checkpoint rewrites links across all canvases, keeps old names as aliases, and validates name characters/uniqueness.
- **Fuzzy jump palette** — `Space Space` in normal mode (or the magnifier icon) searches canvases, checkpoints, and blocks.
- **Undo / redo** — per canvas, `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y`.
- **Dark, minimal UI** — Inter bundled, custom design tokens, native window decorations, and a Settings menu (sidebar bottom-left) with accent presets plus a custom color picker. Default accent is red; the choice persists in `project.json`.

## Build & run

Requires Rust 1.92+ (edition 2024 in the vendored egui-winit crate).

```bash
# Linux (Debian/Ubuntu package names; other distros similar)
sudo apt install build-essential pkg-config libx11-dev libxcb1-dev libxkbcommon-dev libwayland-dev

cargo run --release
```

On Windows, use an MSVC Rust toolchain; no extra system packages are needed.

### Workspace location

Atlas stores a workspace (one `project.json`, a folder per canvas, and assets) at:

1. `$ATLAS_DIR` if set,
2. otherwise the first CLI argument: `cargo run --release -- /path/to/workspace`,
3. otherwise the OS app-data directory (`%APPDATA%\Atlas` on Windows, `~/.local/share/atlas` on Linux).

An existing single-canvas workspace (`canvas.json` + `assets/` at the root) is migrated automatically to `project.json` + `canvases/main/`.

## Controls

| Action | Input |
|---|---|
| Pan | Drag empty canvas, middle-drag, or hold `Space` + drag anywhere |
| Zoom | Mouse wheel / pinch |
| New text block | Double-click empty canvas |
| Edit text block | Double-click a text block; `Esc` or click outside commits |
| Open link in text | Click a link while the text block is selected (external URLs or `[[...]]` links) |
| Link autocomplete | Type `[[` while editing; `↑↓` navigate, `Enter`/`Tab` insert, `Esc` close |
| New image | Paste (`Ctrl+V`) or drop an image file |
| Select | Click a block; `Shift+click` toggles; `Shift+drag` box select |
| Move / resize | Drag selected block; drag an image's edge/corner handles (ratio kept). Multi-selected images resize together |
| Raise to top | Click or drag a block/group (unless **Lock layers** is on) |
| Lock layer order | Right-click canvas → **Lock layers** |
| Delete selected | `Delete` / `Backspace` |
| Undo / redo | `Ctrl+Z` / `Ctrl+Shift+Z` or `Ctrl+Y` |
| Jump palette | `Ctrl+F`, `Space Space`, or sidebar magnifier |
| New canvas | `Ctrl+N` |
| Save checkpoint | `Ctrl+B` or sidebar `+`; click checkpoint to snap; double-click to rename |
| Settings | Gear button at sidebar bottom-left |
| Rename canvas | Canvas dropdown `✎` or double-click row |
| Delete canvas | Canvas dropdown `×`, then confirm |
| Canvas menu | Click the canvas name in the sidebar top-left |

## Workspace layout

```
<workspace>/
  project.json              # canvas list (id, name, stable dir), active canvas, accent color
  canvases/
    <dir>/
      canvas.json           # camera, blocks (z-order), checkpoints, next_id, z_locked
      assets/               # images for this canvas
  .trash/                   # deleted canvases (recoverable; safe to clean up)
```

- Canvas folder `<dir>` is chosen once at creation (from the initial name) and never changes on rename; display names live in `project.json`.
- Deleting a canvas moves its folder into `.trash/<dir>-<unix-time>`.
- Canvas names are unique case-insensitively.

## Notes / limitations

- **Linux display**: when `DISPLAY` is available, Atlas runs through X11/XWayland to get native window decorations on GNOME Wayland and working file drag-and-drop (winit's Wayland backend lacks drag-and-drop). On a Wayland-only session with no XWayland, file drops are unavailable, though clipboard image/path paste works.
- **Undo history** is per canvas and in memory; it resets when the app restarts (canvas content is always autosaved).
- **Accent color** is stored per workspace in `project.json` (`accent: [r, g, b]`); older projects without the field default to red.
- Wiki links are name-based; names cannot contain `#`, `[`, `]`, or `|`. Renaming rewrites links across all canvases and records aliases in `project.json`, so an interrupted repair still resolves. External URLs in markdown remain clickable.
- **Windows**: the same code compiles for Windows, but the shipped builds/tests were run on Linux.

## Architecture

| File | Responsibility |
|---|---|
| `src/main.rs` | Window options, X11 preference on Linux, startup |
| `src/model.rs` | `Block`, `Canvas`, `Checkpoint`, `Project` / `CanvasEntry` serde types |
| `src/storage.rs` | Workspace discovery, project/canvas load/save, migration, trash, naming |
| `src/app.rs` | Canvas editor state, input handling, rendering, sidebar, canvas menu, modal |
| `src/markdown.rs` | Markdown subset layout, wiki-link rendering, and link rewriter |
| `src/search.rs` | Fuzzy jump palette (canvases, checkpoints, blocks) |
| `src/theme.rs` | Dark theme tokens, typography, bundled Inter fonts |

### Vendored `egui-winit`

`vendor/egui-winit/` is a copy of `egui-winit` 0.35.0 with a one-line fix: `Ctrl+V` is no longer consumed when the clipboard has no text, so image/file clipboard paste reaches the app. It is wired through `[patch.crates-io]` in `Cargo.toml`.

Fonts: Inter (SIL Open Font License) in `assets/fonts/`, license included in `assets/fonts/LICENSE-Inter.txt`.
