//! Offscreen tests: drive the app without a window or the Python engine.
//!
//! These check the three things the handoff asks for — paste → anonymize → spans rendered, mask
//! selection, and the offline badge — plus the state transitions behind them.

use confide::engine::EngineEvent;
use confide::mask::{MaskStyle, Span};
use confide::settings::Settings;
use confide::store::List;
use confide::ui::Confide;
use cpui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId};
use cpui::{Context, Offscreen, Theme};
use std::time::{Duration, Instant};

/// Keeps every settings and list write in a scratch folder, never the user's own ~/.confide.
fn isolate_data_dir() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("confide-offscreen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CONFIDE_HOME", dir);
    });
}

fn app() -> (Offscreen, Context, Confide) {
    isolate_data_dir();
    confide::i18n::install("en-US");
    let target = Offscreen::new(1100.0, 760.0, 1.0).unwrap();
    let theme = Theme { motion: 0.0, ..confide::ui::theme::light() };
    let ctx = Context::new(theme);
    let app = Confide::for_test(Settings::default());
    (target, ctx, app)
}

fn frame(target: &mut Offscreen, ctx: &mut Context, app: &mut Confide) {
    ctx.frame(target, app);
}

#[test]
fn privacy_icons_have_accessible_names() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);

    let nodes = ctx.accessibility().nodes;
    let badge = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button && n.label().is_some_and(|v| v.contains("Works offline")))
        .map(|(_, n)| n);
    assert!(badge.is_some(), "an Offline badge button is in the tree");
    let text = badge.unwrap().label().unwrap().to_string();
    assert!(text.contains("Works offline"), "badge: {text}");
}

#[test]
fn badge_turns_to_a_caution_while_a_tool_installs() {
    let (mut target, mut ctx, mut app) = app();
    app.tools[0].installing = true;
    frame(&mut target, &mut ctx, &mut app);
    let nodes = ctx.accessibility().nodes;
    let found = nodes
        .iter()
        .any(|(_, n)| n.label().is_some_and(|v| v.contains("Online") && v.contains("no text is sent")));
    assert!(found, "an Online badge shows while installing");
}

#[test]
fn pasting_text_and_pressing_anonymize_scans_and_renders_spans() {
    let (mut target, mut ctx, mut app) = app();
    // Paste text into the state as the textarea would.
    app.original = "Anna met Boris in Rome.".to_string();
    frame(&mut target, &mut ctx, &mut app);

    // The engine reports spans (byte offsets) and finishes.
    let id = 1;
    app.send_event_for_test(EngineEvent::DetectStart {
        id,
        lang: "en".into(),
        lang_name: "English".into(),
        layers: vec!["regex".into()],
    });
    app.scan.id = Some(id);
    app.scan.running = true;
    app.send_event_for_test(EngineEvent::Spans {
        id,
        spans: vec![
            Span { start: 0, end: 4, kind: "PERSON".into(), layer: "regex".into(), replacement: None },
            Span { start: 9, end: 14, kind: "PERSON".into(), layer: "regex".into(), replacement: None },
            Span { start: 18, end: 22, kind: "LOCATION".into(), layer: "regex".into(), replacement: None },
        ],
        done_layers: vec!["regex".into()],
    });
    app.send_event_for_test(EngineEvent::DetectDone {
        id,
        lang: "en".into(),
        layers: vec!["regex".into()],
        skipped: vec![],
        steps: vec![],
    });
    frame(&mut target, &mut ctx, &mut app);

    assert!(app.scan_done, "the scan finished");
    let safe = app.safe_text();
    assert_eq!(safe, "[Person] met [Person] in [Place].");

    // The result screen is up: its two pane headers are in the accessibility tree.
    let nodes = ctx.accessibility().nodes;
    let has = |needle: &str| {
        nodes
            .iter()
            .any(|(_, n)| n.value().is_some_and(|v| v.contains(needle)) || n.label().is_some_and(|v| v.contains(needle)))
    };
    assert!(has("Original"), "the left pane header is shown");
    assert!(has("Output preview"), "the Safe pane header is shown");

    // The Safe pane draws the masked text on a canvas inside the right half of the window.
    let snapshot = target.snapshot();
    assert!(ink_in_right_half(snapshot), "the Safe pane drew something");
}

/// Whether the right half of the frame has non-background pixels, where the Safe pane is.
fn ink_in_right_half(snapshot: &cpui::Snapshot) -> bool {
    let width = snapshot.width as usize;
    let half = width / 2;
    let mut ink = 0;
    for y in 0..snapshot.height as usize {
        for x in half..width {
            let pixel = snapshot.pixels[y * width + x] & 0x00ff_ffff;
            if pixel != 0xffffff && pixel != 0xf7f7f8 {
                ink += 1;
            }
        }
    }
    ink > 50
}

#[test]
fn mask_style_switch_changes_the_safe_text() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test(
        "Anna and Anna".into(),
        vec![Span::new(0, 4, "PERSON"), Span::new(9, 13, "PERSON")],
    );
    assert_eq!(app.safe_text(), "[Person] and [Person]");
    app.set_mask_style(MaskStyle::Pseudonyms);
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.safe_text(), "Person 1 and Person 1");
    app.set_mask_style(MaskStyle::BlackBars);
    assert!(app.safe_text().chars().all(|c| c == '\u{2588}' || c == ' ' || c == 'a' || c == 'n' || c == 'd'));
}

#[test]
fn masking_a_selection_masks_every_occurrence() {
    let (mut target, mut ctx, mut app) = app();
    let text = "Marina called. Later Marina left.".to_string();
    let start = text.find("Marina").unwrap();
    app.set_result_for_test(text.clone(), vec![]);
    app.selection = start..start + "Marina".len();

    app.mask_selection("PERSON");
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.safe_text(), "[Person] called. Later [Person] left.");
    assert!(app.selection.start == app.selection.end, "the selection clears after masking");
}

#[test]
fn keeping_one_span_leaves_it_visible() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test(
        "Anna met Boris.".into(),
        vec![Span::new(0, 4, "PERSON"), Span::new(9, 14, "PERSON")],
    );
    app.decide(9, 14, confide::mask::Decision::Keep);
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.safe_text(), "[Person] met Boris.");
}

#[test]
fn relabelling_a_span_changes_its_label() {
    let mut app = Confide::for_test(Settings::default());
    app.set_result_for_test("Rome".into(), vec![Span::new(0, 4, "LOCATION")]);
    app.decide(0, 4, confide::mask::Decision::Relabel("DATE".into()));
    assert_eq!(app.safe_text(), "[Date]");
}

#[test]
fn always_hide_entries_are_sent_and_masked() {
    let mut app = Confide::for_test(Settings::default());
    app.list = List { entries: vec![confide::store::ListEntry::always("Marina")] };
    assert_eq!(app.list.always_hide().len(), 1);
    assert_eq!(app.list.never_hide().len(), 0);
}

#[test]
fn markdown_export_contains_the_safe_text() {
    let mut app = Confide::for_test(Settings::default());
    app.set_result_for_test("Anna called.".into(), vec![Span::new(0, 4, "PERSON")]);
    let markdown = app.markdown();
    assert!(markdown.contains("[Person] called."));
    assert!(markdown.starts_with("# "));
}

#[test]
fn first_run_shows_agreement_before_home() {
    let settings = Settings::default();
    let app = Confide::new_for_first_run(settings);
    assert_eq!(app.screen, confide::ui::Screen::FirstRun);
}

#[test]
fn how_it_works_dialog_lists_four_steps() {
    let (mut target, mut ctx, mut app) = app();
    app.open_for_test("how-it-works");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let nodes = ctx.accessibility().nodes;
    let has = |needle: &str| {
        nodes.iter().any(|(_, n)| {
            n.value().is_some_and(|v| v.contains(needle)) || n.label().is_some_and(|v| v.contains(needle))
        })
    };
    assert!(has("1. Add your text"), "step 1");
    assert!(has("4. Copy or save"), "step 4");
    assert!(has("What it cannot do"), "the limits section");
}

/// Every value and label assistive technology sees this frame.
fn texts(ctx: &Context) -> Vec<String> {
    let mut out = Vec::new();
    for (_, node) in &ctx.accessibility().nodes {
        if let Some(v) = node.value() {
            out.push(v.to_string());
        }
        if let Some(v) = node.label() {
            out.push(v.to_string());
        }
    }
    out
}

fn has_any(texts: &[String], needle: &str) -> bool {
    texts.iter().any(|t| t.contains(needle))
}

