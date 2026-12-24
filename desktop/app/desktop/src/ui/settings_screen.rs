//! Settings: languages, thoroughness, replacement style, My list, interface language,
//! updates, and the collapsed per-tool Advanced section.

use cpui::{t, FileDialog, IconName, Style, Ui};

use crate::settings::{LlmEngine, Mode, ThemePreference};

use super::{theme, Confide};

pub fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    let downloads = app.screen == super::Screen::Downloads;
    ui.column().fill().children(|ui| {
        ui.scroll().fill().w_fill().children(|ui| {
            ui.column()
                .w_fill()
                .items_center()
                .p(32.0)
                .children(|ui| {
                    ui.column()
                        .w_fill()
                        .max_w(760.0)
                        .gap(22.0)
                        .children(|ui| {
                            ui.row().w_fill().items_center().children(|ui| {
                                ui.text(if downloads { t!("downloads-title") } else { t!("settings-title") }).font_semibold().text_size(24.0);
                                if app.has_result() && !app.reply.editing && !app.scan.running && app.converting.is_none() {
                                    ui.spacer();
                                    let busy = app.tools.iter().any(|r| r.installing || r.removing);
                                    if ui.button(t!("recheck-settings")).outline().small().disabled(busy).clicked() {
                                        app.retry();
                                        app.screen = super::Screen::Home;
                                    }
                                }
                            });

                            if downloads {
                                tool_list(app, ui, true);
                                return;
                            }
                            card(ui, |ui| interface_controls(app, ui));
                            sample(app, ui);
                            languages(app, ui);
                            thoroughness(app, ui);
                            replacement_style(app, ui);
                            my_list(app, ui);
                            updates(app, ui);
                            advanced(app, ui);
                        });
                });
        });
        footer(app, ui);
    });
}

fn footer(app: &mut Confide, ui: &mut Ui<'_>) {
    let colors = ui.theme();
    let mut failed = ui.local("settings-save-failed", || false);
    ui.separator();
    ui.container(
        Style::column().w_fill().items_center().px(32.0).py(10.0).bg(colors.background),
    )
    .children(|ui| {
        ui.row().w_fill().max_w(760.0).items_center().gap(12.0).children(|ui| {
            if failed {
                ui.text(t!("settings-save-error")).text_color(colors.danger).w_fill();
            } else {
                ui.spacer();
            }
            if ui.button(t!("settings-save-close")).clicked() {
                failed = app.settings.save(&crate::settings::settings_path()).is_err();
                if !failed {
                    app.screen = super::Screen::Home;
                }
            }
        });
    });
    ui.local_mut("settings-save-failed", || false, |state| *state = failed);
}


fn card(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    let theme_now = ui.theme();
    ui.container(
        Style::column()
            .w_fill()
            .gap(10.0)
            .p(16.0)
            .bg(theme_now.surface)
            .rounded(theme_now.radius_lg)
            .border(1.0, theme_now.border),
    )
    .children(f);
}

fn sample(app: &mut Confide, ui: &mut Ui<'_>) {
    let sample = t!("settings-sample-text").to_string();
    let can_open = app.can_insert_sample();
    card(ui, |ui| {
        theme::section(ui, t!("settings-sample-title"));
        ui.text(t!("settings-sample-note")).muted().text_sm().w_fill();
        ui.container(Style::column().w_fill().p(10.0).rounded(5.0).bg(ui.theme().muted))
            .children(|ui| { ui.text(&sample).w_fill(); });
        ui.row().w_fill().items_center().gap(8.0).children(|ui| {
            if ui.button(t!("settings-sample-copy")).outline().small().clicked() {
                ui.copy_text(&sample);
                app.toast = Some(t!("settings-sample-copied").to_string());
            }
            if ui.button(t!("settings-sample-open")).small().disabled(!can_open).clicked() {
                app.insert_sample();
            }
        });
        if !can_open {
            ui.text(t!("settings-sample-busy")).muted().text_sm().w_fill();
        }
    });
}


