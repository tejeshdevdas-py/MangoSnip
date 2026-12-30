use crate::{
    settings::Settings,
    share::{Job, Published, composer},
    ui::{BLUE, INK, LINE, PANEL, SECONDARY},
};
use client::{Client, ClientError, normalize_origin};
use eframe::egui::{self, Color32 as Color, RichText as Text, Stroke, vec2};
use protocol::{Gallery, Share, ShareReceipt};
use uuid::Uuid;

const PAGE: u32 = 12;
const LOADING: &str = "Loading gallery…";
const SIGNING_IN: &str = "Finish sign-in in your browser";

const RED: Color = Color::from_rgb(196, 39, 39);

fn group(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(Color::WHITE)
        .corner_radius(16)
        .stroke(Stroke::new(0.7, LINE))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 0,
            color: Color::from_black_alpha(9),
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(9., 10.);
            content(ui);
        });
}

fn hint(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(Text::new(text).size(13.).color(SECONDARY)).wrap());
}

fn action(ui: &mut egui::Ui, title: &str, width: f32, tint: Option<Color>) -> bool {
    let mut button = egui::Button::new(
        Text::new(title)
            .size(14.)
            .strong()
            .color(if tint.is_some() { Color::WHITE } else { INK }),
    )
    .min_size(vec2(width, 35.))
    .corner_radius(10);
    if let Some(color) = tint {
        button = button.fill(color).stroke(Stroke::NONE);
    }
    let response = ui.add(button);
    if tint.is_some() && response.hovered() {
        let opacity = if response.is_pointer_button_down_on() {
            40
        } else {
            14
        };
        ui.painter()
            .rect_filled(response.rect, 10, Color::from_black_alpha(opacity));
    }
    response.clicked()
}

fn field(ui: &mut egui::Ui, text: &mut String, limit: usize, title: &str, enabled: bool) -> bool {
    ui.horizontal(|ui| {
        let width = ui.available_width() - 76. - ui.spacing().item_spacing.x;
        ui.add(
            egui::TextEdit::singleline(text)
                .char_limit(limit)
                .desired_width(width)
                .min_size(vec2(0., 35.))
                .align(egui::Align2::LEFT_CENTER)
                .margin(egui::Margin::symmetric(10, 6))
                .background_color(PANEL),
        );
        ui.add_enabled_ui(enabled, |ui| {
            action(ui, title, 76., enabled.then_some(BLUE))
        })
        .inner
    })
    .inner
}

fn profile(ui: &mut egui::Ui, user: Option<&str>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.;
        let (r, _) = ui.allocate_exact_size(vec2(44., 44.), egui::Sense::hover());
        let p = ui.painter();
        let c = r.center();
        p.circle_filled(c, 22., Color::from_rgb(227, 240, 255));
        p.circle_filled(c - vec2(0., 6.), 5.7, BLUE);
        p.add(egui::Shape::convex_polygon(
            vec![
                c + vec2(-11., 8.),
                c + vec2(-9., 4.),
                c + vec2(-5., 2.),
                c + vec2(0., 1.4),
                c + vec2(5., 2.),
                c + vec2(9., 4.),
                c + vec2(11., 8.),
                c + vec2(10., 10.),
                c + vec2(-10., 10.),
            ],
            BLUE,
            Stroke::NONE,
        ));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.add(
                egui::Label::new(
                    Text::new(user.unwrap_or("Guest"))
                        .heading()
                        .size(18.)
                        .strong()
                        .color(INK),
                )
                .truncate(),
            );
            hint(
                ui,
                if user.is_some() {
                    "New uploads appear in your gallery."
                } else {
                    "Sign in to keep new uploads in your gallery."
                },
            );
        });
    });
}

fn link_row(ui: &mut egui::Ui, title: &str, url: &str, width: u32, height: u32) -> bool {
    let size = Text::new(format!("{width} × {height}"))
        .color(SECONDARY)
        .size(12.);
    ui.add(
        egui::Button::new(Text::new(title).color(INK))
            .right_text(size)
            .truncate()
            .min_size(vec2(ui.available_width(), 37.))
            .frame_when_inactive(false),
    )
    .on_hover_text(url)
    .clicked()
}