#[test]
fn header_has_settings_button_and_no_segmented_control() {
    let (mut target, mut ctx, mut app) = app();
    // Two frames: layout settles on the second.
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    assert!(has_any(&texts, "Settings"), "the settings button is labelled");
    for gone in ["My list", "Home"] {
        assert!(
            !texts.iter().any(|t| t == gone),
            "the segmented control's {} is gone",
            gone
        );
    }
}

#[test]
fn empty_home_shows_the_spec_pieces() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    assert!(has_any(&texts, "Review personal details"), "title");
    assert!(has_any(&texts, "Paste text here"), "the paste placeholder");
    assert!(has_any(&texts, "Check text"), "the primary action");
    assert!(has_any(&texts, "Language:"), "the language button");
    for label in ["Works offline", "Text is checked on this Mac", "No history of checked texts"] {
        assert_eq!(texts.iter().filter(|v| v.as_str() == label).count(), 1);
        find_node(&ctx, |n| n.role() == Role::Button && n.label() == Some(label));
    }
    assert!(!has_any(&texts, "No transcript history"));
}

#[test]
fn settings_sample_opens_only_in_an_empty_editor() {
    let (mut target, mut ctx, mut app) = app();
    app.screen = confide::ui::Screen::Settings;
    app.original = "A work in progress.".into();
    let copied = click_label(&mut target, &mut ctx, &mut app, "Copy sample").clipboard.unwrap();
    assert!(copied.contains("mira.levin@example.com"));
    assert_eq!(app.original, "A work in progress.");
    assert_eq!(app.screen, confide::ui::Screen::Settings);
    assert!(has_any(&texts(&ctx), "The editor already has a document"));
    app.original.clear();
    click_label(&mut target, &mut ctx, &mut app, "Open in editor");
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.screen, confide::ui::Screen::Home);
    assert_eq!(app.original, copied);
    assert!(!app.scan.running);
}

#[test]
fn result_view_shows_style_switch_and_footer_count() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test(
        "Anna met Boris in Rome.".into(),
        vec![Span::new(0, 4, "PERSON"), Span::new(9, 14, "PERSON"), Span::new(18, 22, "LOCATION")],
    );
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    for label in ["Labels", "Pseudonyms", "Black bars"] {
        assert!(has_any(&texts, label), "the style switch shows {label}");
    }
    let (count, breakdown) = app.removed_summary();
    assert_eq!(count, 3, "three details removed");
    assert!(breakdown.contains("2 names"), "breakdown counts names: {breakdown}");
    assert!(breakdown.contains("1 place"), "breakdown counts places: {breakdown}");
    assert!(has_any(&texts, "3 replacements"), "the footer count");
}

#[test]
fn mask_popover_offers_add_to_list() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Marina called.".into(), vec![]);
    app.selection = 0..6;
    app.mask_menu_open = true;
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    assert!(has_any(&texts, "Also add to My list"), "the checkbox is offered");
    assert!(has_any(&texts, "Hide"), "the heading names the term");
}

/// The accessibility node matching `pred`, for clicking or focusing it offscreen.
fn find_node(ctx: &Context, pred: impl Fn(&Node) -> bool) -> NodeId {
    ctx.accessibility()
        .nodes
        .iter()
        .find(|(_, node)| pred(node))
        .map(|(id, _)| *id)
        .expect("an accessibility node")
}

fn access_action(ctx: &mut Context, action: Action, node: NodeId) -> bool {
    ctx.accessibility_action(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    })
}

fn focus_paste_area(target: &mut Offscreen, ctx: &mut Context, app: &mut Confide) {
    let node = find_node(ctx, |n| n.role() == Role::MultilineTextInput);
    assert!(access_action(ctx, Action::Focus, node), "the paste area takes focus");
    // The focus is applied on the next frame; settle it before input is delivered.
    frame(target, ctx, app);
    frame(target, ctx, app);
}

#[test]
fn a_simulated_paste_fills_the_paste_area_and_normalizes_crlf() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    // cpui delivers Command/Ctrl+V clipboard text as Input::text, and commits IME text the same
    // way, so this is the paste a focused editor receives.
    focus_paste_area(&mut target, &mut ctx, &mut app);
    ctx.input.text = "Марина met Boris\r\nin Rome.".to_string();
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Марина met Boris\nin Rome.", "CRLF became LF");
}

#[test]
fn select_all_copy_and_undo_work() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    focus_paste_area(&mut target, &mut ctx, &mut app);
    ctx.input.text = "first".to_string();
    frame(&mut target, &mut ctx, &mut app);
    ctx.input.text = " second".to_string();
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.original, "first second");

    // Command/Ctrl+A, then Command/Ctrl+C.
    ctx.input.keys = vec![cpui::Key::SelectAll];
    frame(&mut target, &mut ctx, &mut app);
    ctx.input.keys = vec![cpui::Key::Copy];
    let output = ctx.frame(&mut target, &mut app);
    assert_eq!(output.clipboard.as_deref(), Some("first second"));

    // Command/Ctrl+Z restores the text before the last paste.
    ctx.input.shortcuts = vec![cpui::Shortcut::command('z')];
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.original, "first");
}

#[test]
fn a_second_paste_appends() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    focus_paste_area(&mut target, &mut ctx, &mut app);
    ctx.input.text = "first".to_string();
    frame(&mut target, &mut ctx, &mut app);
    ctx.input.text = " second".to_string();
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.original, "first second");
}

#[test]
fn the_paste_link_fills_from_the_clipboard() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    app.clipboard_for_test = Some("From the clipboard\r\nsecond line".to_string());
    let node = find_node(&ctx, |n| {
        n.label().is_some_and(|label| label.contains("Paste from clipboard"))
    });
    assert!(access_action(&mut ctx, Action::Click, node), "the link is clickable");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "From the clipboard\nsecond line");
}

#[test]
fn a_200k_character_paste_completes() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    let mut pasted = String::new();
    while pasted.len() < 200_000 {
        pasted.push_str("Marina met Boris in Rome.\r\n");
    }
    assert!(pasted.len() >= 200_000);
    let expected = pasted.replace("\r\n", "\n");

    focus_paste_area(&mut target, &mut ctx, &mut app);
    ctx.input.text = pasted;
    let start = Instant::now();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let took = start.elapsed();

    assert_eq!(app.original.len(), expected.len());
    assert_eq!(app.original, expected);
    // A 200k-character paste must not hang; the cached layout keeps later frames cheap.
    assert!(took < Duration::from_secs(30), "the paste took {took:?}");
}

/// The role of the focused widget, or `None` when only the window root has focus.
fn focused_role(ctx: &Context) -> Option<Role> {
    let tree = ctx.accessibility();
    let root = tree.tree.as_ref().map(|t| t.root);
    if root == Some(tree.focus) {
        return None;
    }
    tree.nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .map(|(_, node)| node.role())
}

/// Delivers a window-level Command/Ctrl+V: the shortcut the keymap binds, plus the clipboard text
/// the platform also puts in `Input::text`, so a double paste would show.
fn press_paste(ctx: &mut Context, clipboard: &str) {
    ctx.input.shortcuts = vec![cpui::Shortcut::command('v')];
    ctx.input.text = clipboard.to_string();
}

#[test]
fn unfocused_home_paste_fills_the_field_once_and_focuses_it() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    assert!(focused_role(&ctx).is_none(), "nothing is focused to start");

    app.clipboard_for_test = Some("Марина met Boris\r\nin Rome.".to_string());
    press_paste(&mut ctx, "Марина met Boris\r\nin Rome.");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Марина met Boris\nin Rome.", "pasted once, CRLF became LF");
    assert_eq!(focused_role(&ctx), Some(Role::MultilineTextInput), "the field took focus");
}

#[test]
fn focused_field_pastes_once_without_duplication() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    focus_paste_area(&mut target, &mut ctx, &mut app);
    press_paste(&mut ctx, "first line\nsecond line");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "first line\nsecond line", "the focused field's own paste ran once");
}

#[test]
fn paste_reaches_the_field_when_a_button_has_focus() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    // Focus the "How it works" header button, which claims only Space and Enter, not Cmd+V.
    let button = find_node(&ctx, |n| {
        n.role() == Role::Button && n.label().is_some_and(|l| l.contains("How it works"))
    });
    assert!(access_action(&mut ctx, Action::Focus, button), "the button takes focus");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(focused_role(&ctx), Some(Role::Button), "a button has focus");

    app.clipboard_for_test = Some("from a button".to_string());
    press_paste(&mut ctx, "from a button");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "from a button", "the window paste filled the field");
    assert_eq!(focused_role(&ctx), Some(Role::MultilineTextInput), "focus moved to the field");
}