fn languages(app: &mut Confide, ui: &mut Ui<'_>) {
    card(ui, |ui| {
        theme::section(ui, t!("settings-languages"));
        let muted_bg = ui.theme().muted;
        let presets = app.preset_labels();
        let mut chosen: Option<String> = None;
        let mut install: Option<&'static str> = None;
        // Every preset as a row, with its state; the first is "Detect automatically".
        for (code, name) in &presets {
            let selected = *code == app.settings.language;
            // Names for Russian come from natasha; the other presets use GLiNER.
            let layer = if code == "ru" { "natasha" } else { "gliner" };
            let ready = app.tools.iter().any(|tool| tool.layer == layer && tool.ready);
            let (_, row) = ui
                .row()
                .w_fill()
                .items_center()
                .gap(10.0)
                .px(6.0)
                .py(4.0)
                .rounded(8.0)
                .hover(move |s| s.bg(muted_bg))
                .children_with_response(|ui| {
                    let label = if selected { format!("{name} ✓") } else { name.clone() };
                    ui.text(label).w_fill();
                    if code == "auto" {
                        ui.badge(t!("language-auto-state")).success();
                    } else if ready {
                        ui.badge(t!("language-ready")).success();
                    } else if ui.button(t!("download")).outline().small().clicked() {
                        install = Some(layer);
                    }
                });
            if row.clicked() && install.is_none() {
                chosen = Some(code.clone());
            }
            ui.separator();
        }
        if let Some(code) = chosen {
            app.set_text_language(code);
        }
        if let Some(layer) = install {
            app.install_ask = Some(layer.to_string());
            ui.open_dialog("install-ask");
        }
    });
}

fn thoroughness(app: &mut Confide, ui: &mut Ui<'_>) {
    card(ui, |ui| {
        theme::section(ui, t!("settings-mode"));
        ui.text(t!("settings-mode-note")).muted().text_size(13.0).w_fill();
        let mut chosen = Some(match app.settings.mode {
            Mode::Fast => 0usize,
            Mode::Thorough => 1,
            Mode::Maximum => 2,
        });
        let changed = ui.toggle_group(&mut chosen).outline().children(|g| {
            g.item(0, t!("mode-fast"));
            g.item(1, t!("mode-thorough"));
            g.item(2, t!("mode-maximum"));
        });
        if changed && chosen.is_some() {
            app.set_mode(match chosen {
                Some(0) => Mode::Fast,
                Some(2) => Mode::Maximum,
                _ => Mode::Thorough,
            });
        }
    });
}

fn replacement_style(app: &mut Confide, ui: &mut Ui<'_>) {
    card(ui, |ui| {
        theme::section(ui, t!("settings-style"));
        ui.text(t!("style-document-note")).muted().text_size(13.).w_fill();
        let current = app.settings.mask_style();
        let mut chosen = Some(match current {
            crate::mask::MaskStyle::Labels => 0usize,
            crate::mask::MaskStyle::Pseudonyms => 1,
            crate::mask::MaskStyle::BlackBars => 2,
        });
        let changed = ui.toggle_group(&mut chosen).outline().children(|g| {
            g.item(0, t!("style-labels"));
            g.item(1, t!("style-pseudonyms"));
            g.item(2, t!("style-bars"));
        });
        if changed && chosen.is_some() {
            app.reply.tokens = false;
            app.set_mask_style(match chosen {
                Some(1) => crate::mask::MaskStyle::Pseudonyms,
                Some(2) => crate::mask::MaskStyle::BlackBars,
                _ => crate::mask::MaskStyle::Labels,
            });
        }
    });
}

