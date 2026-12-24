//! A local field guide. Examples are fixed fictional strings. Guide links use
//! only a static destination and open in a separate browser on explicit click.
use super::{theme, Confide};
use cpui::{t, Side, Ui};

pub(super) fn show(app: &mut Confide, ui: &mut Ui<'_>) {
    let (width, height) = ui.window_size();
    let compact = width < 900.;
    ui.sheet("how-it-works")
        .side(Side::Bottom)
        .size(height - 52.)
        .children(|ui| {
            let page = navigation(ui, compact);
            columns(app, ui, page, compact);
        });
}

fn navigation(ui: &mut Ui<'_>, compact: bool) -> usize {
    let mut page = ui.local("guide-page", || Some(0usize));
    let previous = page;
    ui.row().w_fill().items_center().gap(10.).children(|ui| {
        ui.text(t!("how-title"))
            .text_size(if compact { 19. } else { 26. })
            .font_bold();
        ui.spacer();
        let tabs = ui.toggle_group(&mut page).outline();
        let tabs = if compact { tabs.small() } else { tabs };
        tabs.children(|g| {
            g.item(0, t!("guide-start"));
            g.item(1, "ChatGPT");
            g.item(2, t!("guide-glossary"));
            g.item(3, t!("guide-tools"));
        });
        if theme::back_button(ui, &t!("back").to_string()) {
            ui.close_dialog("how-it-works");
        }
    });
    page = page.or(previous);
    ui.local_mut("guide-page", || Some(0usize), |state| *state = page);
    ui.separator();
    page.unwrap_or_default()
}

fn columns(app: &mut Confide, ui: &mut Ui<'_>, page: usize, compact: bool) {
    ui.key(("chapter", page), |ui| {
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().items_center().children(|ui| {
                ui.row()
                    .w_fill()
                    .max_w(1060.)
                    .items_start()
                    .gap(if compact { 18. } else { 34. })
                    .px(if compact { 2. } else { 14. })
                    .py(6.)
                    .children(|ui| {
                        let paper = theme::sheet(&ui.theme());
                        for side in [0, 1] {
                            let mut col = ui.column().w_fill().gap(if compact { 13. } else { 18. });
                            if side == 1 && page < 2 {
                                col = col.bg(paper).p(if compact { 14. } else { 23. });
                            } else if page < 2 {
                                col = col.pt(if compact { 14. } else { 23. });
                            }
                            col.children(|ui| chapter(app, ui, page, side));
                        }
                    });
            });
        });
    });
}

fn chapter(app: &mut Confide, ui: &mut Ui<'_>, page: usize, side: usize) {
    match (page, side) {
        (0, 0) => {
            heading(ui, "guide-process");
            for i in 1..=4 {
                entry(
                    ui,
                    &format!("how-step-{i}-title"),
                    &format!("how-step-{i}-body"),
                );
            }
        }
        (0, _) => example(ui),
        (1, 0) => {
            heading(ui, "chat-title");
            for i in 1..=3 {
                entry(ui, &format!("chat-{i}"), &format!("chat-body-{i}"));
            }
            site(app, ui, "ChatGPT", "https://chatgpt.com/");
            site(
                app,
                ui,
                "OpenAI · Temporary Chat",
                "https://help.openai.com/en/articles/8914046-temporary-chat-in-chatgpt",
            );
        }
        (1, _) => {
            heading(ui, "chat-example");
            ui.text(t!("chat-prompt")).text_size(17.).w_fill();
            if ui.button(t!("copy-sample")).primary().small().clicked() {
                ui.copy_text(t!("chat-prompt").to_string());
                app.toast = Some(t!("sample-copied").to_string());
            }
            let mut restored = ui.local("example-restored", || false);
            entry(
                ui,
                "chat-answer",
                if restored {
                    "chat-restored"
                } else {
                    "chat-answer-body"
                },
            );
            if ui
                .button(if restored {
                    t!("chat-mask")
                } else {
                    t!("chat-restore")
                })
                .small()
                .outline()
                .clicked()
            {
                restored = !restored;
            }
            ui.local_mut("example-restored", || false, |state| *state = restored);
            entry(ui, "chat-private", "chat-private-body");
        }
        (2, _) => {
            heading(
                ui,
                if side == 0 {
                    "terms-privacy"
                } else {
                    "terms-review"
                },
            );
            for i in 1 + side * 5..=5 + side * 5 {
                entry(ui, &format!("term-{i}"), &format!("def-{i}"));
            }
        }
        (_, 0) => {
            heading(ui, "tools-detectors");
            paragraph(ui, "tools-note");
            for (name, url, desc) in DETECTORS {
                resource(app, ui, name, url, desc);
            }
        }
        _ => {
            heading(ui, "tools-reading");
            paragraph(ui, "browser-note");
            for (name, url, desc) in READING {
                resource(app, ui, name, url, desc);
            }
        }
    }
}

