//! Keep locale changes in a separate process. cpui has a process-wide catalogue.
use confide::engine::Step;
use confide::mask::Span;
use confide::settings::{settings_path, Settings, ThemePreference};
use confide::ui::{theme, Confide};
use cpui::accesskit::{Action, ActionRequest, Role, TreeId};
use cpui::{Context, Offscreen, Theme};
use std::time::{Duration, Instant};

struct Window {
    target: Offscreen,
    ctx: Context,
    app: Confide,
    prefix: &'static str,
}

impl Window {
    fn settle(&mut self) {
        for _ in 0..3 {
            self.ctx.input.time =
                Some(self.ctx.input.time.unwrap_or_else(Instant::now) + Duration::from_secs(10));
            self.ctx.frame(&mut self.target, &mut self.app);
        }
    }

    fn click(&mut self, label: &str) -> Option<String> {
        self.activate(label).clipboard
    }

    fn activate(&mut self, label: &str) -> cpui::FrameOutput {
        self.settle();
        let tree = self.ctx.accessibility();
        let id = tree
            .nodes
            .iter()
            .find(|(_, n)| {
                matches!(n.role(), Role::Switch | Role::Button | Role::RadioButton | Role::MenuItem) && n.label() == Some(label)
            })
            .unwrap_or_else(|| panic!("Missing control {label}"))
            .0;
        assert!(self.ctx.accessibility_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None
        }));
        self.ctx.frame(&mut self.target, &mut self.app)
    }

    fn follow_warning(&mut self, prefix: &str) {
        self.settle();
        let tree = self.ctx.accessibility();
        let (id, node) = tree.nodes.iter()
            .find(|(_, n)| n.role() == Role::Link && n.label().is_some_and(|l| l.starts_with(prefix)))
            .expect("warning must be an accessible link");
        let allowed_before = self.app.export_allowed();
        if self.app.scan.finished {
            assert!(self.ctx.accessibility_action(ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node: *id,
                data: None,
            }));
            self.ctx.frame(&mut self.target, &mut self.app);
        } else {
            let r = node.bounds().unwrap();
            for down in [true, false] {
                self.ctx.input.pointer = Some((r.x0 as f32 + 15., r.y0 as f32 + 7.));
                self.ctx.input.pressed = down;
                self.ctx.input.down = down;
                self.ctx.input.released = !down;
                self.ctx.frame(&mut self.target, &mut self.app);
            }
            self.ctx.input.pointer = None;
            self.settle();
        }
        assert_eq!(self.app.screen, confide::ui::Screen::Downloads);
        self.click("Назад");
        self.settle();
        assert_eq!(self.app.screen, confide::ui::Screen::Home);
        assert_eq!(self.app.export_allowed(), allowed_before);
    }

    fn check_languages(&self, role: Role, expected: &[&str]) {
        let tree = self.ctx.accessibility();
        let mut rows: Vec<_> = tree.nodes.iter().filter(|(_, n)| n.role() == role)
            .map(|(_, n)| (n.bounds().unwrap(), n.label().unwrap().trim_end_matches(" ✓")))
            .collect();
        rows.sort_by_key(|(r, _)| (r.y0 as i32, r.x0 as i32));
        if role == Role::MenuItem {
            assert!(rows.iter().all(|(r, _)| r.x0 == rows[0].0.x0));
        }
        assert_eq!(rows.iter().map(|(_, name)| *name).collect::<Vec<_>>(), expected);
    }

    fn check_privacy(&mut self, width: f64, locale: &str) {
        for installing in [false, true] {
            self.app.tools[0].installing = installing;
            self.shot(&format!("{locale}-status-{installing}"));
            let tree = self.ctx.accessibility();
            let network = if installing { "online-badge" } else { "offline-badge" };
            let mut last = 0.0;
            for key in [network, "local-badge", "history-badge", "how-it-works", "settings"] {
                let label = cpui::t!(key).to_string();
                let (_, node) = tree.nodes.iter().find(|(_, n)| {
                    n.role() == Role::Button && n.label() == Some(label.as_str())
                }).unwrap_or_else(|| panic!("missing {label}"));
                let r = node.bounds().unwrap();
                assert!(r.x0 >= last && r.x1 <= width && r.y1 <= 52., "{label}: {r:?}");
                last = r.x1;
            }
        }
        self.app.tools[0].installing = false;
        self.settle();
    }

    fn shot(&mut self, name: &str) {
        self.settle();
        let Ok(dir) = std::env::var("CONFIDE_SHOT") else {
            return;
        };
        let s = self.target.snapshot();
        let mut out = format!("P6\n{} {}\n255\n", s.width, s.height).into_bytes();
        for px in &s.pixels[..(s.width * s.height) as usize] {
            out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{dir}/{}{name}.ppm", self.prefix), out).unwrap();
    }
}

