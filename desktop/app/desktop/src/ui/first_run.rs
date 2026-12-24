//! First run: "Set up CONFIDE", a three-step stepper over the agreement, languages, and the
//! speed check.
//!
//! The agreement text and its hash are unchanged: accepting it stores the hash, and a wording
//! change re-shows this screen.

use cpui::{t, Style, Ui};

use crate::settings::Mode;

use super::{BenchmarkResult, Confide, FirstRunStep};

pub fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    let theme_now = ui.theme();
    let bar = ui.title_bar_insets();
    if bar.height > 0.0 {
        ui.row().w_fill().h(bar.height).drag_window().children(|_| {});
    }
    ui.scroll().fill().w_fill().children(|ui| {
        ui.column()
            .w_fill()
            .items_center()
            .px(24.0).py(18.0)
            .children(|ui| {
                ui.column()
                    .w(cpui::Sizing::Fixed(680.0))
                    .gap(16.0)
                    .children(|ui| {
                        ui.text(t!("setup-title")).font_semibold().text_size(26.0);
                        super::settings_screen::interface_controls(app, ui);
                        stepper(app, ui);

                        ui.container(
                            Style::column()
                                .w_fill()
                                .gap(14.0)
                                .p(20.0)
                                .bg(theme_now.surface)
                                .rounded(theme_now.radius_lg)
                                .border(1.0, theme_now.border),
                        )
                        .children(|ui| match app.first_run_step {
                            FirstRunStep::Agreement => agreement(app, ui),
                            FirstRunStep::Languages => languages(app, ui),
                            FirstRunStep::Speed => speed(app, ui),
                        });
                    });
            });
    });
}

/// "1 · Before you start / 2 · Languages / 3 · Check this computer", with the current one lit.
fn stepper(app: &Confide, ui: &mut Ui<'_>) {
    let theme_now = ui.theme();
    let steps = [
        (FirstRunStep::Agreement, t!("step-before").to_string()),
        (FirstRunStep::Languages, t!("step-languages").to_string()),
        (FirstRunStep::Speed, t!("step-check").to_string()),
    ];
    ui.row().w_fill().items_center().gap(8.0).children(|ui| {
        for (index, (step, label)) in steps.iter().enumerate() {
            let current = *step == app.first_run_step;
            let done = index < step_index(app.first_run_step);
            let (bg, ink) = if current || done {
                (theme_now.accent, theme_now.accent_foreground)
            } else {
                (theme_now.muted, theme_now.muted_foreground)
            };
            ui.container(
                Style::row()
                    .items_center()
                    .gap(6.0)
                    .px(10.0)
                    .py(4.0)
                    .rounded(100.0)
                    .bg(bg),
            )
            .children(|ui| {
                ui.text(format!("{}", index + 1))
                    .font_semibold()
                    .text_size(12.0)
                    .text_color(ink);
                ui.text("·").text_size(12.0).text_color(ink);
                ui.text(label.clone()).text_size(13.0).text_color(ink);
            });
            if index + 1 < steps.len() {
                ui.text("—").text_color(theme_now.muted_foreground);
            }
        }
    });
}

fn step_index(step: FirstRunStep) -> usize {
    match step {
        FirstRunStep::Agreement => 0,
        FirstRunStep::Languages => 1,
        FirstRunStep::Speed => 2,
    }
}

fn agreement(app: &mut Confide, ui: &mut Ui<'_>) {
    let theme_now = ui.theme();
    let height = (ui.window_size().1 - ui.title_bar_insets().height - 370.0).clamp(150.0, 240.0);
    ui.column().gap(10.0).w_fill().children(|ui| {
        ui.text(t!("agreement-title")).font_semibold().text_size(16.0);
        ui.container(
            Style::column()
                .w_fill()
                .p(14.0)
                .bg(theme_now.muted)
                .rounded(theme_now.radius)
                .max_h(260.0),
        )
        .children(|ui| {
            ui.scroll().max_h(height).children(|ui| {
                ui.text(crate::i18n::agreement_text()).w_fill();
            });
        });
        ui.checkbox(&mut app.agreement_accepted, t!("agreement-checkbox"));
        ui.row().justify_end().children(|ui| {
            if ui
                .button(t!("agree-and-continue"))
                .primary()
                .disabled(!app.agreement_accepted)
                .clicked()
            {
                app.first_run_step = FirstRunStep::Languages;
            }
        });
    });
}

