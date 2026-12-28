use crate::{
    tools::{PALETTE, primary, sheet},
    ui::{BLUE, INK, SECONDARY},
};
use editor::{Document, Edit, TextFont};
use eframe::egui::{self, Color32, RichText, Stroke, vec2};
use serde::{Deserialize, Serialize};
use std::sync::{Once, OnceLock};

const MIN_SIZE: u16 = 6;
const MAX_SIZE: u16 = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub font: String,
    pub size: u16,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            font: TextFont::default().name().into(),
            size: 24,
        }
    }
}

struct Catalog {
    db: fontdb::Database,
    families: Vec<String>,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

// Scanning system font files should never delay a screen capture.
pub fn discover(ctx: &egui::Context) {
    static START: Once = Once::new();
    START.call_once(|| {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            CATALOG.get_or_init(|| {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                let mut families: Vec<_> = db
                    .faces()
                    .filter_map(|face| face.families.first())
                    .map(|(name, _)| name.clone())
                    .filter(|s| !s.starts_with('.') && !s.is_empty())
                    .collect();
                families.sort_by_cached_key(|s| s.to_lowercase());
                families.dedup();
                Catalog { db, families }
            });
            ctx.request_repaint();
        });
    });
}

fn load_font(name: &str, doc: &Document) -> Option<TextFont> {
    for f in [TextFont::default(), TextFont::monospace()] {
        if name == f.name() {
            return Some(f);
        }
    }
    for edit in doc.edits() {
        if let Edit::Text { font, .. } = edit
            && font.name() == name
        {
            return Some(font.clone());
        }
    }
    let db = &CATALOG.get()?.db;
    let id = db.query(&fontdb::Query {
        families: &[fontdb::Family::Name(name)],
        ..Default::default()
    })?;
    db.with_face_data(id, |data, index| {
        TextFont::from_bytes(name.to_owned(), data.to_vec(), index)
    })?
}

pub fn hit(doc: &Document, [x, y]: [i32; 2]) -> Option<usize> {
    doc.edits().iter().rposition(|edit| {
        let Edit::Text {
            at,
            text,
            font,
            size,
            ..
        } = edit
        else {
            return false;
        };
        let dx = x.saturating_sub(at[0]) as f32;
        let dy = y.saturating_sub(at[1]) as f32;
        if dx < -2. || dy < -2. {
            return false;
        }
        let [w, h] = font.measure(text, *size);
        dx <= w + 2. && dy <= h + 2.
    })
}

pub struct Draft {
    index: Option<usize>,
    at: [i32; 2],
    note: String,
    color: [u8; 3],
    size: u16,
    font: TextFont,
    pending: Option<String>,
    message: Option<String>,
    first: bool,
    search: String,
    searching: bool,
    preview: Option<egui::TextureHandle>,
}

pub enum Action {
    Continue,
    Cancel,
    Apply,
}

impl Draft {
    pub fn open(doc: &Document, at: [i32; 2], color: [u8; 3], prefs: &Preferences) -> Self {
        let index = hit(doc, at);
        let mut draft = Self {
            at,
            index,
            color,
            size: prefs.size.clamp(MIN_SIZE, MAX_SIZE),
            note: String::new(),
            font: TextFont::default(),
            pending: None,
            message: None,
            first: true,
            search: String::new(),
            searching: false,
            preview: None,
        };
        if let Some(i) = index
            && let Edit::Text {
                at,
                text,
                color,
                size,
                font,
            } = &doc.edits()[i]
        {
            draft.at = *at;
            draft.note = text.clone();
            draft.color = *color;
            draft.size = (*size as u16).clamp(MIN_SIZE, MAX_SIZE);
            draft.font = font.clone();
        } else {
            draft.choose_font(&prefs.font, doc);
        }
        draft
    }

    fn choose_font(&mut self, name: &str, doc: &Document) {
        self.message = None;
        self.pending = None;
        if let Some(font) = load_font(name, doc) {
            self.font = font;
            self.preview = None;
        } else if CATALOG.get().is_none() {
            self.pending = Some(name.to_owned());
        } else {
            self.message = Some(format!("Can't load {name}. Using {}.", self.font.name()));
        }
    }

