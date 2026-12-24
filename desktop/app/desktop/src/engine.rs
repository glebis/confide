//! The engine client: a background thread that talks JSON lines to `engine.py serve`.
//!
//! Requests are written to the child's stdin; replies are read off a thread, collected in a
//! queue, and a [`cpui::Waker`] is asked to redraw. The UI never blocks on the engine and never
//! stores the user's text in logs: events carry offsets and error class names only.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpui::Waker;
use serde_json::{json, Value};

use crate::mask::Span;

/// A message from the engine.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    Ready { version: String },
    Fatal { error: String },
    Hello(Reply),
    Status(Reply),
    Convert(Reply),
    Benchmark(Reply),
    /// The reply to `scan`: tools already on this computer.
    Scan(Reply),
    /// A detect started: which language and layers will run.
    DetectStart { id: u64, lang: String, lang_name: String, layers: Vec<String> },
    /// Cumulative spans after one layer finished.
    Spans { id: u64, spans: Vec<Span>, done_layers: Vec<String> },
    Layer { id: u64, layer: String },
    LayerDone { id: u64, layer: String, seconds: f64, ok: bool, found: Vec<(String, usize)>, new: usize },
    DetectDone { id: u64, lang: String, layers: Vec<String>, skipped: Vec<(String, String)>, steps: Vec<Step> },
    InstallLog { id: u64, line: String },
    InstallDone { id: u64, ok: bool },
    /// The reply to `uninstall`: whether the app's own files for a layer are gone, and the bytes freed.
    Uninstalled { id: u64, layer: String, ok: bool, freed: u64 },
    /// A top-level error for a request.
    Error { id: u64, message: String },
    /// The child's stdout closed.
    Exited,
}

/// One link of the processing chain: a check, the user's list, or repeats. Types and counts
/// only; the words never travel in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    /// `list`, a layer key such as `regex`, or `repeat`.
    pub step: String,
    /// `ran`, `skipped`, `failed`, or in the app while a check runs, `waiting` or `running`.
    pub status: String,
    /// What it found, by type.
    pub found: Vec<(String, usize)>,
    /// How many of its finds no earlier step had.
    pub new: usize,
    pub seconds: Option<f64>,
    pub reason: Option<String>,
}

impl Step {
    pub fn from_value(v: &Value) -> Step {
        Step {
            step: string_field(v, "step"),
            status: string_field(v, "status"),
            found: counts(v.get("found")),
            new: v.get("new").and_then(Value::as_u64).unwrap_or(0) as usize,
            seconds: v.get("seconds").and_then(Value::as_f64),
            reason: v.get("reason").and_then(Value::as_str).map(str::to_string),
        }
    }

    pub fn total(&self) -> usize {
        self.found.iter().map(|(_, n)| n).sum()
    }
}

fn counts(value: Option<&Value>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = value
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0) as usize)).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

/// A generic reply: the raw object for a request that is not streamed.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub value: Value,
}

/// Parses one JSON line into an event, or `None` for a line that is not for us.
pub fn parse_line(line: &str) -> Option<EngineEvent> {
    let value: Value = serde_json::from_str(line).ok()?;
    parse_value(value)
}

fn id_of(value: &Value) -> Option<u64> {
    value.get("id").and_then(Value::as_u64)
}

