//! The permissions dialog: read / write / execute for the owner, the group and the others, the special
//! bits, and a chmod field taking octal ("644") or textual changes ("u+x,go-w").
//! With several items, a box that differs between them stays mixed and each item keeps its own bit.

use super::*;
pub(super) use crate::files::perms::*;

/// The dialog's content (the buttons are the file manager's): the rwx grid, the special bits, and the
/// value field.
pub(super) fn perm_ui(ui: &mut Ui, edit: &mut PermEdit, theme: &Theme, t: &Strings) {
    let what = if edit.names.len() == 1 { edit.names[0].clone() } else { t.files_n_items.replace("{n}", &edit.names.len().to_string()) };
    ui.label(egui::RichText::new(what).monospace().size(12.5).color(theme.text_muted));
    if let Some(owner) = &edit.owner {
        ui.label(egui::RichText::new(t.perm_owned_by.replace("{owner}", owner)).size(12.0).color(theme.text_muted));
    }
    ui.add_space(8.0);
    let mut changed = false;
    let mut boxed = |ui: &mut Ui, tri: &mut Tri, label: &str| {
        let mut on = *tri == Tri::On;
        let resp = ui.add(egui::Checkbox::new(&mut on, egui::RichText::new(label).size(12.5)).indeterminate(*tri == Tri::Mixed));
        if resp.changed() {
            *tri = if on { Tri::On } else { Tri::Off };
            changed = true;
        }
        if *tri == Tri::Mixed {
            resp.on_hover_text(t.perm_mixed);
        }
    };
    egui::Grid::new("chmod-grid").num_columns(4).spacing([18.0, 8.0]).show(ui, |ui| {
        ui.label("");
        for h in [t.files_read, t.files_write, t.files_exec] {
            ui.label(egui::RichText::new(h).size(12.5).color(theme.text_muted));
        }
        ui.end_row();
        for (row, who) in [t.files_owner, t.files_group, t.files_others].into_iter().enumerate() {
            ui.label(egui::RichText::new(who).size(13.0));
            for k in 0..3 {
                boxed(ui, &mut edit.bits[row * 3 + k], "");
            }
            ui.end_row();
        }
        ui.label(egui::RichText::new(t.perm_special).size(13.0));
        for (k, label) in ["setuid", "setgid", "sticky"].into_iter().enumerate() {
            boxed(ui, &mut edit.bits[9 + k], label);
        }
        ui.end_row();
    });
    if changed {
        edit.text = edit.octal();
        edit.invalid = false;
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t.files_octal).size(13.0));
        let field = egui::TextEdit::singleline(&mut edit.text).desired_width(110.0).font(FontId::monospace(13.0));
        let field = if edit.invalid { field.text_color(theme.ansi[1]) } else { field };
        if ui.add(field).changed() {
            edit.text_changed();
        }
        if !edit.bits.contains(&Tri::Mixed) {
            let mode = edit.change().set;
            ui.label(egui::RichText::new(super::files::mode_string(mode, false)).monospace().size(12.5).color(theme.text_muted));
        }
    });
    let (hint, color) = if edit.invalid { (t.perm_invalid, theme.ansi[1]) } else { (t.perm_hint, theme.text_muted) };
    ui.label(egui::RichText::new(hint).size(11.5).color(color));
    if edit.any_dir {
        ui.add_space(6.0);
        ui.checkbox(&mut edit.recursive, egui::RichText::new(t.files_recursive).size(13.0));
        if edit.recursive {
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.radio_value(&mut edit.scope, Scope::All, egui::RichText::new(t.perm_scope_all).size(12.5));
                ui.radio_value(&mut edit.scope, Scope::Files, egui::RichText::new(t.perm_scope_files).size(12.5));
                ui.radio_value(&mut edit.scope, Scope::Dirs, egui::RichText::new(t.perm_scope_dirs).size(12.5));
            });
        }
    }
}
