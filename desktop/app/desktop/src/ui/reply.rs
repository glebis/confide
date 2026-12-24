//! Local round trip. Only tokens in a copied or saved preview become eligible to restore.
//! Ranges refer to the current document. No mapping goes in settings or the encrypted list.
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use cpui::{t, Ui};

use super::{editor, textpane, theme, Confide, Paste};
use crate::mask::{kind_label, Span};

#[derive(Default)]
pub(super) struct Reply {
    pub tokens: bool,
    pub editing: bool,
    pub shown: bool,
    pub draft: String,
    pub pending: Option<Paste>,
    // Keep only per-kind high-water marks between documents, never the originals.
    issued: HashMap<&'static str, usize>,
    exported: HashMap<String, Range<usize>>,
}

impl Reply {
    pub fn reset(&mut self) {
        *self = Self {
            issued: std::mem::take(&mut self.issued),
            ..Self::default()
        };
    }

    pub fn prepare(&self, original: &str, spans: &mut [Span]) {
        if !self.tokens {
            return;
        }
        // Reserve literal tokens, even inside a hidden span or a custom replacement.
        let mut reserved = HashSet::new();
        let mut reserve = |text: &str| {
            for part in text.split('[').skip(1) {
                if let Some((id, _)) = part.split_once(']') {
                    reserved.insert(format!("[{id}]"));
                }
            }
        };
        reserve(original);
        if spans.iter().any(|s| s.replacement.is_some()) {
            reserve(&crate::mask::render(
                original,
                spans,
                crate::mask::MaskStyle::Labels,
            ));
        }
        let mut numbers = self.issued.clone();
        let mut known = HashMap::new();
        for (token, range) in &self.exported {
            if let Some((label, _)) = token[1..].split_once('-') {
                if !reserved.contains(token) {
                    known.insert((label, &original[range.clone()]), token.clone());
                }
            }
        }
        // Resolved spans are in source order. Previewing never commits a number.
        for span in spans {
            if span.replacement.is_some() || span.kind == "BLACKOUT" {
                continue;
            }
            let Some(value) = original.get(span.start..span.end) else {
                continue;
            };
            let label = kind_label(&span.kind);
            let token = known.entry((label, value)).or_insert_with(|| {
                let n = numbers.entry(label).or_default();
                loop {
                    *n += 1;
                    let token = format!("[{label}-{n}]");
                    if !reserved.contains(&token) {
                        break token;
                    }
                }
            });
            span.replacement = Some(token.clone());
        }
    }

    // Only successful exports issue numbers. Match by source range so custom
    // replacements that look like tokens never become restoration keys.
    pub fn remember(&mut self, display: &textpane::Display, spans: &[Span]) {
        if !self.tokens {
            return;
        }
        // A custom replacement introduced on a later check can reuse a
        // previously issued ID. Retire that ID instead of guessing its meaning.
        for value in spans.iter().filter_map(|s| s.replacement.as_deref()) {
            for part in value.split('[').skip(1) {
                if let Some((id, _)) = part.split_once(']') {
                    self.exported.remove(&format!("[{id}]"));
                }
            }
        }
        for m in display
            .marks
            .iter()
            .filter(|m| m.state != textpane::State::Kept)
        {
            let Ok(i) = spans.binary_search_by_key(&m.orig_start, |s| s.start) else {
                continue;
            };
            let s = &spans[i];
            if s.end != m.orig_end || s.replacement.is_some() || s.kind == "BLACKOUT" {
                continue;
            }
            let token = &display.text[m.start..m.end];
            let label = kind_label(&s.kind);
            let Some(n) = token
                .strip_prefix(&format!("[{label}-"))
                .and_then(|v| v.strip_suffix(']'))
                .and_then(|v| v.parse::<usize>().ok())
            else {
                continue;
            };
            let last = self.issued.entry(label).or_default();
            *last = (*last).max(n);
            self.exported
                .entry(token.to_owned())
                .or_insert(s.start..s.end);
        }
    }

    pub fn available(&self) -> bool {
        !self.exported.is_empty()
    }

