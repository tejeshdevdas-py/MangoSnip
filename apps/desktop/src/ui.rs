use crate::{
    Desktop,
    output::Format,
    settings::{self, Binding},
};
use eframe::egui::{
    self, Align, Align2, Color32 as C, FontFamily, FontId, Layout, Pos2, Rect, RichText as Text,
    Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2, pos2, vec2,
};

pub const INK: C = C::from_rgb(29, 29, 31);
pub const SECONDARY: C = C::from_rgb(99, 99, 104);
pub const BLUE: C = C::from_rgb(0, 102, 220);
pub const PANEL: C = C::from_rgb(245, 245, 247);
pub const LINE: C = C::from_rgb(222, 222, 228);
const CONTROL: C = C::from_rgb(239, 239, 243);

// A held key must not dismiss the sheet underneath a popup or cancel a retry.
pub fn escape_pressed(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    repeat: false,
                    ..
                }
            )
        })
    })
}

fn emphasis(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Interface semibold".into()))
}

// Only read fonts already present on this computer. egui's built-in font
// stack stays in place for missing glyphs and machines without these fonts.
fn system_fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    #[cfg(windows)]
    let pairs = {
        let root = std::path::PathBuf::from(
            std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()),
        )
        .join("Fonts");
        vec![(root.join("segoeui.ttf"), root.join("seguisb.ttf"))]
    };
    #[cfg(target_os = "macos")]
    let pairs = vec![
        (
            std::path::PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
            std::path::PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
        ),
        (
            "/System/Library/Fonts/Helvetica.ttc".into(),
            "/System/Library/Fonts/Helvetica.ttc".into(),
        ),
    ];
    #[cfg(target_os = "linux")]
    let pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = [
        (
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-M.ttf",
        ),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ),
    ]
    .into_iter()
    .map(|(r, b)| (r.into(), b.into()))
    .collect();
    let mut bold = fonts.families[&FontFamily::Proportional].clone();
    for (regular, medium) in pairs {
        let Ok(body) = std::fs::read(&regular) else {
            continue;
        };
        fonts
            .font_data
            .insert("system".into(), egui::FontData::from_owned(body).into());
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "system".into());
        if medium != regular
            && let Ok(data) = std::fs::read(medium)
        {
            fonts
                .font_data
                .insert("medium".into(), egui::FontData::from_owned(data).into());
            bold.insert(0, "medium".into());
        } else {
            bold.insert(0, "system".into());
        }
        break;
    }
    fonts.families.insert(emphasis(14.).family, bold);
    fonts
}

pub fn configure(ctx: &egui::Context) {
    ctx.set_fonts(system_fonts());
    ctx.set_visuals(egui::Visuals::light());
    ctx.global_style_mut(|s| {
        s.text_styles.insert(TextStyle::Heading, emphasis(23.));
        s.text_styles
            .insert(TextStyle::Body, FontId::proportional(14.));
        s.text_styles.insert(TextStyle::Button, emphasis(14.));
        s.text_styles
            .insert(TextStyle::Small, FontId::proportional(12.5));
        s.animation_time = 0.13;
        s.spacing.button_padding = vec2(12., 6.);
        s.spacing.item_spacing = vec2(8., 8.);
        s.spacing.interact_size.y = 31.;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = C::WHITE;
        v.window_stroke = Stroke::new(1., C::from_black_alpha(20));
        v.window_corner_radius = 20.into();
        v.menu_corner_radius = 13.into();
        v.window_shadow = egui::epaint::Shadow {
            offset: [0, 10],
            blur: 34,
            spread: 0,
            color: C::from_black_alpha(38),
        };
        v.popup_shadow = egui::epaint::Shadow {
            offset: [0, 5],
            blur: 18,
            spread: 0,
            color: C::from_black_alpha(28),
        };
        v.override_text_color = Some(INK);
        v.weak_text_color = Some(SECONDARY);
        v.hyperlink_color = BLUE;
        v.selection.bg_fill = C::from_rgb(202, 226, 255);
        v.selection.stroke = Stroke::new(1., BLUE);
        v.text_edit_bg_color = Some(C::WHITE);
        v.extreme_bg_color = CONTROL;
        v.faint_bg_color = PANEL;
        v.error_fg_color = C::from_rgb(193, 41, 38);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
        for (widget, fill) in [
            (&mut v.widgets.inactive, CONTROL),
            (&mut v.widgets.hovered, C::from_rgb(227, 230, 236)),
            (&mut v.widgets.active, C::from_rgb(210, 218, 230)),
            (&mut v.widgets.open, C::from_rgb(222, 232, 248)),
        ] {
            widget.weak_bg_fill = fill;
            widget.bg_fill = fill;
            widget.corner_radius = 9.into();
            widget.bg_stroke = Stroke::new(1., C::from_black_alpha(9));
            widget.fg_stroke = Stroke::new(1.3, INK);
            widget.expansion = 0.;
        }
    });
}

