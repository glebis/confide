//! Colors, themes and the pieces cpui has no widget for: the wordmark, dashed borders, icons
//! drawn by hand.

use cpui::{Color, Font, IconName, Painter, Rect, Style, Theme, Ui};

pub const PAPER: u32 = 0xf8f6ea;
pub const ROSE: u32 = 0xffbecd;
pub const BLUE: u32 = 0x1722a2;
pub const FOREGROUND: u32 = 0x1b1916;
pub const MUTED: u32 = 0x57534c;
pub const BORDER: u32 = 0xc3bfb2;
pub const DASH: u32 = 0x8c877c;
pub const DROP_BG: u32 = 0xfffef8;
pub const ACCENT: u32 = BLUE;
const NIGHT_INK: u32 = 0xa2adff;
const NIGHT_PAPER: u32 = 0xf6f3e9;

pub fn ink(theme: &Theme) -> Color {
    theme.accent
}

pub fn sheet(theme: &Theme) -> Color {
    Color::hex(if theme.is_dark() { 0x2d2329 } else { 0xffe1e4 })
}

/// Banner pairs keep dark mode surfaces quiet while preserving warning contrast.
pub fn warning(theme: &Theme) -> (Color, Color) {
    if theme.is_dark() {
        (Color::hex(0x392f21), Color::hex(0xffda96))
    } else {
        (Color::hex(0xffedc2), Color::hex(0x673c0d))
    }
}

pub fn danger(theme: &Theme) -> (Color, Color) {
    if theme.is_dark() {
        (Color::hex(0x41232b), Color::hex(ROSE))
    } else {
        (Color::hex(0xffdce3), Color::hex(0x801f38))
    }
}

/// The light theme, at the spec's 15 px base and soft corners.
pub fn light() -> Theme {
    Theme {
        background: Color::hex(PAPER),
        surface: Color::hex(DROP_BG),
        foreground: Color::hex(FOREGROUND),
        muted: Color::hex(0xece9db),
        secondary: Color::hex(0xebe8dc),
        accent_hover: Color::hex(0x2834bc),
        accent_active: Color::hex(0x101975),
        muted_foreground: Color::hex(MUTED),
        border: Color::hex(BORDER),
        border_strong: Color::hex(DASH),
        accent: Color::hex(ACCENT),
        ring: Color::hex(ACCENT),
        success: Color::hex(ACCENT),
        success_foreground: Color::hex(PAPER),
        secondary_foreground: Color::hex(FOREGROUND),
        danger: Color::hex(0x93213e),
        danger_hover: Color::hex(0x7d1b35),
        danger_active: Color::hex(0x69182d),
        tooltip: Color::hex(FOREGROUND),
        tooltip_foreground: Color::hex(PAPER),
        warning: Color::hex(0x855312),
        selection: Color::hex(ACCENT).alpha(0.2),
        radius_sm: 4.0,
        radius: 5.0,
        radius_lg: 8.0,
        ..Theme::light().with_font_size(15.0)
    }
}

/// The dark counterpart, for the system appearance.
pub fn dark() -> Theme {
    Theme {
        background: Color::hex(0x1c1b19),
        surface: Color::hex(0x272522),
        foreground: Color::hex(NIGHT_PAPER),
        muted: Color::hex(0x353330),
        secondary: Color::hex(0x393631),
        secondary_foreground: Color::hex(NIGHT_PAPER),
        border: Color::hex(0x49453f),
        border_strong: Color::hex(DASH),
        ring: Color::hex(NIGHT_INK),
        success: Color::hex(NIGHT_INK),
        success_foreground: Color::hex(0x111541),
        danger: Color::hex(0xffa4b9),
        danger_hover: Color::hex(ROSE),
        danger_active: Color::hex(0xff94ad),
        tooltip: Color::hex(NIGHT_PAPER),
        tooltip_foreground: Color::hex(FOREGROUND),
        danger_foreground: Color::hex(0x401321),
        warning: Color::hex(0xffda96),
        warning_foreground: Color::hex(0x392f21),
        selection: Color::hex(NIGHT_INK).alpha(0.25),
        muted_foreground: Color::hex(0xc9c5ba),
        accent_foreground: Color::hex(0x111541),
        accent_hover: Color::hex(0xc0c7ff),
        accent_active: Color::hex(0x9ca7ff),
        accent: Color::hex(NIGHT_INK),
        radius_sm: 4.0,
        radius: 5.0,
        radius_lg: 8.0,
        ..Theme::dark().with_font_size(15.0)
    }
}

