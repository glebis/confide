//! The CONFIDE interface.
//!
//! One immediate-mode `App`: state lives in [`Confide`], screens are plain functions of it, and
//! the engine is asked over a background thread. The user's text is held here in memory only.

mod chain;
mod dialogs;
pub mod discovery;
mod editor;
mod engine_events;
mod first_run;
mod guide;
mod header;
mod home;
mod paste;
mod processing;
mod reply;
mod settings_screen;
pub mod textpane;
pub mod theme;

/// The light and dark themes the app runs with, for the options and for tests.
pub fn themes() -> (cpui::Theme, cpui::Theme) {
    (theme::light(), theme::dark())
}

/// The window keymap, for `Options` at start-up and for tests.
pub fn keymap() -> cpui::Keymap {
    paste::keymap()
}

cpui::actions! {
    /// Window-level commands, triggered from the keymap wherever focus is.
    pub enum Command {
        /// Pastes the clipboard into the paste field, or asks before replacing a result.
        Paste = "paste",
        UndoMarker = "undo-marker",
    }
}

use std::path::PathBuf;

use cpui::{Ui, Waker};

use crate::engine::{DetectRequest, Engine, EngineConfig};
use crate::i18n;
use crate::mask::{self, Decision, MaskStyle, Span};
use crate::settings::{self, Mode, Settings};
use crate::store::{self, KeychainKey, List};

pub use paste::Paste;

/// Which screen is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Home,
    Settings,
    Downloads,
    FirstRun,
}

/// A step of the first-run flow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstRunStep {
    Agreement,
    Languages,
    Speed,
}

/// Where the engine is in a detect request.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub id: Option<u64>,
    pub running: bool,
    pub lang: String,
    pub lang_name: String,
    pub layers_planned: Vec<String>,
    pub requested_language: String,
    pub layers_done: Vec<String>,
    pub skipped: Vec<(String, String)>,
    /// The engine sent `done` for this scan. Only then can a result look clean.
    pub finished: bool,
    /// The user chose to inspect an incomplete or manually checked draft.
    pub review_incomplete: bool,
    pub cancelled: bool,
    /// The processing chain: planned, then filled in live, then the engine's final account.
    pub steps: Vec<crate::engine::Step>,
}

/// What a finished scan actually checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Still running, or nothing to report.
    Pending,
    /// Every planned check ran.
    Complete,
    /// Some checks did not run; the names of those tools.
    Partial(Vec<String>),
    /// No check ran at all: the text has not been anonymized.
    Nothing(Vec<String>),
}

/// A tool row in Advanced settings.
#[derive(Clone, Debug)]
pub struct ToolRow {
    pub layer: &'static str,
    pub ready: bool,
    pub installing: bool,
    pub last_error: Option<String>,
    /// About how much an install downloads, in MB (an estimate from the engine).
    pub download_mb: u64,
    /// Bytes on disk of what the app itself installed; `None` when it installed nothing here.
    pub bytes: Option<u64>,
    /// Whether Remove is offered: only for what the app installed, never for found installs.
    pub removable: bool,
    pub removing: bool,
}

pub struct Confide {
    pub settings: Settings,
    pub screen: Screen,
    pub first_run_step: FirstRunStep,
    pub engine: Option<Engine>,
    pub engine_ready: bool,
    pub engine_error: Option<String>,

    /// The text being worked on.
    pub original: String,
    reply: reply::Reply,
    /// Text a "Paste from clipboard" link or the window-level paste asked the editor to insert,
    /// applied next frame.
    pub pending_paste: Option<Paste>,
    /// A clipboard paste waiting on the "Replace the current text?" confirmation.
    pub pending_replace: Option<String>,
    /// Whether to focus the paste field next frame, after a window-level paste filled it.
    pub focus_paste_field: bool,
    /// A clipboard the offscreen tests supply, so the Paste link can be driven without a system
    /// clipboard. `None` in the app, where `Ui::clipboard_text` is read instead.
    #[doc(hidden)]
    pub clipboard_for_test: Option<String>,
    /// Engine spans for the current scan (before the user's choices).
    pub engine_spans: Vec<Span>,
    /// Per-span user choices.
    pub choices: Vec<mask::Choice>,
    /// Manual spans from selections.
    pub manual: Vec<Span>,
    /// Per-document output marker actions, newest last.
    output_markers: Vec<Vec<Span>>,
    pub scan: Scan,
    pub scan_done: bool,
    /// The user acknowledged that nothing was checked, which unlocks Copy and Save.
    pub unchecked_ack: bool,
    /// A chain step shown on its own: only its finds are highlighted.
    pub step_filter: Option<String>,
    pub last_scan_id: Option<u64>,
    /// Whether the Home screen shows the two panes rather than the paste area.
    pub view_result: bool,

