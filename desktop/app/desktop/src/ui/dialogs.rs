//! Dialogs and the mask popover: a selection's actions, a clicked chip, How it works, and the
//! install approval.

use cpui::{t, Style, Ui};

use crate::mask::Decision;

use super::{kind_phrase, theme, Confide};

/// Declares every dialog; cpui shows only the open ones.
pub fn show_all(app: &mut Confide, ui: &mut Ui<'_>) {
    if !app.scan.running && app.converting.is_none() {
        mask_popover(app, ui);
        chip_menu(app, ui);
    }
    super::guide::show(app, ui);
    install_approval(app, ui);
    paste_replace(app, ui);
}

/// On a selection in the text: hide "X" as a kind, or black it out, and optionally add it to the
/// user's list. A floating panel below the selection, or along the bottom if its place is
/// unknown.
fn mask_popover(app: &mut Confide, ui: &mut Ui<'_>) {
    if !app.mask_menu_open {
        return;
    }
    if app.selection.start >= app.selection.end {
        app.mask_menu_open = false;
        return;
    }
    let theme = ui.theme();
    let count = crate::mask::manual_from_selection(&app.original, app.selection.clone(), "OTHER").len();
    if count == 0 {
        app.mask_menu_open = false;
        return;
    }
    let places = if count == 1 {
        t!("one-place").to_string()
    } else {
        t!("many-places", n = count).to_string()
    };
    let mut chosen: Option<&'static str> = None;
    let mut close = false;

    // Anchored below the selection when the pane knows where it is, else along the bottom.
    let near_selection = app.selection_at.is_some();
    let anchor = app
        .selection_at
        .map(cpui::Place::Below)
        .unwrap_or(cpui::Place::Edge(cpui::Side::Bottom));
    let mut overlay = ui.overlay(anchor);
    if !near_selection {
        overlay = overlay.w_fill().items_center().p(16.0);
    }
    overlay.children(|ui| {
            ui.container(
                Style::column()
                    .gap(8.0)
                    .p(12.0)
                    .bg(theme.surface)
                    .rounded(theme.radius_lg)
                    .border(1.0, theme.border)
                    .shadow(18.0, 4.0, theme.shadow)
                    .max_w(520.0),
            )
            .children(|ui| {
                ui.text(t!("hide-selection", places = places))
                    .font_semibold()
                    .text_size(13.0)
                    .w_fill();
                // The kinds wrap inside the panel instead of pushing past its edge.
                ui.container(Style::row().flex_wrap().gap(6.0).items_center().w_fill())
                    .children(|ui| {
                        for (kind, label) in kind_buttons() {
                            if ui.button(label).outline().small().clicked() {
                                chosen = Some(kind);
                            }
                        }
                    });
                ui.row().gap(6.0).items_center().w_fill().children(|ui| {
                    if !app.list_locked { ui.checkbox(&mut app.mask_adds_to_list, t!("also-add-to-list")); }
                    ui.spacer();
                    if ui.button(t!("cancel")).ghost().small().clicked() {
                        close = true;
                    }
                });
            });
        });

    if let Some(kind) = chosen {
        app.mask_selection(kind);
        super::textpane::clear_selection(ui, "original-pane");
    } else if close {
        app.mask_adds_to_list = false;
        app.mask_menu_open = false;
        app.selection = 0..0;
        super::textpane::clear_selection(ui, "original-pane");
    }
}

/// The four kinds plus Black out, as the mask menu labels them.
fn kind_buttons() -> Vec<(&'static str, String)> {
    vec![
        ("PERSON", t!("mask-person").to_string()),
        ("LOCATION", t!("mask-place").to_string()),
        ("DATE", t!("mask-date").to_string()),
        ("OTHER", t!("mask-other").to_string()),
        ("BLACKOUT", t!("mask-blackout").to_string()),
    ]
}

