use crate::{
    Desktop,
    output::Format,
    settings::{self, Binding},
    tools::{DARK, MINT, WHITE},
};
use eframe::egui::{self, Color32 as C, RichText as Text, Stroke, vec2};
pub fn configure(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.global_style_mut(|s| {
        s.visuals.panel_fill = DARK;
        s.visuals.window_fill = C::from_rgb(28, 44, 55);
        s.visuals.widgets.inactive.bg_fill = C::from_rgb(37, 54, 67);
        s.visuals.widgets.inactive.weak_bg_fill = C::from_rgb(37, 54, 67);
        s.visuals.widgets.hovered.bg_fill = C::from_rgb(50, 72, 86);
        s.visuals.widgets.hovered.weak_bg_fill = C::from_rgb(50, 72, 86);
        s.visuals.selection.bg_fill = C::from_rgb(37, 96, 92);
        s.visuals.override_text_color = Some(WHITE);
        s.spacing.button_padding = vec2(12., 7.);
        s.spacing.item_spacing = vec2(7., 8.);
        s.spacing.interact_size.y = 30.;
    });
}
impl Desktop {
    pub fn launcher(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        let muted = C::from_rgb(169, 189, 201);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(24).fill(DARK))
            .show(root, |ui| {
                if self.account.visible {
                    if self.account.show(ui, &mut self.settings) {
                        self.store();
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(31., 31.), egui::Sense::hover());
                    let p = ui.painter();
                    for (corner, dx, dy) in [
                        (r.left_top(), 1., 1.),
                        (r.right_top(), -1., 1.),
                        (r.left_bottom(), 1., -1.),
                        (r.right_bottom(), -1., -1.),
                    ] {
                        p.line_segment(
                            [corner, corner + vec2(dx * 9., 0.)],
                            Stroke::new(2.6_f32, WHITE),
                        );
                        p.line_segment(
                            [corner, corner + vec2(0., dy * 9.)],
                            Stroke::new(2.6_f32, WHITE),
                        );
                    }
                    p.circle_filled(r.center(), 5., MINT);
                    ui.add_space(6.);
                    ui.label(Text::new("LumenShot").size(23.).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(Text::new("Sharing").color(MINT))
                            .on_hover_text("Server, account and gallery")
                            .clicked()
                        {
                            self.account.open(&self.settings);
                        }
                    });
                });
                ui.add_space(10.);
                let mut launch = false;
                ui.horizontal(|ui| {
                    launch = ui
                        .add_sized(
                            [235., 46.],
                            egui::Button::new(
                                Text::new("Capture area").size(16.).color(DARK).strong(),
                            )
                            .fill(MINT)
                            .corner_radius(8),
                        )
                        .clicked();
                    if ui
                        .add_sized(
                            [133., 46.],
                            egui::Button::new(Text::new("Open image").size(14.)).corner_radius(8),
                        )
                        .clicked()
                    {
                        self.open(ctx);
                    }
                });
                if launch {
                    self.begin(ctx);
                }
                ui.add_space(7.);
                let mut selected = self.settings.binding;
                ui.horizontal(|ui| {
                    ui.set_min_height(31.);
                    ui.label("Global shortcut");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if platform::is_wayland() {
                            let name = match &self.session.shortcut {
                                platform::Shortcut::Active(s) => s.as_str(),
                                _ => "Desktop settings",
                            };
                            ui.label(Text::new(name).color(MINT));
                        } else {
                            egui::ComboBox::from_id_salt("binding")
                                .width(166.)
                                .selected_text(settings::label(selected))
                                .show_ui(ui, |ui| {
                                    for b in [
                                        Binding::Default,
                                        Binding::Alternative,
                                        Binding::Custom,
                                        Binding::Off,
                                    ] {
                                        ui.selectable_value(&mut selected, b, settings::label(b));
                                    }
                                });
                        }
                    });
                });
                if selected != self.settings.binding && self.bind(selected) {
                    self.store();
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(31.);
                    ui.label("Image format");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for f in [Format::Bmp, Format::Jpeg, Format::Png] {
                            if ui
                                .selectable_value(
                                    &mut self.settings.format,
                                    f,
                                    f.extension().to_uppercase(),
                                )
                                .changed()
                            {
                                self.store();
                            }
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.label("Save folder");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dir = self.settings.folder();
                        let name = dir
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|s| s.to_string_lossy().chars().take(24).collect::<String>())
                            .unwrap_or_else(|| "Choose folder".into());
                        if ui
                            .button(format!("{name}  …"))
                            .on_hover_text(dir.map(|p| p.display().to_string()).unwrap_or_default())
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_folder()
                        {
                            self.settings.directory = Some(path);
                            self.store();
                        }
                    });
                });
                ui.add_space(3.);
                ui.separator();
                let help = if cfg!(target_os = "macos") {
                    "Cmd + drag to copy instantly. Esc cancels."
                } else {
                    "Ctrl + drag to copy instantly. Esc cancels."
                };
                let text = self
                    .info
                    .as_deref()
                    .or(match &self.session.shortcut {
                        platform::Shortcut::Unavailable(e) => Some(e.as_str()),
                        _ => None,
                    })
                    .unwrap_or(help);
                ui.add_sized(
                    [ui.available_width(), 37.],
                    egui::Label::new(Text::new(text).size(13.).color(muted))
                        .wrap()
                        .halign(egui::Align::Min),
                );
                ui.horizontal(|ui| {
                    if self.shell.has_tray() && ui.button("Hide to tray").clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Quit").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
                });
            });
    }
}
