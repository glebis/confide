//! "Scan this computer": detection tools already installed elsewhere, found by the engine's
//! read-only `scan`. "Use this" stores the found Python or model in the settings; the engine then
//! runs that layer with it, still behind the network guard. Found installs are never changed.

use cpui::{t, Ui};
use serde_json::Value;

use crate::engine::Reply;
use crate::settings::LlmEngine;

use super::Confide;

/// One candidate install, as the engine reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub layer: String,
    /// For the language model: `llamacpp`, `ollama` or `applefm`.
    pub engine: Option<String>,
    pub found: bool,
    /// The interpreter or program path.
    pub location: Option<String>,
    pub version: Option<String>,
    pub usable: bool,
    /// Why it is missing or not usable.
    pub reason: Option<String>,
    /// The engine already runs this layer with it.
    pub in_use: bool,
    /// The settings change "Use this" applies.
    pub patch: Value,
}

impl Found {
    pub fn from_value(v: &Value) -> Found {
        let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
        let flag = |key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
        Found {
            layer: text("layer").unwrap_or_default(),
            engine: text("engine"),
            found: flag("found"),
            location: text("where"),
            version: text("version"),
            usable: flag("usable"),
            reason: text("reason"),
            in_use: flag("in_use"),
            patch: v.get("use").cloned().unwrap_or(Value::Null),
        }
    }

    /// Usable and not what the engine runs already.
    pub fn offerable(&self) -> bool {
        self.usable && !self.in_use && self.patch.is_object()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Discovery {
    pub id: Option<u64>,
    pub running: bool,
    /// Whether a scan has finished at least once.
    pub done: bool,
    pub items: Vec<Found>,
    pub error: Option<String>,
}

/// The items of a `scan` reply.
pub fn parse(value: &Value) -> Vec<Found> {
    value
        .get("scan")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(Found::from_value).collect())
        .unwrap_or_default()
}

impl Confide {
    /// Asks the engine to look for existing installs.
    pub fn scan_computer(&mut self) {
        if let Some(engine) = &self.engine {
            self.discovery.id = Some(engine.scan(&self.settings));
            self.discovery.running = true;
            self.discovery.error = None;
        }
    }

    pub(super) fn apply_discovery(&mut self, reply: &Reply) {
        self.discovery.items = parse(&reply.value);
        self.discovery.running = false;
        self.discovery.done = true;
    }

    /// The find to offer in place of Install for a layer, by index. For the language model, the
    /// engine already chosen in Settings comes first.
    pub fn offer_for(&self, layer: &str) -> Option<usize> {
        let current = self.settings.llm_engine.key();
        let candidates = || {
            self.discovery
                .items
                .iter()
                .enumerate()
                .filter(move |(_, f)| f.layer == layer && f.offerable())
        };
        candidates()
            .find(|(_, f)| f.engine.as_deref() == Some(current))
            .or_else(|| candidates().next())
            .map(|(i, _)| i)
    }

    /// Applies a find's settings change, saves it and re-checks readiness.
    pub fn use_found(&mut self, index: usize) {
        let Some(item) = self.discovery.items.get(index).cloned() else { return };
        let patch = &item.patch;
        if let Some(map) = patch.get("layer_python").and_then(Value::as_object) {
            for (layer, path) in map {
                if let Some(path) = path.as_str() {
                    self.settings.layer_python.insert(layer.clone(), path.to_string());
                }
            }
        }
        if let Some(engine) = patch.get("llm_engine").and_then(Value::as_str).and_then(LlmEngine::from_key) {
            self.settings.llm_engine = engine;
        }
        if let Some(model) = patch.get("ollama_model").and_then(Value::as_str) {
            self.settings.ollama_model = model.to_string();
        }
        if let Some(path) = patch.get("llm_model_path").and_then(Value::as_str) {
            self.settings.llm_model_path = path.to_string();
        }
        // Only one install per layer (and one language model) is in use at a time.
        for (i, other) in self.discovery.items.iter_mut().enumerate() {
            if other.layer == item.layer {
                other.in_use = i == index;
            }
        }
        self.save_settings();
        self.request_status();
        if let Some(row) = self.tools.iter().find(|r| r.layer == item.layer) {
            self.toast = Some(t!("found-used", tool = row.name()).to_string());
        }
    }

    /// The tool's display name, with the engine for the language model.
    fn found_name(&self, item: &Found) -> String {
        let base = self
            .tools
            .iter()
            .find(|r| r.layer == item.layer)
            .map(|r| r.name())
            .unwrap_or_else(|| item.layer.clone());
        match item.engine.as_deref() {
            Some("llamacpp") => format!("{base} · {}", t!("llm-llamacpp")),
            Some("ollama") => format!("{base} · {}", t!("llm-ollama")),
            Some("applefm") => format!("{base} · {}", t!("llm-applefm")),
            _ => base,
        }
    }
}

/// The scan button and its results. `compact` lists only finds that can be used (first run).
pub fn results(app: &mut Confide, ui: &mut Ui<'_>, compact: bool) {
    let mut use_index = None;
    ui.row().w_fill().items_center().gap(10.0).children(|ui| {
        ui.column().gap(1.0).w(cpui::Sizing::FILL).children(|ui| {
            ui.text(t!("scan-title")).font_semibold();
            ui.text(t!("scan-note")).muted().text_sm().w_fill();
        });
        if app.discovery.running {
            ui.spinner();
            ui.text(t!("scan-running")).muted().text_sm();
        } else if ui.button(t!("scan-button")).outline().small().clicked() {
            app.scan_computer();
        }
    });
    if let Some(error) = &app.discovery.error {
        ui.text(t!("scan-failed", error = error.clone())).muted().text_sm();
    }
    if !app.discovery.done {
        return;
    }
    let items = app.discovery.items.clone();
    let shown: Vec<(usize, &Found)> = items
        .iter()
        .enumerate()
        .filter(|(_, f)| if compact { f.offerable() || f.in_use } else { f.found || f.usable })
        .collect();
    if shown.is_empty() {
        ui.text(t!("scan-nothing")).muted().text_sm();
    }
    for (index, item) in shown {
        ui.key(("found", index), |ui| {
            ui.row().w_fill().items_center().gap(10.0).children(|ui| {
                ui.column().gap(1.0).w(cpui::Sizing::FILL).children(|ui| {
                    ui.text(app.found_name(item)).text_size(14.0);
                    let mut detail = item.location.clone().unwrap_or_default();
                    if let Some(version) = &item.version {
                        detail = format!("{detail} · {version}");
                    }
                    if !item.usable {
                        if let Some(reason) = &item.reason {
                            detail = format!("{detail} — {}", crate::i18n::discovery_reason(reason));
                        }
                    }
                    ui.text(detail.trim_start_matches(" · ").to_string()).muted().text_sm().w_fill();
                });
                if item.in_use {
                    ui.badge(t!("found-in-use")).success();
                } else if item.offerable() && ui.button(t!("found-use")).outline().small().clicked() {
                    use_index = Some(index);
                }
            });
        });
    }
    if let Some(index) = use_index {
        app.use_found(index);
    }
}
