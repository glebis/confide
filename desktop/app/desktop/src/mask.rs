//! Spans, mask decisions and rendering of the safe text.
//!
//! All offsets are UTF-8 byte offsets into the original text, as the engine reports them.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ops::Range;

/// One region of text the engine or the user marked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: String,
    #[serde(default)]
    pub layer: String,
    /// Text to show in place of the masked original, when the user set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement: Option<String>,
}

impl Span {
    pub fn new(start: usize, end: usize, kind: impl Into<String>) -> Span {
        Span {
            start,
            end,
            kind: canonical_kind(&kind.into()).to_string(),
            layer: "user".into(),
            replacement: None,
        }
    }

    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }
}

/// How masked text is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MaskStyle {
    /// `[Person]`, `[Place]`, …
    #[default]
    Labels,
    /// `Person 1`, `Place 2`, … kept consistent for the same original text.
    Pseudonyms,
    /// Black bars.
    BlackBars,
}

impl MaskStyle {
    pub fn key(self) -> &'static str {
        match self {
            MaskStyle::Labels => "labels",
            MaskStyle::Pseudonyms => "pseudonyms",
            MaskStyle::BlackBars => "bars",
        }
    }

    pub fn from_key(key: &str) -> MaskStyle {
        match key {
            "pseudonyms" => MaskStyle::Pseudonyms,
            "bars" => MaskStyle::BlackBars,
            _ => MaskStyle::Labels,
        }
    }
}

/// The engine's type set, canonicalised.
pub fn canonical_kind(kind: &str) -> &'static str {
    match kind.to_ascii_uppercase().as_str() {
        "PERSON" | "PER" => "PERSON",
        "LOCATION" | "LOC" | "PLACE" => "LOCATION",
        "ORG" | "ORGANIZATION" => "ORG",
        "ADDRESS" => "ADDRESS",
        "PHONE" => "PHONE",
        "EMAIL" => "EMAIL",
        "URL" | "LINK" => "URL",
        "ID" => "ID",
        "DATE" => "DATE",
        "MEDICATION" => "MEDICATION",
        "AGE" => "AGE",
        "PROFESSION" => "PROFESSION",
        "BLACKOUT" => "BLACKOUT",
        _ => "OTHER",
    }
}

/// A short human label for a kind, in the UI's language-neutral vocabulary.
pub fn kind_label(kind: &str) -> &'static str {
    match canonical_kind(kind) {
        "PERSON" => "Person",
        "LOCATION" => "Place",
        "ORG" => "Organization",
        "ADDRESS" => "Address",
        "PHONE" => "Phone",
        "EMAIL" => "Email",
        "URL" => "Link",
        "ID" => "ID",
        "DATE" => "Date",
        "MEDICATION" => "Medication",
        "AGE" => "Age",
        "PROFESSION" => "Profession",
        "BLACKOUT" => "Blacked out",
        _ => "Other",
    }
}

/// A per-span user decision, keyed by the span's byte range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Do not mask this one.
    Keep,
    /// Mask it under another label.
    Relabel(String),
}

/// The user's choice for one span, at the range it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub start: usize,
    pub end: usize,
    pub decision: Decision,
}

/// Collapses overlaps into sorted, non-overlapping spans.
///
/// Overlapping spans are unioned; the kind of the longest contributor wins, as in the engine.
pub fn normalize(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|s| s.start < s.end);
    spans.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut out: Vec<Span> = Vec::with_capacity(spans.len());
    for s in spans {
        match out.last_mut() {
            Some(last) if s.start < last.end => {
                if s.end - s.start > last.end - last.start {
                    last.kind = s.kind;
                    last.replacement = s.replacement;
                }
                last.end = last.end.max(s.end);
            }
            _ => out.push(s),
        }
    }
    out
}