    /// The most recent selection, kept to show the mask menu.
    pub selection: std::ops::Range<usize>,
    /// Where the selection starts, in window pixels, to anchor its popover.
    pub selection_at: Option<cpui::Rect>,
    /// The selected text, when a selection is somewhere the app can mask it.
    pub selected_text: String,
    pub mask_menu_open: bool,
    /// Whether the mask popover adds the term to the user's list as well.
    pub mask_adds_to_list: bool,
    /// Only reveal the selected original on explicit request inside its review dialog.
    reveal_detail: bool,
    /// A temporary, explicit reveal of the original pane; never used by export.
    reveal_source: bool,
    /// Fingerprint of the preview when Save was pressed, never persisted.
    save_digest: Option<[u8; 32]>,
    /// The format the user is choosing a label for.
    pub label_picker_for: Option<(usize, usize)>,

    /// A file dropped this frame, handled after layout.
    pub pending_drop: Option<PathBuf>,
    /// The name of the file the text came from, for the pane header.
    pub file_name: Option<String>,
    pub convert_error: Option<String>,
    pub conversion_incomplete: bool,
    pub converting: Option<u64>,
    pending_file_name: Option<String>,
    pub toast: Option<String>,

    /// Interface language menu open.
    pub language_menu_open: bool,
    /// Whether the Settings screen is a dialog over Home (always true in this build).
    pub settings_open: bool,

    /// First-run: whether the agreement is accepted.
    pub agreement_accepted: bool,
    /// First-run: benchmark seconds per page, by mode.
    pub benchmark: Option<BenchmarkResult>,
    pub benchmark_running: bool,

    /// Tools (Advanced settings), refreshed from status.
    pub tools: Vec<ToolRow>,
    pub status_requested: bool,
    /// The layer whose install approval is pending.
    pub install_ask: Option<String>,
    // Match a completed managed install to the exact selection the user approved.
    pending_qwen: Option<(u64, Settings, Option<PathBuf>)>,
    qwen_folder: Option<PathBuf>,
    /// The layer whose Remove is waiting for the user's confirmation.
    pub uninstall_ask: Option<String>,
    /// "Scan this computer": installs found elsewhere.
    pub discovery: discovery::Discovery,

    pub list: List,
    pub list_input: String,
    pub list_replacement: String,
    pub list_always: bool,
    pub list_error: Option<String>,
    pub list_locked: bool,

    /// The text-language options: "auto" plus presets from `status`.
    pub language_presets: Vec<(String, String)>,

    pub waker_installed: bool,
    /// Whether the window keymap has been set (once, on the first frame).
    pub keymap_installed: bool,
    /// Dialogs to open before the next frame, for tests.
    pub pending_dialogs: Vec<&'static str>,
}

/// A benchmark reply.
#[derive(Clone, Debug, Default)]
pub struct BenchmarkResult {
    pub seconds_per_page: Vec<(String, f64)>,
    pub memory_gb: Option<f64>,
}

impl Confide {
    pub fn new(settings: Settings) -> Confide {
        let first_run = !settings.first_run_done
            || settings.accepted_agreement_hash != i18n::agreement_hash();
        let screen = if first_run { Screen::FirstRun } else { Screen::Home };
        let mut confide = Confide::assemble(settings, screen, List::default());
        confide.read_list();
        // The engine runs from the start so the first-run language menu is populated and the
        // speed check can run. It never touches the network.
        confide.start_engine();
        confide
    }

