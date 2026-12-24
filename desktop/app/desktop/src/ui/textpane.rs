//! A selectable, highlighted text pane drawn on a canvas.
//!
//! cpui's text widgets do not expose the selection, which this app needs ("select text to mask
//! it"), so this module lays text out itself: it wraps to the width, records a hit map for
//! pointer→byte lookup, and draws the source, export and restored reply panes.
//!
//! Layout is measured with the platform fonts through `Ui::font_system`, so what it draws is
//! what it laid out.

use std::ops::Range;

use cpui::{Color, Font, FontSystem, Painter, Rect, Sizing, Ui};

use crate::mask::{self, MaskStyle};

/// A laid-out line: its byte range and the y of its top within the content.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub top: f32,
}

/// The result of laying out text at a width.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub lines: Vec<Line>,
    pub height: f32,
    pub line_height: f32,
}

/// How a run of text is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Plain,
    Bold,
    /// A Markdown marker such as `**`: kept in the text, drawn with no width.
    Hidden,
}

/// Markdown shown as formatting, without changing the text: markers are concealed, not removed,
/// so byte offsets (selections, masks, Copy) stay those of the Markdown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich {
    pub hidden: Vec<Range<usize>>,
    pub bold: Vec<Range<usize>>,
}

impl Rich {
    /// Headings (`# Title`) and `**bold**` / `__bold__` on one line.
    pub fn markdown(text: &str) -> Rich {
        let mut rich = Rich::default();
        let mut line_start = 0usize;
        for line in text.split_inclusive('\n') {
            let body_end = line_start + line.trim_end_matches(['\n', '\r']).len();
            let body = &text[line_start..body_end];
            let hashes = body.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&hashes) && body[hashes..].starts_with(' ') {
                rich.hidden.push(line_start..line_start + hashes + 1);
                rich.bold.push(line_start + hashes + 1..body_end);
            }
            for marker in ["**", "__"] {
                let mut from = 0usize;
                while let Some(open) = body[from..].find(marker).map(|i| from + i) {
                    let inner = open + 2;
                    let Some(close) = body[inner..].find(marker).map(|i| inner + i) else { break };
                    let content = &body[inner..close];
                    if !content.is_empty() && !content.starts_with(' ') && !content.ends_with(' ') {
                        let base = line_start;
                        rich.hidden.push(base + open..base + inner);
                        rich.hidden.push(base + close..base + close + 2);
                        rich.bold.push(base + inner..base + close);
                        from = close + 2;
                    } else {
                        from = inner;
                    }
                }
            }
            line_start += line.len();
        }
        rich
    }

    pub fn look_at(&self, at: usize) -> Look {
        if self.hidden.iter().any(|r| r.contains(&at)) {
            Look::Hidden
        } else if self.bold.iter().any(|r| r.contains(&at)) {
            Look::Bold
        } else {
            Look::Plain
        }
    }

    /// `from..to` cut into runs of one look, at character boundaries.
    pub fn runs(&self, text: &str, from: usize, to: usize) -> Vec<(Range<usize>, Look)> {
        let mut out: Vec<(Range<usize>, Look)> = Vec::new();
        if from >= to {
            return out;
        }
        if self.hidden.is_empty() && self.bold.is_empty() {
            return vec![(from..to, Look::Plain)];
        }
        for (i, ch) in text[from..to].char_indices() {
            let at = from + i;
            let look = self.look_at(at);
            let end = at + ch.len_utf8();
            match out.last_mut() {
                Some((range, last)) if *last == look && range.end == at => range.end = end,
                _ => out.push((at..end, look)),
            }
        }
        out
    }
}

/// The regular and bold faces of a pane.
#[derive(Clone, Copy, Debug)]
pub struct Faces {
    pub plain: Font,
    pub bold: Font,
}

impl Faces {
    pub fn new(size: f32) -> Faces {
        Faces { plain: Font::ui(size), bold: Font::ui(size).weight(cpui::FontWeight(700)) }
    }