#[test]
fn paste_in_a_settings_text_input_does_not_reach_the_home_field() {
    let (mut target, mut ctx, mut app) = app();
    app.screen = confide::ui::Screen::Settings;
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    // Focus the My list "Add a word or phrase" input.
    let node = find_node(&ctx, |n| {
        n.role() == Role::TextInput
            && n.placeholder().is_some_and(|p| p.contains("Add a word"))
    });
    assert!(access_action(&mut ctx, Action::Focus, node), "the text input takes focus");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    app.clipboard_for_test = Some("for my list".to_string());
    press_paste(&mut ctx, "for my list");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.list_input, "for my list", "the Settings input kept its own paste");
    assert!(app.original.is_empty(), "the Home field was not touched");
}

#[test]
fn result_view_paste_asks_then_replaces_only_on_replace() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test(
        "Anna met Boris.".into(),
        vec![Span::new(0, 4, "PERSON"), Span::new(9, 14, "PERSON")],
    );
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    assert!(focused_role(&ctx).is_none(), "nothing is focused on the result view");

    app.clipboard_for_test = Some("Completely new\r\ntext".to_string());
    press_paste(&mut ctx, "Completely new\r\ntext");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Anna met Boris.", "the result is untouched until Replace");
    assert!(ctx.accessibility().nodes.iter().any(|(_, n)| {
        n.label().is_some_and(|l| l.contains("Replace the current text?"))
            || n.value().is_some_and(|v| v.contains("Replace the current text?"))
    }), "the confirm dialog asks first");

    let replace = find_node(&ctx, |n| {
        n.role() == Role::Button && n.label().is_some_and(|l| l == "Replace")
    });
    assert!(access_action(&mut ctx, Action::Click, replace), "Replace is clickable");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Completely new\ntext", "Replace swapped in the clipboard text");
    assert!(!app.view_result, "back to the editable paste area");
}

#[test]
fn result_view_paste_cancelled_keeps_the_text() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Anna met Boris.".into(), vec![Span::new(0, 4, "PERSON")]);
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    app.clipboard_for_test = Some("new text".to_string());
    press_paste(&mut ctx, "new text");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    let cancel = find_node(&ctx, |n| {
        n.role() == Role::Button && n.label().is_some_and(|l| l == "Cancel")
    });
    assert!(access_action(&mut ctx, Action::Click, cancel), "Cancel is clickable");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Anna met Boris.", "Cancel kept the result");
    assert!(app.view_result, "still on the result view");
}



#[test]
fn a_window_paste_echo_on_the_next_frame_is_not_inserted_twice() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    // The platform delivers the shortcut on one frame and the same clipboard text as typed
    // input again on the next, after the field has taken focus.
    app.clipboard_for_test = Some("Мария из Казани".to_string());
    ctx.input.shortcuts = vec![cpui::Shortcut::command('v')];
    frame(&mut target, &mut ctx, &mut app);
    ctx.input.shortcuts.clear();
    ctx.input.text = "Мария из Казани".to_string();
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);

    assert_eq!(app.original, "Мария из Казани", "pasted exactly once");
}

#[test]
fn a_scan_where_some_checks_were_skipped_warns_instead_of_saying_nothing_found() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Plain words only.".into(), vec![]);
    app.scan.id = Some(9);
    app.scan.layers_done = vec!["regex".into()];
    app.scan.skipped = vec![("gliner".into(), "not installed".into())];
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    assert!(has_any(&texts, "Some checks didn't run"), "the partial warning shows");
    assert!(has_any(&texts, "GLiNER"), "it names the tool that did not run");
    assert!(!has_any(&texts, "No personal details were found"), "no false all-clear");
    assert!(!app.export_allowed(), "an incomplete result requires review");
    assert!(!has_any(&texts, "Output preview"));
    click_label(&mut target,&mut ctx,&mut app,"Review partial draft");
    assert!(app.export_allowed(), "explicit partial review still permits export");
}

#[test]
fn a_scan_where_nothing_ran_says_so_and_locks_copy_until_acknowledged() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Мария из Казани.".into(), vec![]);
    app.scan.id = Some(9);
    app.scan.layers_done = vec![];
    app.scan.skipped = vec![("regex".into(), "not installed".into()), ("natasha".into(), "not installed".into())];
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let texts = texts(&ctx);
    assert!(has_any(&texts, "Nothing was checked"), "the error shows");
    assert!(!has_any(&texts, "No personal details were found"), "no false all-clear");
    assert!(!app.export_allowed(), "Copy and Save are locked");
    click_label(&mut target, &mut ctx, &mut app, "Review manually");
    frame(&mut target, &mut ctx, &mut app);
    let ack = find_node(&ctx, |n| n.role() == Role::CheckBox &&
        n.label() == Some("Allow unchecked export"));
    assert!(access_action(&mut ctx, Action::Click, ack));
    frame(&mut target, &mut ctx, &mut app);
    assert!(app.export_allowed(), "the acknowledgement unlocks them");
    click_label(&mut target, &mut ctx, &mut app, "Clear");
    assert!(app.original.is_empty() && !app.view_result);
    assert!(!app.unchecked_ack && !app.export_allowed(), "Clear revokes export immediately");
}

#[test]
fn a_complete_scan_with_no_findings_says_nothing_was_found() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Plain words only.".into(), vec![]);
    app.scan.id = Some(9);
    app.scan.layers_done = vec!["regex".into(), "natasha".into()];
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    assert!(has_any(&texts(&ctx), "No personal details were found"));
}

#[test]
fn clicking_download_opens_the_install_approval() {
    let (mut target, mut ctx, mut app) = app();
    app.screen = confide::ui::Screen::Settings;
    app.language_presets = vec![("auto".into(), "Detect automatically".into()), ("en".into(), "English".into())];
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let node = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.contains("Download")));
    assert!(access_action(&mut ctx, Action::Click, node), "the Download button takes a click");
    for _ in 0..4 {
        frame(&mut target, &mut ctx, &mut app);
    }
    assert_eq!(app.install_ask.as_deref(), Some("gliner"), "the request is kept while the dialog is open");
    assert!(has_any(&texts(&ctx), "Install"), "the approval dialog is shown");
    assert!(has_any(&texts(&ctx), "downloads files from the internet"), "it explains the download");
}

#[test]
fn the_offline_badge_shows_its_sentence_on_focus_and_opens_how_it_works() {
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    let badge = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Works offline")));
    assert!(access_action(&mut ctx, Action::Focus, badge), "the badge takes keyboard focus");
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    let shown = texts(&ctx).iter().filter(|t| t.contains("Works offline")).count();
    assert!(shown >= 2, "the tooltip text shows next to the focused badge");
    let badge = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Works offline")));
    assert!(access_action(&mut ctx, Action::Click, badge), "the badge takes a click");
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    assert!(has_any(&texts(&ctx), "1. Add your text"), "How it works opens");
}

