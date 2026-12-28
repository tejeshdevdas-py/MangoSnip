use crate::{
    overlay::Overlay,
    tools::{DARK, MINT},
};
use client::Client;
use eframe::egui::{self, RichText};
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
        egui::Modal::new(egui::Id::unique("share-selection"))
            .frame(egui::Frame::window(&ctx.global_style()).inner_margin(22).corner_radius(12))
            .show(ctx, |ui| {
                ui.set_width((ctx.viewport_rect().width() - 66.).clamp(190., 375.));
                ui.heading("Share selection");
                let [width, height] = self.dimensions;
                ui.label(format!("{width} × {height} px  ·  Flattened PNG"));
                ui.label(RichText::new(self.client.origin()).color(MINT).strong());
                ui.separator();
                ui.label("Anyone with the link can view and download this image.");
                if self.client.is_loopback() {
                    ui.label("Local server. The link works only on this computer.");
                }
                if let Some(user) = self.client.username() {
                    ui.label(format!("This upload will appear in {user}’s gallery."));
                } else {
                    ui.label("Guest upload. Revoke the link from Sharing before you quit LumenShot or change servers.");
                }
                ui.add_space(4.);
                if matches!(self.stage, Stage::Uploading(_)) {
                    let percent = self.progress.load(Ordering::Relaxed);
                    let label = match percent {
                        0 => "Preparing PNG…".into(),
                        100 => "Waiting for link…".into(),
                        n => format!("Uploading  {n}%"),
                    };
                    ui.add(egui::ProgressBar::new(percent as f32 / 100.).text(label));
                    cancel |= ui.button("Cancel upload").clicked();
                } else {
                    let button = if let Stage::Failed(error) = &self.stage {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                        "Retry upload"
                    } else {
                        "Upload and get link"
                    };
                    ui.horizontal_wrapped(|ui| {
                        upload = ui.add(egui::Button::new(RichText::new(button).color(DARK).strong()).fill(MINT)).clicked();
                        cancel |= ui.button("Back to editing").clicked();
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
