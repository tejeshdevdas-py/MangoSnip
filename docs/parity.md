# MangoSnip 0.2.4 test results

**134 automated tests passed on Windows x64.** The default run skips two benchmarks, two interactive tests and one public download test. The desktop and server passed Clippy checks for Windows x64, macOS arm64 and Linux x64.

## Desktop updates in 0.2.4

The release client test fetched the public 0.2.3 metadata and just the Windows desktop executable. Separate checks passed for all three 0.2.3 desktop packages. Tests covered cached file changes, invalid digests, unexpected download hosts, malformed archives, older versions, prereleases and rollback on a failed launch.

An isolated Windows rehearsal replaced a running test executable, relaunched at the same path, acquired the instance lock and cleaned up the previous file. A separate UI test verified that Done leaves the update pending and that the install button rechecks the cached file. Native replacement on macOS and Linux still needs a manual check.

The updater trusts GitHub's release metadata over HTTPS. Builds have no independent publisher signature. Run the app from a writable folder and keep the self-hosted server on its own upgrade schedule.

## Escape in 0.2.3

Tests sent keyboard and pointer events to the editor using synthetic images. They checked that Escape cancels an unfinished stroke, move or resize, leaves earlier marks intact and allows redo after undoing an annotation. Holding the key took one step. The tests also checked that leaving an empty capture restores the launcher's previous visibility, sends no quit command and allows another capture.

## Print Screen and PNG saves in 0.2.2

Median times on one Windows PC using optimized builds.

| Operation | 0.2.1 | 0.2.2 |
| --- | ---: | ---: |
| Shortcut to captured pixels, app in tray | 135.71 ms | 43.70 ms |
| Shortcut to selection overlay prepared, app in tray | 239.58 ms | 64.44 ms |
| Shortcut to captured pixels, launcher visible | 191.29 ms | 59.74 ms |
| Shortcut to selection overlay prepared, launcher visible | 283.01 ms | 94.86 ms |
| Save a synthetic 1280 × 720 desktop as PNG | 5.54 ms | 3.91 ms |
| Save a synthetic 3840 × 2160 desktop as PNG | 22.21 ms | 7.40 ms |
| Save a 3840 × 2160 mix of graphics and noise as PNG | 29.06 ms | 13.79 ms |

The Windows timing harness sent the same event as the Print Screen listener from a background thread. It alternated between the visible launcher and the tray for five trials each per build. Capture time ended when the worker had the live desktop pixels. Overlay time ended when the app prepared the first full-size selection view. Keyboard delivery, GPU presentation and monitor refresh are outside those timings. The first overlay after launch took 284 ms in 0.2.2. A colored marker checked for the launcher in each capture. It appeared in the control run with hiding disabled and in none of the timed captures. The harness discarded all captured pixels in memory.

The PNG comparison alternated versions over seven pairs after warmup. It included creating a temporary file, encoding, flushing, syncing and renaming it. The decoded images matched their inputs. The 4K desktop file shrank from 5.47 MB to 1.92 MB. Pure noise grew from 33.18 MB to 34.53 MB and a solid color from 166 KB to 324 KB. The encoder uses up to eight workers for large files. Sharing and gallery encoding are unchanged.

## Earlier upgrade checks

The Windows upgrade check used a temporary account and a sample image shared with the previous server. The packaged MangoSnip server served the same link and identical PNG bytes before and after the configuration variable names changed. The account and gallery still worked after signing in again. A desktop test verified that importing preferences leaves existing settings intact.

## Desktop performance in 0.2.1

Windows x64 release builds were compared on the same PC using synthetic images. Times below are medians. These measurements cover individual operations. They exclude screen capture permissions, GPU display time and network transfers.

| Operation | 0.2.0 | 0.2.1 |
| --- | ---: | ---: |
| Add an arrow to a 4K selection with an existing blur | 43.33 ms | 0.083 ms |
| Same edit with a 2048-pixel texture limit | 77.61 ms | 0.063 ms |
| Prepare the initial 4K image at that lower texture limit | 43.18 ms | 2.99 ms |
| Windows 4K bitmap copy and conversion | 24.37 ms | 15.17 ms |
| Save a 1280 × 720 BMP | 2,266 ms | 7.37 ms |
| Save the same image as JPEG | 401 ms | 20.92 ms |
| Save the same image as PNG | 10.34 ms | 9.95 ms |

The editor test simulates 32 arrow gestures after one blur, timing two UI frames for each gesture. It includes preparing the texture updates. Each final export matched a complete redraw. A native memory bitmap supplied the Windows copy benchmark, with 100 samples after warmup. The save comparison alternated versions over seven pairs after warmup and included file creation, encoding, sync and rename. Output bytes matched across versions.

The editor keeps one rendered selection of up to 64 MiB while editing. A changed crop, undo, redo or a revised label triggers a full redraw. Larger selections still render at full export resolution. Version 0.2.1 skipped a fixed 95 ms delay for shortcuts when already hidden in the tray. Requests from the launcher button and tray menu still allow time for those controls to disappear.

