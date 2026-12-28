# LumenShot

A local screenshot editor written in Rust. This is the first desktop build of a Lightshot-style workflow. The app captures on demand and works offline. There is no upload or account service in this build.

## Run

On Windows x64, open the portable `LumenShot.exe` supplied alongside the source folder. The preview build is unsigned. No installer or admin rights are required. The initial window shows the active shortcut and save folder.

<img src="docs/launcher.png" alt="LumenShot launcher with Capture area, Open image, shortcut and save preferences" width="424">

1. Choose **Capture area**. Drag across the frozen desktop, or hold Ctrl before dragging to copy on release. On macOS use Command.
2. Drag inside the selection to move it. Use the handles to resize. Select a drawing tool on the vertical bar to mark the image. Choose the pointer to move the crop again.
3. Use the lower toolbar to undo, redo, print, save, copy or cancel. Hover over a tool for its name. For text, click inside the selection, enter the text and press Enter.
4. After copying, paste into another application. On Windows and macOS, use the tray or menu bar to bring the launcher back. Choose **Quit** to release the shortcut. On Linux keep the app running while pasting.

**Open image** brings a PNG, JPEG or BMP into the editor. Select the portion to keep. The source file stays unchanged. Saving always requires a new file name.

## Keyboard

The default is Print Screen on Windows and X11, Shift + Command + 9 on macOS, and a desktop-approved shortcut on Wayland. If the default is taken, the app tries Ctrl + Shift + F9 and shows the actual result. A second launch opens the existing window. Pass `--capture` to request a new grab.

Use Ctrl for **Mod** on Windows and Linux, Command on macOS.

| Shortcut | Action |
|---|---|
| Mod + C | Copy the selected image |
| Mod + S | Quick-save in the configured folder, initially Documents |
| Mod + Shift + S | Choose a new file name |
| Mod + P | Print the selected image |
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
cargo build --locked --release -p desktop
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
