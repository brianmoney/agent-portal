//! Desktop canvas host (PLAN.md §4): one native child webview per opened
//! agent, overlaid on the main window's Agents stage. Agent web UIs are separate
//! origins with their own cookie-bound auth, so they must never be iframed into
//! the portal page; each child webview loads the agent URL directly with the
//! app's persistent WebView profile.
//!
//! Switching agents shows the already-loaded webview for that agent instead of
//! replacing/reloading the page (one webview per agent, hidden while another
//! is shown). `canvas_open` only creates a webview the first time; an existing
//! one is shown and repositioned. Reload is an explicit `canvas_navigate`.
//! The frontend drives this through `src/lib/canvas.ts`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::webview::{DownloadEvent, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

use crate::error::{AppError, Result};

/// Prefix of every agent canvas webview label (`agent-canvas-<safe id>`).
pub const CANVAS_LABEL_PREFIX: &str = "agent-canvas-";

/// How long `canvas_open` waits for a new agent's loopback port to accept a
/// TCP connection before telling the user nothing is listening.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);

/// Hosts a canvas webview may navigate to, per webview label. Populated from the
/// URL a canvas is opened with and from each explicit `canvas_navigate` URL (a
/// pasted pairing link may live on the agent's tailnet hostname, e.g. ohmydsh
/// phone-pair `https://<host>/app/pair#<code>`). Loopback hosts are always
/// allowed; agent content cannot navigate to any other external host.
static CANVAS_ALLOWED_HOSTS: OnceLock<Mutex<HashMap<String, Vec<String>>>> = OnceLock::new();

fn allowed_hosts() -> &'static Mutex<HashMap<String, Vec<String>>> {
    CANVAS_ALLOWED_HOSTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_host(label: &str, parsed: &Url) {
    let Some(host) = parsed.host_str() else {
        return;
    };
    if is_loopback_host(host) {
        return;
    }
    let mut guard = allowed_hosts().lock().unwrap_or_else(|e| e.into_inner());
    let hosts = guard.entry(label.to_string()).or_default();
    if !hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        hosts.push(host.to_string());
    }
}

fn forget_hosts(label: &str) {
    let mut guard = allowed_hosts().lock().unwrap_or_else(|e| e.into_inner());
    guard.remove(label);
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        // Skip "\x1b[…m" colour sequences.
        if chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        }
    }
    out
}

fn extract_url_token(text: &str) -> &str {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let start = lower
        .find("https://")
        .or_else(|| lower.find("http://"))
        .or_else(|| lower.find("ohmydsh://"));
    match start {
        Some(index) if index > 0 => trimmed[index..]
            .split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .next()
            .unwrap_or("")
            .trim_end_matches(|c| c == ',' || c == '.' || c == ';'),
        _ => trimmed.split_whitespace().next().unwrap_or(""),
    }
}

fn canvas_label(agent_id: &str) -> String {
    let safe: String = agent_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{CANVAS_LABEL_PREFIX}{safe}")
}

/// Parse and normalise an agent canvas URL.
///
/// Plain HTTP(S) only, never with embedded credentials. Accepts:
/// - loopback base URLs (`http://127.0.0.1:<port>/`; `localhost` is rewritten
///   to `127.0.0.1` because agent sessions are origin-scoped, PLAN.md §3);
/// - tailnet-host URLs (base URLs exported by an agent, or one-time pairing
///   links like ohmydsh phone-pair `https://<tailnet-host>/app/pair#<code>`).
///
/// Accepts what a person types: a missing scheme defaults to `http://`.
pub(crate) fn parse_agent_url(raw: &str) -> Result<Url> {
    // Pull the URL out of pasted terminal text (e.g. a DSH "dsh web: http://…"
    // line) so a full output line can be pasted into the canvas bar.
    let stripped = strip_ansi(raw);
    let trimmed = extract_url_token(&stripped);
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "enter an agent URL, e.g. http://127.0.0.1:43181/".into(),
        ));
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let mut parsed = Url::parse(&with_scheme)
        .map_err(|e| AppError::InvalidInput(format!("invalid agent URL '{raw}': {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::InvalidInput(format!(
                "unsupported URL scheme '{other}': agent URLs must be http(s)"
            )))
        }
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::InvalidInput(
            "agent URL must not embed credentials".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidInput("agent URL has no host".into()))?
        .to_string();
    if host == "localhost" {
        parsed
            .set_host(Some("127.0.0.1"))
            .map_err(|_| AppError::InvalidInput("could not normalise localhost".into()))?;
    } else if is_loopback_host(&host) && parsed.port().is_none() {
        return Err(AppError::InvalidInput(
            "loopback agent URL must include its local port, e.g. http://127.0.0.1:43181/".into(),
        ));
    }
    Ok(parsed)
}

