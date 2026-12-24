//! A borderless multiline editor drawn on a canvas: the paste area of Home.
//!
//! cpui's `TextInput` always draws its own frame and fill — its borderless `bare` mode is not
//! public — which the mockup's single dashed drop area has no room for, so this module draws the
//! text, the selection, the caret and the IME composition itself.
//!
//! It handles typing and paste (cpui delivers both, and Command/Ctrl+V, as `Input::text`),
//! selection by pointer, select all, copy, cut, undo/redo, the editing keys, and reports the caret
//! to the input method so the candidate window opens next to it.

use std::ops::Range;

use cpui::{t, Font, Key, Rect, Shortcut, Sizing, Ui};

use super::paste::Paste;
use super::textpane::{self, Layout};

/// How far the text sits from the top-left of the box, in logical pixels.
const PAD: f32 = 2.0;
/// How many undo steps to keep.
const UNDO_LIMIT: usize = 100;

/// What a change was, so consecutive typing or deleting is one undo step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Insert,
    Delete,
    Paste,
}

/// One undo step: the whole text and where the caret and anchor were.
#[derive(Clone, Debug)]
struct Snapshot {
    text: String,
    caret: usize,
    anchor: usize,
}

/// The editor's state between frames.
#[derive(Clone, Copy, Debug, Default)]
struct CaretState {
    caret: usize,
    anchor: usize,
    dragging: bool,
    last_edit: Option<EditKind>,
}

/// A cached wrapped layout, reused while the text and width stay the same.
#[derive(Clone)]
struct Cache {
    hash: u64,
    width: f32,
    layout: Layout,
}

impl Default for Cache {
    fn default() -> Self {
        Cache { hash: 0, width: -1.0, layout: Layout::default() }
    }
}

