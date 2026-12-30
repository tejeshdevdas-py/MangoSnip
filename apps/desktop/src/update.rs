mod github;
pub(crate) mod install;
mod payload;
#[cfg(test)]
mod tests;
mod view;

use crate::share::Job;
use eframe::egui;
use github::Release;
use install::Staged;
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking(Job<Option<Release>>),
    Downloading(Release, Job<()>),
    Current,
    Ready(Release),
    Preparing(Job<Staged>),
    Restarting,
    Failed(String),
}

#[derive(Default)]
pub struct Updater {
    pub visible: bool,
    state: State,
    cache: PathBuf,
    next_check: Option<Instant>,
    install: Option<mpsc::Sender<Staged>>,
}

impl Updater {
    pub fn new(cache_dir: &Path, install: mpsc::Sender<Staged>) -> Self {
        Self {
            cache: cache_dir.join("desktop-update.package"),
            next_check: Some(Instant::now() + Duration::from_secs(5)),
            install: Some(install),
            ..Default::default()
        }
    }

    pub fn open(&mut self, ctx: &egui::Context) {
        self.visible = true;
        ctx.request_repaint();
    }

    pub fn ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    pub fn installing(&self) -> bool {
        matches!(self.state, State::Preparing(_) | State::Restarting)
    }

    fn check(&mut self, ctx: &egui::Context) {
        self.state = State::Checking(Job::start(ctx, github::check(VERSION)));
        self.next_check = None;
    }

    fn fail(&mut self, message: String) {
        self.state = State::Failed(message);
        self.next_check = Some(Instant::now() + RETRY);
    }

    pub fn poll(&mut self, ctx: &egui::Context, automatic: bool) {
        if automatic && let Some(due) = self.next_check {
            let wait = due.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                self.check(ctx);
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        let cache = &self.cache;
        match &self.state {
            State::Checking(job) => match job.poll(ctx) {
                None => return,
                Some(Ok(None)) => {
                    let _ = fs::remove_file(cache);
                    self.state = State::Current;
                    self.next_check = Some(Instant::now() + INTERVAL);
                }
                Some(Ok(Some(release))) => {
                    let path = cache.clone();
                    let item = release.clone();
                    self.state = State::Downloading(
                        release,
                        Job::start(ctx, async move { download(&item, &path).await }),
                    );
                }
                Some(Err(message)) => self.fail(message),
            },
            State::Downloading(release, job) => match job.poll(ctx) {
                None => return,
                Some(Ok(())) => {
                    self.state = State::Ready(release.clone());
                    self.next_check = Some(Instant::now() + INTERVAL);
                }
                Some(Err(message)) => self.fail(message),
            },
            State::Preparing(job) => match job.poll(ctx) {
                None => {
                    if ctx.input(|i| i.viewport().close_requested()) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                    }
                    return;
                }
                Some(Ok(staged)) => {
                    if self
                        .install
                        .as_ref()
                        .is_some_and(|tx| tx.send(staged).is_ok())
                    {
                        self.state = State::Restarting;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.fail("Can't restart MangoSnip. Please try again.".into());
                    }
                }
                Some(Err(message)) => self.fail(message),
            },
            _ => return,
        }
        ctx.request_repaint();
    }

    fn prepare(&mut self, ctx: &egui::Context) {
        let State::Ready(release) = &self.state else {
            return;
        };
        let release = release.clone();
        let cache = self.cache.clone();
        self.next_check = None;
        self.state = State::Preparing(Job::start(ctx, async move {
            tokio::task::spawn_blocking(move || {
                let package = verified_cache(&release, &cache)
                    .ok_or("The saved update changed. Check for updates again.")?;
                install::stage(&payload::unpack(package)?)
            })
            .await
            .map_err(|_| "Could not prepare the update.")?
        }));
    }
}

// GitHub metadata must be fetched again before reusing a download after a
// normal quit. Never trust a checksum stored alongside the file on disk.
fn verified_cache(release: &Release, path: &Path) -> Option<Vec<u8>> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > github::MAX_ASSET as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    fs::File::open(path)
        .ok()?
        .take(github::MAX_ASSET as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    release.verify(&bytes).ok()?;
    Some(bytes)
}

fn cache_package(path: &Path, package: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing cache folder"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(package)?;
    tmp.persist(path)?;
    Ok(())
}

async fn download(release: &Release, path: &Path) -> Result<(), String> {
    if verified_cache(release, path).is_some() {
        return Ok(());
    }
    let bytes = github::download(release).await?;
    cache_package(path, &bytes)
        .map_err(|_| "Can't save the update. Check your free disk space and try again.".into())
}
