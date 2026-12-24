//! Paste or drop a document, compare proposed masks to the literal output, then
//! optionally restore exported tokens in edited text while this document is open.

use cpui::{t, Color, FileDialog, IconName, Rect, Sizing, Style, Ui};
use sha2::{Digest, Sha256};

use crate::mask::MaskStyle;

use super::paste::Paste;
use super::textpane::{self, Pane};
use super::{theme, Confide};

pub fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    if app.converting.is_some() {
        super::processing::waiting(app, ui);
        return;
    }
    if app.reply.editing {
        super::reply::show(app, ui);
        return;
    }
    // Files dropped on the window, or chosen in the dialog, are converted first.
    let dropped = ui.dropped_files().iter().find(|p| p.is_file()).cloned();
    let chosen = ui
        .file_dialog_result("open-doc")
        .and_then(|paths| paths.first().cloned());
    let picked = dropped.or(chosen);
    if let Some(path) = picked {
        if app.pending_drop.as_ref() != Some(&path) {
            app.pending_drop = Some(path.clone());
            app.load_file(path);
            textpane::clear_selection(ui, "original-pane");
            textpane::clear_selection(ui, "safe-pane");
        }
    } else if ui.dropped_files().is_empty() {
        app.pending_drop = None;
    }

    if app.converting.is_some() || app.scan.running {
        super::processing::waiting(app, ui);
    } else if app.view_result {
        if !app.scan.review_incomplete && !matches!(app.coverage(), super::Coverage::Complete) {
            if super::processing::recover(app, ui) {
                reset(app);
            }
        } else {
            result(app, ui);
        }
    } else {
        empty(app, ui);
    }
}

fn empty(app: &mut Confide, ui: &mut Ui<'_>) {
    let hovering = ui.files_hovering();
    let compact = ui.window_size().0 < 940.0;
    let pad = if compact { 18.0 } else { 32.0 };
    ui.column().fill().p(pad).gap(18.0).children(|ui| {
        ui.row().fill().gap(pad).children(|ui| {
            ui.column().fill().gap(16.0).children(|ui| {
                ui.text(t!("home-title"))
                    .font_bold()
                    .text_size(if compact { 24.0 } else { 32.0 })
                    .w_fill();
                ui.text(t!("home-subtitle"))
                    .text_size(16.0)
                    .muted()
                    .w_fill();
                drop_area(app, ui, hovering);
                if let Some(error) = &app.convert_error {
                    ui.alert(crate::i18n::file_error(error)).danger();
                }
                if app.list_locked {
                    ui.alert(t!("list-load-error")).warning();
                }
                if app.engine_error.is_some() {
                    ui.alert(t!("engine-error")).warning();
                }
                actions(app, ui);
            });
            example(ui, compact);
        });
    });
}

fn rule(ui: &mut Ui<'_>, color: Color) {
    ui.container(Style::default().w_fill().h(1.0).bg(color));
}

/// The only passage on the start screen is a fixed example. No clipboard access on launch.
fn example(ui: &mut Ui<'_>, compact: bool) {
    let ink = theme::ink(&ui.theme());
    let sheet = if ui.theme().is_dark() {
        theme::sheet(&ui.theme())
    } else {
        Color::hex(theme::ROSE)
    };
    let width = (ui.window_size().0 * 0.34).clamp(245.0, 495.0);
    let pad = if compact { 18.0 } else { 28.0 };
    ui.column()
        .w(width)
        .h_fill()
        .p(pad)
        .gap(12.0)
        .bg(sheet)
        .children(|ui| {
            ui.text(t!("example"))
                .font_bold()
                .text_size(12.0)
                .text_color(ink);
            rule(ui, ink);
            let lines = [
                t!("example-1"),
                t!("example-2"),
                t!("example-3"),
                t!("example-4"),
            ];
            ui.canvas(Sizing::FILL, Sizing::FILL).paint(|p| {
                let (w, h) = p.size();
                let size = (w * 0.146).min(h / 5.2).min(60.0);
                let font = theme::reading_font(size);
                let y = (h - size * 4.65).max(0.0);
                // A sun over two dry brush strokes, using the same ink as the review.
                if y > 55.0 {
                    let r = (y * 0.17).min(27.0);
                    p.rounded(
                        Rect::new(w * 0.74 - r, y * 0.26 - r, 2.0 * r, 2.0 * r),
                        r,
                        ink,
                    );
                    theme::stroke(p, Rect::new(w * 0.31, y * 0.54, w * 0.68, 4.0), ink, 4, 4.0);
                    theme::stroke(p, Rect::new(w * 0.56, y * 0.62, w * 0.35, 2.0), ink, 5, 2.0);
                }
                for (i, line) in lines.iter().enumerate() {
                    let top = y + i as f32 * size * 1.1;
                    p.text(font, (0.0, top), line, ink);
                    if i == 0 || i == 2 {
                        let x = p.measure(font, &line.to_string()) + size * 0.24;
                        let len = if i == 0 { w * 0.58 } else { w * 0.68 };
                        theme::stroke(
                            p,
                            Rect::new(x, top + size * 0.21, len.min(w - x - 3.0), size * 0.82),
                            ink,
                            i + 1,
                            3.5,
                        );
                    }
                }
            });
            rule(ui, ink);
            ui.text(t!("example-caption"))
                .font_semibold()
                .text_color(ink)
                .text_sm();
            ui.text(t!("example-output"))
                .text_size(16.0)
                .text_color(ink)
                .w_fill();
        });
}

