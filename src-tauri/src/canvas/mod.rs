//! Desktop canvas host (SPIKE): a native child webview overlaid on the main
//! window for a single agent. Agent web UIs are separate origins with their own
//! cookie-bound auth, so they must never be iframed into the portal page; a
//! child webview loads the agent URL directly with the app's persistent WebView
//! profile.
//!
//! This is deliberately a thin spike: one canvas, loopback-only URLs, hardcoded
//! label. The MVP replaces it with the agent-aware canvas host (per-agent
//! webviews, agent config validation, lifecycle tied to the Agents view /
//! Android WebView later). The frontend drives it through `src/lib/canvas.ts`.

use std::time::Duration;

use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

use crate::error::{AppError, Result};

/// Label of the (single, spike) child webview.
pub const CANVAS_LABEL: &str = "agent-canvas";

/// How long `canvas_open` waits for the agent's port to accept a TCP
/// connection before telling the user nothing is listening.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);

/// Parse and normalise a canvas URL. The spike only allows plain HTTP(S) to
/// loopback hosts — the same constraint the configured-agent MVP will enforce
/// against `agent.url` (and later the pasted sign-in link's origin).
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

/// Fail fast with a clear message when nothing listens on the agent's port, so
/// "Open in canvas" never looks like it did nothing (a dead WebView2 page) and
/// reports the tunnel/agent problem instead.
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

fn check_size(width: f64, height: f64) -> Result<()> {
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return Err(AppError::InvalidInput(
            "canvas bounds must be positive".into(),
        ));
    }
    Ok(())
}

/// Open (or replace) the spike canvas at a position/size relative to the main
/// window's client area (logical pixels, same space as the Svelte viewport).
///
/// Async on purpose: `Window::add_child` builds the webview on the main thread
/// and waits for it, and this command also awaits the loopback TCP probe.
#[tauri::command]
pub async fn canvas_open(
    app: AppHandle,
    url: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    let parsed = parse_loopback_url(&url)?;
    check_size(width, height)?;
    if !x.is_finite() || !y.is_finite() {
        return Err(AppError::InvalidInput("canvas position must be finite".into()));
    }
    ensure_listening(&parsed).await?;

    // Replace any existing child webview (one canvas in the spike).
    if let Some(existing) = app.get_webview(CANVAS_LABEL) {
        existing
            .close()
            .map_err(|e| AppError::Internal(format!("close previous canvas: {e}")))?;
    }

    let window = app
        .get_window("main")
        .ok_or_else(|| AppError::NotFound("main window".into()))?;

    let webview = window
        .add_child(
            WebviewBuilder::new(CANVAS_LABEL, WebviewUrl::External(parsed.clone()))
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
                    // configured origin (external links are ignored in the spike).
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
        label = webview.label(),
        url = %parsed,
        x,
        y,
        width,
        height,
        "canvas: opened"
    );
    Ok(())
}

/// Move/resize the canvas webview (called on layout changes).
#[tauri::command]
pub fn canvas_set_bounds(
    app: AppHandle,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    check_size(width, height)?;
    if !x.is_finite() || !y.is_finite() {
        return Err(AppError::InvalidInput("canvas position must be finite".into()));
    }
    let Some(webview) = app.get_webview(CANVAS_LABEL) else {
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

/// Navigate the canvas (also used for reload / loading a pasted sign-in URL).
#[tauri::command]
pub fn canvas_navigate(app: AppHandle, url: String) -> Result<()> {
    let parsed = parse_loopback_url(&url)?;
    let webview = app
        .get_webview(CANVAS_LABEL)
        .ok_or_else(|| AppError::NotFound("canvas is not open".into()))?;
    webview
        .navigate(parsed)
        .map_err(|e| AppError::Internal(format!("navigate canvas: {e}")))?;
    Ok(())
}

/// Destroy the canvas webview.
#[tauri::command]
pub fn canvas_close(app: AppHandle) -> Result<()> {
    if let Some(webview) = app.get_webview(CANVAS_LABEL) {
        webview
            .close()
            .map_err(|e| AppError::Internal(format!("close canvas webview: {e}")))?;
    }
    Ok(())
}
