# Running the LumenShot sharing service

The server runs on one host. It embeds the browser gallery, stores account and screenshot records in SQLite, and keeps PNG files in a private directory. The desktop editor still works when the service is offline.

## Try it on Windows

Run these commands from the directory containing both executables. Use a private, persistent data directory. Keep the same environment for administration and serving.

```powershell
$env:LUMENSHOT_DATA_DIR = Join-Path $env:LOCALAPPDATA 'LumenShot\Server'
.\LumenShot-Server.exe create-user alice
.\LumenShot-Server.exe serve
```

Enter a unique password when prompted. Usernames are case-insensitive, 1–64 ASCII letters, numbers, periods, underscores or hyphens. Passwords must contain at least 15 characters and fit within 1,024 UTF-8 bytes. The operator creates accounts. There is no public registration or email recovery.

1. Open [the local gallery](http://127.0.0.1:8787/gallery). Sign in and choose **Share PNG**. Review the image and destination, then choose **Create link**. Another browser profile on this computer can view the link without signing in.
2. Launch LumenShot and open **Sharing**. Keep the local address or enter the HTTPS address of your own server and choose **Apply**. Choose **Sign in with browser**, sign in if prompted and approve **Connect desktop** only for your own request.
3. Capture an area or open an image. Make a selection, press Ctrl+D or Command+D and confirm the upload. The desktop sends a flattened PNG of the selected area with the committed marks. If the connection drops, retry from the same dialog to recover the same link. Cancellation may happen after a commit. Recover the link and revoke it if needed.
4. Open **My links** on the desktop or refresh the browser gallery. Use the three-dot menu to edit a caption, download the file, copy its link, or delete it. Captions are visible to recipients. Search matches captions across pages. Check a deleted link in a fresh tab. It should show **Screenshot unavailable**.
5. Press Ctrl+C in the server terminal to stop it. Restart from the same directory with the same environment to retain your data.

Local links work only on this computer. Use a dedicated hostname with HTTPS for sharing between computers. A link is unlisted and everyone who has it can access the image. Keep the URL out of access logs, tickets and analytics. Deletion blocks new requests. A recipient can retain a copy they already received.

## Run the Linux x64 binary

The supplied Linux archive was cross-compiled for x86-64 GNU/Linux with a glibc 2.31 target. Use an unprivileged user on a recent glibc distribution. These commands start a local service in a directory you control. The executable contains the gallery assets.

```sh
tar -xzf LumenShot-Server-linux-x64.tar.gz
export LUMENSHOT_DATA_DIR="$PWD/data"
./lumenshot-server create-user alice
./lumenshot-server serve
```

The Linux binary has not been run on a Linux host here. Verify the local workflow before configuring a public proxy.

## Run from source

From the repository root with stable Rust, a system C compiler and a linker, run the following commands. The server bundles SQLite. It has no desktop or Node.js runtime dependency.

```sh
cargo build --locked --release -p server
export LUMENSHOT_DATA_DIR="$PWD/data"
./target/release/lumenshot-server create-user alice
./target/release/lumenshot-server serve
```

## Publish on a dedicated HTTPS hostname

Use a host with Docker Compose, a DNS record pointing to it, and TCP ports 80 and 443 available to Caddy. Substitute your own hostname for the example. The example stack mounts persistent volumes and exposes only Caddy. The Rust service listens on an internal network. Guest uploads are off by default.

```sh
export LUMENSHOT_DOMAIN=shots.example.org
docker compose -f deploy/compose.yaml config -q
docker compose -f deploy/compose.yaml up -d --build
docker compose -f deploy/compose.yaml exec server lumenshot-server create-user alice
curl -fsS "https://$LUMENSHOT_DOMAIN/healthz"
```

Check that the health response is `{"status":"ok"}`. Open the gallery on that hostname, set the same origin in the desktop app and repeat the upload and deletion checks from a second device. The gallery and API are served at the origin root. Keep the hostname stable. Previously shared links use it. Store the configuration in the service manager or a private environment file for subsequent starts.

The stack uses `lumenshot_data` at `/data` for the application and separate Caddy volumes for certificates and configuration. Back up these volumes separately. The application runs with numeric UID and GID 10001. Give these IDs read and write access to restored data. For upgrades, take a stopped backup, rebuild from a reviewed revision and repeat the checks. Keep the volumes when stopping the stack.

For your own proxy, terminate TLS, route all paths to the Rust server, preserve the original Host and disable caching. Keep the backend port accessible only to your proxy. Set `LUMENSHOT_TRUST_PROXY=true` only if the proxy overwrites `X-Forwarded-For` with exactly one client IP, as in [the Caddyfile](../deploy/Caddyfile). Filter request paths, query strings, cookies, authorization headers and request bodies from logs. Apply connection, request and bandwidth limits at the edge. Restrict operator access. Use a private local filesystem with enough free space and a dedicated data directory. A missing mount can look like an empty installation.

## Configuration

Set these variables for every command, including maintenance. Exporting a variable in a terminal applies to processes started from that terminal.

| Variable | Default for the standalone executable | Purpose |
| --- | --- | --- |
| `LUMENSHOT_BIND` | `127.0.0.1:8787` | IP and port. The service speaks HTTP to the local client or proxy. |
| `LUMENSHOT_PUBLIC_URL` | HTTP on the bind address | HTTPS origin, or loopback HTTP for local use. No path, query or credentials. |
| `LUMENSHOT_DATA_DIR` | `data` in the working directory | Dedicated persistent directory outside any public file tree. |
| `LUMENSHOT_ALLOW_GUESTS` | `true` for local HTTP, otherwise `false` | Allow account-free uploads. Existing guest links can still be revoked when disabled. |
| `LUMENSHOT_TRUST_PROXY` | `false` | Use a single proxy-supplied IP for request limits over HTTPS. |
| `LUMENSHOT_MAX_BYTES` | 20,971,520 | Maximum encoded PNG bytes, incoming and re-encoded. Range 1 to 134,217,728. |
| `LUMENSHOT_MAX_PIXELS` | 40,000,000 | Maximum width × height. Range 1 to 100,000,000. |
| `LUMENSHOT_MAX_STORAGE` | 5,368,709,120 | Total bytes of stored PNGs. Reserve separate space for SQLite, reports, the revocation journal and backups. |
| `LUMENSHOT_RETENTION_SECS` | 0 | Maximum image age in seconds. Zero keeps images until revoked. Maximum 315,576,000. Reducing this can permanently delete older uploads during the next command. |
| `LUMENSHOT_SESSION_SECS` | 604,800 | Lifetime of new sessions in seconds, 1 to 31,557,600. |
| `LUMENSHOT_MUTATIONS_PER_MINUTE` | 60 | Positive write budget per IP. Sign-in has a separate budget capped at 12 and reads at 900 per minute. Budgets reset on service restart. |

## Sessions and guest links

Browser sessions use HttpOnly, SameSite cookies and a per-session CSRF header for authenticated changes. HTTPS adds the Secure flag. Local HTTP is intended for a trusted development machine. Desktop sign-in opens the browser for consent and exchanges a one-time code with PKCE through a loopback callback. Desktop credentials stay in memory. Desktop and browser sign-out are independent. Resetting the password revokes all sessions for that account. The implementation uses local accounts only and has no refresh tokens. For background, see [native app sign-in](https://www.rfc-editor.org/rfc/rfc8252) and [CSRF prevention](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html).

Guest uploads have a separate deletion key. The key stays in the desktop session or the originating browser tab. It is absent from the shared URL. Use **Revoke** before quitting or switching servers, or **Delete** in the originating browser tab before closing it. Lost guest credentials require help from the operator. Sign in before uploading to keep a manageable history. Local saves and previous guest uploads never enter the account gallery.

## Operator commands

Run `lumenshot-server --help` for usage. In the stack, prefix each command below with `docker compose -f deploy/compose.yaml exec server`.

```sh
lumenshot-server reports
lumenshot-server takedown 0123456789abcdef0123456789abcdef
lumenshot-server reset-password alice
lumenshot-server cleanup
lumenshot-server invalidate-sessions
```

Use the actual 32-character ID from the report or the path after `/s/`. Treat report output as confidential. Takedown revokes the link and removes the associated image and reports. The password commands prompt without echoing. For automation, supply `--password-stdin` after the username and pipe one line from a secret manager. Avoid passwords in command arguments. Maintenance runs at startup, during operator commands and every five minutes. It clears expired sessions, grants and images and reconciles missing or orphaned image files.

## Backup and recovery

1. Stop the service and prevent maintenance commands during the backup. For Compose run `docker compose -f deploy/compose.yaml stop`. Snapshot the entire application volume, including `lumenshot.sqlite3`, any SQLite sidecars, `images/` and `revoked/`. Encrypt and restrict backups. Retain the newest revocation markers independently of older snapshots.
2. Before restoring, stop access and preserve the latest complete `revoked/` directory. Restore the database and matching image files into an isolated directory or volume. Merge all newer revocation markers into the restored directory. If the latest markers are lost, keep the restored service offline until deletions have been reconciled. A backup can contain deleted screenshots and old passwords.
3. Check permissions, mounted directories, retention and origin **before running any command**. An incomplete restore can trigger orphan deletion or mark missing files as revoked. With the complete restore in place, run `lumenshot-server invalidate-sessions` offline to clear restored sessions and pending codes. For Compose use `docker compose -f deploy/compose.yaml run --rm --no-deps server invalidate-sessions`. Reset any passwords changed since the snapshot and resolve any account changes before restoring public access.
4. On an isolated host, verify a known live image and confirm a previously revoked ID returns HTTP 404 for `/s/ID`, `/i/ID.png`, `/t/ID.png` and `/v1/shares/ID`. Check the owner gallery. Bring the proxy back only after verification.

## Local verification

```sh
cargo test --locked -p server -p client
cargo build --locked -p server
npm install --prefix ./target/browser-qa --ignore-scripts playwright-core@1.66.1
NODE_PATH="$PWD/target/browser-qa/node_modules" CHROME_BIN="$(command -v google-chrome)" node apps/server/tests/browser.cjs target/debug/lumenshot-server
```

The optional browser test uses a throwaway loopback service, a synthetic user and generated pictures. It stubs the clipboard to protect the system clipboard. Run it on a machine with modern Node.js and Chrome. See [verification status](parity.md) for what still needs testing.
