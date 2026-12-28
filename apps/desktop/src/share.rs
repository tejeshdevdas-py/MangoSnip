use crate::{
    overlay::Overlay,
    tools::{primary, share_icon, sheet},
    ui::{BLUE, INK, LINE, PANEL, SECONDARY},
};
use client::Client;
use eframe::egui::{self, Color32 as C, RichText, vec2};
use protocol::ShareReceipt;
use std::{
    future::Future,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    time::Duration,
};
use tokio::{runtime::Runtime, task::JoinHandle};
use uuid::Uuid;

// Local capture, copy, print and save never need to initialize this runtime.
static NETWORK: LazyLock<std::io::Result<Runtime>> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
});

pub struct Job<T> {
    result: mpsc::Receiver<Result<T, String>>,
    task: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Job<T> {
    pub fn start(
        ctx: &egui::Context,
        future: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Self {
        let ctx = ctx.clone();
        let (tx, result) = mpsc::channel();
        let task = match NETWORK.as_ref() {
            Ok(rt) => Some(rt.spawn(async move {
                let _ = tx.send(future.await);
                ctx.request_repaint();
            })),
            Err(_) => {
                let _ = tx.send(Err("Unable to start the network worker.".into()));
                None
            }
        };
        Self { result, task }
    }

    pub fn poll(&self, ctx: &egui::Context) -> Option<Result<T, String>> {
        match self.result.try_recv() {
            Ok(value) => Some(value),
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err("The network worker stopped. Try again.".into()))
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                None
            }
        }
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

#[derive(Clone)]
pub struct Published {
    pub client: Client,
    pub request_id: Uuid,
    pub receipt: ShareReceipt,
}

pub enum Outcome {
    Edit,
    Published(Published),
}

enum Stage {
    Confirm,
    Uploading(Job<ShareReceipt>),
    Failed(String),
}

pub struct Panel {
    client: Client,
    dimensions: [u32; 2],
    request_id: Uuid,
    progress: Arc<AtomicU8>,
    stage: Stage,
}

impl Panel {
    pub fn new(client: Client, overlay: &Overlay) -> Result<Self, String> {
        Ok(Self {
            client,
            dimensions: overlay.dimensions().map_err(|e| e.to_string())?,
            request_id: Uuid::new_v4(),
            progress: Default::default(),
            stage: Stage::Confirm,
        })
    }

    fn start(&mut self, ctx: &egui::Context, overlay: &Overlay) {
        // The modal owns input from confirmation through every retry. Export
        // through the same flattened, opaque crop boundary used by local outputs.
        let crop = match overlay.export() {
            Ok(crop) => crop,
            Err(e) => {
                self.stage = Stage::Failed(e.to_string());
                return;
            }
        };
        let client = self.client.clone();
        let request_id = self.request_id;
        // A canceled task may emit one last event. Give each attempt its own counter.
        self.progress = Default::default();
        let progress = self.progress.clone();
        self.stage = Stage::Uploading(Job::start(ctx, async move {
            let png = tokio::task::spawn_blocking(move || crop.png())
                .await
                .map_err(|_| "Could not prepare the selection.")?
                .map_err(|_| "Could not encode the selection as PNG.")?;
            progress.store(1, Ordering::Relaxed);
            client
                .share_with_progress(&png, request_id, move |sent, total| {
                    progress.store((sent * 100 / total).clamp(1, 100) as u8, Ordering::Relaxed);
                })
                .await
                .map_err(|e| e.to_string())
        }));
    }

    pub fn cancel(&mut self) -> Option<Outcome> {
        if matches!(self.stage, Stage::Uploading(_)) {
            self.stage = Stage::Failed("Upload canceled. If the server already received your image, retry to recover the same link.".into());
            None
        } else {
            Some(Outcome::Edit)
        }
    }

    fn heading(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            let (r, _) = ui.allocate_exact_size(vec2(44., 44.), egui::Sense::hover());
            ui.painter()
                .circle_filled(r.center(), 22., C::from_rgb(227, 240, 255));
            share_icon(ui.painter(), r.center(), 1.28, BLUE);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                ui.label(
                    RichText::new("Share selection")
                        .strong()
                        .size(20.)
                        .color(INK),
                );
                let [w, h] = self.dimensions;
                ui.label(
                    RichText::new(format!("{w} × {h} px  ·  PNG"))
                        .color(SECONDARY)
                        .size(13.),
                );
            });
        });
    }

    fn destination(&self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(PANEL)
            .corner_radius(12)
            .inner_margin(12)
            .stroke(egui::Stroke::new(0.7, LINE))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 3.;
                let target = if self.client.is_loopback() {
                    "Local server"
                } else {
                    "Upload to"
                };
                ui.label(RichText::new(target).size(12.).color(SECONDARY));
                let origin = RichText::new(self.client.origin())
                    .size(15.)
                    .color(INK)
                    .strong();
                ui.add(egui::Label::new(origin).wrap());
                if self.client.is_loopback() {
                    let notice = "This link works only on this computer.";
                    ui.label(RichText::new(notice).size(13.).color(SECONDARY));
                }
            });
        let audience = "Anyone with the link can view and download this image.";
        ui.label(RichText::new(audience).color(INK));
        let note = if let Some(user) = self.client.username() {
            format!("This screenshot will appear in the gallery for {user}.")
        } else {
            "Guest upload. To revoke the link, open Sharing before you quit or switch servers."
                .to_owned()
        };
        ui.label(RichText::new(note).size(13.).color(SECONDARY));
        if let Stage::Failed(error) = &self.stage {
            ui.label(
                RichText::new(error)
                    .size(13.)
                    .color(C::from_rgb(183, 33, 28)),
            );
        }
    }

    fn upload_progress(&self, ui: &mut egui::Ui) -> bool {
        let percent = self.progress.load(Ordering::Relaxed);
        let label = match percent {
            0 => "Preparing PNG…".into(),
            100 => "Waiting for link…".into(),
            n => format!("Uploading  {n}%"),
        };
        ui.add(
            egui::ProgressBar::new(percent as f32 / 100.)
                .fill(BLUE)
                .desired_height(6.)
                .corner_radius(3),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(label).color(SECONDARY).size(13.));
            ui.button("Cancel upload").clicked()
        })
        .inner
    }

    pub fn show(&mut self, ctx: &egui::Context, overlay: &mut Overlay) -> Option<Outcome> {
        overlay.backdrop(ctx);
        if let Stage::Uploading(job) = &self.stage
            && let Some(result) = job.poll(ctx)
        {
            match result {
                Ok(receipt) => {
                    return Some(Outcome::Published(Published {
                        client: self.client.clone(),
                        request_id: self.request_id,
                        receipt,
                    }));
                }
                Err(error) => self.stage = Stage::Failed(error),
            }
        }
        let mut upload = false;
        let mut cancel = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        sheet("share-selection").show(ctx, |ui| {
            let width = (ctx.viewport_rect().width() - 60.).clamp(170., 378.);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 12.;
            self.heading(ui);
            // Keep the action row visible even for long addresses or retry messages.
            let fixed_height = if width < 310. { 216. } else { 181. };
            egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .max_height((ctx.viewport_rect().height() - fixed_height).max(68.))
                .show(ui, |ui| self.destination(ui));
            if matches!(self.stage, Stage::Uploading(_)) {
                cancel |= self.upload_progress(ui);
            } else {
                let button = if matches!(self.stage, Stage::Failed(_)) {
                    "Retry upload"
                } else {
                    "Upload and get link"
                };
                let layout = if width >= 310. {
                    egui::Layout::right_to_left(egui::Align::Center)
                } else {
                    egui::Layout::top_down_justified(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| {
                    upload = primary(ui, button);
                    let back = egui::Button::new("Back to editing").min_size(vec2(100., 34.));
                    cancel |= ui.add(back).clicked();
                });
            }
        });
        if cancel {
            return self.cancel();
        }
        if upload {
            self.start(ctx, overlay);
            ctx.request_repaint();
        }
        None
    }
}

pub fn composer(link: &str, facebook: bool) -> String {
    let (base, key) = if facebook {
        ("https://www.facebook.com/sharer/sharer.php", "u")
    } else {
        ("https://twitter.com/intent/tweet", "url")
    };
    let mut url = url::Url::parse(base).expect("fixed composer address");
    url.query_pairs_mut().append_pair(key, link);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composers_receive_only_the_link() {
        let link = "https://images.example.com/s/abc123";
        for facebook in [true, false] {
            let url = url::Url::parse(&composer(link, facebook)).unwrap();
            let pairs: Vec<_> = url.query_pairs().collect();
            assert_eq!(pairs.len(), 1);
            assert_eq!(pairs[0].0, if facebook { "u" } else { "url" });
            assert_eq!(pairs[0].1, link);
        }
    }
}
