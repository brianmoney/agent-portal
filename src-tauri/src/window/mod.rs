//! Window lifecycle: hide-on-close intercept, `show_window`/`hide_window`,
//! single-instance re-show, and graceful quit (spec 03 §§11,14).
//!
//! The app lives in the tray: closing the window HIDES it (the process keeps
//! running); only `quit_app` actually exits, after tearing down every tunnel.
//!
//! Activation model: the macOS dock/activation policy is a function of BOTH
//! window visibility AND the `showInDock` setting —
//! `Regular` iff `window_visible || show_in_dock`, else `Accessory` (see
//! [`crate::platform::dock`]). It is applied on boot, on settings-change, and
//! HERE on show/hide with the current visibility.
//!
//! - `show_window` sets `Regular` (the window is now visible) BEFORE showing, so
//!   the app owns the menu bar + appears in Cmd+Tab + has a dock icon — a
//!   normal-app feel. `activateIgnoringOtherApps` then fronts it as the active
//!   app. We never flip to `Accessory` here.
//! - `hide_window` recomputes for the hidden state: `Regular` if `showInDock`
//!   (dock persists), else `Accessory` (tray-only).
//!
//! The old vanish bug (`Regular → Accessory` while a window is open ordered it
//! out) cannot recur: we only transition to `Accessory` when the window is
//! HIDDEN. `showInDock` still drives the Windows/Linux taskbar entry.

use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, WindowEvent};

pub mod geometry;

use crate::events;
use crate::state::AppState;

/// The main window label (matches `tauri.conf.json`).
pub const MAIN_WINDOW: &str = "main";

/// A native Windows message box + immediate exit for an unrecoverable startup
/// failure (the window/webview could not be created). Without exiting, the
/// process would keep running without a UI and keep the WebView2 profile
/// locked, so every later launch would fail the same way.
#[cfg(target_os = "windows")]
fn startup_failure(message: &str) -> ! {
    // Leave the full diagnostic on disk too, so it can be read after the
    // message box is dismissed (the process exits right after OK).
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let path = std::path::PathBuf::from(local)
            .join("com.brianmoney.agentportal")
            .join("startup-error.log");
        let _ = std::fs::write(path, message);
    }
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }
    let text: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let caption: Vec<u16> = std::ffi::OsStr::new("Agent Portal")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        // MB_OK (0) | MB_ICONERROR (0x10) | MB_SETFOREGROUND (0x10000)
        MessageBoxW(0, text.as_ptr(), caption.as_ptr(), 0x10 | 0x10000);
    }
    std::process::exit(1);
}

/// Show + focus the main window, apply dock visibility per `showInDock`, and
/// notify the frontend so it rehydrates (AGENTS §5 "app_hydrate on show/boot").
///
/// This is the single show path for every trigger (tray "Settings", the
/// `show_window` IPC command, single-instance re-launch), so emitting
/// `WINDOW_FOCUS` here guarantees the frontend re-hydrates on every show — the
/// webview may have been torn down while hidden.
pub fn show_window(app: &AppHandle) {
    tracing::info!("showing main window");
    // Policy FIRST (window is about to be visible): `Regular` so the app owns
    // the macOS menu bar, appears in Cmd+Tab, and gets a dock icon — the
    // normal-app feel. `window_visible = true` makes `apply_dock_policy` compute
    // `Regular` regardless of `showInDock` (see `platform::dock` matrix). This
    // is a transition TO `Regular` (never TO `Accessory` while visible), so the
    // vanish bug cannot occur. On Windows/Linux this reflects the taskbar entry.
    let show_in_dock = state_show_in_dock(app);
    crate::platform::dock::apply_dock_policy(app, true, show_in_dock);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        #[cfg(target_os = "windows")]
        let hwnd = match window.hwnd() {
            Ok(h) => h.0 as isize,
            Err(e) => {
                tracing::error!(
                    error = %e,
                    "main window native handle unavailable; WebView2 failed to create the window"
                );
                let detail = crate::logging::ensure_log_buffer()
                    .snapshot()
                    .into_iter()
                    .find(|entry| {
                        entry.level == crate::state::models::LogLevel::Error
                            && entry.message.contains("failed to create webview")
                    })
                    .map(|entry| entry.message);
                let detail = detail
                    .map(|text| format!("\n\nWebView2 detail:\n{text}"))
                    .unwrap_or_default();
                let message = format!(
                    "Agent Portal could not open its window because WebView2 could not use its profile.\
                     {detail}\n\n\
                     The built executable may be running at Low integrity (a Low mandatory label on \
                     the workspace/build folder); a Low-integrity process cannot use the WebView2 \
                     profile. Fix it in Windows PowerShell from the repo root:\n\n    \
                     icacls .\\src-tauri\\target\\debug\\agent-portal.exe /setintegritylevel Medium\n    \
                     icacls . /setintegritylevel \"(OI)(CI)Medium\"\n\n\
                     Then relaunch. If the label is already Medium, check for a stale \
                     agent-portal.exe / msedgewebview2.exe using the Agent Portal profile, or a \
                     corrupt profile: rename %LOCALAPPDATA%\\com.brianmoney.agentportal\\EBWebView \
                     to EBWebView.backup and launch again (sign-ins will be needed).\n\n\
                     For a dev run, launch from a non-elevated PowerShell."
                );
                // Leave the diagnostic in the app config dir so it can be read
                // if the message box cannot be copied.
                if let Ok(dir) = app.path().app_config_dir() {
                    let _ = std::fs::write(dir.join("startup-error.log"), &message);
                }
                startup_failure(&message);
            }
        };
        #[cfg(not(target_os = "windows"))]
        let hwnd = 0isize;
        let visible_before = window.is_visible().unwrap_or(false);
        let show_result = window.show();
        let focus_result = window.set_focus();
        let visible_after = window.is_visible().unwrap_or(false);
        tracing::info!(
            label = window.label(),
            hwnd,
            visible_before,
            visible_after,
            show_ok = show_result.is_ok(),
            focus_ok = focus_result.is_ok(),
            "main window show attempted"
        );
        if let Err(e) = show_result {
            tracing::error!(error = %e, "failed to show main window");
        }
        if let Err(e) = focus_result {
            tracing::error!(error = %e, "failed to focus main window");
        }
        // Agent Portal: the launcher window is the primary UI, so keep it in
        // the taskbar on Windows/Linux even though upstream defaults to a
        // tray-only app (`showInDock: false`) that hides the taskbar entry.
        #[cfg(all(desktop, not(target_os = "macos")))]
        if let Err(e) = window.set_skip_taskbar(false) {
            tracing::error!(error = %e, "failed to show main window in taskbar");
        }
    } else {
        tracing::warn!("main window not found; cannot show");
    }
    // macOS: make Tunnel Pilot the frontmost app so it actually OWNS the menu bar
    // now (a `Regular` app that is merely shown may still sit behind the previous
    // frontmost app, e.g. iTerm, leaving its menus up). `activateIgnoringOtherApps`
    // fronts the app+window as an ACTIVATION (not a policy transition). AppKit
    // must run on the main thread.
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(|| {
            crate::platform::macos::activate_ignoring_other_apps();
        });
    }
    // Tell the frontend to rehydrate now that the window is visible again.
    let _ = app.emit(events::WINDOW_FOCUS, ());
}