    fn of(&self, look: Look) -> Font {
        if look == Look::Bold { self.bold } else { self.plain }
    }
}

/// The drawn width of `text[from..to]`, with concealed markers at zero width.
fn rich_width(measure: &dyn Fn(Font, &str) -> f32, text: &str, rich: &Rich, faces: Faces, from: usize, to: usize) -> f32 {
    let to = to.min(text.len());
    rich.runs(text, from, to)
        .into_iter()
        .filter(|(_, look)| *look != Look::Hidden)
        .map(|(range, look)| measure(faces.of(look), &text[range]))
        .sum()
}

/// Wraps rich text: as [`wrap`], measuring bold runs bold and markers as nothing.
pub fn wrap_rich(text: &str, max_width: f32, faces: Faces, rich: &Rich, fonts: &FontSystem, line_height: f32) -> Layout {
    wrap_with(text, max_width, line_height, |i, ch| match rich.look_at(i) {
        Look::Hidden => 0.0,
        look => fonts.measure(faces.of(look), ch.encode_utf8(&mut [0u8; 4])),
    })
}

/// The byte offset nearest `x`, `y` in rich text.
pub fn hit_test_rich(text: &str, layout: &Layout, faces: Faces, rich: &Rich, fonts: &FontSystem, x: f32, y: f32) -> usize {
    if layout.lines.is_empty() {
        return 0;
    }
    let row = ((y / layout.line_height).floor().max(0.0) as usize).min(layout.lines.len() - 1);
    let line = &layout.lines[row];
    let (start, end) = (line.start.min(text.len()), line.end.min(text.len()));
    let mut left = 0.0f32;
    for (i, ch) in text[start..end].char_indices() {
        let at = start + i;
        let w = match rich.look_at(at) {
            Look::Hidden => 0.0,
            look => fonts.measure(faces.of(look), ch.encode_utf8(&mut [0u8; 4])),
        };
        if x < left + w / 2.0 {
            return at;
        }
        left += w;
    }
    end
}

/// Wraps `text` into lines no wider than `max_width`, breaking at spaces where possible.
///
/// Byte offsets in the returned lines index `text`. A word longer than the width breaks mid-word.
pub fn wrap(text: &str, max_width: f32, font: Font, fonts: &FontSystem, line_height: f32) -> Layout {
    wrap_with(text, max_width, line_height, |_, ch| fonts.measure(font, ch.encode_utf8(&mut [0u8; 4])))
}

fn wrap_with(text: &str, max_width: f32, line_height: f32, width_of: impl Fn(usize, char) -> f32) -> Layout {
    let max_width = max_width.max(1.0);
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut line_width = 0.0f32;
    let mut last_space: Option<(usize, f32)> = None;
    let mut top = 0.0f32;
    for (i, ch) in text.char_indices() {
        if ch == '\n' {
            lines.push(Line { start: line_start, end: i, top });
            top += line_height;
            line_start = i + 1;
            line_width = 0.0;
            last_space = None;
            continue;
        }
        let w = width_of(i, ch);
        if line_width + w > max_width && i > line_start {
            let (after, consumed) = last_space.take().unwrap_or((i, line_width));
            lines.push(Line { start: line_start, end: after, top });
            top += line_height;
            line_width -= consumed;
            line_start = after;
            if line_width + w > max_width && i > line_start {
                lines.push(Line { start: line_start, end: i, top });
                top += line_height;
                line_start = i;
                line_width = 0.0;
            }
        }
        line_width += w;
        if ch == ' ' {
            last_space = Some((i + 1, line_width));
        }
    }
    lines.push(Line { start: line_start, end: text.len(), top });
    top += line_height;
    Layout { lines, height: top, line_height }
}