fn languages(app: &mut Confide, ui: &mut Ui<'_>) {
    ui.column().gap(10.0).w_fill().children(|ui| {
        ui.text(t!("languages-title")).font_semibold().text_size(16.0);
        // Row-major order matches the menu and keyboard traversal.
        let presets = app.preset_labels();
        let mut selected = app.settings.language.clone();
        for pair in presets.chunks(2) {
            ui.row().w_fill().gap(10.0).children(|ui| {
                for (code, name) in pair {
                    ui.column().w_fill().py(5.0).children(|ui| {
                        ui.radio(&mut selected, code.clone(), name);
                    });
                }
            });
        }
        if selected != app.settings.language {
            app.set_text_language(selected);
        }
        ui.row().justify_end().children(|ui| {
            if ui.button(t!("continue")).primary().clicked() {
                app.first_run_step = FirstRunStep::Speed;
                // The speed check needs the engine, which first run has not started yet.
                app.start_engine();
                if let Some(engine) = &app.engine {
                    engine.benchmark(&app.settings, &app.settings.language);
                    app.benchmark_running = true;
                }
                // Look for tools already on this computer while the speed check runs.
                app.scan_computer();
            }
        });
    });
}

fn speed(app: &mut Confide, ui: &mut Ui<'_>) {
    ui.column().gap(12.0).w_fill().children(|ui| {
        ui.text(t!("speed-title")).font_semibold().text_size(16.0);
        ui.text(t!("speed-body")).muted().text_size(13.0).w_fill();
        if app.benchmark_running {
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.spinner();
                ui.text(t!("speed-running")).muted();
            });
        } else if let Some(result) = app.benchmark.clone() {
            mode_cards(app, ui, &result);
        } else {
            ui.text(t!("benchmark-failed")).muted();
            if ui.button(t!("run-speed-check")).clicked() {
                if let Some(engine) = &app.engine {
                    engine.benchmark(&app.settings, &app.settings.language);
                    app.benchmark_running = true;
                }
            }
            mode_cards(app, ui, &BenchmarkResult::default());
        }
        ui.separator();
        super::discovery::results(app, ui, true);
        ui.row().justify_end().children(|ui| {
            if ui.button(t!("continue")).primary().clicked() {
                app.finish_first_run();
            }
        });
    });
}

/// The three modes as cards with their size and time estimate.
fn mode_cards(app: &mut Confide, ui: &mut Ui<'_>, result: &BenchmarkResult) {
    let theme_now = ui.theme();
    let modes = [Mode::Fast, Mode::Thorough, Mode::Maximum];
    ui.row().w_fill().gap(10.0).children(|ui| {
        for mode in modes {
            let selected = app.settings.mode == mode;
            let key = mode.key();
            let seconds = result
                .seconds_per_page
                .iter()
                .find(|(m, _)| m == key)
                .map(|(_, s)| *s);
            let estimate = seconds
                .map(|s| if s < 1.0 {
                    format!("< 1 {}", t!("seconds"))
                } else {
                    format!("{} {:.0} {}", t!("mode-about"), s.round(), t!("seconds"))
                })
                .unwrap_or_else(|| t!("mode-estimate-pending").to_string());
            let size = match mode {
                Mode::Fast => t!("mode-size-fast").to_string(),
                Mode::Thorough => t!("mode-size-thorough").to_string(),
                Mode::Maximum => t!("mode-size-maximum").to_string(),
            };
            let (_, response) = ui
                .container(
                    Style::column()
                        .w(cpui::Sizing::Grow(1.0))
                        .gap(3.0)
                        .p(12.0)
                        .rounded(theme_now.radius)
                        .bg(if selected { theme_now.accent.alpha(0.08) } else { theme_now.surface })
                        .border(1.0, if selected { theme_now.accent } else { theme_now.border }),
                )
                .children_with_response(|ui| {
                    ui.text(mode_name(mode)).font_semibold();
                    ui.text(mode_note(mode)).muted().text_size(12.0).w_fill();
                    ui.text(size).text_size(12.0).w_fill();
                    ui.text(estimate).text_size(12.0).muted().w_fill();
                });
            if response.clicked() {
                app.set_mode(mode);
            }
        }
    });
}

fn mode_name(mode: Mode) -> String {
    match mode {
        Mode::Fast => t!("mode-fast").to_string(),
        Mode::Thorough => t!("mode-thorough").to_string(),
        Mode::Maximum => t!("mode-maximum").to_string(),
    }
}

fn mode_note(mode: Mode) -> String {
    match mode {
        Mode::Fast => t!("mode-fast-note").to_string(),
        Mode::Thorough => t!("mode-thorough-note").to_string(),
        Mode::Maximum => t!("mode-maximum-note").to_string(),
    }
}
