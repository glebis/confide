//! Engine event handling and toasts.

use cpui::{t, Ui};

use crate::engine::{EngineEvent, Reply};
use crate::settings::Mode;

use super::{BenchmarkResult, Confide, Scan};

impl Confide {
    /// Empties the engine's event queue into app state.
    pub(super) fn drain_engine(&mut self) {
        let Some(engine) = &self.engine else { return };
        let events = engine.drain();
        if events.is_empty() {
            return;
        }
        for event in events {
            self.apply_event(event);
        }
    }

    pub(super) fn apply_event(&mut self, event: EngineEvent) {
        match event {
            EngineEvent::Ready { .. } => {
                self.engine_ready = true;
                self.engine_error = None;
                self.request_status();
            }
            EngineEvent::Fatal { error } => {
                self.engine_stopped();
                self.engine_error = Some(error);
            }
            EngineEvent::Exited => self.engine_stopped(),
            EngineEvent::Hello(reply) => {
                self.engine_ready = true;
                let _ = reply;
                self.request_status();
            }
            EngineEvent::Status(reply) => self.apply_status(&reply),
            EngineEvent::Convert(reply) => {
                if self.converting == Some(reply.id) {
                    self.converting = None;
                    self.apply_convert(&reply);
                }
            }
            EngineEvent::Benchmark(reply) => self.apply_benchmark(&reply),
            EngineEvent::Scan(reply) => self.apply_discovery(&reply),
            EngineEvent::DetectStart { id, lang, lang_name, layers } => {
                if self.scan.id == Some(id) {
                    self.scan.lang = lang;
                    self.scan.lang_name = lang_name;
                    self.plan_steps(&layers);
                    self.scan.layers_planned = layers;
                    self.scan.running = true;
                    self.view_result = true;
                }
            }
            EngineEvent::Spans { id, spans, done_layers } => {
                if self.scan.id == Some(id) {
                    self.engine_spans = spans;
                    self.scan.layers_done = done_layers;
                    self.view_result = true;
                }
            }
            EngineEvent::Layer { id, layer } => {
                if self.scan.id == Some(id) {
                    if let Some(step) = self.step_mut(&layer) {
                        step.status = "running".into();
                    }
                }
            }
            EngineEvent::LayerDone { id, layer, ok, seconds, found, new } => {
                if self.scan.id == Some(id) {
                    if let Some(step) = self.step_mut(&layer) {
                        step.status = if ok { "ran" } else { "skipped" }.into();
                        step.found = found;
                        step.new = new;
                        step.seconds = Some(seconds);
                    }
                    if ok && !self.scan.layers_done.contains(&layer) {
                        self.scan.layers_done.push(layer);
                    }
                }
            }
            EngineEvent::DetectDone { id, lang, layers, skipped, steps } => {
                if self.scan.id == Some(id) {
                    if !steps.is_empty() {
                        self.scan.steps = steps;
                    }
                    self.scan.running = false;
                    self.scan_done = true;
                    if !lang.is_empty() {
                        self.scan.lang = lang;
                    }
                    self.scan.layers_done = layers;
                    self.scan.skipped.extend(skipped);
                    // An absent planned layer is not evidence that the check ran.
                    for layer in &self.scan.layers_planned {
                        if !self.scan.layers_done.contains(layer)
                            && !self.scan.skipped.iter().any(|(key,_)| key == layer) {
                            self.scan.skipped.push((layer.clone(), "unfinished".into()));
                        }
                    }
                    self.scan.finished = true;
                    self.scan.id = None;
                }
            }
            EngineEvent::InstallLog { id, .. } => {
                if let Some(row) = self.tools.iter_mut().find(|r| r.installing) {
                    let _ = (id, row);
                }
            }
            EngineEvent::InstallDone { id, ok } => {
                let managed = self.pending_qwen.as_ref().is_some_and(|p| p.0 == id);
                if self.finish_qwen(id, ok) {
                    self.save_settings();
                }
                if let Some(row) = self.tools.iter_mut().find(|r| r.installing &&
                    (if managed { r.layer == "llm" } else { self.pending_qwen.is_none() || r.layer != "llm" })) {
                    row.installing = false;
                    row.ready = ok;
                    if ok {
                        for (layer, reason) in &mut self.scan.skipped {
                            if layer == row.layer { *reason = "installed".into(); }
                        }
                    }
                    row.last_error = (!ok).then(|| "install failed".to_string());
                    self.toast = Some(if ok {
                        t!("install-done", tool = row.name()).to_string()
                    } else {
                        t!("install-failed", tool = row.name()).to_string()
                    });
                }
                self.request_status();
            }
            EngineEvent::Uninstalled { layer, ok, freed, .. } => {
                if let Some(row) = self.tools.iter_mut().find(|r| r.layer == layer) {
                    row.removing = false;
                    self.toast = Some(if ok {
                        t!("uninstall-done", tool = row.name(), size = super::human_size(freed))
                            .to_string()
                    } else {
                        t!("uninstall-failed", tool = row.name()).to_string()
                    });
                }
                self.request_status();
            }
            EngineEvent::Error { id, message } => {
                if self.pending_qwen.as_ref().is_some_and(|p| p.0 == id) {
                    self.pending_qwen = None;
                    if let Some(row) = self.tools.iter_mut().find(|r| r.layer == "llm") {
                        row.installing = false;
                        row.last_error = Some(message);
                    }
                    return;
                }
                if self.converting == Some(id) {
                    self.converting = None;
                    self.convert_error = Some(message);
                } else if self.discovery.id == Some(id) {
                    self.discovery.running = false;
                    self.discovery.error = Some(message);
                } else if self.scan.id == Some(id) {
                    self.scan.running = false;
                    self.scan_done = true;
                    self.scan.id = None;
                    self.scan.skipped.push(("engine".into(), message));
                } else if let Some(row) = self.tools.iter_mut().find(|r| r.installing) {
                    row.installing = false;
                    row.last_error = Some(message);
                }
            }
        }
    }