/// The event kind of a raw message.
pub fn parse_value(value: Value) -> Option<EngineEvent> {
    let event = value.get("event").and_then(Value::as_str);
    match event {
        Some("ready") => Some(EngineEvent::Ready {
            version: value.get("version").and_then(Value::as_str).unwrap_or_default().to_string(),
        }),
        Some("fatal") => Some(EngineEvent::Fatal {
            error: value.get("error").and_then(Value::as_str).unwrap_or_default().to_string(),
        }),
        Some("start") => {
            let id = id_of(&value)?;
            Some(EngineEvent::DetectStart {
                id,
                lang: string_field(&value, "lang"),
                lang_name: string_field(&value, "lang_name"),
                layers: string_list(&value, "layers"),
            })
        }
        Some("spans") => {
            let id = id_of(&value)?;
            Some(EngineEvent::Spans {
                id,
                spans: parse_spans(&value),
                done_layers: string_list(&value, "done_layers"),
            })
        }
        Some("layer") => {
            let id = id_of(&value)?;
            Some(EngineEvent::Layer { id, layer: string_field(&value, "layer") })
        }
        Some("layer_done") => {
            let id = id_of(&value)?;
            Some(EngineEvent::LayerDone {
                id,
                layer: string_field(&value, "layer"),
                seconds: value.get("seconds").and_then(Value::as_f64).unwrap_or(0.0),
                ok: value.get("ok").and_then(Value::as_bool).unwrap_or(false),
                found: counts(value.get("found")),
                new: value.get("new").and_then(Value::as_u64).unwrap_or(0) as usize,
            })
        }
        Some("log") => {
            let id = id_of(&value)?;
            Some(EngineEvent::InstallLog { id, line: string_field(&value, "line") })
        }
        Some("done") => {
            let id = id_of(&value)?;
            if let Some(error) = value.get("error").and_then(Value::as_str) {
                return Some(EngineEvent::Error { id, message: error.to_string() });
            }
            if value.get("removed").is_some() {
                return Some(EngineEvent::Uninstalled {
                    id,
                    layer: string_field(&value, "removed"),
                    ok: value.get("ok").and_then(Value::as_bool).unwrap_or(false),
                    freed: value.get("freed").and_then(Value::as_u64).unwrap_or(0),
                });
            }
            if value.get("ok").is_some() {
                return Some(EngineEvent::InstallDone {
                    id,
                    ok: value.get("ok").and_then(Value::as_bool).unwrap_or(false),
                });
            }
            if value.get("skipped").is_some() || value.get("layers").is_some() {
                let skipped = value
                    .get("skipped")
                    .and_then(Value::as_object)
                    .map(|m| {
                        m.iter()
                            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                return Some(EngineEvent::DetectDone {
                    id,
                    lang: string_field(&value, "lang"),
                    layers: string_list(&value, "layers"),
                    skipped,
                    steps: value
                        .get("steps")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().map(Step::from_value).collect())
                        .unwrap_or_default(),
                });
            }
            Some(EngineEvent::InstallDone { id, ok: true })
        }
        _ => {
            let id = id_of(&value)?;
            if let Some(error) = value.get("error").and_then(Value::as_str) {
                return Some(EngineEvent::Error { id, message: error.to_string() });
            }
            let reply = Reply { id, value };
            if reply.value.get("scan").is_some() {
                Some(EngineEvent::Scan(reply))
            } else if reply.value.get("layers").is_some() && reply.value.get("presets").is_some() {
                Some(EngineEvent::Status(reply))
            } else if reply.value.get("markdown").is_some() {
                Some(EngineEvent::Convert(reply))
            } else if reply.value.get("modes").is_some() {
                Some(EngineEvent::Benchmark(reply))
            } else {
                Some(EngineEvent::Hello(reply))
            }
        }
    }
}

fn string_field(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn string_list(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

/// Parses the engine's `[[start, end, TYPE, layer], …]` list.
pub fn parse_spans(value: &Value) -> Vec<Span> {
    let Some(list) = value.get("spans").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let Some(arr) = item.as_array() else { continue };
        if arr.len() < 3 {
            continue;
        }
        let (Some(start), Some(end)) = (arr[0].as_u64(), arr[1].as_u64()) else { continue };
        let kind = arr[2].as_str().unwrap_or("OTHER");
        let layer = arr.get(3).and_then(Value::as_str).unwrap_or("engine");
        if start < end {
            out.push(Span {
                start: start as usize,
                end: end as usize,
                kind: crate::mask::canonical_kind(kind).to_string(),
                layer: layer.to_string(),
                replacement: arr.get(4).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_owned),
            });
        }
    }
    out
}

/// Where the engine and its interpreter live.
#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub python: String,
    pub script: PathBuf,
    pub netguard: PathBuf,
    pub data_dir: Option<PathBuf>,
}

