//! `veyqo server`: start, check, and stop the web dashboard server.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use veyqo_core::RemoteAccess;
use veyqo_server::{AppState, generate_token, is_loopback};

use crate::project::Project;
use crate::theme::{Theme, Tone};

/// Environment variable that sets the access token instead of generating one.
const TOKEN_ENV: &str = "VEYQO_SERVER_TOKEN";

/// Details of a server started from this project, stored in
/// `.veyqo/server.json` so `status` and `stop` can find it.
#[derive(Debug, Serialize, Deserialize)]
struct ServerRecord {
    pid: u32,
    url: String,
}

fn record_path(project: &Project) -> PathBuf {
    project.project_dir.join(".veyqo").join("server.json")
}

fn read_record(project: &Project) -> Option<ServerRecord> {
    let text = std::fs::read_to_string(record_path(project)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Host part to use when this machine connects to a server bound to `bind`.
fn connect_host(bind: &str) -> String {
    let trimmed = bind.trim();
    let unbracketed = trimmed.trim_start_matches('[').trim_end_matches(']');
    if unbracketed == "0.0.0.0" {
        "127.0.0.1".to_owned()
    } else if unbracketed == "::" {
        "[::1]".to_owned()
    } else if unbracketed.contains(':') && !trimmed.starts_with('[') {
        format!("[{unbracketed}]")
    } else {
        unbracketed.to_owned()
    }
}

fn base_url(bind: &str, port: u16) -> String {
    format!("http://{}:{port}", connect_host(bind))
}

async fn healthy(url: &str) -> bool {
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return false;
    };
    matches!(
        client.get(format!("{url}/api/v1/health")).send().await,
        Ok(response) if response.status().is_success()
    )
}

/// Best-effort local network address for a LAN hint, if available.
fn lan_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    // This does not send a packet; it only asks the OS for the route address.
    socket.connect("8.8.8.8:80").ok()?;
    socket.local_addr().ok().map(|addr| addr.ip().to_string())
}

/// Start the dashboard server in the foreground.
pub async fn cmd_server_start(
    project: &Project,
    bind_override: Option<String>,
    port_override: Option<u16>,
    theme: &Theme,
) -> anyhow::Result<()> {
    let bind = bind_override.unwrap_or_else(|| project.config.server.bind_address.clone());
    let bind = bind.trim().to_owned();
    if bind.is_empty() {
        bail!("bind address must not be empty");
    }
    let port = port_override.unwrap_or(project.config.server.port);

    if !is_loopback(&bind) && project.config.server.remote_access == RemoteAccess::Disabled {
        bail!(
            "refusing to bind to {bind} while [server] remote_access = \"disabled\"; \
             set remote_access = \"local\" (trusted network) or \"private\" in veyqo.toml, \
             or bind to 127.0.0.1"
        );
    }

    if let Some(record) = read_record(project)
        && healthy(&record.url).await
    {
        bail!(
            "a VEYQO server is already running at {} (pid {}); stop it with `veyqo server stop`",
            record.url,
            record.pid
        );
    }
    if port != 0 {
        let url = base_url(&bind, port);
        if healthy(&url).await {
            bail!("a VEYQO server is already running at {url}");
        }
    }

    let env_token = std::env::var(TOKEN_ENV)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let token_from_env = env_token.is_some();
    let token = env_token.unwrap_or_else(generate_token);

    let db = project.database().await?;
    let state = AppState::new(
        project.project_dir.clone(),
        project.config.clone(),
        db,
        token.clone(),
    );
    let listener = veyqo_server::bind(&bind, port).await?;
    let addr = veyqo_server::local_addr(&listener)?;
    let url = base_url(&bind, addr.port());

    let record_file = record_path(project);
    if let Some(parent) = record_file.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let record = ServerRecord {
        pid: std::process::id(),
        url: url.clone(),
    };
    std::fs::write(
        &record_file,
        serde_json::to_string(&record).context("cannot encode the server record")?,
    )
    .with_context(|| format!("cannot write {}", record_file.display()))?;

    println!(
        "{} {}",
        theme.tone(Tone::Success, "● Dashboard"),
        theme.tone(Tone::Bold, &url)
    );
    if !is_loopback(&bind)
        && let Some(address) = lan_address()
    {
        let lan_url = if bind.contains(':') {
            format!("http://[{address}]:{}", addr.port())
        } else {
            format!("http://{address}:{}", addr.port())
        };
        println!(
            "  {} {}",
            theme.tone(Tone::Muted, "From another device on this network:"),
            theme.tone(Tone::Accent, &lan_url)
        );
    }
    println!(
        "  {} {}",
        theme.tone(Tone::Muted, "Project:"),
        project.config.project.name
    );
    if token_from_env {
        println!(
            "  {} {}",
            theme.tone(Tone::Muted, "Access token:"),
            theme.tone(Tone::Muted, &format!("from {TOKEN_ENV}"))
        );
    } else {
        println!(
            "  {} {}",
            theme.tone(Tone::Muted, "Access token:"),
            theme.tone(Tone::Accent, &token)
        );
    }
    println!(
        "  {}",
        theme.tone(
            Tone::Muted,
            "Open the URL, sign in with the token, and press Ctrl+C here to stop."
        )
    );
    println!();

    let result = veyqo_server::serve(listener, state).await;
    let _ = std::fs::remove_file(&record_file);
    result?;
    println!("{}", theme.tone(Tone::Muted, "Server stopped."));
    Ok(())
}

/// Check whether the dashboard server answers. Returns false when it does not.
pub async fn cmd_server_status(project: &Project, theme: &Theme) -> anyhow::Result<bool> {
    let record = read_record(project);
    let url = record
        .as_ref()
        .map(|record| record.url.clone())
        .unwrap_or_else(|| {
            base_url(
                &project.config.server.bind_address,
                project.config.server.port,
            )
        });

    if healthy(&url).await {
        let pid = record
            .as_ref()
            .map(|record| format!(" (pid {})", record.pid))
            .unwrap_or_default();
        println!("{} {url}{pid}", theme.tone(Tone::Success, "● Running"));
        Ok(true)
    } else {
        if record.is_some() {
            let _ = std::fs::remove_file(record_path(project));
        }
        println!(
            "{} {url} — start it with `veyqo server start`",
            theme.tone(Tone::Muted, "○ Not running")
        );
        Ok(false)
    }
}

/// Stop the server process recorded in `.veyqo/server.json`.
pub async fn cmd_server_stop(project: &Project, theme: &Theme) -> anyhow::Result<()> {
    let Some(record) = read_record(project) else {
        bail!("no server is recorded for this project; start one with `veyqo server start`");
    };
    let pid = record.pid;
    if pid <= 1 {
        bail!("refusing to stop process {pid}");
    }

    #[cfg(unix)]
    {
        let status = std::process::Command::new("kill")
            .arg(pid.to_string())
            .status()
            .context("cannot run `kill`")?;
        if !status.success() {
            bail!("could not stop process {pid} (it may have already exited)");
        }
        for _ in 0..20 {
            if !healthy(&record.url).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        let _ = std::fs::remove_file(record_path(project));
        println!(
            "{} Server stopped (pid {pid}).",
            theme.tone(Tone::Warning, "■")
        );
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = theme;
        bail!(
            "`veyqo server stop` is not supported on this system; press Ctrl+C in the server terminal"
        )
    }
}
