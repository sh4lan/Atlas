use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, Key, Order, Pos2, RichText, Stroke,
};

use crate::model::{Block, Camera, Canvas, Project};
use crate::theme;

#[derive(Clone, Copy)]
pub enum Action {
    Canvas(u64),
    Checkpoint(Camera),
    Block { id: u64, center: [f32; 2] },
}

pub struct SearchState {
    pub open: bool,
    query: String,
    focus: bool,
    sel: usize,
    just_opened: bool,
}

impl SearchState {
    pub fn new() -> Self {
        Self {
            open: false,
            query: String::new(),
            focus: false,
            sel: 0,
            just_opened: false,
        }
    }

    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.focus = true;
        self.sel = 0;
        self.just_opened = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
    }

    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        project: &Project,
        canvas: &Canvas,
    ) -> Option<Action> {
        if !self.open {
            return None;
        }

        let (down, up, enter, esc, pressed) = ctx.input(|i| {
            (
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::ArrowDown,
                            pressed: true,
                            ..
                        }
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::ArrowUp,
                            pressed: true,
                            ..
                        }
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Enter,
                            pressed: true,
                            ..
                        }
                    )
                }),
                i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: Key::Escape,
                            pressed: true,
                            ..
                        }
                    )
                }),
                i.pointer.any_pressed(),
            )
        });

        if esc {
            self.close();
            return None;
        }

        let items = collect_items(project, canvas, &self.query);
        if self.sel >= items.len() {
            self.sel = items.len().saturating_sub(1);
        }
        if down && !items.is_empty() {
            self.sel = (self.sel + 1) % items.len();
        }
        if up && !items.is_empty() {
            self.sel = (self.sel + items.len() - 1) % items.len();
        }

        let mut action: Option<(usize, Action)> = None;
        let query_before = self.query.clone();

        let area = egui::Area::new(Id::new("atlas_search"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 72.0))
            .movable(false);

        let response = area.show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::BORDER_STRONG))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(440.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (icon_rect, _) =
                            ui.allocate_exact_size(vec2(24.0, 26.0), egui::Sense::hover());
                        draw_magnifier(ui.painter(), icon_rect.center(), theme::TEXT_MUTED);
                        let input = ui.add(
                            egui::TextEdit::singleline(&mut self.query)
                                .id(Id::new("atlas_search_input"))
                                .frame(egui::Frame::NONE)
                                .hint_text(
                                    RichText::new("Jump to canvas, checkpoint or block…")
                                        .color(theme::TEXT_FAINT),
                                )
                                .font(theme::regular(15.0))
                                .text_color(theme::TEXT)
                                .margin(egui::Margin::symmetric(2, 6))
                                .desired_width(380.0),
                        );
                        if self.focus {
                            input.request_focus();
                            self.focus = false;
                        }
                    });
                    ui.add_space(2.0);
                    let sep = ui.available_width();
                    let (sep_rect, _) =
                        ui.allocate_exact_size(vec2(sep, 1.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(sep_rect, CornerRadius::ZERO, theme::BORDER);
                    ui.add_space(4.0);

                    if items.is_empty() {
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("No matches")
                                .font(theme::regular(13.0))
                                .color(theme::TEXT_FAINT),
                        );
                        ui.add_space(8.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("atlas_search_results")
                            .max_height(320.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let width = ui.available_width();
                                for (i, item) in items.iter().enumerate() {
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(width, 34.0),
                                        egui::Sense::click(),
                                    );
                                    let active = i == self.sel;
                                    if active || resp.hovered() {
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
                                    if resp.hovered() && !active {
                                        self.sel = i;
                                    }
                                    let dot = match item.kind {
                                        Kind::Canvas => theme::accent(),
                                        Kind::Checkpoint => theme::accent(),
                                        Kind::Block => theme::TEXT_FAINT,
                                    };
                                    ui.painter().circle_filled(
                                        pos2(rect.left() + 13.0, rect.center().y),
                                        3.0,
                                        dot,
                                    );
                                    let galley = ui.painter().layout_job(title_job(
                                        &item.title,
                                        &item.indices,
                                        theme::regular(13.5),
                                        theme::TEXT,
                                        theme::accent(),
                                    ));
                                    ui.painter().galley(
                                        pos2(
                                            rect.left() + 26.0,
                                            rect.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        theme::TEXT,
                                    );
                                    ui.painter().text(
                                        pos2(rect.right() - 10.0, rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        item.subtitle,
                                        theme::regular(11.5),
                                        theme::TEXT_FAINT,
                                    );
                                    if resp.clicked() {
                                        action = Some((i, item.action.clone()));
                                        self.close();
                                    }
                                }
                            });
                    }
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("↑↓ navigate · Enter jump · Esc close")
                                .font(theme::regular(11.0))
                                .color(theme::TEXT_FAINT),
                        );
                    });
                });
        });

        if !self.open {
            return action.map(|(_, a)| a);
        }
        // Query edited this frame → restart selection at the top.
        if self.query != query_before {
            self.sel = 0;
        }
        // Click outside the palette closes it. Skip the frame it was opened by
        // clicking the sidebar icon, or that same click would close it again.
        let just_opened = self.just_opened;
        self.just_opened = false;
        if pressed && !just_opened {
            if let Some(p) = ctx.pointer_latest_pos() {
                if !response.response.rect.contains(p) {
                    self.close();
                    return None;
                }
            }
        }
        if enter {
            if let Some(item) = items.get(self.sel) {
                let a = item.action.clone();
                self.close();
                return Some(a);
            }
        }
        action.map(|(_, a)| a)
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Canvas,
    Checkpoint,
    Block,
}