/// The big dashed area: the text input inside it, and the file hint below the text.
fn drop_area(app: &mut Confide, ui: &mut Ui<'_>, hovering: bool) {
    ui.stack().w_fill().h_fill().children(|ui| {
        ui.canvas(Sizing::FILL, Sizing::FILL)
            .paint(|p| theme::drop_area(p, hovering));
        let (_inner, response) = ui
            .column()
            .fill()
            .p(12.0)
            .gap(4.0)
            .children_with_response(|ui| {
                let placeholder = t!("paste-placeholder").to_string();
                let editor = super::editor::show(
                    ui,
                    "paste-editor",
                    &mut app.original,
                    &placeholder,
                    &mut app.pending_paste,
                );
                // A window-level paste filled the field this frame: put the caret in it.
                if std::mem::take(&mut app.focus_paste_field) {
                    ui.focus(&editor);
                }
                if app.can_insert_sample() {
                    ui.row().justify_center().w_fill().children(|ui| {
                        if ui.button(t!("insert-sample")).outline().small().clicked() {
                            app.insert_sample();
                        }
                    });
                }
                ui.row().justify_center().w_fill().children(|ui| {
                    file_hint(app, ui);
                });
                editor
            });
        // A click anywhere in the dashed area puts the caret in the input.
        if response.clicked() {
            ui.focus(&_inner);
        }
    });
}

/// Clipboard, file picker and supported file types.
fn file_hint(app: &mut Confide, ui: &mut Ui<'_>) {
    let theme = ui.theme();
    let muted = theme.muted_foreground;
    ui.column().items_center().gap(2.0).children(|ui| {
        ui.row().items_center().gap(4.0).children(|ui| {
            ui.text(t!("drop-hint")).text_size(13.0).text_color(muted);
            if ui.button(t!("choose-file")).link().small().clicked() {
                ui.show_file_dialog(
                    "open-doc",
                    FileDialog::open_files()
                        .title(t!("choose-file").to_string())
                        .filter(
                            t!("file-documents").to_string(),
                            &["docx", "pdf", "rtf", "txt", "md"],
                        ),
                );
            }
            ui.text("·").text_size(13.0).text_color(muted);
            if ui
                .button(t!("paste-from-clipboard"))
                .link()
                .small()
                .clicked()
            {
                let text = app
                    .clipboard_for_test
                    .take()
                    .or_else(|| ui.clipboard_text());
                if let Some(text) = text {
                    app.pending_paste = Some(Paste::at_caret(text));
                }
            }
        });
        ui.text(t!("formats-note"))
            .text_size(12.0)
            .text_color(muted);
    });
}

/// Anonymize, and the language button that opens the language menu.
fn actions(app: &mut Confide, ui: &mut Ui<'_>) {
    ui.row().items_center().w_fill().gap(10.0).children(|ui| {
        language_button(app, ui);
        ui.spacer();
        let can_go = !app.original.trim().is_empty();
        if theme::check_button(ui, &t!("anonymize").to_string(), can_go) {
            app.start_scan(ui);
        }
    });
}