Run the synthetic editor and file benchmarks separately on an idle computer. Both leave the desktop and clipboard untouched.

```sh
cargo test --release --locked -p desktop editing_latency -- --ignored --nocapture
cargo test --release --locked -p desktop benchmark_save -- --ignored --nocapture
```

## Sharing and recovery

Scenario codes match the [release checklist](superpowers/specs/2026-12-28-mangosnip-parity.md) and [plan](superpowers/plans/2026-12-28-mangosnip-rust.md).

The browser test used two Chrome profiles, generated images and a test clipboard. The packaged server ran locally with temporary accounts. The checks covered keyboard navigation in Quick Look, caption sorting, search and switching to list view. The visual review included the gallery at desktop and phone widths, the browser's dark appearance and the Windows editor at 150% scaling.

| Scenario | Result | Next check |
| --- | --- | --- |
| S1. Share a link | Retrying after a lost reply returned the same link. Tests also covered approval, progress, cancellation, guest deletion, reports and takedowns. | Test X and Facebook sharing over HTTPS. MangoSnip hides these options for local links. |
| S2. Manage a gallery | Owners could search and sort screenshots, preview them and edit captions. Another account could neither list nor edit their images. Deletion blocked the page, image, thumbnail and metadata. | Sign in on a public host and paste a link into another app. |
| R1. Distribute the apps | The build produced portable Windows executables and a Linux server archive. | Run the [hosted builds](../.github/workflows/desktop.yml). Sign the packages and test installation, upgrades and removal. |
| R2. Restore the service | Restoring an older database with newer revocation records kept deleted links unavailable. | The test machine lacked Docker and Caddy. Test [HTTPS and recovery](operations.md) on a second host. |

Desktop sign-in uses local accounts, browser consent and a one-time code with PKCE. Quitting ends the session. OpenID Connect remains planned.

The browser accepts PNG uploads and caption edits. S3 and S4 still need private drafts, image editing and reverse image search.

## Capture and editing

An earlier Windows test registered Print Screen on a 2560 × 1440 desktop at 150% scaling. It simulated a drag, checked the 320 × 180 selection and canceled the capture. Four X11 pixel conversion tests also ran on Windows.

The new Windows Print Screen listener installed and released twice. A simulated press, repeat and release sent one capture request to a private test queue. Tests also checked modified shortcuts. The restarted Windows build had one active listener. This run did not trigger a live screenshot. A separate font check rendered distinct samples with Arial, Segoe UI and Times New Roman.

| Scenario | Result | Next check |
| --- | --- | --- |
| C1 and C2. Capture | A second launch opens the running app. Each selection shows dimensions, handles and toolbars. | Check the shortcut, window focus, Windows tray and macOS menu bar. |
| C3 and C4. Select across displays | Tests covered reverse drags, resizing, full-screen restore and permission retries. Display layouts included negative coordinates, gaps and different scales. | Disconnect a monitor while editing. Check physical displays on each platform, including X11 and Wayland. |
| E1. Annotate | Tests checked axis locking with Shift, square regions, clipping, color and opacity. Reopening a text label, changing the font and size, undoing and redoing preserved its position and layer order. | Test complex scripts and text input methods. Editing existing shapes remains planned. |
| E2. Copy or save | Tests checked PNG, BMP and JPEG output, names, shortcuts and cancellation. They simulated disk and clipboard errors. | Try a full disk and a busy clipboard. On Wayland, paste after closing the editor. |
| E3. Print | Tests checked page count, dimensions, layout, margins and colors with generated images. | Try each print dialog, cancel a job and print a physical page. |
| E4. Save preferences | MangoSnip remembers the shortcut preset, save folder, format and server address. | Language, light mode, startup at login and restoring the last selection remain planned. |

## Known limits

Windows and X11 show the whole desktop in one window. macOS and Wayland show a scaled overview. MangoSnip keeps the original pixels but measures selections in desktop coordinates. On Retina, one arrow key press can move several pixels. Exports stop at 100 million pixels.

The Wayland picker returns one image. Retries wait for the prompt to close. The launcher may stay visible or minimized. If the desktop offers no shortcut, use the launcher or assign `mangosnip --capture` in desktop settings.

The editor uses tiny-skia and ab_glyph with installed fonts, Ubuntu Light and Hack. Font fallback and text shaping are limited. Text sizes range from 6 to 256 px. Drawing tools offer seven colors and four widths. Blur can leave sensitive information visible.

Printing uses GDI on Windows, AppKit on macOS and the Print portal on Linux. Linux can fall back to GTK.

## Repeat the desktop checks

Place one monitor above and to the left of another at a different scale. Deny capture once and retry. Test quick copy, paste, save, print and cancellation. Record prompts, shortcut conflicts and output dimensions.

Compare gestures with Lightshot separately. Its Windows executable reported version `5.5.0.4` in a `5.5.0.7` directory. The tests left that installation unchanged.

Record the 95th percentile of capture time and retained memory over 100 captures with the app already running.