#[derive(Clone)]
struct Item {
    kind: Kind,
    title: String,
    subtitle: &'static str,
    indices: Vec<usize>,
    score: f32,
    action: Action,
}

fn collect_items(project: &Project, canvas: &Canvas, query: &str) -> Vec<Item> {
    let query = query.trim();
    let mut items: Vec<Item> = Vec::new();

    let mut push = |action: Action, title: String, subtitle: &'static str, haystack: &str| {
        let (indices, score) = if query.is_empty() {
            (Vec::new(), 0.0)
        } else {
            match fuzzy_score(query, &title) {
                Some((s, idx)) => (idx, s),
                None => match fuzzy_score(query, haystack) {
                    Some((s, _)) => (Vec::new(), s - 6.0),
                    None => return,
                },
            }
        };
        let kind = match &action {
            Action::Canvas(_) => Kind::Canvas,
            Action::Checkpoint(_) => Kind::Checkpoint,
            Action::Block { .. } => Kind::Block,
        };
        items.push(Item {
            kind,
            title,
            subtitle,
            indices,
            score,
            action,
        });
    };

    for entry in &project.canvases {
        push(
            Action::Canvas(entry.id),
            entry.name.clone(),
            "Canvas",
            &entry.name,
        );
    }
    for cp in &canvas.checkpoints {
        push(
            Action::Checkpoint(cp.camera),
            cp.name.clone(),
            "Checkpoint",
            &cp.name,
        );
    }
    for b in &canvas.blocks {
        match b {
            Block::Text {
                id,
                pos,
                size,
                text,
            } => {
                let first = text
                    .lines()
                    .map(|l| l.trim().trim_start_matches('#').trim())
                    .find(|l| !l.is_empty())
                    .unwrap_or("Text block");
                let title = truncate(first, 48);
                let center = [pos[0] + size[0] * 0.5, pos[1] + size[1].max(40.0) * 0.5];
                push(Action::Block { id: *id, center }, title, "Text", text);
            }
            Block::Image {
                id,
                pos,
                size,
                asset,
            } => {
                let center = [pos[0] + size[0] * 0.5, pos[1] + size[1] * 0.5];
                push(
                    Action::Block { id: *id, center },
                    asset.clone(),
                    "Image",
                    asset,
                );
            }
        }
    }

    if !query.is_empty() {
        items.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    items
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// Greedy subsequence fuzzy match; tries every start position and keeps the
/// best-scoring path. Returns (score, matched char indices in `text`).
pub(crate) fn fuzzy_score(query: &str, text: &str) -> Option<(f32, Vec<usize>)> {
    let q: Vec<char> = query.chars().map(lc).collect();
    if q.is_empty() {
        return Some((0.0, Vec::new()));
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() < q.len() {
        return None;
    }
    let lower: Vec<char> = chars.iter().map(|&c| lc(c)).collect();

    let mut best: Option<(f32, Vec<usize>)> = None;
    for start in 0..lower.len() {
        if lower[start] != q[0] {
            continue;
        }
        let mut indices = vec![start];
        let mut qi = 1usize;
        let mut i = start + 1;
        while qi < q.len() && i < lower.len() {
            if lower[i] == q[qi] {
                indices.push(i);
                qi += 1;
            }
            i += 1;
        }
        if qi < q.len() {
            continue;
        }
        let mut score = 10.0 * q.len() as f32;
        for (k, &idx) in indices.iter().enumerate() {
            if idx == 0 || !chars[idx - 1].is_alphanumeric() {
                score += 3.0;
            }
            if k > 0 {
                let gap = idx - indices[k - 1];
                if gap == 1 {
                    score += 3.0;
                } else {
                    score -= (gap as f32 - 1.0).min(4.0);
                }
            }
        }
        // Prefer earlier starts slightly.
        score -= start as f32 * 0.05;
        if best.as_ref().map_or(true, |(s, _)| score > *s) {
            best = Some((score, indices));
        }
    }
    best
}

fn lc(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn title_job(
    title: &str,
    indices: &[usize],
    font: FontId,
    color: Color32,
    accent: Color32,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut buf = String::new();
    let mut cur_match = false;
    let mut first = true;
    for (i, ch) in title.chars().enumerate() {
        let m = indices.binary_search(&i).is_ok();
        if first {
            cur_match = m;
            first = false;
        } else if m != cur_match {
            let mut f = egui::TextFormat::default();
            f.font_id = font.clone();
            f.color = if cur_match { accent } else { color };
            job.append(&buf, 0.0, f);
            buf.clear();
            cur_match = m;
        }
        buf.push(ch);
    }
    if !buf.is_empty() {
        let mut f = egui::TextFormat::default();
        f.font_id = font;
        f.color = if cur_match { accent } else { color };
        job.append(&buf, 0.0, f);
    }
    job
}

fn draw_magnifier(painter: &egui::Painter, center: Pos2, color: Color32) {
    let c = center + vec2(-1.5, -1.5);
    painter.circle_stroke(c, 4.6, Stroke::new(1.5, color));
    painter.line_segment(
        [c + vec2(3.4, 3.4), c + vec2(7.6, 7.6)],
        Stroke::new(1.5, color),
    );
}