/// The same occurrence can be reviewed from either pane. An explicit reveal lasts for
/// just this occurrence and never affects output. Escape and scrim dismissal reset it too.
fn chip_menu(app: &mut Confide, ui: &mut Ui<'_>) {
    use super::textpane::State;
    if !ui.is_dialog_open("span-menu") {
        app.reveal_detail = false;
        app.label_picker_for = None;
        return;
    }
    let display = app.preview();
    let Some(i) = display.marks.iter().position(|m| app.label_picker_for == Some((m.orig_start, m.orig_end))) else {
        ui.close_dialog("span-menu");
        app.reveal_detail = false;
        return;
    };
    let m = &display.marks[i];
    let (start, end) = (m.orig_start, m.orig_end);
    let mut decision = None;
    let mut undo = false;
    let mut close = false;
    let mut next = None;
    let sources: Vec<String> = app.sources_at(start, end).iter().map(|s| app.step_name(s)).collect();
    ui.dialog("span-menu")
        .title(t!("detail-index", i = i+1, n = display.marks.len()))
        .children(|ui| {
            let state = match m.state {
                State::Suggested => t!("suggested"),
                State::Masked => t!("masked-by-you"),
                State::Kept => t!("kept"),
            };
            ui.text(state).font_semibold();
            if !sources.is_empty() {
                ui.text(t!("found-by", steps = sources.join(", "))).muted().text_sm().w_fill();
            }
            if m.state != State::Kept {
                ui.text(t!("was-a", kind = kind_phrase(&m.kind))).muted().text_sm();
                ui.text(&display.text[m.start..m.end]).font_semibold().w_fill().truncate();
                if ui.button(if app.reveal_detail { t!("hide-detail") } else { t!("show-detail") })
                    .outline().small().clicked() {
                    app.reveal_detail = !app.reveal_detail;
                }
            }
            if app.reveal_detail || m.state == State::Kept {
                ui.scroll().w_fill().h(56.0).children(|ui| {
                    ui.text(&app.original[start..end]).w_fill();
                });
            }
            if m.state == State::Kept {
                if ui.button(t!("restore-mask")).primary().clicked() { undo = true; }
            } else {
                ui.text(t!("keep-note")).text_sm().w_fill();
                ui.row().gap(10.0).children(|ui| {
                    if ui.button(t!("accept-mask")).primary().clicked() {
                        decision = Some(Decision::Relabel(m.kind.clone()));
                    }
                    if ui.button(t!("keep-original")).outline().clicked() {
                        decision = Some(Decision::Keep);
                    }
                });
            }
            ui.separator();
            ui.text(t!("change-label")).muted().text_sm();
            ui.container(Style::row().flex_wrap().gap(6.0).w_fill()).children(|ui| {
                for (kind, label) in kind_buttons() {
                    if ui.button(label).small().outline().clicked() {
                        decision = Some(Decision::Relabel(kind.to_string()));
                    }
                }
            });
            ui.row().w_fill().items_center().gap(6.0).children(|ui| {
                if ui.button(t!("prev-detail")).small().disabled(i == 0).clicked() { next = i.checked_sub(1); }
                if ui.button(t!("next-detail")).small().disabled(i+1 == display.marks.len()).clicked() {
                    next = Some(i+1);
                }
                ui.spacer();
                if theme::close_button(ui, &t!("close").to_string()) { close = true; }
            });
        });
    if let Some(other) = next.and_then(|n| display.marks.get(n)) {
        app.reveal_detail = false;
        app.label_picker_for = Some((other.orig_start, other.orig_end));
    }
    if undo {
        app.choices.retain(|c| (c.start, c.end) != (start, end));
        close = true;
    }
    if let Some(decision) = decision {
        app.decide(start, end, decision);
        close = true;
    }
    if close {
        app.reveal_detail = false;
        app.label_picker_for = None;
        ui.close_dialog("span-menu");
    }
}

