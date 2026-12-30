//! Tunnel Pilot v2 core library (Tauri v2 + tokio).
//!
//! This is the always-alive core process: it owns the tray, the tokio runtime,
//! all SSH tunnels, persistence, keychain, updater, and app lifecycle. The
//! webview/frontend is pure presentation and may be torn down when hidden.
//! See `spec/02-ARCHITECTURE.md` for the full architecture.
//!
//! Module tree, plugins, tray, and tracing are wired across the M0 items.

// M0 scaffold: the subsystem modules below are stubs (doc comments + TODO
// markers) filled in M1+. Their public items are intentionally not yet
// referenced, so allow dead_code crate-wide during the scaffold phase. Remove
// this once the engine/commands wire the modules up (M1/M4).
#![allow(dead_code)]

// Always compiled: the core (state, SSH engine, persistence, credentials), the
// CLI client + control socket, and the headless daemon.
pub mod agent_url;
pub mod boot;
pub mod cli;
pub mod credentials;
#[cfg(all(unix, feature = "server"))]
pub mod daemon;
pub mod error;
pub mod events;
pub mod logging;
pub mod ops;
pub mod platform;
pub mod rt;
pub mod ssh;
pub mod state;
pub mod storage;
pub mod variables;
#[cfg(feature = "server")]
pub mod web;

// Desktop-only (feature `gui`, on by default): Tauri commands, tray, window,
// updater. `--no-default-features` builds the CLI-only binary without them
// (spec 03 §21).
#[cfg(all(feature = "gui", desktop))]
pub mod canvas;
#[cfg(all(feature = "gui", mobile))]
#[path = "canvas/mobile.rs"]
pub mod canvas;
#[cfg(feature = "gui")]
pub mod commands;
#[cfg(all(feature = "gui", desktop))]
pub mod tray;
#[cfg(all(feature = "gui", desktop))]
pub mod updater;
#[cfg(all(feature = "gui", mobile))]
#[path = "updater/mobile.rs"]
pub mod updater;
#[cfg(feature = "gui")]
pub mod window;

#[cfg(feature = "gui")]
use std::sync::Arc;

#[cfg(feature = "gui")]
use tauri::Manager;

#[cfg(feature = "gui")]
use crate::credentials::CredentialStore;
#[cfg(feature = "gui")]
use crate::state::AppState;
#[cfg(feature = "gui")]
use crate::storage::config_file::ConfigStore;

/// CLI flag baked into the OS autostart registration (see the autostart plugin
/// init below). Present in argv ⇒ this launch was triggered at login ⇒ stay
/// hidden in the tray. Absent ⇒ a normal user launch ⇒ show + focus the window.
#[cfg(feature = "gui")]
const AUTOSTART_ARG: &str = "--minimized";

/// True iff this process was started by the OS autostart/login registration,
/// detected via the [`AUTOSTART_ARG`] flag in argv (spec 03 §12).
#[cfg(feature = "gui")]
fn launched_from_autostart() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

