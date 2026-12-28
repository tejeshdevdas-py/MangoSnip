# MangoSnip 0.2 test results

**103 tests passed on Windows x64.** This run skipped the two live capture tests. They passed separately during earlier desktop development.

The Windows upgrade check used a temporary account and a sample image shared with the previous server. The packaged MangoSnip server served the same link and identical PNG bytes before and after the configuration variable names changed. The account and gallery still worked after signing in again. A desktop test verified that importing preferences leaves existing settings intact.

Both Windows executables are unsigned. The macOS arm64 and Linux x64 builds passed Clippy checks on Windows. The Linux server also compiled and linked there. Neither app ran on macOS or Linux.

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