/// The byte offset in `text` nearest (`x`, `y`) inside the pane.
pub fn hit_test(text: &str, layout: &Layout, font: Font, fonts: &FontSystem, x: f32, y: f32) -> usize {
    if layout.lines.is_empty() {
        return 0;
    }
    let row = ((y / layout.line_height).floor().max(0.0) as usize).min(layout.lines.len() - 1);
    let line = &layout.lines[row];
    let slice = &text[line.start.min(text.len())..line.end.min(text.len())];
    let local = fonts.index_at(font, slice, cpui::TextDirection::Ltr, x.max(0.0));
    line.start + local
}

/// The top of the line holding byte `at`, for drawing the caret.
pub fn caret_line(layout: &Layout, at: usize) -> Option<f32> {
    layout
        .lines
        .iter()
        .find(|line| at >= line.start && at <= line.end)
        .or_else(|| layout.lines.last())
        .map(|line| line.top)
}

/// The byte range of the word around `at`, for a double click.
pub fn word_at(text: &str, at: usize) -> Range<usize> {
    let at = at.min(text.len());
    let mut start = at;
    for (i, ch) in text[..at].char_indices().rev() {
        if ch.is_whitespace() {
            break;
        }
        start = i;
    }
    let mut end = at;
    for (i, ch) in text[at..].char_indices() {
        if ch.is_whitespace() {
            break;
        }
        end = at + i + ch.len_utf8();
    }
    start..end
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Suggested,
    Masked,
    Kept,
}

/// A highlighted range in the display text, mapped back to the original span it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub state: State,
    /// Drawn faintly: another chain step is being shown on its own.
    pub dim: bool,
    /// Display byte range.
    pub start: usize,
    pub end: usize,
    pub kind: String,
    /// Original-text byte range of the span.
    pub orig_start: usize,
    pub orig_end: usize,
}

/// The display string of a masked text and its highlighted marks, in display coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Display {
    pub text: String,
    pub marks: Vec<Mark>,
}

/// Get both sides of the comparison from the same transformations as Copy and Save.
/// A kept occurrence is part of a plain piece. Translate its offsets past all earlier edits.
pub fn preview(text: &str, spans: &[mask::Span], style: MaskStyle,
               choices: &[mask::Choice], manual: &[mask::Span]) -> Display {
    let mut marks = Vec::new();
    let mut output = mask::render_mapped(text, spans, style, |piece, range| {
        if let Some(kind) = &piece.kind {
            let decided = choices.iter().any(|c| c.start == piece.start && c.end == piece.end)
                || manual.iter().any(|s| s.start < piece.end && piece.start < s.end);
            marks.push(Mark {
                start: range.start, end: range.end, kind: kind.clone(),
                orig_start: piece.start, orig_end: piece.end, dim: false,
                state: if decided { State::Masked } else { State::Suggested },
            });
        } else {
            for c in choices {
                if c.decision == mask::Decision::Keep && c.start >= piece.start && c.end <= piece.end
                    && c.start < c.end && text.get(c.start..c.end).is_some() {
                    marks.push(Mark {
                        start: range.start + (c.start - piece.start),
                        end: range.start + (c.end - piece.start),
                        orig_start: c.start, orig_end: c.end, dim: false,
                        kind: String::new(), state: State::Kept,
                    });
                }
            }
        }
    });
    marks.sort_by_key(|m| m.orig_start);
    if !output.ends_with('\n') {
        output.push('\n');
    }
    Display { text: output, marks }
}

/// Pointer state the pane keeps between frames.
#[derive(Clone, Debug, Default)]
struct Interaction {
    anchor: usize,
    focus: usize,
    dragging: bool,
    pressed_at: Option<usize>,
}

/// Drops the selection a pane holds, so it does not come back after the user acted on it.
pub fn clear_selection(ui: &mut Ui<'_>, id: &str) {
    ui.local_mut(id, Interaction::default, |s| {
        s.anchor = 0;
        s.focus = 0;
        s.dragging = false;
        s.pressed_at = None;
    });
}

