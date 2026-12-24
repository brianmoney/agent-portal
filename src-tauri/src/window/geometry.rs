//! Main-window geometry persistence (fork extension).
//!
//! Saves the window's logical position/size on every move/resize burst
//! (debounced, through the ordered persistence writer), on hide, and on quit,
//! so the next boot restores the window where the user left it. Restore is
//! deliberately forgiving: a missing/insane/too-small/outside-all-monitors
//! geometry falls back to the `tauri.conf.json` default placement instead of
//! stranding the window off-screen (the classic monitor-unplug bug).
//!
//! Maximized/fullscreen windows are skipped: their `outer_position`/`inner_size`
//! report the full-monitor rect, which would persist as a giant floating
//! window. The last non-maximized geometry stays in the store.

use tauri::Manager as _;
use tauri::{AppHandle, PhysicalPosition, PhysicalSize, WebviewWindow};

use crate::state::models::WindowGeometry;

use super::MAIN_WINDOW;

/// Minimum window size from `tauri.conf.json` (used when validating/clamping a
/// restored size).
pub const MIN_WIDTH: f64 = 560.0;
pub const MIN_HEIGHT: f64 = 480.0;

/// Largest plausible distance (physical px) a window corner may sit from a
/// monitor origin and still be considered "on" it. Generous on purpose: the
/// point is to catch stale coordinates from a removed monitor, not to police
/// legitimate multi-monitor layouts.
const MAX_OFFSCREEN_PHYSICAL: i32 = 64;

/// Read the window's current geometry in logical pixels, or `None` when it
/// cannot be obtained (window gone) or is maximized/fullscreen (see module
/// docs). Failures are silent — capture is best-effort by design.
fn read_geometry(window: &WebviewWindow) -> Option<WindowGeometry> {
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return None;
    }
    let pos = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    let scale = window.scale_factor().ok()?.max(f64::from(f32::EPSILON));
    Some(WindowGeometry {
        x: pos.x as f64 / scale,
        y: pos.y as f64 / scale,
        width: size.width as f64 / scale,
        height: size.height as f64 / scale,
    })
}

/// Persist the window's current geometry (if any) through the ordered writer.
/// Called on hide/quit so the last geometry always lands even if no debounced
/// save fired. A maximized window keeps its last non-maximized geometry.
pub(crate) fn capture_and_persist(app: &AppHandle) {
    let Some(state) = app.try_state::<std::sync::Arc<crate::state::AppState>>() else {
        return;
    };
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let Some(geometry) = read_geometry(&window) else {
        return;
    };
    if !geometry.is_sane() {
        tracing::warn!(
            x = geometry.x,
            y = geometry.y,
            width = geometry.width,
            height = geometry.height,
            "window: ignoring insane captured geometry"
        );
        return;
    }
    let state = state.inner().clone();
    state.set_window_geometry(Some(geometry));
    tauri::async_runtime::spawn(async move {
        if let Err(e) = state.persist_window_geometry().await {
            tracing::warn!(error = %e, "window: failed to persist geometry");
        }
    });
}

/// Whether a physical point lies within or near any monitor.
fn point_on_any_monitor(monitors: &[tauri::Monitor], x: i32, y: i32) -> bool {
    monitors.iter().any(|m| {
        let p = m.position();
        let s = m.size();
        x >= p.x - MAX_OFFSCREEN_PHYSICAL
            && x <= p.x + s.width as i32 + MAX_OFFSCREEN_PHYSICAL
            && y >= p.y - MAX_OFFSCREEN_PHYSICAL
            && y <= p.y + s.height as i32 + MAX_OFFSCREEN_PHYSICAL
    })
}

/// Decide the restored geometry for this boot: the persisted one when it is
/// sane AND its position still lands on a connected monitor; otherwise `None`
/// (keep the `tauri.conf.json` default). Size is clamped to the window
/// minimums so a stale tiny geometry cannot violate the config.
pub fn restore_target(
    persisted: Option<WindowGeometry>,
    scale: f64,
    monitors: &[tauri::Monitor],
) -> Option<WindowGeometry> {
    let g = persisted?;
    if !g.is_sane() {
        tracing::warn!("window: ignoring persisted geometry that fails sanity bounds");
        return None;
    }
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let px = (g.x * scale).round() as i32;
    let py = (g.y * scale).round() as i32;
    if !monitors.is_empty() && !point_on_any_monitor(monitors, px, py) {
        tracing::warn!(
            x = g.x,
            y = g.y,
            "window: persisted position is off all monitors; using default placement"
        );
        return None;
    }
    Some(WindowGeometry {
        x: g.x,
        y: g.y,
        width: g.width.max(MIN_WIDTH),
        height: g.height.max(MIN_HEIGHT),
    })
}

/// Apply the persisted geometry to the (still hidden) main window before its
/// first show. Best-effort: any failure keeps the config default.
pub fn restore_window_geometry(app: &AppHandle) {
    let Some(state) = app.try_state::<std::sync::Arc<crate::state::AppState>>() else {
        return;
    };
    let persisted = state.window_geometry_snapshot();
    let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let monitors = window.available_monitors().unwrap_or_default();
    let Some(target) = restore_target(persisted, scale, &monitors) else {
        return;
    };
    // Position first, then size: size changes can re-center on some WMs.
    let _ = window.set_position(PhysicalPosition::new(
        (target.x * scale).round() as i32,
        (target.y * scale).round() as i32,
    ));
    let _ = window.set_size(PhysicalSize::new(
        (target.width * scale).round() as u32,
        (target.height * scale).round() as u32,
    ));
    tracing::info!(
        x = target.x,
        y = target.y,
        width = target.width,
        height = target.height,
        "window: restored persisted geometry"
    );
}

/// Debounced capture from the window-event hook: move/resize bursts collapse
/// into one persist ~400ms after the last event. Implemented with a
/// generation token (no abort handles): each event bumps the counter and
/// spawns a sleeper; only the sleeper whose generation is still current
/// after the wait performs the capture. Fires on the event-loop thread; the
/// persist itself runs on the async runtime via `AppState`.
pub(crate) fn schedule_capture(app: &AppHandle) {
    use std::sync::Mutex;
    use std::time::Duration;

    static GENERATION: Mutex<u64> = Mutex::new(0);
    let generation = {
        let mut guard = GENERATION.lock().unwrap_or_else(|e| e.into_inner());
        *guard = guard.wrapping_add(1);
        *guard
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let still_current = GENERATION.lock().map(|g| *g == generation).unwrap_or(false);
        if still_current {
            capture_and_persist(&app);
        }
    });
}
