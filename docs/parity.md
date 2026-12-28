# LumenShot 0.2 milestone status

This is a development build. Scenario IDs correspond to the [release checklist](superpowers/specs/2026-12-28-lightshot-parity.md) in the [original plan](superpowers/plans/2026-12-28-lightshot-rust.md).

| Scope | Implemented and checked here | Still needs native acceptance |
|---|---|---|
| C1–C2 | Single-instance routing, launcher, tray on Windows and macOS, shortcut binding, capture, dimension label, toolbar and handles. The Windows test opened a real frozen overlay, injected a drag, checked a 320 × 180 output and canceled. | Physical key dispatch, focus return in other applications and live clipboard paste. |
| C3–C4 | Negative origins, reverse drag, resize offsets, fullscreen restore, mixed-scale seams, fractional sampling, screen gaps and retry after canceled permission requests are covered by tests. | Live mixed monitors, hot-unplug while editing, actual Mac display arrangements and Linux compositor behavior. |
| E1 | Pen, brush, marker, line, arrow, rectangle, text and blur. Tests check clipping, undo, resizing, color and opacity. | Complex scripts, text composition and editing existing annotations. |
| E2 | Checked PNG, BMP and JPEG file round trips, unique names, cropped pixels, command handling, canceled output and simulated clipboard and disk errors. | Paste into another app, clipboard contention, physical disk full and clipboard ownership on pure Wayland. |
| E3 | Windows GDI, macOS AppKit and Linux Print portal with GTK fallback. Memory drawing, layout, PDF dimensions, page count, colors and margins checked with synthetic images. | OS print dialogs, cancellation and a real printer on each desktop. |
| E4 | Shortcut presets, folder and format persist in a per-user settings file. | Other preferences, language, light mode, startup at login and remembered region. |
| S1 | Explicit destination review, upload progress, cancel and retry, guest deletion, unlisted view and image links, report queue and operator takedown. A simulated desktop interaction dropped the first reply and recovered the same upload. | Check external social composers on a public HTTPS host. Local URLs stay out of social composers. |
| S2 | Local accounts, browser consent with PKCE, desktop and browser galleries, caption search, thumbnails, cross-account isolation and revocation tests. Chrome exercised two isolated profiles against a local server with generated images. | Persistent desktop sign-in and optional OpenID Connect are deferred. Browser clipboard behavior used a test substitute. Test live desktop sign-in through the public host. |
| S3–S4 | The browser can upload PNGs and edit captions. | Browser image editor with private drafts and provider-backed visual search. |
| R1–R2 | Windows x64 portable builds, native CI definitions, [deployment guide](operations.md) and Compose stack. Automated recovery checks include restoring an older database with newer revocation markers. | Hosted CI, native packaging and signing, production HTTPS and a full restore on another host. Docker and Caddy were unavailable here. |

## Machines and tradeoffs

- **Windows x64** was the development host. The test registered Print Screen and the desktop exposed 2560 × 1440 logical units at 150% scaling. The installed Lightshot executable reported 5.5.0.4 file metadata in a 5.5.0.7 directory. Its process and configuration were left alone. The smoke test used simulated pointer events. Exact reference gestures have not been compared side by side.
- **macOS arm64 and Linux x64** passed target-specific Clippy checks from Windows. The Linux x64 server also cross-linked as an ELF executable. Native execution on macOS and Linux remains open. Linux has separate X11 and Wayland paths. The four portable X11 pixel-conversion tests also ran in a Windows harness.
- The portal capture uses an interactive picker and treats its image as one surface. A queued retry waits for the current system prompt to finish. On Wayland a compositor may keep the launcher visible or leave it minimized. Use the launcher or bind `lumenshot --capture` in desktop settings if the shortcut portal supplies no binding.
- Monitor source pixels remain separate. The UI presents the full virtual desktop on Windows and X11, or a scaled overview on macOS and Wayland. Selections operate in desktop coordinates. On Retina, a one-unit keyboard move can cover multiple image pixels. Rendered crops are capped at 100 million pixels.
- The native editor currently uses tiny-skia and bundled fonts through ab_glyph. Text has limited font fallback and shaping. The toolbar uses fixed line widths and a seven-color palette. Blur does not guarantee removal of sensitive information.
- Both Windows executables are local unsigned builds. Service testing used throwaway accounts and generated images on loopback. No persistent user account or public deployment was created.

## Follow-up verification

Run capture, quick copy, paste, save, print and cancellation from an installed build on each desktop. Test one screen above and to the left of another at different scales. Deny capture once and retry. Record permissions, any compositor-owned picker, exact output sizes, and shortcut conflicts. Check p95 latency and retained memory over 100 warm runs before making performance claims.