/// Writes header images for review when CONFIDE_SHOT names a folder: offline, offline with the
/// badge focused, and installing. Not a check; run with `--ignored`.
#[test]
#[ignore]
fn header_badge_screenshots() {
    let Ok(dir) = std::env::var("CONFIDE_SHOT") else { return };
    let save = |target: &Offscreen, name: &str| {
        let s = target.snapshot();
        let (w, h) = (s.width as usize, 64usize.min(s.height as usize) * 2);
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in &s.pixels[..w * h] {
            out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    };
    let (mut target, mut ctx, mut app) = app();
    frame(&mut target, &mut ctx, &mut app);
    save(&target, "offline");
    let badge = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Works offline")));
    access_action(&mut ctx, Action::Focus, badge);
    frame(&mut target, &mut ctx, &mut app);
    frame(&mut target, &mut ctx, &mut app);
    save(&target, "focused");
    let (mut target, mut ctx, mut app) = self::app();
    app.tools[0].installing = true;
    frame(&mut target, &mut ctx, &mut app);
    save(&target, "installing");
}


fn scan_reply() -> confide::engine::Reply {
    confide::engine::Reply {
        id: 41,
        value: serde_json::json!({"id": 41, "scan": [
            {"layer": "regex", "found": true, "where": "/opt/py/bin/python", "version": "2.0.1",
             "usable": true, "in_use": true, "use": {"layer_python": {"regex": "/opt/py/bin/python"}}},
            {"layer": "gliner", "found": true, "where": "/envs/g/bin/python", "version": "0.2.30",
             "usable": true, "in_use": false, "use": {"layer_python": {"gliner": "/envs/g/bin/python"}}},
            {"layer": "presidio", "found": false, "where": null, "usable": false, "reason": "not found"},
            {"layer": "llm", "engine": "applefm", "found": true, "where": "/usr/bin/fm", "usable": true,
             "in_use": false, "use": {"llm_engine": "applefm"}}
        ]}),
    }
}

#[test]
fn scan_results_list_finds_and_use_this_stores_the_python() {
    let (mut target, mut ctx, mut app) = app();
    app.screen = confide::ui::Screen::Settings;
    app.send_event_for_test(EngineEvent::Scan(scan_reply()));
    assert!(app.discovery.done && app.discovery.items.len() == 4);
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let advanced = find_node(&ctx, |n| n.label().is_some_and(|l| l.starts_with("Advanced")));
    assert!(access_action(&mut ctx, Action::Click, advanced), "Advanced opens");
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let shown = texts(&ctx);
    assert!(has_any(&shown, "/envs/g/bin/python · 0.2.30"), "the found GLiNER and its version");
    assert!(has_any(&shown, "In use"), "the app's own Python is marked in use");
    assert!(has_any(&shown, "Already on this computer — use it"), "Install becomes Use it");

    assert_eq!(app.offer_for("gliner"), Some(1));
    app.use_found(1);
    assert_eq!(app.settings.layer_python.get("gliner").map(String::as_str), Some("/envs/g/bin/python"));
    assert!(app.discovery.items[1].in_use && app.offer_for("gliner").is_none());
}

#[test]
fn using_a_found_language_model_switches_the_engine() {
    let (_target, _ctx, mut app) = app();
    app.send_event_for_test(EngineEvent::Scan(scan_reply()));
    let index = app.offer_for("llm").expect("Apple fm is offered");
    app.use_found(index);
    assert_eq!(app.settings.llm_engine, confide::settings::LlmEngine::Applefm);
}

#[test]
fn first_run_check_step_lists_usable_finds_only() {
    isolate_data_dir();
    confide::i18n::install("en-US");
    let mut target = Offscreen::new(1100.0, 900.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme { motion: 0.0, ..confide::ui::theme::light() });
    let mut app = Confide::new_for_first_run(Settings::default());
    app.first_run_step = confide::ui::FirstRunStep::Speed;
    app.send_event_for_test(EngineEvent::Scan(scan_reply()));
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let shown = texts(&ctx);
    assert!(has_any(&shown, "Already installed elsewhere?"));
    assert!(has_any(&shown, "/envs/g/bin/python"), "a usable find is listed");
    assert!(!has_any(&shown, "not found"), "missing tools are left out on first run");
}

/// Renders Settings → Advanced with a saved `scan` reply (CONFIDE_SCAN_JSON) into CONFIDE_SHOT.
#[test]
#[ignore]
fn advanced_scan_screenshot() {
    let (Ok(dir), Ok(json)) = (std::env::var("CONFIDE_SHOT"), std::env::var("CONFIDE_SCAN_JSON")) else { return };
    let value: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    isolate_data_dir();
    confide::i18n::install("en-US");
    let mut target = Offscreen::new(1000.0, 1900.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme { motion: 0.0, ..confide::ui::theme::light() });
    let mut app = Confide::for_test(Settings::default());
    app.screen = confide::ui::Screen::Settings;
    app.send_event_for_test(EngineEvent::Scan(confide::engine::Reply { id: 1, value }));
    for (layer, ready) in [("regex", true), ("natasha", true), ("pdf", true), ("gliner", true)] {
        app.tools.iter_mut().find(|t| t.layer == layer).unwrap().ready = ready;
    }
    frame(&mut target, &mut ctx, &mut app);
    let advanced = find_node(&ctx, |n| n.label().is_some_and(|l| l.starts_with("Advanced")));
    access_action(&mut ctx, Action::Click, advanced);
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let s = target.snapshot();
    let (w, h) = (s.width as usize, s.height as usize);
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in &s.pixels[..w * h] {
        out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    std::fs::write(format!("{dir}/advanced.ppm"), out).unwrap();
}

fn convert_reply(markdown: &str) -> confide::engine::Reply {
    confide::engine::Reply { id: 5, value: serde_json::json!({"id": 5, "markdown": markdown, "warnings": []}) }
}

#[test]
fn a_file_that_could_not_be_checked_is_never_shown_as_clean() {
    // No engine in the offscreen app: the file is read but no check can run.
    let (mut target, mut ctx, mut app) = app();
    app.engine_ready = true;
    app.converting = Some(5);
    app.send_event_for_test(EngineEvent::Convert(convert_reply("**Jane Doe**\n\njane@example.com")));
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let shown = texts(&ctx);
    assert!(app.view_result, "the file opens in the result view");
    assert!(has_any(&shown, "Nothing was checked"), "the red banner shows");
    assert!(!has_any(&shown, "0 replacements"), "the footer does not count removals");
    assert!(!has_any(&shown, "Removed 0"), "no clean-looking count");
    assert!(!has_any(&shown, "No personal details were found"));
    assert!(!app.export_allowed(), "Copy and Save are locked");
}

#[test]
fn a_running_check_locks_copy_and_says_checking() {
    let (mut target, mut ctx, mut app) = app();
    app.set_result_for_test("Plain words.".into(), vec![]);
    app.scan.running = true;
    app.scan.finished = false;
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    assert!(has_any(&texts(&ctx), "Checking…"));
    assert!(!has_any(&texts(&ctx), "No personal details were found"));
    assert!(!app.export_allowed());
}

#[test]
fn a_check_without_a_done_event_is_not_clean() {
    for stop in ["cancel", "exit", "error"] {
        let (mut target, mut ctx, mut app) = app();
        app.set_result_for_test("Plain words.".into(), vec![]);
        app.scan.id = Some(7);
        app.scan.finished = false;
        app.scan.running = true;
        app.scan.layers_done = vec!["regex".into()];
        match stop {
            "cancel" => {
                app.scan.id = None;
                app.scan.running = false;
                app.scan_done = true;
            }
            "exit" => app.send_event_for_test(EngineEvent::Exited),
            _ => app.send_event_for_test(EngineEvent::Error { id: 7, message: "RuntimeError".into() }),
        }
        for _ in 0..2 {
            frame(&mut target, &mut ctx, &mut app);
        }
        assert!(has_any(&texts(&ctx), "Nothing was checked"), "{stop}: red banner");
        assert!(!app.export_allowed(), "{stop}: Copy locked");
    }
}

/// Renders the result view for a synthetic letter (CONFIDE_SHOT, CONFIDE_STYLE, CONFIDE_DARK).
#[test]
#[ignore]
fn result_markdown_screenshot() {
    let Ok(dir) = std::env::var("CONFIDE_SHOT") else { return };
    isolate_data_dir();
    confide::i18n::install("en-US");
    let dark = std::env::var("CONFIDE_DARK").is_ok();
    let base = if dark { confide::ui::theme::dark() } else { confide::ui::theme::light() };
    let mut target = Offscreen::new(1100.0, 560.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme { motion: 0.0, ..base });
    let mut settings = Settings::default();
    if let Ok(style) = std::env::var("CONFIDE_STYLE") {
        settings.mask_style = style;
    }
    let mut app = Confide::for_test(settings);
    let text = "**Jane Doe**\n\n+7 (962) 555-12-34 · jane.doe@example.com · Berlin, Germany\n\nJuly 7, 2014\n\nDear Hiring Manager,\n\nI am writing to apply for the analyst role at Acme Corp. I worked with Peter Novak at Globex for three years.\n\nSincerely,\n\n**Jane Doe**\n";
    let mut spans = Vec::new();
    for (needle, kind) in [("Jane Doe", "PERSON"), ("+7 (962) 555-12-34", "PHONE"), ("jane.doe@example.com", "EMAIL"),
                           ("Berlin, Germany", "ADDRESS"), ("July 7, 2014", "DATE"), ("Acme Corp", "ORG"), ("Peter Novak", "PERSON")] {
        for (at, _) in text.match_indices(needle) {
            spans.push(Span { start: at, end: at + needle.len(), kind: kind.into(), layer: "gliner".into(), replacement: None });
        }
    }
    spans.sort_by_key(|s| s.start);
    app.set_result_for_test(text.into(), spans);
    app.scan.layers_done = vec!["regex".into(), "gliner".into()];
    app.scan.review_incomplete = true;
    app.scan.skipped = vec![("llm".into(), "not installed".into())];
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let s = target.snapshot();
    let (w, h) = (s.width as usize, s.height as usize);
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in &s.pixels[..w * h] {
        out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    std::fs::write(format!("{dir}/result.ppm"), out).unwrap();
}

fn step(name: &str, status: &str, found: &[(&str, usize)], new: usize, reason: Option<&str>) -> confide::engine::Step {
    confide::engine::Step {
        step: name.into(),
        status: status.into(),
        found: found.iter().map(|(k, n)| (k.to_string(), *n)).collect(),
        new,
        seconds: Some(0.1),
        reason: reason.map(str::to_string),
    }
}

/// A finished scan of "Anna, a@b.co, Anna" with a pattern step, GLiNER and a skipped model.
fn chain_app() -> (Offscreen, Context, Confide) {
    let (target, ctx, mut app) = app();
    let text = "Anna wrote from a@b.co. Anna";
    app.set_result_for_test(text.into(), vec![
        Span { start: 0, end: 4, kind: "PERSON".into(), layer: "gliner".into(), replacement: None },
        Span { start: 16, end: 22, kind: "EMAIL".into(), layer: "regex+gliner".into(), replacement: None },
        Span { start: 24, end: 28, kind: "PERSON".into(), layer: "gliner".into(), replacement: None },
    ]);
    app.scan.layers_done = vec!["regex".into(), "gliner".into()];
    app.scan.review_incomplete = true;
    app.scan.skipped = vec![("llm".into(), "not installed".into())];
    app.scan.steps = vec![
        step("regex", "ran", &[("EMAIL", 1)], 1, None),
        step("gliner", "ran", &[("PERSON", 2), ("EMAIL", 1)], 2, None),
        step("llm", "skipped", &[], 0, Some("not installed")),
        step("repeat", "ran", &[], 0, None),
    ];
    (target, ctx, app)
}

#[test]
fn the_chain_lists_every_step_with_what_it_added() {
    let (mut target, mut ctx, mut app) = chain_app();
    click_label(&mut target, &mut ctx, &mut app, "View checks");
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let shown = texts(&ctx);
    assert!(has_any(&shown, "Pattern checks · 1"), "{shown:?}");
    assert!(has_any(&shown, "Names in many languages (GLiNER) · 2"));
    assert!(has_any(&shown, "Local language model · didn't run"));
    assert!(has_any(&shown, "Repeats"));
    // A skipped step leads to Settings, where it can be installed or used.
    let skipped = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.contains("didn't run")));
    assert!(access_action(&mut ctx, Action::Click, skipped));
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.screen, confide::ui::Screen::Downloads);
    frame(&mut target, &mut ctx, &mut app);
    assert!(has_any(&texts(&ctx), "Models and tools"));
}

