# <img src="apps/assets/mangosnip.svg" width="40" alt=""> MangoSnip

MangoSnip is a Rust screenshot editor for Windows, macOS and Linux. You can capture, annotate, copy, save and print offline. Sharing links and browsing your gallery require a MangoSnip server.

[Download the latest release](https://github.com/tejeshdevdas-py/MangoSnip/releases/latest) · [Set up a sharing server](docs/operations.md) · [Build from source](#build-from-source)

For the desktop app, choose the download that starts with `MangoSnip-` and matches your system. Windows x64 users can run the portable `.exe` directly. On Apple silicon Macs and Linux x64, extract the `.tar.gz` and run `./mangosnip`. The binaries are unsigned. The macOS download is a command-line executable that opens the graphical editor and requires macOS 14 or later.

The separate `MangoSnip-Server-` downloads are for hosting your own sharing service.

Upgrading an existing installation? The desktop app imports your settings on first launch. Follow the [server upgrade steps](docs/operations.md#upgrade-an-existing-installation) to keep your gallery and links.

## Update MangoSnip

Versions through 0.2.3 need one last manual upgrade. Install the desktop package for your system in a folder you can write to. Starting with 0.2.4, MangoSnip checks GitHub at startup and once a day while running. When a stable update is available, it downloads only the matching desktop package in the background.

1. Select **Updates** at the bottom of the launcher. On Windows and macOS you can also choose **Software update** in the tray or menu bar.
2. Choose **Check for updates** to check immediately. Turn off **Download updates automatically** here if you prefer manual checks.
3. When you see **Update ready**, choose **Install and restart**. Closing MangoSnip or choosing **Done** leaves your current version in place.

<img src="docs/updates.png" alt="MangoSnip Software Update with installed version, Check for updates and automatic downloads" width="342">

The updater checks the package against the SHA-256 digest from the official GitHub release and verifies its platform. It replaces the running desktop executable at the same path. Your settings and screenshots stay in place. Restarting signs you out of Sharing and clears guest deletion keys, so revoke any guest links you need to remove first.

## Take a screenshot

Open MangoSnip. The launcher shows your shortcut and save folder.

<img src="docs/launcher.png" alt="MangoSnip launcher with Capture area, Open image and capture settings." width="380">

1. Choose **Capture area** and drag across the frozen desktop. For quick copy, hold Ctrl before dragging, or Command on macOS. MangoSnip copies the selection when you release the mouse.
2. Drag inside the selection to move it. Drag a handle to resize it.
3. Draw with the vertical toolbar. Hold **Shift** to draw a straight horizontal or vertical stroke. Use **Text** to add or edit a label. Choose **Move / resize** to adjust the selection again.
4. Use the bottom toolbar to undo, redo, print, share, save, copy or cancel. Hover over a button for its name.

To edit a PNG, JPEG or BMP, choose **Open image**. MangoSnip saves to a new file and leaves the original unchanged.

### Edit text and draw straight lines

Choose **Text** and click inside the selection. Type a label, select a color and search the **Font** menu for a family installed on your computer. Ubuntu Light and Hack are included. Click the **Size** number to type a value from 6 to 256 px, drag it or use the minus and plus buttons. The preview uses the same font renderer as the exported image.

Press Enter in the text field or choose **Apply**. MangoSnip remembers the last applied font and size independently of line width. To change a label, click it again with **Text** before exporting. You can undo that change in one step. Saved and shared images contain the rendered pixels, so reopening a PNG does not restore editable labels.

Hold **Shift** while dragging with the pen, brush, highlighter, line or arrow. MangoSnip uses the nearer horizontal or vertical direction from where you started. Release Shift before the mouse button to return to freehand drawing. Shift makes a rectangle or blur region square.

On Linux, keep MangoSnip running until you paste. On Windows and macOS, reopen the launcher from the system tray or menu bar. Choose **Quit** to release the shortcut.

## Share a screenshot

**Local links work only on this computer.** To share across devices, follow the [HTTPS setup and recovery guide](docs/operations.md). It covers accounts, server limits, backups and link removal. The Docker Compose setup includes a [Dockerfile](deploy/Dockerfile) and a [Caddyfile](deploy/Caddyfile).

### Try sharing on Windows

Open PowerShell in the folder with both executables. If you downloaded the server from GitHub, rename it to `MangoSnip-Server.exe` for these commands. Replace `alice` with your username. Run `create-user` once and enter a password of at least 15 characters.

```powershell
$env:MANGOSNIP_DATA_DIR = Join-Path $env:LOCALAPPDATA 'MangoSnip\Server'
.\MangoSnip-Server.exe create-user alice
.\MangoSnip-Server.exe serve
```

Press Ctrl+C to stop the server. To restart it in a new PowerShell window, repeat the first and last commands.

1. Open **Sharing** in the launcher. Choose **Sign in with browser**, sign in and approve **Connect desktop**.
2. Select an area. Press Ctrl+D on Windows or Linux, or Command+D on macOS. Check the server address and choose **Upload and get link**.
3. Choose **Copy link**. Anyone with the link can read the caption and download the screenshot.

### Manage your gallery

Sign in to [the local gallery](http://127.0.0.1:8787/gallery) to browse your screenshots or upload a file with **Share PNG**. Only you can browse your gallery. Switch between grid and list views, sort by date, caption or pixel count, or press Ctrl+K (Command+K on macOS) to search captions.

Select a thumbnail for **Quick Look**. The left and right arrow keys move through the current page. Press Escape to return to the gallery. Select a caption to open the shared page. Use the screenshot's menu to edit its caption, copy its link or delete it. Deletion disables the link. Recipients can keep downloaded copies.

In the desktop app, open **Sharing** and choose **My links** to manage your recent uploads.

Guest uploads stay out of the gallery. To delete one yourself, choose **Revoke** before quitting the app or switching servers. In a browser, choose **Delete** before closing the original tab.

The desktop app stores credentials in memory. Its session ends when you quit, switch servers, sign out or reach the session time limit.

<img src="docs/gallery.png" alt="Six example screenshots in grid view, with search, sorting and a list view option." width="900">

## Keyboard shortcuts

On Windows, choose **Print Screen** under **Capture settings → Global shortcut**. While MangoSnip is running, including in the tray, it takes over plain Print Screen from Windows. Alt+Print Screen, Windows+Print Screen and other modified combinations still go to Windows. Choose another shortcut, switch it off or quit to release the key. MangoSnip leaves Windows settings unchanged.

The default on X11 is Print Screen. On macOS it's Shift+Command+9. If the default is unavailable, MangoSnip tries Ctrl+Shift+F9. On Wayland, approve the shortcut in the system prompt.

Launching MangoSnip again opens the running app. Use `mangosnip --capture` to start a new capture.

On macOS, use Command in place of Ctrl in this table.

| Shortcut | Action |
| --- | --- |
| Ctrl+C | Copy the selection. |
| Ctrl+S | Save in your chosen folder, initially Documents. |
| Ctrl+Shift+S | Choose a file name. |
| Ctrl+P | Print. |
| Ctrl+D | Review and share. |
| Ctrl+A or double-click | Select the display under the pointer or restore the selection. |
| Ctrl+Shift+A | Select the entire desktop or restore the selection. |
| Arrow keys | Move the selection. |
| Shift+arrow keys | Resize along the active edges. |
| Ctrl+Z | Undo. |
| Ctrl+Shift+Z | Redo. |
| Esc | Step back once. Dismiss an open dialog or stop a drag, then undo one edit at a time. With no edits left, restore or clear the selection. Press again on an empty capture to leave. |
| Ctrl+X, right-click or the toolbar × | Cancel the entire capture immediately. |

Holding Esc counts as one press. Ctrl+Shift+Z restores an edit you undid with Esc. Canceling returns you to the launcher if it was open, or to the tray if MangoSnip was hidden.

## Privacy

Update checks contact GitHub directly and identify the installed MangoSnip version. They send no screenshots, sharing credentials or gallery information. You can turn them off under **Updates**.

MangoSnip keeps the full capture in memory while you edit. It exports only the selection and your finished annotations. The system capture tool, clipboard history or print queue may keep a copy. Blur can leave details recognizable. Crop out sensitive information before sharing.

See [platform tests and known limits](docs/parity.md) for display scaling, Wayland permissions and shortcut restrictions.

## Build from source

Use stable Rust. On Windows, install the Microsoft C++ build tools and Windows SDK. On macOS, install the Xcode command line tools and target macOS 14 or later. On Linux, install the libraries in the [build workflow](.github/workflows/desktop.yml). Linux uses desktop portals for capture and printing. The print dialog can also use GTK 3.

```sh
cargo run --locked -p desktop
cargo run --locked -p desktop -- --capture
cargo build --locked --release -p desktop -p server
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

The build writes `mangosnip` and `mangosnip-server` to `target/release/`. Windows adds `.exe` to both names.

Two optional Windows tests read and discard live screen pixels. Run each separately in an interactive session.

```sh
cargo test --locked -p platform --lib windows::tests::live_desktop_capture -- --ignored --exact
cargo test --locked -p desktop live::capture_drag_cancel -- --ignored --exact --nocapture
```
