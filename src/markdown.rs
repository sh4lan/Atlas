use crate::theme;
use eframe::egui::{self, text::LayoutJob, Color32, FontId, Stroke};
use std::ops::Range;
use std::sync::Arc;

/// Prefix stored in `MdLine.links` targets for internal `[[...]]` links.
pub const INTERNAL_PREFIX: &str = "atlas://";

pub fn split_wiki_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((canvas, cp)) => (canvas, Some(cp)),
        None => (target, None),
    }
}

/// Rewrites `[[target]]` links outside fenced/inline code. `replace` receives the
/// target (without brackets) and returns `Some(new_target)` to replace it.
pub fn rewrite_wiki_links(text: &str, mut replace: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_fence = false;
    for line in text.split_inclusive('\n') {
        let (body, newline) = match line.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (line, ""),
        };
        if body.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        let mut rest = body;
        while !rest.is_empty() {
            if rest.starts_with('`') {
                if let Some(end) = rest[1..].find('`') {
                    let n = end + 2;
                    out.push_str(&rest[..n]);
                    rest = &rest[n..];
                    continue;
                }
            }
            if let Some(after) = rest.strip_prefix("[[") {
                if let Some(end) = after.find("]]") {
                    let target = &after[..end];
                    if let Some(new_target) = replace(target) {
                        out.push_str("[[");
                        out.push_str(&new_target);
                        out.push_str("]]");
                    } else {
                        out.push_str("[[");
                        out.push_str(target);
                        out.push_str("]]");
                    }
                    rest = &after[end + 2..];
                    continue;
                }
            }
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
        out.push_str(newline);
    }
    out
}

pub struct MdLine {
    /// Offset from the text area's top-left, in points.
    pub x: f32,
    pub y: f32,
    pub galley: Arc<egui::Galley>,
    /// Char-index ranges into the galley text.
    pub links: Vec<(Range<usize>, String)>,
}

pub struct MdLayout {
    pub lines: Vec<MdLine>,
    pub height: f32,
    pub code_bgs: Vec<egui::Rect>,
    pub quote_bars: Vec<egui::Rect>,
}

fn fmt(font_id: FontId, color: Color32, line_height: Option<f32>) -> egui::TextFormat {
    let mut f = egui::TextFormat::default();
    f.font_id = font_id;
    f.color = color;
    f.line_height = line_height;
    f
}

fn flush(
    buf: &mut String,
    job: &mut LayoutJob,
    font_id: FontId,
    color: Color32,
    line_height: Option<f32>,
    italics: bool,
) {
    if buf.is_empty() {
        return;
    }
    let mut f = fmt(font_id, color, line_height);
    f.italics = italics;
    job.append(buf, 0.0, f);
    buf.clear();
}

/// Inline markdown: `**bold**`, `*italic*`, `` `code` ``, `[label](url)`.
fn push_inline(
    job: &mut LayoutJob,
    links: &mut Vec<(Range<usize>, String)>,
    text: &str,
    base: f32,
    color: Color32,
    lh: Option<f32>,
    italics: bool,
    link_ok: &dyn Fn(&str) -> bool,
) {
    let mut buf = String::new();
    let mut i = 0usize;
    while i < text.len() {
        let rest = &text[i..];

        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                flush(&mut buf, job, theme::regular(base), color, lh, italics);
                let mut f = fmt(theme::semibold(base), color, lh);
                f.italics = italics;
                job.append(&after[..end], 0.0, f);
                i += 2 + end + 2;
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                flush(&mut buf, job, theme::regular(base), color, lh, italics);
                let mut f = fmt(
                    theme::mono(base * 0.9),
                    Color32::from_rgb(0xc7, 0xc2, 0xe8),
                    lh,
                );
                f.background = theme::CODE_BG;
                f.expand_bg = 2.0;
                job.append(&after[..end], 0.0, f);
                i += 1 + end + 1;
                continue;
            }
        }

        if let Some(after) = rest.strip_prefix("[[") {
            if let Some(end) = after.find("]]") {
                let target = &after[..end];
                if !target.is_empty() && !target.contains('\n') && !target.contains('[') {
                    flush(&mut buf, job, theme::regular(base), color, lh, italics);
                    let start = job.text.chars().count();
                    let ok = link_ok(target);
                    let link_color = if ok {
                        theme::accent()
                    } else {
                        Color32::from_rgb(0xd4, 0x9a, 0x4a)
                    };
                    let mut f = fmt(theme::regular(base), link_color, lh);
                    f.italics = italics;
                    f.underline = Stroke::new(1.0, link_color);
                    job.append(target, 0.0, f);
                    let end_idx = job.text.chars().count();
                    links.push((start..end_idx, format!("{INTERNAL_PREFIX}{target}")));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }

        if let Some(after) = rest.strip_prefix('[') {
            if let Some(close) = after.find("](") {
                if let Some(paren) = after[close + 2..].find(')') {
                    let label = &after[..close];
                    let url = &after[close + 2..close + 2 + paren];
                    flush(&mut buf, job, theme::regular(base), color, lh, italics);
                    let start = job.text.chars().count();
                    let mut f = fmt(theme::regular(base), theme::accent(), lh);
                    f.underline = Stroke::new(1.0, theme::accent());
                    job.append(label, 0.0, f);
                    let end = job.text.chars().count();
                    links.push((start..end, url.to_owned()));
                    i += 1 + close + 2 + paren + 1;
                    continue;
                }
            }
        }

        if let Some(after) = rest.strip_prefix('*') {
            if !after.starts_with('*') {
                if let Some(end) = after.find('*') {
                    flush(&mut buf, job, theme::regular(base), color, lh, italics);
                    let mut f = fmt(theme::regular(base), color, lh);
                    f.italics = !italics;
                    job.append(&after[..end], 0.0, f);
                    i += 1 + end + 1;
                    continue;
                }
            }
        }

        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, job, theme::regular(base), color, lh, italics);
}

