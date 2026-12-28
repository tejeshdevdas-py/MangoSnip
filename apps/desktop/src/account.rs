use crate::{
    settings::Settings,
    share::{Job, Published, composer},
    tools::{DARK, MINT},
};
use client::{Client, ClientError, normalize_origin};
use eframe::egui::{self, RichText as Text};
use protocol::{Gallery, Share, ShareReceipt};
use uuid::Uuid;

const PAGE: u32 = 12;
const SIGNING_IN: &str = "Finish sign-in in your browser";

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
    pub fn open(&mut self, settings: &Settings) {
        self.address = settings.origin().to_owned();
        self.visible = true;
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
            "Loading gallery…",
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
        let by = link.client.username().unwrap_or("Guest");
        ui.label(format!(
            "{by}  ·  {} × {} px  ·  Anyone with the link",
            receipt.width, receipt.height
        ));
        ui.add(
            egui::Label::new(Text::new(&receipt.url).color(MINT))
                .wrap()
                .selectable(true),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(egui::Button::new(Text::new("Copy link").color(DARK).strong()).fill(MINT))
                .clicked()
            {
                self.message = Some(
                    if self.copy(&receipt.url).is_ok() {
                        "Link copied."
                    } else {
                        "Clipboard busy. Try again or select the link above."
                    }
                    .into(),
                );
            }
            if ui.button("Open link").clicked() {
                self.browser(&receipt.url);
            }
            if ui.button("Revoke…").clicked() {
                self.confirming = true;
            }
        });
        if self.confirming {
            ui.label("Delete this image from the server? This cannot be undone.");
            ui.horizontal(|ui| {
                if ui.button("Delete image").clicked() {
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
                if ui.button("Keep image").clicked() {
                    self.confirming = false;
                }
            });
            return;
        }
        if link.client.is_loopback() {
            ui.label("Local link. Set an HTTPS server in Sharing to share across devices.");
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Share link on");
                for (name, facebook) in [("X", false), ("Facebook", true)] {
                    if ui.button(name).clicked() {
                        self.browser(&composer(&receipt.url, facebook));
                    }
                }
            });
        }
        ui.separator();
        if let Some(caption) = &mut self.caption {
            ui.label("Public caption");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(caption)
                        .desired_width(252.)
                        .char_limit(500),
                );
                if ui.button("Save").clicked() {
                    let id = receipt.id.clone();
                    let text = caption.clone();
                    self.message = None;
                    self.pending = Some((
                        "Saving caption…",
                        Job::start(&ctx, async move {
                            link.client
                                .caption(&id, &text)
                                .await
                                .map(Update::Caption)
                                .map_err(|e| e.to_string())
                        }),
                    ));
                }
            });
        } else {
            ui.label(
                "You can revoke this guest link from Sharing until you quit or change servers.",
            );
        }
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

    fn settings(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        let ctx = ui.ctx().clone();
        let mut changed = false;
        ui.label("Server address");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.address)
                    .desired_width(270.)
                    .char_limit(512),
            );
            if ui
                .add_enabled(
                    self.address != settings.origin(),
                    egui::Button::new("Apply"),
                )
                .clicked()
            {
                changed = self.apply_address(&ctx, settings);
            }
        });
        if self.address != settings.origin() {
            ui.label("Use HTTPS, or HTTP on localhost. Changing servers signs you out and clears guest deletion keys.");
            if ui.button("Undo changes").clicked() {
                self.address = settings.origin().to_owned();
                self.message = None;
            }
            return changed;
        }
        if let Some(user) = self.signed_in.as_ref().and_then(Client::username) {
            ui.label(Text::new(format!("Signed in as {user}")).color(MINT));
        } else {
            ui.label("Sign in to keep new uploads in your gallery.");
        }
        ui.horizontal_wrapped(|ui| {
            if self.signed_in.is_some() {
                if ui.button("Sign out").clicked() {
                    self.logout(&ctx);
                }
                if ui.button("My links").clicked() {
                    self.load(&ctx, 0);
                }
            } else if ui.button("Sign in with browser").clicked() {
                self.login(&ctx, settings.origin().to_owned());
            }
            if ui
                .button("Open gallery")
                .on_hover_text("Open in your browser")
                .clicked()
            {
                match normalize_origin(settings.origin()) {
                    Ok(origin) => self.browser(&format!("{origin}/gallery")),
                    Err(error) => self.message = Some(error.to_string()),
                }
            }
        });
        ui.separator();
        if let (Some((offset, page)), Some(client)) = (&self.gallery, &self.signed_in) {
            ui.label(Text::new(format!("My links  ·  {}", page.total)).strong());
            if page.items.is_empty() {
                ui.label("No images on this page.");
            }
            for share in &page.items {
                let title = if share.caption.is_empty() {
                    "Untitled"
                } else {
                    &share.caption
                };
                let text = format!("{} × {}   ·   {title}", share.width, share.height);
                if ui
                    .add(egui::Button::new(text).truncate())
                    .on_hover_text(&share.url)
                    .clicked()
                {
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
        if !self.guests.is_empty() {
            ui.label(Text::new("Guest links from this session").strong());
            for link in &self.guests {
                if ui
                    .add(egui::Button::new(&link.receipt.url).truncate())
                    .clicked()
                {
                    self.selected = Some(link.clone());
                    self.caption = None;
                    self.confirming = false;
                    self.message = None;
                }
            }
        }
        let key = if cfg!(target_os = "macos") {
            "Cmd+D"
        } else {
            "Ctrl+D"
        };
        ui.label(format!("Press {key} on a selection to review it before uploading. Sign-in lasts until you quit or the session expires."));
        changed
    }

    pub fn show(&mut self, ui: &mut egui::Ui, settings: &mut Settings) -> bool {
        let mut changed = false;
        let selected = self.selected.clone();
        ui.horizontal(|ui| {
            ui.label(
                Text::new(if selected.is_some() {
                    "Share link"
                } else {
                    "Sharing"
                })
                .size(22.)
                .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Done").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.visible = false;
                }
                if selected.is_some() && ui.button("Sharing").clicked() {
                    self.open(settings);
                    self.message = None;
                }
            });
        });
        ui.separator();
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
            ui.label(Text::new(message).color(MINT));
        }
        egui::ScrollArea::vertical()
            .id_salt(("sharing", selected.is_some()))
            .show(ui, |ui| {
                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                    if let Some(link) = selected {
                        self.detail(ui, link);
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

    #[test]
    fn guest_links_stay_in_memory_and_only_a_valid_server_change_clears_them() {
        let mut settings: Settings = serde_json::from_str(r#"{"format":"Png"}"#).unwrap();
        assert_eq!(settings.origin(), client::DEFAULT_ORIGIN);
        let ctx = egui::Context::default();
        let mut account = Account::default();
        let id = "0123456789abcdef0123456789abcdef";
        account.published(
            Published {
                client: account.client(&settings).unwrap(),
                request_id: Uuid::new_v4(),
                receipt: ShareReceipt {
                    id: id.into(),
                    url: format!("{}/s/{id}", settings.origin()),
                    width: 12,
                    height: 10,
                    created_at: 42,
                },
            },
            &settings,
        );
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
        assert!(!stored.contains(id) && !stored.contains("secret"));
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