enum Update {
    Login(Client),
    Logout,
    Links(u64, Gallery),
    Revoked(String),
    Caption(Share),
}

#[derive(Default)]
pub struct Account {
    pub visible: bool,
    address: String,
    // Both desktop sessions and guest deletion keys live only in memory.
    signed_in: Option<Client>,
    guests: Vec<Published>,
    gallery: Option<(u64, Gallery)>,
    selected: Option<Published>,
    caption: Option<String>,
    confirming: bool,
    pending: Option<(&'static str, Job<Update>)>,
    message: Option<String>,
    // On Linux the clipboard owner must survive a page change.
    clipboard: Option<arboard::Clipboard>,
}

impl Account {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn restart_warning(&self) -> Option<&'static str> {
        if !self.guests.is_empty() {
            Some(
                "Restarting clears guest deletion keys and signs you out. Revoke any guest links you need to remove in Sharing first.",
            )
        } else if self.signed_in.is_some() {
            Some("Restarting signs you out of Sharing.")
        } else {
            None
        }
    }

    pub fn open(&mut self, settings: &Settings) {
        self.address = settings.origin().to_owned();
        self.visible = true;
        if matches!(self.pending, Some((LOADING, _))) {
            self.pending = None;
        }
        self.gallery = None;
        self.selected = None;
        self.caption = None;
        self.confirming = false;
    }

    pub fn client(&self, settings: &Settings) -> Result<Client, String> {
        if let Some(client) = &self.signed_in {
            if client.origin() != settings.origin() {
                return Err("The server changed. Sign in again from Sharing.".into());
            }
            return Ok(client.clone());
        }
        Client::new(settings.origin()).map_err(|e| e.to_string())
    }

    pub fn published(&mut self, link: Published, settings: &Settings) {
        self.open(settings);
        if link.client.username().is_none() {
            self.guests.insert(0, link.clone());
        } else {
            self.caption = Some(String::new());
            self.gallery = None;
        }
        self.selected = Some(link);
        self.message = None;
    }

    fn login(&mut self, ctx: &egui::Context, origin: String) {
        self.message = None;
        self.pending = Some((
            SIGNING_IN,
            Job::start(ctx, async move {
                let client = Client::new(&origin).map_err(|e| e.to_string())?;
                let flow = client.begin_login().await.map_err(|e| e.to_string())?;
                webbrowser::open(flow.authorization_url())
                    .map_err(|_| "Could not open your browser.")?;
                flow.finish()
                    .await
                    .map(Update::Login)
                    .map_err(|e| e.to_string())
            }),
        ));
    }

    fn logout(&mut self, ctx: &egui::Context) {
        self.selected = None;
        self.caption = None;
        self.gallery = None;
        self.message = None;
        let Some(client) = self.signed_in.take() else {
            return;
        };
        // The local credential is discarded even if the old server is offline.
        self.pending = Some((
            "Signing out…",
            Job::start(ctx, async move {
                match client.logout().await {
                    Ok(()) | Err(ClientError::Unauthorized) => Ok(Update::Logout),
                    Err(_) => Err("Signed out locally. The server could not confirm revocation. The old session will expire.".into()),
                }
            }),
        ));
    }