pub(crate) fn logo(ui: &mut Ui) {
    let id = egui::Id::unique("app-icon");
    let texture = ui
        .ctx()
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = crate::shell::icon();
            let pixels = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture = ui
                .ctx()
                .load_texture("MangoSnip", pixels, egui::TextureOptions::LINEAR);
            ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    ui.add(egui::Image::new(&texture).fit_to_exact_size(Vec2::splat(48.)));
}

#[derive(Clone, Copy)]
enum Symbol {
    Select,
    Picture,
    Share,
    Keyboard,
    Folder,
    Tray,
}

fn glyph(p: &egui::Painter, center: Pos2, size: f32, symbol: Symbol, ink: C) {
    let point = |x: f32, y: f32| center + vec2(x, y) * (size / 24.);
    let stroke = Stroke::new(size * 0.082, ink);
    let path = |coords: &[[f32; 2]]| {
        p.line(coords.iter().map(|[x, y]| point(*x, *y)).collect(), stroke);
    };
    let frame = |x: f32, y: f32, r: u8| {
        p.rect_stroke(
            Rect::from_min_max(point(-x, -y), point(x, y)),
            r,
            stroke,
            StrokeKind::Middle,
        );
    };
    match symbol {
        Symbol::Select => {
            for dx in [-1., 1.] {
                for dy in [-1., 1.] {
                    path(&[
                        [dx * 4., dy * 9.5],
                        [dx * 8., dy * 9.5],
                        [dx * 9.5, dy * 8.],
                        [dx * 9.5, dy * 4.],
                    ]);
                }
            }
            path(&[[-4., 0.], [4., 0.]]);
            path(&[[0., -4.], [0., 4.]]);
        }
        Symbol::Picture => {
            frame(10., 8., 3);
            p.circle_filled(point(-4., -2.8), size * 0.087, ink);
            path(&[[-9., 5.], [-5., 1.], [-1., 4.], [4., -2.], [10., 4.]]);
        }
        Symbol::Share => {
            path(&[
                [-9., -1.],
                [-9., 8.],
                [-7., 10.],
                [7., 10.],
                [9., 8.],
                [9., -1.],
            ]);
            path(&[[-4.5, -5.], [0., -10.], [4.5, -5.]]);
            path(&[[0., -10.], [0., 4.]]);
        }
        Symbol::Keyboard => {
            frame(10.5, 7.5, 2);
            for y in [-3.5, 0.] {
                for x in [-6., -2., 2., 6.] {
                    p.circle_filled(point(x, y), size * 0.055, ink);
                }
            }
            path(&[[-5., 3.8], [5., 3.8]]);
        }
        Symbol::Folder => {
            path(&[
                [-10., -6.],
                [-8., -8.],
                [-2., -8.],
                [1., -5.],
                [8., -5.],
                [10., -3.],
                [10., 7.],
                [8., 9.],
                [-8., 9.],
                [-10., 7.],
                [-10., -6.],
            ]);
            path(&[[-10., -2.], [10., -2.]]);
        }
        Symbol::Tray => {
            path(&[[-10., 4.], [-10., 9.], [10., 9.], [10., 4.]]);
            path(&[[-5., -2.], [0., 3.], [5., -2.]]);
            path(&[[0., -9.], [0., 3.]]);
        }
    }
}

