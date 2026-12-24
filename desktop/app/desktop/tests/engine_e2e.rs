//! End-to-end against the real Python engine. Ignored by default: it needs a Python 3 and the
//! repository layout. Run with `cargo test --test engine_e2e -- --ignored`.

use std::time::{Duration, Instant};

use confide::engine::{Engine, EngineConfig, EngineEvent};
use confide::settings::Settings;

#[test]
#[ignore]
fn hello_and_status_round_trip() {
    let engine = Engine::start(&EngineConfig::discover());
    if let Some(error) = engine.start_error() {
        panic!("engine did not start: {error}");
    }
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut ready = false;
    let mut got_status = false;
    while Instant::now() < deadline && !(ready && got_status) {
        for event in engine.drain() {
            match event {
                EngineEvent::Ready { .. } => {
                    ready = true;
                    engine.status(&Settings::default());
                }
                EngineEvent::Status(reply) => {
                    got_status = reply.value.get("presets").is_some();
                }
                EngineEvent::Fatal { error } => panic!("fatal: {error}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "the engine became ready");
    assert!(got_status, "status arrived with presets");
}

#[test]
#[ignore]
fn detect_fast_returns_utf8_byte_offsets() {
    use confide::engine::DetectRequest;
    let engine = Engine::start(&EngineConfig::discover());
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut ready = false;
    let mut done = false;
    let mut spans = Vec::new();
    let text = "Марина пришла вчера.";
    let mut sent = false;
    while Instant::now() < deadline && !done {
        for event in engine.drain() {
            match event {
                EngineEvent::Ready { .. } => ready = true,
                EngineEvent::Fatal { error } => panic!("fatal: {error}"),
                EngineEvent::Spans { spans: s, .. } => spans = s,
                EngineEvent::DetectDone { .. } => done = true,
                _ => {}
            }
        }
        if ready && !sent {
            engine.detect(DetectRequest {
                text: text.to_string(),
                lang: "ru".into(),
                mode: "fast".into(),
                always_hide: vec![],
                never_hide: vec![],
                settings: serde_json::Value::Null,
            });
            sent = true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(done, "detect finished");
    for span in &spans {
        assert!(span.end <= text.len(), "offsets are within the UTF-8 text");
        assert!(text.is_char_boundary(span.start) && text.is_char_boundary(span.end));
    }
}

/// The sample from the "Removed 0 details" report: names, a city and a date must be found.
#[test]
#[ignore]
fn detect_finds_the_reported_russian_sample() {
    use confide::engine::DetectRequest;
    let engine = Engine::start(&EngineConfig::discover());
    let deadline = Instant::now() + Duration::from_secs(120);
    let text = "Клиентка Мария Иванова из Казани пришла 12 марта. Она работает в школе №5.";
    let (mut ready, mut sent, mut done) = (false, false, false);
    let mut spans = Vec::new();
    while Instant::now() < deadline && !done {
        for event in engine.drain() {
            match event {
                EngineEvent::Ready { .. } => ready = true,
                EngineEvent::Fatal { error } => panic!("fatal: {error}"),
                EngineEvent::Spans { spans: s, .. } => spans = s,
                EngineEvent::DetectDone { .. } => done = true,
                _ => {}
            }
        }
        if ready && !sent {
            engine.detect(DetectRequest {
                text: text.to_string(),
                lang: "auto".into(),
                mode: "thorough".into(),
                always_hide: vec![],
                never_hide: vec![],
                settings: confide::engine::settings_json(&confide::settings::Settings::default()),
            });
            sent = true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(done, "detect finished");
    let kinds: Vec<&str> = spans.iter().map(|s| s.kind.as_str()).collect();
    for kind in ["PERSON", "LOCATION", "DATE"] {
        assert!(kinds.contains(&kind), "{kind} found, got {kinds:?}");
    }
}

/// The drop path end to end: a .docx goes through `convert` and is then checked without
/// pressing Anonymize. The fixture is a synthetic letter (no real person).
#[test]
#[ignore]
fn a_dropped_docx_is_converted_and_checked() {
    use confide::settings::Settings;
    use confide::ui::{Confide, Coverage};
    let mut app = Confide::for_test(Settings::default());
    app.engine = Some(Engine::start(&EngineConfig::discover()));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic-cover-letter.docx");
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut asked = false;
    while Instant::now() < deadline && !app.scan.finished {
        let events = app.engine.as_ref().unwrap().drain();
        for event in events {
            if let EngineEvent::Fatal { error } = &event {
                panic!("fatal: {error}");
            }
            let ready = matches!(event, EngineEvent::Ready { .. });
            app.send_event_for_test(event);
            if ready && !asked {
                app.load_file(path.clone());
                asked = true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(app.scan.finished, "the dropped file was checked");
    assert!(app.original.contains("**Jane Doe**"), "the Markdown kept the bold name");
    let kinds: Vec<&str> = app.engine_spans.iter().map(|s| s.kind.as_str()).collect();
    for kind in ["PERSON", "PHONE", "EMAIL", "DATE"] {
        assert!(kinds.contains(&kind), "{kind} found, got {kinds:?}");
    }
    assert!(!app.safe_text().contains("Jane Doe"));
    match app.coverage() {
        Coverage::Complete => assert!(app.export_allowed()),
        Coverage::Partial(missing) => {
            assert!(!missing.is_empty());
            assert!(!app.export_allowed(), "missing checks require a conscious review");
            app.scan.review_incomplete = true;
            assert!(app.export_allowed());
        }
        _ => panic!("the document must have completed at least one check"),
    }
}