    fn load(&mut self, ctx: &egui::Context, offset: u64) {
        let Some(client) = self.signed_in.clone() else {
            return;
        };
        self.message = None;
        self.pending = Some((
            LOADING,
            Job::start(ctx, async move {
                client
                    .gallery(PAGE, offset)
                    .await
                    .map(|page| Update::Links(offset, page))
                    .map_err(|e| e.to_string())
            }),
        ));
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(update) = self.pending.as_ref().and_then(|(_, job)| job.poll(ctx)) else {
            return;
        };
        self.pending = None;
        self.message = match update {
            Err(error) => Some(error),
            Ok(Update::Login(client)) => {
                self.signed_in = Some(client);
                None
            }
            Ok(Update::Logout) => Some("Signed out of the desktop app.".into()),
            Ok(Update::Links(offset, page)) => {
                self.gallery = Some((offset, page));
                None
            }
            Ok(Update::Revoked(id)) => {
                self.guests.retain(|entry| entry.receipt.id != id);
                if self.selected.as_ref().is_some_and(|s| s.receipt.id == id) {
                    self.selected = None;
                    self.caption = None;
                }
                self.gallery = None;
                Some("Link revoked.".into())
            }
            Ok(Update::Caption(share)) => {
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|s| s.receipt.id == share.id)
                {
                    self.caption = Some(share.caption.clone());
                }
                if let Some((_, page)) = &mut self.gallery
                    && let Some(item) = page.items.iter_mut().find(|item| item.id == share.id)
                {
                    *item = share;
                }
                Some("Caption saved.".into())
            }
        };
    }

    fn browser(&mut self, url: &str) {
        self.message = webbrowser::open(url)
            .err()
            .map(|_| "Could not open your browser.".into());
    }

    fn copy(&mut self, url: &str) -> Result<(), arboard::Error> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        self.clipboard.as_mut().unwrap().set_text(url)
    }

    fn detail(&mut self, ui: &mut egui::Ui, link: Published) {
        let ctx = ui.ctx().clone();
        let receipt = &link.receipt;
        group(ui, |ui| {
            ui.label(
                Text::new("Anyone with the link")
                    .heading()
                    .size(17.)
                    .strong()
                    .color(INK),
            );
            hint(
                ui,
                format!(
                    "{} × {} px  ·  {}",
                    receipt.width,
                    receipt.height,
                    link.client.username().unwrap_or("Guest")
                ),
            );
            ui.add(
                egui::Label::new(Text::new(&receipt.url).color(BLUE))
                    .wrap()
                    .selectable(true),
            );
            ui.horizontal(|ui| {
                let half = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
                if action(ui, "Copy link", half, Some(BLUE)) {
                    self.message = Some(
                        if self.copy(&receipt.url).is_ok() {
                            "Link copied."
                        } else {
                            "Clipboard busy. Try again or select the link above."
                        }
                        .into(),
                    );
                }
                if action(ui, "Open link", half, None) {
                    self.browser(&receipt.url);
                }
            });
        });
        if self.confirming {
            group(ui, |ui| {
                ui.label(
                    Text::new("Delete this screenshot?")
                        .heading()
                        .size(17.)
                        .strong(),
                );
                hint(
                    ui,
                    "This removes the image from the server and revokes its link. You cannot undo this.",
                );
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
                    if action(ui, "Keep image", half, None) {
                        self.confirming = false;
                    }
                    if action(ui, "Delete image", half, Some(RED)) {
                        self.confirming = false;
                        self.message = None;
                        let id = receipt.id.clone();
                        let client = link.client.clone();
                        self.pending = Some((
                            "Revoking link…",
                            Job::start(&ctx, async move {
                                match client.revoke(&id, link.request_id).await {
                                    Ok(()) | Err(ClientError::Missing) => Ok(Update::Revoked(id)),
                                    Err(e) => Err(e.to_string()),
                                }
                            }),
                        ));
                    }
                });
            });
            return;
        }
        if let Some(caption) = &mut self.caption {
            group(ui, |ui| {
                ui.label(Text::new("Public caption").heading().size(15.).strong());
                if field(ui, caption, 500, "Save", true) {
                    let id = receipt.id.clone();
                    let text = caption.clone();
                    let client = link.client.clone();
                    self.message = None;
                    self.pending = Some((
                        "Saving caption…",
                        Job::start(&ctx, async move {
                            client
                                .caption(&id, &text)
                                .await
                                .map(Update::Caption)
                                .map_err(|e| e.to_string())
                        }),
                    ));
                }
            });
        } else {
            hint(
                ui,
                "Revoke this guest link in Sharing before you quit or switch servers.",
            );
        }
        if link.client.is_loopback() {
            hint(
                ui,
                "This link works only on this computer. Use an HTTPS server to share across devices.",
            );
        }
        ui.horizontal(|ui| {
            if !link.client.is_loopback() {
                ui.label(Text::new("Share on").color(SECONDARY));
                for (name, facebook) in [("X", false), ("Facebook", true)] {
                    if ui.button(name).clicked() {
                        self.browser(&composer(&receipt.url, facebook));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(Text::new("Revoke…").color(RED))
                            .frame_when_inactive(false),
                    )
                    .clicked()
                {
                    self.confirming = true;
                }
            });
        });
    }

    fn apply_address(&mut self, ctx: &egui::Context, settings: &mut Settings) -> bool {
        let origin = match normalize_origin(&self.address) {
            Ok(origin) => origin,
            Err(error) => {
                self.message = Some(error.to_string());
                return false;
            }
        };
        self.address.clone_from(&origin);
        if origin == settings.origin() {
            self.message = None;
            return false;
        }
        self.logout(ctx);
        self.guests.clear();
        settings.server = Some(origin);
        self.message = Some("Server address updated.".into());
        true
    }

    fn links(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (Some((offset, page)), Some(client)) = (&self.gallery, &self.signed_in) else {
            return;
        };
        group(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.;
            if page.items.is_empty() {
                hint(ui, "No images on this page.");
            }
            for (i, share) in page.items.iter().enumerate() {
                if i > 0 {
                    ui.separator();
                }
                let title = if share.caption.is_empty() {
                    format!("Screenshot {:.6}", share.id)
                } else {
                    share.caption.clone()
                };
                if link_row(ui, &title, &share.url, share.width, share.height) {
                    self.selected = Some(Published {
                        client: client.clone(),
                        request_id: Uuid::nil(),
                        receipt: ShareReceipt {
                            id: share.id.clone(),
                            url: share.url.clone(),
                            width: share.width,
                            height: share.height,
                            created_at: share.created_at,
                        },
                    });
                    self.caption = Some(share.caption.clone());
                    self.confirming = false;
                    self.message = None;
                }
            }
        });
        let offset = *offset;
        let total = page.total;
        let page_size = u64::from(PAGE);
        if total > page_size || offset > 0 {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(offset > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.load(&ctx, offset.saturating_sub(page_size));
                }
                if ui
                    .add_enabled(offset + page_size < total, egui::Button::new("Next"))
                    .clicked()
                {
                    self.load(&ctx, offset + page_size);
                }
            });
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        let ctx = ui.ctx().clone();
        let mut changed = false;
        let editing = self.address != settings.origin();
        ui.add_enabled_ui(!editing, |ui| {
            group(ui, |ui| {
                profile(ui, self.signed_in.as_ref().and_then(Client::username));
                ui.horizontal(|ui| {
                    let signed_in = self.signed_in.is_some();
                    let gap = ui.spacing().item_spacing.x;
                    let width = if signed_in {
                        (ui.available_width() - gap * 2.) / 3.
                    } else {
                        (ui.available_width() - gap) * 0.5
                    };
                    if signed_in {
                        if action(ui, "My links", width, Some(BLUE)) {
                            self.load(&ctx, 0);
                        }
                    } else if action(ui, "Sign in with browser", width, Some(BLUE)) {
                        self.login(&ctx, settings.origin().to_owned());
                    }
                    if action(ui, "Open gallery", width, None) {
                        match normalize_origin(settings.origin()) {
                            Ok(origin) => self.browser(&format!("{origin}/gallery")),
                            Err(error) => self.message = Some(error.to_string()),
                        }
                    }
                    if signed_in && action(ui, "Sign out", width, None) {
                        self.logout(&ctx);
                    }
                });
            });
        });
        group(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(19., 19.), egui::Sense::hover());
                let p = ui.painter();
                let stroke = Stroke::new(1.45, BLUE);
                p.circle_stroke(r.center(), 8., stroke);
                p.add(egui::Shape::ellipse_stroke(
                    r.center(),
                    vec2(3.5, 8.),
                    stroke,
                ));
                p.line_segment(
                    [r.center() - vec2(8., 0.), r.center() + vec2(8., 0.)],
                    stroke,
                );
                ui.label(Text::new("Server address").heading().size(15.).color(INK));
            });
            if field(ui, &mut self.address, 512, "Apply", editing) {
                changed = self.apply_address(&ctx, settings);
            }
            if self.address != settings.origin() {
                hint(
                    ui,
                    "Use HTTPS outside this computer. Switching servers signs you out and clears guest deletion keys.",
                );
                if ui.button("Undo changes").clicked() {
                    self.address = settings.origin().to_owned();
                    self.message = None;
                }
            }
        });
        if self.address != settings.origin() {
            return changed;
        }
        if !self.guests.is_empty() {
            group(ui, |ui| {
                ui.label(
                    Text::new("Guest links from this session")
                        .heading()
                        .size(16.)
                        .strong(),
                );
                ui.spacing_mut().item_spacing.y = 3.;
                for link in &self.guests {
                    ui.separator();
                    let receipt = &link.receipt;
                    if link_row(
                        ui,
                        &receipt.url,
                        &receipt.url,
                        receipt.width,
                        receipt.height,
                    ) {
                        self.selected = Some(link.clone());
                        self.caption = None;
                        self.confirming = false;
                        self.message = None;
                    }
                }
            });
        }
        let key = if cfg!(target_os = "macos") {
            "Cmd+D"
        } else {
            "Ctrl+D"
        };
        hint(
            ui,
            format!(
                "Press {key} to review a selection before uploading. Sign-in lasts until you quit or the session expires."
            ),
        );
        changed
    }

    pub fn show(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        let mut changed = false;
        ui.spacing_mut().item_spacing.y = 14.;
        let selected = self.selected.clone();
        let gallery = self.gallery.is_some() && self.signed_in.is_some();
        let (title, back) = match (selected.is_some(), gallery) {
            (true, true) => ("Share link", Some("My links")),
            (true, false) => ("Share link", Some("Sharing")),
            (false, true) => ("My links", Some("Sharing")),
            (false, false) => ("Sharing", None),
        };
        ui.horizontal(|ui| {
            ui.label(
                Text::new(title)
                    .heading()
                    .size(25.)
                    .extra_letter_spacing(-0.45)
                    .color(INK),
            );
            if selected.is_none()
                && let Some((_, page)) = &self.gallery
            {
                ui.label(Text::new(page.total.to_string()).size(15.).color(SECONDARY));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let nav = |ui: &mut egui::Ui, name: &str| {
                    ui.add(
                        egui::Button::new(Text::new(name).color(BLUE)).frame_when_inactive(false),
                    )
                    .clicked()
                };
                if nav(ui, "Done") || crate::ui::escape_pressed(ui.ctx()) {
                    self.visible = false;
                }
                if let Some(back) = back
                    && nav(ui, back)
                {
                    if gallery && selected.is_some() {
                        self.selected = None;
                        self.caption = None;
                        self.confirming = false;
                    } else {
                        self.open(settings);
                    }
                    self.message = None;
                }
            });
        });
        if let Some((label, _)) = &self.pending {
            let label = *label;
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(label);
                if label == SIGNING_IN && ui.button("Cancel").clicked() {
                    self.pending = None;
                }
            });
        } else if let Some(message) = &self.message {
            ui.label(Text::new(message).color(INK).size(14.));
        }
        egui::ScrollArea::vertical()
            .id_salt((
                "sharing",
                title,
                self.gallery.as_ref().map(|(offset, _)| *offset),
            ))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                    if let Some(link) = selected {
                        self.detail(ui, link);
                    } else if gallery {
                        self.links(ui);
                    } else {
                        changed = self.settings(ui, settings);
                    }
                });
            });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, Rect};

    const ID: &str = "0123456789abcdef0123456789abcdef";

    fn publish_guest(account: &mut Account, settings: &Settings) {
        account.published(
            Published {
                client: account.client(settings).unwrap(),
                request_id: Uuid::new_v4(),
                receipt: ShareReceipt {
                    id: ID.into(),
                    url: format!("{}/s/{ID}", settings.origin()),
                    width: 800,
                    height: 500,
                    created_at: 42,
                },
            },
            settings,
        );
    }

    fn frame(
        ctx: &egui::Context,
        account: &mut Account,
        settings: &mut Settings,
        events: Vec<Event>,
    ) -> std::collections::HashMap<String, Pos2> {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(crate::WIDTH, crate::HEIGHT));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::new().inner_margin(22))
                    .show(ui, |ui| {
                        account.show(ui, settings);
                    });
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => {
                    let rect = Rect::from_min_size(t.pos, t.galley.size());
                    s.clip_rect
                        .contains_rect(rect)
                        .then(|| (t.galley.text().to_owned(), rect.center()))
                }
                _ => None,
            })
            .collect()
    }

    fn click(ctx: &egui::Context, account: &mut Account, settings: &mut Settings, pos: Pos2) {
        for pressed in [true, false] {
            frame(
                ctx,
                account,
                settings,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    #[test]
    fn account_actions_fit_and_guest_revoke_needs_confirmation() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut settings = Settings::default();
        let mut account = Account::default();
        account.open(&settings);
        let controls = frame(&ctx, &mut account, &mut settings, vec![]);
        for label in ["Sign in with browser", "Open gallery", "Apply", "Done"] {
            assert!(
                controls.contains_key(label),
                "Missing or clipped {label}: {controls:?}"
            );
        }

        publish_guest(&mut account, &settings);
        let controls = frame(&ctx, &mut account, &mut settings, vec![]);
        for label in ["Copy link", "Open link", "Sharing", "Revoke…"] {
            assert!(
                controls.contains_key(label),
                "Missing or clipped {label}: {controls:?}"
            );
        }
        click(&ctx, &mut account, &mut settings, controls["Revoke…"]);
        assert!(account.confirming && account.pending.is_none());
        let prompt = frame(&ctx, &mut account, &mut settings, vec![]);
        assert!(prompt.contains_key("Delete image"));
        click(&ctx, &mut account, &mut settings, prompt["Keep image"]);
        assert!(!account.confirming && account.pending.is_none());
        assert_eq!(account.guests.len(), 1);
    }

    #[test]
    fn closing_detail_returns_to_the_same_gallery_page() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let mut settings = Settings::default();
        let mut account = Account::default();
        account.open(&settings);
        account.signed_in = Some(account.client(&settings).unwrap());
        let offset = u64::from(PAGE);
        account.gallery = Some((
            offset,
            Gallery {
                total: offset + 1,
                items: vec![Share {
                    id: ID.into(),
                    url: format!("{}/s/{ID}", settings.origin()),
                    width: 800,
                    height: 500,
                    created_at: 42,
                    caption: "Weekend forecast".into(),
                }],
            },
        ));

        let page = frame(&ctx, &mut account, &mut settings, vec![]);
        assert!(page.contains_key("Previous"));
        click(&ctx, &mut account, &mut settings, page["Weekend forecast"]);
        let detail = frame(&ctx, &mut account, &mut settings, vec![]);
        assert!(detail.contains_key("Save") && detail.contains_key("Public caption"));
        click(&ctx, &mut account, &mut settings, detail["My links"]);
        assert!(account.selected.is_none() && account.caption.is_none());
        assert_eq!(account.gallery.as_ref().unwrap().0, offset);

        let page = frame(&ctx, &mut account, &mut settings, vec![]);
        assert!(page.contains_key("Weekend forecast"));
        click(&ctx, &mut account, &mut settings, page["Sharing"]);
        assert!(account.gallery.is_none() && account.pending.is_none());
    }

    #[test]
    fn guest_links_stay_in_memory_and_only_a_valid_server_change_clears_them() {
        let mut settings: Settings = serde_json::from_str(r#"{"format":"Png"}"#).unwrap();
        assert_eq!(settings.origin(), client::DEFAULT_ORIGIN);
        let ctx = egui::Context::default();
        let mut account = Account::default();
        publish_guest(&mut account, &settings);
        assert!(account.selected.is_some());
        account.open(&settings);
        assert_eq!(account.guests.len(), 1);
        for unchanged in [
            "https://user:secret@example.com",
            "http://example.com",
            "http://127.0.0.1:8787/",
        ] {
            account.address = unchanged.into();
            assert!(!account.apply_address(&ctx, &mut settings));
            assert_eq!(account.guests.len(), 1);
            assert_eq!(settings.origin(), client::DEFAULT_ORIGIN);
        }
        let dir = tempfile::tempdir().unwrap();
        settings.store(dir.path()).unwrap();
        let stored = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(!stored.contains(ID) && !stored.contains("secret"));
        account.address = "https://IMAGES.example.com:443/".into();
        assert!(account.apply_address(&ctx, &mut settings));
        assert!(account.guests.is_empty());
        settings.store(dir.path()).unwrap();
        assert_eq!(
            Settings::read(dir.path()).origin(),
            "https://images.example.com"
        );
    }
}