fn action(ui: &mut Ui, size: Vec2, icon: Symbol, label: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let p = ui.painter();
    let primary = matches!(icon, Symbol::Select);
    let small = matches!(icon, Symbol::Share | Symbol::Tray);
    let pressed = response.is_pointer_button_down_on();
    let fill = match (primary, pressed, response.hovered()) {
        (true, true, _) => C::from_rgb(0, 82, 185),
        (true, false, true) => C::from_rgb(0, 120, 240),
        (true, _, _) => BLUE,
        (_, true, _) => C::from_rgb(219, 228, 244),
        (_, false, true) => C::from_rgb(238, 244, 253),
        _ => C::WHITE,
    };
    let ink = if primary {
        C::WHITE
    } else if small {
        BLUE
    } else {
        INK
    };
    let radius = if small { 18 } else { 15 };
    let rect = rect.shrink(if pressed { 1. } else { 0. });
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: if primary { 8 } else { 4 },
        spread: 0,
        color: if primary {
            C::from_rgba_unmultiplied(0, 94, 211, 38)
        } else {
            C::from_black_alpha(13)
        },
    };
    p.add(shadow.as_shape(rect, radius));
    p.rect(
        rect,
        radius,
        fill,
        Stroke::new(0.7, C::from_black_alpha(17)),
        StrokeKind::Inside,
    );
    if response.has_focus() {
        p.rect_stroke(
            rect.expand(2.),
            radius,
            Stroke::new(2., BLUE),
            StrokeKind::Outside,
        );
    }
    let font = emphasis(if small { 13.5 } else { 16. });
    let text = p.layout_no_wrap(label.into(), font, ink);
    let icon_width = if small { 17. } else { 21. };
    let spacing = if small { 6. } else { 9. };
    let start = rect.center().x - (text.size().x + icon_width + spacing) / 2.;
    glyph(
        p,
        pos2(start + icon_width / 2., rect.center().y),
        icon_width,
        icon,
        ink,
    );
    p.galley(
        pos2(
            start + icon_width + spacing,
            rect.center().y - text.size().y / 2.,
        ),
        text,
        ink,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn setting(ui: &mut Ui, title: &str, symbol: Symbol, color: C, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_height(56.);
        let (r, _) = ui.allocate_exact_size(Vec2::splat(28.), Sense::hover());
        ui.painter().rect_filled(r, 8, color);
        glyph(ui.painter(), r.center(), 19., symbol, C::WHITE);
        ui.add_space(3.);
        ui.label(Text::new(title).size(14.5));
        ui.with_layout(Layout::right_to_left(Align::Center), content);
    });
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().line_segment(
        [r.left_center() + vec2(39., 0.), r.right_center()],
        Stroke::new(0.65, LINE),
    );
}

fn formats(ui: &mut Ui, format: &mut Format) -> bool {
    let (r, _) = ui.allocate_exact_size(vec2(174., 32.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 9, CONTROL);
    let mut changed = false;
    for (i, f) in [Format::Png, Format::Jpeg, Format::Bmp]
        .into_iter()
        .enumerate()
    {
        let rect = Rect::from_min_size(r.min + vec2(i as f32 * 58., 0.), vec2(58., 32.));
        let res = ui
            .interact(rect, ui.make_persistent_id(("format", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let text = f.extension().to_uppercase();
        if res.clicked() && *format != f {
            *format = f;
            changed = true;
        }
        let active = *format == f;
        res.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, &text)
        });
        if active {
            let shadow = egui::epaint::Shadow {
                offset: [0, 1],
                blur: 4,
                spread: 0,
                color: C::from_black_alpha(24),
            };
            p.add(shadow.as_shape(rect.shrink(2.), 7));
            p.rect_filled(rect.shrink(2.), 7, C::WHITE);
        } else if res.hovered() {
            p.rect_filled(
                rect.shrink(2.),
                7,
                C::from_black_alpha(if res.is_pointer_button_down_on() {
                    20
                } else {
                    9
                }),
            );
        }
        if res.has_focus() {
            p.rect_stroke(rect, 8, Stroke::new(1.5, BLUE), StrokeKind::Inside);
        }
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            if active {
                emphasis(13.5)
            } else {
                FontId::proportional(13.5)
            },
            INK,
        );
    }
    changed
}