fn check_size(width: f64, height: f64) -> Result<()> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err(AppError::InvalidInput(
            "canvas bounds must be positive".into(),
        ));
    }
    Ok(())
}

fn check_position(x: f64, y: f64) -> Result<()> {
    if !x.is_finite() || !y.is_finite() {
        return Err(AppError::InvalidInput(
            "canvas position must be finite".into(),
        ));
    }
    Ok(())
}

/// Fail fast with a clear message when nothing listens on a new agent's port.
async fn ensure_listening(parsed: &Url) -> Result<()> {
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port_or_known_default().unwrap_or(80);
    let addrs = parsed
        .socket_addrs(|| None)
        .map_err(|e| AppError::Connection(format!("cannot resolve {host}:{port}: {e}")))?;
    if addrs.is_empty() {
        return Err(AppError::Connection(format!(
            "cannot resolve {host}:{port}"
        )));
    }
    let mut last_error = String::from("connection refused");
    for addr in addrs {
        match tokio::time::timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(_stream)) => return Ok(()),
            Ok(Err(e)) => last_error = e.to_string(),
            Err(_) => last_error = String::from("timed out"),
        }
    }
    Err(AppError::Connection(format!(
        "nothing is listening on {host}:{port} ({last_error}) — start the agent or bring its tunnel up first"
    )))
}

/// Ask the user where a canvas download should go. Returns `None` when the
/// save dialog is cancelled (the download is then prevented, not silently
/// dropped into Downloads).
///
/// Called from WebView2's `DownloadStarting` handler on the main thread, so it
/// must not use `tauri-plugin-dialog`'s blocking API (that re-posts to the main
/// thread and waits, which would deadlock). rfd's synchronous dialog runs its
/// own modal loop directly; this is the same native dialog plugin uses.
fn choose_download_path(destination: &std::path::Path) -> Option<std::path::PathBuf> {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("download");
    let mut dialog = rfd::FileDialog::new()
        .set_title("Save downloaded file")
        .set_file_name(file_name);
    if let Some(dir) = destination.parent() {
        if !dir.as_os_str().is_empty() {
            dialog = dialog.set_directory(dir);
        }
    }
    dialog.save_file()
}

/// Hide every other agent canvas webview while `keep` is the one shown. Kept
/// webviews stay loaded (no reload) so switching back is instant.
fn hide_other_canvases(app: &AppHandle, keep: &str) {
    for (label, webview) in app.webviews() {
        if label.starts_with(CANVAS_LABEL_PREFIX) && label != keep {
            if let Err(e) = webview.hide() {
                tracing::warn!(label = %label, error = %e, "canvas: hide failed");
            }
        }
    }
}

/// Open an agent's canvas.
///
/// - First time: validate the URL/port, create the child webview for this
///   agent, load `url` (base URL or a pairing link), show it and hide the
///   other agents' canvases.
/// - Existing tab: show it and update its bounds — **never navigate/reload**
///   on a switch, so the agent keeps its page state.
///
/// Async because `Window::add_child` and the TCP probe wait.
#[tauri::command]
pub async fn canvas_open(
    app: AppHandle,
    agent_id: String,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    check_size(width, height)?;
    check_position(x, y)?;
    let label = canvas_label(&agent_id);

    if let Some(existing) = app.get_webview(&label) {
        existing
            .show()
            .map_err(|e| AppError::Internal(format!("show canvas: {e}")))?;
        existing
            .set_position(LogicalPosition::new(x, y))
            .map_err(|e| AppError::Internal(format!("move canvas webview: {e}")))?;
        existing
            .set_size(LogicalSize::new(width, height))
            .map_err(|e| AppError::Internal(format!("resize canvas webview: {e}")))?;
        hide_other_canvases(&app, &label);
        tracing::info!(label = %label, "canvas: shown (kept loaded)");
        return Ok(());
    }

    // Only probe loopback agents from this machine; a tailnet host may be
    // routed/resolved by Tailscale and is left to WebView2.
    let parsed = parse_agent_url(&url)?;
    if parsed.host_str().is_some_and(is_loopback_host) {
        ensure_listening(&parsed).await?;
    }
    remember_host(&label, &parsed);

    let window = app
        .get_window("main")
        .ok_or_else(|| AppError::NotFound("main window".into()))?;

    hide_other_canvases(&app, &label);
    let nav_label = label.clone();
    window
        .add_child(
            WebviewBuilder::new(label.clone(), WebviewUrl::External(parsed.clone()))
                .on_page_load(|webview, payload| {
                    let phase = match payload.event() {
                        PageLoadEvent::Started => "started",
                        PageLoadEvent::Finished => "finished",
                    };
                    tracing::info!(
                        label = webview.label(),
                        url = %payload.url(),
                        phase,
                        "canvas: page load"
                    );
                })
                .on_navigation(move |target| {
                    // Allow loopback and the agent's own host(s) (its saved
                    // base and any pairing-link host it was explicitly
                    // navigated to); agent content cannot navigate to any
                    // other external host.
                    let host_allowed = target.host_str().is_some_and(|h| {
                        if is_loopback_host(h) {
                            return true;
                        }
                        allowed_hosts()
                            .lock()
                            .map(|map| {
                                map.get(&nav_label).is_some_and(|hosts| {
                                    hosts.iter().any(|a| a.eq_ignore_ascii_case(h))
                                })
                            })
                            .unwrap_or(false)
                    });
                    let allowed = matches!(target.scheme(), "http" | "https") && host_allowed;
                    if !allowed {
                        tracing::warn!(
                            label = %nav_label,
                            url = %target,
                            "canvas: blocked external navigation"
                        );
                    }
                    allowed
                })
                .on_download(|_webview, event| match event {
                    DownloadEvent::Requested { destination, .. } => {
                        let suggested = destination.clone();
                        match choose_download_path(&suggested) {
                            Some(path) => {
                                tracing::info!(file = %path.display(), "canvas: download destination chosen");
                                *destination = path;
                                true
                            }
                            None => {
                                tracing::info!("canvas: download cancelled");
                                false
                            }
                        }
                    }
                    DownloadEvent::Finished { path, success, .. } => {
                        tracing::info!(
                            path = ?path,
                            success,
                            "canvas: download finished"
                        );
                        true
                    }
                    _ => true,
                }),
            LogicalPosition::new(x, y),
            LogicalSize::new(width, height),
        )
        .map_err(|e| AppError::Internal(format!("create canvas webview: {e}")))?;

    tracing::info!(
        label = %label,
        url = %parsed,
        x,
        y,
        width,
        height,
        "canvas: opened"
    );
    Ok(())
}

