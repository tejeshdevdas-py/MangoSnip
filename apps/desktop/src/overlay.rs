use crate::{
    text,
    tools::{Command, Tool, Toolbars, Tools, glass},
    ui::{BLUE, INK},
};
use editor::{
    Action, Document, FrameSet, Input, Rect as Area, RenderedCrop, Selection, flatten, plan_crop,
};
use eframe::egui::{self, Color32 as C, Pos2, Rect, Stroke, StrokeKind, Vec2, pos2, vec2};
use egui::{CursorIcon, Event, Key, PointerButton, TextureHandle};
#[cfg(test)]
#[path = "overlay_tests.rs"]
mod tests;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Request {
    Copy,
    QuickSave,
    SaveAs,
    Print,
    Share,
    Cancel,
}
struct View {
    canvas: Rect,
    area: Area,
    scale: f32,
}
impl View {
    fn new(screen: Rect, area: Area) -> Self {
        let units = vec2(area.width() as f32, area.height() as f32);
        let scale = (screen.width() / units.x).min(screen.height() / units.y);
        Self {
            canvas: Rect::from_center_size(screen.center(), units * scale),
            area,
            scale,
        }
    }
    fn map(&self, p: [i32; 2]) -> Pos2 {
        self.canvas.min
            + vec2(
                (p[0] - self.area.left) as f32,
                (p[1] - self.area.top) as f32,
            ) * self.scale
    }
    fn rect(&self, r: Area) -> Rect {
        Rect::from_min_max(self.map([r.left, r.top]), self.map([r.right, r.bottom]))
    }
    fn coords(&self, p: Pos2) -> [i32; 2] {
        let v = (p - self.canvas.min) / self.scale;
        self.area.clamp([
            self.area.left.saturating_add(v.x.round() as i32),
            self.area.top.saturating_add(v.y.round() as i32),
        ])
    }
}
fn texture(ctx: &egui::Context, p: &image::RgbaImage) -> TextureHandle {
    let max = ctx.input(|i| i.max_texture_side) as u32;
    let small;
    let img = if p.width().max(p.height()) > max {
        let factor = max as f64 / p.width().max(p.height()) as f64;
        small = image::imageops::resize(
            p,
            ((p.width() as f64 * factor) as u32).max(1),
            ((p.height() as f64 * factor) as u32).max(1),
            image::imageops::FilterType::Nearest,
        );
        &small
    } else {
        p
    };
    ctx.load_texture(
        "frozen",
        egui::ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        ),
        egui::TextureOptions::NEAREST,
    )
}
fn label(p: &egui::Painter, anchor: impl FnOnce(Vec2) -> Pos2, text: impl Into<String>, color: C) {
    let galley = p.layout(
        text.into(),
        egui::FontId::proportional(13.),
        color,
        (p.clip_rect().width() - 34.).max(40.),
    );
    let sz = galley.size() + vec2(24., 11.);
    let at = anchor(sz)
        .max(p.clip_rect().min + Vec2::splat(5.))
        .min(p.clip_rect().max - sz - Vec2::splat(5.));
    glass(p, Rect::from_min_size(at, sz), 14.);
    p.galley(at + vec2(12., 5.5), galley, color);
}
pub struct Overlay {
    frames: FrameSet,
    textures: Vec<TextureHandle>,
    selection: Selection,
    doc: Document,
    tools: Tools,
    pub text_style: text::Preferences,
    preview: Option<(Area, TextureHandle)>,
    pub error: Option<String>,
}
impl Overlay {
    pub fn new(ctx: &egui::Context, frames: FrameSet) -> Self {
        let textures = frames
            .frames()
            .iter()
            .map(|f| texture(ctx, f.pixels()))
            .collect();
        Self {
            selection: Selection::new(frames.bounds()),
            frames,
            textures,
            doc: Document::default(),
            tools: Tools::default(),
            text_style: text::Preferences::default(),
            preview: None,
            error: None,
        }
    }
    pub fn export(&self) -> Result<RenderedCrop, editor::CropError> {
        let r = self.selection.area().ok_or(editor::CropError::Empty)?;
        Ok(flatten(
            &self.frames,
            &plan_crop(&self.frames, r)?,
            self.doc.edits(),
        ))
    }
    pub fn dimensions(&self) -> Result<[u32; 2], editor::CropError> {
        let area = self.selection.area().ok_or(editor::CropError::Empty)?;
        Ok(plan_crop(&self.frames, area)?.size())
    }