fn my_list(app: &mut Confide, ui: &mut Ui<'_>) {
    card(ui, |ui| {
        theme::section(ui, t!("list-title"));
        ui.text(t!("list-note")).muted().text_size(13.0).w_fill();

        if app.list_locked {
            ui.alert(t!("list-load-error")).danger();
            if ui.button(t!("retry-list")).outline().clicked() { app.read_list(); }
            return;
        }

        // The two sides, as a row of entries: Always hide with replacements, Never hide.
        let entries = app.list.entries.clone();
        if entries.is_empty() {
            ui.text(t!("empty-list")).muted().text_size(13.0);
        }
        let mut remove = None;
        for (index, entry) in entries.iter().enumerate() {
            ui.key(index, |ui| {
                ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                    ui.badge(if entry.always { t!("always-hide") } else { t!("never-hide") })
                        .when(!entry.always, |b| b.primary());
                    ui.column().gap(2.0).w(cpui::Sizing::FILL).children(|ui| {
                        ui.text(entry.text.clone());
                        if !entry.replacement.is_empty() {
                            ui.text(format!("→ {}", entry.replacement)).muted().text_sm();
                        }
                    });
                    if ui.button("✕").ghost().small().clicked() {
                        remove = Some(index);
                    }
                });
            });
            ui.separator();
        }
        if let Some(index) = remove {
            app.remove_list_entry(index);
        }

        ui.row().w_fill().items_center().gap(8.0).children(|ui| {
            let mut side = Some(if app.list_always { 0usize } else { 1usize });
            let changed = ui.toggle_group(&mut side).outline().small().children(|g| {
                g.item(0, t!("always-hide"));
                g.item(1, t!("never-hide"));
            });
            if changed {
                app.list_always = side == Some(0);
            }
            let submitted = ui
                .text_input(&mut app.list_input)
                .placeholder(t!("add-term"))
                .small()
                .submitted();
            if app.list_always {
                ui.text_input(&mut app.list_replacement)
                    .placeholder(t!("replacement-label"))
                    .small()
                    .w(180.0);
            }
            let add = if app.list_error.as_deref() == Some("list-add-error") {
                t!("retry-add")
            } else {
                t!("add")
            };
            if ui.button(add).small().clicked() || submitted {
                app.add_list_entry();
            }
        });
        if let Some(error) = &app.list_error {
            ui.alert(t!(error)).danger();
        }

        ui.row().w_fill().items_center().gap(8.0).children(|ui| {
            if !app.list.entries.is_empty() && ui.button(t!("rotate-key")).outline().small().clicked() {
                ui.open_dialog("rotate-list-key");
            }
            ui.spacer();
            if ui.button(t!("export-list")).outline().small().clicked() {
                ui.show_file_dialog(
                    "export-list",
                    FileDialog::save_file()
                        .title(t!("export-list").to_string())
                        .file_name("confide-list.txt")
                        .filter(t!("file-text").to_string(), &["txt"]),
                );
            }
            if ui.button(t!("wipe-list")).danger().outline().small().clicked() {
                ui.open_dialog("wipe-list");
            }
        });
        if let Some(paths) = ui.file_dialog_result("export-list") {
            if let Some(path) = paths.first() {
                if crate::store::write_private(path, export_text(&app.list)).is_ok() {
                    app.toast = Some(t!("exported").to_string());
                }
            }
        }
        ui.text(t!("list-encrypted-note")).muted().text_size(12.0).w_fill();
        if ui.alert_dialog("rotate-list-key", t!("rotate-title"))
            .description(t!("rotate-body")).confirm(t!("rotate-key")).cancel(t!("cancel"))
            .danger().confirmed()
        {
            match crate::store::rotate(&crate::store::KeychainKey, &crate::settings::list_path()) {
                Ok(()) => {
                    if app.list_error.as_deref() == Some("rotate-failed") { app.list_error = None; }
                    app.toast = Some(t!("rotate-done").to_string());
                }
                Err(_) => app.list_error = Some("rotate-failed".into()),
            }
        }
        wipe_dialog(app, ui);
    });
}

/// The same controls are available before accepting the first-run agreement.
pub(super) fn interface_controls(app: &mut Confide, ui: &mut Ui<'_>) {
    ui.row().w_fill().items_center().gap(18.0).children(|ui| {
        ui.column().gap(7.0).children(|ui| {
            theme::section(ui, t!("settings-interface"));
            let mut selected = Some(app.settings.ui_language.as_str());
            let changed = ui.toggle_group(&mut selected).outline().small().children(|group| {
                group.item("system", t!("interface-system"));
                for &(tag, name) in crate::i18n::LANGUAGES {
                    group.item(tag, name);
                }
            });
            if changed {
                if let Some(tag) = selected {
                    let tag = tag.to_owned();
                    let previous = cpui::i18n::language();
                    crate::i18n::select(ui, &tag);
                    if !app.settings.first_run_done && app.first_run_step == super::FirstRunStep::Agreement && previous != cpui::i18n::language() {
                        app.agreement_accepted = false;
                    }
                    app.set_ui_language(tag);
                }
            }
        });
        ui.spacer();
        ui.column().gap(7.0).children(|ui| {
            theme::section(ui, t!("theme-title"));
            let mut selected = Some(app.settings.theme);
            let changed = ui.toggle_group(&mut selected).outline().small().children(|group| {
                group.item(ThemePreference::System, t!("theme-system"));
                group.item(ThemePreference::Light, t!("theme-light"));
                group.item(ThemePreference::Dark, t!("theme-dark"));
            });
            if changed {
                if let Some(choice) = selected {
                    app.change_theme(ui, choice);
                }
            }
        });
    });
}

