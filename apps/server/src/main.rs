use server::{Config, auth, store};
use std::{env, io::BufRead, net::SocketAddr, time::Duration};
use tokio::net::TcpListener;

const HELP: &str = "LumenShot server

  lumenshot-server [serve]                   Run on http://127.0.0.1:8787 by default
  lumenshot-server create-user USER          Prompt for a new account password
  lumenshot-server reset-password USER       Change a password and revoke sessions
  lumenshot-server reports                   Show open reports
  lumenshot-server takedown ID               Revoke a screenshot
  lumenshot-server cleanup                   Remove expired and orphaned records
  lumenshot-server invalidate-sessions       Sign out all devices after a restore

Use --password-stdin after USER to read a single line from a pipe.
Set LUMENSHOT_DATA_DIR for all commands to use the same persistent folder.
See docs/operations.md for public URL, quotas and TLS settings.";

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("LumenShot server failed. {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM");
        tokio::select! {_ = tokio::signal::ctrl_c()=>(), _ = term.recv()=>()}
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("serve");
    if matches!(command, "--help" | "-h" | "help") {
        println!("{HELP}");
        return Ok(());
    }
    let config = Config::from_env()?;
    match command {
        "serve" if args.len() <= 1 => {
            let socket = TcpListener::bind(config.bind).await?;
            let s = server::open(config).await?;
            let cleaner = s.clone();
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(300)).await;
                    if server::housekeeping(&cleaner).await.is_err() {
                        eprintln!("Maintenance failed. Check data volume access.");
                    }
                }
            });
            println!(
                "LumenShot is listening on {}. Open {}/gallery",
                socket.local_addr()?,
                s.config.public_url
            );
            println!(
                "Data directory {}. Guest uploads {}. Press Ctrl+C to stop.",
                s.config.data_dir.canonicalize()?.display(),
                if s.config.allow_guests {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            axum::serve(
                socket,
                server::app(s).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(shutdown())
            .await?;
        }
        "create-user" | "reset-password"
            if args.len() == 2 || (args.len() == 3 && args[2] == "--password-stdin") =>
        {
            let pass = if args.len() == 3 {
                let mut line = String::new();
                use std::io::Read;
                std::io::stdin().lock().take(1026).read_line(&mut line)?;
                line.trim_end_matches(['\r', '\n']).to_string()
            } else {
                let line = rpassword::prompt_password("New password (at least 15 characters): ")?;
                if rpassword::prompt_password("Confirm password: ")? != line {
                    return Err("Passwords did not match.".into());
                }
                line
            };
            let state = server::open(config).await?;
            if command == "create-user" {
                auth::create_user(&state, &args[1], &pass).await?;
                println!("Account created.")
            } else {
                auth::reset_password(&state, &args[1], &pass).await?;
                println!("Password changed and sessions revoked.")
            }
        }
        "reports" if args.len() == 1 => {
            let s = server::open(config).await?;
            let reports = store::reports(&s).await?;
            println!("{} report(s)", reports.len());
            for item in reports {
                println!("{}", item.escape_default());
            }
        }
        "takedown" if args.len() == 2 => {
            let s = server::open(config).await?;
            store::takedown(&s, &args[1]).await?;
            println!("Link revoked.");
        }
        "invalidate-sessions" if args.len() == 1 => {
            let s = server::open(config).await?;
            auth::invalidate_sessions(&s).await?;
            println!("All sessions and pending authorizations revoked.");
        }
        "cleanup" if args.len() == 1 => {
            server::open(config).await?;
            println!("Maintenance complete.");
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}