/// Draws the editor filling its parent and applies editing to `text`. Returns the canvas's
/// response so callers can focus it. `pending` holds text a "Paste from clipboard" link or a
/// window-level paste asked for; it is applied here, in the editor's own scope, so it shares the
/// caret and undo state.
pub fn show(
    ui: &mut Ui<'_>,
    id: &'static str,
    text: &mut String,
    placeholder: &str,
    pending: &mut Option<Paste>,
) -> cpui::Response {
    let theme = ui.theme();
    let size = theme.font_size;
    let font = Font::ui(size);
    let line_height = (size * 1.55).round();
    let ink = theme.foreground;
    let muted = theme.muted_foreground;
    let selection_color = theme.selection;
    let width = (ui.available_width() - 2.0 * PAD).max(20.0);

    ui.scroll().fill().w_fill().children(|ui| {
        // `Ui::local` keeps a slot only while it is touched every frame; the undo stacks are
        // written only on edits, so touch them here.
        ui.local_mut((id, "undo"), Vec::<Snapshot>::default, |_| {});
        ui.local_mut((id, "redo"), Vec::<Snapshot>::default, |_| {});
        let mut state = ui.local(id, CaretState::default);
        let mut caret = clamp(text, state.caret.min(text.len()));
        let mut anchor = clamp(text, state.anchor.min(text.len()));
        let mut dragging = state.dragging;
        let mut last_edit = state.last_edit;
        let mut layout = cached_layout(ui, id, text, width, font, line_height);
        let box_height = layout.height.max(line_height) + 2.0 * PAD;
        let mut caret_offset = caret_x(ui.font_system(), text, &layout, caret, font);

        let area = ui
            .canvas(Sizing::FILL, box_height)
            .ime()
            .aria_role(cpui::accesskit::Role::MultilineTextInput)
            .aria_value(if text.is_empty() { placeholder } else { text.as_str() })
            .paint(|p| {
                let focused = p.response().focused();
                let preedit = p
                    .ime()
                    .map(|ime| (ime.preedit().to_string(), ime.preedit_cursor()))
                    .unwrap_or_default();
                let selection = selection(caret, anchor);
                if selection.start < selection.end {
                    paint_selection(p, text, &layout, font, selection.clone(), selection_color);
                }
                if text.is_empty() && preedit.0.is_empty() && !placeholder.is_empty() {
                    p.text(font, (PAD, PAD), placeholder, muted);
                } else {
                    for line in &layout.lines {
                        let slice = &text[line.start.min(text.len())..line.end.min(text.len())];
                        if !slice.is_empty() {
                            p.text(font, (PAD, line.top + PAD), slice, ink);
                        }
                    }
                }
                // The input method's composing text, underlined at the caret.
                if !preedit.0.is_empty() {
                    let x = caret_offset + PAD;
                    let y = textpane::caret_line(&layout, caret).unwrap_or(0.0) + PAD;
                    p.text(font, (x, y), &preedit.0, ink);
                    let end = x + p.measure(font, &preedit.0);
                    p.line((x, y + line_height - 3.0), (end, y + line_height - 3.0), 1.0, ink);
                    if let Some(range) = preedit.1.filter(|r| !r.is_empty()) {
                        let from = range.start.min(preedit.0.len());
                        let to = range.end.min(preedit.0.len());
                        let x0 = x + p.measure(font, &preedit.0[..from]);
                        let x1 = x0 + p.measure(font, &preedit.0[from..to]);
                        let base = y + line_height - 3.0;
                        p.line((x0, base), (x1, base), 2.0, ink);
                    }
                }
                if focused {
                    let y = textpane::caret_line(&layout, caret).unwrap_or(0.0) + PAD;
                    p.rect(Rect::new(caret_offset + PAD, y, 1.5, line_height - 4.0), ink);
                }
            });

        // Pointer: a press places the caret and starts a selection, a drag extends it.
        let (pressed, down, shift, typed, keys, shortcuts) = {
            let input = ui.input();
            (
                input.pressed,
                input.down,
                input.shift,
                input.text.clone(),
                input.keys.clone(),
                input.shortcuts.clone(),
            )
        };
        let rect = area.rect();
        if let Some((x, y)) = ui.pointer() {
            // `hovered` is false under a dialog, so a press there does not move this caret.
            let start = pressed && area.hovered();
            if start || (dragging && down) {
                let at = textpane::hit_test(
                    text,
                    &layout,
                    font,
                    ui.font_system(),
                    x - rect.x - PAD,
                    y - rect.y - PAD,
                );
                if start && !dragging {
                    anchor = at;
                    last_edit = None;
                }
                caret = at;
                dragging = down || pressed;
            } else if dragging {
                dragging = false;
            }
        }
        if area.hovered() || dragging {
            ui.set_cursor(cpui::CursorIcon::Text);
        }

        let mut changed = false;

        // A paste the "Paste from clipboard" link or a window-level paste asked for.
        // The same Cmd+V that triggered a window-level paste also reaches this editor as typed
        // text, on that frame or a frame or two later once it has focus. Drop that echo.
        let mut typed = typed;
        if !typed.is_empty() && PASTE_ECHO.with(|e| take_echo(&mut e.borrow_mut(), &typed)) {
            typed.clear();
        }
        PASTE_ECHO.with(|e| tick_echo(&mut e.borrow_mut()));
        if let Some(paste) = pending.take() {
            typed.clear();
            PASTE_ECHO.with(|e| *e.borrow_mut() = Some((paste.text.clone(), ECHO_FRAMES)));
            let insert = normalize_newlines(&paste.text);
            record(ui, id, text, caret, anchor, EditKind::Paste, last_edit);
            // A window-level paste lands at the end, so typing already in the field is kept and
            // the caret finishes there; the link keeps the caret's place.
            if paste.at_end {
                caret = text.len();
                anchor = caret;
            }
            let range = selection(caret, anchor);
            text.replace_range(range.clone(), &insert);
            caret = range.start + insert.len();
            anchor = caret;
            last_edit = Some(EditKind::Paste);
            changed = true;
        }

        // Right-click: Undo, Cut, Copy, Paste, Select all. Declared before the keys are read, so
        // its Up/Down do not also move the caret.
        let menu = ui.context_menu(&area).children(|ui| {
            let mut action = None;
            if ui.menu_item(t!("undo")).clicked() {
                action = Some(MenuAction::Undo);
            }
            if ui.menu_item(t!("cut")).clicked() {
                action = Some(MenuAction::Cut);
            }
            if ui.menu_item(t!("copy")).clicked() {
                action = Some(MenuAction::Copy);
            }
            if ui.menu_item(t!("paste")).clicked() {
                action = ui.clipboard_text().map(MenuAction::Paste);
            }
            ui.menu_separator();
            if ui.menu_item(t!("select-all")).clicked() {
                action = Some(MenuAction::SelectAll);
            }
            action
        });
        let menu_open = menu.is_some();

        if area.focused() && !menu_open {
            let undo = shortcuts.contains(&Shortcut::command('z'));
            let redo = shortcuts.contains(&Shortcut::command('z').shift());
            let paste = shortcuts.contains(&Shortcut::command('v'));
            if undo && !redo {
                if let Some((c, a)) = undo_step(ui, id, text, caret, anchor) {
                    caret = c;
                    anchor = a;
                    last_edit = None;
                    changed = true;
                }
            } else if redo {
                if let Some((c, a)) = redo_step(ui, id, text, caret, anchor) {
                    caret = c;
                    anchor = a;
                    last_edit = None;
                    changed = true;
                }
            } else {
                if !typed.is_empty() {
                    let insert = normalize_newlines(&typed);
                    // A multi-character paste is its own undo step; single typed characters
                    // coalesce into one, so holding a key back does not fill the undo stack.
                    let kind = if paste || insert.chars().nth(1).is_some() {
                        EditKind::Paste
                    } else {
                        EditKind::Insert
                    };
                    record(ui, id, text, caret, anchor, kind, last_edit);
                    let range = selection(caret, anchor);
                    text.replace_range(range.clone(), &insert);
                    caret = range.start + insert.len();
                    anchor = caret;
                    last_edit = Some(kind);
                    changed = true;
                }
                for key in keys {
                    match key {
                        Key::Backspace => {
                            let range = selection(caret, anchor);
                            if range.start < range.end {
                                record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                                text.replace_range(range.clone(), "");
                                caret = range.start;
                                anchor = caret;
                                last_edit = Some(EditKind::Delete);
                                changed = true;
                            } else if let Some(prev) = prev_boundary(text, caret) {
                                record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                                text.replace_range(prev..caret, "");
                                caret = prev;
                                anchor = caret;
                                last_edit = Some(EditKind::Delete);
                                changed = true;
                            }
                        }
                        Key::Delete => {
                            let range = selection(caret, anchor);
                            if range.start < range.end {
                                record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                                text.replace_range(range.clone(), "");
                                caret = range.start;
                                anchor = caret;
                                last_edit = Some(EditKind::Delete);
                                changed = true;
                            } else if let Some(next) = next_boundary(text, caret) {
                                record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                                text.replace_range(caret..next, "");
                                last_edit = Some(EditKind::Delete);
                                changed = true;
                            }
                        }
                        Key::Enter => {
                            record(ui, id, text, caret, anchor, EditKind::Insert, last_edit);
                            let range = selection(caret, anchor);
                            text.replace_range(range.clone(), "\n");
                            caret = range.start + 1;
                            anchor = caret;
                            last_edit = Some(EditKind::Insert);
                            changed = true;
                        }
                        Key::Left => {
                            let to = if shift {
                                prev_boundary(text, caret).unwrap_or(0)
                            } else if caret != anchor {
                                selection(caret, anchor).start
                            } else {
                                prev_boundary(text, caret).unwrap_or(0)
                            };
                            caret = to;
                            if !shift {
                                anchor = to;
                                last_edit = None;
                            }
                        }
                        Key::Right => {
                            let to = if shift {
                                next_boundary(text, caret).unwrap_or(text.len())
                            } else if caret != anchor {
                                selection(caret, anchor).end
                            } else {
                                next_boundary(text, caret).unwrap_or(text.len())
                            };
                            caret = to;
                            if !shift {
                                anchor = to;
                                last_edit = None;
                            }
                        }
                        Key::WordLeft => {
                            let from = if !shift && caret != anchor {
                                selection(caret, anchor).start
                            } else {
                                caret
                            };
                            caret = prev_word(text, from);
                            if !shift {
                                anchor = caret;
                                last_edit = None;
                            }
                        }
                        Key::WordRight => {
                            let from = if !shift && caret != anchor {
                                selection(caret, anchor).end
                            } else {
                                caret
                            };
                            caret = next_word(text, from);
                            if !shift {
                                anchor = caret;
                                last_edit = None;
                            }
                        }
                        Key::Up | Key::Down => {
                            let step = if key == Key::Up { -1 } else { 1 };
                            caret = vertical(text, &layout, caret, step);
                            if !shift {
                                anchor = caret;
                                last_edit = None;
                            }
                        }
                        Key::Home => {
                            caret = line_of(&layout, caret).map(|l| l.start).unwrap_or(0);
                            if !shift {
                                anchor = caret;
                                last_edit = None;
                            }
                        }
                        Key::End => {
                            caret = line_of(&layout, caret).map(|l| l.end).unwrap_or(text.len());
                            if !shift {
                                anchor = caret;
                                last_edit = None;
                            }
                        }
                        Key::SelectAll => {
                            anchor = 0;
                            caret = text.len();
                            last_edit = None;
                        }
                        Key::Copy => {
                            let range = selection(caret, anchor);
                            if range.start < range.end {
                                crate::clipboard::copy_private(ui, &text[range]);
                            }
                        }
                        Key::Cut => {
                            let range = selection(caret, anchor);
                            // Cut removes the text only once it is safely on the clipboard.
                            if range.start < range.end
                                && crate::clipboard::copy_private(ui, &text[range.clone()])
                            {
                                record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                                text.replace_range(range.clone(), "");
                                caret = range.start;
                                anchor = caret;
                                last_edit = Some(EditKind::Delete);
                                changed = true;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        if let Some(Some(action)) = menu {
            match action {
                MenuAction::Undo => {
                    if let Some((c, a)) = undo_step(ui, id, text, caret, anchor) {
                        caret = c;
                        anchor = a;
                        last_edit = None;
                        changed = true;
                    }
                }
                MenuAction::Copy => {
                    let range = selection(caret, anchor);
                    if range.start < range.end {
                        crate::clipboard::copy_private(ui, &text[range]);
                    }
                }
                MenuAction::Cut => {
                    let range = selection(caret, anchor);
                    // Cut removes the text only once it is safely on the clipboard.
                    if range.start < range.end
                        && crate::clipboard::copy_private(ui, &text[range.clone()])
                    {
                        record(ui, id, text, caret, anchor, EditKind::Delete, last_edit);
                        text.replace_range(range.clone(), "");
                        caret = range.start;
                        anchor = caret;
                        last_edit = Some(EditKind::Delete);
                        changed = true;
                    }
                }
                MenuAction::Paste(insert) => {
                    let insert = normalize_newlines(&insert);
                    record(ui, id, text, caret, anchor, EditKind::Paste, last_edit);
                    let range = selection(caret, anchor);
                    text.replace_range(range.clone(), &insert);
                    caret = range.start + insert.len();
                    anchor = caret;
                    last_edit = Some(EditKind::Paste);
                    changed = true;
                }
                MenuAction::SelectAll => {
                    anchor = 0;
                    caret = text.len();
                    last_edit = None;
                }
            }
        }

        caret = clamp(text, caret.min(text.len()));
        anchor = clamp(text, anchor.min(text.len()));
        if changed {
            layout = cached_layout(ui, id, text, width, font, line_height);
            caret_offset = caret_x(ui.font_system(), text, &layout, caret, font);
        }
        if area.focused() {
            let line_top = textpane::caret_line(&layout, caret).unwrap_or(0.0);
            ui.set_ime_caret(&area, Rect::new(caret_offset + PAD, line_top + PAD, 1.5, line_height));
        }
        state.caret = caret;
        state.anchor = anchor;
        state.dragging = dragging;
        state.last_edit = last_edit;
        ui.local_mut(id, CaretState::default, |s| *s = state);
        area
    })
}

enum MenuAction {
    Undo,
    Cut,
    Copy,
    Paste(String),
    SelectAll,
}

/// Wraps `text`, reusing the previous layout while the text and width are unchanged.
fn cached_layout(
    ui: &mut Ui<'_>,
    id: &'static str,
    text: &str,
    width: f32,
    font: Font,
    line_height: f32,
) -> Layout {
    let hash = text_hash(text.as_bytes());
    let cached = ui.local((id, "layout"), Cache::default);
    if cached.hash == hash && (cached.width - width).abs() < 0.01 {
        return cached.layout;
    }
    let layout = textpane::wrap(text, width, font, ui.font_system(), line_height);
    ui.local_mut((id, "layout"), Cache::default, |cache| {
        cache.hash = hash;
        cache.width = width;
        cache.layout = layout.clone();
    });
    layout
}

/// FNV-1a over the text, cheap enough for a 200k-character document every frame.
fn text_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn record(
    ui: &mut Ui<'_>,
    id: &'static str,
    text: &str,
    caret: usize,
    anchor: usize,
    kind: EditKind,
    last: Option<EditKind>,
) {
    if last == Some(kind) && matches!(kind, EditKind::Insert | EditKind::Delete) {
        return;
    }
    let snapshot = Snapshot { text: text.to_string(), caret, anchor };
    ui.local_mut((id, "undo"), Vec::<Snapshot>::default, |stack| {
        stack.push(snapshot);
        if stack.len() > UNDO_LIMIT {
            stack.remove(0);
        }
    });
    ui.local_mut((id, "redo"), Vec::<Snapshot>::default, |stack| stack.clear());
}

fn undo_step(
    ui: &mut Ui<'_>,
    id: &'static str,
    text: &mut String,
    caret: usize,
    anchor: usize,
) -> Option<(usize, usize)> {
    let snapshot = ui.local_mut((id, "undo"), Vec::<Snapshot>::default, Vec::pop)?;
    let current = Snapshot { text: text.clone(), caret, anchor };
    ui.local_mut((id, "redo"), Vec::<Snapshot>::default, |stack| stack.push(current));
    *text = snapshot.text;
    Some((clamp(text, snapshot.caret), clamp(text, snapshot.anchor)))
}

fn redo_step(
    ui: &mut Ui<'_>,
    id: &'static str,
    text: &mut String,
    caret: usize,
    anchor: usize,
) -> Option<(usize, usize)> {
    let snapshot = ui.local_mut((id, "redo"), Vec::<Snapshot>::default, Vec::pop)?;
    let current = Snapshot { text: text.clone(), caret, anchor };
    ui.local_mut((id, "undo"), Vec::<Snapshot>::default, |stack| stack.push(current));
    *text = snapshot.text;
    Some((clamp(text, snapshot.caret), clamp(text, snapshot.anchor)))
}

/// CRLF and a lone CR become LF, as the rest of the app stores text.
/// Frames during which typed text identical to a window-level paste is treated as its echo.
const ECHO_FRAMES: u8 = 3;

thread_local! {
    /// The last window-level paste and how many more frames its echo may still arrive.
    static PASTE_ECHO: std::cell::RefCell<Option<(String, u8)>> = const { std::cell::RefCell::new(None) };
}

/// True (and forgets the paste) when `typed` is the echo of the last window-level paste.
fn take_echo(echo: &mut Option<(String, u8)>, typed: &str) -> bool {
    let hit = matches!(echo, Some((text, _)) if text == typed || normalize_newlines(text) == normalize_newlines(typed));
    if hit {
        *echo = None;
    }
    hit
}

/// Counts down the echo window, one frame per call.
fn tick_echo(echo: &mut Option<(String, u8)>) {
    if let Some((_, left)) = echo {
        if *left <= 1 {
            *echo = None;
        } else {
            *left -= 1;
        }
    }
}

fn normalize_newlines(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

fn clamp(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn selection(caret: usize, anchor: usize) -> Range<usize> {
    caret.min(anchor)..caret.max(anchor)
}

fn caret_x(fonts: &cpui::FontSystem, text: &str, layout: &Layout, caret: usize, font: Font) -> f32 {
    let Some(line) = line_of(layout, caret) else {
        return 0.0;
    };
    let to = caret.clamp(line.start.min(text.len()), line.end.min(text.len()));
    fonts.measure(font, &text[line.start..to])
}

fn line_of(layout: &Layout, at: usize) -> Option<&textpane::Line> {
    layout
        .lines
        .iter()
        .find(|line| at >= line.start && at <= line.end)
        .or_else(|| layout.lines.last())
}

fn vertical(text: &str, layout: &Layout, caret: usize, step: i32) -> usize {
    let Some(line) = line_of(layout, caret) else {
        return caret;
    };
    let index = layout.lines.iter().position(|l| l.start == line.start).unwrap_or(0) as i32;
    let target = index + step;
    if target < 0 || target as usize >= layout.lines.len() {
        return caret;
    }
    let column = caret.saturating_sub(line.start);
    let next = &layout.lines[target as usize];
    let mut at = (next.start + column).min(next.end);
    while at > next.start && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn prev_boundary(text: &str, at: usize) -> Option<usize> {
    let at = at.min(text.len());
    if at == 0 {
        return None;
    }
    text[..at].char_indices().next_back().map(|(i, _)| i)
}

fn next_boundary(text: &str, at: usize) -> Option<usize> {
    if at >= text.len() {
        return None;
    }
    let mut it = text[at..].char_indices();
    it.next();
    Some(it.next().map(|(i, _)| at + i).unwrap_or(text.len()))
}

fn prev_word(text: &str, at: usize) -> usize {
    let mut i = clamp(text, at);
    while i > 0 {
        let (prev, ch) = text[..i].char_indices().next_back().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        i = prev;
    }
    while i > 0 {
        let (prev, ch) = text[..i].char_indices().next_back().unwrap();
        if ch.is_whitespace() {
            break;
        }
        i = prev;
    }
    i
}

fn next_word(text: &str, at: usize) -> usize {
    let mut i = clamp(text, at);
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    while i < text.len() {
        let ch = text[i..].chars().next().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    i
}

fn paint_selection(
    p: &mut cpui::Painter<'_>,
    text: &str,
    layout: &Layout,
    font: Font,
    selection: Range<usize>,
    color: cpui::Color,
) {
    for line in &layout.lines {
        let from = selection.start.max(line.start).min(line.end);
        let to = selection.end.min(line.end).max(line.start);
        if from < to {
            let start = line.start.min(text.len());
            let x0 = if from > start { p.measure(font, &text[start..from]) } else { 0.0 };
            let x1 = if to > start { p.measure(font, &text[start..to]) } else { 0.0 };
            let rect = Rect::new(x0, line.top + 2.0, (x1 - x0).max(1.0), layout.line_height - 4.0);
            p.rect(rect, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_echo_is_dropped_once_within_its_window() {
        let mut echo = Some(("Мария\r\nиз Казани".to_string(), ECHO_FRAMES));
        tick_echo(&mut echo);
        assert!(take_echo(&mut echo, "Мария\nиз Казани"), "normalized echo matches");
        assert!(!take_echo(&mut echo, "Мария\nиз Казани"), "only once");
        let mut echo = Some(("abc".to_string(), ECHO_FRAMES));
        for _ in 0..ECHO_FRAMES {
            tick_echo(&mut echo);
        }
        assert!(!take_echo(&mut echo, "abc"), "expires after the window");
        let mut echo = Some(("abc".to_string(), ECHO_FRAMES));
        assert!(!take_echo(&mut echo, "x"), "typing other text is kept");
    }

    #[test]
    fn crlf_becomes_lf() {
        assert_eq!(normalize_newlines("a\r\nb\rc"), "a\nb\nc");
        assert_eq!(normalize_newlines("a\nb"), "a\nb");
    }

    #[test]
    fn word_motion_stops_at_whitespace() {
        let text = "Marina  called Boris";
        assert_eq!(prev_word(text, text.len()), text.find("Boris").unwrap());
        assert_eq!(next_word(text, 0), text.find("called").unwrap());
    }

    #[test]
    fn boundaries_are_char_boundaries() {
        let text = "aМаринаb";
        assert_eq!(prev_boundary(text, 5), Some(3));
        assert_eq!(next_boundary(text, 1), Some(3));
        assert_eq!(clamp(text, 8), 7);
    }

    #[test]
    fn hash_differs_on_one_byte() {
        assert_ne!(text_hash(b"abc"), text_hash(b"abd"));
    }
}