/// Horizontally broken edges and a small tilt. Geometry depends on position only.
/// The opaque body is decorative. Hidden text is omitted in textpane::paint.
pub fn stroke(p: &mut Painter<'_>, r: Rect, color: Color, seed: usize, tilt: f32) {
    if r.w <= 0.0 {
        return;
    }
    let mut n = (seed as u32).wrapping_mul(2654435761);
    let mut rough = || {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        (n >> 24) as f32 / 255.0
    };
    let slant = if seed.is_multiple_of(2) { -tilt } else { tilt };
    let mut x = 0.0;
    while x < r.w {
        let w = (3.0 + rough() * 5.0).min(r.w - x);
        let y = r.y + slant * (x / r.w - 0.5) + rough() - 0.5;
        p.rect(Rect::new(r.x + x, y, w + 0.45, r.h + rough()), color);
        x += w;
    }
    for i in 0..r.h.ceil() as usize {
        for edge in [0.0, 1.0] {
            p.rect(
                Rect::new(
                    r.x + r.w * edge - rough() * 2.5,
                    r.y + i as f32 + slant * (edge - 0.5),
                    2.6,
                    1.1,
                ),
                color,
            );
        }
    }
}

pub fn reading_font(size: f32) -> Font {
    Font::new(
        READING_FONT.get().copied().unwrap_or(cpui::FontKind::Ui),
        size,
    )
}

pub fn wordmark(ui: &mut Ui<'_>, color: Color) {
    let font = Font::ui(29.0).weight(cpui::FontWeight(850));
    let letters = "Confide";
    let width = ui.font_system().measure(font, letters);
    let pink = if ui.theme().is_dark() {
        Color::hex(0x923552)
    } else {
        Color::hex(ROSE)
    };
    ui.canvas(width + 8.0, 41.0)
        .aria_role(cpui::accesskit::Role::Image)
        .aria_label("CONFIDE")
        .paint(|p| {
            stroke(p, Rect::new(4.0, 26.0, width, 7.0), pink, 2, 6.0);
            p.text(font, (2.0, 0.0), letters, color);
        });
}

/// EB Garamond, built in (SIL OFL 1.1, see assets/fonts/OFL.txt).
pub const READING_TTF: &[u8] = include_bytes!("../../assets/fonts/EBGaramond-Regular.ttf");

/// The font kind the reading panes use, set once by [`register_fonts`].
static READING_FONT: std::sync::OnceLock<cpui::FontKind> = std::sync::OnceLock::new();

/// Adds the reading font to the app's fonts. The rest of the interface keeps the system font.
pub fn register_fonts(fonts: &mut cpui::FontSet) {
    let kind = fonts.add(cpui::FontStack::proportional(vec![cpui::FontSpec::Bytes(
        READING_TTF,
    )]));
    let _ = READING_FONT.set(kind);
}

/// The settings button: three sliders drawn by hand, 40 by 40, with the label for assistive
/// technology and a tooltip.
pub fn sliders_button(ui: &mut Ui<'_>, label: &str) -> bool {
    icon_button(ui, label, |p, color, _| {
        for (y, knob) in [(14.0, 18.0), (20.0, 25.0), (26.0, 15.5)] {
            p.line((12.0, y), (28.0, y), 1.6, color);
            p.rounded(Rect::new(knob - 2.5, y - 2.5, 5.0, 5.0), 2.5, color);
        }
    })
}

pub fn appearance_button(ui: &mut Ui<'_>, dark: bool, label: &str) -> bool {
    icon_button(ui, label, |p, color, bg| {
        if dark {
            p.rounded(Rect::new(11., 11., 18., 18.), 9., color);
            p.rounded(Rect::new(16., 8., 16., 16.), 8., bg);
        } else {
            p.rounded(Rect::new(15., 15., 10., 10.), 5., color);
            for i in 0..8 {
                let (y, x) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                p.line(
                    (20. + 7. * x, 20. + 7. * y),
                    (20. + 10. * x, 20. + 10. * y),
                    1.6,
                    color,
                );
            }
        }
    })
}

/// A paper stamp for the primary action, with one accessible click target.
pub fn check_button(ui: &mut Ui<'_>, label: &str, enabled: bool) -> bool {
    let font = Font::ui(15.0).weight(cpui::FontWeight(700));
    let width = (ui.font_system().measure(font, label) + 36.0).max(118.0);
    ui.container(Style::row()).disabled(!enabled).children(|ui| {
        let response = ui.canvas(width, 44.0)
            .rounded(6.0)
            .keys(&[cpui::Key::Enter, cpui::Key::Space])
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(label)
            .paint(|p| {
                let t = p.theme();
                let (paper, pencil) = if !enabled {
                    (t.muted, t.muted_foreground)
                } else {
                    let pink = if p.response().pressed() { 0xf19bb4 }
                        else if p.response().hovered() { 0xffcbd9 } else { ROSE };
                    (Color::hex(pink), Color::hex(0x151d6d))
                };
                p.rounded(Rect::new(0.0, 0.0, width, 44.0), 6.0, paper);
                let text_width = p.measure(font, label);
                let left = (width - text_width) / 2.0;
                p.text(font, (left, 13.0), label, pencil);
                if enabled {
                    stroke(p, Rect::new(left, 33.0, text_width, 1.1), pencil.alpha(0.48), 19, 1.7);
                }
            });
        if enabled && response.hovered() {
            ui.set_cursor(cpui::CursorIcon::Pointer);
        }
        enabled && (response.clicked()
            || ui.key_pressed_on(&response, cpui::Key::Enter)
            || ui.key_pressed_on(&response, cpui::Key::Space))
    })
}