fn numbered_len(line: &str) -> Option<usize> {
    let mut digits = 0;
    for ch in line.chars() {
        if ch.is_ascii_digit() {
            digits += 1;
        } else {
            break;
        }
    }
    if digits == 0 {
        return None;
    }
    let bytes = line.as_bytes();
    if bytes.get(digits) == Some(&b'.') && bytes.get(digits + 1) == Some(&b' ') {
        Some(digits + 2)
    } else {
        None
    }
}

pub fn layout(
    painter: &egui::Painter,
    text: &str,
    zoom: f32,
    width_px: f32,
    link_ok: &dyn Fn(&str) -> bool,
) -> MdLayout {
    let base = 16.0 * zoom;
    let lh = Some(base * 1.55);
    let body_color = theme::TEXT;
    let width_px = width_px.max(40.0);

    let mut lines: Vec<MdLine> = Vec::new();
    let mut code_bgs: Vec<egui::Rect> = Vec::new();
    let mut quote_bars: Vec<egui::Rect> = Vec::new();
    let mut y = 0.0f32;

    let raw_lines: Vec<&str> = text.split('\n').collect();
    let mut i = 0usize;
    while i < raw_lines.len() {
        let line = raw_lines[i].trim_end();

        // Fenced code block.
        if line.trim_start().starts_with("```") {
            let mut code_text = String::new();
            i += 1;
            while i < raw_lines.len() && !raw_lines[i].trim_start().starts_with("```") {
                if !code_text.is_empty() {
                    code_text.push('\n');
                }
                code_text.push_str(raw_lines[i].trim_end());
                i += 1;
            }
            i += 1; // closing fence
            if code_text.is_empty() {
                code_text.push(' ');
            }
            let mut job = LayoutJob::default();
            job.wrap.max_width = (width_px - 24.0).max(40.0);
            job.append(
                &code_text,
                0.0,
                fmt(
                    theme::mono(base * 0.88),
                    Color32::from_rgb(0xbc, 0xb8, 0xd8),
                    Some(base * 1.5),
                ),
            );
            let galley = painter.layout_job(job);
            let gs = galley.size();
            if y > 0.0 {
                y += base * 0.35;
            }
            code_bgs.push(egui::Rect::from_min_size(
                egui::pos2(0.0, y),
                egui::vec2(width_px, gs.y + 16.0),
            ));
            lines.push(MdLine {
                x: 12.0,
                y: y + 8.0,
                galley,
                links: Vec::new(),
            });
            y += gs.y + 16.0 + base * 0.55;
            continue;
        }

        // Headings.
        let heading = line
            .strip_prefix("# ")
            .map(|rest| (rest, 1.6f32, 1.3f32, base * 0.55))
            .or_else(|| {
                line.strip_prefix("## ")
                    .map(|rest| (rest, 1.32, 1.35, base * 0.45))
            })
            .or_else(|| {
                line.strip_prefix("### ")
                    .map(|rest| (rest, 1.12, 1.35, base * 0.35))
            });
        if let Some((rest, scale, line_scale, gap_before)) = heading {
            let size = base * scale;
            let mut job = LayoutJob::default();
            job.wrap.max_width = width_px;
            job.append(
                rest,
                0.0,
                fmt(
                    theme::semibold(size),
                    Color32::from_rgb(0xee, 0xee, 0xee),
                    Some(size * line_scale),
                ),
            );
            let galley = painter.layout_job(job);
            let h = galley.size().y;
            if y > 0.0 {
                y += gap_before;
            }
            lines.push(MdLine {
                x: 0.0,
                y,
                galley,
                links: Vec::new(),
            });
            y += h + base * 0.4;
            i += 1;
            continue;
        }

        // Blank line.
        if line.trim().is_empty() {
            i += 1;
            continue;
        }

        // Bullet list item (hanging indent).
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            let indent = base * 1.35;
            let mut job = LayoutJob::default();
            job.wrap.max_width = (width_px - indent).max(40.0);
            let mut links = Vec::new();
            push_inline(
                &mut job, &mut links, rest, base, body_color, lh, false, link_ok,
            );
            let galley = painter.layout_job(job);
            let h = galley.size().y;
            let mut marker_job = LayoutJob::single_section(
                "•".to_owned(),
                fmt(theme::regular(base), theme::TEXT_FAINT, lh),
            );
            marker_job.wrap.max_width = 100.0;
            let marker = painter.layout_job(marker_job);
            lines.push(MdLine {
                x: 0.0,
                y,
                galley: marker,
                links: Vec::new(),
            });
            lines.push(MdLine {
                x: indent,
                y,
                galley,
                links,
            });
            y += h + base * 0.18;
            i += 1;
            continue;
        }

        // Numbered list item (hanging indent).
        if let Some(n) = numbered_len(line) {
            let indent = base * 1.7;
            let mut job = LayoutJob::default();
            job.wrap.max_width = (width_px - indent).max(40.0);
            let mut links = Vec::new();
            push_inline(
                &mut job,
                &mut links,
                &line[n..],
                base,
                body_color,
                lh,
                false,
                link_ok,
            );
            let galley = painter.layout_job(job);
            let h = galley.size().y;
            let marker_text = line[..n].trim_end().to_owned();
            let mut marker_job = LayoutJob::single_section(
                marker_text,
                fmt(theme::regular(base), theme::TEXT_FAINT, lh),
            );
            marker_job.wrap.max_width = 100.0;
            let marker = painter.layout_job(marker_job);
            lines.push(MdLine {
                x: 0.0,
                y,
                galley: marker,
                links: Vec::new(),
            });
            lines.push(MdLine {
                x: indent,
                y,
                galley,
                links,
            });
            y += h + base * 0.18;
            i += 1;
            continue;
        }

        // Blockquote: accent bar + muted italic text.
        if let Some(rest) = line.strip_prefix("> ") {
            let x = base * 0.95;
            let mut job = LayoutJob::default();
            job.wrap.max_width = (width_px - x).max(40.0);
            let mut links = Vec::new();
            push_inline(
                &mut job,
                &mut links,
                rest,
                base,
                theme::TEXT_MUTED,
                lh,
                true,
                link_ok,
            );
            let galley = painter.layout_job(job);
            let h = galley.size().y;
            if y > 0.0 {
                y += base * 0.35;
            }
            quote_bars.push(egui::Rect::from_min_size(
                egui::pos2(0.0, y + 2.0),
                egui::vec2(3.0, (h - 4.0).max(4.0)),
            ));
            lines.push(MdLine {
                x,
                y,
                galley,
                links,
            });
            y += h + base * 0.55;
            i += 1;
            continue;
        }

        // Paragraph.
        let mut job = LayoutJob::default();
        job.wrap.max_width = width_px;
        let mut links = Vec::new();
        push_inline(
            &mut job, &mut links, line, base, body_color, lh, false, link_ok,
        );
        let galley = painter.layout_job(job);
        let h = galley.size().y;
        lines.push(MdLine {
            x: 0.0,
            y,
            galley,
            links,
        });
        y += h + base * 0.5;
        i += 1;
    }

    let height = (y - base * 0.25).max(base * 1.5);
    MdLayout {
        lines,
        height,
        code_bgs,
        quote_bars,
    }
}