    // Keep the frozen selection visible without forwarding modal events to
    // the raw input handler. In particular, retries render the same edits.
    pub fn backdrop(&mut self, ctx: &egui::Context) {
        let screen = ctx.viewport_rect();
        if screen.width() >= 1. && screen.height() >= 1. {
            let painter = ctx
                .layer_painter(egui::LayerId::background())
                .with_clip_rect(screen);
            self.draw(
                ctx,
                &View::new(screen, self.frames.bounds()),
                &painter,
                None,
            );
        }
    }
    fn dragging(&self) -> bool {
        self.selection.dragging() || !self.tools.points.is_empty()
    }
    fn apply(&mut self, cmd: Command) -> Option<Request> {
        match cmd {
            Command::Copy => return Some(Request::Copy),
            Command::Save => return Some(Request::SaveAs),
            Command::Close => return Some(Request::Cancel),
            Command::Print => return Some(Request::Print),
            Command::Share => return Some(Request::Share),
            Command::Undo => {
                self.doc.undo();
                self.preview = None;
            }
            Command::Redo => {
                self.doc.redo();
                self.preview = None;
            }
            _ => self.tools.option(cmd),
        }
        None
    }
    fn draw(
        &mut self,
        ctx: &egui::Context,
        v: &View,
        p: &egui::Painter,
        hover: Option<Pos2>,
    ) -> Option<Toolbars> {
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        let screen = p.clip_rect();
        p.rect_filled(screen, 0, C::BLACK);
        for (frame, tex) in self.frames.frames().iter().zip(&self.textures) {
            p.image(tex.id(), v.rect(frame.bounds()), uv, C::WHITE);
        }
        let dim = C::from_rgba_unmultiplied(13, 20, 35, 101);
        let Some(area) = self.selection.area() else {
            p.rect_filled(screen, 0, dim);
            let pos = hover
                .map(|pt| pt + vec2(20., 20.))
                .unwrap_or(screen.center());
            label(p, |_| pos, "Drag to select   ·   Esc to cancel", INK);
            return None;
        };
        let r = v.rect(area);
        for (lo, hi) in [
            (screen.min, pos2(screen.right(), r.top())),
            (pos2(screen.left(), r.bottom()), screen.max),
            (pos2(screen.left(), r.top()), r.left_bottom()),
            (r.right_top(), pos2(screen.right(), r.bottom())),
        ] {
            p.rect_filled(Rect::from_min_max(lo, hi), 0, dim);
        }
        if !self.doc.edits().is_empty() && !self.selection.dragging() {
            if self.preview.as_ref().map(|(a, _)| *a) != Some(area) {
                self.preview = self
                    .export()
                    .ok()
                    .map(|crop| (area, texture(ctx, &crop.pixels)));
            }
            if let Some((_, t)) = &self.preview {
                p.image(t.id(), r, uv, C::WHITE);
            }
        }
        if let Some(edit) = self.tools.stroke(ctx.input(|i| i.modifiers.shift)) {
            use editor::Edit::*;
            let local = p.with_clip_rect(r);
            let line = |[r, g, b]: [u8; 3], w: f32| Stroke::new(w * v.scale, C::from_rgb(r, g, b));
            match edit {
                Line {
                    from,
                    to,
                    color,
                    width,
                } => {
                    local.line_segment([v.map(from), v.map(to)], line(color, width));
                }
                Arrow {
                    from,
                    to,
                    color,
                    width,
                } => {
                    local.arrow(v.map(from), v.map(to) - v.map(from), line(color, width));
                }
                Rectangle { area, width, color } => {
                    local.rect_stroke(v.rect(area), 0, line(color, width), StrokeKind::Middle);
                }
                Blur { area, .. } => {
                    local.rect_filled(v.rect(area), 0, C::from_gray(115));
                }
                Pen {
                    points,
                    color,
                    width,
                }
                | Brush {
                    points,
                    color,
                    width,
                }
                | Marker {
                    points,
                    color,
                    width,
                } => {
                    let mut stroke = line(color, width);
                    if self.tools.tool == Tool::Marker {
                        stroke.color = stroke.color.gamma_multiply(0.45);
                    }
                    local.add(egui::Shape::line(
                        points.into_iter().map(|p| v.map(p)).collect(),
                        stroke,
                    ));
                }
                Text { .. } => {}
            }
        }
        p.rect_stroke(
            r.expand(1.5),
            0,
            Stroke::new(0.7, C::from_white_alpha(210)),
            StrokeKind::Outside,
        );
        p.rect_stroke(r, 0, Stroke::new(1.5, BLUE), StrokeKind::Outside);
        if !self.selection.dragging() {
            for x in [r.left(), r.center().x, r.right()] {
                for y in [r.top(), r.center().y, r.bottom()] {
                    if x != r.center().x || y != r.center().y {
                        let at = pos2(x, y);
                        p.circle_filled(at + vec2(0., 0.7), 5.4, C::from_black_alpha(48));
                        p.circle(at, 4.2, BLUE, Stroke::new(1.5, C::WHITE));
                    }
                }
            }
        }
        let dims = plan_crop(&self.frames, area)
            .map(|p| format!("{} × {} px", p.size()[0], p.size()[1]))
            .unwrap_or_else(|e| e.to_string());
        let bars = Toolbars::layout(screen, r);
        label(p, |size| bars.label_origin(screen, r, size), dims, INK);
        if self.dragging() {
            None
        } else {
            self.tools.draw_bars(p, screen, &bars, hover, &self.doc);
            Some(bars)
        }
    }
    pub fn show(&mut self, ctx: &egui::Context) -> Option<Request> {
        let screen = ctx.viewport_rect();
        if screen.width() < 1. || screen.height() < 1. {
            return None;
        }
        let v = View::new(screen, self.frames.bounds());
        let hover = ctx.pointer_hover_pos();
        let pointer = hover.unwrap_or(screen.center());
        self.selection
            .set_handle_radius((5. / v.scale).ceil() as i32);
        let p = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(screen);
        let bars = self.draw(ctx, &v, &p, hover);
        let toolbar_at = |pos| bars.as_ref().filter(|bar| bar.contains(pos));
        if let Some(err) = &self.error {
            label(
                &p,
                |_| pos2(20., screen.bottom() - 46.),
                err,
                C::from_rgb(180, 34, 28),
            );
        }
        if self.tools.tool == Tool::Text {
            text::discover(ctx);
        }
        if let Some(draft) = &mut self.tools.text {
            match draft.show(ctx, &self.doc) {
                text::Action::Continue => return None,
                text::Action::Cancel => self.tools.text = None,
                text::Action::Apply => {
                    self.text_style = self.tools.text.take().unwrap().commit(&mut self.doc);
                    self.preview = None;
                }
            }
            ctx.request_repaint();
            return None;
        }
        let pt = v.coords(pointer);
        let cursor = if hover.and_then(toolbar_at).is_some() {
            CursorIcon::PointingHand
        } else if self.tools.tool == Tool::Text && text::hit(&self.doc, pt).is_some() {
            CursorIcon::Text
        } else if self.tools.tool != Tool::Select {
            CursorIcon::Crosshair
        } else {
            match self.selection.hit_edge(pt) {
                [0, 0] if self.selection.area().is_some_and(|r| r.contains(pt)) => CursorIcon::Move,
                [0, 0] => CursorIcon::Crosshair,
                [0, _] => CursorIcon::ResizeVertical,
                [_, 0] => CursorIcon::ResizeHorizontal,
                [a, b] if a == b => CursorIcon::ResizeNwSe,
                _ => CursorIcon::ResizeNeSw,
            }
        };
        ctx.set_cursor_icon(cursor);
        let (events, double_click) = ctx.input(|i| {
            // egui reports a double-click for the whole frame. The first release
            // can be in this same batch and must still count as a single click.
            let double_click = if i.pointer.button_double_clicked(PointerButton::Primary) {
                i.events.iter().rposition(|event| {
                    matches!(
                        event,
                        Event::PointerButton {
                            button: PointerButton::Primary,
                            pressed: false,
                            ..
                        }
                    )
                })
            } else {
                None
            };
            (i.events.clone(), double_click)
        });
        for (index, event) in events.into_iter().enumerate() {
            // A live stroke (including blur) is only a preview until button-up.
            // Process the release before permitting any output or history command.
            let dragging = self.dragging();
            let ready = !dragging && self.selection.area().is_some();
            let input = match event {
                Event::Copy if ready => Input::Copy,
                Event::Cut => Input::Cancel,
                Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } => {
                    let ctrl = modifiers.command;
                    match key {
                        Key::Escape => Input::Cancel,
                        Key::X if ctrl => Input::Cancel,
                        _ if dragging => continue,
                        Key::C if ctrl && ready => Input::Copy,
                        Key::S if ctrl && ready && modifiers.shift => return Some(Request::SaveAs),
                        Key::S if ctrl && ready => Input::Save,
                        Key::P if ctrl && ready => return Some(Request::Print),
                        Key::D if ctrl && ready && !repeat => return Some(Request::Share),
                        Key::A if ctrl && !repeat => Input::Toggle(if modifiers.shift {
                            self.frames.bounds()
                        } else {
                            self.frames.monitor_at(pt)
                        }),
                        Key::Z | Key::Y if ctrl => {
                            ctx.request_repaint();
                            self.apply(if key == Key::Y || modifiers.shift {
                                Command::Redo
                            } else {
                                Command::Undo
                            });
                            continue;
                        }
                        Key::ArrowUp => Input::Nudge([0, -1], modifiers.shift),
                        Key::ArrowDown => Input::Nudge([0, 1], modifiers.shift),
                        Key::ArrowRight => Input::Nudge([1, 0], modifiers.shift),
                        Key::ArrowLeft => Input::Nudge([-1, 0], modifiers.shift),
                        _ => continue,
                    }
                }
                Event::PointerButton {
                    button: PointerButton::Secondary,
                    pressed: true,
                    ..
                } => Input::Cancel,
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } => {
                    self.error = None;
                    if !dragging && let Some(bars) = toolbar_at(pos) {
                        ctx.request_repaint();
                        if let Some(cmd) = bars.command_at(pos) {
                            return self.apply(cmd);
                        }
                        continue;
                    }
                    if !v.canvas.contains(pos) {
                        continue;
                    }
                    let point = v.coords(pos);
                    if self.selection.area().is_some_and(|r| r.contains(point))
                        && self.tools.tool != Tool::Select
                    {
                        if self.tools.tool == Tool::Text {
                            self.tools.text = Some(text::Draft::open(
                                &self.doc,
                                point,
                                self.tools.color(),
                                &self.text_style,
                            ));
                            ctx.request_repaint();
                            return None;
                        }
                        self.tools.points.push(point);
                        ctx.request_repaint();
                        continue;
                    }
                    Input::Press(point, modifiers.command)
                }
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                } => {
                    if !self.tools.points.is_empty() {
                        self.tools.points.push(v.coords(pos));
                        if let Some(edit) = self.tools.stroke(modifiers.shift) {
                            self.doc.apply(edit);
                            self.preview = None;
                        }
                        self.tools.points.clear();
                        ctx.request_repaint();
                        continue;
                    }
                    if !self.selection.dragging() {
                        continue;
                    }
                    let point = v.coords(pos);
                    if double_click == Some(index)
                        && self.selection.area().is_some_and(|r| r.contains(point))
                        && self.selection.hit_edge(point) == [0, 0]
                    {
                        self.selection.apply(Input::Release(point));
                        Input::Toggle(self.frames.monitor_at(point))
                    } else {
                        Input::Release(point)
                    }
                }
                Event::PointerMoved(pos) => {
                    if !self.tools.points.is_empty() {
                        let point = v.coords(pos);
                        if self.tools.points.last() != Some(&point) {
                            self.tools.points.push(point);
                        }
                        ctx.request_repaint();
                        continue;
                    }
                    if !self.selection.dragging() {
                        continue;
                    }
                    Input::Motion(v.coords(pos))
                }
                _ => continue,
            };
            ctx.request_repaint();
            if let Some(action) = self.selection.apply(input) {
                return Some(match action {
                    Action::Copy => Request::Copy,
                    Action::Save => Request::QuickSave,
                    Action::Cancel => Request::Cancel,
                });
            }
        }
        None
    }
}
