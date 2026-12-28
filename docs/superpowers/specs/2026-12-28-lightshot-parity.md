# Lightshot desktop parity and release tests

**Release 1** brings the desktop capture workflow to Windows, macOS and native Linux, with a Rust service the operator can host on their own domain. The [implementation plan](../plans/2026-12-28-lightshot-rust.md) gives the build order.

The target combines the Windows and Mac desktop features. The official download page describes running Lightshot through Wine on Linux, so Linux needs a native adaptation. Browser editing is in scope. Browser extensions, the Lightshot brand, and interoperability with existing prnt.sc accounts and links are outside this desktop release. [Lightshot downloads](https://app.prntscr.com/en/download.html) · [Mac feature list and release history](https://apps.apple.com/us/app/lightshot-screenshot/id526298438?mt=12)

## What users should be able to do

Each row is a release test. Run the same tasks against the reference desktop builds during the first milestone. Record the version, observed gestures, settings and differences in `docs/parity.md`. These are planned tests. None has run yet.

| ID | User action | Evidence of success |
|---|---|---|
| C1 | Start from the tray, menu bar, launcher or global shortcut. | One capture starts. Repeated triggers open no extra overlays. A conflicting shortcut leaves a working menu action and a way to rebind. |
| C2 | Drag in any direction on a frozen desktop. | The rest of the screen dims. A live pixel count, eight handles, tools beside the crop and actions below it stay visible at every edge. A click without a drag exports nothing. |
| C3 | Move, resize, use the keyboard, select a full display and restore. | Edges can be adjusted by one output pixel. Fullscreen toggles back to the prior bounds. With a changing test clock behind the overlay the frozen image remains unchanged. |
| C4 | Capture on either monitor or across their boundary. | The size label matches decoded pixels. A negative origin, different scale factors, vertical layout and a gap in the desktop produce no duplicated seams or displaced marks. A disconnected screen cancels cleanly. |
| E1 | Add freehand pen marks, a line, arrow, rectangle, highlighter and text. | Change color and thickness, edit Unicode text, undo and redo. Move or resize the crop. Marks stay attached to their source pixels and clip to the crop. Undo restores the original pixels. |
| E2 | Copy, quick-copy, save or cancel. | Paste into another app after the overlay closes. PNG and BMP match the rendered crop pixel for pixel. JPEG has the same bounds and orientation. Quick-save uses the last folder, initially Documents, and never overwrites silently. Cancel changes neither files nor clipboard. |
| E3 | Print landscape and portrait selections. | Open the system dialog. The preview fits one printable page with intact aspect ratio, marks and margins. Verify a PDF output and a physical print. Cancellation or an unavailable printer preserves the edits. |
| E4 | Change preferences and restart. | Persist language, light/dark appearance, shortcuts, remembered area, size/format, quick actions, link copying, server address and optional startup at login. Help, feedback, about and quit remain reachable without a tray. |
| S1 | Upload as a guest. | Show the destination and who can view the image. Report progress, allow cancellation and retry, return one short unlisted URL. Open it signed out, copy the link, open an X or Facebook share composer, report abuse and revoke via the guest deletion control. |
| S2 | Sign in from the desktop and use a second browser. | New signed-in uploads appear in the owner's gallery. Change a caption, reopen the image and delete it. Guests, other accounts, local saves and searches never appear. The old page and image URLs stop serving the deleted item. |
| S3 | Open the selection in the browser editor. | A private draft opens with pen, brush, highlight, blur, text and the desktop shapes. Undo, download and explicitly publish a new image. An expired draft cannot be opened. Editing a shared copy leaves the original intact. |
| S4 | Search the web for visually similar images. | Name the provider before sending. With a configured provider, return thumbnails or links to similar images and matching pages. Handle no results, timeout, quota and denial. No public link or gallery entry is created. |
| R1 | Install, upgrade, restart and uninstall each desktop package. | Preferences survive an upgrade. Uninstall removes startup hooks and leaves user screenshots alone. Record each OS, architecture, display setup, shortcut and print result. |
| R2 | Start the service on a clean host, then restore it on another. | A new operator can configure HTTPS, sign in, share, revoke and restore using the supplied guide. A recovery test verifies that deleted links stay revoked. |

The capture, editing and output tests draw on the [desktop product screenshots](https://app.prntscr.com/en/index.html), [keyboard and sharing tutorials](https://app.prntscr.com/en/tutorials.html), [file formats and online editor](https://app.prntscr.com/en/learnmore.html) and [printing and search listing](https://apps.apple.com/us/app/lightshot-screenshot/id526298438?mt=12). The service tests cover [guest access](https://app.prntscr.com/en/privacy.html), [gallery behavior](https://app.prntscr.com/en/about-gallery.html) and [removal requests](https://app.prntscr.com/en/faq.html).

## Keyboard contract

Use **Print Screen** on Windows and X11 where available, **⇧⌘9** on macOS and the desktop-approved shortcut on Wayland. In the table, **Mod** means Ctrl on Windows/Linux and Command on macOS. Match the [documented shortcuts](https://app.prntscr.com/en/hotkeys.html) and [fullscreen restore gesture](https://app.prntscr.com/ru/hotkeys.html). Confirm the proposed bindings and platform variations against installed reference builds before freezing defaults.

| Gesture | Result |
|---|---|
| Mod held when the drag begins | Copy on release where the app owns the drag. |
| Mod+C / Mod+S | Copy / quick-save. The Save button also offers Save As. |
| Mod+A or double-click the selection background | Toggle the display under the pointer and restore the previous rectangle. Offer All Displays separately. |
| Mod+D / Mod+E | Upload / open a private browser editing session. |
| Esc / Mod+X | Cancel capture. While typing, text commands take priority and Esc leaves the text field first. |
| Proposed Mod+P / Mod+Z / Mod+Shift+Z | Print / undo / redo. |
| Proposed arrows / Shift+arrows | Nudge the crop / adjust the active edge by one output pixel. |

## Native test matrix

Initial hardware targets are proposals. Test real interactive sessions as well as running automated tests.

| Environment | Primary implementation | Required checks |
|---|---|---|
| Windows 11 x64 | [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey), [PerMonitorV2](https://learn.microsoft.com/en-us/windows/win32/hidpi/setting-the-default-dpi-awareness-for-a-process), [BitBlt](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-bitblt) and [PrintDlg](https://learn.microsoft.com/en-us/windows/win32/dlgbox/print-dialog-box) | Screen left of primary, 100% and 150% scaling, shortcut already owned, clipboard busy, paste into Paint. |
| macOS 14+ on Apple silicon and Intel | [ScreenCaptureKit](https://developer.apple.com/videos/play/wwdc2023/10136/), menu bar and [NSPrintOperation](https://developer.apple.com/documentation/appkit/nsprintoperation/) | Deny, grant and relaunch for [Screen Recording](https://developer.apple.com/documentation/screencapturekit/capturing-screen-content-in-macos). Test 1× external above 2× Retina, optional downscaling, Spaces and paste into Preview. |
| Linux x64, native X11 | [x11rb root image](https://docs.rs/x11rb/latest/x11rb/protocol/xproto/fn.get_image.html), global key grab and system print dialog | Verify channel order, competing key grabs and paste into an image editor after closing the overlay. Keep the [clipboard owner](https://github.com/1Password/arboard#clipboard-ownership) alive. |
| Linux x64, GNOME and KDE Wayland, plus a wlroots session | Probe [Screenshot](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Screenshot.html), [GlobalShortcuts](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html) and [Print](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Print.html) independently. | Test consent, cancellation, an empty binding and missing portals. Check clipboard with XWayland disabled. Use a fullscreen editor for the returned image when [window placement](https://docs.rs/winit/latest/winit/window/struct.Window.html#method.set_outer_position) is unavailable. |

**Wayland exceptions** must be visible in the release report. A compositor may own selection or require a picker. Allow a desktop shortcut bound to `--capture`, importing an OS screenshot and saving a print-ready PDF as fallbacks. An imported file alone does not pass capture, and PDF export alone does not pass printing. Require real capture and direct print on the supported GNOME and KDE configurations.

## Proposed product decisions

- **Coordinates.** Use signed desktop coordinates with top-left origin and half-open rectangles. Keep native pixels on one display. Across displays, intersect per screen, map through actual frame dimensions and render at the highest intersecting pixels-per-desktop-unit ratio. Round shared edges once. Fill uncovered gaps black. Offer 1× output on Retina. A portal image without layout metadata is one surface.
- **Privacy.** Local capture, annotation, save and copy work offline. Only the flattened selection can reach sharing, editing or search. Strip metadata, hide controls and discard canceled frames. A share link is viewable by anyone who receives it. Show this before upload. A private draft and a search never create a share by themselves.
- **Hosting.** Ship one Rust server with SQLite and a private file volume. Local accounts work without an external identity provider. Offer optional social sign-in. Keep guest uploads operator-configurable. The operator sets the public hostname, retention, storage budget and search provider.
- **Search.** Use a server-side adapter for [Google Cloud Vision Web Detection](https://docs.cloud.google.com/vision/docs/detecting-web) as the initial implementation. It needs operator credentials and may incur charges. Without it, offer a user-driven [search by image](https://support.google.com/websearch/answer/1325808?co=GENIE.Platform%3DDesktop&hl=en) using a saved crop. Only a live, opt-in end-to-end search counts as integrated parity.