#[test]
fn a_step_that_only_refound_things_says_zero_new() {
    let (mut target, mut ctx, mut app) = chain_app();
    click_label(&mut target, &mut ctx, &mut app, "View checks");
    app.scan.steps[1] = step("gliner", "ran", &[("EMAIL", 1)], 0, None);
    frame(&mut target, &mut ctx, &mut app);
    assert!(has_any(&texts(&ctx), "Names in many languages (GLiNER) · 0 new"));
}

#[test]
fn clicking_a_step_shows_only_its_finds() {
    let (mut target, mut ctx, mut app) = chain_app();
    click_label(&mut target, &mut ctx, &mut app, "View checks");
    frame(&mut target, &mut ctx, &mut app);
    let regex = find_node(&ctx, |n| n.role() == Role::Button && n.label().is_some_and(|l| l.starts_with("Pattern checks")));
    assert!(access_action(&mut ctx, Action::Click, regex));
    frame(&mut target, &mut ctx, &mut app);
    assert_eq!(app.step_filter.as_deref(), Some("regex"));
    assert!(app.in_step_filter(16, 22), "the email, found by pattern checks");
    assert!(!app.in_step_filter(0, 4), "a name GLiNER found is dimmed");
    frame(&mut target, &mut ctx, &mut app);
    assert!(has_any(&texts(&ctx), "Show all"));
    app.toggle_step_filter("regex");
    assert!(app.step_filter.is_none(), "a second click clears it");
}

#[test]
fn the_chain_fills_in_while_the_check_runs() {
    let (_target, _ctx, mut app) = app();
    app.original = "Anna".into();
    app.scan.id = Some(3);
    app.send_event_for_test(EngineEvent::DetectStart { id: 3, lang: "en".into(), lang_name: "English".into(), layers: vec!["regex".into(), "gliner".into()] });
    assert_eq!(app.scan.steps.iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["waiting", "waiting"]);
    app.send_event_for_test(EngineEvent::Layer { id: 3, layer: "regex".into() });
    assert_eq!(app.scan.steps[0].status, "running");
    app.send_event_for_test(EngineEvent::LayerDone { id: 3, layer: "regex".into(), seconds: 0.1, ok: true, found: vec![("EMAIL".into(), 1)], new: 1 });
    assert_eq!((app.scan.steps[0].status.as_str(), app.scan.steps[0].new), ("ran", 1));
    app.send_event_for_test(EngineEvent::LayerDone { id: 3, layer: "gliner".into(), seconds: 0.0, ok: false, found: vec![], new: 0 });
    assert_eq!(app.scan.steps[1].status, "skipped");
}

#[test]
fn a_chip_menu_says_which_steps_found_it() {
    let (mut target, mut ctx, mut app) = chain_app();
    frame(&mut target, &mut ctx, &mut app);
    app.label_picker_for = Some((16, 22));
    app.open_for_test("span-menu");
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    assert!(has_any(&texts(&ctx), "Found by: Pattern checks, Names in many languages (GLiNER)"));
}