/// A decision applies to the complete mark the user saw, including overlapping
/// manual and engine spans. A later, larger detection must not inherit a partial Keep.
pub fn resolve(engine: &[Span], choices: &[Choice], manual: &[Span]) -> Vec<Span> {
    let mut spans = normalize(engine.iter().chain(manual).cloned().collect());
    spans.retain_mut(|s| {
        let choice = choices.iter().find(|c| c.start == s.start && c.end == s.end);
        match choice.map(|c| &c.decision) {
            Some(Decision::Keep) => false,
            Some(Decision::Relabel(kind)) => {
                let kind = canonical_kind(kind);
                if kind != canonical_kind(&s.kind) {
                    s.replacement = None;
                }
                s.kind = kind.to_owned();
                true
            }
            None => true,
        }
    });
    spans
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A lowercased copy of `text` and, for every byte boundary in it, the byte boundary in `text`.
fn folded(text: &str) -> (String, Vec<usize>) {
    let mut lower = String::with_capacity(text.len());
    let mut boundary = Vec::with_capacity(text.len() + 1);
    for (offset, ch) in text.char_indices() {
        let start = lower.len();
        lower.extend(ch.to_lowercase());
        for _ in start..lower.len() {
            boundary.push(offset);
        }
    }
    boundary.push(text.len());
    (lower, boundary)
}

/// Every case-insensitive, whole-word occurrence of `term` in `text`.
pub fn occurrences(text: &str, term: &str) -> Vec<Range<usize>> {
    let term = term.trim();
    if term.is_empty() {
        return Vec::new();
    }
    let (lower, boundary) = folded(text);
    let lower_term: String = term.chars().flat_map(|c| c.to_lowercase()).collect();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find(&lower_term) {
        let start = from + found;
        let end = start + lower_term.len();
        from = start + lower_term.len().max(1);
        let (Some(&orig_start), Some(&orig_end)) = (boundary.get(start), boundary.get(end)) else {
            continue;
        };
        let before = text[..orig_start].chars().next_back();
        let after = text[orig_end..].chars().next();
        if before.is_some_and(is_word) || after.is_some_and(is_word) {
            continue;
        }
        out.push(orig_start..orig_end);
    }
    out
}

/// The trimmed selection, or none when it is empty or only whitespace.
pub fn selection_term(text: &str, sel: Range<usize>) -> Option<Range<usize>> {
    let start = sel.start.min(text.len());
    let end = sel.end.min(text.len());
    if start >= end {
        return None;
    }
    let slice = &text[start..end];
    let lead = slice.len() - slice.trim_start().len();
    let trail = slice.len() - slice.trim_end().len();
    let s = start + lead;
    let e = end.saturating_sub(trail);
    (s < e).then_some(s..e)
}

/// Manual spans for masking the selected text everywhere it occurs.
pub fn manual_from_selection(text: &str, sel: Range<usize>, kind: &str) -> Vec<Span> {
    let Some(term) = selection_term(text, sel) else {
        return Vec::new();
    };
    let word = text[term.clone()].to_string();
    let mut ranges = occurrences(text, &word);
    ranges.push(term);
    ranges.sort_by_key(|r| r.start);
    ranges.dedup();
    ranges.into_iter().map(|r| Span::new(r.start, r.end, kind)).collect()
}

/// One piece of the display text: plain, or masked as `kind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub kind: Option<String>,
    pub replacement: Option<String>,
}

/// Splits `text` into plain and masked pieces using normalised `spans`.
///
/// Span offsets are snapped to character boundaries so a malformed span never slices a
/// character, which would panic.
pub fn pieces(text: &str, spans: &[Span]) -> Vec<Piece> {
    let mut spans = normalize(spans.to_vec());
    for span in &mut spans {
        span.start = floor_boundary(text, span.start);
        span.end = floor_boundary(text, span.end);
    }
    spans.retain(|s| s.start < s.end);
    let mut out = Vec::with_capacity(spans.len() * 2 + 1);
    let mut at = 0;
    for s in &spans {
        let start = s.start.min(text.len());
        let end = s.end.min(text.len());
        if at < start {
            out.push(Piece { start: at, end: start, kind: None, replacement: None });
        }
        if start < end && start >= at {
            out.push(Piece {
                start,
                end,
                kind: Some(s.kind.clone()),
                replacement: s.replacement.clone(),
            });
            at = end;
        }
    }
    if at < text.len() {
        out.push(Piece { start: at, end: text.len(), kind: None, replacement: None });
    }
    out
}

/// The largest char boundary in `text` at or below `at`.
fn floor_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The masked text in the chosen style.
pub fn render(text: &str, spans: &[Span], style: MaskStyle) -> String {
    render_mapped(text, spans, style, |_, _| {})
}

