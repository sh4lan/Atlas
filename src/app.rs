use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id,
    Key, Layout, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui,
    UiBuilder, Vec2,
};

use crate::markdown;
use crate::model::{Block, Camera, Canvas, Checkpoint, Project};
use crate::search;
use crate::search::{Action as SearchAction, SearchState};
use crate::storage;
use crate::theme;

const PAD: f32 = 16.0;
const TEXT_WIDTH: f32 = 360.0;
const GRID: f32 = 32.0;
const HANDLE: f32 = 8.0;
const MIN_WORLD_SIZE: f32 = 24.0;
const DOUBLE_CLICK_TIME: f32 = 0.28;
const DOUBLE_CLICK_DIST: f32 = 6.0;
const CLICK_SLOP: f32 = 4.0;
const SPACE_DOUBLE_TIME: f32 = 0.32;

fn w2s(p: [f32; 2], rect: Rect, cam: &Camera) -> Pos2 {
    let c = rect.center();
    pos2(
        c.x + (p[0] - cam.center[0]) * cam.zoom,
        c.y + (p[1] - cam.center[1]) * cam.zoom,
    )
}

fn s2w(p: Pos2, rect: Rect, cam: &Camera) -> [f32; 2] {
    let c = rect.center();
    [
        cam.center[0] + (p.x - c.x) / cam.zoom,
        cam.center[1] + (p.y - c.y) / cam.zoom,
    ]
}

fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    use image::ImageFormat::*;
    match image::guess_format(bytes).ok()? {
        Png => Some("png"),
        Jpeg => Some("jpg"),
        Gif => Some("gif"),
        WebP => Some("webp"),
        Bmp => Some("bmp"),
        Tiff => Some("tiff"),
        Ico => Some("ico"),
        _ => None,
    }
}

fn read_image_file(path: &std::path::Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if image::guess_format(&bytes).is_err() {
        return None;
    }
    Some(bytes)
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Turns a clipboard text line into a local file path. Accepts `file://` URIs
/// (including `file:///C:/...` on Windows) and plain existing paths.
fn parse_uri_path(line: &str) -> Option<PathBuf> {
    let t = line.trim().trim_matches('"').trim_matches('\'');
    if t.is_empty() || t.starts_with('#') {
        return None;
    }
    if let Some(rest) = t.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        let decoded = percent_decode(rest);
        let bytes = decoded.as_bytes();
        let decoded = if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            decoded[1..].to_string()
        } else {
            decoded
        };
        let p = PathBuf::from(decoded);
        if p.exists() {
            return Some(p);
        }
        return None;
    }
    if t.contains("://") {
        return None;
    }
    let p = PathBuf::from(t);
    if p.exists() {
        Some(p)
    } else {
        None
    }
}

fn elide_text(painter: &egui::Painter, text: &str, font: FontId, max_w: f32) -> String {
    if painter
        .layout_no_wrap(text.to_owned(), font.clone(), theme::TEXT)
        .size()
        .x
        <= max_w
    {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut s: String = chars[..mid].iter().collect();
        s.push('…');
        if painter
            .layout_no_wrap(s, font.clone(), theme::TEXT)
            .size()
            .x
            <= max_w
        {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut s: String = chars[..lo].iter().collect();
    s.push('…');
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

fn handle_cursor(h: Handle) -> CursorIcon {
    match h {
        Handle::E | Handle::W => CursorIcon::ResizeHorizontal,
        Handle::N | Handle::S => CursorIcon::ResizeVertical,
        Handle::NE | Handle::SW => CursorIcon::ResizeNeSw,
        Handle::NW | Handle::SE => CursorIcon::ResizeNwSe,
    }
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    Pan {
        last_screen: Pos2,
        start_screen: Pos2,
        moved: bool,
        primary: bool,
        space_pan: bool,
    },
    Move {
        id: u64,
        origins: Vec<(u64, [f32; 2])>,
        start_screen: Pos2,
        start_pointer: [f32; 2],
        moved: bool,
    },
    Resize {
        id: u64,
        handle: Handle,
        /// (block id, start pos, start size) for every selected image.
        targets: Vec<(u64, [f32; 2], [f32; 2])>,
        start_pointer: [f32; 2],
    },
    BoxSelect {
        start: Pos2,
        current: Pos2,
    },
}

#[derive(Default)]
struct History {
    undo: Vec<Canvas>,
    redo: Vec<Canvas>,
}

#[derive(Clone, Copy, Debug)]
struct ClickRecord {
    hit: Option<u64>,
    pos: Pos2,
    at: f64,
}

#[derive(Clone, Debug)]
struct LinkTargetItem {
    title: String,
    subtitle: String,
    insert: String,
}

#[derive(Default)]
struct LinkAutocomplete {
    active: bool,
    dismissed_start: Option<usize>,
    start: usize,
    end: usize,
    query: String,
    sel: usize,
    all: Vec<LinkTargetItem>,
    items: Vec<LinkTargetItem>,
    popup_rect: Option<Rect>,
}

#[derive(Clone, Copy, Debug)]
enum LinkDest {
    Canvas { id: u64 },
    Checkpoint { canvas_id: u64, camera: Camera },
}

fn valid_link_name(name: &str) -> bool {
    !name.is_empty()
        && !name
            .chars()
            .any(|c| matches!(c, '#' | '[' | ']' | '|' | '\n' | '\r'))
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

fn replace_char_range(text: &str, start: usize, end: usize, replacement: &str) -> (String, usize) {
    let sb = char_to_byte(text, start);
    let eb = char_to_byte(text, end.max(start));
    let mut out = String::with_capacity(text.len() + replacement.len());
    out.push_str(&text[..sb]);
    out.push_str(replacement);
    out.push_str(&text[eb..]);
    let cursor = text[..sb].chars().count() + replacement.chars().count();
    (out, cursor)
}

fn checkpoint_matches(cp: &Checkpoint, name: &str) -> bool {
    cp.name.eq_ignore_ascii_case(name) || cp.aliases.iter().any(|a| a.eq_ignore_ascii_case(name))
}

fn checkpoint_name_taken(canvas: &Canvas, name: &str, except: Option<u64>) -> bool {
    canvas
        .checkpoints
        .iter()
        .any(|c| Some(c.id) != except && c.name.eq_ignore_ascii_case(name))
}

fn resolve_target(
    project: &Project,
    index: &HashMap<u64, Vec<Checkpoint>>,
    current_canvas: u64,
    target: &str,
) -> Option<LinkDest> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    let (canvas_part, cp_part) = markdown::split_wiki_target(target);
    if canvas_part.is_empty() {
        let cp_name = cp_part.filter(|c| !c.is_empty())?;
        let cp = index
            .get(&current_canvas)?
            .iter()
            .find(|c| checkpoint_matches(c, cp_name))?;
        return Some(LinkDest::Checkpoint {
            canvas_id: current_canvas,
            camera: cp.camera,
        });
    }
    let entry = project
        .canvases
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(canvas_part))
        .or_else(|| {
            project.canvases.iter().find(|e| {
                e.aliases
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(canvas_part))
            })
        })?;
    match cp_part {
        None => Some(LinkDest::Canvas { id: entry.id }),
        Some(cp_name) if !cp_name.is_empty() => {
            let cp = index
                .get(&entry.id)?
                .iter()
                .find(|c| checkpoint_matches(c, cp_name))?;
            Some(LinkDest::Checkpoint {
                canvas_id: entry.id,
                camera: cp.camera,
            })
        }
        _ => None,
    }
}

/// Finds an in-progress `[[query` token before the cursor (same line, not closed).
fn wiki_token_at(text: &str, cursor: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let cursor = cursor.min(chars.len());
    let line_start = chars[..cursor]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let slice = &chars[line_start..cursor];
    let mut start = None;
    for i in 0..slice.len().saturating_sub(1) {
        if slice[i] == '[' && slice[i + 1] == '[' {
            start = Some(i);
        }
    }
    let rel = start?;
    let query_chars = &slice[rel + 2..];
    if query_chars.iter().any(|&c| c == ']' || c == '[') {
        return None;
    }
    Some((line_start + rel, cursor))
}

fn filter_link_targets(all: &[LinkTargetItem], query: &str) -> Vec<LinkTargetItem> {
    let q = query.trim();
    if q.is_empty() {
        return all.to_vec();
    }
    let mut scored: Vec<(f32, usize, LinkTargetItem)> = Vec::new();
    for (i, item) in all.iter().enumerate() {
        let score = search::fuzzy_score(q, &item.insert)
            .or_else(|| search::fuzzy_score(q, &item.title))
            .map(|(s, _)| s);
        if let Some(score) = score {
            scored.push((score, i, item.clone()));
        }
    }
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    scored.into_iter().map(|(_, _, item)| item).collect()
}

#[derive(Clone, Copy)]
enum TopIcon {
    Plus,
    Search,
    Settings,
}

fn top_icon_button(ui: &mut Ui, icon: TopIcon, active: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), theme::SURFACE);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), theme::HOVER);
    }
    let color = if resp.hovered() || active {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let c = rect.center();
    match icon {
        TopIcon::Plus => {
            ui.painter().line_segment(
                [c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)],
                Stroke::new(1.5, color),
            );
            ui.painter().line_segment(
                [c + vec2(0.0, -5.0), c + vec2(0.0, 5.0)],
                Stroke::new(1.5, color),
            );
        }
        TopIcon::Search => {
            let cc = c + vec2(-1.4, -1.4);
            ui.painter().circle_stroke(cc, 4.3, Stroke::new(1.5, color));
            ui.painter().line_segment(
                [cc + vec2(3.2, 3.2), cc + vec2(6.4, 6.4)],
                Stroke::new(1.5, color),
            );
        }
        TopIcon::Settings => {
            for (y, knob_x) in [(-4.5f32, 2.5f32), (0.0, -2.0), (4.5, 3.0)] {
                ui.painter().line_segment(
                    [c + vec2(-6.0, y), c + vec2(6.0, y)],
                    Stroke::new(1.4, color),
                );
                ui.painter()
                    .circle_filled(c + vec2(knob_x, y), 1.9, theme::BG_SIDEBAR);
                ui.painter()
                    .circle_stroke(c + vec2(knob_x, y), 1.9, Stroke::new(1.4, color));
            }
        }
    }
    resp
}

pub struct AtlasApp {
    workspace: PathBuf,
    project: Project,
    canvas: Canvas,
    histories: HashMap<u64, History>,
    dirty: bool,
    textures: HashMap<String, TextureHandle>,
    missing: HashSet<String>,
    selected: Vec<u64>,
    editing: Option<u64>,
    edit_before: Option<Canvas>,
    focus_edit: bool,
    drag: Drag,
    drag_before: Option<Canvas>,
    last_click: Option<ClickRecord>,
    renaming: Option<u64>,
    rename_buf: String,
    rename_focus: bool,
    rename_before: Option<Canvas>,
    status: Option<(String, Instant)>,
    search: SearchState,
    last_space: Option<Instant>,
    canvas_menu_open: bool,
    canvas_menu_anchor: Pos2,
    canvas_menu_just_opened: bool,
    canvas_renaming: Option<u64>,
    canvas_rename_buf: String,
    canvas_rename_focus: bool,
    canvas_delete_confirm: Option<u64>,
    ctx_menu: Option<Pos2>,
    ctx_menu_just_opened: bool,
    link_ac: LinkAutocomplete,
    checkpoint_index: HashMap<u64, Vec<Checkpoint>>,
    settings_open: bool,
    settings_just_opened: bool,
}

