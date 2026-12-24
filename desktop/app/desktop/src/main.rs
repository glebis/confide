//! The CONFIDE desktop binary.

use confide::{clipboard, i18n, settings, ui};
use cpui::Options;

fn main() -> Result<(), cpui::Error> {
    clipboard::use_system();
    let settings = settings::Settings::load(&settings::settings_path());
    i18n::install(&settings.ui_language);
    let appearance = settings.theme.into();
    let app = ui::Confide::new(settings);
    let (light, dark) = ui::themes();
    let (width, height) = if app.screen == ui::Screen::FirstRun {
        (820, 660)
    } else {
        (1100, 760)
    };
    let mut options = Options::new(cpui::t!("app-title").to_string())
        .size(width, height)
        .integrated_title_bar(true)
        .min_size(760, 560)
        .themes(light, dark)
        .keymap(ui::keymap())
        .appearance(appearance);
    ui::theme::register_fonts(&mut options.fonts);
    // Title bar / taskbar icon on Windows and Linux; macOS takes it from the app bundle.
    let options = match window_icon() {
        Some(icon) => options.icon(icon),
        None => options,
    };
    cpui::run(options, app)
}

/// The 64 × 64 app icon as raw RGBA, rendered from assets/icon/icon.svg.
fn window_icon() -> Option<cpui::Bitmap> {
    const RGBA: &[u8] = include_bytes!("../assets/icon/window-64.rgba");
    cpui::Bitmap::from_rgba(64, 64, RGBA)
}