fn updates(app: &mut Confide, ui: &mut Ui<'_>) {
    card(ui, |ui| {
        ui.row().w_fill().items_center().gap(10.0).children(|ui| {
            theme::section(ui, t!("settings-updates"));
            ui.spacer();
            if ui.button(t!("check-for-updates")).outline().small().clicked() {
                app.toast = Some(t!("up-to-date", version = env!("CARGO_PKG_VERSION")).to_string());
            }
        });
        ui.text(t!("settings-updates-note")).muted().text_size(12.0).w_fill();
    });
}

fn advanced(app: &mut Confide, ui: &mut Ui<'_>) {
    ui.collapsible(t!("advanced")).children(|ui| {
        tool_list(app, ui, false);
    });
}

fn tool_list(app: &mut Confide, ui: &mut Ui<'_>, downloads: bool) {
        card(ui, |ui| {
            if !downloads {
                super::discovery::results(app, ui, false);
                ui.separator();
            }
            let mut tools = app.tools.clone();
            if downloads {
                tools.sort_by_key(|tool| {
                    let failed = app.scan.skipped.iter().any(|(layer, _)| layer == tool.layer)
                        || app.scan.steps.iter().any(|step| step.step == tool.layer &&
                            matches!(step.status.as_str(), "skipped" | "failed"));
                    (!failed, tool.layer != "llm")
                });
            }
            for tool in &tools {
                ui.row().w_fill().items_center().gap(10.0).children(|ui| {
                    ui.column().gap(1.0).w(cpui::Sizing::FILL).children(|ui| {
                        ui.text(tool.name()).w_fill();
                        ui.text(tool_detail(tool)).muted().text_sm();
                    });
                    if tool.layer == "llm" {
                        ui.column().gap(4.).children(|ui| {
                            llm_engine_select(app, ui);
                            if app.settings.llm_engine != LlmEngine::Applefm && !tool.installing && !tool.removing {
                                let mut options = vec![
                                    ("auto".to_string(),format!("{} · Qwen3 {}B", t!("qwen-auto"), crate::settings::automatic_qwen())),
                                    ("1.7".to_string(),"Qwen3 1.7B".to_string()),
                                    ("4".to_string(),"Qwen3 4B".to_string()),
                                    ("8".to_string(),"Qwen3 8B".to_string()),
                                ];
                                let manual = if app.settings.llm_engine == LlmEngine::Ollama {
                                    !app.settings.ollama_model.is_empty()
                                } else {
                                    !app.settings.llm_model_path.is_empty()
                                };
                                let mut choice = app.settings.qwen_size.clone();
                                if manual {
                                    choice = "custom".into();
                                    options.push((choice.clone(), t!("qwen-custom").to_string()));
                                }
                                if ui.select(&mut choice, &options).w(220.).changed() && choice != "custom" {
                                    app.settings.qwen_size = choice;
                                    if app.settings.llm_engine == LlmEngine::Ollama {
                                        app.settings.ollama_model.clear();
                                    } else {
                                        app.settings.llm_model_path.clear();
                                    }
                                    app.save_settings();
                                    app.request_status();
                                }
                            }
                        });
                    }
                    if tool.last_error.is_some() {
                        ui.text(t!("step-error")).muted().text_sm();
                    }
                    if tool.removing {
                        ui.spinner();
                        ui.text(t!("removing")).muted().text_sm();
                        return;
                    }
                    // Remove sits before the status, and only for what the app installed itself.
                    if tool.removable && !tool.installing && ui
                        .button(t!("tool-remove"))
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .clicked()
                    {
                        app.uninstall_ask = Some(tool.layer.to_string());
                        ui.open_dialog("uninstall-ask");
                    }
                    if tool.installing {
                        ui.spinner();
                        ui.text(t!("installing")).muted().text_sm();
                    } else if let Some(index) = app.offer_for(tool.layer).filter(|_| !tool.ready && !downloads) {
                        if ui.button(t!("found-use-instead")).outline().small().clicked() {
                            app.use_found(index);
                        }
                    } else if !tool.ready {
                        if ui
                            .button(t!("tool-install"))
                            .outline()
                            .small()
                            .icon(IconName::Download)
                            .clicked()
                        {
                            app.install_ask = Some(tool.layer.to_string());
                            ui.open_dialog("install-ask");
                        }
                    } else {
                        ui.badge(t!("tool-installed")).success();
                    }
                });
                ui.separator();
            }

            if app.engine_error.is_some() {
                ui.alert(t!("engine-error")).warning();
            }
        });
        uninstall_dialog(app, ui);
}