/// What a pane reports.
#[derive(Clone, Debug, Default)]
pub struct PaneResult {
    /// The mark clicked this frame (a press and release on one spot), if any.
    pub clicked_mark: Option<Mark>,
    /// The current selection range, in display bytes.
    pub selection: Range<usize>,
    /// Where the selection's start sits in window coordinates, for a popover.
    pub selection_rect: Option<Rect>,
}

/// Settings for one pane.
pub struct Pane<'a> {
    pub id: &'a str,
    pub text: &'a str,
    pub marks: &'a [Mark],
    pub selectable: bool,
    pub placeholder: &'a str,
    /// Show Markdown as formatting (markers concealed, bold drawn bold).
    pub markdown: bool,
    pub source: bool,
    /// Until the user reveals the source, do not draw glyphs for suggested or masked spans.
    pub hide_source_marks: bool,
    /// A selection to start from when the pane has none of its own, such as a restored one.
    pub seed: Option<Range<usize>>,
}

impl Pane<'_> {
    /// Draws the pane and handles selection and clicks.
    pub fn show(self, ui: &mut Ui<'_>) -> PaneResult {
        let theme = ui.theme();
        let size = if ui.window_size().0 < 940.0 { 18.0 } else { 20.0 };
        let font = super::theme::reading_font(size);
        let faces = Faces { plain: font, bold: font.weight(cpui::FontWeight(700)) };
        let rich = if self.markdown { Rich::markdown(self.text) } else { Rich::default() };
        let line_height = (size * 1.42).round();
        let metrics = ui.font_system().metrics(font);
        let text_color = theme.foreground;
        let selection_color = theme.selection;

        let width = (ui.available_width() - 12.0).max(40.0);
        let layout = wrap_rich(self.text, width, faces, &rich, ui.font_system(), line_height);
        let height = layout.height.max(line_height);
        let top_inset = ((line_height - (metrics.ascent + metrics.descent)) / 2.0).max(0.0);

        let pointer = ui.pointer();
        let pressed = ui.input().pressed;
        let down = ui.input().down;
        let (anchor, focus, dragging, pressed_at) = ui.local_mut(self.id, Interaction::default, |s| {
            (s.anchor, s.focus, s.dragging, s.pressed_at)
        });
        let mut anchor = anchor;
        let mut focus = focus;
        // A style change, later detector pass or new document may invalidate old byte offsets.
        if !self.text.is_char_boundary(anchor) || !self.text.is_char_boundary(focus) {
            (anchor, focus) = (0, 0);
        }
        let mut dragging_now = dragging;
        let mut pressed_at = pressed_at;
        let mut clicked_mark = None;

        if anchor == 0 && focus == 0 {
            if let Some(seed) = &self.seed {
                anchor = seed.start;
                focus = seed.end;
            }
        }

        let text = self.text;
        let marks = self.marks;
        let placeholder = self.placeholder;
        let draw_selection = anchor.min(focus)..anchor.max(focus);
        let canvas = ui.canvas(Sizing::FILL, height).paint(|p| {
            if text.is_empty() && !placeholder.is_empty() {
                p.text(font, (0.0, top_inset), placeholder, theme.muted_foreground);
                return;
            }
            paint(
                p,
                text,
                &layout,
                marks,
                faces,
                &rich,
                top_inset,
                text_color,
                draw_selection,
                selection_color,
                &theme,
                self.source,
                self.hide_source_marks,
            );
        });
        let rect = canvas.rect();

        // The canvas knows its clipping bounds and whether a popover or dialog covers it.
        let local = pointer.map(|(x, y)| (x - rect.x, y - rect.y));
        let inside = canvas.hovered();
        let hit = |ui: &Ui<'_>| {
            local
                .map(|(x, y)| hit_test_rich(self.text, &layout, faces, &rich, ui.font_system(), x, y))
                .unwrap_or(0)
        };

        // Selection snaps to the nearest caret. A click uses the whole painted run,
        // including the right half of the last character and short one-letter names.
        let pointed = if self.selectable && inside {
            local.and_then(|(x, y)| {
                let line = layout.lines.get((y / line_height) as usize)?;
                let measure = |f, s: &str| ui.font_system().measure(f, s);
                self.marks.iter().find(|m| {
                    let start = m.start.max(line.start);
                    let end = m.end.min(line.end);
                    start < end && x >= rich_width(&measure, self.text, &rich, faces, line.start, start)
                        && x < rich_width(&measure, self.text, &rich, faces, line.start, end)
                })
            })
        } else { None };

        if self.selectable {
            if pressed && inside {
                let at = hit(ui);
                anchor = at;
                focus = at;
                dragging_now = true;
                pressed_at = Some(at);
            } else if dragging_now && down {
                focus = hit(ui);
            } else if dragging_now {
                dragging_now = false;
                if let Some(pressed_spot) = pressed_at.take() {
                    if pressed_spot == focus && inside {
                        clicked_mark = pointed.cloned();
                    }
                }
            }
        }

        if !dragging_now && pointed.is_some() {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        if dragging_now || dragging { ui.request_repaint(); }
        let selection = if self.selectable {
            anchor.min(focus)..anchor.max(focus)
        } else {
            0..0
        };

        // Where the selection starts, in window pixels, so the mask popover can sit by it.
        let selection_rect = if selection.start < selection.end {
            let line = layout
                .lines
                .iter()
                .find(|l| selection.start >= l.start && selection.start <= l.end)
                .or(layout.lines.last());
            line.map(|line| {
                let fonts = ui.font_system();
                let x = rich_width(
                    &|f, s| fonts.measure(f, s),
                    self.text,
                    &rich,
                    faces,
                    line.start.min(self.text.len()),
                    selection.start.min(self.text.len()),
                );
                Rect::new(
                    rect.x + x,
                    rect.y + line.top,
                    1.0,
                    layout.line_height,
                )
            })
        } else {
            None
        };

        let double = self.selectable && canvas.double_clicked();
        let mut final_selection = selection;
        if double {
            if let Some((x, y)) = pointer {
                let at = hit_test_rich(text, &layout, faces, &rich, ui.font_system(), x - rect.x, y - rect.y);
                let word = word_at(text, at);
                anchor = word.start;
                focus = word.end;
                final_selection = word;
            }
        }

        ui.local_mut(self.id, Interaction::default, |s| {
            s.anchor = anchor;
            s.focus = focus;
            s.dragging = dragging_now;
            s.pressed_at = pressed_at;
        });

        PaneResult { clicked_mark, selection: final_selection, selection_rect }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    p: &mut Painter<'_>,
    text: &str,
    layout: &Layout,
    marks: &[Mark],
    faces: Faces,
    rich: &Rich,
    top_inset: f32,
    text_color: Color,
    selection: Range<usize>,
    selection_color: Color,
    theme: &cpui::Theme,
    source: bool,
    hide_source_marks: bool,
) {
    for line in &layout.lines {
        let y = line.top + top_inset;
        // Selection underneath.
        if selection.start < selection.end {
            let from = selection.start.max(line.start).min(line.end);
            let to = selection.end.min(line.end).max(line.start);
            if from < to {
                let x0 = measure_prefix(p, faces, rich, text, line.start, from);
                let x1 = measure_prefix(p, faces, rich, text, line.start, to);
                let rect = Rect::new(x0, line.top + 2.0, (x1 - x0).max(1.0), layout.line_height - 4.0);
                p.rect(rect, selection_color);
            }
        }
        // A hidden source or an output bar occupies its measured width. Paint one brush
        // stroke per run, without exposing original glyphs or changing the exported text.
        let ink = super::theme::ink(theme);
        let mut at = line.start;
        let mut x = 0.0f32;
        let first = marks.partition_point(|m| m.end <= line.start);
        for mark in marks[first..].iter().take_while(|m| m.start < line.end) {
            let m_start = mark.start.max(line.start);
            let m_end = mark.end.min(line.end);
            if m_start >= m_end || m_end <= at {
                continue;
            }
            if at < m_start {
                x = draw_runs(p, text, rich, faces, at, m_start, x, y, text_color);
                at = m_start;
            }
            let width = rich_width(&|f, s| p.measure(f, s), text, rich, faces, at, m_end);
            let kept = mark.state == State::Kept;
            let color = if mark.dim { theme.muted_foreground } else { ink };
            let baseline = line.top + layout.line_height - 3.0;
            let output_bar = !source && !kept && is_output_bar(&text[mark.start..mark.end]);
            if (source && hide_source_marks && !kept) || output_bar {
                let inset = (width * 0.1).min(1.7);
                let rect = Rect::new(x + inset, line.top + 4.0, width - 2.0*inset, layout.line_height - 9.0);
                super::theme::stroke(p, rect, color, mark.orig_start, 1.4);
                x += width;
            } else {
                x = draw_runs(p, text, rich, faces, at, m_end, x, y,
                              if kept { text_color } else { color });
            }
            if kept || (source && (!hide_source_marks || mark.state == State::Masked)) {
                let rule = if kept { text_color } else { color };
                p.line((x - width, baseline), (x, baseline), 1.0, rule);
                if kept {
                    p.line((x - width, baseline - 3.0), (x, baseline - 3.0), 1.0, rule);
                }
            }
            at = m_end;
        }
        if at < line.end {
            draw_runs(p, text, rich, faces, at, line.end, x, y, text_color);
        }
    }
}