/// A deliberately uneven nib line, with the same focus and hit area as Settings.
pub fn back_button(ui: &mut Ui<'_>, label: &str) -> bool {
    icon_button(ui, label, |p, color, _| {
        p.line((12.5, 20.3), (19.8, 13.8), 1.8, color);
        p.line((12.5, 20.3), (19.3, 26.1), 1.8, color);
        p.line((13.0, 20.4), (23.0, 19.9), 1.9, color);
        p.line((22.8, 19.9), (28.4, 20.3), 1.45, color);
    })
}

/// The two strokes are intentionally not mirrored; the button bounds are not tilted.
pub fn close_button(ui: &mut Ui<'_>, label: &str) -> bool {
    icon_button(ui, label, |p, color, _| cross(p, color))
}

fn cross(p: &mut Painter<'_>, color: Color) {
    p.line((14.2, 13.2), (20.2, 20.1), 1.8, color);
    p.line((20.0, 19.9), (26.4, 26.2), 1.55, color);
    p.line((26.9, 13.8), (20.1, 20.0), 1.9, color);
    p.line((20.2, 19.9), (13.7, 26.6), 1.55, color);
}

fn icon_button(
    ui: &mut Ui<'_>,
    label: &str,
    draw: impl FnOnce(&mut Painter<'_>, Color, Color),
) -> bool {
    let response = ui
        .canvas(40.0, 40.0)
        .rounded(8.0)
        .keys(&[cpui::Key::Enter, cpui::Key::Space])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .paint(|p| {
            let color = ink(p.theme());
            if p.response().hovered() {
                p.rounded(Rect::new(0.0, 0.0, 40.0, 40.0), 8.0, p.theme().muted);
            }
            let bg = if p.response().hovered() {
                p.theme().muted
            } else {
                p.theme().background
            };
            draw(p, color, bg);
        });
    ui.tooltip(&response, label);
    if response.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    response.clicked()
        || ui.key_pressed_on(&response, cpui::Key::Enter)
        || ui.key_pressed_on(&response, cpui::Key::Space)
}

/// A rounded rectangle with a dashed border, drawn inside the canvas `rect`.
pub fn dashed_rect(p: &mut Painter<'_>, rect: Rect, radius: f32, color: Color, width: f32) {
    let (w, h) = (rect.w, rect.h);
    if w < 8.0 || h < 8.0 {
        return;
    }
    let r = radius.min(w / 2.0).min(h / 2.0);
    let straight_x = (w - 2.0 * r).max(0.0);
    let straight_y = (h - 2.0 * r).max(0.0);
    let arc = std::f32::consts::FRAC_PI_2 * r;
    let lengths = [
        straight_x, arc, straight_y, arc, straight_x, arc, straight_y, arc,
    ];
    let total: f32 = lengths.iter().sum();
    if total <= 0.0 {
        return;
    }
    let (dash, gap) = (7.0f32, 5.0f32);
    let point_at = |d: f32| -> (f32, f32) {
        let mut d = d.clamp(0.0, total);
        // Top edge, left to right.
        if d <= lengths[0] {
            return (rect.x + r + d, rect.y);
        }
        d -= lengths[0];
        // Top-right corner.
        if d <= lengths[1] {
            let a = -std::f32::consts::FRAC_PI_2 + d / r;
            return (rect.x + w - r + r * a.cos(), rect.y + r + r * a.sin());
        }
        d -= lengths[1];
        // Right edge, top to bottom.
        if d <= lengths[2] {
            return (rect.x + w, rect.y + r + d);
        }
        d -= lengths[2];
        // Bottom-right corner.
        if d <= lengths[3] {
            let a = d / r;
            return (rect.x + w - r + r * a.cos(), rect.y + h - r + r * a.sin());
        }
        d -= lengths[3];
        // Bottom edge, right to left.
        if d <= lengths[4] {
            return (rect.x + w - r - d, rect.y + h);
        }
        d -= lengths[4];
        // Bottom-left corner.
        if d <= lengths[5] {
            let a = std::f32::consts::FRAC_PI_2 + d / r;
            return (rect.x + r + r * a.cos(), rect.y + h - r + r * a.sin());
        }
        d -= lengths[5];
        // Left edge, bottom to top.
        if d <= lengths[6] {
            return (rect.x, rect.y + h - r - d);
        }
        d -= lengths[6];
        // Top-left corner.
        let a = std::f32::consts::PI + d / r;
        (rect.x + r + r * a.cos(), rect.y + r + r * a.sin())
    };
    let step = 1.0;
    let mut at = 0.0f32;
    let mut start: Option<(f32, f32)> = None;
    while at < total {
        let lit = (at % (dash + gap)) < dash;
        if lit && start.is_none() {
            start = Some(point_at(at));
        } else if !lit && start.is_some() {
            if let Some(from) = start.take() {
                p.line(from, point_at(at), width, color);
            }
        }
        at += step;
    }
    if let Some(from) = start {
        p.line(from, point_at(total), width, color);
    }
}

/// The drop area: a filled, dashed, rounded rectangle that turns accent while files hover.
pub fn drop_area(p: &mut Painter<'_>, hover: bool) {
    let (w, h) = p.size();
    let rect = Rect::new(0.5, 0.5, (w - 1.0).max(0.0), (h - 1.0).max(0.0));
    let theme = p.theme();
    let fill = theme.surface;
    let dash = if hover {
        ink(theme)
    } else {
        theme.border_strong
    };
    p.rect(rect, fill);
    dashed_rect(p, rect, 3.0, dash, if hover { 3.0 } else { 1.0 });
}

/// Header privacy indicators share hover, focus and keyboard activation.
pub fn status_badge(ui: &mut Ui<'_>, icon: IconName, label: &str) -> bool {
    const SIZE: f32 = 28.0;
    let response = ui
        .canvas(SIZE, SIZE)
        .rounded(SIZE / 2.0)
        .keys(&[cpui::Key::Enter, cpui::Key::Space])
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(label)
        .paint(|p| {
            // cpui draws the keyboard focus ring around the canvas.
            let color = if matches!(icon, IconName::Wifi) {
                let (bg, fg) = warning(p.theme());
                p.rounded(Rect::new(0.0, 0.0, SIZE, SIZE), SIZE / 2.0, bg);
                fg
            } else {
                ink(p.theme())
            };
            p.icon(icon, Rect::new(5.0, 5.0, 18.0, 18.0), color);
            if matches!(icon, IconName::History) {
                // Leave the rewind arrow intact and separate the slash from the dial.
                let (a, b) = ((6.5, 21.5), (21.5, 6.5));
                p.line(a, b, 4.0, p.theme().background);
                p.line(a, b, 1.7, color);
            }
        });
    ui.tooltip(&response, label);
    if response.focused() && !response.hovered() {
        // cpui's tooltip follows the pointer only; keyboard users get the same sentence here.
        let theme = ui.theme();
        ui.overlay(cpui::Place::Below(response.rect()))
            .children(|ui| {
                ui.container(
                    Style::row()
                        .px(8.0)
                        .py(4.0)
                        .bg(theme.tooltip)
                        .rounded(theme.radius_sm),
                )
                .children(|ui| {
                    ui.text(label)
                        .text_sm()
                        .text_color(theme.tooltip_foreground);
                });
            });
    }
    if response.hovered() {
        ui.set_cursor(cpui::CursorIcon::Pointer);
    }
    response.clicked()
        || ui.key_pressed_on(&response, cpui::Key::Enter)
        || ui.key_pressed_on(&response, cpui::Key::Space)
}

/// A section heading in Settings.
pub fn section(ui: &mut Ui<'_>, title: impl std::fmt::Display) {
    ui.text(title).font_semibold().text_size(16.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    #[test]
    fn paper_ink_and_status_colors_stay_legible() {
        for t in [light(), dark()] {
            assert_eq!(ink(&t), t.ring);
            assert_eq!(ink(&t), t.success);
            for (bg, fg) in [
                (t.background, t.foreground),
                (t.background, t.muted_foreground),
                (t.background, ink(&t)),
                (t.surface, ink(&t)),
                (sheet(&t), t.foreground),
                (sheet(&t), ink(&t)),
                (t.accent, t.accent_foreground),
                (t.accent_hover, t.accent_foreground),
                (t.danger, t.danger_foreground),
                warning(&t),
                danger(&t),
                (warning(&t).0, ink(&t)),
                (danger(&t).0, ink(&t)),
            ] {
                let (a, b) = (luminance(bg), luminance(fg));
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast >= 4.5, "{fg:?} on {bg:?} has contrast {contrast}");
            }
        }
        let icon = include_str!("../../assets/icon/icon.svg");
        for swatch in [PAPER, ROSE, BLUE] {
            assert!(icon.contains(&format!("#{swatch:06x}")));
        }
    }
}