    /// Builds the struct with the given screen and list, without touching the engine.
    fn assemble(settings: Settings, screen: Screen, list: List) -> Confide {
        Confide {
            settings,
            screen,
            first_run_step: FirstRunStep::Agreement,
            engine: None,
            engine_ready: false,
            engine_error: None,
            original: String::new(),
            reply: Default::default(),
            pending_paste: None,
            pending_replace: None,
            focus_paste_field: false,
            clipboard_for_test: None,
            engine_spans: Vec::new(),
            choices: Vec::new(),
            manual: Vec::new(),
            output_markers: Vec::new(),
            scan: Scan::default(),
            scan_done: false,
            unchecked_ack: false,
            step_filter: None,
            last_scan_id: None,
            view_result: false,
            selection: 0..0,
            selection_at: None,
            selected_text: String::new(),
            mask_menu_open: false,
            mask_adds_to_list: false,
            label_picker_for: None,
            reveal_detail: false,
            reveal_source: false,
            save_digest: None,
            pending_drop: None,
            file_name: None,
            convert_error: None,
            conversion_incomplete: false,
            converting: None,
            pending_file_name: None,
            toast: None,
            language_menu_open: false,
            settings_open: false,
            agreement_accepted: false,
            benchmark: None,
            benchmark_running: false,
            tools: default_tools(),
            status_requested: false,
            install_ask: None,
            pending_qwen: None,
            qwen_folder: None,
            uninstall_ask: None,
            discovery: Default::default(),
            list,
            list_input: String::new(),
            list_replacement: String::new(),
            list_always: true,
            list_error: None,
            list_locked: false,
            language_presets: vec![("auto".into(), "detect automatically".into())],
            waker_installed: false,
            keymap_installed: false,
            pending_dialogs: Vec::new(),
        }
    }

    /// Starts the engine unless it is running; safe to call again after an error.
    pub fn start_engine(&mut self) {
        if self.engine.is_some() {
            return;
        }
        let engine = Engine::start(&EngineConfig::discover());
        if let Some(error) = engine.start_error() {
            self.engine_error = Some(error);
        }
        self.waker_installed = false;
        self.engine = Some(engine);
        self.status_requested = false;
    }

    /// Builds the app without starting the engine, for offscreen tests.
    #[doc(hidden)]
    pub fn for_test(mut settings: Settings) -> Confide {
        settings.first_run_done = true;
        settings.accepted_agreement_hash = i18n::agreement_hash();
        let mut app = Confide::assemble(settings, Screen::Home, List::default());
        app.engine_ready = true;
        app.waker_installed = true;
        app
    }

    /// Builds the app as a fresh install would, for tests: no engine, first run pending.
    #[doc(hidden)]
    pub fn new_for_first_run(settings: Settings) -> Confide {
        let screen = if settings.first_run_done { Screen::Home } else { Screen::FirstRun };
        Confide::assemble(settings, screen, List::default())
    }

    /// Marks a dialog open before the next frame, for tests.
    #[doc(hidden)]
    pub fn open_for_test(&mut self, dialog: &'static str) {
        self.pending_dialogs.push(dialog);
    }

    /// Feeds an engine event as if the reader thread had produced it, for tests.
    #[doc(hidden)]
    pub fn send_event_for_test(&mut self, event: crate::engine::EngineEvent) {
        self.apply_event(event);
    }

    /// Puts text and detected spans on screen without the engine, for tests.
    #[doc(hidden)]
    pub fn set_result_for_test(&mut self, original: String, spans: Vec<Span>) {
        self.reply.reset();
        self.original = original;
        self.engine_spans = spans;
        self.choices.clear();
        self.manual.clear();
        self.output_markers.clear();
        self.scan = Scan::default();
        self.unchecked_ack = false;
        self.scan_done = true;
        self.view_result = true;
        // A finished check by default; tests override the layers for other outcomes.
        self.scan.id = Some(0);
        self.scan.finished = true;
        self.scan.layers_done = vec!["regex".into()];
    }

    /// Resolves the current original, engine spans, choices and manual spans to final spans.
    pub fn resolved(&self) -> Vec<Span> {
        let mut spans = mask::resolve(&self.engine_spans, &self.choices, &self.manual);
        spans.extend(self.output_markers.iter().flatten().cloned());
        mask::normalize(spans)
    }

    /// The masked text in the current style.
    pub fn safe_text(&self) -> String {
        let (spans, style) = self.output_plan();
        mask::render(&self.original, &spans, style)
    }