    fn finish_qwen(&mut self, id: u64, ok: bool) -> bool {
        if !self.pending_qwen.as_ref().is_some_and(|p| p.0 == id) { return false; }
        let (_, before, folder) = self.pending_qwen.take().unwrap();
        if !ok || self.settings.qwen_size != before.qwen_size || self.settings.llm_engine != before.llm_engine
            || self.settings.ollama_model != before.ollama_model
            || self.settings.llm_model_path != before.llm_model_path {
            return false;
        }
        if let Some(path) = folder {
            self.settings.llm_engine = crate::settings::LlmEngine::Llamacpp;
            self.settings.llm_model_path = path.join(format!("Qwen3-{}B-Q4_K_M.gguf", before.qwen()))
                .to_string_lossy().into_owned();
        } else if before.llm_engine.key() == "ollama" {
            self.settings.ollama_model.clear();
        } else {
            self.settings.llm_model_path.clear();
        }
        true
    }

    fn engine_stopped(&mut self) {
        self.pending_qwen = None;
        self.engine_ready = false;
        self.engine_error = Some("engine-error".into());
        self.discovery.running = false;
        self.converting = None;
        for tool in &mut self.tools {
            tool.installing = false;
            tool.removing = false;
        }
        if self.scan.running {
            self.scan.running = false;
            self.scan.finished = false;
            self.scan.id = None;
            self.scan_done = true;
        }
    }

    fn apply_status(&mut self, reply: &Reply) {
        let value = &reply.value;
        if let Some(layers) = value.get("layers").and_then(|l| l.as_object()) {
            for row in self.tools.iter_mut() {
                if let Some(ready) = layers.get(row.layer).and_then(|v| v.as_bool()) {
                    row.ready = ready;
                }
            }
        }
        if let Some(tools) = value.get("tools").and_then(|t| t.as_object()) {
            for row in self.tools.iter_mut() {
                let Some(info) = tools.get(row.layer) else { continue };
                row.download_mb = info.get("download_mb").and_then(|v| v.as_u64()).unwrap_or(0);
                row.bytes = info.get("bytes").and_then(|v| v.as_u64());
                row.removable = info.get("removable").and_then(|v| v.as_bool()).unwrap_or(false);
            }
        }
        if let Some(presets) = value.get("presets").and_then(|p| p.as_object()) {
            let mut options = vec![("auto".to_string(), t!("language-auto").to_string())];
            for (code, info) in presets {
                let name = info.get("name").and_then(|n| n.as_str()).unwrap_or(code);
                options.push((code.clone(), name.to_string()));
            }
            self.language_presets = options;
        }
    }

    fn apply_convert(&mut self, reply: &Reply) {
        let value = &reply.value;
        if let Some(error) = value.get("error").and_then(|e| e.as_str()) {
            self.convert_error = Some(error.to_string());
            return;
        }
        if let Some(markdown) = value.get("markdown").and_then(|m| m.as_str()) {
            self.conversion_incomplete = value.get("warnings")
                .and_then(|v| v.as_array()).is_some_and(|warnings| !warnings.is_empty());
            self.file_name = self.pending_file_name.take();
            self.original = markdown.to_string();
            self.convert_error = None;
            self.engine_spans.clear();
            self.choices.clear();
            self.manual.clear();
            self.scan = Scan::default();
            self.scan_done = false;
            self.unchecked_ack = false;
            self.view_result = true;
            self.selection = 0..0;
            self.selection_at = None;
            self.selected_text.clear();
            self.mask_menu_open = false;
            // A dropped or chosen file is checked straight away, like Anonymize.
            self.begin_detect();
        }
    }

