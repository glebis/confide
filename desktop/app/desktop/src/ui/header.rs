//! The one-row header: wordmark, status badge, "How it works", Settings.

use cpui::{t, IconName, Ui};

use super::{theme, Confide, Screen};
use crate::settings::ThemePreference;

impl Confide {
    pub(super) fn change_theme(&mut self, ui: &mut Ui<'_>, choice: ThemePreference) {
        self.settings.theme = choice;
        ui.set_appearance(choice.into());
        self.save_settings();
    }

    /// The header shared by Home and Settings: the wordmark, the offline badge (it opens How it
    /// works) and a link, and on the right the Settings button (or Back, on Settings).
    pub(super) fn header(&mut self, ui: &mut Ui<'_>) {
        let theme_now = ui.theme();
        let bar = ui.title_bar_insets();
        ui.column().w_fill().children(|ui| {
            ui.container(
                cpui::Style::row()
                    .w_fill()
                    .items_center()
                    .gap(8.0)
                    .pl(if bar.left > 0. { bar.left + 8. } else { 20. })
                    .pr(bar.right + 14.)
                    .min_h(bar.height.max(46.))
                    .bg(theme_now.background),
            )
            .drag_window()
            .children(|ui| {
                theme::wordmark(ui, theme_now.foreground);

                ui.spacer();
                let installing = self.tools.iter().any(|tool| tool.installing);
                let network = if installing {
                    (IconName::Wifi, t!("online-badge"))
                } else {
                    (IconName::WifiOff, t!("offline-badge"))
                };
                for (icon, label) in [
                    network,
                    (IconName::Monitor, t!("local-badge")),
                    (IconName::History, t!("history-badge")),
                ] {
                    if theme::status_badge(ui, icon, &label.to_string()) {
                        ui.open_dialog("how-it-works");
                    }
                }
                if installing {
                    ui.text(t!("online")).text_sm().muted();
                }
                if ui.button(t!("how-it-works")).link().small().clicked() {
                    ui.open_dialog("how-it-works");
                }

                let dark = theme_now.is_dark();
                let action = if dark {
                    t!("switch-light")
                } else {
                    t!("switch-dark")
                };
                if theme::appearance_button(ui, dark, &action.to_string()) {
                    self.change_theme(
                        ui,
                        if dark {
                            ThemePreference::Light
                        } else {
                            ThemePreference::Dark
                        },
                    );
                }
                match self.screen {
                    Screen::Settings | Screen::Downloads => {
                        if theme::back_button(ui, &t!("back").to_string()) {
                            self.screen = Screen::Home;
                        }
                    }
                    _ => {
                        if theme::sliders_button(ui, &t!("settings").to_string()) {
                            self.screen = Screen::Settings;
                        }
                    }
                }
            });
            ui.container(cpui::Style::default().w_fill().h(1).bg(theme_now.border));
        });
    }
}