/// Build and run the Tauri application.
///
/// The window starts hidden (`visible: false` in `tauri.conf.json`) so the app
/// boots straight into the tray.
#[cfg(feature = "gui")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Start logging before building Tauri: configured windows are created
    // during Tauri's setup, BEFORE our `.setup` hook runs, so a window/webview
    // creation failure would otherwise happen with no subscriber installed and
    // vanish silently (leaving a hidden process with no window).
    let boot_logs = crate::logging::ensure_log_buffer();
    crate::logging::init_tracing();
    tracing::info!("Agent Portal v{} starting", env!("CARGO_PKG_VERSION"));
    let _ = boot_logs;

    // Desktop-only plugins (single instance, launch-at-login, self-updater) are
    // not supported by Tauri on Android; register them only for desktop
    // builds so the Android app shares one Rust core and command surface.
    #[cfg(desktop)]
    let builder = tauri::Builder::default()
        // single-instance MUST be registered first (spec 02 §8/§11). On a second
        // launch its callback runs in the already-running instance and re-shows +
        // focuses the window, emitting `window://focus` for the frontend.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            crate::window::focus_from_second_instance(app);
        }))
        // Launch-at-login. Reconciled with the `launchAtLogin` setting in M3.
        // The `--minimized` arg is baked into the OS autostart registration, so a
        // login-triggered launch carries it in argv while a normal user launch
        // does not — that's how boot decides to show vs stay hidden (spec 03 §12).
        // A distinct app name keeps this fork's autostart entry separate from
        // the installed Tunnel Pilot's.
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("Agent Portal")
                .arg(AUTOSTART_ARG)
                .build(),
        )
        // Self-updater (spec 03 §16). Endpoints + the minisign public key live in
        // `tauri.conf.json` (`plugins.updater`); the private key is a CI secret
        // only. `check_update`/`install_update` drive it via `crate::updater`.
        .plugin(tauri_plugin_updater::Builder::new().build());
    #[cfg(mobile)]
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());

    builder
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Canvas activity reports (fork extension): the injected DSH
        // watcher in each agent's canvas webview reports working/waiting/
        // idle here. One command, granted per canvas webview at runtime
        // (canvas/mod.rs) — the main window never holds the permission.
        .plugin(crate::canvas::activity_plugin())
        // Full M4 command surface (spec 02 §6). Kept in lockstep with
        // `src/lib/ipc.ts` + `src/lib/types.ts` + the spec 02 tables (AGENTS §1);
        // the capabilities in `capabilities/default.json` scope these to the
        // main window (AGENTS §8).
        .invoke_handler(tauri::generate_handler![
            // Forwards (§6.1)
            crate::commands::forwards::list_forwards,
            crate::commands::forwards::create_forward,
            crate::commands::forwards::update_forward,
            crate::commands::forwards::delete_forward,
            crate::commands::forwards::duplicate_forward,
            crate::commands::forwards::reorder_forwards,
            crate::commands::forwards::connect_forward,
            crate::commands::forwards::disconnect_forward,
            crate::commands::forwards::retry_forward,
            crate::commands::forwards::start_all,
            crate::commands::forwards::stop_all,
            crate::commands::forwards::get_forward_runtime,
            crate::commands::forwards::copy_ssh_command,
            crate::commands::forwards::set_forward_password,
            crate::commands::forwards::clear_forward_password,
            crate::commands::forwards::trust_host_key,
            crate::commands::forwards::forget_host_key,
            crate::commands::variables::list_variables,
            crate::commands::variables::save_variable,
            crate::commands::variables::delete_variable,
            crate::commands::variables::allow_variable_endpoint,
            crate::commands::variables::revoke_variable_endpoint,
            // Groups & tags (§6.2)
            crate::commands::groups::list_groups,
            crate::commands::groups::create_group,
            crate::commands::groups::update_group,
            crate::commands::groups::delete_group,
            crate::commands::groups::assign_forward_group,
            crate::commands::groups::reorder_groups,
            crate::commands::groups::start_group,
            crate::commands::groups::stop_group,
            crate::commands::groups::list_tags,
            // Settings (§6.3)
            crate::commands::settings::get_settings,
            crate::commands::settings::update_settings,
            // Logs (§6.4)
            crate::commands::logs::get_logs,
            crate::commands::logs::clear_logs,
            crate::commands::logs::get_logs_text,
            // Backup (§6.5)
            crate::commands::backup::export_backup,
            crate::commands::backup::import_backup,
            crate::commands::backup::export_backup_text,
            crate::commands::backup::import_backup_text,
            // Updater (§6.6)
            crate::commands::updater::check_update,
            crate::commands::updater::install_update,
            crate::commands::updater::skip_update,
            // App / window (§6.7)
            crate::commands::app::app_hydrate,
            crate::commands::app::show_window,
            crate::commands::app::hide_window,
            crate::commands::app::quit_app,
            // CLI on PATH (§6.8)
            crate::commands::cli_shim::cli_shim_status,
            crate::commands::cli_shim::install_cli_shim,
            crate::commands::cli_shim::uninstall_cli_shim,
            // Canvas host (spike, desktop-only)
            crate::canvas::canvas_open,
            crate::canvas::canvas_prewarm,
            crate::canvas::canvas_set_bounds,
            crate::canvas::canvas_navigate,
            crate::canvas::canvas_close,
            crate::canvas::canvas_hide_all,
            crate::canvas::canvas_close_all,
            // Agents launcher (fork extension, M1)
            crate::commands::agents::list_agents,
            crate::commands::agents::create_agent,
            crate::commands::agents::update_agent,
            crate::commands::agents::delete_agent,
            crate::commands::agents::assign_agent_group,
            crate::commands::agents::reorder_agents,
            crate::commands::agents::prepare_agent,
            crate::commands::agents::open_agent_url,
            crate::commands::agents::get_agent_activity,
        ])
        .setup(|app| {
            // The log ring buffer must exist BEFORE tracing init so the layer
            // can write into it; the SAME Arc is shared with `AppState` below so
            // the `get_logs` command reads exactly what the layer writes (spec
            // 03 §18). The app handle is attached inside `new_hydrated` so
            // appends start emitting `log://line`.
            // Logging is already initialised at the top of `run()` (before
            // Tauri creates configured windows); reuse the same process-global
            // log buffer and share it with `AppState`.
            let logs = crate::logging::ensure_log_buffer();

            // Persistence + credentials live in the single canonical v2 config
            // dir (`app_config_dir`, F2 — spec 03 §7). The keychain-fallback
            // secrets file lives in the same directory.
            let config_dir = app
                .path()
                .app_config_dir()
                .expect("app_config_dir must resolve");
            let config_store = Arc::new(ConfigStore::from_config_dir(&config_dir));
            let credentials = Arc::new(CredentialStore::from_app_dir(&config_dir));

            // First-run v1→v2 migration, then load the v2 document — the same
            // boot the headless daemon runs (`boot.rs`). Bad config never
            // crashes the app (spec 03 §7). `block_on` at this binary edge is
            // fine — it is a one-time boot step before the event loop spins up.
            let doc = tauri::async_runtime::block_on(crate::boot::load_document(
                config_store.as_ref(),
                credentials.as_ref(),
            ));

            // The shared application state (source of truth, spec 02 §5). Owns
            // the tunnel registry + the persisted config mirror + credentials.
            let state = Arc::new(AppState::new_hydrated(
                app.handle().clone(),
                config_store,
                credentials,
                logs,
                doc,
            ));
            app.manage(state.clone());

            // Updater runtime state (spec 03 §16): holds the pending signed
            // bundle from the last check + once-per-version notification guard.
            // Managed alongside `AppState` so the updater commands and the boot
            // auto-check share one instance.
            let updater_state = Arc::new(crate::updater::UpdaterState::new());
            app.manage(updater_state.clone());

            // Boot update-check (spec 03 §16): one check at startup iff
            // `autoCheckUpdates`, firing the update-available notification once
            // per version and emitting `update://status`. Runs detached so a slow
            // or failing network check never blocks startup (errors swallowed).
            {
                let app_handle = app.handle().clone();
                let state_for_updater = state.clone();
                let updater_for_task = updater_state.clone();
                tauri::async_runtime::spawn(crate::updater::auto_check_on_startup(
                    app_handle,
                    state_for_updater,
                    updater_for_task,
                ));
            }

            // Sleep/wake watchdog (spec 03 §4): an app-lifetime monotonic-gap
            // task that probes connected tunnels after a >30s gap (likely OS
            // sleep). Best-effort; the russh session-future signal is the
            // backstop (F15). The 3s stats sampler (health.rs) is NOT started
            // here — it auto-starts on the first connect.
            crate::ssh::wake::spawn_wake_watchdog(state.clone());

            // Autostart (spec 03 §12): reconcile the OS launch-at-login
            // registration with the persisted `launchAtLogin` setting on every
            // boot, correcting any drift.
            crate::platform::autostart::reconcile(
                &app.handle().clone(),
                state.settings_snapshot().launch_at_login,
            );

            // CLI control socket (spec 02 §9 / 03 §20). A second DRIVER of the
            // same service fns — it takes `Arc<AppState>` and nothing else, so
            // it can be integration-tested headless. Unix-only for now (a
            // Windows named pipe would slot in behind the same `serve` shape).
            // Spawned detached and failure-tolerant: if the socket cannot be
            // bound, `serve` logs and returns — the app must still start.
            #[cfg(all(unix, desktop))]
            {
                let socket_path = crate::cli::resolved_socket_path(&config_dir);
                tauri::async_runtime::spawn(crate::cli::server::serve(state.clone(), socket_path));
            }

            // CLI on PATH (spec 03 §20). A .dmg install cannot run an install
            // script, so first run is the only chance to symlink the binary
            // into a bin dir. Only ever done when a candidate is writable
            // WITHOUT elevation — an unprompted admin password dialog at launch
            // would be hostile, so that case waits for the Settings button.
            // Blocking filesystem work, so it runs off the async runtime; any
            // failure is logged inside and never blocks startup.
            #[cfg(all(unix, desktop))]
            if state.settings_snapshot().auto_install_cli {
                tauri::async_runtime::spawn_blocking(crate::cli::shim::auto_install_on_startup);
            }

            // Full dynamic tray (spec 03 §§10,11): count icon 1–9, per-tunnel rows
            // with Retry-on-error, conditional bulk Start/Stop All, update-notice
            // slot; rebuilt (debounced) on `tunnel://status` changes. Android has
            // no system tray; the in-app UI is the whole surface there.
            #[cfg(desktop)]
            crate::tray::setup(app, state)?;

            // Hide-on-close intercept (spec 03 §14): the OS close button hides the
            // window and keeps the app alive in the tray; only Quit exits. Mobile
            // activities use their own lifecycle (back closes the activity).
            #[cfg(desktop)]
            crate::window::install_close_handler(&app.handle().clone());

            // Window geometry persistence (fork extension): restore the last
            // position/size BEFORE the first show so the user sees the window
            // where they left it (validated + monitor-clamped in
            // `window::geometry`; a stale off-monitor position keeps the
            // config default instead). Applied on autostart launches too —
            // the window is hidden but its geometry is already in place when
            // the user later opens it.
            #[cfg(desktop)]
            crate::window::geometry::restore_window_geometry(&app.handle().clone());

            // Windows: replace the native title bar with the in-app custom title
            // bar (spec 05 §3), which centers the active agent name. The window
            // boots hidden, so this lands before the first show. macOS keeps its
            // transparent Overlay title bar (tauri.conf.json); Linux keeps the
            // native decorations.
            #[cfg(windows)]
            match app.get_webview_window("main") {
                Some(window) => {
                    if let Err(error) = window.set_decorations(false) {
                        tracing::warn!("failed to remove native window decorations: {error}");
                    }
                }
                None => {
                    tracing::warn!("main window not found; keeping the native title bar");
                }
            }

            // First-frame visibility (spec 03 §12): a NORMAL launch shows +
            // focuses the window; an AUTOSTART (login) launch stays hidden in the
            // tray. The window boots hidden (`visible: false`), so we only ever
            // opt IN to showing — an autostart launch simply leaves it hidden.
            //
            // The macOS activation policy is a function of window visibility AND
            // `showInDock` (see `platform::dock`):
            // - normal launch → `show_window` applies the visible-state policy
            //   (`Regular`: owns menu bar + Cmd+Tab + dock).
            // - autostart (hidden) launch → apply the hidden-state policy here
            //   (`Regular` iff `showInDock`, else `Accessory` / tray-only). No-op
            //   on Windows/Linux beyond the taskbar entry.
            if launched_from_autostart() {
                tracing::info!("launched from autostart; staying hidden in the tray");
                // Window stays hidden → apply the hidden-state policy from the
                // managed setting + live visibility (`is_visible()` == false here).
                crate::platform::dock::refresh_dock_policy(&app.handle().clone());
            } else {
                crate::window::show_window(&app.handle().clone());
            }

            Ok(())
        })
        // `expect` is acceptable at this binary edge: a failure here means the
        // app cannot start at all (AGENTS.md §4 — provably-terminal, bin edge).
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