/// The line under a tool's name: its state, and a size when there is one to give. Before an
/// install, about how much it downloads; after the app installed it, what it takes on disk.
fn tool_detail(tool: &super::ToolRow) -> String {
    match (tool.ready, tool.bytes) {
        (true, Some(bytes)) => {
            t!("tool-installed-size", size = super::human_size(bytes)).to_string()
        }
        (true, None) => t!("tool-installed").to_string(),
        (false, _) if tool.download_mb > 0 => t!(
            "tool-missing-size",
            size = super::human_size(tool.download_mb * 1_000_000)
        )
        .to_string(),
        (false, _) => t!("tool-missing").to_string(),
    }
}

/// Confirms Remove: says what it frees and that installing again needs the internet.
fn uninstall_dialog(app: &mut Confide, ui: &mut Ui<'_>) {
    let Some(layer) = app.uninstall_ask.clone() else {
        return;
    };
    let Some(tool) = app.tools.iter().find(|t| t.layer == layer).cloned() else {
        app.uninstall_ask = None;
        return;
    };
    let size = super::human_size(tool.bytes.unwrap_or(0));
    let confirmed = ui
        .alert_dialog("uninstall-ask", t!("uninstall-title", tool = tool.name()))
        .description(t!("uninstall-body", tool = tool.name(), size = size))
        .confirm(t!("tool-remove"))
        .cancel(t!("cancel"))
        .danger()
        .confirmed();
    if confirmed {
        if let Some(engine) = &app.engine {
            engine.uninstall(&layer, &app.settings);
            if let Some(row) = app.tools.iter_mut().find(|r| r.layer == layer) {
                row.removing = true;
            }
        }
        app.uninstall_ask = None;
        ui.close_dialog("uninstall-ask");
    } else if !ui.is_dialog_open("uninstall-ask") {
        app.uninstall_ask = None;
    }
}

/// The local language model's engine, shown inside its tool row: one row holds the status, the
/// engine choice and Install. Changing the engine re-checks whether that engine is ready.
fn llm_engine_select(app: &mut Confide, ui: &mut Ui<'_>) {
    let options: Vec<(LlmEngine, String)> = LlmEngine::available()
        .iter()
        .map(|e| {
            let label = match e {
                LlmEngine::Llamacpp => t!("llm-llamacpp").to_string(),
                LlmEngine::Ollama => t!("llm-ollama").to_string(),
                LlmEngine::Applefm => t!("llm-applefm").to_string(),
            };
            (*e, label)
        })
        .collect();
    let mut current = app.settings.llm_engine;
    if ui.select(&mut current, &options).w(220.0).changed() {
        app.settings.llm_engine = current;
        app.save_settings();
        app.request_status();
    }
}

/// A plain-text export of the list: one `always`/`never` row per entry, tab-separated.
pub fn export_text(list: &crate::store::List) -> String {
    let mut out = String::new();
    out.push_str("# Always hide and Never hide\n");
    for entry in &list.entries {
        let side = if entry.always { "always" } else { "never" };
        out.push_str(&format!("{side}\t{}\t{}\n", entry.text, entry.replacement));
    }
    out
}

/// The Wipe approval dialog, declared each frame.
fn wipe_dialog(app: &mut Confide, ui: &mut Ui<'_>) {
    let confirmed = ui
        .alert_dialog("wipe-list", t!("wipe-title"))
        .description(t!("wipe-body"))
        .confirm(t!("wipe"))
        .cancel(t!("cancel"))
        .danger()
        .confirmed();
    if confirmed {
        app.wipe_list();
    }
}