    /// The Markdown to copy or save: the safe text with a title, as plain Markdown.
    pub fn markdown(&self) -> String {
        format!("# {}\n\n{}\n", cpui::t!("untitled"), self.safe_text())
    }

    /// Whether there is text to show in the panes.
    pub fn has_result(&self) -> bool {
        self.view_result && !self.original.is_empty()
    }

    /// The exact preview, including any literal Markdown and the final newline.
    pub fn plain_text(&self) -> String {
        self.preview().text
    }

    fn output_plan(&self) -> (Vec<Span>, MaskStyle) {
        let mut spans = self.resolved();
        self.reply.prepare(&self.original, &mut spans);
        let style = if self.reply.tokens { MaskStyle::Labels } else { self.settings.mask_style() };
        (spans, style)
    }

    pub fn preview(&self) -> textpane::Display {
        let (spans, style) = self.output_plan();
        let manual: Vec<_> = self.manual.iter().chain(self.output_markers.iter().flatten()).cloned().collect();
        textpane::preview(&self.original, &spans, style, &self.choices, &manual)
    }

    /// Map only visible, unchanged pieces back to the original, not existing
    /// masks or exported tokens. Only the selected occurrence is changed.
    pub fn output_marker_spans(&self, selection: std::ops::Range<usize>) -> Vec<Span> {
        if selection.is_empty() { return Vec::new(); }
        let (spans, style) = self.output_plan();
        let mut additions = Vec::new();
        mask::render_mapped(&self.original, &spans, style, |piece, displayed| {
            if piece.kind.is_some() { return; }
            let start = selection.start.max(displayed.start);
            let end = selection.end.min(displayed.end);
            if start >= end { return; }
            let start = piece.start + start - displayed.start;
            let end = piece.start + end - displayed.start;
            if self.original.get(start..end).is_none() { return; }
            if let Some(range) = mask::selection_term(&self.original, start..end) {
                additions.push(Span::new(range.start, range.end, "BLACKOUT"));
            }
        });
        additions
    }

    pub fn mask_output_selection(&mut self, selection: std::ops::Range<usize>) -> bool {
        let spans = self.output_marker_spans(selection);
        if spans.is_empty() { return false; }
        self.output_markers.push(spans);
        self.save_digest = None;
        true
    }

    pub fn undo_output_marker(&mut self) -> bool {
        if self.output_markers.pop().is_none() { return false; }
        self.save_digest = None;
        true
    }