#[test]
fn switch_appearance_and_language_during_review() {
    let dir = std::env::temp_dir().join(format!("confide-appearance-{}", std::process::id()));
    std::env::set_var("CONFIDE_HOME", dir);
    let mut fonts = cpui::FontSet::default();
    theme::register_fonts(&mut fonts);
    for (width, height, prefix) in [(820., 660., "standard-"), (760., 560., "ru-small-"), (1100., 760., "ru-")] {
        confide::i18n::install("en-US");
        let light = Theme {
            motion: 0.,
            ..theme::light()
        };
        let mut ctx = Context::new(light);
        ctx.set_themes(
            light,
            Theme {
                motion: 0.,
                ..theme::dark()
            },
        );
        ctx.set_title_bar_insets(cpui::TitleBarInsets::new(78., 0., 32.));
        ctx.set_system_dark(false);
        ctx.set_appearance(cpui::Appearance::System);
        let mut w = Window {
            target: Offscreen::with_fonts(width, height, 1.0, &fonts).unwrap(),
            ctx,
            prefix,
            app: Confide::new_for_first_run(Settings::default()),
        };
        w.click("Русский");
        w.shot("setup");
        assert!(confide::i18n::agreement_text().contains("ответственность"));
        let presets = ["auto", "*", "de", "en", "es", "fr", "it", "nl", "pl", "pt", "ru", "uk"]
            .map(|code| (code.to_owned(), code.to_owned())).to_vec();
        w.app.language_presets = presets.clone();
        w.app.first_run_step = confide::ui::FirstRunStep::Languages;
        let ru = ["автоопределение", "Английский", "Испанский", "Итальянский", "Немецкий",
            "Нидерландский", "Польский", "Португальский", "Русский", "Украинский",
            "Французский", "Другие языки"];
        let en = ["detect automatically", "Dutch", "English", "French", "German", "Italian",
            "Polish", "Portuguese", "Russian", "Spanish", "Ukrainian", "Other languages"];
        w.shot("languages");
        w.check_languages(Role::RadioButton, &ru);
        w.click("Немецкий");
        w.click("English");
        w.shot("en-languages");
        w.check_languages(Role::RadioButton, &en);
        assert_eq!(w.app.settings.language, "de");
        w.app = Confide::for_test(Settings::default());
        w.app.language_presets = presets.clone();
        w.check_privacy(width as f64, "en");
        w.shot("empty");
        w.click("Language: detect automatically ▾");
        w.shot("menu");
        w.check_languages(Role::MenuItem, &en);
        w.click("French");
        assert_eq!(w.app.settings.language, "fr");
        assert!(w.click("Insert sample text").is_none());
        w.shot("sample");
        assert_eq!(w.app.original, cpui::t!("settings-sample-text").to_string());
        assert!(!w.app.scan.running);
        assert!(!w.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some("Insert sample text")));
        w.app = Confide::for_test(Settings::default());
        let original = "В субботу Лена встретила Антона у причала. Паром уже ушёл.\n\n«Раньше я звонила по дороге домой, а теперь иду вдоль моря».\n\nЛена решила вернуться к маяку через неделю.\n";
        let spans = ["Лена", "Антона"]
            .into_iter()
            .flat_map(|name| original.match_indices(name))
            .map(|(i, name)| Span {
                layer: "natasha".into(),
                ..Span::new(i, i + name.len(), "PERSON")
            })
            .collect();
        w.app.set_result_for_test(original.to_owned(), spans);
        w.app.scan.lang = "ru".into();
        w.app.scan.lang_name = "Russian".into();
        w.app.scan.steps = vec![Step {
            step: "natasha".into(),
            status: "ran".into(),
            new: 3,
            found: vec![("PERSON".into(), 3)],
            ..Step::default()
        }];
        w.app.scan.layers_done = vec!["natasha".into()];
        let detection = w.app.settings.language.clone();
        w.click("Tokens");
        let output = w.click("Copy").unwrap();
        assert!(!output.contains("Лена"));
        w.click("Black bars");
        let masked = w.click("Copy").unwrap();
        assert!(!masked.contains("Лена"));
        w.shot("source-hidden");
        w.click("Show original");
        w.shot("source-revealed");
        assert_eq!(w.click("Copy").unwrap(), masked, "revealing source must not change export");
        w.click("Hide original");
        assert_eq!(w.click("Copy").unwrap(), masked);
        w.click("Tokens");
        w.click("Switch to dark mode");
        w.settle();
        assert!(w.ctx.theme().is_dark());
        assert_eq!(
            Settings::load(&settings_path()).theme,
            ThemePreference::Dark
        );
        // An active scan can already contain user-applied marks.
        w.app.scan.running = true;
        w.app.manual = std::mem::take(&mut w.app.engine_spans);
        w.shot("checking");
        assert!(!w.app.export_allowed());
        w.app.engine_spans = std::mem::take(&mut w.app.manual);
        w.app.scan.running = false;
        w.click("Settings");
        w.click("Русский");
        w.app.language_presets.extend([
            ("de".into(), "German".into()),
            ("ru".into(), "Russian".into()),
            ("en".into(), "English".into()),
        ]);
        w.shot("settings");
        assert_eq!(confide::i18n::language_name("de", "German"), "Немецкий");
        assert_eq!(Settings::load(&settings_path()).ui_language, "ru-RU");
        for (n, word) in [
            (1, "замена"),
            (2, "замены"),
            (5, "замен"),
            (11, "замен"),
            (21, "замена"),
        ] {
            assert_eq!(
                cpui::t!("removed-n", n = n).to_string(),
                format!("{n} {word}")
            );
        }
        w.click("Светлая");
        w.settle();
        assert!(!w.ctx.theme().is_dark());
        w.ctx.set_system_dark(true);
        assert!(!w.ctx.theme().is_dark());
        w.click("Система");
        w.settle();
        assert!(w.ctx.theme().is_dark());
        let settings_dir = settings_path().parent().unwrap().to_path_buf();
        let broken_home = settings_dir.join("settings.toml");
        std::env::set_var("CONFIDE_HOME", &broken_home);
        w.click("Сохранить и закрыть");
        w.settle();
        assert_eq!(w.app.screen, confide::ui::Screen::Settings);
        std::env::set_var("CONFIDE_HOME", settings_dir);
        w.click("Сохранить и закрыть");
        w.settle();
        assert_eq!(w.app.screen, confide::ui::Screen::Home);
        assert_eq!(Settings::load(&settings_path()).ui_language, "ru-RU");
        w.click("Настройки");
        w.click("Назад");
        w.settle();
        assert_eq!(w.app.screen, confide::ui::Screen::Home);
        w.shot("tokens");
        w.app.scan.running = true;
        w.app.scan.layers_planned = vec!["regex".into(), "natasha".into()];
        w.app.scan.layers_done = vec!["regex".into()];
        w.app.scan.steps[0].status = "running".into();
        w.shot("scanning");
        w.app.scan.steps[0].status = "ran".into();
        w.app.scan.layers_done.push("natasha".into());
        w.app.scan.running = false;
        assert_eq!(w.app.settings.language, detection);
        assert_eq!(w.app.preview().text, output);
        w.click("Восстановить ответ");
        w.app.clipboard_for_test = Some(output.clone());
        w.click("Вставить из буфера");
        w.shot("reply");
        w.click("Восстановить и показать");
        w.shot("restored");
        assert_eq!(w.click("Копировать с данными").as_deref(), Some(original));
        w.click("К проверке");
        w.click("Включить светлую тему");
        w.click("Метки");
        w.shot("review");
        w.click("Проверить метки");
        w.shot("detail");
        w.click("Показать оригинал");
        w.shot("revealed");
        w.click("Закрыть");
        assert!(w.app.choices.is_empty());
        w.app.scan.skipped = vec![("gliner".into(), "not installed".into())];
        w.shot("partial");
        w.click("Проверить черновик");
        w.follow_warning("Не все проверки");
        w.app.scan.review_incomplete = false;
        w.app.scan.finished = false;
        w.shot("unchecked");
        w.click("Проверить вручную");
        w.follow_warning("Текст не проверен");
        assert!(!w.app.export_allowed());
        w.click("Скачать модели и инструменты");
        w.shot("downloads");
        assert_eq!(w.app.screen, confide::ui::Screen::Downloads);
        assert!(w.ctx.accessibility().nodes.iter().any(|(_, n)| n.label() == Some("Установить")));
        w.click("Назад");
        w.settle();
        assert_eq!(w.app.screen, confide::ui::Screen::Home);
        assert!(!w.app.export_allowed());
        w.click("Очистить");
        w.app.language_presets = presets;
        w.check_privacy(width as f64, "ru");
        w.shot("home");
        w.app.settings.llm_engine = confide::settings::LlmEngine::Ollama;
        w.app.settings.ollama_model = "synthetic:local".into();
        w.app.install_ask = Some("llm".into());
        w.app.open_for_test("install-ask");
        w.shot("qwen");
        let tree = w.ctx.accessibility();
        let button = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button &&
            n.label() == Some("Скачать модель")).unwrap().1.bounds().unwrap();
        assert!(button.y1 <= height as f64 && button.x1 <= width as f64);
        let (id, _) = w.activate("Выбрать папку…").file_dialog.unwrap();
        w.ctx.input.file_dialog = Some((id, vec![format!("/Volumes/MiniData/{}/Модели", "Данные".repeat(25)).into()]));
        w.shot("qwen-folder");
        let tree = w.ctx.accessibility();
        for label in ["Выбрать папку…", "По умолчанию", "Отмена", "Скачать модель"] {
            let r = tree.nodes.iter().find(|(_, n)| n.role() == Role::Button &&
                n.label() == Some(label)).unwrap().1.bounds().unwrap();
            assert!(r.x0 >= 0. && r.y0 >= 0. && r.y1 <= height as f64 && r.x1 <= width as f64);
        }
        w.click("Отмена");
        w.settle();
        assert!(w.app.install_ask.is_none());
        assert_eq!(w.app.settings.ollama_model, "synthetic:local");
        w.click("Язык текста: автоопределение ▾");
        w.shot("ru-menu");
        w.check_languages(Role::MenuItem, &ru);
        w.click("Русский");
        assert!(w.click("Вставить тестовый текст").is_none());
        w.shot("ru-sample");
        assert_eq!(w.app.original, cpui::t!("settings-sample-text").to_string());
        assert!(!w.app.scan.running);
        w.click("Как это работает");
        w.shot("help");
        w.click("ChatGPT");
        w.shot("chatgpt");
        w.click("Словарь");
        w.shot("glossary");
        w.click("Инструменты");
        w.shot("tools");
        w.click("Назад");
        w.click("Настройки");
        w.click("Как в системе");
        assert_eq!(Settings::load(&settings_path()).ui_language, "system");
        w.click("English");
        w.click("Back");
        w.shot("english");
    }
}
