# Lightshot in Rust — implementation plan

> **For agentic workers** — Use `superpowers:subagent-driven-development` or `superpowers:executing-plans` to implement this plan task by task. Mark a checkbox only after verifying its result.

**Goal** — Deliver Lightshot's desktop workflow on Windows, macOS and Linux, including printing and similar-image search, with a self-hostable Rust service for sharing, history and browser editing.

**Architecture** — Native adapters capture the screen once. A shared Rust editor owns the crop and annotations, and renders exactly the selection for every destination. A separate service handles explicitly requested online actions and serves the same editor compiled to WebAssembly.

**Proposed stack** — Rust 2024, Cargo workspace, winit and egui for the desktop, tiny-skia and cosmic-text for rendering, image for encoding, Axum and Tokio for HTTP, SQLite and a private file volume for storage.

**Spec** — The [parity checklist](../specs/2026-12-28-lightshot-parity.md) defines the 14 acceptance scenarios, shortcuts, platform matrix and intentional differences. This is a new application. The starting folder has no existing code or Git repository.

## Global constraints

- Ship the same first release on Windows, macOS and native Linux, covering both X11 and Wayland.
- Keep capture, editing, copy, save and print usable without an account or running app server.
- Keep raw frames on the device. Only the flattened selection can reach sharing, editing or search.
- Respect OS permission prompts and report missing capabilities. Keep a working selection through recoverable failures.
- Use original branding and a configurable service URL. A self-hosted installation must work without access to Lightshot infrastructure.

## Review focus

1. A drag across screens with different origins or scales must match the displayed size. Test in tasks 1 and 3.
2. Refused capture, shortcut conflicts and stale permission callbacks must leave the next capture usable. Test in task 2.
3. Toolbar pixels, out-of-bounds content and hidden edit history must never enter output. Test in tasks 4 and 6.
4. A busy clipboard, canceled print job or failed write must preserve the open selection. Test in task 5.
5. A lost upload response must not create duplicates. Deletion must survive caches, restarts and recovery. Test in tasks 6, 7 and 10.

---

## Delivery order

**First demo** — Press a shortcut, drag around a moving clock, copy the frozen crop and paste it into another app. Repeat on Windows, macOS, X11 and Wayland. This tests the hardest interaction before investing in toolbar polish or hosting.

| Milestone | Tasks | Evidence required to proceed | Effort |
|---|---|---|---|
| 1. Capture on all platforms | 1–3 | Four live capture-to-paste demonstrations, including permission recovery | 4–6 person-weeks |
| 2. Complete local editor | 4–5 | Annotated copy, three file formats and a real print dialog on every target | 3–5 person-weeks |
| 3. Self-hosted sharing | 6–7 | Guest link, browser sign-in, gallery and revocation on a fresh instance | 4–6 person-weeks |
| 4. Browser editing and search | 8–9 | Private draft round trip and a live, opt-in similar-image query | 3–5 person-weeks |
| 5. Release | 10 | Verified installers, service upgrade and restore, completed parity report | 2–4 person-weeks |

**Planning estimate** — 16–26 person-weeks for one experienced Rust developer with access to test machines. Re-estimate after the first demo. This excludes waiting for signing identities and provider accounts. Service work can start with a synthetic crop once task 1 fixes the export boundary. Tasks 8 and 9 can proceed independently after the relevant editor and service interfaces exist.

## Code ownership

| Proposed workspace path | Responsibility |
|---|---|
| `crates/editor/` | Display transforms, selection state, edit history and deterministic rendering. No OS, filesystem or networking dependencies. |
| `crates/platform/` | Native capture, shortcuts, clipboard ownership and printing. OS handles stay here. |
| `apps/desktop/` | One event loop, tray, preferences, overlays, output commands and recovery. |
| `crates/protocol/` | Versioned request and response types shared by client and server. No desktop frame types. |
| `crates/client/` | Typed requests from desktop to the configured server. Accept rendered PNG bytes only for image requests. |
| `apps/server/` | Axum routes, storage, permissions, gallery, search, expiry and moderation. |
| `apps/web/` | Browser editor compiled from the shared Rust code and served by the same origin. |
| `deploy/`, `packaging/`, `docs/` | Self-hosting, native packages, operator guide and release evidence. |