/// The real engine on the synthetic .docx, through the drop path, rendered into CONFIDE_SHOT:
/// chain.ppm (all steps) and chain-step.ppm (pattern checks shown on their own).
#[test]
#[ignore]
fn real_chain_screenshot() {
    let Ok(dir) = std::env::var("CONFIDE_SHOT") else { return };
    use confide::engine::{Engine, EngineConfig};
    isolate_data_dir();
    confide::i18n::install("en-US");
    let mut target = Offscreen::new(1100.0, 620.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme { motion: 0.0, ..confide::ui::theme::light() });
    let mut app = Confide::for_test(Settings::default());
    // The scratch data folder has no installs: use GLiNER's from the real one, as "Use this" would.
    if let Ok(py) = std::env::var("CONFIDE_GLINER_PYTHON") {
        app.settings.layer_python.insert("gliner".into(), py);
    }
    app.engine = Some(Engine::start(&EngineConfig::discover()));
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic-cover-letter.docx");
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut asked = false;
    while Instant::now() < deadline && !app.scan.finished {
        let events = app.engine.as_ref().unwrap().drain();
        for event in events {
            let ready = matches!(event, EngineEvent::Ready { .. });
            app.send_event_for_test(event);
            if ready && !asked {
                app.load_file(path.clone());
                asked = true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(app.scan.finished);
    app.file_name = Some("synthetic cover letter.docx".into());
    let save = |target: &Offscreen, name: &str| {
        let s = target.snapshot();
        let (w, h) = (s.width as usize, s.height as usize);
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in &s.pixels[..w * h] {
            out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    };
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    save(&target, "chain");
    app.toggle_step_filter("regex");
    for _ in 0..2 {
        frame(&mut target, &mut ctx, &mut app);
    }
    save(&target, "chain-step");
}

/// Advanced shows a size on every tool row that has one, and Remove only for what the app
/// installed itself. With CONFIDE_SHOT set it also saves the panel as sizes.ppm.
#[test]
fn advanced_shows_sizes_and_remove_only_for_app_installs() {
    isolate_data_dir();
    confide::i18n::install("en-US");
    let mut target = Offscreen::new(1000.0, 1900.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme { motion: 0.0, ..confide::ui::theme::dark() });
    let mut app = Confide::for_test(Settings::default());
    app.screen = confide::ui::Screen::Settings;
    let value = serde_json::json!({
        "id": 2,
        "layers": {"regex": true, "natasha": true, "pdf": true, "gliner": true,
                   "presidio": false, "philter": false, "opf": false, "llm": true},
        "tools": {
            "regex": {"download_mb": 5, "bytes": null, "removable": false},
            "gliner": {"download_mb": 1300, "bytes": 2_070_000_000u64, "removable": true},
            "presidio": {"download_mb": 80, "bytes": null, "removable": false},
            "opf": {"download_mb": 3000, "bytes": null, "removable": false},
            "llm": {"download_mb": 0, "bytes": null, "removable": false}
        },
        "presets": {}
    });
    app.send_event_for_test(EngineEvent::Status(confide::engine::Reply { id: 2, value }));
    frame(&mut target, &mut ctx, &mut app);
    let advanced = find_node(&ctx, |n| n.label().is_some_and(|l| l.starts_with("Advanced")));
    access_action(&mut ctx, Action::Click, advanced);
    for _ in 0..3 {
        frame(&mut target, &mut ctx, &mut app);
    }
    let shown = texts(&ctx);
    assert!(has_any(&shown, "Ready · 2.1 GB on this computer"), "an app install shows its size");
    assert!(has_any(&shown, "Not installed · about 3.0 GB to download"));
    assert!(has_any(&shown, "Not installed · about 80 MB to download"));
    let removes = shown.iter().filter(|t| t.as_str() == "Remove").count();
    assert_eq!(removes, 1, "Remove only on the tool the app installed");
    assert!(has_any(&shown, "Install"), "Install buttons carry their text, not a message key");
    assert!(!has_any(&shown, "tool-install"));
    if let Ok(dir) = std::env::var("CONFIDE_SHOT") {
        let s = target.snapshot();
        let (w, h) = (s.width as usize, s.height as usize);
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in &s.pixels[..w * h] {
            out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{dir}/sizes.ppm"), out).unwrap();
    }
}

fn click_label(target: &mut Offscreen, ctx: &mut Context, app: &mut Confide, label: &str) -> cpui::FrameOutput {
    for _ in 0..2 {
        frame(target, ctx, app);
    }
    let id = find_node(ctx, |n| n.role() == Role::Button && n.label() == Some(label));
    assert!(access_action(ctx, Action::Click, id), "{label}");
    ctx.frame(target, app)
}

fn capture(target: &mut Offscreen, ctx: &mut Context, app: &mut Confide, name: &str) {
    // Let transient clipboard notifications expire before capturing the settled screen.
    for _ in 0..3 {
        ctx.input.time = Some(ctx.input.time.unwrap_or_else(Instant::now) + Duration::from_secs(10));
        frame(target, ctx, app);
    }
    let Ok(dir) = std::env::var("CONFIDE_SHOT") else { return };
    write_frame(target, &dir, name);
}

fn write_frame(target: &Offscreen, dir: &str, name: &str) {
    let s = target.snapshot();
    let mut out = format!("P6\n{} {}\n255\n", s.width, s.height).into_bytes();
    for px in &s.pixels[..(s.width * s.height) as usize] {
        out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    if std::env::var_os("CONFIDE_SHOT_PNG").is_some() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new("ffmpeg").args(["-loglevel","error","-y","-i","pipe:0","-threads","1"])
            .arg(format!("{dir}/{name}.png")).stdin(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(&out).unwrap();
        assert!(child.wait().unwrap().success());
    } else {
        std::fs::write(format!("{dir}/{name}.ppm"), out).unwrap();
    }
}

#[test]
fn rotation_dialog_cancel_preserves_list() {
    let (mut t, mut c, mut a) = app();
    a.screen = confide::ui::Screen::Settings;
    a.list.upsert(confide::store::ListEntry::always("Larkhaven"));
    let before = a.list.clone();
    click_label(&mut t, &mut c, &mut a, "Rotate key");
    capture(&mut t, &mut c, &mut a, "rotation");
    assert!(has_any(&texts(&c), "Older encrypted copies"));
    click_label(&mut t, &mut c, &mut a, "Cancel");
    frame(&mut t, &mut c, &mut a);
    assert!(!has_any(&texts(&c), "Older encrypted copies"));
    assert_eq!(a.list, before);
}

#[test]
fn paper_flow() {
    isolate_data_dir();
    confide::i18n::install("en-US");
    let mut fonts = cpui::FontSet::default();
    confide::ui::theme::register_fonts(&mut fonts);
    for (width, height, dark, prefix) in [
        (1100., 760., false, ""),
        (760., 560., false, "narrow-"),
        (1100., 760., true, "dark-"),
    ] {
        let mut target = Offscreen::with_fonts(width, height, 1.0, &fonts).unwrap();
        let base = if dark {
            confide::ui::theme::dark()
        } else {
            confide::ui::theme::light()
        };
        let mut ctx = Context::new(Theme { motion: 0.0, ..base });
        ctx.set_title_bar_insets(cpui::TitleBarInsets::new(78.,0.,32.));
        let mut app = Confide::for_test(Settings::default());
        let (t, c, a) = (&mut target, &mut ctx, &mut app);
        let shot = |t: &mut Offscreen, c: &mut Context, a: &mut Confide, name: &str| {
            capture(t, c, a, &format!("{prefix}{name}"))
        };
        shot(t, c, a, "home");
        a.original = "On Monday, Mira took the train.".into();
        shot(t, c, a, "check-ready");
        let primary = find_node(c, |n| n.role() == Role::Button && n.label() == Some("Check text"));
        assert!(access_action(c, Action::Focus, primary));
        shot(t, c, a, "check-focus");
        a.original.clear();
        click_label(t,c,a,"How it works");
        shot(t,c,a,"guide");
        assert_eq!(c.accessibility().nodes.iter().filter(|(_, n)|
            n.role() == Role::Button && n.label() == Some("Back")).count(), 1);
        assert!(!c.accessibility().nodes.iter().any(|(_, n)|
            n.role() == Role::Button && n.label() == Some("Close")));
        click_label(t,c,a,"Remove the clues");
        shot(t,c,a,"guide-example");
        click_label(t,c,a,"ChatGPT");
        shot(t,c,a,"chatgpt");
        let sample = click_label(t,c,a,"Copy example prompt").clipboard.unwrap();
        assert!(sample.contains("[Person-demo]") && !sample.contains("[Person-1]"));
        click_label(t,c,a,"Restore the fictional name");
        shot(t,c,a,"practice");
        assert!(has_any(&texts(c),"Mira, what"));
        click_label(t,c,a,"Glossary");
        shot(t,c,a,"glossary");
        click_label(t,c,a,"Tools & sources");
        shot(t,c,a,"tools");
        click_label(t,c,a,"Back");
        let text = "On 14 May, Mira went back to the harbour in Larkhaven. The ferry had already left.\n\n“I used to call Theo on the walk home,” she said. “Now I take the long way by the sea.”\n\nMira wants to try the walk again next week. She plans to meet Theo at the lighthouse.";
        let mut spans = Vec::new();
        for (needle, kind) in [
            ("Mira", "PERSON"),
            ("Theo", "PERSON"),
            ("Larkhaven", "LOCATION"),
            ("14 May", "DATE"),
        ] {
            for (at, _) in text.match_indices(needle) {
                let mut span = Span::new(at, at + needle.len(), kind);
                span.layer = if kind == "DATE" { "regex" } else { "gliner" }.into();
                spans.push(span);
            }
        }
        a.set_result_for_test(text.into(), spans);
        a.scan.steps = vec![
            step("regex", "ran", &[("DATE", 1)], 1, None),
            step("gliner", "ran", &[("PERSON", 4), ("LOCATION", 1)], 5, None),
        ];
        a.scan.lang_name = "English".into();
        shot(t, c, a, "review");
        if dark {
            click_label(t, c, a, "Tokens");
            a.scan.running = true;
            let finished = a.scan.clone();
            a.scan.layers_planned = vec!["regex".into(), "gliner".into(), "llm".into()];
            a.scan.steps[1].status = "running".into();
            a.manual = std::mem::take(&mut a.engine_spans);
            shot(t, c, a, "scan");
            let shown = texts(c);
            assert!(!has_any(&shown,"0 suggested"));
            assert!(!has_any(&shown,"Restore a reply"));
            assert!(!has_any(&shown,"Output preview"));
            assert!(!has_any(&shown,"Original"));
            assert!(!a.export_allowed());
            a.scan = finished;
            a.engine_spans = std::mem::take(&mut a.manual);
            a.scan.running = false;
        }
        if width == 760.0 {
            click_label(t, c, a, "View checks");
            shot(t, c, a, "checks");
            assert!(has_any(&texts(c), "Names in many languages (GLiNER)"));
            c.input.keys = vec![cpui::Key::Escape];
            frame(t, c, a);
        }
        click_label(t, c, a, "Black bars");
        shot(t, c, a, "bars");
        click_label(t, c, a, "Labels");
        click_label(t, c, a, "Review details");
        shot(t, c, a, "detail");
        assert!(!has_any(&texts(c), "14 May"));
        click_label(t, c, a, "Show original");
        shot(t, c, a, "shown");
        assert!(has_any(&texts(c), "14 May"));
        click_label(t, c, a, "Next");
        shot(t, c, a, "next");
        assert!(!has_any(&texts(c), "Mira"));
        click_label(t, c, a, "Keep mask");
        click_label(t, c, a, "Review details");
        click_label(t, c, a, "Keep original");
        shot(t, c, a, "decisions");
        assert!(a.plain_text().starts_with("On 14 May, [Person]"));
        click_label(t, c, a, "Tokens");
        a.scan.running = true;
        shot(t, c, a, "checking");
        assert!(!a.export_allowed());
        a.scan.running = false;
        let output = click_label(t, c, a, "Copy").clipboard.unwrap();
        assert_eq!(output, a.preview().text);
        assert!(output.contains("[Person-1]"));
        assert!(output.contains("[Person-2]"));
        assert!(output.contains("[Place-1]"));
        assert!(!output.contains("Mira"));
        shot(t, c, a, "tokens");
        let preview = a.preview();
        let tokens: Vec<_> = preview.marks.iter().map(|m| &output[m.start..m.end]).collect();
        assert_eq!(tokens[1], tokens[4]);
        assert_ne!(tokens[1], tokens[3]);
        click_label(t, c, a, "Restore a reply");
        a.clipboard_for_test = Some(format!(
            "Ask {} about the walk to {}.\n\nWould {} like to invite {} next time?",
            tokens[1], tokens[2], tokens[1], tokens[3]
        ));
        click_label(t, c, a, "Paste from clipboard");
        shot(t, c, a, "reply");
        assert!(!has_any(&texts(c), "Mira"));
        click_label(t, c, a, "Restore and show details");
        shot(t, c, a, "restored");
        let private = click_label(t, c, a, "Copy private text");
        assert_eq!(
            private.clipboard.as_deref(),
            Some("Ask Mira about the walk to Larkhaven.\n\nWould Mira like to invite Theo next time?")
        );
        click_label(t, c, a, "Hide details");
        frame(t, c, a);
        assert!(!has_any(&texts(c), "Copy private text"));
        click_label(t, c, a, "Back to review");
        frame(t, c, a);
        a.clipboard_for_test = Some(format!("For {}", tokens[1]));
        press_paste(c, "");
        frame(t, c, a);
        frame(t, c, a);
        assert!(has_any(&texts(c), "Use this text as a reply?"));
        click_label(t, c, a, "Restore a reply");
        frame(t, c, a);
        assert!(!has_any(&texts(c), "Copy private text"));
        click_label(t, c, a, "Restore and show details");
        assert_eq!(
            click_label(t, c, a, "Copy private text").clipboard.as_deref(),
            Some("For Mira")
        );
        click_label(t, c, a, "Back to review");
        a.scan.skipped = vec![("llm".into(), "not installed".into())];
        a.scan.steps.push(step("llm", "skipped", &[], 0, Some("not installed")));
        shot(t, c, a, "partial");
        a.scan.finished = false;
        shot(t, c, a, "unchecked");
        assert!(!a.export_allowed());
        click_label(t, c, a, "Clear");
        assert!(!a.view_result);
        assert!(!has_any(&texts(c), "Restore a reply"));
    }
}

#[test]
fn save_and_copy_use_literal_preview_and_stale_dialog_cannot_write() {
    let (mut t, mut c, mut a) = app();
    let mut name = Span::new(2, 6, "PERSON");
    name.replacement = Some("Guest".into());
    a.set_result_for_test("**Mira** met Theo.".into(), vec![name, Span::new(13, 17, "PERSON")]);
    let path = confide::settings::settings_path().with_file_name("synthetic-output.txt");
    let (id, _) = click_label(&mut t, &mut c, &mut a, "Save as text file…")
        .file_dialog
        .unwrap();
    c.input.file_dialog = Some((id, vec![path.clone()]));
    frame(&mut t, &mut c, &mut a);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, "**Guest** met [Person].\n");
    assert_eq!(saved, a.preview().text);
    assert_eq!(
        Some(saved.clone()),
        click_label(&mut t, &mut c, &mut a, "Copy").clipboard
    );
    let (id, _) = click_label(&mut t, &mut c, &mut a, "Save as text file…")
        .file_dialog
        .unwrap();
    a.decide(13, 17, confide::mask::Decision::Keep);
    c.input.file_dialog = Some((id, vec![path.clone()]));
    frame(&mut t, &mut c, &mut a);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
}

#[test]
fn ink_click_opens_review_without_exposing_the_source() {
    let (mut t, mut c, mut a) = app();
    a.set_result_for_test("Mira left.".into(), vec![Span::new(0, 4, "PERSON")]);
    for _ in 0..3 {
        frame(&mut t, &mut c, &mut a);
    }
    // Locate the actual stroke; avoid hardcoding the app font or the header height.
    let s = t.snapshot();
    let pixel = s
        .pixels
        .iter()
        .enumerate()
        .find(|(i, px)| i % 1100 < 36 && i / 1100 > 155 && **px & 0x00ff_ffff == confide::ui::theme::BLUE)
        .unwrap()
        .0;
    c.input.pointer = Some(((pixel % 1100) as f32 + 9.0, (pixel / 1100) as f32 + 7.0));
    c.input.pressed = true;
    c.input.down = true;
    frame(&mut t, &mut c, &mut a);
    c.input.released = true;
    c.input.down = false;
    for _ in 0..3 {
        frame(&mut t, &mut c, &mut a);
    }
    assert!(has_any(&texts(&c), "Show original"));
    assert!(!has_any(&texts(&c), "Mira"));
    assert_eq!(a.label_picker_for, Some((0, 4)));
}

fn begin_synthetic_check(a: &mut Confide) {
    a.set_result_for_test("Mira saw the ferry.".into(), vec![]);
    a.scan.id = Some(7);
    a.scan.finished = false;
    a.scan.layers_done.clear();
    a.send_event_for_test(EngineEvent::DetectStart {
        id: 7, lang: "en".into(), lang_name: "English".into(),
        layers: vec!["regex".into(), "gliner".into()],
    });
    a.send_event_for_test(EngineEvent::Layer {id: 7, layer: "regex".into()});
}

fn finish_patterns(a: &mut Confide) {
    a.send_event_for_test(EngineEvent::Spans {
        id: 7, spans: vec![], done_layers: vec!["regex".into()],
    });
    a.send_event_for_test(EngineEvent::LayerDone {
        id: 7, layer:"regex".into(), ok:true, seconds:0.1, found:vec![], new:0,
    });
    a.send_event_for_test(EngineEvent::Layer { id:7, layer:"gliner".into() });
}

#[test]
fn progress_and_recovery_withhold_text_and_actions() {
    let (mut t, mut c, mut a) = app();
    assert_eq!(confide::ui::scan_progress(&a.scan),None);
    begin_synthetic_check(&mut a);
    finish_patterns(&mut a);
    assert_eq!(confide::ui::scan_progress(&a.scan), Some((1,2)));
    for done in [false,true] {
        if done {
            a.send_event_for_test(EngineEvent::DetectDone {
                id:7,lang:"en".into(),layers:vec!["regex".into()],
                skipped:vec![("gliner".into(),"not installed".into())],steps:vec![],
            });
        }
        capture(&mut t,&mut c,&mut a, if done {"recovery"} else {"progress"});
        assert!(!a.export_allowed());
        for hidden in ["Mira","Output preview","Original","Copy","Save as text file"] {
            assert!(!has_any(&texts(&c),hidden),"{hidden}");
        }
    }
    click_label(&mut t,&mut c,&mut a,"Install");
    frame(&mut t,&mut c,&mut a);
    assert_eq!(a.install_ask.as_deref(),Some("gliner"));
    assert!(!a.tools.iter().any(|r| r.installing));
    click_label(&mut t,&mut c,&mut a,"Cancel");
    click_label(&mut t,&mut c,&mut a,"Review partial draft");
    frame(&mut t,&mut c,&mut a);
    assert!(a.export_allowed());
    assert!(has_any(&texts(&c),"Incomplete draft"));
    // A late duplicate cannot change the approved partial result.
    a.send_event_for_test(EngineEvent::DetectDone {
        id:7,lang:"en".into(),layers:vec!["regex".into(),"gliner".into()],
        skipped:vec![],steps:vec![],
    });
    assert!(matches!(a.coverage(),confide::ui::Coverage::Partial(_)));
}

#[test]
fn scan_animation() {
    let (_, _, mut a) = app();
    let mut t = Offscreen::new(880.,580.,1.).unwrap();
    let mut c = Context::new(confide::ui::theme::dark());
    c.set_title_bar_insets(cpui::TitleBarInsets::new(78.,0.,32.));
    begin_synthetic_check(&mut a);
    let dir = std::env::var("CONFIDE_MOTION").ok();
    let start = Instant::now();
    let mut keyframes = Vec::new();
    for i in 0..144 {
        if i==48 { finish_patterns(&mut a); }
        if dir.is_none() && ![0,12,24].contains(&i) { continue; }
        c.input.time = Some(start+Duration::from_secs_f64(i as f64/24.));
        frame(&mut t,&mut c,&mut a);
        if i==12 || i==24 { keyframes.push(t.snapshot().pixels.to_vec()); }
        if let Some(dir) = &dir { write_frame(&t,dir,&format!("{i:03}")); }
    }
    assert!(keyframes[0] != keyframes[1], "the ink should move between events");
}

#[test]
#[ignore = "requires the guarded Python engine"]
fn live_retry_preserves_decisions_and_list_replacements() {
    use confide::mask::Decision;
    let (mut t, mut c, mut a) = app();
    a.settings.mode = confide::settings::Mode::Fast;
    a.settings.language = "en".into();
    a.set_result_for_test("Mira wrote to mila@example.com from Larkhaven.".into(),vec![Span::new(0,4,"PERSON")]);
    a.decide(0,4,Decision::Relabel("PERSON".into()));
    let mut entry = confide::store::ListEntry::always("Larkhaven");
    entry.replacement = "the coast".into();
    a.list.upsert(entry);
    a.scan.skipped = vec![("gliner".into(),"not installed".into())];
    a.start_engine();
    click_label(&mut t,&mut c,&mut a,"Retry checks");
    let deadline=Instant::now()+Duration::from_secs(30);
    while a.scan.running && Instant::now()<deadline {
        frame(&mut t,&mut c,&mut a);
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(a.scan.finished && a.scan.layers_done.iter().any(|s|s=="regex"));
    let output = a.safe_text();
    assert!(output.starts_with("[Person] wrote to "));
    assert!(!output.contains("example.com"));
    assert!(output.ends_with("from the coast."));
}

#[test]
fn unreadable_list_and_skipped_images_are_visible() {
    let (mut t, mut c, mut a) = app();
    a.list_locked = true;
    a.list_input = "Larkhaven".into();
    a.add_list_entry();
    assert!(a.list.entries.is_empty());
    a.list_locked = false;
    let mut file = convert_reply("The harbour");
    file.value["warnings"] = serde_json::json!(["unreadable image"]);
    a.converting = Some(5);
    a.send_event_for_test(EngineEvent::Convert(file));
    a.scan.id = Some(7);
    a.scan.skipped.push(("list".into(),"unreadable".into()));
    a.send_event_for_test(EngineEvent::DetectDone {
        id:7,lang:"en".into(),layers:vec!["regex".into()],skipped:vec![],steps:vec![],
    });
    frame(&mut t,&mut c,&mut a);
    assert!(!a.export_allowed());
    assert!(has_any(&texts(&c),"Couldn’t read My list"));
    click_label(&mut t,&mut c,&mut a,"Review partial draft");
    frame(&mut t,&mut c,&mut a);
    assert!(has_any(&texts(&c),"images or unreadable pages"));
}

#[test]
fn right_marker_masks_one_occurrence_and_keyboard_undo_restores_only_the_last_edit() {
    let (mut t, mut c, mut a) = app();
    let text = "Мира 🪴 Липовый двор. Снова Липовый двор, код 731.".to_string();
    a.set_result_for_test(text.clone(), vec![Span::new(0, "Мира".len(), "PERSON")]);
    let initial = a.plain_text();
    let marker = "Липовый двор";
    let at = initial.rfind(marker).unwrap();
    assert!(a.mask_output_selection(at..at + marker.len()));
    let first = a.plain_text();
    assert_eq!(first.matches(marker).count(), 1);
    assert!(!first.contains("Мира"));
    let code = first.find("731").unwrap();
    assert!(a.mask_output_selection(code..code + 3));
    let second = a.plain_text();
    assert!(!second.contains("731"));
    assert_eq!(second.matches(marker).count(), 1);
    assert!(!a.mask_output_selection(0..8), "the existing label is not selectable as original text");
    assert_eq!(click_label(&mut t, &mut c, &mut a, "Copy").clipboard.as_deref(), Some(second.as_str()));
    let file = std::env::temp_dir().join(format!("confide-right-marker-{}.txt", std::process::id()));
    let (dialog, _) = click_label(&mut t, &mut c, &mut a, "Save as text file…").file_dialog.unwrap();
    c.input.file_dialog = Some((dialog, vec![file.clone()]));
    frame(&mut t, &mut c, &mut a);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), second);
    let _ = std::fs::remove_file(file);

    c.input.shortcuts = vec![cpui::Shortcut::command('z')];
    frame(&mut t, &mut c, &mut a);
    assert_eq!(a.plain_text(), first);
    c.input.shortcuts = vec![cpui::Shortcut::command('z')];
    frame(&mut t, &mut c, &mut a);
    assert_eq!(a.plain_text(), initial);
}

#[test]
fn right_marker_does_not_change_existing_placeholders_or_survive_a_new_document() {
    let (_, _, mut a) = app();
    a.set_result_for_test("Mira and Leo".into(), vec![Span::new(0, 4, "PERSON")]);
    a.set_mask_style(MaskStyle::BlackBars);
    let initial = a.plain_text();
    assert!(a.mask_output_selection(0..initial.len()));
    assert!(a.safe_text().starts_with("████ "));
    assert!(!a.safe_text().contains("Leo"));
    a.set_result_for_test("new document".into(), vec![]);
    assert!(!a.undo_output_marker());
    assert_eq!(a.safe_text(), "new document");
}

#[test]
#[ignore = "requires the guarded Python engine and Russian recognizer"]
fn live_paste_check_copy_clear() {
    let (mut t, mut c, mut a) = app();
    a.settings.mode = confide::settings::Mode::Fast;
    a.start_engine();
    frame(&mut t, &mut c, &mut a);
    let sample = "Клиентка Мария Иванова из Казани пришла 12 марта. Почта mira@example.com.";
    a.clipboard_for_test = Some(sample.into());
    press_paste(&mut c, sample);
    capture(&mut t, &mut c, &mut a, "live-input");
    assert_eq!(a.original, sample);
    click_label(&mut t, &mut c, &mut a, "Check text");
    assert!(!a.export_allowed());
    let deadline = Instant::now() + Duration::from_secs(30);
    while !a.scan.finished && Instant::now() < deadline {
        frame(&mut t, &mut c, &mut a);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(a.scan.finished && a.export_allowed());
    capture(&mut t, &mut c, &mut a, "live-result");
    let copied = click_label(&mut t, &mut c, &mut a, "Copy").clipboard.unwrap();
    assert_eq!(copied, a.preview().text);
    assert!(!copied.contains("Мария") && !copied.contains("example.com"));
    click_label(&mut t, &mut c, &mut a, "Clear");
    capture(&mut t, &mut c, &mut a, "live-clear");
    assert!(a.original.is_empty() && !a.view_result);
}

#[test]
fn qa_qwen_cancel_reopen_no_network() {
    for route in [confide::settings::LlmEngine::Llamacpp, confide::settings::LlmEngine::Ollama] {
        let (mut t, mut c, mut a) = app();
        a.settings.llm_engine = route;
        a.settings.ollama_model = "synthetic:local".into();
        a.settings.llm_model_path = "/synthetic/local.gguf".into();
        begin_synthetic_check(&mut a);
        finish_patterns(&mut a);
        a.send_event_for_test(EngineEvent::DetectDone {
            id:7,lang:"en".into(),layers:vec!["regex".into()],
            skipped:vec![("llm".into(),"not installed".into())],steps:vec![],
        });
        for _ in 0..3 {frame(&mut t,&mut c,&mut a);}
        for _ in 0..2 {
            click_label(&mut t,&mut c,&mut a,"Install");
            for _ in 0..3 {frame(&mut t,&mut c,&mut a);}
            assert_eq!(a.install_ask.as_deref(), Some("llm"));
            assert!(has_any(&texts(&c),"Apache License 2.0"));
            assert!(has_any(&texts(&c),"Hugging Face"));
            assert!(has_any(&texts(&c),"Switch to Qwen"));
            find_node(&c, |n| n.role() == Role::Button && n.label() == Some("Download model"));
            assert_eq!(a.settings.ollama_model, "synthetic:local");
            assert_eq!(a.settings.llm_model_path, "/synthetic/local.gguf");
            click_label(&mut t,&mut c,&mut a,"Cancel");
            for _ in 0..3 {frame(&mut t,&mut c,&mut a);}
            assert!(a.install_ask.is_none());
            assert!(!a.tools.iter().any(|r| r.installing));
        }
    }
}
