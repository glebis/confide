//! Pending and interrupted checks have their own screens. Neither builds a
//! document pane or an export action, even when partial spans have arrived.
use super::{scan_progress, theme, Confide, Coverage, Screen};
use cpui::{t, Align, Color, Rect, Ui};
use std::f32::consts::TAU;

/// A sun above moving strokes of ink. The animation never samples the document,
/// and its loop is independent of the determinate step counter.
fn horizon(ui: &mut Ui<'_>) {
    let theme = ui.theme();
    let phase = if theme.motion > 0. {
        ui.request_repaint();
        (ui.elapsed().as_secs_f32() % 6.) / 6. * TAU
    } else {
        0.
    };
    ui.canvas(344., 158.).paint(|p| {
        let ink = theme::ink(&theme);
        let sun = Color::hex(theme::ROSE);
        let cx = 172. + 24. * phase.sin();
        let cy = 59. - 13. * phase.cos();
        p.rounded(Rect::new(cx - 39., cy - 39., 78., 78.), 39., sun);
        // Paper cuts in the disc follow the tilting horizon.
        p.rect(Rect::new(0., 83., 344., 75.), theme.background);
        for i in 0..3 {
            let f = i as f32;
            let x = cx + 28. * (phase + f).sin();
            theme::stroke(
                p,
                Rect::new(x - 50., 65. + 6. * f, 93., 1. + f),
                theme.background,
                i,
                2.,
            );
        }
        for (i, (y, w, h)) in [
            (84., 270., 5.),
            (95., 195., 9.),
            (113., 132., 6.),
            (126., 79., 4.),
            (138., 37., 2.),
        ]
        .into_iter()
        .enumerate()
        {
            let f = i as f32;
            let swell = (2. * phase - 0.9 * f).sin();
            let x = 172. + (phase + f * 1.6).cos() * (12. + 5. * f);
            let width = w * (1. + 0.12 * swell);
            theme::stroke(
                p,
                Rect::new(x - width / 2., y + 2. * swell, width, h),
                ink,
                8 + i,
                3. + swell,
            );
        }
    });
}

pub(super) fn waiting(app: &mut Confide, ui: &mut Ui<'_>) {
    let file = app.converting.is_some();
    let progress = if file { None } else { scan_progress(&app.scan) };
    let active = app.scan.steps.iter().find(|s| s.status == "running");
    let status = if file {
        t!("reading-file").to_string()
    } else if let Some(step) = active {
        let key = match step.step.as_str() {
            "regex" => "checking-patterns",
            "gliner" => "checking-gliner",
            "natasha" => "checking-natasha",
            "llm" => "checking-model",
            _ => "checking-tool",
        };
        if key == "checking-tool" {
            t!("checking-tool", tool = app.step_name(&step.step)).to_string()
        } else {
            t!(key).to_string()
        }
    } else if progress.is_some_and(|(n, total)| n == total) {
        t!("checking-finish").to_string()
    } else {
        t!("checking-start").to_string()
    };
    ui.column()
        .fill()
        .items_center()
        .justify_center()
        .gap(14.)
        .children(|ui| {
            horizon(ui);
            ui.text(t!("checking")).font_bold().text_size(26.);
            ui.text(&status).w(510.).text_align(Align::Center).muted();
            if let Some((n, total)) = progress {
                ui.column().w(310.).gap(8.).items_center().children(|ui| {
                    ui.progress(n as f64 / total as f64).w_fill();
                    ui.text(t!("steps-count", n = n, total = total))
                        .muted()
                        .text_sm();
                });
            }
            if ui.button(t!("cancel-scan")).ghost().clicked() {
                if file {
                    app.converting = None;
                } else {
                    app.scan.id = None;
                    app.scan.running = false;
                    app.scan.finished = false;
                    app.scan.cancelled = true;
                    app.scan_done = true;
                    app.unchecked_ack = false;
                }
            }
        });
}