    pub fn commit(self, doc: &mut Document) -> Preferences {
        let prefs = Preferences {
            font: self.font.name().into(),
            size: self.size,
        };
        let edit = Edit::Text {
            at: self.at,
            text: self.note,
            color: self.color,
            font: self.font,
            size: f32::from(self.size),
        };
        if let Some(i) = self.index {
            doc.replace(i, edit);
        } else {
            doc.apply(edit);
        }
        prefs
    }

    fn font_menu(&mut self, ui: &mut egui::Ui, doc: &Document) {
        let mut selected = None;
        let response = egui::ComboBox::from_id_salt("font-family")
            .selected_text(self.pending.as_deref().unwrap_or(self.font.name()))
            .truncate()
            .width(ui.available_width())
            .height(224.)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.spacing_mut().item_spacing.y = 3.;
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(f32::INFINITY)
                        .hint_text("Find a font"),
                );
                if !self.searching {
                    search.request_focus();
                }
                let query = self.search.trim().to_lowercase();
                let bundled = [TextFont::default(), TextFont::monospace()];
                let names = bundled.iter().map(TextFont::name).chain(
                    CATALOG
                        .get()
                        .into_iter()
                        .flat_map(|list| list.families.iter())
                        .map(String::as_str)
                        .filter(|s| !bundled.iter().any(|f| f.name() == *s)),
                );
                let mut matches = 0;
                for name in names.filter(|s| query.is_empty() || s.to_lowercase().contains(&query))
                {
                    matches += 1;
                    if ui
                        .selectable_label(name == self.font.name(), name)
                        .clicked()
                        || (matches == 1
                            && !query.is_empty()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        selected = Some(name.to_owned());
                        ui.close();
                        break;
                    }
                }
                if CATALOG.get().is_none() {
                    ui.weak("Loading installed fonts…");
                } else if matches == 0 {
                    ui.weak("No matching fonts");
                }
            });
        self.searching = response.inner.is_some() && selected.is_none();
        if !self.searching {
            self.search.clear();
        }
        if let Some(name) = selected {
            self.choose_font(&name, doc);
        }
    }

    fn size_picker(&mut self, ui: &mut egui::Ui) {
        let old = self.size;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ui
                .add_enabled(
                    self.size > MIN_SIZE,
                    egui::Button::new("−").min_size(vec2(31., 31.)),
                )
                .clicked()
            {
                self.size -= 1;
            }
            ui.add(
                egui::DragValue::new(&mut self.size)
                    .range(MIN_SIZE..=MAX_SIZE)
                    .suffix(" px")
                    .min_size(vec2(68., 31.)),
            )
            .on_hover_text("Click to type a size or drag to adjust");
            if ui
                .add_enabled(
                    self.size < MAX_SIZE,
                    egui::Button::new("+").min_size(vec2(31., 31.)),
                )
                .clicked()
            {
                self.size += 1;
            }
        });
        if self.size != old {
            self.preview = None;
        }
    }

    fn colors(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.x = 3.;
        for rgb in PALETTE.into_iter().rev() {
            let (r, response) = ui.allocate_exact_size(vec2(24., 26.), egui::Sense::click());
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.color = rgb;
                self.preview = None;
            }
            let [r8, g, b] = rgb;
            ui.painter().circle(
                r.center(),
                8.,
                Color32::from_rgb(r8, g, b),
                Stroke::new(0.7, Color32::from_black_alpha(35)),
            );
            if self.color == rgb {
                ui.painter()
                    .circle_stroke(r.center(), 10.9, Stroke::new(1.7, BLUE));
            }
        }
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let light_ink =
            self.color.iter().map(|&v| u16::from(v)).sum::<u16>() > 445 || self.color[1] > 170;
        let bg = if light_ink {
            [41, 43, 50]
        } else {
            [245, 245, 247]
        };
        let [r, g, b] = bg;
        egui::Frame::new()
            .fill(Color32::from_rgb(r, g, b))
            .corner_radius(10)
            .inner_margin(12)
            .show(ui, |ui| {
                let w = ui.available_width().max(1.);
                let h = 64.;
                let dpi = ui.ctx().pixels_per_point();
                let dims = [(w * dpi).ceil() as u32, (h * dpi).ceil() as u32];
                let size = f32::from(self.size).min(h);
                if self
                    .preview
                    .as_ref()
                    .is_none_or(|t| t.resolution() != dims.map(|d| d as usize))
                {
                    let sample = if self.note.is_empty() {
                        "MangoSnip"
                    } else {
                        &self.note
                    };
                    let image = self.font.preview(sample, size * dpi, self.color, bg, dims);
                    self.preview = Some(ui.ctx().load_texture(
                        "text-preview",
                        egui::ColorImage::from_rgba_unmultiplied(
                            dims.map(|d| d as usize),
                            image.as_raw(),
                        ),
                        egui::TextureOptions::LINEAR,
                    ));
                }
                let (rect, _) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
                let image_rect = rect.translate(vec2(0., (h - size) * 0.5));
                ui.painter().with_clip_rect(rect).image(
                    self.preview.as_ref().unwrap().id(),
                    image_rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            });
    }

    pub fn show(&mut self, ctx: &egui::Context, doc: &Document) -> Action {
        discover(ctx);
        if CATALOG.get().is_some()
            && let Some(name) = self.pending.take()
        {
            self.choose_font(&name, doc);
        }
        let popup = egui::Popup::is_any_open(ctx);
        let enter = !popup && ctx.input(|i| i.key_pressed(egui::Key::Enter));
        let mut accept = false;
        let mut cancel = !popup && ctx.input(|i| i.key_pressed(egui::Key::Escape));
        sheet("add-text").show(ctx, |ui| {
            let width = (ctx.viewport_rect().width() - 60.).clamp(150., 412.);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 12.;
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if self.index.is_none() {
                        "Add text"
                    } else {
                        "Edit text"
                    })
                    .strong()
                    .size(20.)
                    .color(INK),
                );
                if width >= 304. {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.colors(ui)
                    });
                }
            });
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.note)
                    .desired_width(f32::INFINITY)
                    .margin(10)
                    .text_color(INK)
                    .hint_text("Type a note"),
            );
            if self.first {
                field.request_focus();
                self.first = false;
            }
            if field.changed() {
                self.preview = None;
            }
            accept = enter && (field.has_focus() || field.lost_focus());
            let label = |s: &str| RichText::new(s).color(SECONDARY).size(12.5);
            let font_picker = |ui: &mut egui::Ui, draft: &mut Self| {
                ui.spacing_mut().item_spacing.y = 5.;
                ui.label(label("Font"));
                draft.font_menu(ui, doc);
            };
            let size_picker = |ui: &mut egui::Ui, draft: &mut Self| {
                ui.spacing_mut().item_spacing.y = 5.;
                ui.label(label("Size"));
                draft.size_picker(ui);
            };
            if width >= 304. {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.;
                    ui.vertical(|ui| {
                        ui.set_width(width - 162.);
                        font_picker(ui, self);
                    });
                    ui.vertical(|ui| size_picker(ui, self));
                });
            } else {
                ui.vertical(|ui| font_picker(ui, self));
                ui.vertical(|ui| size_picker(ui, self));
            }
            if let Some(msg) = &self.message {
                ui.weak(msg);
            }
            if ctx.viewport_rect().height() >= 380. {
                self.preview(ui);
            }
            let ready = !self.note.trim().is_empty() && self.pending.is_none();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                accept |= ui.add_enabled_ui(ready, |ui| primary(ui, "Apply")).inner;
                cancel |= ui
                    .add(egui::Button::new("Cancel").min_size(vec2(70., 34.)))
                    .clicked();
                if self.size > 64 && width >= 304. {
                    ui.label(label("Preview scaled to fit"));
                }
            });
            accept &= ready;
        });
        if cancel {
            Action::Cancel
        } else if accept {
            Action::Apply
        } else {
            Action::Continue
        }
    }
}
