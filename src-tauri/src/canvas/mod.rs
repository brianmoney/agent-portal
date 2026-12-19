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

use tauri::webview::{PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, Url, WebviewUrl};

use crate::error::{AppError, Result};

/// Label of the (single, spike) child webview.
pub const CANVAS_LABEL: &str = "agent-canvas";

/// Parse and validate a canvas URL. The spike only allows plain HTTP(S) to
/// loopback hosts — the same constraint the configured-agent MVP will enforce
/// against `agent.url` (and later the pasted sign-in link's origin).
fn parse_loopback_url(raw: &str) -> Result<Url> {
    let parsed = Url::parse(raw.trim())
        .map_err(|e| AppError::InvalidInput(format!("invalid agent URL: {e}")))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(AppError::InvalidInput(format!(
                "unsupported URL scheme '{other}': agent URLs must be http(s)"
            )))
        }
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidInput("agent URL has no host".into()))?;
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]");
    if !loopback {
        return Err(AppError::InvalidInput(format!(
            "agent URL host '{host}' is not a loopback address; forwards expose agents on 127.0.0.1"
        )));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(AppError::InvalidInput(
            "agent URL must not embed credentials".into(),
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

/// Open (or replace) the spike canvas at a position/size relative to the main
/// window's client area (logical pixels, same space as the Svelte viewport).
#[tauri::command]
pub fn canvas_open(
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