/// Report where each source piece ended up without duplicating export rules in the UI.
pub(crate) fn render_mapped(
    text: &str,
    spans: &[Span],
    style: MaskStyle,
    mut visit: impl FnMut(&Piece, Range<usize>),
) -> String {
    let pieces = pieces(text, spans);
    let mut pseudonyms: HashMap<(String, String), String> = HashMap::new();
    let mut counters: HashMap<String, u32> = HashMap::new();
    let mut out = String::with_capacity(text.len());
    for piece in pieces {
        let start = out.len();
        match &piece.kind {
            None => out.push_str(&text[piece.start..piece.end]),
            Some(kind) => {
                let original = &text[piece.start..piece.end];
                if let Some(replacement) = &piece.replacement {
                    out.push_str(replacement);
                } else {
                    match style {
                        MaskStyle::Labels => {
                            out.push('[');
                            out.push_str(kind_label(kind));
                            out.push(']');
                        }
                        MaskStyle::Pseudonyms => {
                            let key = (canonical_kind(kind).to_string(), original.to_string());
                            if let Some(name) = pseudonyms.get(&key) {
                                out.push_str(name);
                            } else {
                                let counter = counters.entry(canonical_kind(kind).to_string()).or_insert(0);
                                *counter += 1;
                                let name = format!("{} {}", kind_label(kind), counter);
                                pseudonyms.insert(key, name.clone());
                                out.push_str(&name);
                            }
                        }
                        MaskStyle::BlackBars => {
                            let count = original.chars().count().clamp(1, 12);
                            for _ in 0..count {
                                out.push('\u{2588}');
                            }
                        }
                    }
                }
            }
        }
        visit(&piece, start..out.len());
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn keep_and_relabel_apply_to_manual_spans() {
        let manual = vec![Span::new(4, 9, "BLACKOUT"), Span::new(12, 15, "PERSON")];
        let choices = vec![
            Choice { start: 4, end: 9, decision: Decision::Keep },
            Choice { start: 12, end: 15, decision: Decision::Relabel("DATE".into()) },
        ];
        let out = resolve(&[], &choices, &manual);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].start, out[0].end, out[0].kind.as_str()), (12, 15, "DATE"));
    }

    use super::*;

    #[test]
    fn merged_mark_takes_only_a_decision_about_the_entire_range() {
        let engine = [Span::new(0,4,"PERSON")];
        let manual = [Span::new(3,8,"OTHER")];
        let mut choice = Choice { start: 0, end: 4, decision: Decision::Keep };
        assert_eq!(resolve(&engine, &[choice.clone()], &manual)[0].end,8);
        choice.end = 8;
        assert!(resolve(&engine, &[choice], &manual).is_empty());
    }

    #[test]
    fn normalize_clips_overlaps() {
        let spans = vec![Span::new(0, 5, "PERSON"), Span::new(3, 8, "LOCATION"), Span::new(20, 22, "DATE")];
        let out = normalize(spans);
        assert_eq!(out[0], Span { start: 0, end: 8, kind: "PERSON".into(), layer: "user".into(), replacement: None });
        assert_eq!(out[1].start, 20);
        assert!(out.iter().all(|s| s.start < s.end));
    }

    #[test]
    fn occurrences_are_case_insensitive_and_whole_word() {
        let text = "Марина пришла. Марины нет. marina here.";
        let found = occurrences(text, "марина");
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].clone()], "Марина");
        let found = occurrences(text, "marina");
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn occurrences_do_not_split_words() {
        let text = "Anna and Annabelle";
        let found = occurrences(text, "Anna");
        assert_eq!(found.len(), 1);
        assert_eq!(&text[found[0].clone()], "Anna");
    }

    #[test]
    fn selection_trims_whitespace() {
        let text = "call  Marina  now";
        let sel = 4..13;
        let term = selection_term(text, sel).unwrap();
        assert_eq!(&text[term], "Marina");
    }

    #[test]
    fn manual_selection_masks_all_occurrences() {
        let text = "Marina called. Later Marina left.";
        let start = text.find("Marina").unwrap();
        let manual = manual_from_selection(text, start..start + 6, "PERSON");
        assert_eq!(manual.len(), 2);
        let out = render(text, &manual, MaskStyle::Labels);
        assert_eq!(out, "[Person] called. Later [Person] left.");
    }

    #[test]
    fn decisions_and_manual_spans_resolve() {
        let text = "Anna met Boris in Rome.";
        let engine = vec![
            Span { start: 0, end: 4, kind: "PERSON".into(), layer: "natasha".into(), replacement: None },
            Span { start: 9, end: 14, kind: "PERSON".into(), layer: "natasha".into(), replacement: None },
            Span { start: 18, end: 22, kind: "LOCATION".into(), layer: "natasha".into(), replacement: None },
        ];
        let choices = vec![Choice { start: 9, end: 14, decision: Decision::Keep }];
        let resolved = resolve(&engine, &choices, &[]);
        assert_eq!(resolved.len(), 2);
        let out = render(text, &resolved, MaskStyle::Labels);
        assert_eq!(out, "[Person] met Boris in [Place].");
    }

    #[test]
    fn pseudonyms_are_consistent_and_numbered_per_kind() {
        let text = "Anna and Boris, then Anna again.";
        let spans = vec![
            Span::new(0, 4, "PERSON"),
            Span::new(9, 14, "PERSON"),
            Span::new(21, 25, "PERSON"),
        ];
        let out = render(text, &spans, MaskStyle::Pseudonyms);
        assert_eq!(out, "Person 1 and Person 2, then Person 1 again.");
    }

    #[test]
    fn black_bars_are_bars() {
        let text = "Hi Marina";
        let spans = vec![Span::new(3, 9, "PERSON")];
        let out = render(text, &spans, MaskStyle::BlackBars);
        assert!(out.starts_with("Hi "));
        assert!(out[3..].chars().all(|c| c == '\u{2588}'));
    }

    #[test]
    fn pieces_cover_the_whole_text_without_gaps() {
        let text = "Anna met Boris.";
        let spans = vec![Span::new(0, 4, "PERSON"), Span::new(9, 14, "PERSON")];
        let pieces = pieces(text, &spans);
        assert_eq!(pieces.first().unwrap().start, 0);
        assert_eq!(pieces.last().unwrap().end, text.len());
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
    }
}