fn heading(ui: &mut Ui<'_>, id: &str) {
    let ink = theme::ink(&ui.theme());
    let size = if ui.window_size().0 < 900. { 24. } else { 31. };
    let font = theme::reading_font(size);
    ui.text(t!(id))
        .font(font.kind)
        .text_size(size)
        .text_color(ink)
        .w_fill();
}

fn entry(ui: &mut Ui<'_>, title: &str, body: &str) {
    ui.column().w_fill().gap(4.).children(|ui| {
        ui.text(t!(title)).font_semibold().w_fill();
        paragraph(ui, body);
    });
}

fn paragraph(ui: &mut Ui<'_>, id: &str) {
    let size = if ui.window_size().0 < 900. { 13. } else { 15. };
    ui.text(t!(id)).text_size(size).muted().w_fill();
}

fn example(ui: &mut Ui<'_>) {
    heading(ui, "guide-why");
    let mut minimal = ui.local("trim-example", || false);
    let ink = theme::ink(&ui.theme());
    ui.text(if minimal {
        t!("guide-less")
    } else {
        t!("guide-clue")
    })
    .font(theme::reading_font(22.).kind)
    .text_size(22.)
    .text_color(ink)
    .w_fill();
    paragraph(
        ui,
        if minimal {
            "guide-lesson"
        } else {
            "guide-risk"
        },
    );
    if ui
        .button(if minimal {
            t!("guide-undo")
        } else {
            t!("guide-trim")
        })
        .outline()
        .small()
        .clicked()
    {
        minimal = !minimal;
    }
    ui.local_mut("trim-example", || false, |state| *state = minimal);
    entry(ui, "cannot-title", "cannot-3");
    entry(ui, "guide-files", "guide-formats");
}

type Resource = (&'static str, &'static str, &'static str);
const DETECTORS: &[Resource] = &[
    (
        "phonenumbers",
        "https://github.com/daviddrysdale/python-phonenumbers",
        "tool-phone",
    ),
    (
        "Natasha",
        "https://github.com/natasha/natasha",
        "tool-natasha",
    ),
    (
        "GLiNER",
        "https://huggingface.co/urchade/gliner_multi_pii-v1",
        "tool-gliner",
    ),
    (
        "Presidio",
        "https://github.com/microsoft/presidio",
        "tool-presidio",
    ),
    (
        "Philter",
        "https://github.com/SironaMedical/philter-lite",
        "tool-philter",
    ),
    (
        "OpenAI Privacy Filter",
        "https://huggingface.co/openai/privacy-filter",
        "tool-opf",
    ),
];
const READING: &[Resource] = &[
    (
        "llama.cpp",
        "https://github.com/ggml-org/llama.cpp",
        "tool-llama",
    ),
    ("Ollama", "https://ollama.com/", "tool-ollama"),
    (
        "Apple Foundation Models",
        "https://developer.apple.com/documentation/foundationmodels",
        "tool-apple",
    ),
    (
        "CONFIDE",
        "https://github.com/glebis/confide",
        "tool-confide",
    ),
    (
        "NIST SP 800-188",
        "https://csrc.nist.gov/pubs/sp/800/188/final",
        "tool-nist",
    ),
    (
        "ChatGPT · Data Controls",
        "https://help.openai.com/en/articles/7730893-data-controls-faq",
        "tool-chat",
    ),
];

fn resource(app: &mut Confide, ui: &mut Ui<'_>, name: &str, url: &'static str, desc: &str) {
    ui.column().gap(2.).w_fill().children(|ui| {
        site(app, ui, name, url);
        paragraph(ui, desc);
    });
}

pub(super) fn site(app: &mut Confide, ui: &mut Ui<'_>, name: &str, url: &'static str) {
    if ui
        .button(format!("{name} ↗"))
        .link()
        .small()
        .tooltip(url)
        .clicked()
    {
        #[cfg(target_os = "macos")]
        let mut cmd = std::process::Command::new("/usr/bin/open");
        #[cfg(target_os = "windows")]
        let mut cmd = std::process::Command::new("explorer.exe");
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let mut cmd = std::process::Command::new("xdg-open");
        match cmd.arg(url).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(_) => app.toast = Some(t!("link-error").to_string()),
        }
    }
}