/// "Language: detect automatically ▾", a plain button that opens a menu of presets.
pub(super) fn language_button(app: &mut Confide, ui: &mut Ui<'_>) {
    let current = app
        .preset_labels()
        .iter()
        .find(|(code, _)| *code == app.settings.language)
        .map(|(code, name)| {
            if code == "auto" {
                t!("language-auto").to_string()
            } else {
                name.clone()
            }
        })
        .unwrap_or_else(|| t!("language-auto").to_string());
    let label = format!("{}: {} ▾", t!("language-label"), current);
    language_button_with(app, ui, &label);
}

/// The menu itself, behind any label, with a globe icon.
fn language_button_with(app: &mut Confide, ui: &mut Ui<'_>, label: &str) {
    let response = ui
        .button(label.to_string())
        .small()
        .link()
        .icon(IconName::Globe)
        .response();
    let options = app.preset_labels();
    let mut chosen: Option<String> = None;
    ui.popover(&response).w(240.0).children(|ui| {
        for (code, name) in &options {
            let current = *code == app.settings.language;
            let label = if current { format!("{name} ✓") } else { name.clone() };
            if ui.menu_item(label).clicked() {
                chosen = Some(code.clone());
                ui.close_popover();
            }
        }
    });
    if let Some(code) = chosen {
        let check_again = app.has_result() && app.scan.requested_language != code;
        app.set_text_language(code);
        if check_again {
            app.retry();
        }
    }
}

