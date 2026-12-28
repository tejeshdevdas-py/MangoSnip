# LumenShot

LumenShot is a Rust screenshot editor for Windows, macOS and Linux. Capture and annotate locally, then copy, save, print or share a selection. The optional Rust server provides unlisted links and a private gallery for each account.

## Run

On Windows x64, open the portable `LumenShot.exe` supplied alongside the source folder. The preview build is unsigned. No installer or admin rights are required. The initial window shows the active shortcut and save folder.

1. Choose **Capture area**. Drag across the frozen desktop, or hold Ctrl before dragging to copy on release. On macOS use Command.
2. Drag inside the selection to move it. Use the handles to resize. Select a drawing tool on the vertical bar to mark the image. Choose the pointer to move the crop again.
3. Use the lower toolbar to undo, redo, print, save, copy or cancel. Hover over a tool for its name. For text, click inside the selection, enter the text and press Enter.
4. After copying, paste into another application. On Windows and macOS, use the tray or menu bar to bring the launcher back. Choose **Quit** to release the shortcut. On Linux keep the app running while pasting.

**Open image** brings a PNG, JPEG or BMP into the editor. Select the portion to keep. The source file stays unchanged. Saving always requires a new file name.

## Sharing and gallery

To try the server on this computer, run these commands in PowerShell from the folder containing the Windows executables. Use the same data directory when you start the service again.

```powershell
$env:LUMENSHOT_DATA_DIR = Join-Path $env:LOCALAPPDATA 'LumenShot\Server'
.\LumenShot-Server.exe create-user alice
.\LumenShot-Server.exe serve
```

Open [the gallery](http://127.0.0.1:8787/gallery). On the desktop, choose **Sharing → Sign in with browser**, approve the connection, then press **Ctrl+D** or **Command+D** with a selection active. Review the destination before uploading. The service receives the flattened selection. The browser also supports direct PNG uploads.

<img src="docs/gallery.png" alt="Three synthetic screenshots in the browser gallery with caption search, layout controls and per-image actions" width="900">

Anyone with a link can view and download its screenshot. The gallery belongs to the signed-in user. Edit a caption, copy the link, or delete the image from the gallery. Guest links stay outside the gallery and their deletion keys last for the current desktop session or browser tab. Desktop sign-in lasts until sign-out, server change, expiry or quit.

**Local links only work on this computer.** To share with others, use the [HTTPS deployment and recovery guide](docs/operations.md). It covers Docker Compose, server limits, backups, user management and takedowns. The source includes a [Caddy configuration](deploy/Caddyfile) and a [server container](deploy/Dockerfile).

## Keyboard

The default is Print Screen on Windows and X11, Shift + Command + 9 on macOS, and a desktop-approved shortcut on Wayland. If the default is taken, the app tries Ctrl + Shift + F9 and shows the actual result. A second launch opens the existing window. Pass `--capture` to request a new grab.

Use Ctrl for **Mod** on Windows and Linux, Command on macOS.

| Shortcut | Action |
|---|---|
| Mod + C | Copy the selected image |
| Mod + S | Quick-save in the configured folder, initially Documents |
| Mod + Shift + S | Choose a new file name |
| Mod + P | Print the selected image |
| Mod + D | Review the destination and share the selected image |
| Mod + A or double-click | Toggle the display under the pointer |
| Mod + Shift + A | Toggle the entire captured desktop |
| Arrows / Shift + arrows | Move the crop / adjust its active edges |
| Mod + Z / Mod + Shift + Z | Undo / redo |
| Esc, Mod + X or right-click | Cancel. Esc inside a text field closes the field first. |

## Building from source

Use a current stable Rust toolchain. Windows uses the MSVC toolchain and Windows SDK. On a Mac install Xcode command line tools and target macOS 14 or newer. On Linux install the native build libraries listed in [the CI workflow](.github/workflows/desktop.yml). Linux screenshot and print dialogs depend on the desktop portals and installed backends. GTK 3 is an optional print fallback.

```sh
cargo run --locked -p desktop
cargo run --locked -p desktop -- --capture
cargo build --locked --release -p desktop -p server
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

The executable is `target/release/lumenshot` or `target/release/lumenshot.exe`. The two live Windows tests are opt-in. Run them individually from an interactive desktop. They read screen pixels into memory and discard the result.

```sh
cargo test --locked -p platform --lib windows::tests::live_desktop_capture -- --ignored --exact
cargo test --locked -p desktop live::capture_drag_cancel -- --ignored --exact --nocapture
```

## Privacy and limitations

Only the selected region and committed annotations go to the requested output. The app holds frozen frames in memory while editing. A system screenshot portal, clipboard history or printer spooler may retain its own copy. Blur is cosmetic and may leave details recognizable. Avoid sharing sensitive content.

The current implementation uses one borderless desktop window on Windows and X11. macOS and Wayland use a fullscreen editor of the captured frames. The desktop compositor may show a picker, restrict global shortcuts or require a window to be raised manually. See [verification and open items](docs/parity.md).