impl EngineConfig {
    /// Finds `app/backend/engine.py` by walking up from the working directory and the executable.
    pub fn discover() -> EngineConfig {
        #[cfg(target_os = "macos")]
        if let Ok(exe) = std::env::current_exe() {
            if let Some(contents) = exe.parent().and_then(|d| d.parent())
                .filter(|d| d.ends_with("Contents") && exe.ends_with("MacOS/confide"))
            {
                let backend = contents.join("Resources/app/backend");
                let python = contents.join("Resources/python/bin/python3.11");
                return EngineConfig {
                    python: python.to_string_lossy().into_owned(),
                    script: backend.join("engine.py"),
                    netguard: backend.join("netguard"),
                    data_dir: None,
                };
            }
        }
        let script = std::env::var_os("CONFIDE_ENGINE")
            .map(PathBuf::from)
            .or_else(find_script)
            .unwrap_or_else(|| PathBuf::from("app/backend/engine.py"));
        let netguard = script.parent().map(|p| p.join("netguard")).unwrap_or_else(|| PathBuf::from("app/backend/netguard"));
        let python = std::env::var("CONFIDE_PYTHON").unwrap_or_else(|_| default_python());
        EngineConfig { python, script, netguard, data_dir: None }
    }
}

fn default_python() -> String {
    if cfg!(windows) {
        "python".into()
    } else {
        "python3".into()
    }
}

