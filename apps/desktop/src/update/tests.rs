use super::*;
use crate::{account::Account, settings::Settings};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};

fn frame(
    ctx: &egui::Context,
    updater: &mut Updater,
    settings: &mut Settings,
    events: Vec<Event>,
) -> std::collections::HashMap<String, Pos2> {
    let area = Rect::from_min_size(Pos2::ZERO, vec2(crate::WIDTH, crate::HEIGHT));
    let input = RawInput {
        screen_rect: Some(area),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().inner_margin(22))
            .show(ui, |ui| {
                updater.show(ui, settings, &Account::default());
            });
    });
    output.textures_delta.clear();
    output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            egui::Shape::Text(t) => {
                let at = t.pos + t.galley.size() / 2.;
                assert!(
                    area.contains(at),
                    "label outside window: {}",
                    t.galley.text()
                );
                Some((t.galley.text().to_owned(), at))
            }
            _ => None,
        })
        .collect()
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

#[test]
fn ready_waits_for_install_and_rechecks_modified_bytes() {
    let ctx = egui::Context::default();
    crate::ui::configure(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut updater = Updater::new(dir.path(), tx);
    let mut settings = Settings::default();
    let package = b"example";
    let release = Release::fixture(package);
    cache_package(&updater.cache, package).unwrap();
    updater.state = State::Checking(Job::start(&ctx, async move { Ok(Some(release)) }));
    let until = Instant::now() + Duration::from_secs(5);
    while !updater.ready() {
        updater.poll(&ctx, true);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    updater.open(&ctx);
    let ui = frame(&ctx, &mut updater, &mut settings, vec![]);
    let done = ui["Done"];
    let install = ui["Install and restart"];
    assert!(ui.contains_key("MangoSnip 1.2.3 is ready to install."));
    frame(&ctx, &mut updater, &mut settings, click(done));
    assert!(!updater.visible && updater.ready());
    assert!(rx.try_recv().is_err());
    fs::write(&updater.cache, b"changed").unwrap();
    updater.open(&ctx);
    frame(&ctx, &mut updater, &mut settings, vec![]);
    frame(&ctx, &mut updater, &mut settings, click(install));
    assert!(updater.installing());
    while updater.installing() {
        updater.poll(&ctx, true);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(updater.state,State::Failed(ref s) if s.contains("changed")));
    assert!(rx.try_recv().is_err());
}

#[test]
fn daily_checks_can_be_disabled_and_current_version_clears_the_cache() {
    let ctx = egui::Context::default();
    crate::ui::configure(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut updater = Updater::new(dir.path(), tx);
    let mut settings = Settings::default();
    let ui = frame(&ctx, &mut updater, &mut settings, vec![]);
    assert!(ui.contains_key("Download updates automatically"), "{ui:?}");
    assert!(ui.contains_key("Check for updates"));
    frame(
        &ctx,
        &mut updater,
        &mut settings,
        click(ui["Download updates automatically"]),
    );
    assert!(settings.manual_updates_only);
    updater.next_check = Some(Instant::now());
    updater.poll(&ctx, false);
    assert!(matches!(updater.state, State::Idle));
    cache_package(&updater.cache, b"stale").unwrap();
    updater.state = State::Checking(Job::start(&ctx, async { Ok(None) }));
    let until = Instant::now() + Duration::from_secs(5);
    while matches!(updater.state, State::Checking(_)) {
        updater.poll(&ctx, false);
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(updater.state, State::Current));
    assert!(!updater.cache.exists());
    assert!(rx.try_recv().is_err());
}

#[test]
#[ignore = "Downloads and verifies one public desktop package without installing it"]
fn check_public_desktop_package() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("download");
        let release = github::check("0.0.0").await.unwrap().unwrap();
        download(&release, &path).await.unwrap();
        let bytes = verified_cache(&release, &path).unwrap();
        let exe = payload::unpack(bytes).unwrap();
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
        eprintln!(
            "Verified MangoSnip {} ({} executable bytes)",
            release.version,
            exe.len()
        );
        assert!(
            github::check(&release.version.to_string())
                .await
                .unwrap()
                .is_none()
        );
    });
}