    fn apply_benchmark(&mut self, reply: &Reply) {
        let value = &reply.value;
        let mut seconds = Vec::new();
        if let Some(modes) = value.get("modes").and_then(|m| m.as_object()) {
            for (mode, info) in modes {
                // A partial benchmark only times the available layers.
                if !matches!(mode.as_str(), "fast" | "thorough" | "maximum")
                    || !matches!(info["missing"].as_array(), Some(layers) if layers.is_empty())
                {
                    continue;
                }
                if let Some(s) = info["seconds_per_page"].as_f64().filter(|s| s.is_finite() && *s >= 0.0) {
                    seconds.push((mode.clone(), s));
                }
            }
        }
        let memory_gb = value.get("memory_gb").and_then(|v| v.as_f64());
        self.benchmark = Some(BenchmarkResult { seconds_per_page: seconds, memory_gb });
        self.benchmark_running = false;
        if let Some(result) = &self.benchmark {
            if let Some((mode, _)) = result
                .seconds_per_page
                .iter()
                .filter(|(m, _)| m != "fast")
                .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            {
                self.settings.mode = Mode::from_key(mode);
            }
        }
    }

    /// Shows the toast set this frame, if any.
    pub(super) fn show_toast(&mut self, ui: &mut Ui<'_>) {
        if let Some(text) = self.toast.take() {
            ui.toast(text);
        }
    }
}

#[cfg(test)]
mod managed_install_tests {
    use super::*;
    use crate::settings::{Settings, LlmEngine};

    #[test]
    fn incomplete_benchmarks_never_recommend_or_display_a_mode_time() {
        let mut app = Confide::for_test(Settings::default());
        let original = app.settings.mode;
        app.apply_benchmark(&Reply { id: 1, value: serde_json::json!({"modes": {
            "fast": {"missing": []},
            "thorough": {"seconds_per_page": 0.3},
            "maximum": {"seconds_per_page": 0.0, "missing": ["llm"]}
        }}) });
        assert_eq!(app.settings.mode, original);
        assert!(app.benchmark.as_ref().unwrap().seconds_per_page.is_empty());
        app.apply_benchmark(&Reply { id: 2, value: serde_json::json!({"modes": {
            "fast": {"missing": [], "seconds_per_page": 0.0},
            "maximum": {"missing": [], "seconds_per_page": 1.2}
        }}) });
        assert_eq!(app.settings.mode, Mode::Maximum);
        assert_eq!(app.benchmark.as_ref().unwrap().seconds_per_page.len(), 2);
    }

    #[test]
    fn only_a_matching_success_selects_the_managed_model() {
        for route in [LlmEngine::Ollama, LlmEngine::Llamacpp] {
            let settings = Settings {
                llm_engine: route,
                ollama_model: "synthetic:local".into(),
                llm_model_path: "/synthetic/local.gguf".into(),
                ..Settings::default()
            };
            let target = crate::engine::settings_json(&settings.managed_qwen_target());
            assert!(target.get("ollama_model").is_none() && target.get("llm_model_path").is_none());
            assert_eq!(target["llm_engine"], route.key());
            let mut app = Confide::for_test(settings);
            let original = app.settings.clone();
            app.pending_qwen = Some((11, original.clone(), None));
            assert!(!app.finish_qwen(12, true));
            assert!(!app.finish_qwen(11, false));
            assert_eq!(app.settings, original);
            app.pending_qwen = Some((13, original.clone(), None));
            assert!(app.finish_qwen(13, true));
            assert_eq!(app.settings.ollama_model.is_empty(), route == LlmEngine::Ollama);
            assert_eq!(app.settings.llm_model_path.is_empty(), route == LlmEngine::Llamacpp);
            app.pending_qwen = Some((14, app.settings.clone(), Some("/Volumes/Example".into())));
            assert!(app.finish_qwen(14, true));
            assert_eq!(app.settings.llm_engine, LlmEngine::Llamacpp);
            assert_eq!(app.settings.llm_model_path, format!("/Volumes/Example/Qwen3-{}B-Q4_K_M.gguf", app.settings.qwen()));
        }
    }
}