fn result(app: &mut Confide, ui: &mut Ui<'_>) {
    let short = ui.window_size().1 < 700.0;
    let compact = short || ui.window_size().0 < 940.0;
    let pad = if compact { 14.0 } else { 24.0 };
    let gap = if short { 6.0 } else { 12.0 };
    let theme = ui.theme();
    let ink = theme::ink(&theme);
    let mut clear = false;
    ui.column().fill().px(pad).py(gap).gap(gap).children(|ui| {
        ui.row().w_fill().items_center().gap(10.0).children(|ui| {
            detected_language(app, ui);
            clear = ui.button(t!("clear")).link().small().clicked();
            ui.spacer();
            style_switch(app, ui);
        });
        if clear {
            reset(app);
            textpane::clear_selection(ui, "original-pane");
            textpane::clear_selection(ui, "safe-pane");
            return;
        }
        if app.scan.running {
            return;
        }
        if let Some(error) = &app.convert_error {
            ui.alert(crate::i18n::file_error(error)).danger();
        }
        if app.conversion_incomplete {
            ui.alert(t!("conversion-partial")).warning();
        }
        let mut display = app.preview();
        let mut left = Vec::new();
        for mark in &mut display.marks {
            mark.dim = !app.in_step_filter(mark.orig_start, mark.orig_end);
            left.push(textpane::Mark {
                start: mark.orig_start,
                end: mark.orig_end,
                ..mark.clone()
            });
        }
        coverage(app, ui);
        if app.scan.running {
            return;
        }
        ui.row().fill().gap(pad).children(|ui| {
            ui.column().fill().py(pad).gap(gap).children(|ui| {
                ui.row().w_fill().items_center().children(|ui| {
                    ui.text(t!("source-original")).font_semibold().text_size(17.0);
                    ui.spacer();
                    if ui
                        .button(t!("review-details"))
                        .tooltip(t!("review-hint").to_string())
                        .ghost()
                        .small()
                        .disabled(left.is_empty())
                        .clicked()
                    {
                        if let Some(mark) = left
                            .iter()
                            .find(|m| !m.dim && m.state == textpane::State::Suggested)
                            .or_else(|| left.first())
                        {
                            open_detail(app, ui, mark);
                        }
                    }
                });
                if !left.is_empty() && ui
                    .button(if app.reveal_source { t!("hide-detail") } else { t!("show-detail") })
                    .outline()
                    .small()
                    .clicked()
                {
                    app.reveal_source = !app.reveal_source;
                }
                if let Some(name) = &app.file_name {
                    ui.text(name).text_sm().muted().w_fill().truncate();
                }
                ui.scroll().fill().children(|ui| {
                    let shown = Pane {
                        id: "original-pane",
                        text: &app.original,
                        marks: &left,
                        selectable: true,
                        placeholder: "",
                        markdown: true,
                        source: true,
                        hide_source_marks: !app.reveal_source,
                        seed: app.mask_menu_open.then(|| app.selection.clone()),
                    }
                    .show(ui);
                    if let Some(mark) = shown.clicked_mark {
                        open_detail(app, ui, &mark);
                    } else {
                        app.selection = shown.selection;
                        app.selection_at = shown.selection_rect;
                        app.mask_menu_open = !app.selection.is_empty();
                    }
                });
                let auto = left
                    .iter()
                    .filter(|m| m.state == textpane::State::Suggested)
                    .count();
                let kept = left
                    .iter()
                    .filter(|m| m.state == textpane::State::Kept)
                    .count();
                let masked = left.len() - auto - kept;
                let mut counts = Vec::new();
                if auto > 0 {
                    counts.push(t!("review-state", n = auto).to_string());
                }
                if masked > 0 {
                    counts.push(t!("review-masked", n = masked).to_string());
                }
                if kept > 0 {
                    counts.push(t!("review-kept", n = kept).to_string());
                }
                if counts.is_empty() {
                    ui.text(t!("review-hint")).muted().text_sm().w_fill();
                } else {
                    ui.text(counts.join("  ·  ")).muted().text_sm().w_fill();
                }
                if kept > 0 {
                    ui.text(t!("kept-note")).text_sm().w_fill();
                }
            });
            ui.column()
                .fill()
                .p(pad)
                .gap(gap)
                .bg(theme::sheet(&theme))
                .children(|ui| {
                    ui.row().w_fill().items_center().h(26.0).children(|ui| {
                        ui.text(if app.scan.review_incomplete {
                            t!("draft-preview")
                        } else {
                            t!("output-preview")
                        })
                        .font_semibold()
                        .text_size(17.0)
                        .text_color(ink);
                    });
                    let mut output_selection = 0..0;
                    ui.scroll().fill().children(|ui| {
                        let shown = Pane {
                            id: "safe-pane",
                            text: &display.text,
                            marks: &display.marks,
                            selectable: true,
                            placeholder: "",
                            markdown: false,
                            source: false,
                            hide_source_marks: false,
                            seed: None,
                        }
                        .show(ui);
                        if let Some(mark) = shown.clicked_mark {
                            open_detail(app, ui, &mark);
                        }
                        output_selection = shown.selection;
                    });
                    let mut edited = false;
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        if ui.button(t!("marker-mask-selection"))
                            .tooltip(t!("marker-mask-hint").to_string()).outline().small()
                            .disabled(app.output_marker_spans(output_selection.clone()).is_empty())
                            .clicked() && app.mask_output_selection(output_selection.clone())
                        {
                            edited = true;
                        }
                        if ui.button(t!("marker-undo"))
                            .tooltip(t!("marker-undo-hint").to_string()).ghost().small()
                            .disabled(app.output_markers.is_empty())
                            .clicked() && app.undo_output_marker()
                        {
                            edited = true;
                        }
                    });
                    // Never export a frame-old snapshot after a marker edit.
                    if edited {
                        textpane::clear_selection(ui, "safe-pane");
                        let latest = app.preview();
                        export_actions(app, ui, &latest);
                    } else {
                        export_actions(app, ui, &display);
                    }
                });
        });
        if app.reply.available() || app.reply.tokens {
            ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                ui.column().w_fill().gap(3.0).children(|ui| {
                    if app.reply.tokens && !app.reply.available() {
                        let eligible = app
                            .resolved()
                            .iter()
                            .any(|s| s.replacement.is_none() && s.kind != "BLACKOUT");
                        let hint = if !eligible {
                            t!("no-tokens")
                        } else {
                            t!("token-help")
                        };
                        ui.text(hint).text_sm().muted().w_fill();
                    } else {
                        ui.text(t!("reply-memory")).text_sm().muted().w_fill();
                    }
                });
                if app.reply.available() && ui.button(t!("restore-reply")).outline().clicked() {
                    app.reply.editing = true;
                    app.mask_menu_open = false;
                    textpane::clear_selection(ui, "original-pane");
                    textpane::clear_selection(ui, "safe-pane");
                }
            });
        }
        footer(app, ui);
    });
}