fn is_output_bar(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c == '█')
}

fn measure_prefix(p: &Painter<'_>, faces: Faces, rich: &Rich, text: &str, line_start: usize, at: usize) -> f32 {
    if at <= line_start {
        return 0.0;
    }
    rich_width(&|f, s| p.measure(f, s), text, rich, faces, line_start, at)
}

/// Draws `text[from..to]` run by run from `x`; returns the x after it.
#[allow(clippy::too_many_arguments)]
fn draw_runs(p: &mut Painter<'_>, text: &str, rich: &Rich, faces: Faces, from: usize, to: usize, mut x: f32, y: f32, color: Color) -> f32 {
    for (range, look) in rich.runs(text, from, to) {
        if look == Look::Hidden {
            continue;
        }
        let font = faces.of(look);
        let slice = &text[range];
        p.text(font, (x, y), slice, color);
        x += p.measure(font, slice);
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::FontSet;

    #[test]
    fn only_full_block_runs_use_the_output_brush() {
        assert!(is_output_bar("████"));
        assert!(!is_output_bar("[NAME]"));
        assert!(!is_output_bar("Jane █"));
        assert!(!is_output_bar(""));
    }

    #[test]
    fn markdown_bold_and_headings_are_concealed_not_removed() {
        let text = "**Jane Doe**\n\n# Letter\nA **b** c ** d** 2**3";
        let rich = Rich::markdown(text);
        assert_eq!(rich.look_at(0), Look::Hidden, "the opening marker");
        assert_eq!(rich.look_at(2), Look::Bold, "the name");
        assert_eq!(rich.look_at(10), Look::Hidden, "the closing marker");
        let heading = text.find("# Letter").unwrap();
        assert_eq!(rich.look_at(heading), Look::Hidden);
        assert_eq!(rich.look_at(heading + 2), Look::Bold);
        let b = text.find("**b**").unwrap();
        assert_eq!(rich.look_at(b + 2), Look::Bold);
        // "** d**" has a space after the opener: left as typed.
        let loose = text.find("** d").unwrap();
        assert_eq!(rich.look_at(loose), Look::Plain);
    }

    #[test]
    fn concealed_markers_take_no_width() {
        let fonts = fonts();
        let faces = Faces::new(14.0);
        let text = "**Jane**";
        let rich = Rich::markdown(text);
        let shown = rich_width(&|f, s| fonts.measure(f, s), text, &rich, faces, 0, text.len());
        assert!((shown - fonts.measure(faces.bold, "Jane")).abs() < 0.01);
        let layout = wrap_rich(text, 1000.0, faces, &rich, &fonts, 20.0);
        // A click right of the name lands at the end of the text, past the hidden marker.
        assert_eq!(hit_test_rich(text, &layout, faces, &rich, &fonts, shown + 20.0, 5.0), text.len());
    }

    fn fonts() -> FontSystem {
        FontSystem::new(&FontSet::default()).unwrap()
    }

    #[test]
    fn wrap_keeps_all_bytes_and_breaks_at_spaces() {
        let fonts = fonts();
        let font = Font::ui(14.0);
        let text = "the quick brown fox jumps over the lazy dog";
        let layout = wrap(text, 80.0, font, &fonts, 20.0);
        assert!(layout.lines.len() > 1);
        assert_eq!(layout.lines.first().unwrap().start, 0);
        assert_eq!(layout.lines.last().unwrap().end, text.len());
        for pair in layout.lines.windows(2) {
            assert!(pair[0].end <= pair[1].start);
        }
    }

    #[test]
    fn wrap_honours_newlines() {
        let fonts = fonts();
        let font = Font::ui(14.0);
        let text = "first\nsecond\nthird";
        let layout = wrap(text, 1000.0, font, &fonts, 20.0);
        assert_eq!(layout.lines.len(), 3);
        assert_eq!(&text[layout.lines[1].start..layout.lines[1].end], "second");
    }

    #[test]
    fn hit_test_is_monotonic_across_a_line() {
        let fonts = fonts();
        let font = Font::ui(14.0);
        let text = "abcdef";
        let layout = wrap(text, 1000.0, font, &fonts, 20.0);
        let a = hit_test(text, &layout, font, &fonts, 0.0, 5.0);
        let b = hit_test(text, &layout, font, &fonts, 1000.0, 5.0);
        assert!(a <= b);
        assert_eq!(b, text.len());
    }

    #[test]
    fn word_at_picks_the_word() {
        let text = "call Marina now";
        let at = text.find("Marina").unwrap() + 2;
        assert_eq!(&text[word_at(text, at)], "Marina");
    }

    #[test]
    fn display_labels_and_marks() {
        let text = "Anna met Boris.";
        let spans = vec![
            crate::mask::Span::new(0, 4, "PERSON"),
            crate::mask::Span::new(9, 14, "PERSON"),
        ];
        let d = preview(text, &spans, MaskStyle::Labels, &[], &[]);
        assert_eq!(d.text, "[Person] met [Person].\n");
        assert_eq!(d.marks.len(), 2);
        assert_eq!(&d.text[d.marks[0].start..d.marks[0].end], "[Person]");
    }

    #[test]
    fn display_pseudonyms_are_consistent() {
        let text = "Anna and Anna";
        let spans = vec![crate::mask::Span::new(0, 4, "PERSON"), crate::mask::Span::new(9, 13, "PERSON")];
        let d = preview(text, &spans, MaskStyle::Pseudonyms, &[], &[]);
        assert_eq!(d.text, "Person 1 and Person 1\n");
    }

    #[test]
    fn wrapping_retains_the_width_of_carried_words_and_utf8_boundaries() {
        let text = "a 1234567\n  Мир  Мир";
        let layout = wrap_with(text, 5.0, 1.0, |_, _| 1.0);
        let rows: Vec<_> = layout.lines.iter().map(|l| &text[l.start..l.end]).collect();
        assert!(rows.iter().all(|l| l.chars().count() <= 5));
        assert_eq!(rows.concat(), text.replace('\n', ""));
    }
}
