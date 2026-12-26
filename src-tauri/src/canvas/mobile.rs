//! Android canvas host stub.
//!
//! The desktop canvas is a Tauri child webview (WebView2 on Windows). Tauri's
//! Android Webview does not expose child-webview positioning/destruction, and
//! the documented Android path is the system WebView/Intent host (PLAN.md §9).
//! Until that host lands, these commands keep the shared IPC surface present
//! and open an agent in the system browser instead.

use std::sync::Arc;

use tauri::AppHandle;

use crate::error::Result;
use crate::state::AppState;

pub(crate) use crate::agent_url::parse_agent_url;

/// The activity watcher is desktop-only (no child canvas webview here).
pub fn activity_plugin() -> tauri::plugin::TauriPlugin<tauri::Wry, ()> {
    tauri::plugin::Builder::new("agent-activity").build()
}

/// Desktop pre-warm has no Android equivalent.
#[tauri::command]
pub async fn canvas_prewarm(
    _app: AppHandle,
    _state: tauri::State<'_, Arc<AppState>>,
    _agent_id: String,
    _url: String,
) -> Result<()> {
    Ok(())
}

/// Open the agent URL in the system browser on Android. The in-app child
/// webview canvas is desktop-only; the frontend routes agent opens to the
/// browser on Android, and this command does the same if called directly.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn canvas_open(
    app: AppHandle,
    _state: tauri::State<'_, Arc<AppState>>,
    _agent_id: String,
    url: String,
    _x: f64,
    _y: f64,
    _width: f64,
    _height: f64,
) -> Result<()> {
    let parsed = parse_agent_url(&url)?;
    crate::platform::browser::open_url_with_app_async(&app, parsed.as_str()).await
}

#[tauri::command]
pub fn canvas_set_bounds(
    _app: AppHandle,
    _agent_id: String,
    _x: f64,
    _y: f64,
    _width: f64,
    _height: f64,
) -> Result<()> {
    Ok(())
}

#[tauri::command]
pub async fn canvas_navigate(app: AppHandle, _agent_id: String, url: String) -> Result<()> {
    let parsed = parse_agent_url(&url)?;
    crate::platform::browser::open_url_with_app_async(&app, parsed.as_str()).await
}

#[tauri::command]
pub fn canvas_close(
    _app: AppHandle,
    state: tauri::State<'_, Arc<AppState>>,
    agent_id: String,
) -> Result<()> {
    state.clear_canvas_activity(&agent_id);
    Ok(())
}

#[tauri::command]
pub fn canvas_hide_all(_app: AppHandle) -> Result<()> {
    Ok(())
}

#[tauri::command]
pub fn canvas_close_all(_app: AppHandle, state: tauri::State<'_, Arc<AppState>>) -> Result<()> {
    for agent in state.agents_snapshot() {
        state.clear_canvas_activity(&agent.id);
    }
    Ok(())
}