    // One pass over the reply, never over inserted originals. Unrecognised tokens stay literal.
    fn restore(&self, original: &str) -> (textpane::Display, usize) {
        let mut out = textpane::Display::default();
        let mut count = 0;
        let mut from = 0;
        let mut open = None;
        for (i, ch) in self.draft.char_indices() {
            if ch == '[' {
                open = Some(i);
            }
            if ch != ']' {
                continue;
            }
            let Some(start) = open.take() else { continue };
            let Some(range) = self.exported.get(&self.draft[start..=i]) else {
                continue;
            };
            let Some(value) = original.get(range.clone()) else {
                continue;
            };
            count += 1;
            if self.shown {
                out.text.push_str(&self.draft[from..start]);
                let at = out.text.len();
                out.text.push_str(value);
                out.marks.push(textpane::Mark {
                    start: at,
                    end: out.text.len(),
                    orig_start: range.start,
                    orig_end: range.end,
                    kind: String::new(),
                    dim: false,
                    state: textpane::State::Kept,
                });
                from = i + 1;
            }
        }
        if self.shown {
            out.text.push_str(&self.draft[from..]);
        }
        (out, count)
    }
}

pub(super) fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    let reply = &mut app.reply;
    let theme = ui.theme();
    ui.column().fill().p(20.0).gap(16.0).children(|ui| {
        ui.row().w_fill().items_center().gap(14.0).children(|ui| {
            if ui.button(t!("back-review")).outline().clicked() {
                reply.editing = false;
                reply.shown = false;
                reply.pending = None;
            }
            ui.text(t!("restore-reply")).font_bold().text_size(23.0);
        });
        ui.text(t!("restore-help")).w_fill();
        ui.row().fill().gap(16.0).children(|ui| {
            ui.column()
                .fill()
                .p(16.0)
                .gap(12.0)
                .bg(theme.surface)
                .children(|ui| {
                    ui.text(t!("reply-input")).font_semibold();
                    let before = reply.shown.then(|| reply.draft.clone());
                    let focus = reply.pending.is_some();
                    let area = editor::show(
                        ui,
                        "reply-editor",
                        &mut reply.draft,
                        &t!("reply-placeholder").to_string(),
                        &mut reply.pending,
                    );
                    if focus {
                        ui.focus(&area);
                    }
                    if before.is_some_and(|s| reply.draft != s) {
                        reply.shown = false;
                    }
                    ui.row().w_fill().items_center().children(|ui| {
                        if ui.button(t!("paste-from-clipboard")).outline().clicked() {
                            let text = app
                                .clipboard_for_test
                                .take()
                                .or_else(|| ui.clipboard_text());
                            reply.pending = text.map(Paste::at_caret);
                            reply.shown = false;
                        }
                        ui.spacer();
                        if ui.button(t!("clear")).link().clicked() {
                            reply.draft.clear();
                            reply.shown = false;
                        }
                    });
                });
            ui.column()
                .fill()
                .p(16.0)
                .gap(12.0)
                .bg(theme::sheet(&theme))
                .children(|ui| {
                    let (restored, count) = reply.restore(&app.original);
                    ui.text(t!("private-preview")).font_bold().text_size(19.0);
                    ui.text(t!("matches", n = count)).text_sm();
                    if reply.shown {
                        ui.text(t!("restored-note")).text_sm().w_fill();
                    }
                    if reply.shown {
                        ui.scroll().fill().children(|ui| {
                            textpane::Pane {
                                id: "restored-pane",
                                text: &restored.text,
                                marks: &restored.marks,
                                selectable: false,
                                placeholder: "",
                                markdown: false,
                                source: false,
                                hide_source_marks: false,
                                seed: None,
                            }
                            .show(ui);
                        });
                        ui.row().w_fill().items_center().children(|ui| {
                            if ui.button(t!("hide-details")).small().outline().clicked() {
                                reply.shown = false;
                            }
                            ui.spacer();
                            if ui.button(t!("copy-private")).small().primary().clicked() {
                                let copied = crate::clipboard::copy_private(ui, &restored.text);
                                app.toast = Some(if copied {
                                    t!("copied-private").to_string()
                                } else {
                                    t!("copy-failed").to_string()
                                });
                            }
                        });
                    } else {
                        ui.text(if count == 0 && !reply.draft.is_empty() {
                            t!("no-matches")
                        } else {
                            t!("restore-warning")
                        })
                        .w_fill();
                        ui.spacer();
                        if ui
                            .button(t!("restore-show"))
                            .primary()
                            .disabled(count == 0)
                            .clicked()
                        {
                            reply.shown = true;
                        }
                    }
                });
        });
        ui.text(t!("reply-memory")).muted().text_sm().w_fill();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mask::Decision, settings::Settings};

    #[test]
    fn only_exact_exported_tokens_restore_and_only_until_document_changes() {
        let mut app = Confide::for_test(Settings::default());
        let original = "Мира / Rowan / Finn / West";
        let mut spans: Vec<_> = ["Мира", "Rowan", "Finn", "West"]
            .iter()
            .map(|name| {
                let at = original.find(name).unwrap();
                Span::new(at, at + name.len(), "PERSON")
            })
            .collect();
        spans[2].replacement = Some("Guest".into());
        spans[3].kind = "BLACKOUT".into();
        app.set_result_for_test(original.into(), spans.clone());
        app.reply.tokens = true;
        let display = app.preview();
        assert_eq!(display.text, app.plain_text());
        let tokens: Vec<_> = app.safe_text().split(" / ").map(String::from).collect();
        assert_eq!(&tokens[..2], &["[Person-1]", "[Person-2]"]);
        assert_eq!(tokens[2], "Guest");
        assert_eq!(tokens[3], "[Blacked out]");
        app.reply.draft = format!(
            "{} & {} · {} · [Person] · Guest · [Blacked out]",
            tokens[1],
            tokens[0],
            tokens[0].to_lowercase()
        );
        assert_eq!(app.reply.restore(original).1, 0);
        app.reply.remember(&display, &app.resolved());
        let (hidden, n) = app.reply.restore(original);
        assert!(hidden.text.is_empty());
        assert_eq!(n, 2);
        app.reply.shown = true;
        let (out, _) = app.reply.restore(original);
        assert_eq!(
            out.text,
            format!(
                "Rowan & Мира · {} · [Person] · Guest · [Blacked out]",
                tokens[0].to_lowercase()
            )
        );
        assert_eq!(out.marks.len(), 2);
        app.decide(0, "Мира".len(), Decision::Keep);
        assert!(app.safe_text().contains(&tokens[1]));
        app.set_result_for_test(original.into(), spans);
        app.reply.tokens = true;
        assert!(!app.safe_text().contains(&tokens[1]));
        assert!(!app.reply.available());
        assert!(!app.reply.shown);
        assert!(app.reply.draft.is_empty());
    }

    #[test]
    fn a_later_literal_retires_an_exported_token() {
        let mut app = Confide::for_test(Settings::default());
        let original = "Mira Vale";
        app.set_result_for_test(original.into(), vec![Span::new(0, 4, "PERSON")]);
        app.reply.tokens = true;
        app.reply.remember(&app.preview(), &app.resolved());
        let mut extra = Span::new(5, 9, "OTHER");
        extra.replacement = Some("Guest [Person-1]".into());
        app.engine_spans.push(extra);
        let display = app.preview();
        assert_eq!(display.text, "[Person-2] Guest [Person-1]\n");
        app.reply.remember(&display, &app.resolved());
        app.reply.draft = display.text;
        app.reply.shown = true;
        assert_eq!(
            app.reply.restore(original).0.text,
            "Mira Guest [Person-1]\n"
        );
    }

    #[test]
    fn short_tokens_skip_literals_and_survive_review_edits() {
        let mut app = Confide::for_test(Settings::default());
        let original = "[Person-1] Ada Max Ada Oslo Guest";
        let mut spans = Vec::new();
        for (name, kind) in [
            ("Ada", "PERSON"),
            ("Max", "PERSON"),
            ("Oslo", "LOCATION"),
            ("Guest", "PERSON"),
        ] {
            for (at, _) in original.match_indices(name) {
                let mut span = Span::new(at, at + name.len(), kind);
                if name == "Guest" {
                    span.replacement = Some("[Person-2]".into());
                }
                spans.push(span);
            }
        }
        app.set_result_for_test(original.into(), spans);
        app.reply.tokens = true;
        let display = app.preview();
        assert_eq!(
            display.text,
            "[Person-1] [Person-3] [Person-4] [Person-3] [Place-1] [Person-2]\n"
        );
        app.reply.remember(&display, &app.resolved());
        app.reply.draft = "[Person-4] [Person-1] [Person-2] [Place-1] [Person-99]".into();
        app.reply.shown = true;
        assert_eq!(
            app.reply.restore(original).0.text,
            "Max [Person-1] [Person-2] Oslo [Person-99]"
        );
        let at = original.find("Ada").unwrap();
        app.decide(at, at + 3, Decision::Keep);
        assert!(app.safe_text().contains("Ada [Person-4] [Person-3]"));
        app.reply.reset();
        app.reply.tokens = true;
        assert!(app.safe_text().contains("Ada [Person-5] [Person-6]"));
        assert!(!app.reply.available());
    }
}
