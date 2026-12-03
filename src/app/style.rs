//! The theme (see `crate::theme`) given to egui: its styling of panels, menus, popups and buttons.

use egui::Color32;

use crate::theme::{mix, Theme};

pub(crate) trait ThemeStyle {
    /// Gives egui the theme's styling.
    fn apply(&self, ctx: &egui::Context);
    /// egui styling matching the theme, for menus, popups and dialogs.
    fn visuals(&self) -> egui::Visuals;
}

impl ThemeStyle for Theme {
    /// Gives egui the theme's styling. The system's light or dark mode must never show: egui is pinned to
    /// the theme's own mode instead of following it, and both its styles get the theme (`set_visuals`
    /// alone left the other one egui's default: light buttons on a dark theme with macOS in light mode).
    fn apply(&self, ctx: &egui::Context) {
        ctx.set_theme(if self.dark { egui::Theme::Dark } else { egui::Theme::Light });
        let v = self.visuals();
        ctx.set_visuals_of(egui::Theme::Dark, v.clone());
        ctx.set_visuals_of(egui::Theme::Light, v);
    }

    /// egui styling matching the theme, for menus, popups and dialogs.
    fn visuals(&self) -> egui::Visuals {
        let mut v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.chrome_bg;
        v.window_fill = self.chrome_bg;
        v.extreme_bg_color = self.bg;
        v.faint_bg_color = self.tab_hover;
        v.window_stroke.color = self.tab_hover;
        v.override_text_color = Some(self.text);
        v.selection.bg_fill = self.selection;
        v.selection.stroke.color = self.accent;
        v.hyperlink_color = self.accent;
        v.widgets.noninteractive.bg_stroke.color = self.tab_hover;
        // Buttons the macOS way: a face a little lighter than the window, a thin edge, round corners of
        // 6, nothing growing under the pointer; lighter when hovered, lighter still when pressed (light
        // themes: a white face, darker when pressed).
        let (face, edge) = if self.dark { (mix(self.chrome_bg, self.fg, 0.11), mix(self.chrome_bg, self.fg, 0.2)) } else { (Color32::WHITE, mix(self.chrome_bg, Color32::BLACK, 0.16)) };
        let hover = if self.dark { mix(face, self.fg, 0.07) } else { mix(face, Color32::BLACK, 0.03) };
        let press = if self.dark { mix(face, self.fg, 0.16) } else { mix(face, Color32::BLACK, 0.09) };
        for (w, fill) in [(&mut v.widgets.inactive, face), (&mut v.widgets.hovered, hover), (&mut v.widgets.active, press), (&mut v.widgets.open, hover)] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.bg_stroke = egui::Stroke::new(1.0, edge);
            w.expansion = 0.0;
            w.corner_radius = 6.into();
        }
        if self.thrones {
            // Game of Thrones: every window and menu in iron edged with gold, its corners squared.
            let gold = Color32::from_rgb(201, 162, 75);
            v.window_stroke = egui::Stroke::new(1.3, gold.gamma_multiply(0.8));
            v.window_corner_radius = 3.into();
            v.menu_corner_radius = 3.into();
            for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
                w.corner_radius = 2.into();
            }
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, gold.gamma_multiply(0.7));
            v.widgets.active.bg_stroke = egui::Stroke::new(1.0, gold);
        }
        v
    }
}