impl AtlasApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let workspace = storage::workspace_dir();
        let project = storage::load_project(&workspace);
        theme::set_accent_rgb(project.accent);
        theme::apply_accent_visuals(&cc.egui_ctx);
        let canvas = project
            .active_entry()
            .map(|e| storage::load_canvas(&workspace, &e.dir))
            .unwrap_or_else(Canvas::default);
        let mut histories = HashMap::new();
        histories.insert(project.active, History::default());
        let mut checkpoint_index = HashMap::new();
        let active_id = project.active;
        for entry in &project.canvases {
            let cps = if entry.id == active_id {
                canvas.checkpoints.clone()
            } else {
                storage::load_canvas(&workspace, &entry.dir).checkpoints
            };
            checkpoint_index.insert(entry.id, cps);
        }
        Self {
            workspace,
            project,
            canvas,
            histories,
            dirty: false,
            textures: HashMap::new(),
            missing: HashSet::new(),
            selected: Vec::new(),
            editing: None,
            edit_before: None,
            focus_edit: false,
            drag: Drag::None,
            drag_before: None,
            last_click: None,
            renaming: None,
            rename_buf: String::new(),
            rename_focus: false,
            rename_before: None,
            status: None,
            search: SearchState::new(),
            last_space: None,
            canvas_menu_open: false,
            canvas_menu_anchor: pos2(0.0, 0.0),
            canvas_menu_just_opened: false,
            canvas_renaming: None,
            canvas_rename_buf: String::new(),
            canvas_rename_focus: false,
            canvas_delete_confirm: None,
            ctx_menu: None,
            ctx_menu_just_opened: false,
            link_ac: LinkAutocomplete::default(),
            checkpoint_index,
            settings_open: false,
            settings_just_opened: false,
        }
    }

    fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((
            msg.into(),
            Instant::now() + std::time::Duration::from_millis(3500),
        ));
    }

    fn push_undo(&mut self, before: Canvas) {
        let id = self.project.active;
        let hist = self.histories.entry(id).or_default();
        hist.undo.push(before);
        if hist.undo.len() > 100 {
            hist.undo.remove(0);
        }
        hist.redo.clear();
    }

    fn is_selected(&self, id: u64) -> bool {
        self.selected.contains(&id)
    }

    fn select_only(&mut self, id: u64) {
        self.selected.clear();
        self.selected.push(id);
    }

    fn toggle_selected(&mut self, id: u64) {
        if let Some(pos) = self.selected.iter().position(|&s| s == id) {
            self.selected.remove(pos);
        } else {
            self.selected.push(id);
        }
    }

    fn restore(&mut self, snap: Canvas) {
        let cam = self.canvas.camera;
        self.canvas = snap;
        self.canvas.camera = cam;
        self.editing = None;
        self.edit_before = None;
        self.focus_edit = false;
        self.renaming = None;
        self.rename_before = None;
        self.rename_focus = false;
        self.drag = Drag::None;
        self.drag_before = None;
        self.last_click = None;
        let existing: Vec<u64> = self.canvas.blocks.iter().map(|b| b.id()).collect();
        self.selected.retain(|id| existing.contains(id));
        self.sync_checkpoint_index();
        self.link_ac = LinkAutocomplete::default();
        self.dirty = true;
    }

    fn undo(&mut self) {
        let id = self.project.active;
        let prev = self.histories.get_mut(&id).and_then(|h| h.undo.pop());
        if let Some(prev) = prev {
            let cur = self.canvas.clone();
            if let Some(hist) = self.histories.get_mut(&id) {
                hist.redo.push(cur);
            }
            self.restore(prev);
        }
    }

    fn redo(&mut self) {
        let id = self.project.active;
        let next = self.histories.get_mut(&id).and_then(|h| h.redo.pop());
        if let Some(next) = next {
            let cur = self.canvas.clone();
            if let Some(hist) = self.histories.get_mut(&id) {
                hist.undo.push(cur);
            }
            self.restore(next);
        }
    }

    fn active_entry(&self) -> Option<crate::model::CanvasEntry> {
        self.project.active_entry().cloned()
    }

    fn save_current_canvas(&mut self) {
        if let Some(entry) = self.active_entry() {
            if let Err(e) = storage::save_canvas(&self.workspace, &entry.dir, &self.canvas) {
                self.set_status(format!("Save failed: {e}"));
            }
        }
    }

    fn clear_transient(&mut self) {
        self.editing = None;
        self.edit_before = None;
        self.focus_edit = false;
        self.renaming = None;
        self.rename_buf.clear();
        self.rename_before = None;
        self.rename_focus = false;
        self.drag = Drag::None;
        self.drag_before = None;
        self.last_click = None;
        self.selected.clear();
        self.ctx_menu = None;
        self.ctx_menu_just_opened = false;
        self.last_space = None;
        self.search.close();
        self.link_ac = LinkAutocomplete::default();
    }

    fn sync_checkpoint_index(&mut self) {
        self.checkpoint_index
            .insert(self.project.active, self.canvas.checkpoints.clone());
    }

    fn switch_canvas(&mut self, id: u64) {
        if id == self.project.active || self.project.entry(id).is_none() {
            return;
        }
        if self.editing.is_some() {
            self.commit_edit();
        }
        if self.renaming.is_some() {
            self.commit_rename();
        }
        if self.canvas_renaming.is_some() {
            self.commit_canvas_rename();
        }
        self.save_current_canvas();
        self.project.active = id;
        if let Err(e) = storage::save_project(&self.workspace, &self.project) {
            self.set_status(format!("Project save failed: {e}"));
        }
        let Some(entry) = self.project.entry(id).cloned() else {
            return;
        };
        self.canvas = storage::load_canvas(&self.workspace, &entry.dir);
        self.checkpoint_index
            .insert(id, self.canvas.checkpoints.clone());
        self.histories.entry(id).or_default();
        self.clear_transient();
        self.canvas_menu_open = false;
        self.canvas_renaming = None;
        self.canvas_rename_buf.clear();
        self.canvas_rename_focus = false;
        self.dirty = false;
    }

    fn create_new_canvas(&mut self) {
        if self.editing.is_some() {
            self.commit_edit();
        }
        if self.renaming.is_some() {
            self.commit_rename();
        }
        if self.canvas_renaming.is_some() {
            self.commit_canvas_rename();
        }
        let entry = match storage::add_canvas(
            &self.workspace,
            &mut self.project,
            "Untitled canvas",
            &Canvas::empty(),
        ) {
            Ok(entry) => entry,
            Err(e) => {
                self.set_status(format!("Could not create canvas: {e}"));
                return;
            }
        };
        self.histories.remove(&entry.id);
        self.checkpoint_index.insert(entry.id, Vec::new());
        self.canvas_menu_open = false;
        self.switch_canvas(entry.id);
        self.canvas_renaming = Some(entry.id);
        self.canvas_rename_buf = entry.name.clone();
        self.canvas_rename_focus = true;
    }

    fn commit_canvas_rename(&mut self) {
        if self.editing.is_some() {
            self.commit_edit();
        }
        if self.renaming.is_some() {
            self.commit_rename();
        }
        let Some(id) = self.canvas_renaming.take() else {
            return;
        };
        self.canvas_rename_focus = false;
        let new_name = self.canvas_rename_buf.trim().to_string();
        self.canvas_rename_buf.clear();
        if new_name.is_empty() {
            return;
        }
        if !valid_link_name(&new_name) {
            self.set_status("Name cannot contain # [ ] | or newlines");
            return;
        }
        if storage::name_taken(&self.project, &new_name, Some(id)) {
            self.set_status("A canvas with that name already exists");
            return;
        }
        let Some(old_name) = self.project.entry(id).map(|e| e.name.clone()) else {
            return;
        };
        if old_name == new_name {
            return;
        }
        let mut old_names: Vec<String> = vec![old_name.clone()];
        if let Some(entry) = self.project.canvases.iter_mut().find(|c| c.id == id) {
            if !entry
                .aliases
                .iter()
                .any(|a| a.eq_ignore_ascii_case(&old_name))
            {
                entry.aliases.push(old_name.clone());
            }
            entry.aliases.retain(|a| !a.eq_ignore_ascii_case(&new_name));
            old_names.extend(entry.aliases.iter().cloned());
            entry.name = new_name.clone();
        }
        if let Err(e) = storage::save_project(&self.workspace, &self.project) {
            self.set_status(format!("Project save failed: {e}"));
        }
        let active_id = self.project.active;
        let entries: Vec<(u64, String)> = self
            .project
            .canvases
            .iter()
            .map(|e| (e.id, e.dir.clone()))
            .collect();
        for (cid, dir) in entries {
            if cid == active_id {
                let mut canvas = self.canvas.clone();
                if Self::repair_canvas_links(&mut canvas, &old_names, &new_name) {
                    self.canvas = canvas;
                    self.dirty = true;
                }
            } else {
                let mut canvas = storage::load_canvas(&self.workspace, &dir);
                if Self::repair_canvas_links(&mut canvas, &old_names, &new_name) {
                    if let Err(e) = storage::save_canvas(&self.workspace, &dir, &canvas) {
                        self.set_status(format!("Link repair save failed: {e}"));
                    }
                }
            }
        }
    }

    fn cancel_canvas_rename(&mut self) {
        self.canvas_renaming = None;
        self.canvas_rename_buf.clear();
        self.canvas_rename_focus = false;
    }

    fn delete_canvas(&mut self, id: u64) {
        if self.project.canvases.len() <= 1 {
            self.set_status("Cannot delete the last canvas");
            return;
        }
        if self.project.entry(id).is_none() {
            return;
        }
        if self.project.active == id {
            if let Some(other) = self
                .project
                .canvases
                .iter()
                .find(|c| c.id != id)
                .map(|c| c.id)
            {
                self.switch_canvas(other);
            }
        }
        let Some(entry) = self.project.entry(id).cloned() else {
            return;
        };
        self.project.canvases.retain(|c| c.id != id);
        if let Err(e) = storage::save_project(&self.workspace, &self.project) {
            self.set_status(format!("Project save failed: {e}"));
        }
        if let Err(e) = storage::move_canvas_to_trash(&self.workspace, &entry) {
            self.set_status(format!("Could not move canvas to trash: {e}"));
        }
        self.histories.remove(&id);
        self.checkpoint_index.remove(&id);
        let prefix = format!("{id}:");
        self.textures.retain(|k, _| !k.starts_with(&prefix));
        self.missing.retain(|k| !k.starts_with(&prefix));
        if self.project.active_entry().is_none() {
            // Defensive: never leave the app without an active canvas.
            if let Some(first) = self.project.canvases.first().map(|c| c.id) {
                self.project.active = first;
            }
        }
    }

    /// Raises blocks to the top preserving their relative order. No-op when locked.
    fn raise_blocks(&mut self, ids: &[u64]) -> bool {
        if self.canvas.z_locked || ids.is_empty() {
            return false;
        }
        let idset: HashSet<u64> = ids.iter().copied().collect();
        let moved_ids: Vec<u64> = self
            .canvas
            .blocks
            .iter()
            .filter(|b| idset.contains(&b.id()))
            .map(|b| b.id())
            .collect();
        if moved_ids.is_empty() {
            return false;
        }
        let tail: Vec<u64> = self
            .canvas
            .blocks
            .iter()
            .skip(self.canvas.blocks.len() - moved_ids.len())
            .map(|b| b.id())
            .collect();
        if tail == moved_ids {
            return false;
        }
        let mut rest = Vec::with_capacity(self.canvas.blocks.len());
        let mut moved = Vec::with_capacity(moved_ids.len());
        for b in self.canvas.blocks.drain(..) {
            if idset.contains(&b.id()) {
                moved.push(b);
            } else {
                rest.push(b);
            }
        }
        rest.extend(moved);
        self.canvas.blocks = rest;
        self.dirty = true;
        true
    }

    fn selection_is_images_only(&self) -> bool {
        !self.selected.is_empty()
            && self.selected.iter().all(|id| {
                self.canvas
                    .blocks
                    .iter()
                    .any(|b| b.id() == *id && matches!(b, Block::Image { .. }))
            })
    }

    fn start_edit(&mut self, id: u64) {
        self.edit_before = Some(self.canvas.clone());
        self.editing = Some(id);
        self.select_only(id);
        self.focus_edit = true;
        self.drag = Drag::None;
        self.drag_before = None;
        self.link_ac = LinkAutocomplete::default();
    }

    fn create_text_at(&mut self, world: [f32; 2]) {
        let before = self.canvas.clone();
        let id = self.canvas.alloc_id();
        self.canvas.blocks.push(Block::Text {
            id,
            pos: [world[0] - PAD, world[1] - PAD],
            size: [TEXT_WIDTH, 0.0],
            text: String::new(),
        });
        self.edit_before = Some(before);
        self.editing = Some(id);
        self.select_only(id);
        self.focus_edit = true;
        self.drag = Drag::None;
        self.drag_before = None;
        self.link_ac = LinkAutocomplete::default();
        self.dirty = true;
    }

    fn commit_edit(&mut self) {
        let Some(id) = self.editing.take() else {
            return;
        };
        self.focus_edit = false;
        let before = self.edit_before.take();
        let empty = self
            .canvas
            .blocks
            .iter()
            .find(|b| b.id() == id)
            .map_or(true, |b| match b {
                Block::Text { text, .. } => text.trim().is_empty(),
                _ => false,
            });
        if empty {
            self.canvas.blocks.retain(|b| b.id() != id);
            self.selected.retain(|s| *s != id);
        }
        if let Some(before) = before {
            if !self.canvas.content_eq(&before) {
                self.push_undo(before);
            }
        }
        self.link_ac = LinkAutocomplete::default();
        self.dirty = true;
    }

    fn add_checkpoint(&mut self) {
        let before = self.canvas.clone();
        let id = self.canvas.alloc_id();
        let mut n = self.canvas.checkpoints.len() + 1;
        let mut name = format!("Checkpoint {n}");
        while checkpoint_name_taken(&self.canvas, &name, None) {
            n += 1;
            name = format!("Checkpoint {n}");
        }
        self.canvas.checkpoints.push(Checkpoint {
            id,
            name,
            camera: self.canvas.camera,
            aliases: Vec::new(),
        });
        self.push_undo(before);
        self.sync_checkpoint_index();
        self.dirty = true;
        self.start_rename(id);
    }

    fn start_rename(&mut self, id: u64) {
        if let Some(cp) = self.canvas.checkpoints.iter().find(|c| c.id == id) {
            self.rename_buf = cp.name.clone();
            self.renaming = Some(id);
            self.rename_focus = true;
            self.rename_before = Some(self.canvas.clone());
        }
    }

    fn commit_rename(&mut self) {
        let Some(id) = self.renaming.take() else {
            return;
        };
        self.rename_focus = false;
        let before = self.rename_before.take();
        let new_name = self.rename_buf.trim().to_string();
        self.rename_buf.clear();
        if new_name.is_empty() {
            return;
        }
        if !valid_link_name(&new_name) {
            self.set_status("Name cannot contain # [ ] | or newlines");
            return;
        }
        if checkpoint_name_taken(&self.canvas, &new_name, Some(id)) {
            self.set_status("A checkpoint with that name already exists");
            return;
        }
        let Some(old_name) = self
            .canvas
            .checkpoints
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
        else {
            return;
        };
        if old_name == new_name {
            return;
        }
        if let Some(cp) = self.canvas.checkpoints.iter_mut().find(|c| c.id == id) {
            cp.name = new_name.clone();
            if !cp.aliases.iter().any(|a| a.eq_ignore_ascii_case(&old_name)) {
                cp.aliases.push(old_name.clone());
            }
            cp.aliases.retain(|a| !a.eq_ignore_ascii_case(&new_name));
        }
        let active_id = self.project.active;
        let Some(entry) = self.project.entry(active_id).cloned() else {
            return;
        };
        let mut canvas_names: Vec<String> = vec![entry.name.clone()];
        canvas_names.extend(entry.aliases.iter().cloned());
        let mut cp_names: Vec<String> = vec![old_name.clone(), new_name.clone()];
        if let Some(cp) = self.canvas.checkpoints.iter().find(|c| c.id == id) {
            cp_names.extend(cp.aliases.iter().cloned());
        }
        let entries: Vec<(u64, String)> = self
            .project
            .canvases
            .iter()
            .map(|e| (e.id, e.dir.clone()))
            .collect();
        for (cid, dir) in entries {
            if cid == active_id {
                let mut canvas = self.canvas.clone();
                let changed = Self::repair_checkpoint_links(
                    &mut canvas,
                    active_id,
                    cid,
                    &new_name,
                    &canvas_names,
                    &cp_names,
                    &entry.name,
                );
                if changed {
                    self.canvas = canvas;
                }
            } else {
                let mut canvas = storage::load_canvas(&self.workspace, &dir);
                let changed = Self::repair_checkpoint_links(
                    &mut canvas,
                    active_id,
                    cid,
                    &new_name,
                    &canvas_names,
                    &cp_names,
                    &entry.name,
                );
                if changed {
                    if let Err(e) = storage::save_canvas(&self.workspace, &dir, &canvas) {
                        self.set_status(format!("Link repair save failed: {e}"));
                    }
                }
            }
        }
        if let Some(before) = before {
            if !self.canvas.content_eq(&before) {
                self.push_undo(before);
            }
        }
        self.sync_checkpoint_index();
        self.link_ac = LinkAutocomplete::default();
        self.dirty = true;
    }

    fn repair_checkpoint_links(
        canvas: &mut Canvas,
        target_canvas: u64,
        this_canvas: u64,
        new_cp: &str,
        canvas_names: &[String],
        cp_names: &[String],
        canonical_canvas: &str,
    ) -> bool {
        let mut changed = false;
        for b in canvas.blocks.iter_mut() {
            if let Block::Text { text, .. } = b {
                let new_text = markdown::rewrite_wiki_links(text, |target| {
                    let (cpart, cp_part) = markdown::split_wiki_target(target);
                    let cp = cp_part.filter(|c| !c.is_empty())?;
                    if !cp_names.iter().any(|n| n.eq_ignore_ascii_case(cp)) {
                        return None;
                    }
                    let matches_canvas = if cpart.is_empty() {
                        this_canvas == target_canvas
                    } else {
                        canvas_names.iter().any(|n| n.eq_ignore_ascii_case(cpart))
                    };
                    if !matches_canvas {
                        return None;
                    }
                    let new_target = if cpart.is_empty() {
                        format!("#{new_cp}")
                    } else {
                        format!("{canonical_canvas}#{new_cp}")
                    };
                    if new_target == target {
                        None
                    } else {
                        Some(new_target)
                    }
                });
                if new_text != *text {
                    *text = new_text;
                    changed = true;
                }
            }
        }
        changed
    }

    fn repair_canvas_links(canvas: &mut Canvas, old_names: &[String], new_name: &str) -> bool {
        let mut changed = false;
        for b in canvas.blocks.iter_mut() {
            if let Block::Text { text, .. } = b {
                let new_text = markdown::rewrite_wiki_links(text, |target| {
                    let (cpart, cp_part) = markdown::split_wiki_target(target);
                    if cpart.is_empty() {
                        return None;
                    }
                    if !old_names.iter().any(|n| n.eq_ignore_ascii_case(cpart)) {
                        return None;
                    }
                    let new_target = match cp_part {
                        Some(cp) => format!("{new_name}#{cp}"),
                        None => new_name.to_string(),
                    };
                    if new_target == target {
                        None
                    } else {
                        Some(new_target)
                    }
                });
                if new_text != *text {
                    *text = new_text;
                    changed = true;
                }
            }
        }
        changed
    }

    fn link_targets(&self) -> Vec<LinkTargetItem> {
        let mut out = Vec::new();
        for entry in &self.project.canvases {
            out.push(LinkTargetItem {
                title: entry.name.clone(),
                subtitle: "Canvas".to_owned(),
                insert: entry.name.clone(),
            });
        }
        for entry in &self.project.canvases {
            if let Some(cps) = self.checkpoint_index.get(&entry.id) {
                for cp in cps {
                    out.push(LinkTargetItem {
                        title: cp.name.clone(),
                        subtitle: entry.name.clone(),
                        insert: format!("{}#{}", entry.name, cp.name),
                    });
                }
            }
        }
        out
    }

    fn apply_link_insert(&mut self, ctx: &egui::Context, id: u64, insert: &str) {
        let replacement = format!("[[{insert}]]");
        let start = self.link_ac.start;
        let end = self.link_ac.end;
        let Some(Block::Text { text, .. }) = self.canvas.blocks.iter_mut().find(|b| b.id() == id)
        else {
            self.link_ac.active = false;
            return;
        };
        let (new_text, cursor) = replace_char_range(text, start, end, &replacement);
        *text = new_text;
        self.link_ac.active = false;
        self.link_ac.dismissed_start = None;
        self.link_ac.popup_rect = None;
        self.focus_edit = true;
        let edit_id = Id::new(("text_edit", id));
        if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, edit_id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(cursor),
                )));
            state.store(ctx, edit_id);
        }
        self.dirty = true;
    }

    fn follow_link(&mut self, target: &str) {
        match resolve_target(
            &self.project,
            &self.checkpoint_index,
            self.project.active,
            target,
        ) {
            Some(LinkDest::Canvas { id }) => {
                self.switch_canvas(id);
            }
            Some(LinkDest::Checkpoint { canvas_id, camera }) => {
                if canvas_id != self.project.active {
                    self.switch_canvas(canvas_id);
                }
                if canvas_id == self.project.active {
                    self.canvas.camera = camera;
                    self.dirty = true;
                }
            }
            None => self.set_status(format!("Link target not found: {target}")),
        }
    }

    fn cancel_rename(&mut self) {
        self.renaming = None;
        self.rename_focus = false;
        self.rename_before = None;
        self.rename_buf.clear();
    }

    fn delete_checkpoint(&mut self, id: u64) {
        let before = self.canvas.clone();
        self.canvas.checkpoints.retain(|c| c.id != id);
        if !self.canvas.content_eq(&before) {
            self.push_undo(before);
            self.dirty = true;
        }
        if self.renaming == Some(id) {
            self.cancel_rename();
        }
        self.sync_checkpoint_index();
        self.link_ac = LinkAutocomplete::default();
    }

    fn tex_key(canvas_id: u64, asset: &str) -> String {
        format!("{canvas_id}:{asset}")
    }

    fn ensure_texture(&mut self, ctx: &egui::Context, asset: &str) {
        let Some(entry) = self.active_entry() else {
            return;
        };
        let key = Self::tex_key(entry.id, asset);
        if self.textures.contains_key(&key) || self.missing.contains(&key) {
            return;
        }
        let path = storage::canvas_assets_dir(&self.workspace, &entry.dir).join(asset);
        match image::open(&path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color_image = egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    rgba.as_raw(),
                );
                let tex = ctx.load_texture(key.clone(), color_image, TextureOptions::LINEAR);
                self.textures.insert(key, tex);
            }
            Err(_) => {
                self.missing.insert(key);
            }
        }
    }

    fn add_image_bytes(
        &mut self,
        ctx: &egui::Context,
        bytes: &[u8],
        center_world: [f32; 2],
    ) -> bool {
        let img = match image::load_from_memory(bytes) {
            Ok(img) => img,
            Err(e) => {
                self.set_status(format!("Unsupported image: {e}"));
                return false;
            }
        };
        let id = self.canvas.alloc_id();
        let ext = image_ext(bytes).unwrap_or("png");
        let asset = format!("img_{id}.{ext}");
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return false;
        }
        let Some(entry) = self.active_entry() else {
            return false;
        };
        let assets_dir = storage::canvas_assets_dir(&self.workspace, &entry.dir);
        let _ = std::fs::create_dir_all(&assets_dir);
        if let Err(e) = std::fs::write(assets_dir.join(&asset), bytes) {
            self.set_status(format!("Could not save image: {e}"));
            return false;
        }
        let key = Self::tex_key(entry.id, &asset);
        let color_image =
            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
        let tex = ctx.load_texture(key.clone(), color_image, TextureOptions::LINEAR);
        self.textures.insert(key, tex);

        let aspect = w as f32 / h as f32;
        let width = (w as f32).clamp(200.0, 560.0);
        let height = width / aspect;
        self.canvas.blocks.push(Block::Image {
            id,
            pos: [
                center_world[0] - width * 0.5,
                center_world[1] - height * 0.5,
            ],
            size: [width, height],
            asset,
        });
        self.dirty = true;
        true
    }

    /// Adds a batch of already-validated image files as blocks, offsetting each
    /// one slightly so they don't stack exactly on top of each other.
    fn add_image_files(
        &mut self,
        ctx: &egui::Context,
        files: Vec<Vec<u8>>,
        center: [f32; 2],
    ) -> bool {
        if files.is_empty() {
            return false;
        }
        let before = self.canvas.clone();
        let mut added = 0;
        for (i, bytes) in files.iter().enumerate() {
            let c = [center[0] + i as f32 * 28.0, center[1] + i as f32 * 28.0];
            if self.add_image_bytes(ctx, bytes, c) {
                added += 1;
            }
        }
        if added > 0 {
            self.push_undo(before);
            self.selected.clear();
            self.dirty = true;
        }
        added > 0
    }

    /// Paste whatever is on the clipboard: copied image files (file manager),
    /// raw clipboard image, pasted image-path text (file:// URIs or plain paths),
    /// otherwise plain text as a text block.
    fn paste_from_clipboard(&mut self, ctx: &egui::Context, center: [f32; 2]) {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(cb) => cb,
            Err(e) => {
                self.set_status(format!("Clipboard unavailable: {e}"));
                return;
            }
        };

        // 1. Image files copied in a file manager (CF_HDROP / text/uri-list).
        if let Ok(paths) = clipboard.get().file_list() {
            let files: Vec<Vec<u8>> = paths.iter().filter_map(|p| read_image_file(p)).collect();
            if !files.is_empty() && self.add_image_files(ctx, files, center) {
                return;
            }
        }

        // 2. Raw image on the clipboard.
        if let Ok(img) = clipboard.get_image() {
            let Some(rgba) = image::RgbaImage::from_raw(
                img.width as u32,
                img.height as u32,
                img.bytes.into_owned(),
            ) else {
                self.set_status("Clipboard image has an unexpected size");
                return;
            };
            let mut png = Vec::new();
            let mut cursor = std::io::Cursor::new(&mut png);
            match image::DynamicImage::ImageRgba8(rgba)
                .write_to(&mut cursor, image::ImageFormat::Png)
            {
                Ok(()) => {
                    let before = self.canvas.clone();
                    if self.add_image_bytes(ctx, &png, center) {
                        self.push_undo(before);
                        self.selected.clear();
                    }
                }
                Err(e) => self.set_status(format!("Could not encode clipboard image: {e}")),
            }
            return;
        }

        // 3. Text: maybe a path / file URI to an image, otherwise a text block.
        match clipboard.get_text() {
            Ok(text) if !text.trim().is_empty() => {
                let mut candidates: Vec<PathBuf> = Vec::new();
                let trimmed = text.trim();
                if !trimmed.contains('\n') {
                    if let Some(p) = parse_uri_path(trimmed) {
                        candidates.push(p);
                    }
                }
                if candidates.is_empty() {
                    for line in text.lines() {
                        if let Some(p) = parse_uri_path(line) {
                            candidates.push(p);
                        }
                    }
                }
                let files: Vec<Vec<u8>> = candidates
                    .iter()
                    .filter_map(|p| read_image_file(p))
                    .collect();
                if !files.is_empty() && self.add_image_files(ctx, files, center) {
                    return;
                }

                let before = self.canvas.clone();
                let id = self.canvas.alloc_id();
                self.canvas.blocks.push(Block::Text {
                    id,
                    pos: [center[0] - PAD, center[1] - PAD],
                    size: [TEXT_WIDTH, 0.0],
                    text,
                });
                self.push_undo(before);
                self.selected.clear();
                self.dirty = true;
            }
            _ => self.set_status("Clipboard has no image or text"),
        }
    }

    fn handle_dropped(
        &mut self,
        ctx: &egui::Context,
        dropped: Vec<egui::DroppedFile>,
        pointer: Option<Pos2>,
        rect: Rect,
    ) {
        if dropped.is_empty() {
            return;
        }
        let base_screen = pointer.unwrap_or(rect.center());
        let base_world = s2w(base_screen, rect, &self.canvas.camera);
        let mut files: Vec<Vec<u8>> = Vec::new();
        for f in dropped {
            if let Some(path) = &f.path {
                if let Some(bytes) = read_image_file(path) {
                    files.push(bytes);
                } else {
                    self.set_status(format!(
                        "{} is not a supported image",
                        path.file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    ));
                }
            } else if let Some(b) = &f.bytes {
                if image::load_from_memory(b).is_ok() {
                    files.push(b.to_vec());
                }
            }
        }
        self.add_image_files(ctx, files, base_world);
    }

    fn hit_rect(b: &Block, rect: Rect, cam: &Camera) -> Rect {
        let min = w2s(b.pos(), rect, cam);
        let s = b.size();
        let h = if b.is_text() { s[1].max(32.0) } else { s[1] };
        Rect::from_min_size(min, vec2(s[0] * cam.zoom, h * cam.zoom))
    }

    fn screen_rect(b: &Block, rect: Rect, cam: &Camera) -> Rect {
        let min = w2s(b.pos(), rect, cam);
        let s = b.size();
        Rect::from_min_size(min, vec2(s[0] * cam.zoom, s[1] * cam.zoom))
    }

    fn handles(rect: Rect) -> [(Handle, Rect); 8] {
        let c = rect.center();
        let mk = |p: Pos2| Rect::from_center_size(p, Vec2::splat(HANDLE));
        [
            (Handle::NW, mk(rect.left_top())),
            (Handle::N, mk(pos2(c.x, rect.top()))),
            (Handle::NE, mk(rect.right_top())),
            (Handle::E, mk(pos2(rect.right(), c.y))),
            (Handle::SE, mk(rect.right_bottom())),
            (Handle::S, mk(pos2(c.x, rect.bottom()))),
            (Handle::SW, mk(rect.left_bottom())),
            (Handle::W, mk(pos2(rect.left(), c.y))),
        ]
    }

    /// Returns the (topmost selected image, handle) under the pointer. Handles are
    /// only live when every selected block is an image.
    fn handle_at(&self, p: Pos2, rect: Rect) -> Option<(u64, Handle)> {
        if !self.selection_is_images_only() {
            return None;
        }
        for b in self.canvas.blocks.iter().rev() {
            if !matches!(b, Block::Image { .. }) || !self.is_selected(b.id()) {
                continue;
            }
            let r = Self::screen_rect(b, rect, &self.canvas.camera);
            for (h, hr) in Self::handles(r) {
                if hr.expand(4.0).contains(p) {
                    return Some((b.id(), h));
                }
            }
        }
        None
    }

    fn block_at(&self, p: Pos2, rect: Rect) -> Option<u64> {
        for b in self.canvas.blocks.iter().rev() {
            if Self::hit_rect(b, rect, &self.canvas.camera).contains(p) {
                return Some(b.id());
            }
        }
        None
    }

    fn drag_is_none(&self) -> bool {
        matches!(self.drag, Drag::None)
    }

    // ------------------------------------------------------------------ sidebar

    fn sidebar_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let current_camera = self.canvas.camera;
        let hover_pos = ctx.pointer_hover_pos();

        ui.add_space(2.0);
        let mut toggle_menu = false;
        let mut menu_anchor = self.canvas_menu_anchor;
        let mut commit_canvas_rename_now = false;
        let mut cancel_canvas_rename_now = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let right_w = 68.0;
            let name_w = (ui.available_width() - right_w).max(60.0);
            if self.canvas_renaming == Some(self.project.active) {
                let edit_rect = Rect::from_min_size(ui.cursor().min, vec2(name_w, 28.0));
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(edit_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                let edit_id = Id::new("canvas_top_rename");
                let had_focus_req = self.canvas_rename_focus;
                let resp = child.add(
                    egui::TextEdit::singleline(&mut self.canvas_rename_buf)
                        .id(edit_id)
                        .frame(egui::Frame::NONE)
                        .margin(Margin::symmetric(4, 5))
                        .font(theme::medium(13.5))
                        .text_color(theme::TEXT)
                        .desired_width(name_w - 8.0),
                );
                if self.canvas_rename_focus {
                    if let Some(mut state) = egui::text_edit::TextEditState::load(&ctx, edit_id) {
                        let len = self.canvas_rename_buf.chars().count();
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(len),
                            )));
                        state.store(&ctx, edit_id);
                    }
                    resp.request_focus();
                    self.canvas_rename_focus = false;
                }
                let esc_now = ui.input(|i| i.key_pressed(Key::Escape));
                let enter_now = ui.input(|i| i.key_pressed(Key::Enter));
                if esc_now {
                    cancel_canvas_rename_now = true;
                } else if enter_now || (resp.lost_focus() && !had_focus_req) {
                    commit_canvas_rename_now = true;
                }
            } else {
                let current_name = self
                    .project
                    .active_entry()
                    .map(|e| e.name.clone())
                    .unwrap_or_default();
                let (rect, resp) = ui.allocate_exact_size(vec2(name_w, 28.0), Sense::click());
                if resp.hovered() || self.canvas_menu_open {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius::same(7),
                        if self.canvas_menu_open {
                            theme::HOVER
                        } else {
                            theme::HOVER_FAINT
                        },
                    );
                }
                let shown = elide_text(
                    ui.painter(),
                    &current_name,
                    theme::medium(13.5),
                    (name_w - 24.0).max(20.0),
                );
                ui.painter().text(
                    pos2(rect.left() + 6.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    shown,
                    theme::medium(13.5),
                    theme::TEXT,
                );
                let c = pos2(rect.right() - 12.0, rect.center().y);
                ui.painter().line_segment(
                    [c + vec2(-3.0, -1.8), c + vec2(0.0, 1.5)],
                    Stroke::new(1.4, theme::TEXT_MUTED),
                );
                ui.painter().line_segment(
                    [c + vec2(0.0, 1.5), c + vec2(3.0, -1.8)],
                    Stroke::new(1.4, theme::TEXT_MUTED),
                );
                if resp.clicked() {
                    toggle_menu = true;
                    menu_anchor = rect.left_bottom() + vec2(0.0, 4.0);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let search_resp = top_icon_button(ui, TopIcon::Search, self.search.open);
                if search_resp
                    .on_hover_text("Jump to… (Ctrl+F or Space Space)")
                    .clicked()
                {
                    if self.search.open {
                        self.search.close();
                    } else {
                        self.settings_open = false;
                        self.search.open();
                    }
                }
                let plus_resp = top_icon_button(ui, TopIcon::Plus, false);
                if plus_resp
                    .on_hover_text("Save the current view as a checkpoint (Ctrl+B)")
                    .clicked()
                {
                    self.add_checkpoint();
                }
            });
        });
        if toggle_menu {
            self.canvas_menu_open = !self.canvas_menu_open;
            if self.canvas_menu_open {
                self.canvas_menu_anchor = menu_anchor;
                self.canvas_menu_just_opened = true;
                self.settings_open = false;
            }
        }
        if cancel_canvas_rename_now {
            self.cancel_canvas_rename();
        }
        if commit_canvas_rename_now {
            self.commit_canvas_rename();
        }

        if self.canvas_menu_open {
            self.canvas_menu_ui(&ctx);
        }

        ui.add_space(8.0);
        let list_height = (ui.available_height() - 38.0).max(80.0);

        let mut snap_to: Option<u64> = None;
        let mut delete_id: Option<u64> = None;
        let mut start_rename_id: Option<u64> = None;
        let mut commit_rename_now = false;
        let mut cancel_rename_now = false;

        egui::ScrollArea::vertical()
            .id_salt("checkpoints_scroll")
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let ids: Vec<u64> = self.canvas.checkpoints.iter().map(|c| c.id).collect();
                for cp_id in ids {
                    let Some((name, cam)) = self
                        .canvas
                        .checkpoints
                        .iter()
                        .find(|c| c.id == cp_id)
                        .map(|c| (c.name.clone(), c.camera))
                    else {
                        continue;
                    };
                    let width = ui.available_width();
                    let (row_rect, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                    let row_hovered = hover_pos.map_or(false, |p| row_rect.contains(p));
                    let is_active = cam == current_camera;
                    let is_renaming = self.renaming == Some(cp_id);
                    if row_hovered || is_renaming || is_active {
                        ui.painter().rect_filled(
                            row_rect,
                            CornerRadius::same(6),
                            if is_renaming {
                                theme::SURFACE
                            } else {
                                theme::HOVER
                            },
                        );
                    }
                    if is_active && !is_renaming {
                        let bar = Rect::from_min_size(
                            pos2(row_rect.left(), row_rect.top() + 7.0),
                            vec2(2.5, row_rect.height() - 14.0),
                        );
                        ui.painter()
                            .rect_filled(bar, CornerRadius::same(2), theme::accent());
                    }

                    if is_renaming {
                        let edit_rect = Rect::from_min_max(
                            pos2(row_rect.left() + 10.0, row_rect.top() + 3.0),
                            pos2(row_rect.right() - 8.0, row_rect.bottom() - 3.0),
                        );
                        let had_focus_req = self.rename_focus;
                        let mut child = ui.new_child(
                            UiBuilder::new()
                                .max_rect(edit_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        let resp = child.add(
                            egui::TextEdit::singleline(&mut self.rename_buf)
                                .id(Id::new(("rename_cp", cp_id)))
                                .frame(egui::Frame::NONE)
                                .margin(Margin::symmetric(0, 0))
                                .font(theme::regular(13.5))
                                .text_color(theme::TEXT)
                                .desired_width(edit_rect.width()),
                        );
                        if self.rename_focus {
                            let edit_id = Id::new(("rename_cp", cp_id));
                            if let Some(mut state) =
                                egui::text_edit::TextEditState::load(&ctx, edit_id)
                            {
                                let len = self.rename_buf.chars().count();
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::two(
                                        egui::text::CCursor::new(0),
                                        egui::text::CCursor::new(len),
                                    )));
                                state.store(&ctx, edit_id);
                            }
                            resp.request_focus();
                            self.rename_focus = false;
                        }
                        let esc_now = ui.input(|i| i.key_pressed(Key::Escape));
                        let enter_now = ui.input(|i| i.key_pressed(Key::Enter));
                        if esc_now {
                            cancel_rename_now = true;
                        } else if enter_now || (resp.lost_focus() && !had_focus_req) {
                            commit_rename_now = true;
                        }
                    } else {
                        ui.painter().text(
                            pos2(
                                row_rect.left() + if is_active { 11.0 } else { 10.0 },
                                row_rect.center().y,
                            ),
                            Align2::LEFT_CENTER,
                            &name,
                            theme::regular(13.5),
                            theme::TEXT,
                        );
                        let click_rect = Rect::from_min_max(
                            row_rect.left_top(),
                            pos2(row_rect.right() - 30.0, row_rect.bottom()),
                        );
                        let row_resp =
                            ui.interact(click_rect, Id::new(("cp_row", cp_id)), Sense::click());
                        if row_resp.clicked() {
                            snap_to = Some(cp_id);
                        }
                        if row_resp.double_clicked() {
                            start_rename_id = Some(cp_id);
                        }
                        if row_hovered {
                            let del_rect = Rect::from_center_size(
                                pos2(row_rect.right() - 16.0, row_rect.center().y),
                                vec2(22.0, 22.0),
                            );
                            let del_resp =
                                ui.interact(del_rect, Id::new(("cp_del", cp_id)), Sense::click());
                            let del_hover = del_resp.hovered();
                            if del_hover {
                                ui.painter().rect_filled(
                                    del_rect,
                                    CornerRadius::same(5),
                                    theme::SURFACE,
                                );
                            }
                            ui.painter().text(
                                del_rect.center(),
                                Align2::CENTER_CENTER,
                                "×",
                                theme::regular(14.5),
                                if del_hover {
                                    theme::TEXT
                                } else {
                                    theme::TEXT_MUTED
                                },
                            );
                            if del_resp.clicked() {
                                delete_id = Some(cp_id);
                            }
                        }
                    }
                }
                ui.add_space(6.0);
            });

        if let Some(id) = snap_to {
            if let Some(cp) = self.canvas.checkpoints.iter().find(|c| c.id == id) {
                self.canvas.camera = cp.camera;
                self.dirty = true;
            }
        }
        if let Some(id) = delete_id {
            self.delete_checkpoint(id);
        }
        if let Some(id) = start_rename_id {
            self.start_rename(id);
        }
        if cancel_rename_now {
            self.cancel_rename();
        }
        if commit_rename_now {
            self.commit_rename();
        }

        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            let resp = top_icon_button(ui, TopIcon::Settings, self.settings_open);
            if resp.on_hover_text("Settings").clicked() {
                self.settings_open = !self.settings_open;
                if self.settings_open {
                    self.settings_just_opened = true;
                    self.canvas_menu_open = false;
                }
            }
        });
    }

    fn settings_ui(&mut self, ctx: &egui::Context) {
        let current = theme::accent_rgb();
        let mut new_accent: Option<[u8; 3]> = None;
        let area = egui::Area::new(Id::new("atlas_settings"))
            .order(egui::Order::Foreground)
            .anchor(Align2::LEFT_BOTTOM, vec2(14.0, -48.0))
            .movable(false);
        let resp = area.show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(252.0);
                    ui.label(
                        egui::RichText::new("Settings")
                            .font(theme::semibold(14.5))
                            .color(theme::TEXT),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Accent color")
                            .font(theme::regular(12.0))
                            .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (name, rgb) in theme::ACCENT_PRESETS {
                            let (rect, swatch) =
                                ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                            let color = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                            let selected = current == rgb;
                            if swatch.hovered() {
                                ui.painter()
                                    .circle_filled(rect.center(), 12.0, theme::HOVER);
                            }
                            ui.painter().circle_filled(rect.center(), 8.0, color);
                            if selected {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    11.0,
                                    Stroke::new(1.6, theme::TEXT),
                                );
                            } else if swatch.hovered() {
                                ui.painter().circle_stroke(
                                    rect.center(),
                                    10.0,
                                    Stroke::new(1.0, theme::BORDER_STRONG),
                                );
                            }
                            if swatch.on_hover_text(name).clicked() {
                                new_accent = Some(rgb);
                            }
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Custom")
                                .font(theme::regular(12.5))
                                .color(theme::TEXT_MUTED),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut c = theme::accent();
                            if ui.color_edit_button_srgba(&mut c).changed() {
                                new_accent = Some([c.r(), c.g(), c.b()]);
                            }
                        });
                    });
                });
        });
        let pressed = ctx.input(|i| i.pointer.any_pressed());
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let just_opened = self.settings_just_opened;
        self.settings_just_opened = false;
        if esc {
            self.settings_open = false;
        } else if pressed && !just_opened {
            if let Some(p) = ctx.pointer_latest_pos() {
                if !resp.response.rect.contains(p) {
                    self.settings_open = false;
                }
            }
        }
        if let Some(rgb) = new_accent {
            if self.project.accent != rgb {
                self.project.accent = rgb;
                theme::set_accent_rgb(rgb);
                theme::apply_accent_visuals(ctx);
                if let Err(e) = storage::save_project(&self.workspace, &self.project) {
                    self.set_status(format!("Settings save failed: {e}"));
                }
            }
        }
    }

    fn canvas_menu_ui(&mut self, ctx: &egui::Context) {
        let anchor = self.canvas_menu_anchor;
        let entries: Vec<(u64, String)> = self
            .project
            .canvases
            .iter()
            .map(|c| (c.id, c.name.clone()))
            .collect();
        let active = self.project.active;
        let can_delete = entries.len() > 1;

        let mut switch_to: Option<u64> = None;
        let mut start_rename: Option<(u64, String)> = None;
        let mut delete_req: Option<u64> = None;
        let mut create_new = false;
        let mut commit_rename = false;
        let mut cancel_rename = false;
        let mut close = false;

        let area = egui::Area::new(Id::new("atlas_canvas_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(anchor)
            .movable(false);
        let response = area.show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(222.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (id, name) in entries {
                        let is_renaming = self.canvas_renaming == Some(id);
                        let width = ui.available_width();
                        if is_renaming {
                            let (row, _) =
                                ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
                            ui.painter()
                                .rect_filled(row, CornerRadius::same(6), theme::HOVER);
                            let edit_rect = Rect::from_min_max(
                                pos2(row.left() + 8.0, row.top() + 4.0),
                                pos2(row.right() - 8.0, row.bottom() - 4.0),
                            );
                            let had_focus_req = self.canvas_rename_focus;
                            let mut child = ui.new_child(
                                UiBuilder::new()
                                    .max_rect(edit_rect)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            let edit_id = Id::new(("canvas_row_rename", id));
                            let resp = child.add(
                                egui::TextEdit::singleline(&mut self.canvas_rename_buf)
                                    .id(edit_id)
                                    .frame(egui::Frame::NONE)
                                    .margin(Margin::symmetric(0, 0))
                                    .font(theme::regular(13.5))
                                    .text_color(theme::TEXT)
                                    .desired_width(edit_rect.width()),
                            );
                            if self.canvas_rename_focus {
                                if let Some(mut state) =
                                    egui::text_edit::TextEditState::load(ctx, edit_id)
                                {
                                    let len = self.canvas_rename_buf.chars().count();
                                    state.cursor.set_char_range(Some(
                                        egui::text::CCursorRange::two(
                                            egui::text::CCursor::new(0),
                                            egui::text::CCursor::new(len),
                                        ),
                                    ));
                                    state.store(ctx, edit_id);
                                }
                                resp.request_focus();
                                self.canvas_rename_focus = false;
                            }
                            let esc_now = ui.input(|i| i.key_pressed(Key::Escape));
                            let enter_now = ui.input(|i| i.key_pressed(Key::Enter));
                            if esc_now {
                                cancel_rename = true;
                            } else if enter_now || (resp.lost_focus() && !had_focus_req) {
                                commit_rename = true;
                            }
                            continue;
                        }
                        let (row, _row_bg) =
                            ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                        let row_hovered = ui
                            .ctx()
                            .pointer_hover_pos()
                            .map_or(false, |p| row.contains(p));
                        if row_hovered || id == active {
                            ui.painter().rect_filled(
                                row,
                                CornerRadius::same(6),
                                if row_hovered {
                                    theme::HOVER
                                } else {
                                    theme::HOVER_FAINT
                                },
                            );
                        }
                        if id == active {
                            let bar = Rect::from_min_size(
                                pos2(row.left(), row.top() + 7.0),
                                vec2(2.5, row.height() - 14.0),
                            );
                            ui.painter()
                                .rect_filled(bar, CornerRadius::same(2), theme::accent());
                        }
                        let shown = elide_text(
                            ui.painter(),
                            &name,
                            theme::regular(13.5),
                            (width - 64.0).max(40.0),
                        );
                        ui.painter().text(
                            pos2(row.left() + 11.0, row.center().y),
                            Align2::LEFT_CENTER,
                            shown,
                            theme::regular(13.5),
                            if id == active {
                                theme::TEXT
                            } else {
                                theme::TEXT
                            },
                        );
                        let row_click_rect = Rect::from_min_max(
                            row.left_top(),
                            pos2(row.right() - 56.0, row.bottom()),
                        );
                        let row_resp = ui.interact(
                            row_click_rect,
                            Id::new(("canvas_row_click", id)),
                            Sense::click(),
                        );
                        if row_hovered {
                            let del_rect = Rect::from_center_size(
                                pos2(row.right() - 16.0, row.center().y),
                                vec2(22.0, 22.0),
                            );
                            let ren_rect = Rect::from_center_size(
                                pos2(row.right() - 40.0, row.center().y),
                                vec2(22.0, 22.0),
                            );
                            if can_delete {
                                let del_resp = ui.interact(
                                    del_rect,
                                    Id::new(("canvas_row_del", id)),
                                    Sense::click(),
                                );
                                if del_resp.hovered() {
                                    ui.painter().rect_filled(
                                        del_rect,
                                        CornerRadius::same(5),
                                        theme::SURFACE,
                                    );
                                }
                                ui.painter().text(
                                    del_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "×",
                                    theme::regular(14.5),
                                    if del_resp.hovered() {
                                        theme::TEXT
                                    } else {
                                        theme::TEXT_MUTED
                                    },
                                );
                                if del_resp.clicked() {
                                    delete_req = Some(id);
                                }
                            }
                            let ren_resp = ui.interact(
                                ren_rect,
                                Id::new(("canvas_row_ren", id)),
                                Sense::click(),
                            );
                            if ren_resp.hovered() {
                                ui.painter().rect_filled(
                                    ren_rect,
                                    CornerRadius::same(5),
                                    theme::SURFACE,
                                );
                            }
                            let rc = ren_rect.center();
                            let rcol = if ren_resp.hovered() {
                                theme::TEXT
                            } else {
                                theme::TEXT_MUTED
                            };
                            ui.painter().line_segment(
                                [rc + vec2(-4.0, 4.0), rc + vec2(3.2, -3.2)],
                                Stroke::new(1.3, rcol),
                            );
                            ui.painter().line_segment(
                                [rc + vec2(1.9, -4.2), rc + vec2(4.2, -1.9)],
                                Stroke::new(1.3, rcol),
                            );
                            if ren_resp.clicked() {
                                start_rename = Some((id, name.clone()));
                            }
                        }
                        if row_resp.double_clicked() {
                            switch_to = None;
                            start_rename = Some((id, name.clone()));
                        } else if row_resp.clicked()
                            && delete_req.is_none()
                            && start_rename.is_none()
                        {
                            switch_to = Some(id);
                        }
                    }
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(sep_rect, CornerRadius::ZERO, theme::BORDER);
                    ui.add_space(2.0);
                    let (new_rect, new_resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                    if new_resp.hovered() {
                        ui.painter()
                            .rect_filled(new_rect, CornerRadius::same(6), theme::HOVER);
                    }
                    ui.painter().text(
                        pos2(new_rect.left() + 11.0, new_rect.center().y),
                        Align2::LEFT_CENTER,
                        "+  New canvas",
                        theme::regular(13.5),
                        theme::TEXT,
                    );
                    if new_resp.clicked() {
                        create_new = true;
                    }
                });
        });

        let pressed = ctx.input(|i| i.pointer.any_pressed());
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        let just_opened = self.canvas_menu_just_opened;
        self.canvas_menu_just_opened = false;
        if esc {
            close = true;
        }
        if pressed && !just_opened {
            if let Some(p) = ctx.pointer_latest_pos() {
                if !response.response.rect.contains(p) {
                    close = true;
                }
            }
        }

        if cancel_rename {
            self.cancel_canvas_rename();
            close = true;
        }
        if commit_rename {
            self.commit_canvas_rename();
            close = true;
        }
        if let Some((id, name)) = start_rename {
            self.canvas_renaming = Some(id);
            self.canvas_rename_buf = name;
            self.canvas_rename_focus = true;
        }
        if let Some(id) = delete_req {
            self.canvas_menu_open = false;
            if can_delete {
                self.canvas_delete_confirm = Some(id);
            } else {
                self.set_status("Cannot delete the last canvas");
            }
        }
        if let Some(id) = switch_to {
            self.switch_canvas(id);
        }
        if create_new {
            self.create_new_canvas();
        }
        if close {
            self.canvas_menu_open = false;
            self.canvas_renaming = None;
            self.canvas_rename_buf.clear();
            self.canvas_rename_focus = false;
        }
    }

    // ------------------------------------------------------------------ canvas

    fn draw_grid(painter: &egui::Painter, rect: Rect, cam: &Camera) {
        let zoom = cam.zoom;
        let mut spacing = GRID;
        while spacing * zoom < 16.0 {
            spacing *= 2.0;
        }
        let wmin = s2w(rect.left_top(), rect, cam);
        let wmax = s2w(rect.right_bottom(), rect, cam);
        let x0 = (wmin[0] / spacing).ceil() * spacing;
        let y0 = (wmin[1] / spacing).ceil() * spacing;
        let mut x = x0;
        while x <= wmax[0] {
            let mut y = y0;
            while y <= wmax[1] {
                let p = w2s([x, y], rect, cam);
                painter.rect_filled(
                    Rect::from_center_size(p, Vec2::splat(2.0)),
                    CornerRadius::same(1),
                    theme::GRID_DOT,
                );
                y += spacing;
            }
            x += spacing;
        }
    }

    fn canvas_ui(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let ctx = ui.ctx().clone();
        let modal_open = self.canvas_delete_confirm.is_some();

        let pointer = ui.input(|i| i.pointer.latest_pos());
        let pointer_in_canvas = pointer.map_or(false, |p| rect.contains(p));
        let (
            primary_pressed,
            primary_down,
            middle_pressed,
            middle_down,
            zoom_delta,
            esc,
            delete_key,
            undo_key,
            redo_key,
            paste_key,
            space_press,
            wheel_line_y,
            wheel_point_y,
            shift_held,
            space_down,
            secondary_clicked,
            secondary_pressed,
            time,
            dropped,
            hovered_files,
        ) = ui.input(|i| {
            // Raw wheel events, not egui's smoothed wheel delta, so zoom is immediate.
            let mut line_y = 0.0f32;
            let mut point_y = 0.0f32;
            for e in &i.events {
                if let egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } = e
                {
                    if !(modifiers.ctrl || modifiers.command) {
                        match unit {
                            egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => {
                                line_y += delta.y;
                            }
                            egui::MouseWheelUnit::Point => point_y += delta.y,
                        }
                    }
                }
            }
            let shift = i.modifiers.shift
                || i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::PointerButton { button: egui::PointerButton::Primary, pressed: true, modifiers, .. }
                            if modifiers.shift
                    )
                });
            let space = i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { key: Key::Space, pressed: true, repeat: false, modifiers, .. }
                        if !(modifiers.ctrl || modifiers.command || modifiers.alt)
                )
            });
            let space_down = i.key_down(Key::Space)
                && !(i.modifiers.ctrl || i.modifiers.command || i.modifiers.alt);
            let secondary_clicked = i.pointer.secondary_clicked();
            let secondary_pressed = i.pointer.button_pressed(egui::PointerButton::Secondary);
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.button_pressed(egui::PointerButton::Middle),
                i.pointer.button_down(egui::PointerButton::Middle),
                i.zoom_delta(),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                // Shortcuts are matched on the key event's own modifiers: egui 0.35's
                // `InputState::modifiers` can lag behind when key events span frames.
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { key: Key::Z, pressed: true, modifiers, .. }
                            if (modifiers.ctrl || modifiers.command) && !modifiers.shift
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { key: Key::Z, pressed: true, modifiers, .. }
                            if (modifiers.ctrl || modifiers.command) && modifiers.shift
                    ) || matches!(
                        e,
                        egui::Event::Key { key: Key::Y, pressed: true, modifiers, .. }
                            if modifiers.ctrl || modifiers.command
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { key: Key::V, pressed: true, modifiers, .. }
                            if modifiers.ctrl || modifiers.command
                    )
                }),
                space,
                line_y,
                point_y,
                shift,
                space_down,
                secondary_clicked,
                secondary_pressed,
                i.time,
                i.raw.dropped_files.clone(),
                i.raw.hovered_files.clone(),
            )
        });
        let primary_clicked = ui.input(|i| i.pointer.primary_clicked());

        if !dropped.is_empty() {
            self.handle_dropped(&ctx, dropped, pointer, rect);
        }

        // Global shortcuts (not while typing, renaming, searching, or in a modal).
        if self.editing.is_none() && self.renaming.is_none() && !self.search.open && !modal_open {
            if undo_key {
                self.undo();
            }
            if redo_key {
                self.redo();
            }
            if delete_key && !self.selected.is_empty() {
                let before = self.canvas.clone();
                let selected = self.selected.clone();
                self.canvas.blocks.retain(|b| !selected.contains(&b.id()));
                if !self.canvas.content_eq(&before) {
                    self.push_undo(before);
                    self.dirty = true;
                }
                self.selected.clear();
            }
            if paste_key {
                let center = match pointer {
                    Some(p) if rect.contains(p) => s2w(p, rect, &self.canvas.camera),
                    _ => self.canvas.camera.center,
                };
                self.paste_from_clipboard(&ctx, center);
            }
            if space_press {
                let now = Instant::now();
                let double = self.last_space.map_or(false, |t| {
                    now.duration_since(t).as_secs_f32() < SPACE_DOUBLE_TIME
                });
                if double {
                    self.last_space = None;
                    self.settings_open = false;
                    self.search.open();
                } else {
                    self.last_space = Some(now);
                }
            }
        }

        // Scroll / pinch zoom around the pointer.
        if pointer_in_canvas
            && self.editing.is_none()
            && self.renaming.is_none()
            && !self.search.open
            && !modal_open
        {
            let mut factor = 1.0f32;
            if (zoom_delta - 1.0).abs() > 1e-4 {
                factor *= zoom_delta;
            }
            if wheel_line_y.abs() > 0.001 {
                factor *= (wheel_line_y * 0.13).exp();
            }
            if wheel_point_y.abs() > 0.01 {
                factor *= (wheel_point_y * 0.0028).exp();
            }
            if (factor - 1.0).abs() > 1e-5 {
                if let Some(p) = pointer {
                    let before = s2w(p, rect, &self.canvas.camera);
                    let new_zoom = (self.canvas.camera.zoom * factor).clamp(0.12, 6.0);
                    let c = rect.center();
                    self.canvas.camera.zoom = new_zoom;
                    self.canvas.camera.center = [
                        before[0] - (p.x - c.x) / new_zoom,
                        before[1] - (p.y - c.y) / new_zoom,
                    ];
                    self.dirty = true;
                }
            }
        }

        // While editing: close on Escape or a click outside the editing block.
        let mut just_closed_edit = false;
        if let Some(id) = self.editing {
            if esc {
                self.commit_edit();
                just_closed_edit = true;
            } else if primary_pressed || secondary_pressed {
                let inside = pointer.map_or(false, |p| {
                    self.canvas
                        .blocks
                        .iter()
                        .find(|b| b.id() == id)
                        .map_or(false, |b| {
                            Self::hit_rect(b, rect, &self.canvas.camera)
                                .expand(6.0)
                                .contains(p)
                        })
                        || self.link_ac.popup_rect.map_or(false, |r| r.contains(p))
                });
                if !inside {
                    self.commit_edit();
                    just_closed_edit = true;
                }
            }
        }

        if !just_closed_edit
            && self.editing.is_none()
            && self.renaming.is_none()
            && !self.search.open
            && !modal_open
            && self.ctx_menu.is_none()
            && secondary_clicked
            && self.drag_is_none()
        {
            if let Some(p) = pointer {
                if rect.contains(p) {
                    self.ctx_menu = Some(pos2(p.x + 2.0, p.y + 2.0));
                    self.ctx_menu_just_opened = true;
                    self.last_click = None;
                }
            }
        }

        if !just_closed_edit
            && self.editing.is_none()
            && !self.search.open
            && !modal_open
            && self.ctx_menu.is_none()
        {
            if esc && self.renaming.is_none() {
                self.selected.clear();
                self.last_click = None;
            }

            let current_drag = self.drag.clone();
            match current_drag {
                Drag::Pan {
                    mut last_screen,
                    start_screen,
                    mut moved,
                    primary,
                    space_pan,
                } => {
                    if primary_down || middle_down {
                        if let Some(p) = pointer {
                            let d = p - last_screen;
                            let z = self.canvas.camera.zoom;
                            self.canvas.camera.center[0] -= d.x / z;
                            self.canvas.camera.center[1] -= d.y / z;
                            last_screen = p;
                            if (p - start_screen).length() > CLICK_SLOP {
                                moved = true;
                            }
                            self.drag = Drag::Pan {
                                last_screen,
                                start_screen,
                                moved,
                                primary,
                                space_pan,
                            };
                            self.dirty = true;
                        }
                    } else {
                        let p = pointer.unwrap_or(last_screen);
                        if primary && !space_pan {
                            if !moved {
                                let double = self.last_click.map_or(false, |c| {
                                    c.hit.is_none()
                                        && (time - c.at) < DOUBLE_CLICK_TIME as f64
                                        && c.pos.distance(p) <= DOUBLE_CLICK_DIST
                                });
                                if double {
                                    self.last_click = None;
                                    let world = s2w(p, rect, &self.canvas.camera);
                                    self.create_text_at(world);
                                } else {
                                    self.last_click = Some(ClickRecord {
                                        hit: None,
                                        pos: p,
                                        at: time,
                                    });
                                }
                            } else {
                                self.last_click = None;
                            }
                        } else if space_pan {
                            self.last_click = None;
                        }
                        self.drag = Drag::None;
                    }
                }
                Drag::Move {
                    id,
                    origins,
                    start_screen,
                    start_pointer,
                    mut moved,
                } => {
                    if primary_down {
                        if let Some(p) = pointer {
                            let world = s2w(p, rect, &self.canvas.camera);
                            let dx = world[0] - start_pointer[0];
                            let dy = world[1] - start_pointer[1];
                            for (bid, opos) in &origins {
                                if let Some(b) =
                                    self.canvas.blocks.iter_mut().find(|b| b.id() == *bid)
                                {
                                    *b.pos_mut() = [opos[0] + dx, opos[1] + dy];
                                }
                            }
                            if (p - start_screen).length() > CLICK_SLOP {
                                moved = true;
                            }
                            self.drag = Drag::Move {
                                id,
                                origins,
                                start_screen,
                                start_pointer,
                                moved,
                            };
                            self.dirty = true;
                        }
                    } else {
                        let p = pointer.unwrap_or(start_screen);
                        if !moved {
                            let double = self.last_click.map_or(false, |c| {
                                c.hit == Some(id)
                                    && (time - c.at) < DOUBLE_CLICK_TIME as f64
                                    && c.pos.distance(p) <= DOUBLE_CLICK_DIST
                            });
                            if double {
                                self.last_click = None;
                                let is_text = self
                                    .canvas
                                    .blocks
                                    .iter()
                                    .find(|b| b.id() == id)
                                    .map_or(false, |b| b.is_text());
                                if is_text {
                                    self.start_edit(id);
                                }
                            } else {
                                self.last_click = Some(ClickRecord {
                                    hit: Some(id),
                                    pos: p,
                                    at: time,
                                });
                            }
                        } else {
                            self.last_click = None;
                        }
                        if let Some(before) = self.drag_before.take() {
                            if !self.canvas.content_eq(&before) {
                                self.push_undo(before);
                            }
                        }
                        self.drag = Drag::None;
                    }
                }
                Drag::Resize {
                    id,
                    handle,
                    targets,
                    start_pointer,
                } => {
                    if primary_down {
                        if let Some(p) = pointer {
                            let world = s2w(p, rect, &self.canvas.camera);
                            let dx = world[0] - start_pointer[0];
                            let dy = world[1] - start_pointer[1];
                            let (sx, sy) = match handle {
                                Handle::E => (1.0, 0.0),
                                Handle::W => (-1.0, 0.0),
                                Handle::S => (0.0, 1.0),
                                Handle::N => (0.0, -1.0),
                                Handle::SE => (1.0, 1.0),
                                Handle::SW => (-1.0, 1.0),
                                Handle::NE => (1.0, -1.0),
                                Handle::NW => (-1.0, -1.0),
                            };
                            let Some((_, _dragged_pos, dragged_size)) =
                                targets.iter().find(|(tid, _, _)| *tid == id)
                            else {
                                self.drag = Drag::None;
                                return;
                            };
                            let start_size = *dragged_size;
                            let fx = if sx != 0.0 {
                                (start_size[0] + sx * dx) / start_size[0]
                            } else {
                                f32::NAN
                            };
                            let fy = if sy != 0.0 {
                                (start_size[1] + sy * dy) / start_size[1]
                            } else {
                                f32::NAN
                            };
                            let mut scale = match (fx.is_nan(), fy.is_nan()) {
                                (true, false) => fy,
                                (false, true) => fx,
                                _ => {
                                    if (fx - 1.0).abs() >= (fy - 1.0).abs() {
                                        fx
                                    } else {
                                        fy
                                    }
                                }
                            };
                            if !scale.is_finite() {
                                scale = 1.0;
                            }
                            let min_scale =
                                (MIN_WORLD_SIZE / start_size[0].min(start_size[1])).max(0.02);
                            scale = scale.max(min_scale);

                            let mut new_rects: Vec<(u64, [f32; 2], [f32; 2])> =
                                Vec::with_capacity(targets.len());
                            for (tid, tpos, tsize) in &targets {
                                if *tid == id {
                                    let new_w = tsize[0] * scale;
                                    let new_h = tsize[1] * scale;
                                    let mut pos = *tpos;
                                    if sx > 0.0 {
                                        pos[0] = tpos[0];
                                    } else if sx < 0.0 {
                                        pos[0] = tpos[0] + tsize[0] - new_w;
                                    } else {
                                        pos[0] = tpos[0] + (tsize[0] - new_w) * 0.5;
                                    }
                                    if sy > 0.0 {
                                        pos[1] = tpos[1];
                                    } else if sy < 0.0 {
                                        pos[1] = tpos[1] + tsize[1] - new_h;
                                    } else {
                                        pos[1] = tpos[1] + (tsize[1] - new_h) * 0.5;
                                    }
                                    new_rects.push((*tid, pos, [new_w, new_h]));
                                } else {
                                    // Other selected images scale by the same factor around their centers.
                                    let new_w = tsize[0] * scale;
                                    let new_h = tsize[1] * scale;
                                    let pos = [
                                        tpos[0] + (tsize[0] - new_w) * 0.5,
                                        tpos[1] + (tsize[1] - new_h) * 0.5,
                                    ];
                                    new_rects.push((*tid, pos, [new_w, new_h]));
                                }
                            }
                            for (tid, pos, size) in new_rects {
                                if let Some(b) =
                                    self.canvas.blocks.iter_mut().find(|b| b.id() == tid)
                                {
                                    *b.pos_mut() = pos;
                                    *b.size_mut() = size;
                                }
                            }
                            self.dirty = true;
                        }
                    } else {
                        if let Some(before) = self.drag_before.take() {
                            if !self.canvas.content_eq(&before) {
                                self.push_undo(before);
                            }
                        }
                        self.drag = Drag::None;
                    }
                }
                Drag::BoxSelect { start, current } => {
                    if primary_down {
                        if let Some(p) = pointer {
                            self.drag = Drag::BoxSelect { start, current: p };
                        }
                    } else {
                        let p = pointer.unwrap_or(current);
                        let r = Rect::from_two_pos(start, p);
                        if r.width() >= 3.0 || r.height() >= 3.0 {
                            let hits: Vec<u64> = self
                                .canvas
                                .blocks
                                .iter()
                                .filter(|b| {
                                    Self::hit_rect(b, rect, &self.canvas.camera).intersects(r)
                                })
                                .map(|b| b.id())
                                .collect();
                            self.selected = hits;
                        }
                        self.last_click = None;
                        self.drag = Drag::None;
                    }
                }
                Drag::None => {
                    if middle_pressed && pointer_in_canvas {
                        if let Some(p) = pointer {
                            self.drag = Drag::Pan {
                                last_screen: p,
                                start_screen: p,
                                moved: false,
                                primary: false,
                                space_pan: false,
                            };
                        }
                    } else if primary_pressed {
                        if let Some(p) = pointer {
                            if rect.contains(p) {
                                let world = s2w(p, rect, &self.canvas.camera);
                                if space_down {
                                    // Holding Space: drag pans regardless of what's under the pointer.
                                    self.last_space = None;
                                    self.last_click = None;
                                    self.drag = Drag::Pan {
                                        last_screen: p,
                                        start_screen: p,
                                        moved: false,
                                        primary: true,
                                        space_pan: true,
                                    };
                                } else if let Some((hid, h)) = self.handle_at(p, rect) {
                                    if !self.canvas.z_locked {
                                        let sel = self.selected.clone();
                                        self.raise_blocks(&sel);
                                    }
                                    let targets: Vec<(u64, [f32; 2], [f32; 2])> = self
                                        .selected
                                        .iter()
                                        .filter_map(|sid| {
                                            self.canvas
                                                .blocks
                                                .iter()
                                                .find(|b| {
                                                    b.id() == *sid
                                                        && matches!(b, Block::Image { .. })
                                                })
                                                .map(|b| (*sid, b.pos(), b.size()))
                                        })
                                        .collect();
                                    if !targets.is_empty() {
                                        self.drag_before = Some(self.canvas.clone());
                                        self.drag = Drag::Resize {
                                            id: hid,
                                            handle: h,
                                            targets,
                                            start_pointer: world,
                                        };
                                    }
                                } else {
                                    let hit = self.block_at(p, rect);
                                    match hit {
                                        Some(id) if shift_held => {
                                            self.toggle_selected(id);
                                            self.last_click = None;
                                        }
                                        Some(id) => {
                                            if !self.is_selected(id) {
                                                self.select_only(id);
                                            }
                                            if !self.canvas.z_locked {
                                                let sel = self.selected.clone();
                                                self.raise_blocks(&sel);
                                            }
                                            let origins: Vec<(u64, [f32; 2])> = self
                                                .canvas
                                                .blocks
                                                .iter()
                                                .filter(|b| self.is_selected(b.id()))
                                                .map(|b| (b.id(), b.pos()))
                                                .collect();
                                            self.drag_before = Some(self.canvas.clone());
                                            self.drag = Drag::Move {
                                                id,
                                                origins,
                                                start_screen: p,
                                                start_pointer: world,
                                                moved: false,
                                            };
                                        }
                                        None if shift_held => {
                                            self.last_click = None;
                                            self.drag = Drag::BoxSelect {
                                                start: p,
                                                current: p,
                                            };
                                        }
                                        None => {
                                            self.selected.clear();
                                            self.drag = Drag::Pan {
                                                last_screen: p,
                                                start_screen: p,
                                                moved: false,
                                                primary: true,
                                                space_pan: false,
                                            };
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Cursor feedback.
        if self.editing.is_none() && self.renaming.is_none() && !self.search.open {
            match self.drag {
                Drag::Pan { .. } | Drag::Move { .. } => {
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                }
                Drag::BoxSelect { .. } => {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
                Drag::Resize { handle, .. } => {
                    ctx.set_cursor_icon(handle_cursor(handle));
                }
                Drag::None => {
                    if space_down {
                        ctx.set_cursor_icon(CursorIcon::Grab);
                    } else if let Some(p) = pointer {
                        if rect.contains(p) {
                            if let Some((_, h)) = self.handle_at(p, rect) {
                                ctx.set_cursor_icon(handle_cursor(h));
                            } else {
                                ctx.set_cursor_icon(CursorIcon::Grab);
                            }
                        }
                    }
                }
            }
        }

        // Preload any missing textures before drawing.
        let assets: Vec<String> = self
            .canvas
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Image { asset, .. } => Some(asset.clone()),
                _ => None,
            })
            .collect();
        for a in assets {
            self.ensure_texture(&ctx, &a);
        }

        let cam = self.canvas.camera;
        let zoom = cam.zoom;
        let painter = ui.painter_at(rect);
        Self::draw_grid(&painter, rect, &cam);

        let mut pending_commit_edit = false;
        let mut pending_link: Option<String> = None;
        let canvas_id = self.project.active;
        let block_len = self.canvas.blocks.len();
        for i in 0..block_len {
            let block = self.canvas.blocks[i].clone();
            match block {
                Block::Image {
                    id,
                    pos,
                    size,
                    asset,
                } => {
                    let r = Rect::from_min_size(
                        w2s(pos, rect, &cam),
                        vec2(size[0] * zoom, size[1] * zoom),
                    );
                    let tex_key = Self::tex_key(canvas_id, &asset);
                    if let Some(tex) = self.textures.get(&tex_key) {
                        painter.image(
                            tex.id(),
                            r,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        painter.rect_filled(r, CornerRadius::same(4), theme::SURFACE);
                        painter.text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            "Image missing",
                            theme::regular(13.0),
                            theme::TEXT_MUTED,
                        );
                    }
                    painter.rect_stroke(
                        r,
                        CornerRadius::same(3),
                        Stroke::new(1.0, theme::BORDER_STRONG),
                        StrokeKind::Inside,
                    );
                    if self.is_selected(id) {
                        let ring = r.expand(3.0);
                        painter.rect_stroke(
                            ring,
                            CornerRadius::same(4),
                            Stroke::new(1.5, theme::accent()),
                            StrokeKind::Inside,
                        );
                        if self.selection_is_images_only() {
                            for (_, hr) in Self::handles(r) {
                                painter.rect_filled(hr, CornerRadius::same(2), theme::BG_CANVAS);
                                painter.rect_stroke(
                                    hr,
                                    CornerRadius::same(2),
                                    Stroke::new(1.5, theme::accent()),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                    }
                }
                Block::Text {
                    id,
                    pos,
                    size,
                    text,
                } => {
                    if self.editing == Some(id) {
                        let text_px = 16.0 * zoom;
                        let wrap_px = ((size[0] - 2.0 * PAD).max(40.0)) * zoom;
                        let mut job = egui::text::LayoutJob::simple(
                            text.clone(),
                            FontId::new(text_px, FontFamily::Proportional),
                            theme::TEXT,
                            wrap_px,
                        );
                        job.wrap.max_width = wrap_px;
                        let galley = ui.painter().layout_job(job);
                        let mut h_world = galley.size().y / zoom + 2.0 * PAD;
                        if h_world < 40.0 {
                            h_world = 40.0;
                        }
                        if (self.canvas.blocks[i].size()[1] - h_world).abs() > 0.5 {
                            self.canvas.blocks[i].size_mut()[1] = h_world;
                            self.dirty = true;
                        }
                        let r = Rect::from_min_size(
                            w2s(pos, rect, &cam),
                            vec2(size[0] * zoom, h_world * zoom),
                        );
                        painter.rect_filled(r, CornerRadius::same(8), theme::EDITOR_BG);
                        painter.rect_stroke(
                            r,
                            CornerRadius::same(8),
                            Stroke::new(1.0, theme::accent()),
                            StrokeKind::Inside,
                        );
                        let inner = r.shrink(PAD * zoom);
                        let mut buf = text.clone();
                        let edit_id = Id::new(("text_edit", id));
                        let mut child = ui.new_child(
                            UiBuilder::new()
                                .max_rect(inner)
                                .layout(Layout::top_down(Align::LEFT)),
                        );
                        let mut pending_cursor: Option<usize> = None;
                        let mut suppress_ac = false;
                        if self.link_ac.active {
                            let (down, up, enter, tab, esc) = child.input_mut(|i| {
                                (
                                    i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                                    i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                                    i.consume_key(egui::Modifiers::NONE, Key::Enter),
                                    i.consume_key(egui::Modifiers::NONE, Key::Tab),
                                    i.consume_key(egui::Modifiers::NONE, Key::Escape),
                                )
                            });
                            if enter || tab {
                                if let Some(item) =
                                    self.link_ac.items.get(self.link_ac.sel).cloned()
                                {
                                    let replacement = format!("[[{}]]", item.insert);
                                    let (new_buf, cursor) = replace_char_range(
                                        &buf,
                                        self.link_ac.start,
                                        self.link_ac.end,
                                        &replacement,
                                    );
                                    buf = new_buf;
                                    pending_cursor = Some(cursor);
                                    self.link_ac.active = false;
                                    self.link_ac.dismissed_start = None;
                                    self.link_ac.popup_rect = None;
                                    suppress_ac = true;
                                } else {
                                    self.link_ac.active = false;
                                    suppress_ac = true;
                                }
                            } else if esc {
                                self.link_ac.dismissed_start = Some(self.link_ac.start);
                                self.link_ac.active = false;
                                self.link_ac.popup_rect = None;
                                suppress_ac = true;
                            } else if down && !self.link_ac.items.is_empty() {
                                self.link_ac.sel =
                                    (self.link_ac.sel + 1) % self.link_ac.items.len();
                            } else if up && !self.link_ac.items.is_empty() {
                                self.link_ac.sel = (self.link_ac.sel + self.link_ac.items.len()
                                    - 1)
                                    % self.link_ac.items.len();
                            }
                        }
                        let out = egui::TextEdit::multiline(&mut buf)
                            .id(edit_id)
                            .frame(egui::Frame::NONE)
                            .margin(Margin::symmetric(0, 0))
                            .font(FontId::new(text_px, FontFamily::Proportional))
                            .text_color(theme::TEXT)
                            .desired_width(inner.width())
                            .desired_rows(1)
                            .show(&mut child);
                        let resp = out.response.response;
                        if self.focus_edit {
                            resp.request_focus();
                            self.focus_edit = false;
                        }
                        if let Some(cursor) = pending_cursor {
                            if let Some(mut state) =
                                egui::text_edit::TextEditState::load(&ctx, edit_id)
                            {
                                state
                                    .cursor
                                    .set_char_range(Some(egui::text::CCursorRange::one(
                                        egui::text::CCursor::new(cursor),
                                    )));
                                state.store(&ctx, edit_id);
                            }
                        }
                        let mut changed = false;
                        if let Block::Text { text: t, .. } = &mut self.canvas.blocks[i] {
                            if *t != buf {
                                *t = buf.clone();
                                changed = true;
                            }
                        }
                        if changed {
                            self.dirty = true;
                        }
                        if resp.lost_focus() {
                            let popup_click = pointer.map_or(false, |p| {
                                self.link_ac.popup_rect.map_or(false, |r| r.contains(p))
                            });
                            if !popup_click {
                                pending_commit_edit = true;
                            }
                        }

                        if self.editing == Some(id) && !pending_commit_edit && !suppress_ac {
                            let cursor_char = out.cursor_range.and_then(|r| {
                                let a = r.primary.index.0;
                                let b = r.secondary.index.0;
                                if a == b {
                                    Some(a)
                                } else {
                                    None
                                }
                            });
                            let token = cursor_char.and_then(|c| wiki_token_at(&buf, c));
                            match token {
                                Some((start, end)) => {
                                    if self.link_ac.dismissed_start == Some(start) {
                                        self.link_ac.active = false;
                                        self.link_ac.popup_rect = None;
                                    } else if !self.link_ac.active || self.link_ac.start != start {
                                        let all = self.link_targets();
                                        let query: String = buf
                                            .chars()
                                            .skip(start + 2)
                                            .take(end.saturating_sub(start + 2))
                                            .collect();
                                        let items = filter_link_targets(&all, &query);
                                        self.link_ac = LinkAutocomplete {
                                            active: true,
                                            dismissed_start: None,
                                            start,
                                            end,
                                            query,
                                            sel: 0,
                                            all,
                                            items,
                                            popup_rect: None,
                                        };
                                    } else {
                                        let query: String = buf
                                            .chars()
                                            .skip(start + 2)
                                            .take(end.saturating_sub(start + 2))
                                            .collect();
                                        self.link_ac.end = end;
                                        if query != self.link_ac.query {
                                            self.link_ac.query = query;
                                            let items = filter_link_targets(
                                                &self.link_ac.all,
                                                &self.link_ac.query,
                                            );
                                            self.link_ac.items = items;
                                            self.link_ac.sel = 0;
                                        } else if self.link_ac.sel >= self.link_ac.items.len() {
                                            self.link_ac.sel =
                                                self.link_ac.items.len().saturating_sub(1);
                                        }
                                    }
                                }
                                None => {
                                    self.link_ac.active = false;
                                    self.link_ac.dismissed_start = None;
                                    self.link_ac.popup_rect = None;
                                }
                            }
                        }

                        if self.link_ac.active && self.editing == Some(id) {
                            let caret = out
                                .galley
                                .pos_from_cursor(egui::text::CCursor::new(self.link_ac.end));
                            let anchor =
                                out.galley_pos + caret.left_bottom().to_vec2() + vec2(0.0, 6.0);
                            let items = self.link_ac.items.clone();
                            let sel = self.link_ac.sel;
                            let mut accept_item: Option<String> = None;
                            let mut hover_item: Option<usize> = None;
                            let area = egui::Area::new(Id::new("atlas_link_ac"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(anchor)
                                .movable(false);
                            let ac_resp = area.show(&ctx, |ui| {
                                egui::Frame::new()
                                    .fill(theme::SURFACE)
                                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::same(6))
                                    .shadow(egui::epaint::Shadow {
                                        offset: [0, 8],
                                        blur: 24,
                                        spread: 0,
                                        color: Color32::from_black_alpha(110),
                                    })
                                    .show(ui, |ui| {
                                        ui.set_width(300.0);
                                        if items.is_empty() {
                                            ui.add_space(6.0);
                                            ui.label(
                                                egui::RichText::new("No matches")
                                                    .font(theme::regular(13.0))
                                                    .color(theme::TEXT_FAINT),
                                            );
                                            ui.add_space(6.0);
                                        } else {
                                            egui::ScrollArea::vertical()
                                                .id_salt("atlas_link_ac_scroll")
                                                .max_height(232.0)
                                                .auto_shrink([false, true])
                                                .show(ui, |ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    let width = ui.available_width();
                                                    for (i, item) in items.iter().enumerate() {
                                                        let (rect, row_resp) = ui
                                                            .allocate_exact_size(
                                                                vec2(width, 42.0),
                                                                Sense::click(),
                                                            );
                                                        let active = i == sel;
                                                        if active || row_resp.hovered() {
                                                            ui.painter().rect_filled(
                                                                rect,
                                                                CornerRadius::same(6),
                                                                if active {
                                                                    theme::HOVER
                                                                } else {
                                                                    theme::HOVER_FAINT
                                                                },
                                                            );
                                                        }
                                                        if row_resp.hovered() {
                                                            hover_item = Some(i);
                                                        }
                                                        ui.painter().text(
                                                            pos2(
                                                                rect.left() + 10.0,
                                                                rect.top() + 15.0,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            &item.title,
                                                            theme::medium(13.5),
                                                            theme::TEXT,
                                                        );
                                                        ui.painter().text(
                                                            pos2(
                                                                rect.left() + 10.0,
                                                                rect.bottom() - 12.0,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            &item.subtitle,
                                                            theme::regular(11.5),
                                                            theme::TEXT_FAINT,
                                                        );
                                                        if row_resp.clicked() {
                                                            accept_item = Some(item.insert.clone());
                                                        }
                                                    }
                                                });
                                        }
                                        ui.add_space(2.0);
                                        let (sep, _) = ui.allocate_exact_size(
                                            vec2(ui.available_width(), 1.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            sep,
                                            CornerRadius::ZERO,
                                            theme::BORDER,
                                        );
                                        ui.add_space(2.0);
                                        ui.label(
                                            egui::RichText::new(
                                                "↑↓ navigate · Enter/Tab insert · Esc close",
                                            )
                                            .font(theme::regular(10.5))
                                            .color(theme::TEXT_FAINT),
                                        );
                                    });
                            });
                            self.link_ac.popup_rect = Some(ac_resp.response.rect);
                            if let Some(i) = hover_item {
                                self.link_ac.sel = i;
                            }
                            if let Some(insert) = accept_item {
                                self.apply_link_insert(&ctx, id, &insert);
                            }
                        }
                    } else {
                        let wrap_world = (size[0] - 2.0 * PAD).max(40.0);
                        let wrap_px = wrap_world * zoom;
                        let md = {
                            let project = &self.project;
                            let index = &self.checkpoint_index;
                            let cur = self.project.active;
                            markdown::layout(&painter, &text, zoom, wrap_px, &|target| {
                                resolve_target(project, index, cur, target).is_some()
                            })
                        };
                        let mut h_world = md.height / zoom + 2.0 * PAD;
                        if h_world < 40.0 {
                            h_world = 40.0;
                        }
                        if (self.canvas.blocks[i].size()[1] - h_world).abs() > 0.5 {
                            self.canvas.blocks[i].size_mut()[1] = h_world;
                            self.dirty = true;
                        }
                        let origin = w2s(pos, rect, &cam);
                        let r = Rect::from_min_size(origin, vec2(size[0] * zoom, h_world * zoom));
                        let hovered = pointer_in_canvas && pointer.map_or(false, |p| r.contains(p));
                        if hovered
                            && self.drag_is_none()
                            && self.editing.is_none()
                            && self.renaming.is_none()
                        {
                            painter.rect_filled(r, CornerRadius::same(8), theme::HOVER_FAINT);
                        }
                        if self.is_selected(id) {
                            painter.rect_stroke(
                                r.expand(2.0),
                                CornerRadius::same(8),
                                Stroke::new(1.5, theme::accent()),
                                StrokeKind::Inside,
                            );
                        }
                        let text_origin = origin + vec2(PAD * zoom, PAD * zoom);
                        for bg in &md.code_bgs {
                            painter.rect_filled(
                                Rect::from_min_size(text_origin + bg.min.to_vec2(), bg.size()),
                                CornerRadius::same(6),
                                theme::CODE_BG,
                            );
                        }
                        for bar in &md.quote_bars {
                            painter.rect_filled(
                                Rect::from_min_size(text_origin + bar.min.to_vec2(), bar.size()),
                                CornerRadius::same(2),
                                theme::accent(),
                            );
                        }
                        if self.is_selected(id) && primary_clicked && !shift_held {
                            if let Some(p) = pointer {
                                if r.contains(p) {
                                    let local = p - text_origin;
                                    let local_pos = pos2(local.x, local.y);
                                    for ln in &md.lines {
                                        if ln.links.is_empty() {
                                            continue;
                                        }
                                        let lr =
                                            Rect::from_min_size(pos2(ln.x, ln.y), ln.galley.size());
                                        if lr.contains(local_pos) {
                                            let cc =
                                                ln.galley.cursor_from_pos(local - vec2(ln.x, ln.y));
                                            let idx = cc.index.0;
                                            if let Some((_, url)) =
                                                ln.links.iter().find(|(rng, _)| rng.contains(&idx))
                                            {
                                                if let Some(target) =
                                                    url.strip_prefix(markdown::INTERNAL_PREFIX)
                                                {
                                                    pending_link = Some(target.to_owned());
                                                } else {
                                                    ctx.open_url(egui::OpenUrl::new_tab(url));
                                                }
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        for ln in &md.lines {
                            painter.galley(
                                text_origin + vec2(ln.x, ln.y),
                                ln.galley.clone(),
                                theme::TEXT,
                            );
                        }
                    }
                }
            }
        }
        if pending_commit_edit {
            self.commit_edit();
        }
        if let Some(target) = pending_link.take() {
            self.follow_link(&target);
        }

        // Marquee (shift+drag box select).
        if let Drag::BoxSelect { start, current } = self.drag {
            let r = Rect::from_two_pos(start, current);
            painter.rect_filled(r, CornerRadius::same(2), theme::accent_soft());
            painter.rect_stroke(
                r,
                CornerRadius::same(2),
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Inside,
            );
        }

        // Right-click canvas menu (z-order lock).
        if let Some(pos) = self.ctx_menu {
            let mut toggle_lock = false;
            let mut close = false;
            let area = egui::Area::new(Id::new("atlas_ctx_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(pos)
                .movable(false);
            let resp = area.show(&ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(6))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 6],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_black_alpha(110),
                    })
                    .show(ui, |ui| {
                        ui.set_width(168.0);
                        let (row, row_resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
                        if row_resp.hovered() {
                            ui.painter()
                                .rect_filled(row, CornerRadius::same(6), theme::HOVER);
                        }
                        ui.painter().text(
                            pos2(row.left() + 8.0, row.center().y),
                            Align2::LEFT_CENTER,
                            "Lock layers",
                            theme::regular(13.5),
                            theme::TEXT,
                        );
                        let box_rect = Rect::from_center_size(
                            pos2(row.right() - 18.0, row.center().y),
                            vec2(14.0, 14.0),
                        );
                        ui.painter().rect_stroke(
                            box_rect,
                            CornerRadius::same(3),
                            Stroke::new(1.2, theme::BORDER_STRONG),
                            StrokeKind::Inside,
                        );
                        if self.canvas.z_locked {
                            ui.painter().rect_filled(
                                box_rect.shrink(3.0),
                                CornerRadius::same(2),
                                theme::accent(),
                            );
                        }
                        if row_resp.clicked() {
                            toggle_lock = true;
                        }
                    });
            });
            let just_opened = self.ctx_menu_just_opened;
            self.ctx_menu_just_opened = false;
            let esc_now = ctx.input(|i| i.key_pressed(Key::Escape));
            let pressed = ctx.input(|i| i.pointer.any_pressed());
            if esc_now {
                close = true;
            }
            if pressed && !just_opened {
                if let Some(p) = ctx.pointer_latest_pos() {
                    if !resp.response.rect.contains(p) {
                        close = true;
                    }
                }
            }
            if toggle_lock {
                self.canvas.z_locked = !self.canvas.z_locked;
                self.dirty = true;
                close = true;
            }
            if close {
                self.ctx_menu = None;
            }
        }

        // File drag-over hint.
        if !hovered_files.is_empty() && self.drag_is_none() {
            let text = if hovered_files.len() == 1 {
                "Drop image to add".to_owned()
            } else {
                format!("Drop {} images to add", hovered_files.len())
            };
            let galley = painter.layout_no_wrap(text, theme::medium(14.0), theme::TEXT);
            let size = galley.size() + vec2(32.0, 20.0);
            let r = Rect::from_center_size(pos2(rect.center().x, rect.top() + 70.0), size);
            painter.rect_filled(r, CornerRadius::same(9), theme::SURFACE);
            painter.rect_stroke(
                r,
                CornerRadius::same(9),
                Stroke::new(1.0, theme::accent()),
                StrokeKind::Inside,
            );
            painter.galley(pos2(r.left() + 16.0, r.top() + 10.0), galley, theme::TEXT);
        }

        if let Some((msg, until)) = &self.status {
            if Instant::now() < *until {
                let galley = painter.layout_no_wrap(msg.clone(), theme::regular(13.0), theme::TEXT);
                let size = galley.size() + vec2(28.0, 16.0);
                let r = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - 30.0), size);
                painter.rect_filled(r, CornerRadius::same(8), theme::SURFACE);
                painter.rect_stroke(
                    r,
                    CornerRadius::same(8),
                    Stroke::new(1.0, theme::BORDER_STRONG),
                    StrokeKind::Inside,
                );
                painter.galley(pos2(r.left() + 14.0, r.top() + 8.0), galley, theme::TEXT);
            }
        }
    }
}

impl eframe::App for AtlasApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::BG_CANVAS.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // App-level shortcuts: Ctrl+N new canvas, Ctrl+B checkpoint, Ctrl+F fuzzy jump.
        if !self.search.open
            && self.renaming.is_none()
            && self.canvas_renaming.is_none()
            && self.canvas_delete_confirm.is_none()
        {
            let (new_canvas, add_checkpoint, jump_search) = ctx.input(|i| {
                let mut new_canvas = false;
                let mut add_checkpoint = false;
                let mut jump_search = false;
                for e in &i.events {
                    if let egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } = e
                    {
                        let ctrl = modifiers.ctrl || modifiers.command;
                        if ctrl && !modifiers.shift {
                            match key {
                                Key::N => new_canvas = true,
                                Key::B => add_checkpoint = true,
                                Key::F => jump_search = true,
                                _ => {}
                            }
                        }
                    }
                }
                (new_canvas, add_checkpoint, jump_search)
            });
            if jump_search {
                if self.editing.is_some() {
                    self.commit_edit();
                }
                self.canvas_menu_open = false;
                self.settings_open = false;
                self.search.open();
            } else if self.editing.is_none() && !self.settings_open && !self.canvas_menu_open {
                if new_canvas {
                    self.create_new_canvas();
                }
                if add_checkpoint {
                    self.add_checkpoint();
                }
            }
        }

        egui::Panel::left("nav")
            .exact_size(236.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::BG_SIDEBAR)
                    .inner_margin(Margin::symmetric(14, 14)),
            )
            .show(ui, |ui| self.sidebar_ui(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG_CANVAS))
            .show(ui, |ui| self.canvas_ui(ui));

        if self.settings_open {
            self.settings_ui(&ctx);
        }

        if let Some(action) = self.search.ui(&ctx, &self.project, &self.canvas) {
            match action {
                SearchAction::Canvas(id) => {
                    self.switch_canvas(id);
                }
                SearchAction::Checkpoint(cam) => {
                    self.canvas.camera = cam;
                    self.dirty = true;
                }
                SearchAction::Block { id, center } => {
                    self.canvas.camera.center = center;
                    self.select_only(id);
                    self.dirty = true;
                }
            }
        }

        if let Some(id) = self.canvas_delete_confirm {
            let name = self
                .project
                .entry(id)
                .map(|e| e.name.clone())
                .unwrap_or_default();
            let mut confirm = false;
            let mut cancel = false;
            let modal = egui::Modal::new(Id::new("atlas_delete_canvas_modal"))
                .backdrop_color(Color32::from_black_alpha(130))
                .frame(
                    egui::Frame::new()
                        .fill(theme::SURFACE)
                        .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(18)),
                )
                .show(&ctx, |ui| {
                    ui.set_width(340.0);
                    ui.label(
                        egui::RichText::new("Delete canvas")
                            .font(theme::semibold(16.0))
                            .color(theme::TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Delete “{name}”? Its folder will be moved to the workspace .trash/ directory."
                        ))
                        .font(theme::regular(13.0))
                        .color(theme::TEXT_MUTED),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let del_btn = egui::Button::new(
                                egui::RichText::new("Delete")
                                    .font(theme::medium(13.0))
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::accent())
                            .stroke(Stroke::NONE)
                            .corner_radius(6)
                            .min_size(vec2(72.0, 28.0));
                            if ui.add(del_btn).clicked() {
                                confirm = true;
                            }
                            let cancel_btn = egui::Button::new(
                                egui::RichText::new("Cancel")
                                    .font(theme::regular(13.0))
                                    .color(theme::TEXT),
                            )
                            .fill(theme::SURFACE)
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(6)
                            .min_size(vec2(72.0, 28.0));
                            if ui.add(cancel_btn).clicked() {
                                cancel = true;
                            }
                        });
                    });
                });
            if modal.backdrop_response.clicked() {
                cancel = true;
            }
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }
            if cancel {
                self.canvas_delete_confirm = None;
            }
            if confirm {
                self.canvas_delete_confirm = None;
                self.delete_canvas(id);
            }
        }

        if self.dirty {
            self.dirty = false;
            if let Some(entry) = self.active_entry() {
                if let Err(e) = storage::save_canvas(&self.workspace, &entry.dir, &self.canvas) {
                    self.set_status(format!("Save failed: {e}"));
                }
            }
        }
        if let Some((_, until)) = &self.status {
            let now = Instant::now();
            if now >= *until {
                self.status = None;
            } else {
                ctx.request_repaint_after(*until - now);
            }
        }
    }
}