    /// How many details were removed, and a breakdown by kind such as `2 names · 1 city`.
    pub fn removed_summary(&self) -> (usize, String) {
        let spans = self.resolved();
        let mut counts: Vec<(String, usize)> = Vec::new();
        for span in &spans {
            let kind = mask::canonical_kind(&span.kind).to_string();
            match counts.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => counts.push((kind, 1)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let parts: Vec<String> = counts
            .iter()
            .map(|(kind, n)| format!("{n} {}", plural_label(kind, *n)))
            .collect();
        (spans.len(), parts.join(" · "))
    }

    /// Begins a scan of `self.original`.
    pub fn start_scan(&mut self, ui: &Ui<'_>) {
        let _ = ui;
        self.begin_detect();
    }

    /// Sends `detect` for `self.original`: from Anonymize, and as soon as a dropped or chosen
    /// file has been read.
    pub fn begin_detect(&mut self) {
        self.reply.reset();
        self.choices.clear();
        self.manual.clear();
        self.output_markers.clear();
        self.run_checks();
    }

    /// Rechecking the same document keeps manual decisions and previously issued tokens.
    pub(super) fn retry(&mut self) {
        // A confirmed mask remains effective even if the detector misses it next time.
        for c in &self.choices {
            if let Decision::Relabel(kind) = &c.decision {
                if !self.manual.iter().any(|m| (m.start,m.end) == (c.start,c.end)) {
                    self.manual.push(Span::new(c.start, c.end, kind.clone()));
                }
            }
        }
        self.run_checks();
    }

    fn restart_if_needed(&mut self) {
        if self.engine_error.is_some() && self.engine.is_some() {
            self.engine = None;
            self.engine_error = None;
            self.start_engine();
        }
    }

    fn run_checks(&mut self) {
        self.restart_if_needed();
        if self.list_locked { self.read_list(); }
        self.reveal_detail = false;
        self.reveal_source = false;
        self.label_picker_for = None;
        self.save_digest = None;
        self.view_result = true;
        self.unchecked_ack = false;
        self.step_filter = None;
        self.selection = 0..0;
        self.selection_at = None;
        self.mask_menu_open = false;
        self.mask_adds_to_list = false;
        self.selected_text.clear();
        self.engine_spans.clear();
        self.scan = Scan::default();
        if self.list_locked {
            self.scan.skipped.push(("list".into(), "unreadable".into()));
        }
        let Some(engine) = &self.engine else {
            // Nothing can run: the result shows "Nothing was checked" with Copy locked.
            self.scan_done = true;
            self.engine_error = Some("engine-error".into());
            return;
        };
        self.scan_done = false;
        let lang = if self.settings.language == "auto" { "auto".to_string() } else { self.settings.language.clone() };
        self.scan.requested_language = lang.clone();
        let mode = self.settings.mode.key();
        let always: Vec<(String, String, String)> = self
            .list
            .always_hide()
            .into_iter()
            .map(|e| (e.text, e.kind, e.replacement))
            .collect();
        let never: Vec<String> = self.list.never_hide().into_iter().map(|e| e.text).collect();
        let request = DetectRequest {
            text: self.original.clone(),
            lang,
            mode: mode.to_string(),
            always_hide: always,
            never_hide: never,
            settings: crate::engine::settings_json(&self.settings),
        };
        let id = engine.detect(request);
        self.scan.id = Some(id);
        self.scan.running = true;
        self.last_scan_id = Some(id);
    }

    /// Requests `status` and the presets.
    pub fn request_status(&mut self) {
        if let Some(engine) = &self.engine {
            engine.status(&self.settings);
            self.status_requested = true;
        }
    }

    /// Loads a document with `convert` and puts its Markdown on screen.
    pub fn load_file(&mut self, path: PathBuf) {
        self.restart_if_needed();
        self.pending_file_name = path.file_name().map(|n| n.to_string_lossy().to_string());
        if let Some(engine) = &self.engine {
            self.convert_error = None;
            self.converting = Some(engine.convert(&path));
        }
    }

    /// Records the user's choice for the span at `orig` (a range in the original).
    pub fn decide(&mut self, start: usize, end: usize, decision: Decision) {
        self.choices.retain(|c| c.end <= start || c.start >= end);
        self.choices.push(mask::Choice { start, end, decision });
    }

    /// Masks the current selection everywhere it occurs, then clears it.
    pub fn mask_selection(&mut self, kind: &str) {
        if self.selection.start >= self.selection.end {
            return;
        }
        let spans = mask::manual_from_selection(&self.original, self.selection.clone(), kind);
        // Masking again overrides an earlier "Keep original" or relabel overlapping the selection.
        self.choices
            .retain(|c| !spans.iter().any(|s| s.start < c.end && c.start < s.end));
        self.manual.extend(spans);
        self.manual = mask::normalize(std::mem::take(&mut self.manual));
        if self.mask_adds_to_list && !self.list_locked {
            if let Some(term) = mask::selection_term(&self.original, self.selection.clone()) {
                let text = self.original[term].to_string();
                let mut entry = crate::store::ListEntry::always(text);
                entry.kind = kind.to_string();
                let mut next = self.list.clone();
                next.upsert(entry);
                if !self.commit_list(next, "list-write-error") {
                    self.toast = Some(cpui::t!("mask-list-error").to_string());
                }
            }
        }
        self.selection = 0..0;
        self.selection_at = None;
        self.selected_text.clear();
        self.mask_menu_open = false;
        self.mask_adds_to_list = false;
    }

    /// Saves the settings file.
    pub fn save_settings(&self) {
        let _ = self.settings.save(&settings::settings_path());
    }

    fn read_list(&mut self) {
        match store::load(&KeychainKey, &settings::list_path()) {
            Ok(list) => {
                self.list = list;
                self.list_locked = false;
                self.list_error = None;
            }
            Err(_) => {
                self.list_locked = true;
                self.list_error = Some("list-load-error".into());
            }
        }
    }

    /// Publish changes to detectors and exports only after the encrypted write succeeds.
    fn commit_list(&mut self, next: List, error: &str) -> bool {
        if self.list_locked { return false; }
        match store::save(&KeychainKey, &settings::list_path(), &next) {
            Ok(()) => {
                self.list = next;
                self.list_error = None;
                true
            }
            Err(_) => {
                self.list_error = Some(error.into());
                false
            }
        }
    }

    pub fn remove_list_entry(&mut self, index: usize) {
        let mut next = self.list.clone();
        next.remove(index);
        self.commit_list(next, "list-write-error");
    }

    pub fn add_list_entry(&mut self) {
        if self.list_locked { return; }
        let text = self.list_input.trim().to_string();
        let mut entry = if self.list_always {
            store::ListEntry::always(text)
        } else {
            store::ListEntry::never(text)
        };
        entry.replacement = self.list_replacement.trim().to_string();
        if !entry.is_valid() {
            self.list_error = Some("list-too-short".into());
            return;
        }
        let mut next = self.list.clone();
        next.upsert(entry);
        if self.commit_list(next, "list-add-error") {
            self.list_input.clear();
            self.list_replacement.clear();
        }
    }

    pub fn wipe_list(&mut self) {
        match store::wipe(&KeychainKey, &settings::list_path()) {
            Ok(()) => {
                self.list = List::default();
                self.list_locked = false;
                self.list_error = None;
                self.toast = Some(cpui::t!("wipe-done").to_string());
            }
            Err(_) => self.list_error = Some("list-wipe-error".into()),
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.settings.mode = mode;
        self.save_settings();
    }

    pub fn set_mask_style(&mut self, style: MaskStyle) {
        self.settings.set_mask_style(style);
        self.save_settings();
    }

    /// Recompute display names after an interface switch without asking for another scan.
    pub(super) fn preset_labels(&self) -> Vec<(String, String)> {
        let mut labels: Vec<_> = self.language_presets.iter().map(|(code, name)| {
            (code.clone(), i18n::language_name(code, name))
        }).collect();
        // Sort the translated text, never the detector IDs. The two special
        // choices bracket the alphabetized languages in every picker.
        labels.sort_by_cached_key(|(code, label)| {
            let group = match code.as_str() {
                "auto" => 0,
                "*" => 2,
                _ => 1,
            };
            (group, label.to_lowercase().replace('ё', "е"))
        });
        labels
    }

    pub(super) fn can_insert_sample(&self) -> bool {
        self.original.is_empty()
            && !self.has_result()
            && !self.scan.running
            && self.converting.is_none()
            && self.pending_paste.is_none()
            && self.pending_replace.is_none()
            && !self.reply.editing
    }

    pub(super) fn insert_sample(&mut self) {
        if self.can_insert_sample() {
            self.pending_paste = Some(Paste {
                text: cpui::t!("settings-sample-text").to_string(),
                at_end: true,
            });
            self.focus_paste_field = true;
            self.screen = Screen::Home;
        }
    }

    pub fn set_text_language(&mut self, lang: String) {
        self.settings.language = lang;
        self.save_settings();
    }

    pub fn set_ui_language(&mut self, tag: String) {
        self.settings.ui_language = tag;
        self.save_settings();
    }

    /// Finishes the first run.
    pub fn finish_first_run(&mut self) {
        self.settings.accepted_agreement_hash = i18n::agreement_hash();
        self.settings.first_run_done = true;
        self.save_settings();
        self.screen = Screen::Home;
        self.start_engine();
    }
}

/// Count settled checks once, whether they completed or were skipped. The
/// engine publishes cumulative spans *and* individual layer_done messages.
pub fn scan_progress(scan: &Scan) -> Option<(usize, usize)> {
    let total = scan.layers_planned.len();
    if total == 0 { return None; }
    let done = scan.layers_planned.iter().filter(|layer| {
        scan.layers_done.contains(layer) || scan.steps.iter().any(|s| {
            &s.step == *layer && matches!(s.status.as_str(), "ran" | "skipped" | "failed")
        })
    }).count();
    Some((done, total))
}

/// Keep the engine's vocabulary stable. Only localise what the reviewer reads.
fn plural_label(kind: &str, n: usize) -> String {
    let key = format!("count-{}", mask::canonical_kind(kind).to_ascii_lowercase());
    cpui::t!(&key, n = n).to_string()
}

pub fn kind_phrase(kind: &str) -> String {
    let key = format!("kind-{}", mask::canonical_kind(kind).to_ascii_lowercase());
    cpui::t!(&key).to_string()
}

impl ToolRow {
    fn name(&self) -> String {
        cpui::t!(&format!("name-{}", self.layer)).to_string()
    }
}

impl Confide {
    /// Whether the last scan's result can be trusted as checked, partly checked, or not at all.
    pub fn coverage(&self) -> Coverage {
        if self.scan.running || self.converting.is_some() {
            return Coverage::Pending;
        }
        let names: Vec<String> = self
            .scan
            .skipped
            .iter()
            .map(|(layer, _)| self.step_name(layer))
            .collect();
        // Never started, cancelled, stopped by an error, or the engine exited: not checked.
        if !self.scan.finished || self.scan.layers_done.is_empty() {
            Coverage::Nothing(names)
        } else if !names.is_empty() {
            Coverage::Partial(names)
        } else {
            Coverage::Complete
        }
    }

    /// Copy and Save stay locked while nothing was checked, until the user acknowledges it.
    pub fn export_allowed(&self) -> bool {
        match self.coverage() {
            Coverage::Complete => true,
            Coverage::Partial(_) => self.scan.review_incomplete,
            Coverage::Nothing(_) => self.unchecked_ack,
            Coverage::Pending => false,
        }
    }
}

/// A size for people: decimal units, as Finder and Explorer show them.
pub fn human_size(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let mb = bytes as f64 / MB;
    if mb < 1.0 {
        cpui::t!("size-under-mb").to_string()
    } else if mb < 1000.0 {
        cpui::t!("size-mb", n = format!("{mb:.0}")).to_string()
    } else {
        cpui::t!("size-gb", n = i18n::decimal(mb / 1000.0)).to_string()
    }
}

fn default_tools() -> Vec<ToolRow> {
    ["regex", "natasha", "pdf", "gliner", "presidio", "philter", "opf", "llm"]
    .into_iter()
    .map(|layer| ToolRow {
        layer,
        ready: false,
        installing: false,
        last_error: None,
        download_mb: 0,
        bytes: None,
        removable: false,
        removing: false,
    })
    .collect()
}

impl Confide {
    /// Hands the UI waker to the engine so background events can request a redraw.
    fn install_waker(&mut self, waker: Waker) {
        if let Some(engine) = &self.engine {
            engine.set_waker(waker);
            self.waker_installed = true;
        }
    }
}

impl cpui::App for Confide {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.waker_installed {
            self.install_waker(ui.waker());
        }
        self.drain_engine();

        // One window keymap, set once: Cmd+V / Ctrl+V reaches the app wherever focus is.
        if !self.keymap_installed {
            ui.set_keymap(paste::keymap());
            self.keymap_installed = true;
        }

        for key in std::mem::take(&mut self.pending_dialogs) {
            ui.open_dialog(key);
        }

        // A window-level paste lands before the screen is built, so the field shows it at once.
        if self.screen != Screen::Home {
            self.reply.shown = false;
            self.reveal_detail = false;
            self.reveal_source = false;
        }
        if self.screen == Screen::Home && !ui.is_dialog_open("paste-replace")
            && !ui.is_dialog_open("span-menu") && !ui.is_dialog_open("how-it-works") {
            paste::handle(self, ui);
            if self.has_result() && !self.scan.running && !self.reply.editing
                && self.converting.is_none()
                && ui.action(Command::UndoMarker)
                && self.undo_output_marker()
            {
                textpane::clear_selection(ui, "safe-pane");
            }
        }

        ui.column().fill().children(|ui| {
            if self.screen != Screen::FirstRun {
                self.header(ui);
            }
            match self.screen {
                Screen::Home => home::show(self, ui),
                Screen::Settings => settings_screen::show(self, ui),
                Screen::Downloads => ui.key("downloads", |ui| settings_screen::show(self, ui)),
                Screen::FirstRun => first_run::show(self, ui),
            }
        });
        dialogs::show_all(self, ui);
        self.show_toast(ui);
    }
}