fn find_script() -> Option<PathBuf> {
    let rel = PathBuf::from("app/backend/engine.py");
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        // Inside a macOS bundle the engine ships at Contents/Resources/app/backend.
        if let Some(bundled) = exe
            .parent()
            .and_then(|macos| macos.parent())
            .map(|contents| contents.join("Resources/app/backend/engine.py"))
            .filter(|p| p.is_file())
        {
            return Some(bundled);
        }
        let mut dir = exe.parent().map(PathBuf::from);
        while let Some(d) = dir {
            roots.push(d.clone());
            dir = d.parent().map(PathBuf::from);
        }
    }
    for root in roots {
        let candidate = root.join(&rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Shared state between the UI and the reader thread.
struct Shared {
    events: Mutex<Vec<EngineEvent>>,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn push(&self, event: EngineEvent) {
        if let Ok(mut events) = self.events.lock() {
            events.push(event);
        }
        if let Some(waker) = self.waker.lock().ok().and_then(|w| w.clone()) {
            waker.wake();
        }
    }
}

/// A handle to the running engine. Dropping it closes the engine.
pub struct Engine {
    stdin: Mutex<Option<ChildStdin>>,
    shared: Arc<Shared>,
    next_id: AtomicU64,
    child: Mutex<Option<Child>>,
    start_error: Mutex<Option<String>>,
}

impl Engine {
    /// Starts `python engine.py serve` with the network guard, on a background thread.
    pub fn start(config: &EngineConfig) -> Engine {
        let engine = Engine {
            stdin: Mutex::new(None),
            shared: Arc::new(Shared { events: Mutex::new(Vec::new()), waker: Mutex::new(None) }),
            next_id: AtomicU64::new(1),
            child: Mutex::new(None),
            start_error: Mutex::new(None),
        };
        match spawn_engine(config) {
            Ok(mut child) => {
                let stdout = child.stdout.take();
                let stdin = child.stdin.take();
                if let Some(stdin) = stdin {
                    *engine.stdin.lock().unwrap() = Some(stdin);
                }
                *engine.child.lock().unwrap() = Some(child);
                if let Some(stdout) = stdout {
                    let shared = engine.shared.clone();
                    std::thread::Builder::new()
                        .name("confide-engine-reader".into())
                        .spawn(move || read_loop(stdout, shared))
                        .ok();
                }
            }
            Err(error) => {
                *engine.start_error.lock().unwrap() = Some(error.clone());
                engine.shared.push(EngineEvent::Fatal { error });
            }
        }
        engine
    }

    /// Installs the UI waker once the first frame has one.
    pub fn set_waker(&self, waker: Waker) {
        if let Ok(mut slot) = self.shared.waker.lock() {
            *slot = Some(waker);
        }
    }

    /// Takes every pending event.
    pub fn drain(&self) -> Vec<EngineEvent> {
        self.shared.events.lock().map(|mut e| std::mem::take(&mut *e)).unwrap_or_default()
    }

    /// The reason the engine failed to start, if it did.
    pub fn start_error(&self) -> Option<String> {
        self.start_error.lock().ok().and_then(|e| e.clone())
    }

    /// Sends a request object and returns its id.
    pub fn send(&self, mut request: Value) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if let Some(obj) = request.as_object_mut() {
            obj.insert("id".into(), json!(id));
        }
        let line = format!("{request}\n");
        let written = self.stdin.lock().ok().is_some_and(|mut slot| {
            slot.as_mut().is_some_and(|stdin| {
                stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_ok()
            })
        });
        if !written { self.shared.push(EngineEvent::Exited); }
        id
    }

    #[allow(dead_code)]
    pub fn hello(&self) -> u64 {
        self.send(json!({ "cmd": "hello" }))
    }

    pub fn status(&self, settings: &crate::settings::Settings) -> u64 {
        self.send(json!({ "cmd": "status", "settings": settings_json(settings) }))
    }

    pub fn convert(&self, path: &std::path::Path) -> u64 {
        self.send(json!({ "cmd": "convert", "path": path.to_string_lossy() }))
    }

    pub fn detect(&self, request: DetectRequest) -> u64 {
        self.send(request.to_json())
    }

    pub fn benchmark(&self, settings: &crate::settings::Settings, lang: &str) -> u64 {
        self.send(json!({
            "cmd": "benchmark",
            "lang": lang,
            "modes": ["fast", "thorough", "maximum"],
            "settings": settings_json(settings),
        }))
    }

    /// Looks for tools already installed on this computer. Read-only and offline.
    pub fn scan(&self, settings: &crate::settings::Settings) -> u64 {
        self.send(json!({ "cmd": "scan", "settings": settings_json(settings) }))
    }

    pub fn install(&self, layer: &str, settings: &crate::settings::Settings, accepted_qwen: bool, folder: Option<&std::path::Path>) -> u64 {
        let mut payload = settings_json(settings);
        if layer == "llm" && accepted_qwen {
            if let Some(folder) = folder {
                payload["qwen_install_dir"] = json!(folder);
            }
            payload["qwen_license"] = json!(format!("{}:apache-2.0:{}", settings.llm_engine.key(), settings.qwen_digest()));
        }
        self.send(json!({ "cmd": "install", "layer": layer, "settings": payload }))
    }

    /// Deletes what the app itself installed for a layer. Offline; found installs are left alone.
    pub fn uninstall(&self, layer: &str, settings: &crate::settings::Settings) -> u64 {
        self.send(json!({ "cmd": "uninstall", "layer": layer, "settings": settings_json(settings) }))
    }

    #[allow(dead_code)]
    pub fn quit(&self) {
        let _ = self.send(json!({ "cmd": "quit" }));
        if let Ok(mut stdin) = self.stdin.lock() {
            *stdin = None;
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.send(json!({ "cmd": "quit" }));
        if let Ok(mut child) = self.child.lock() {
            if let Some(mut child) = child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

fn spawn_engine(config: &EngineConfig) -> Result<Child, String> {
    let mut command = Command::new(&config.python);
    command
        .arg("-B")
        .arg(&config.script)
        .arg("serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env_remove("PYTHONHOME")
        .env_remove("CONFIDE_ROOT")
        .env_remove("OPENAI_API_KEY")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONSAFEPATH", "1")
        .env("PYTHONPATH", &config.netguard)
        .env("CONFIDE_GUARDED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONNOUSERSITE", "1");
    if let Some(dir) = &config.data_dir {
        command.env("CONFIDE_HOME", dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map_err(|_| "the engine could not start".to_string())
}

fn read_loop(stdout: std::process::ChildStdout, shared: Arc<Shared>) {
    let reader = BufReader::new(stdout);
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(event) = parse_line(&line) {
            shared.push(event);
        }
    }
    shared.push(EngineEvent::Exited);
}

/// The fields of a `detect` request.
#[derive(Clone, Debug, Default)]
pub struct DetectRequest {
    pub text: String,
    pub lang: String,
    pub mode: String,
    pub always_hide: Vec<(String, String, String)>,
    pub never_hide: Vec<String>,
    /// The settings the layers run with (engine choice, installs chosen from a scan).
    pub settings: Value,
}

impl DetectRequest {
    pub fn to_json(&self) -> Value {
        let always: Vec<Value> = self
            .always_hide
            .iter()
            .map(|(text, kind, replacement)| {
                json!({ "text": text, "label": kind, "replacement": replacement })
            })
            .collect();
        let never: Vec<Value> = self.never_hide.iter().map(|t| json!({ "text": t })).collect();
        json!({
            "cmd": "detect",
            "text": self.text,
            "lang": self.lang,
            "mode": self.mode,
            "always_hide": always,
            "never_hide": never,
            "settings": self.settings,
        })
    }
}

pub fn settings_json(settings: &crate::settings::Settings) -> Value {
    let mut value = json!({
        "llm_engine": settings.llm_engine.key(),
        "qwen3": settings.qwen(),
        "language": settings.language,
        "mode": settings.mode.key(),
        "layer_python": settings.layer_python,
    });
    if !settings.ollama_model.is_empty() {
        value["ollama_model"] = json!(settings.ollama_model);
    }
    if !settings.llm_model_path.is_empty() {
        value["llm_model_path"] = json!(settings.llm_model_path);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uninstall_reply_before_install_done() {
        match parse_line(r#"{"id":4,"event":"done","removed":"gliner","ok":true,"freed":2048}"#) {
            Some(EngineEvent::Uninstalled { id, layer, ok, freed }) => {
                assert_eq!((id, layer.as_str(), ok, freed), (4, "gliner", true, 2048));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_ready_and_fatal() {
        assert_eq!(
            parse_line(r#"{"event":"ready","version":"0.1.0"}"#),
            Some(EngineEvent::Ready { version: "0.1.0".into() })
        );
        assert_eq!(
            parse_line(r#"{"event":"fatal","error":"network guard could not be loaded"}"#),
            Some(EngineEvent::Fatal { error: "network guard could not be loaded".into() })
        );
    }

    #[test]
    fn parses_detect_stream() {
        assert_eq!(
            parse_line(r#"{"id":7,"event":"start","lang":"ru","lang_name":"Russian","layers":["regex","natasha"]}"#),
            Some(EngineEvent::DetectStart {
                id: 7,
                lang: "ru".into(),
                lang_name: "Russian".into(),
                layers: vec!["regex".into(), "natasha".into()],
            })
        );
        match parse_line(r#"{"id":7,"event":"spans","spans":[[0,6,"PERSON","natasha"]],"done_layers":["natasha"]}"#) {
            Some(EngineEvent::Spans { id, spans, done_layers }) => {
                assert_eq!(id, 7);
                assert_eq!(spans.len(), 1);
                assert_eq!((spans[0].start, spans[0].end), (0, 6));
                assert_eq!(spans[0].kind, "PERSON");
                assert_eq!(done_layers, vec!["natasha".to_string()]);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            parse_line(r#"{"id":7,"event":"layer_done","layer":"regex","seconds":0.2,"ok":true}"#),
            Some(EngineEvent::LayerDone { id: 7, layer: "regex".into(), seconds: 0.2, ok: true, found: vec![], new: 0 })
        );
        match parse_line(r#"{"id":7,"event":"done","lang":"ru","layers":["regex"],"skipped":{"llm":"not installed"},"steps":[{"step":"regex","status":"ran","found":{"EMAIL":1,"DATE":2},"new":3,"seconds":0.1},{"step":"llm","status":"skipped","found":{},"new":0,"reason":"not installed"}]}"#) {
            Some(EngineEvent::DetectDone { id, skipped, steps, .. }) => {
                assert_eq!(id, 7);
                assert_eq!(skipped, vec![("llm".to_string(), "not installed".to_string())]);
                assert_eq!(steps[0].found, vec![("DATE".to_string(), 2), ("EMAIL".to_string(), 1)]);
                assert_eq!((steps[0].new, steps[0].total()), (3, 3));
                assert_eq!(steps[1].reason.as_deref(), Some("not installed"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_status_and_convert() {
        match parse_line(r#"{"id":2,"layers":{"regex":true},"presets":{"ru":{"name":"Russian"}}}"#) {
            Some(EngineEvent::Status(reply)) => assert_eq!(reply.id, 2),
            other => panic!("unexpected {other:?}"),
        }
        match parse_line(r##"{"id":3,"markdown":"# hi","warnings":[]}"##) {
            Some(EngineEvent::Convert(reply)) => assert_eq!(reply.value["markdown"], "# hi"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_install_stream_and_done() {
        assert_eq!(
            parse_line(r#"{"id":4,"event":"log","line":"downloading"}"#),
            Some(EngineEvent::InstallLog { id: 4, line: "downloading".into() })
        );
        assert_eq!(
            parse_line(r#"{"id":4,"event":"done","ok":false}"#),
            Some(EngineEvent::InstallDone { id: 4, ok: false })
        );
    }

    #[test]
    fn parses_top_level_error() {
        assert_eq!(
            parse_line(r#"{"id":9,"event":"done","error":"TimeoutError"}"#),
            Some(EngineEvent::Error { id: 9, message: "TimeoutError".into() })
        );
        assert_eq!(
            parse_line(r#"{"id":9,"error":"unknown command"}"#),
            Some(EngineEvent::Error { id: 9, message: "unknown command".into() })
        );
    }

    #[test]
    fn ignores_broken_lines() {
        assert_eq!(parse_line("not json"), None);
        assert_eq!(parse_line(""), None);
        assert_eq!(parse_line(r#"{"id":"seven"}"#), None);
    }

    #[test]
    fn detects_utf8_byte_offsets() {
        // The engine sends byte offsets; Cyrillic is two bytes per letter.
        let spans = parse_spans(&json!({ "spans": [[0, 12, "PERSON", "natasha"]] }));
        assert_eq!(spans[0].end, 12);
    }

    #[test]
    fn parses_a_scan_reply_and_sends_chosen_installs() {
        let event = parse_line(r#"{"id":3,"scan":[{"layer":"gliner","usable":true}]}"#);
        assert!(matches!(event, Some(EngineEvent::Scan(_))));
        let mut settings = crate::settings::Settings::default();
        settings.layer_python.insert("gliner".into(), "/envs/g/bin/python".into());
        settings.llm_model_path = "/m/tiny.gguf".into();
        let value = settings_json(&settings);
        assert_eq!(value["layer_python"]["gliner"], "/envs/g/bin/python");
        assert_eq!(value["llm_model_path"], "/m/tiny.gguf");
        assert!(value.get("ollama_model").is_none(), "empty means the engine default");
        let back = crate::settings::Settings::from_toml(&settings.to_toml());
        assert_eq!(back, settings, "the chosen installs survive a restart");
    }

    #[test]
    fn request_json_shape() {
        let req = DetectRequest {
            text: "hello".into(),
            lang: "en".into(),
            mode: "fast".into(),
            always_hide: vec![("Marina".into(), "PERSON".into(), "M.".into())],
            never_hide: vec!["Boris".into()],
            settings: json!({ "llm_engine": "ollama" }),
        };
        let json = req.to_json();
        assert_eq!(json["cmd"], "detect");
        assert_eq!(json["settings"]["llm_engine"], "ollama", "the engine choice reaches detect");
        assert_eq!(json["always_hide"][0]["text"], "Marina");
        assert_eq!(json["always_hide"][0]["replacement"], "M.");
        assert_eq!(json["never_hide"][0]["text"], "Boris");
    }

    #[test]
    fn finds_script_from_repo_root() {
        // The tests run with the crate directory as cwd, so walk up to the repository root.
        let mut dir = std::env::current_dir().unwrap();
        while dir.join("app/backend/engine.py").is_missing() {
            if !dir.pop() {
                return;
            }
        }
        let config = EngineConfig::discover();
        assert!(config.script.ends_with("engine.py"));
        assert!(config.netguard.ends_with("netguard"));
    }

    trait Missing {
        fn is_missing(&self) -> bool;
    }
    impl Missing for PathBuf {
        fn is_missing(&self) -> bool {
            !self.exists()
        }
    }
}
