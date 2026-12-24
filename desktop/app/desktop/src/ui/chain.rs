//! The processing chain under the result: every step that looked at the text, in order, with
//! what each one added. A step can be clicked to show only its finds; a skipped one leads to
//! Settings. Only step names, types and counts are used here: never the words.

use cpui::{t, IconName, Ui};

use crate::engine::Step;

use super::{plural_label, Confide};

impl Confide {
    /// The display name of a step.
    pub fn step_name(&self, step: &str) -> String {
        match step {
            "list" => t!("step-list").to_string(),
            "repeat" => t!("step-repeat").to_string(),
            "engine" => t!("step-engine").to_string(),
            "manual" => t!("step-manual").to_string(),
            layer => self
                .tools
                .iter()
                .find(|r| r.layer == layer)
                .map(|r| r.name())
                .unwrap_or_else(|| layer.to_string()),
        }
    }

    /// The steps that found something at `start..end` of the original, in chain order. Manual
    /// masks count as the user's own step.
    pub fn sources_at(&self, start: usize, end: usize) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut add = |s: &str| {
            if !s.is_empty() && !out.iter().any(|o| o == s) {
                out.push(s.to_string());
            }
        };
        for span in &self.engine_spans {
            if span.start < end && start < span.end {
                for source in span.layer.split('+') {
                    add(source);
                }
            }
        }
        if self.manual.iter().any(|m| m.start < end && start < m.end) {
            add("manual");
        }
        let order: Vec<&str> = self.scan.steps.iter().map(|s| s.step.as_str()).collect();
        out.sort_by_key(|s| order.iter().position(|o| o == s).unwrap_or(usize::MAX));
        out
    }

    /// Whether the span at `start..end` was found by the step being shown on its own.
    pub fn in_step_filter(&self, start: usize, end: usize) -> bool {
        match &self.step_filter {
            Some(step) => self.sources_at(start, end).iter().any(|s| s == step),
            None => true,
        }
    }

    /// Clicking a step: show only its finds, or clear that.
    pub fn toggle_step_filter(&mut self, step: &str) {
        if self.step_filter.as_deref() == Some(step) {
            self.step_filter = None;
        } else {
            self.step_filter = Some(step.to_string());
        }
    }

    /// The steps before the engine reports: the planned layers, waiting.
    pub(super) fn plan_steps(&mut self, layers: &[String]) {
        self.scan.steps = layers
            .iter()
            .map(|layer| Step {
                step: layer.clone(),
                status: "waiting".into(),
                ..Step::default()
            })
            .collect();
    }

    pub(super) fn step_mut(&mut self, layer: &str) -> Option<&mut Step> {
        self.scan.steps.iter_mut().find(|s| s.step == layer)
    }
}

/// "3 found: 1 phone number · 1 email address · 1 date · 0.1 s", or why it did not run.
pub fn step_detail(step: &Step) -> String {
    match step.status.as_str() {
        "skipped" | "failed" => match step.reason.as_deref() {
            Some("not installed") => t!("tool-missing").to_string(),
            Some("language model did not answer") => t!("step-no-response").to_string(),
            Some("only local Ollama models are allowed") => t!("step-local-ollama").to_string(),
            Some(_) => t!("step-error").to_string(),
            None => t!("step-did-not-run").to_string(),
        },
        "waiting" => t!("step-waiting").to_string(),
        "running" => t!("checking").to_string(),
        _ => {
            let kinds: Vec<String> = step
                .found
                .iter()
                .map(|(kind, n)| {
                    format!(
                        "{n} {}",
                        plural_label(crate::mask::canonical_kind(kind), *n)
                    )
                })
                .collect();
            let mut out = if kinds.is_empty() {
                t!("step-nothing").to_string()
            } else {
                t!(
                    "step-found",
                    n = step.total(),
                    kinds = kinds.join(" · "),
                    new = step.new
                )
                .to_string()
            };
            if let Some(seconds) = step.seconds {
                out.push_str(&format!(" · {} {}", crate::i18n::decimal(seconds), t!("seconds")));
            }
            out
        }
    }
}

/// The button text of a step: its name and what it added.
pub fn step_label(name: &str, step: &Step) -> String {
    match step.status.as_str() {
        "ran" if step.total() > 0 && step.new == 0 => format!("{name} · {}", t!("step-zero-new")),
        "ran" => format!("{name} · {}", step.new),
        "skipped" | "failed" => format!("{name} · {}", t!("step-not-run")),
        _ => name.to_string(),
    }
}

/// The chain as a wrapping row of small buttons joined by chevrons.
pub fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    let steps = app.scan.steps.clone();
    if steps.is_empty() {
        return;
    }
    let mut clicked: Option<Step> = None;
    ui.flow().w_fill().gap(4.0).children(|ui| {
        for (i, step) in steps.iter().enumerate() {
            ui.key(("step", i), |ui| {
                if i > 0 {
                    let muted = ui.theme().muted_foreground;
                    ui.icon(IconName::ChevronRight).size(12.0).text_color(muted);
                }
                let name = app.step_name(&step.step);
                let label = step_label(&name, step);
                let detail = step_detail(step);
                let active = app.step_filter.as_deref() == Some(step.step.as_str());
                let icon = match step.status.as_str() {
                    "ran" => IconName::Check,
                    "skipped" | "failed" => IconName::Warning,
                    _ => IconName::Circle,
                };
                let button = ui
                    .button(label)
                    .small()
                    .icon(icon)
                    .loading(step.status == "running")
                    .tooltip(format!("{name}: {detail}"));
                let button = if active {
                    button.primary()
                } else {
                    button.ghost()
                };
                if button.clicked() {
                    clicked = Some(step.clone());
                }
            });
        }
    });
    if let Some(step) = clicked {
        match step.status.as_str() {
            "skipped" | "failed" => app.screen = super::Screen::Downloads,
            "ran" if step.total() > 0 => app.toggle_step_filter(&step.step),
            _ => {}
        }
    }
}