fn open_detail(app: &mut Confide, ui: &mut Ui<'_>, mark: &textpane::Mark) {
    app.reveal_detail = false;
    app.mask_menu_open = false;
    app.selection = 0..0;
    app.label_picker_for = Some((mark.orig_start, mark.orig_end));
    ui.open_dialog("span-menu");
}

fn export_actions(app: &mut Confide, ui: &mut Ui<'_>, display: &textpane::Display) {
    let allowed = app.export_allowed();
    ui.row().w_fill().gap(10.0).items_center().children(|ui| {
        ui.spacer();
        if ui
            .button(t!("save-text"))
            .tooltip(t!("output-caption").to_string())
            .ghost()
            .disabled(!allowed)
            .clicked()
        {
            app.save_digest = Some(Sha256::digest(display.text.as_bytes()).into());
            ui.show_file_dialog(
                "save-txt",
                FileDialog::save_file()
                    .title(t!("save-text").to_string())
                    .file_name("confide-reviewed.txt")
                    .filter(t!("file-text").to_string(), &["txt"]),
            );
        }
        if ui
            .button(t!("copy"))
            .tooltip(t!("output-caption").to_string())
            .primary()
            .disabled(!allowed)
            .clicked()
        {
            if crate::clipboard::copy_private(ui, &display.text) {
                if app.reply.tokens {
                    app.reply.remember(display, &app.resolved());
                }
                app.toast = Some(t!("copied").to_string());
            } else {
                app.toast = Some(t!("copy-failed").to_string());
            }
        }
    });
    if let Some(paths) = ui.file_dialog_result("save-txt") {
        let expected = app.save_digest.take();
        if let Some(path) = paths.first() {
            let current = Sha256::digest(display.text.as_bytes()).into();
            if allowed && expected == Some(current) && crate::store::write_private(path, &display.text).is_ok() {
                if app.reply.tokens {
                    app.reply.remember(display, &app.resolved());
                }
                app.toast = Some(t!("saved").to_string());
            } else {
                app.toast = Some(t!("save-failed").to_string());
            }
        }
    }
}

fn coverage(app: &mut Confide, ui: &mut Ui<'_>) {
    match app.coverage() {
        super::Coverage::Nothing(names) => {
            let (bg, fg) = theme::danger(&ui.theme());
            ui.column()
                .w_fill()
                .gap(3.0)
                .p(7.0)
                .rounded(4.0)
                .bg(bg)
                .children(|ui| {
                    let body = if names.is_empty() {
                        t!("checks-unfinished").to_string()
                    } else {
                        t!("checks-none-body", tools = names.join(", ")).to_string()
                    };
                    if download_warning(ui, format!("{} · {}", t!("checks-none-title"), body), fg) {
                        app.screen = super::Screen::Downloads;
                    }
                    ui.flow().w_fill().gap(8.0).children(|ui| {
                        ui.checkbox(&mut app.unchecked_ack, t!("checks-none-ack"));
                        if ui.button(t!("retry-checks")).small().outline().clicked() {
                            app.retry();
                        }
                        if ui.button(t!("open-downloads")).link().small().clicked() {
                            app.screen = super::Screen::Downloads;
                        }
                    });
                });
        }
        super::Coverage::Partial(names) => {
            let (bg, fg) = theme::warning(&ui.theme());
            ui.row()
                .items_center()
                .w_fill()
                .gap(8.0)
                .p(8.0)
                .rounded(4.0)
                .bg(bg)
                .children(|ui| {
                    if download_warning(ui, t!("checks-partial", tools = names.join(", ")), fg) {
                        app.screen = super::Screen::Downloads;
                    }
                    if ui.button(t!("retry-checks")).small().outline().clicked() {
                        app.retry();
                    }
                    if ui.button(t!("open-downloads")).link().small().clicked() {
                        app.screen = super::Screen::Downloads;
                    }
                });
        }
        super::Coverage::Complete if app.resolved().is_empty() => {
            ui.text(t!("empty-result")).text_size(13.0).muted().w_fill();
        }
        _ => {}
    }
}

