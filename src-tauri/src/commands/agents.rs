//! Agent launcher commands (PLAN.md §4, M1): list/create/update/delete and
//! `prepare_agent` (bring its tunnel up, wait, probe). Thin Tauri wrappers over
//! the Tauri-free service functions in [`crate::ops::agents`].

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::error::AppError;
use crate::ops::agents as ops;
use crate::state::models::{AgentActivityView, AgentConfig, AgentInput, AgentLaunch};
use crate::state::AppState;

/// `list_agents` — all saved agent launcher entries.
#[tauri::command]
pub fn list_agents(state: State<'_, Arc<AppState>>) -> Vec<AgentConfig> {
    state.agents_snapshot()
}

/// `create_agent` — validate, append with a fresh id, persist.
#[tauri::command]
pub async fn create_agent(
    state: State<'_, Arc<AppState>>,
    input: AgentInput,
) -> Result<AgentConfig, AppError> {
    ops::create(state.inner(), input).await
}

/// `update_agent` — validate, replace preserving the id, persist.
#[tauri::command]
pub async fn update_agent(
    state: State<'_, Arc<AppState>>,
    id: String,
    input: AgentInput,
) -> Result<AgentConfig, AppError> {
    ops::update(state.inner(), id, input).await
}

/// `delete_agent` — remove the launcher entry and persist.
#[tauri::command]
pub async fn delete_agent(state: State<'_, Arc<AppState>>, id: String) -> Result<(), AppError> {
    ops::delete(state.inner(), &id).await
}

/// `assign_agent_group` — move an agent into a folder (or `None` = ungrouped)
/// and move it last within that folder. `Some("")` means Ungrouped.
#[tauri::command]
pub async fn assign_agent_group(
    state: State<'_, Arc<AppState>>,
    agent_id: String,
    group_id: Option<String>,
) -> Result<(), AppError> {
    ops::assign_group(state.inner(), agent_id, group_id).await
}

/// `reorder_agents` — drag-drop agent order. Omitted ids keep their relative
/// order at the end; unknown ids are ignored.
#[tauri::command]
pub async fn reorder_agents(
    state: State<'_, Arc<AppState>>,
    ordered_ids: Vec<String>,
) -> Result<(), AppError> {
    ops::reorder(state.inner(), &ordered_ids).await
}

/// `prepare_agent` — connect its forward (if any), wait for the tunnel, then
/// probe the agent's health path. Returns a stage-specific result.
#[tauri::command]
pub async fn prepare_agent(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<AgentLaunch, AppError> {
    ops::prepare(state.inner(), &id).await
}

/// `open_agent_url` — open an http(s) agent URL (loopback or tailnet host, or
/// a pasted pairing link) in the OS default browser. Same validation as the
/// canvas: never opens a non-http(s) or credential-bearing URL.
///
/// `async` on purpose: on Android the opener dispatch blocks on a callback
/// delivered via the main thread, so it must run off the IPC thread under a
/// timeout (`open_url_with_app_async`) — a sync command here deadlocked the
/// launch on device (spinner forever, browser never opened).
#[tauri::command]
pub async fn open_agent_url(app: AppHandle, url: String) -> Result<(), AppError> {
    let parsed = crate::canvas::parse_agent_url(&url)?;
    crate::platform::browser::open_url_with_app_async(&app, parsed.as_str()).await
}

/// `get_agent_activity` — passive per-agent activity for the sidebar dots.
/// Never connects tunnels; connected/direct agents are probed with a short
/// timeout. Use every few seconds; cheap and read-only.
#[tauri::command]
pub async fn get_agent_activity(
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<AgentActivityView>, AppError> {
    Ok(ops::activity(state.inner()).await)
}