/// Move/resize an agent's canvas webview (called on layout changes; no reload).
#[tauri::command]
pub fn canvas_set_bounds(
    app: AppHandle,
    agent_id: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    check_size(width, height)?;
    check_position(x, y)?;
    let Some(webview) = app.get_webview(&canvas_label(&agent_id)) else {
        return Ok(());
    };
    webview
        .set_position(LogicalPosition::new(x, y))
        .map_err(|e| AppError::Internal(format!("move canvas webview: {e}")))?;
    webview
        .set_size(LogicalSize::new(width, height))
        .map_err(|e| AppError::Internal(format!("resize canvas webview: {e}")))?;
    Ok(())
}

/// Explicitly load a URL in an agent's canvas (Reload / pasted pairing link).
#[tauri::command]
pub fn canvas_navigate(app: AppHandle, agent_id: String, url: String) -> Result<()> {
    let label = canvas_label(&agent_id);
    let parsed = parse_agent_url(&url)?;
    let webview = app
        .get_webview(&label)
        .ok_or_else(|| AppError::NotFound("canvas is not open".into()))?;
    // A pairing link may live on a tailnet host, not just loopback: allow this
    // webview to navigate to that host for this explicit load.
    remember_host(&label, &parsed);
    webview
        .navigate(parsed)
        .map_err(|e| AppError::Internal(format!("navigate canvas: {e}")))?;
    Ok(())
}

/// Destroy one agent's canvas webview (agent deleted / explicit close).
#[tauri::command]
pub fn canvas_close(app: AppHandle, agent_id: String) -> Result<()> {
    let label = canvas_label(&agent_id);
    forget_hosts(&label);
    if let Some(webview) = app.get_webview(&label) {
        webview
            .close()
            .map_err(|e| AppError::Internal(format!("close canvas webview: {e}")))?;
    }
    Ok(())
}

/// Hide every agent canvas webview (back to the cards / portal pane). The
/// webviews stay loaded so switching back is instant; nothing is reloaded.
#[tauri::command]
pub fn canvas_hide_all(app: AppHandle) -> Result<()> {
    for (label, webview) in app.webviews() {
        if label.starts_with(CANVAS_LABEL_PREFIX) {
            if let Err(e) = webview.hide() {
                tracing::warn!(label = %label, error = %e, "canvas: hide failed");
            }
        }
    }
    Ok(())
}

/// Destroy every agent canvas webview (view teardown / app exit).
#[tauri::command]
pub fn canvas_close_all(app: AppHandle) -> Result<()> {
    let labels: Vec<String> = app
        .webviews()
        .into_keys()
        .filter(|label| label.starts_with(CANVAS_LABEL_PREFIX))
        .collect();
    for label in labels {
        forget_hosts(&label);
        if let Some(webview) = app.get_webview(&label) {
            if let Err(e) = webview.close() {
                tracing::warn!(label = %label, error = %e, "canvas: close failed");
            }
        }
    }
    Ok(())
}