/// Read `showInDock` from [`AppState`], defaulting to `false` if unavailable.
fn state_show_in_dock(app: &AppHandle) -> bool {
    app.try_state::<Arc<AppState>>()
        .map(|s| s.settings_snapshot().show_in_dock)
        .unwrap_or(false)
}

/// Hide the main window to the tray (spec 03 §14).
///
/// After hiding, recompute the macOS activation policy for the window-HIDDEN
/// state: `Regular` if `showInDock` is on (dock icon persists, still in Cmd+Tab)
/// else `Accessory` (tray-only, no dock, not in Cmd+Tab). This is the ONLY place
/// we may transition to `Accessory`, and it runs only once the window is already
/// hidden — so the old visible-window vanish bug cannot occur. On Windows/Linux
/// this drops the taskbar entry.
pub fn hide_window(app: &AppHandle) {
    tracing::info!("hiding main window to tray");
    // Persist geometry now (hide is a strong "user is done positioning"
    // signal; the debounce may not have fired yet). Capture MUST read the
    // window before it hides — a hidden window still reports position/size on
    // Windows, but reading first is the safe order on every platform.
    geometry::capture_and_persist(app);
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.hide();
    }
    let show_in_dock = state_show_in_dock(app);
    crate::platform::dock::apply_dock_policy(app, false, show_in_dock);
}

/// Single-instance re-show: a second launch focuses the existing window (spec
/// 03 §11). `show_window` already emits `WINDOW_FOCUS`, so the frontend refresh
/// is covered without a second emit here.
pub fn focus_from_second_instance(app: &AppHandle) {
    show_window(app);
}

/// Install the hide-on-close intercept on the main window (spec 03 §14): the OS
/// close button hides the window and keeps the app alive in the tray.
pub fn install_close_handler(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        tracing::warn!("main window not found; hide-on-close not installed");
        return;
    };
    let handle = app.clone();
    window.on_window_event(move |event| {
        match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Intercept: hide instead of closing so the tray app persists.
                api.prevent_close();
                hide_window(&handle);
            }
            // Geometry persistence: debounce move/resize bursts into one
            // config write (see `window::geometry`).
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                geometry::schedule_capture(&handle);
            }
            _ => {}
        }
    });
}

/// Quit the app for real (tray "Quit" / palette): tear down every live tunnel
/// so no port stays bound, then exit (spec 03 §14 acceptance). The teardown runs
/// on the async runtime; the process exits once it completes.
///
/// The CLI control socket is unlinked first (best effort) so the next launch
/// binds a clean path instead of probing a dead one (spec 03 §20).
pub fn quit_app(app: &AppHandle) {
    // Final geometry capture before teardown (the async persist below races
    // the exit, but the ordered writer drains queued messages first).
    geometry::capture_and_persist(app);
    remove_control_socket(app);
    let handle = app.clone();
    let state = match app.try_state::<Arc<AppState>>() {
        Some(s) => s.inner().clone(),
        None => {
            // No state managed — nothing to clean up; exit immediately.
            app.exit(0);
            return;
        }
    };
    tauri::async_runtime::spawn(async move {
        for id in state.registry.all_ids() {
            // Treat quit as user-initiated (silent); ignore per-tunnel errors —
            // we exit regardless.
            let _ = crate::ssh::engine::disconnect_forward(&state, &id, true).await;
        }
        tracing::info!("all tunnels torn down; exiting");
        handle.exit(0);
    });
}

/// Best-effort unlink of the CLI control socket on quit (spec 03 §20). A
/// missing socket, an unresolvable config dir, or a non-unix build are all
/// no-ops — quitting must never be blocked by socket cleanup.
fn remove_control_socket(app: &AppHandle) {
    #[cfg(unix)]
    {
        let Ok(config_dir) = app.path().app_config_dir() else {
            return;
        };
        crate::cli::server::remove_socket(&crate::cli::resolved_socket_path(&config_dir));
    }
    #[cfg(not(unix))]
    {
        let _ = app;
    }
}
