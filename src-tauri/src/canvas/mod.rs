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

use std::time::Duration;

use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

use crate::error::{AppError, Result};

/// Prefix of every agent canvas webview label (`agent-canvas-<safe id>`).
pub const CANVAS_LABEL_PREFIX: &str = "agent-canvas-";

/// How long `canvas_open` waits for a new agent's port to accept a TCP
/// connection before telling the user nothing is listening.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);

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

/// Parse and normalise a canvas URL. Only plain HTTP(S) to loopback hosts is
/// allowed — the same constraint the configured-agent MVP enforces against
/// `agent.url` and the pasted sign-in link's origin.
///
/// Accepts what a person types: a missing scheme defaults to `http://`, and
/// `localhost` is rewritten to `127.0.0.1` because agent sessions are
/// origin-scoped (a `localhost` session is a different origin from
/// `127.0.0.1`, PLAN.md §3).
pub(crate) fn parse_loopback_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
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
    match host.as_str() {
        "localhost" => {
            parsed
                .set_host(Some("127.0.0.1"))
                .map_err(|_| AppError::InvalidInput("could not normalise localhost".into()))?;
        }
        "127.0.0.1" | "::1" | "[::1]" => {}
        _ => {
            return Err(AppError::InvalidInput(format!(
                "agent URL host '{host}' is not loopback; agents are reached at 127.0.0.1 through a tunnel"
            )))
        }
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

    let parsed = parse_loopback_url(&url)?;
    ensure_listening(&parsed).await?;

    let window = app
        .get_window("main")
        .ok_or_else(|| AppError::NotFound("main window".into()))?;

    hide_other_canvases(&app, &label);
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
                .on_navigation(|target| {
                    // Stay on loopback so agent content cannot leave the
                    // configured origin (external links are ignored).
                    let allowed = matches!(target.scheme(), "http" | "https")
                        && target
                            .host_str()
                            .is_some_and(|h| matches!(h, "127.0.0.1" | "localhost" | "::1" | "[::1]"));
                    if !allowed {
                        tracing::warn!(url = %target, "canvas: blocked non-loopback navigation");
                    }
                    allowed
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
    let parsed = parse_loopback_url(&url)?;
    let webview = app
        .get_webview(&canvas_label(&agent_id))
        .ok_or_else(|| AppError::NotFound("canvas is not open".into()))?;
    webview
        .navigate(parsed)
        .map_err(|e| AppError::Internal(format!("navigate canvas: {e}")))?;
    Ok(())
}

/// Destroy one agent's canvas webview (agent deleted / explicit close).
#[tauri::command]
pub fn canvas_close(app: AppHandle, agent_id: String) -> Result<()> {
    if let Some(webview) = app.get_webview(&canvas_label(&agent_id)) {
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
        if let Some(webview) = app.get_webview(&label) {
            if let Err(e) = webview.close() {
                tracing::warn!(label = %label, error = %e, "canvas: close failed");
            }
        }
    }
    Ok(())
}
