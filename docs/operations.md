# Run the MangoSnip sharing service

The server runs on one host. It includes the browser gallery, stores accounts and screenshot records in SQLite, and saves PNGs in a private directory. The desktop editor works offline.

Links are unlisted. Anyone with a link can read the caption and download the image. Keep links out of logs, tickets and analytics. Deletion blocks new requests. Recipients can keep existing copies.

## Upgrade an existing installation

1. Quit the old desktop app to release the shortcut. Stop the previous server and [back up its entire data directory](#back-up).
2. Keep the same public address and storage. Set `MANGOSNIP_DATA_DIR` to the existing folder. In the standalone server, each `MANGOSNIP_` setting takes precedence over its corresponding `LUMENSHOT_` setting. The server opens an existing `lumenshot.sqlite3` in place. It stops if both database names exist, so check which database belongs with the images before continuing.
3. If you use Compose, rename the environment variables to use `MANGOSNIP_` and set `COMPOSE_PROJECT_NAME` to your existing project name (previously `lumenshot` by default). Keep that setting for future Compose commands so the same data and certificate volumes stay attached. Check the volume names with `docker compose -f deploy/compose.yaml config` before starting the service.
4. Update the desktop app and server together. Sign in again, then check an existing link and the gallery. On first launch MangoSnip copies your shortcut, save folder, image format and server address if it finds valid previous settings. It leaves both the previous profile and any existing MangoSnip preferences intact.

## Start on Windows

Open PowerShell in the folder with both executables. Use a private, persistent data directory and the same environment for all server commands.

```powershell
$env:MANGOSNIP_DATA_DIR = Join-Path $env:LOCALAPPDATA 'MangoSnip\Server'
.\MangoSnip-Server.exe create-user alice
.\MangoSnip-Server.exe serve
```

Enter and confirm a unique password of at least 15 characters and at most 1,024 UTF-8 bytes. Usernames are case-insensitive. Use 1 to 64 ASCII letters, digits, periods, underscores or hyphens.

Operators create accounts and reset passwords. MangoSnip has no public registration or email recovery.

### Test sharing and deletion

Local links work only on this computer. Other devices need a [dedicated HTTPS hostname](#publish-on-a-dedicated-https-hostname).

1. Sign in to [the local gallery](http://127.0.0.1:8787/gallery). Choose **Share PNG**, select a file and check the preview and destination. Choose **Create link**. Verify that another browser profile can open the link without signing in.
2. Open **Sharing** in MangoSnip. Keep the local address. To change it, enter your server's HTTPS address and choose **Apply**. Choose **Sign in with browser** and sign in if prompted. Approve **Connect desktop** only for your own request.
3. Capture an area or open an image. Make a selection, press Ctrl+D or Command+D and choose **Upload and get link**. The app sends a flattened PNG of the selection with your committed annotations.
4. Open **My links** on the desktop or refresh the browser gallery. The gallery's three-dot menu lets you edit captions, download images, copy links and delete screenshots. Caption search covers all pages.
5. Delete a screenshot. Open its link in a new tab and check for **Screenshot unavailable**.
6. Press Ctrl+C in the server terminal to stop it. Restart in the same directory with the same environment to retain your data.

If the connection drops, choose **Retry upload** in the same dialog to recover the same link. The server may save the image before you cancel. Recover the link and revoke it if needed.

## Run the Linux x64 binary

The archive targets x86-64 GNU/Linux and glibc 2.31. Run these commands as an unprivileged user in a directory you control on a recent glibc distribution.

```sh
tar -xzf MangoSnip-Server-linux-x64.tar.gz
export MANGOSNIP_DATA_DIR="$PWD/data"
./mangosnip-server create-user alice
./mangosnip-server serve
```

This cross-compiled binary is untested on Linux. [Test sharing and deletion](#test-sharing-and-deletion) locally before configuring a public proxy.

## Run from source

Use stable Rust, a system C compiler and a linker. Run these commands from the repository root. The server bundles SQLite and runs without Node.js or the desktop app.

```sh
cargo build --locked --release -p server
export MANGOSNIP_DATA_DIR="$PWD/data"
./target/release/mangosnip-server create-user alice
./target/release/mangosnip-server serve
```

## Publish on a dedicated HTTPS hostname

Point a DNS record at your Docker Compose host. Reserve TCP ports 80 and 443 for Caddy. Replace `shots.example.org` with your hostname.

```sh
export MANGOSNIP_DOMAIN=shots.example.org
docker compose -f deploy/compose.yaml config -q
docker compose -f deploy/compose.yaml up -d --build
docker compose -f deploy/compose.yaml exec server mangosnip-server create-user alice
curl -fsS "https://$MANGOSNIP_DOMAIN/healthz"
```

Compose exposes only Caddy. The Rust server uses an internal network. Compose disables guest uploads by default.

1. Check that `/healthz` returns `{"status":"ok"}`.
2. Open `/gallery` on your hostname. Set the same HTTPS origin in the desktop app. Serve the gallery and API at the origin root.
3. Repeat the upload and deletion checks from a second device.

Keep the hostname stable for existing links. Save settings in your service manager or a private environment file for subsequent starts.

### Storage and upgrades

Use a dedicated directory on a private local filesystem with enough free space. Restrict operator access. Check mounts before startup. A missing mount can look like an empty installation.

By default a new Compose project mounts `mangosnip_data` at `/data`. Back up Caddy's certificate and configuration volumes separately. Grant UID and GID 10001 read and write access to restored data.

Keep volumes when stopping the stack. For upgrades, [back up the stopped service](#backup-and-recovery), rebuild from a reviewed revision and repeat the checks.

### Use your own proxy

- Terminate TLS, forward all paths to the Rust server, preserve the original `Host` header and disable caching. Restrict backend access to the proxy.
- Set `MANGOSNIP_TRUST_PROXY=true` only if the proxy overwrites `X-Forwarded-For` with exactly one client IP, as in the [Caddyfile](../deploy/Caddyfile).
- Exclude paths, query strings, cookies, authorization headers and request bodies from logs. Limit connections, requests and bandwidth at the proxy.

## Configuration

Use the same settings for every command, including maintenance. Processes inherit variables exported in their terminal.

**Shortening retention can permanently delete older uploads on the next command.** This includes switching from unlimited retention to a time limit.

| Variable | Standalone default | Purpose |
| --- | --- | --- |
| `MANGOSNIP_BIND` | `127.0.0.1:8787` | HTTP listening address and port |
| `MANGOSNIP_PUBLIC_URL` | HTTP on the bind address | HTTPS origin or loopback HTTP without a path, query, fragment or credentials |
| `MANGOSNIP_DATA_DIR` | `data` in the working directory | Dedicated persistent directory outside any public file tree |
| `MANGOSNIP_ALLOW_GUESTS` | `true` for loopback HTTP, otherwise `false` | Allow uploads without an account. Guests can still revoke links after you disable uploads. |
| `MANGOSNIP_TRUST_PROXY` | `false` | Use one proxy-supplied IP for rate limits over HTTPS. |
| `MANGOSNIP_MAX_BYTES` | 20,971,520 | PNG size limit before and after re-encoding, 1 to 134,217,728 bytes |
| `MANGOSNIP_MAX_PIXELS` | 40,000,000 | Maximum width × height, 1 to 100,000,000 pixels |
| `MANGOSNIP_MAX_STORAGE` | 5,368,709,120 | Total PNG storage in bytes. Reserve extra space for SQLite, reports, revocation markers and backups. |
| `MANGOSNIP_RETENTION_SECS` | 0 | Maximum image age in seconds, up to 315,576,000. Zero keeps images until revocation. |
| `MANGOSNIP_SESSION_SECS` | 604,800 | New session lifetime, 1 to 31,557,600 seconds |
| `MANGOSNIP_MUTATIONS_PER_MINUTE` | 60 | Positive write limit per IP per minute. Sign-in attempts have a separate limit of 12 or the write limit, whichever is lower. Each IP can make 900 reads per minute. Restarting resets the counters. |

## Sessions and guest links

Use local HTTP only on a trusted development computer. Browser cookies use `HttpOnly` and `SameSite=Strict`. HTTPS adds `Secure`. Authenticated browser changes require a per-session CSRF header.

The desktop app requests consent in the browser, receives a one-time code through a loopback callback and exchanges it using PKCE. Desktop credentials stay in memory. Desktop and browser sign-out are independent. Password resets revoke all sessions for that account. MangoSnip uses local accounts and issues no refresh tokens.

See [native app sign-in](https://www.rfc-editor.org/rfc/rfc8252) and [CSRF prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html).

Each guest link has a deletion key separate from the URL. Only the desktop session or original browser tab keeps it.

- On the desktop, open **Sharing** and choose **Revoke** before quitting or switching servers.
- In the browser, choose **Delete** before closing the original tab.
- If you lose the key, ask the operator for help.

Sign in before uploading to keep a gallery history. Local saves and earlier guest uploads stay out of the gallery.

## Operator commands

Run `mangosnip-server --help` for usage. With Compose, prefix each command below with `docker compose -f deploy/compose.yaml exec server`.

```sh
mangosnip-server reports
mangosnip-server takedown 0123456789abcdef0123456789abcdef
mangosnip-server reset-password alice
mangosnip-server cleanup
mangosnip-server invalidate-sessions
```

Keep reports confidential. For `takedown`, use the 32-character ID in the report or after `/s/` in the URL. The command revokes the link and removes the image and reports.

Password prompts hide your input. For automation, add `--password-stdin` after the username and pipe one line from a secret manager. Keep passwords out of command arguments.

Maintenance runs at startup, during operator commands and every five minutes. It clears expired sessions, grants and images, deletes orphaned PNGs and revokes links to missing files.

## Backup and recovery

### Back up

1. Stop the service and block maintenance commands. With Compose, run `docker compose -f deploy/compose.yaml stop`.
2. Snapshot the entire application volume, including the SQLite database (`mangosnip.sqlite3` on new installations), any SQLite sidecars, `images/` and `revoked/`.
3. Encrypt backups and restrict access. Keep the latest revocation markers separate from older snapshots.

### Restore

1. Block access and preserve the latest complete `revoked/` directory. Backups can contain deleted screenshots and old password hashes.
2. Restore the database and matching images into an isolated directory or volume. Merge all newer markers into the restored `revoked/` directory. If markers are missing, stay offline until you reconcile all deletions.
3. **Before running any command**, check permissions, mounts, retention and the public origin. On an incomplete restore, maintenance can delete orphaned images or revoke links to missing files.
4. Once the restore is complete, run `mangosnip-server invalidate-sessions` offline to clear restored sessions and pending codes. With Compose, run `docker compose -f deploy/compose.yaml run --rm --no-deps server invalidate-sessions`.
5. Reset passwords changed since the snapshot and resolve any account changes.
6. On an isolated host, check a known live image and the owner's gallery. For a previously revoked ID, verify that `/s/ID`, `/i/ID.png`, `/t/ID.png` and `/v1/shares/ID` each return HTTP 404. Restart the proxy only after these checks pass.

## Local verification

```sh
cargo test --locked -p server -p client
cargo build --locked -p server
npm install --prefix ./target/browser-qa --ignore-scripts playwright-core@1.66.1
NODE_PATH="$PWD/target/browser-qa/node_modules" CHROME_BIN="$(command -v google-chrome)" node apps/server/tests/browser.cjs target/debug/mangosnip-server
```

The optional browser test requires recent versions of Node.js and Chrome. It uses a temporary loopback service, a test account, generated images and a clipboard substitute to protect the system clipboard. See [verification status](parity.md) for remaining checks.
