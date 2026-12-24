//! Mobile self-update stub.
//!
//! The desktop products ship via Tauri's minisign-signed updater bundles. On
//! Android the app is installed and updated by the OS/Play/APK installer, so
//! `tauri-plugin-updater` is not registered and the shared IPC surface
//! (`app_hydrate`, `check_update`/`install_update`/`skip_update`) reports "no
//! update available" without leaving the command surface platform-specific.

use std::sync::Arc;

use tauri::AppHandle;

use crate::error::AppError;
use crate::state::models::UpdateStatus;
use crate::state::AppState;

/// Placeholder runtime state managed alongside `AppState` so the shared
/// `app_hydrate` command keeps one signature on every platform.
#[derive(Default)]
pub struct UpdaterState {
    latest_status: std::sync::Mutex<UpdateStatus>,
}

impl UpdaterState {
    pub fn new() -> Self {
        Self::default()
    }

    /// No mobile update is ever offered.
    pub fn latest_status(&self) -> UpdateStatus {
        self.latest_status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckTrigger {
    Startup,
    UserRequested,
}

/// Android uses the OS installer; there is no in-app update feed to query.
pub async fn run_check(
    _app: &AppHandle,
    _app_state: &AppState,
    _updater_state: &UpdaterState,
    _trigger: CheckTrigger,
) -> Result<UpdateStatus, AppError> {
    Ok(UpdateStatus::default())
}

/// Not supported on Android.
pub async fn run_install(_app: &AppHandle, _updater_state: &UpdaterState) -> Result<(), AppError> {
    Err(AppError::Updater(
        "in-app updates are not supported on Android; install the APK".into(),
    ))
}

/// Nothing to skip when no update feed exists.
pub fn apply_skip(_app: &AppHandle, _updater_state: &UpdaterState, _version: &str) -> UpdateStatus {
    UpdateStatus::default()
}

/// Boot auto-check is a no-op on Android.
pub async fn auto_check_on_startup(
    _app: AppHandle,
    _app_state: Arc<AppState>,
    _updater_state: Arc<UpdaterState>,
) {
}