/// A failed layer needs a decision. Show actual reasons without exposing raw
/// engine errors or assuming a failed tool is missing.
pub(super) fn recover(app: &mut Confide, ui: &mut Ui<'_>) -> bool {
    let partial = matches!(app.coverage(), Coverage::Partial(_));
    let title = if app.scan.cancelled {
        t!("check-cancelled")
    } else if partial {
        t!("checks-incomplete")
    } else {
        t!("checks-none-title")
    };
    let body = if partial {
        t!("partial-explain")
    } else if app.engine_error.is_some() {
        t!("engine-error")
    } else {
        t!("checks-unfinished")
    };
    let busy = app.tools.iter().any(|r| r.installing || r.removing);
    let mut clear = false;
    let mut use_found = None;
    let mut install = None;
    ui.column()
        .fill()
        .items_center()
        .justify_center()
        .children(|ui| {
            ui.column().w(576.).gap(16.).children(|ui| {
                ui.text(title).font_bold().text_size(27.).w_fill();
                ui.text(body).w_fill().muted();
                if !app.scan.skipped.is_empty() {
                    let (bg, fg) = if partial {
                        theme::warning(&ui.theme())
                    } else {
                        theme::danger(&ui.theme())
                    };
                    ui.scroll().w_fill().max_h(236.).children(|ui| {
                        ui.column().w_fill().bg(bg).p(14.).gap(10.).children(|ui| {
                            for (layer, reason) in &app.scan.skipped {
                                let name = app.step_name(layer);
                                let row = app.tools.iter().find(|r| r.layer == layer);
                                let missing = reason == "not installed";
                                let explanation = match reason.as_str() {
                                    "unreadable" => t!("list-load-error"),
                                    "installed" => t!("installed-retry"),
                                    "not installed" => t!("tool-missing"),
                                    "language model did not answer" => t!("step-no-response"),
                                    _ => t!("step-error"),
                                };
                                ui.row().w_fill().items_center().gap(12.).children(|ui| {
                                    ui.column().w_fill().gap(2.).children(|ui| {
                                        ui.text(name).font_semibold().text_color(fg).w_fill();
                                        ui.text(explanation).text_sm().text_color(fg).w_fill();
                                    });
                                    if let Some(row) = row.filter(|_| reason != "installed") {
                                        if row.installing {
                                            ui.spinner();
                                            ui.text(t!("installing")).text_sm().text_color(fg);
                                        } else if let Some(index) =
                                            app.offer_for(layer).filter(|_| !row.ready)
                                        {
                                            if ui
                                                .button(t!("found-use"))
                                                .outline()
                                                .small()
                                                .disabled(busy)
                                                .clicked()
                                            {
                                                use_found = Some(index);
                                            }
                                        } else if missing || !row.ready || layer == "gliner" {
                                            let label = if missing || !row.ready {
                                                t!("tool-install")
                                            } else {
                                                t!("retry-install")
                                            };
                                            if ui
                                                .button(label)
                                                .outline()
                                                .small()
                                                .disabled(busy || !app.engine_ready)
                                                .clicked()
                                            {
                                                install = Some(layer.clone());
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    });
                }
                ui.row().w_fill().items_center().gap(8.).children(|ui| {
                    if ui
                        .button(t!("retry-checks"))
                        .primary()
                        .disabled(busy)
                        .clicked()
                    {
                        app.retry();
                    }
                    if ui.button(t!("open-downloads")).outline().clicked() {
                        app.screen = Screen::Downloads;
                    }
                    ui.spacer();
                    if ui.button(t!("clear")).small().ghost().clicked() {
                        clear = true;
                    }
                });
                if ui
                    .button(if partial {
                        t!("review-partial")
                    } else {
                        t!("review-manual")
                    })
                    .link()
                    .clicked()
                {
                    app.scan.review_incomplete = true;
                }
            });
        });
    if install.is_some() {
        app.install_ask = install;
        ui.open_dialog("install-ask");
    }
    if let Some(index) = use_found {
        app.use_found(index);
    }
    clear
}