/// The explicit approval before an install that uses the network.
fn install_approval(app: &mut Confide, ui: &mut Ui<'_>) {
    let Some(layer) = app.install_ask.clone() else {
        app.qwen_folder = None;
        return;
    };
    let row = app.tools.iter().find(|t| t.layer == layer);
    let name = row.map(|t| t.name()).unwrap_or_else(|| layer.clone());
    let body = match row.map(|t| t.download_mb).filter(|mb| *mb > 0) {
        Some(mb) => t!(
            "install-body-size",
            tool = name.clone(),
            size = super::human_size(mb * 1_000_000)
        )
        .to_string(),
        None => t!("install-body", tool = name.clone()).to_string(),
    };
    let route = app.settings.llm_engine.key();
    let qwen = layer == "llm" && route != "applefm";
    if let Some(paths) = ui.file_dialog_result("qwen-folder") {
        if qwen {
            if let Some(path) = paths.first() {
                app.qwen_folder = Some(path.clone());
            }
        }
    }
    let switching = if route == "ollama" {
        !app.settings.ollama_model.is_empty()
    } else {
        !app.settings.llm_model_path.is_empty()
    };
    let confirmed = if qwen {
        let mut agree = false;
        let mut cancel = false;
        let (size, space, provider) = match app.settings.qwen() {
            "1.7" => ("1.11", "2.3", "Unsloth"),
            "4" => ("2.50", "5.1", "Qwen"),
            _ => ("5.03", "10.2", "Qwen"),
        };
        ui.dialog("install-ask").title(format!("Qwen3 {}B · Q4_K_M",app.settings.qwen())).children(|ui| {
            ui.text(t!("qwen-size", size=size, provider=provider)).w_fill();
            ui.text(t!("qwen-terms")).w_fill();
            ui.row().gap(8.).children(|ui| {
                if ui.button(t!("qwen-folder")).small().outline().clicked() {
                    ui.show_file_dialog("qwen-folder", cpui::FileDialog::open_folder());
                }
                if app.qwen_folder.is_some() && ui.button(t!("qwen-reset")).small().link().clicked() {
                    app.qwen_folder = None;
                }
            });
            if let Some(path) = &app.qwen_folder {
                let full = path.display().to_string();
                let n = full.chars().count();
                let short = if n > 42 {
                    format!("{}…{}", full.chars().take(17).collect::<String>(),
                        full.chars().skip(n - 22).collect::<String>())
                } else { full.clone() };
                ui.text(short).text_sm().w_fill().tooltip(full);
                ui.text(t!("qwen-external")).w_fill();
            } else if route == "ollama" {
                ui.text(t!("qwen-import", space=space)).w_fill();
            } else {
                ui.text(t!("qwen-default")).w_fill();
            }
            if route != "ollama" || app.qwen_folder.is_some() {
                ui.text(t!("qwen-runtime")).text_sm().w_fill();
            }
            if switching { ui.text(t!("qwen-switch")).w_fill(); }
            super::guide::site(app, ui, "Apache License 2.0", "https://www.apache.org/licenses/LICENSE-2.0");
            ui.row().gap(10.).children(|ui| {
                if ui.button(t!("cancel")).outline().clicked() { cancel = true; }
                if ui.button(t!("qwen-agree")).primary().clicked() { agree = true; }
            });
        });
        if cancel { ui.close_dialog("install-ask"); }
        agree && !cancel
    } else {
        ui
        .alert_dialog("install-ask", t!("install-title", tool = name.clone()))
        .description(body)
        .confirm(t!("install"))
        .cancel(t!("cancel"))
        .confirmed()
    };
    if confirmed {
        if let Some(engine) = &app.engine {
            if qwen {
                let mut target = app.settings.managed_qwen_target();
                if app.qwen_folder.is_some() {
                    target.llm_engine = crate::settings::LlmEngine::Llamacpp;
                }
                let id = engine.install(&layer, &target, true, app.qwen_folder.as_deref());
                app.pending_qwen = Some((id, app.settings.clone(), app.qwen_folder.take()));
            } else {
                engine.install(&layer, &app.settings, false, None);
            }
        }
        if let Some(row) = app.tools.iter_mut().find(|r| r.layer == layer) {
            row.installing = true;
        }
        app.install_ask = None;
        ui.close_dialog("install-ask");
    } else if !ui.is_dialog_open("install-ask") {
        app.qwen_folder = None;
        app.install_ask = None;
    }
}

/// Asks before a window-level paste replaces a result already on screen. Replace swaps in the
/// clipboard text and returns to the editable paste area; Cancel keeps the result.
fn paste_replace(app: &mut Confide, ui: &mut Ui<'_>) {
    if app.pending_replace.is_none() {
        // Close any dialog left over from a paste that was already dealt with.
        if ui.is_dialog_open("paste-replace") {
            ui.close_dialog("paste-replace");
        }
        return;
    }
    if app.reply.available() {
        let mut replace = false;
        let mut reply = false;
        let mut cancel = false;
        ui.dialog("paste-replace").title(t!("paste-reply-title")).children(|ui| {
            ui.text(t!("paste-reply-body")).w_fill();
            ui.row().gap(8.0).children(|ui| {
                reply = ui.button(t!("restore-reply")).primary().clicked();
                replace = ui.button(t!("replace")).outline().clicked();
                cancel = ui.button(t!("cancel")).ghost().clicked();
            });
        });
        if reply || replace || cancel { ui.close_dialog("paste-replace"); }
        if reply {
            app.reply.editing = true;
            app.reply.shown = false;
            app.reply.draft = app.pending_replace.take().unwrap_or_default();
            app.mask_menu_open = false;
            app.selection = 0..0;
        } else if replace {
            super::paste::confirm_replace(app);
        } else if !ui.is_dialog_open("paste-replace") {
            app.pending_replace = None;
        }
        return;
    }
    let replace = ui
        .alert_dialog("paste-replace", t!("paste-replace-title"))
        .description(t!("paste-replace-body"))
        .confirm(t!("replace"))
        .cancel(t!("cancel"))
        .confirmed();
    let open = ui.is_dialog_open("paste-replace");
    if replace {
        super::paste::confirm_replace(app);
    } else if !open {
        // Cancelled, or dismissed with Escape or the scrim: keep the result.
        app.pending_replace = None;
    }
}