Use the [egui native and web integrations](https://github.com/emilk/egui) for controls. Render document pixels independently with [tiny-skia](https://docs.rs/tiny-skia/latest/tiny_skia/) and [cosmic-text](https://docs.rs/cosmic-text/latest/cosmic_text/). Keep a frozen texture per display and repaint changed regions while drawing. Defer full-resolution encoding to an output action.

## Implementation checklist

For each numbered task, add the named test first and run its command to see the expected failure. Implement the smallest working path, rerun the same command until it passes, then collect the specified user-visible evidence. Make one scoped commit per completed task. Paths within a package are relative to that package. Package names match the final directory name.

### 1. Establish the reference behavior and pixel model · C3, C4

- [ ] Record the reference builds in `docs/parity.md`. Verify shortcuts, mouse modifiers, keyboard increments, remembered area, quick upload, clipboard settings, tool sizes and fullscreen scope. Add any discovered differences to the release tests.
- [ ] Initialize the project repository and root `Cargo.toml`, add `crates/editor` and commit the lockfile. In `tests/geometry.rs`, assert `reverse_drag` normalizes (30,20)→(10,5) to 20×15. Assert `mixed_seam` maps adjacent 10-unit strips at 1× and 2× to a seamless 40-pixel output. Run `cargo test -p editor --test geometry`.
- [ ] In `src/geometry.rs` define `FrameSet`, `Rect` and `plan_crop(frames: &FrameSet, area: Rect) -> Result<CropPlan, CropError>`. Store signed bounds, scale and native image dimensions per display. Reject empty, overflowing and entirely off-screen crops. Test a 1×1 crop and a left-side monitor.
- [ ] In `src/render.rs` expose `flatten(frames: &FrameSet, crop: &CropPlan, edits: &[Edit]) -> RenderedCrop`. Start with empty edits. Verify a color-grid fixture and an opaque sRGB output. Define `RenderedPng` in `crates/protocol/src/lib.rs` and encode only a rendered crop into it. Commit the geometry contract and fixtures.

### 2. Capture and recover on four desktop paths · C1, C4

- [ ] Create `crates/platform/tests/session.rs`. Assert `denied_then_retry` reaches idle, ignores a late result and accepts the next request. Assert `shortcut_taken` keeps menu capture available. Run `cargo test -p platform --test session`.
- [ ] In `src/lib.rs` define `Capture::start(&mut self, id: u64) -> Result<(), CaptureError>`. Deliver `Captured(u64, Result<FrameSet, CaptureError>)` to the UI thread. Accept one active request. Close menus before acquiring pixels and show overlays only after all requested frames arrive.
- [ ] Implement `src/windows.rs`, `macos.rs`, `x11.rs` and `wayland.rs` using the [native test matrix](../specs/2026-12-28-lightshot-parity.md#native-test-matrix). Use `windows`, `objc2-screen-capture-kit`, `x11rb` and `ashpd` respectively. Convert platform pixel layouts explicitly. On macOS map display points to frame pixels per screen. On Wayland honor the returned URI, size and cancellation.
- [ ] In `apps/desktop/src/main.rs` and `shell.rs`, wire a single instance, global hotkey, tray or menu bar and `--capture`. Use the platform-approved binding. Test permission denial, conflicting bindings, display removal and a second invocation on real machines. Verify the launcher and import path with missing portals. Commit the working capture paths.

### 3. Finish the first demo · C1–C4, E2

- [ ] In `crates/editor/tests/selection.rs` assert `cancel_is_inert`, `toggle_restores_bounds` and `quick_copy_once`. The latter produces one copy event even if Ctrl is released before the mouse. Run `cargo test -p editor --test selection`.
- [ ] Implement `Selection::apply(&mut self, input: Input) -> Option<Action>` in `crates/editor/src/selection.rs`. Cover reverse drags, moving, resizing, arrows, fullscreen and Esc. Ignore zero-area commits.
- [ ] In `apps/desktop/src/overlay.rs` bind the selection to per-display windows or a portal image editor. Draw the dim mask, handles, live dimensions and edge-aware controls separately from the captured pixels. In `crates/platform/src/clipboard.rs` implement `copy_image(&RenderedCrop) -> Result<(), ClipboardError>` and retain Linux clipboard ownership after closing.
- [ ] Run `cargo run -p desktop -- --capture` and repeat via the shortcut. Paste a 320×180 crop and a cross-monitor crop in another application. Compare with the test grid and verify Esc restores focus. Commit the demo and update the estimate.

### 4. Add non-destructive annotations · E1

- [ ] In `crates/editor/tests/render.rs`, assert `undo_matches_source`, `resize_clips_marks` and `outside_pixels_absent` on a crop bordered by a unique test color. Run `cargo test -p editor --test render`.
- [ ] Implement `Document::apply(&mut self, edit: Edit)`, `undo(&mut self)` and `redo(&mut self)` in `src/document.rs`. Extend `flatten` with pen, brush, line, arrow, rectangle, translucent marker, text and blur. Clip before applying effects. Keep shared font fixtures for desktop and web.
- [ ] Bind tools, color, thickness, cursor feedback and shortcuts in `apps/desktop/src/tools.rs`. Verify typing, text selection and Unicode composition take precedence over capture commands. Compare a preview and exported crop at 100% zoom. Commit the editor.

### 5. Save, print and configure the app · E2–E4

- [ ] In `apps/desktop/tests/output.rs`, assert `busy_clipboard_keeps_edits`, `disk_full_keeps_edits`, `cancel_print_keeps_edits` and `duplicate_names_are_distinct`. Run `cargo test -p desktop --test output`.
- [ ] Implement `save(&RenderedCrop, &Path, Format) -> io::Result<()>` in `src/output.rs` using the [PNG, JPEG and BMP codecs](https://docs.rs/image/latest/image/codecs/). Use temporary writes, safe rename and explicit overwrite confirmation. Add `src/settings.rs` for E4, including persisted quick-save and remapping.
- [ ] Implement `print(&RenderedCrop) -> Result<PrintOutcome, PrintError>` in `crates/platform/src/print.rs`. Use the native dialogs on Windows and macOS. On Linux use PreparePrint, fit the crop to the printable area, then submit a one-page PDF with the returned token. Keep a system print dialog fallback where available.
- [ ] Decode all three saved formats, compare lossless pixels and check JPEG size and orientation. Print the two E3 fixtures, cancel once and restart to check E4. Commit local output and settings.

### 6. Share a crop from a self-hosted server · S1

- [ ] In `apps/server/tests/shares.rs`, assert `lost_reply_one_object`, `revoke_hides_page_and_bytes` and `oversized_image_rejected`. In `crates/client/tests/payload.rs`, decode the outgoing PNG and verify only the marked crop arrived. Run `cargo test -p server --test shares` and `cargo test -p client --test payload`.
- [ ] Add `apps/server/src/{main,shares,store}.rs` and `migrations/001_shares.sql`. Use [Axum](https://docs.rs/axum/latest/axum/) with SQLite metadata and files outside the public directory. Implement `POST /v1/shares` with an idempotency key scoped to the requester. Return an unguessable view URL and separate guest deletion credential. Serve page and bytes through revocation checks with no-store caching. Add `DELETE /v1/shares/{id}` and `POST /v1/reports`.
- [ ] Enforce configurable encoded byte, decoded pixel, request rate and volume limits. Decode and re-encode uploads, expire incomplete transfers, strip metadata and omit link identifiers, bodies and secrets from logs. Add an operator report queue and takedown command. Follow [OWASP file upload guidance](https://cheatsheetseries.owasp.org/cheatsheets/File_Upload_Cheat_Sheet.html).
- [ ] Define `ShareReceipt` in `crates/protocol/src/lib.rs` and implement async `Client::share(&self, png: &RenderedPng, request_id: Uuid) -> Result<ShareReceipt, ClientError>` in `crates/client/src/lib.rs`. Connect `apps/desktop/src/share.rs` to destination disclosure, upload progress, cancel, retry, guest deletion, copy link and social share composers. Keep deletion credentials out of share URLs. Verify S1 in a second browser, including a lost response. Commit guest sharing.

### 7. Add accounts, captions and deletion · S2

- [ ] In `apps/server/tests/gallery.rs`, assert `guest_stays_out_of_gallery`, `other_user_cannot_edit`, `logout_revokes_session` and `deleted_link_stays_gone_after_restart`. Run `cargo test -p server --test gallery`.
- [ ] Create `apps/server/src/{auth,gallery}.rs` and `migrations/002_accounts.sql`. Support operator-created local accounts with [Argon2id](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html#argon2id) and optional OpenID Connect. Use established auth libraries, secure browser cookies, CSRF protection and per-owner checks for `GET /v1/me/shares`, `PATCH /v1/shares/{id}` and deletion.
- [ ] In `apps/desktop/src/account.rs`, open the system browser and use an [authorization code with PKCE](https://www.rfc-editor.org/rfc/rfc8252.html) and a loopback callback. Keep refresh credentials scoped to the server in OS credential storage. Revoke them on logout and clear them on server change.
- [ ] Sign in on two clients, update a caption and delete the image. Verify old URLs and thumbnails fail immediately, cleanup removes stored copies and another account cannot list the item. Commit account history.

### 8. Edit privately in a browser · S3

- [ ] In `apps/server/tests/drafts.rs`, assert `draft_has_no_public_route`, `handoff_is_single_use` and `expired_draft_is_purged`. Run `cargo test -p server --test drafts`.
- [ ] Implement `POST /v1/drafts` in `apps/server/src/drafts.rs`. Return a one-use browser handoff in the URL fragment. Redeem it for a private session, remove the fragment, and expire unused drafts after a proposed 30 minutes. Store only the flattened crop and issue no public link.
- [ ] Add `apps/web/src/lib.rs` and `index.html`. Build the editor for `wasm32-unknown-unknown`, serve it locally from the Rust service and connect the Mod+E command. Reuse task 4's renderer and bundled fonts. Support download, explicit publication as a new image and reopening a gallery image as a draft.
- [ ] Run `cargo build -p web --target wasm32-unknown-unknown` and exercise a draft in Chrome, Firefox and Safari. Compare the same edit fixture with the desktop PNG. Confirm expiration, undo and original preservation. Commit browser editing.

### 9. Find similar images without creating a share · S4

- [ ] In `apps/server/tests/search.rs`, assert `search_writes_no_files`, `no_gallery_row`, `empty_matches` and `quota_is_recoverable`. In the client test, assert declining disclosure sends zero requests. Run `cargo test -p server --test search` and `cargo test -p client`.
- [ ] In `apps/server/src/search.rs`, expose `POST /v1/search` and `SearchProvider::find(&self, png: &RenderedPng) -> Result<Vec<Match>, SearchError>` as an async operation. Implement [Web Detection](https://docs.cloud.google.com/vision/docs/detecting-web) using synchronous image annotation. Keep credentials server-side, bound request size and cost, and return validated HTTPS links for similar images and matching pages. Keep the payload in memory.
- [ ] In `apps/desktop/src/search.rs`, display the provider and proposed crop before sending. Surface no-match, offline and quota states, with a manual search option when credentials are absent. Test one non-sensitive, licensed fixture against the live provider with operator authorization. Verify no file, share or gallery entry was created. Commit visual search.

### 10. Package, restore and prove parity · R1, R2

- [ ] Add `deploy/compose.yaml`, `deploy/Dockerfile`, `deploy/Caddyfile`, `docs/operations.md` and `apps/server/tests/recovery.rs`. Assert `restore_preserves_live_and_revoked_links` and run `cargo test -p server --test recovery`. Include a backup taken before deletion and a more recent revocation record.
- [ ] Provide a single-server image, persistent volume, configurable public origin, HTTPS proxy, `GET /healthz`, migrations, secret injection, admin bootstrap, quota and expiry controls. For backup, pause writes and snapshot the database and files together. Keep a separate durable revocation log and replay it before reopening restored data. Test clean deployment, upgrade, rollback and restore. [SQLite backup](https://www.sqlite.org/backup.html) · [Caddy HTTPS](https://caddyserver.com/docs/automatic-https)
- [ ] Add `packaging/windows/` for a signed MSI, `packaging/macos/` for a signed and notarized app in a DMG, and `packaging/linux/` for a Flatpak with portal permissions and a desktop entry. Verify X11 and Wayland from the installed package. Test upgrades, startup permissions and uninstall on clean profiles.
- [ ] Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace --locked` in native CI. Build WebAssembly separately. Run `docker compose -f deploy/compose.yaml up --build -d` on a clean test host, then verify the health check and S1–S4.
- [ ] Record all 14 outcomes in `docs/parity.md` against the installed builds. Measure 100 warm captures on each target, reporting median and p95 trigger-to-ready time, user prompt time separately, peak memory on two 4K displays and idle memory after cancellation. Initial targets are p95 under 250 ms on a single 1080p display without a prompt and no retained frame growth after 100 cancellations. Revisit budgets using the first demo.
- [ ] Commit release evidence and publish the compatibility table with any remaining platform exceptions. Require passing native capture, printing, live visual search, revocation and recovery before claiming full parity. Treat a missing integration or an untested OS as an open item.

## What is needed when execution begins

The current host has the Windows x64 Rust toolchain. Schedule interactive macOS and Linux sessions for the first demo. The self-hosted stack can run locally for development. Public distribution later needs a hostname, signing identities and test access to a printer. Integrated web search needs credentials for the selected provider. No service provisioning, credentials or uploads are needed to start the first task.
