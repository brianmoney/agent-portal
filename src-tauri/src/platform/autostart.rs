//! Launch-at-login via `tauri-plugin-autostart`; reconcile with `launchAtLogin`
//! on every boot; autostarted launches open hidden (spec 03 §12, 06 F18).
//!
//! The plugin is registered in `lib.rs` (as a `LaunchAgent` on macOS). On boot
//! we read `settings.launch_at_login` and drive the OS registration to match, so
//! any drift (user toggled it in System Settings, or a stale registration) is
//! corrected. `update_settings` (M4) calls [`reconcile`] again on change.

use tauri::AppHandle;
#[cfg(desktop)]
use tauri_plugin_autostart::ManagerExt;

/// Reconcile the OS autostart registration with the desired `launch_at_login`
/// state. Idempotent: only enables/disables when the current state differs.
pub fn reconcile(app: &AppHandle, launch_at_login: bool) {
    // Mobile platforms own app startup (the OS lifecycle owns the activity);
    // there is no desktop login item to reconcile.
    #[cfg(mobile)]
    {
        let _ = (app, launch_at_login);
    }
    #[cfg(desktop)]
    reconcile_desktop(app, launch_at_login);
}

#[cfg(desktop)]
fn reconcile_desktop(app: &AppHandle, launch_at_login: bool) {
    // Never register a DEVELOPMENT build (`target\debug\agent-portal.exe`) at
    // login. A dev binary started hidden at login can stay resident without a
    // window (or fail WebView2 before the desktop is ready) and hold the app's
    // WebView2 profile, which then makes the next `pnpm tauri dev` fail with
    // "The requested resource is in use". Only release builds manage the OS
    // launch-at-login registration.
    if cfg!(debug_assertions) {
        if launch_at_login {
            tracing::info!(
                "launch-at-login is not registered for a development build; use a release build for autostart"
            );
        }
        return;
    }

    let manager = app.autolaunch();
    let currently_enabled = match manager.is_enabled() {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(error = %e, "failed to query autostart state; skipping reconcile");
            return;
        }
    };

    if launch_at_login && !currently_enabled {
        if let Err(e) = manager.enable() {
            tracing::error!(error = %e, "failed to enable autostart");
        } else {
            tracing::info!("autostart enabled to match setting");
        }
    } else if !launch_at_login && currently_enabled {
        if let Err(e) = manager.disable() {
            tracing::error!(error = %e, "failed to disable autostart");
        } else {
            tracing::info!("autostart disabled to match setting");
        }
    }
}