impl Desktop {
    fn preferences(&mut self, ui: &mut Ui) {
        let mut selected = self.settings.binding;
        let mut updated = false;
        egui::Frame::new()
            .fill(C::WHITE)
            .corner_radius(16)
            .stroke(Stroke::new(0.7, LINE))
            .inner_margin(egui::Margin::symmetric(14, 0))
            .shadow(egui::epaint::Shadow {
                offset: [0, 2],
                blur: 6,
                spread: 0,
                color: C::from_black_alpha(7),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.;
                setting(
                    ui,
                    "Global shortcut",
                    Symbol::Keyboard,
                    C::from_rgb(122, 100, 226),
                    |ui| {
                        if platform::is_wayland() {
                            let name = match &self.session.shortcut {
                                platform::Shortcut::Active(s) => s.as_str(),
                                _ => "Desktop settings",
                            };
                            ui.add(egui::Label::new(Text::new(name).color(SECONDARY)).truncate())
                                .on_hover_text(name);
                        } else {
                            egui::ComboBox::from_id_salt("binding")
                                .width(174.)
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
                    },
                );
                divider(ui);
                setting(
                    ui,
                    "Image format",
                    Symbol::Picture,
                    C::from_rgb(12, 159, 116),
                    |ui| {
                        updated |= formats(ui, &mut self.settings.format);
                    },
                );
                divider(ui);
                setting(
                    ui,
                    "Save folder",
                    Symbol::Folder,
                    C::from_rgb(28, 139, 244),
                    |ui| {
                        let dir = self.settings.folder();
                        let name = dir
                            .as_ref()
                            .and_then(|d| d.file_name())
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Choose folder".to_owned());
                        let full = dir.map(|p| p.display().to_string()).unwrap_or_default();
                        let folder = egui::Button::new(Text::new(name).color(BLUE))
                            .truncate()
                            .frame(false);
                        if ui
                            .add_sized([174., 32.], folder)
                            .on_hover_text(full)
                            .clicked()
                            && let Some(path) = rfd::FileDialog::new().pick_folder()
                        {
                            self.settings.directory = Some(path);
                            updated = true;
                        }
                    },
                );
            });
        if selected != self.settings.binding && self.bind(selected) {
            updated = true;
        }
        if updated {
            self.store();
        }
    }

    pub fn launcher(&mut self, root: &mut Ui) {
        let ctx = root.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(22).fill(PANEL))
            .show(root, |ui| {
                if self.account.visible {
                    if self.account.show(ui, &mut self.settings) {
                        self.store();
                    }
                    return;
                }
                if self.updates.visible {
                    if self.updates.show(ui, &mut self.settings, &self.account) {
                        self.store();
                    }
                    return;
                }
                ui.horizontal(|ui| {
                    logo(ui);
                    ui.add_space(4.);
                    ui.label(
                        Text::new("MangoSnip")
                            .font(emphasis(24.))
                            .extra_letter_spacing(-0.65),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action(ui, vec2(106., 35.), Symbol::Share, "Sharing")
                            .on_hover_text("Server, account and gallery")
                            .clicked()
                        {
                            self.account.open(&self.settings);
                        }
                    });
                });
                ui.add_space(13.);
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    ui.spacing_mut().item_spacing.x = 11.;
                    if action(ui, vec2(width - 180., 54.), Symbol::Select, "Capture area").clicked()
                    {
                        self.begin(&ctx);
                    }
                    if action(ui, vec2(169., 54.), Symbol::Picture, "Open image").clicked() {
                        self.open(&ctx);
                    }
                });
                ui.add_space(10.);
                ui.label(Text::new("Capture settings").font(emphasis(14.5)));
                self.preferences(ui);
                let default = if cfg!(target_os = "macos") {
                    "Hold Command while dragging to copy instantly."
                } else {
                    "Hold Ctrl while dragging to copy instantly."
                };
                let text = self
                    .info
                    .as_deref()
                    .or(match &self.session.shortcut {
                        platform::Shortcut::Unavailable(error) => Some(error.as_str()),
                        _ => None,
                    })
                    .unwrap_or(default);
                ui.add_sized(
                    [ui.available_width(), 32.],
                    egui::Label::new(Text::new(text).size(13.).color(SECONDARY)).wrap(),
                )
                .on_hover_text(text);
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        if self.shell.has_tray()
                            && action(ui, vec2(129., 34.), Symbol::Tray, "Hide to tray").clicked()
                        {
                            self.hide_to_tray(&ctx);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_sized(
                                    [65., 32.],
                                    egui::Button::new(Text::new("Quit").color(SECONDARY))
                                        .frame(false),
                                )
                                .clicked()
                            {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            let title = if self.updates.ready() {
                                "Update ready"
                            } else {
                                "Updates"
                            };
                            let button = egui::Button::new(Text::new(title).color(BLUE))
                                .frame_when_inactive(self.updates.ready());
                            if ui
                                .add(button)
                                .on_hover_text(concat!(
                                    "MangoSnip ",
                                    env!("CARGO_PKG_VERSION"),
                                    " · Software update"
                                ))
                                .clicked()
                            {
                                self.updates.open(&ctx);
                            }
                        });
                    });
                });
            });
    }
}