fn download_warning(ui: &mut Ui<'_>, message: impl std::fmt::Display, color: Color) -> bool {
    ui.rich_text(|text| {
        text.link(message, ()).text_color(color);
    })
    .text_size(13.0)
    .w_fill()
    .clicked()
}

fn checks_menu(app: &mut Confide, ui: &mut Ui<'_>) {
    if app.step_filter.is_some() && ui.button(t!("step-show-all")).link().small().clicked() {
        app.step_filter = None;
    }
    if !app.scan.steps.is_empty() {
        let button = ui.button(t!("review-checks")).small().ghost().response();
        ui.popover(&button).w(500.0).children(|ui| {
            let (_, breakdown) = app.removed_summary();
            if !breakdown.is_empty() {
                ui.text(breakdown).text_sm().w_fill();
            }
            super::chain::show(app, ui);
        });
    }
}

fn footer(app: &mut Confide, ui: &mut Ui<'_>) {
    let coverage = app.coverage();
    ui.row().items_center().w_fill().gap(12.0).children(|ui| {
        if !matches!(coverage, super::Coverage::Nothing(_)) {
            let count = app.resolved().len();
            let headline = if count == 0 && !app.choices.is_empty() {
                t!("kept-only").to_string()
            } else {
                t!("removed-n", n = count).to_string()
            };
            ui.text(headline).font_semibold().text_size(13.0);
        }
        if matches!(coverage, super::Coverage::Complete) {
            ui.text(t!("responsibility-note"))
                .text_sm()
                .muted()
                .w_fill();
        } else {
            // The warning above the document already explains the risk.
            ui.spacer();
        }
        checks_menu(app, ui);
    });
}

/// "<Language> (detected) ▾", a plain button that opens the language menu.
fn detected_language(app: &mut Confide, ui: &mut Ui<'_>) {
    let requested = if app.scan.requested_language.is_empty() {
        &app.settings.language
    } else {
        &app.scan.requested_language
    };
    let label = if app.scan.lang_name.is_empty() || requested != "auto" {
        let name = app
            .preset_labels()
            .iter()
            .find(|(code, _)| code == requested)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| t!("language-auto").to_string());
        format!("{name} ▾")
    } else {
        format!(
            "{} ({}) ▾",
            crate::i18n::language_name(&app.scan.lang, &app.scan.lang_name),
            t!("detected")
        )
    };
    language_button_with(app, ui, &label);
}

fn reset(app: &mut Confide) {
    app.reply.reset();
    app.save_digest = None;
    app.original.clear();
    app.unchecked_ack = false;
    app.reveal_source = false;
    app.pending_paste = None;
    app.engine_spans.clear();
    app.choices.clear();
    app.manual.clear();
    app.output_markers.clear();
    app.file_name = None;
    app.convert_error = None;
    app.pending_file_name = None;
    app.conversion_incomplete = false;
    app.mask_adds_to_list = false;
    app.scan = super::Scan::default();
    app.scan.running = false;
    app.scan_done = false;
    app.view_result = false;
    app.selection = 0..0;
    app.selection_at = None;
    app.selected_text.clear();
    app.mask_menu_open = false;
}

fn style_switch(app: &mut Confide, ui: &mut Ui<'_>) {
    let current = app.settings.mask_style();
    let mut chosen = Some(if app.reply.tokens {
        3
    } else {
        match current {
            MaskStyle::Labels => 0usize,
            MaskStyle::Pseudonyms => 1,
            MaskStyle::BlackBars => 2,
        }
    });
    let small = ui.window_size().0 < 910.0;
    let group = ui.toggle_group(&mut chosen).outline();
    let group = if small { group.small() } else { group };
    let changed = group.children(|g| {
        g.item(0, t!("style-labels"));
        g.item(1, t!("style-pseudonyms"));
        g.item(2, t!("style-bars"));
        g.item(3, t!("style-tokens"));
    });
    if changed && chosen.is_some() {
        app.reply.tokens = chosen == Some(3);
        if app.reply.tokens {
            return;
        }
        let style = match chosen {
            Some(1) => MaskStyle::Pseudonyms,
            Some(2) => MaskStyle::BlackBars,
            _ => MaskStyle::Labels,
        };
        app.set_mask_style(style);
        textpane::clear_selection(ui, "safe-pane");
    }
}
