use super::{State, Updater, VERSION};
use crate::{
    account::Account,
    settings::Settings,
    ui::{BLUE, INK, LINE, SECONDARY, escape_pressed, logo},
};
use eframe::egui::{self, Align, Color32, Layout, RichText as Text, Stroke, Ui, vec2};

fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .corner_radius(16)
        .stroke(Stroke::new(0.7, LINE))
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

impl Updater {
    pub fn show(&mut self, ui: &mut Ui, settings: &mut Settings, account: &Account) -> bool {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.heading("Software Update");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let done =
                    egui::Button::new(Text::new("Done").color(BLUE)).frame_when_inactive(false);
                if !self.installing() && (ui.add(done).clicked() || escape_pressed(&ctx)) {
                    self.visible = false;
                }
            });
        });
        ui.add_space(6.);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                logo(ui);
                ui.add_space(4.);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.label(Text::new("MangoSnip").strong().size(18.));
                    ui.label(Text::new(format!("Installed version {VERSION}")).color(SECONDARY));
                });
            });
            ui.separator();
            let status = match &self.state {
                State::Idle => "Check GitHub for a newer version.".to_string(),
                State::Checking(_) => "Checking for updates…".into(),
                State::Current => "MangoSnip is up to date.".into(),
                State::Downloading(release, _) => {
                    format!("Downloading MangoSnip {}…", release.version)
                }
                State::Ready(release) => {
                    format!("MangoSnip {} is ready to install.", release.version)
                }
                State::Preparing(_) => "Verifying and preparing the update…".into(),
                State::Restarting => "Restarting MangoSnip…".into(),
                State::Failed(reason) => reason.clone(),
            };
            let color = if matches!(self.state, State::Failed(_)) {
                ui.visuals().error_fg_color
            } else {
                INK
            };
            ui.label(Text::new(status).color(color));
            if self.ready() {
                if account.busy() {
                    ui.label(
                        Text::new("Finish the current Sharing task before restarting.").small(),
                    );
                } else if let Some(warning) = account.restart_warning() {
                    ui.label(Text::new(warning).small().color(SECONDARY));
                }
            }
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let title = match self.state {
                        State::Ready(_) => "Install and restart",
                        State::Idle | State::Current => "Check for updates",
                        State::Failed(_) => "Try again",
                        _ => {
                            ui.spinner();
                            return;
                        }
                    };
                    let action = egui::Button::new(Text::new(title).color(Color32::WHITE))
                        .min_size(vec2(158., 35.))
                        .fill(BLUE)
                        .stroke(Stroke::NONE)
                        .corner_radius(10);
                    if ui
                        .add_enabled(!self.ready() || !account.busy(), action)
                        .clicked()
                    {
                        if self.ready() {
                            self.prepare(&ctx);
                        } else {
                            self.check(&ctx);
                        }
                    }
                })
            });
        });
        ui.add_space(4.);
        let previous = !settings.manual_updates_only;
        let mut automatic = previous;
        card(ui, |ui| {
            ui.add_enabled_ui(!self.installing(), |ui| {
                ui.checkbox(
                    &mut automatic,
                    Text::new("Download updates automatically").strong(),
                );
            });
            ui.label(
                Text::new("MangoSnip checks GitHub at startup and once a day. You choose when to install and restart.")
                    .size(13.)
                    .color(SECONDARY),
            );
        });
        if automatic != previous {
            settings.manual_updates_only = !automatic;
            if automatic && matches!(self.state, State::Idle | State::Failed(_)) {
                self.check(&ctx);
            } else if !automatic
                && matches!(self.state, State::Checking(_) | State::Downloading(..))
            {
                self.state = State::Idle;
            }
            ctx.request_repaint();
            return true;
        }
        false
    }
}
