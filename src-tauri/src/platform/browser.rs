//! Open a URL in the OS default browser ("Open in browser", PLAN.md §4, and
//! links clicked inside an agent canvas that point outside the agent).
//! Desktop spawns the OS handler; Android uses `tauri-plugin-opener` (an
//! Intent). The URL is validated by the caller (`canvas::parse_agent_url` /
//! the canvas navigation handlers: http(s) or mailto, no embedded credentials).

use std::time::Duration;

use crate::error::{AppError, Result};

/// Upper bound on the Android opener dispatch (see
/// [`open_url_with_app_async`]). The Intent dispatch itself is near-instant;
/// this only caps a wedged plugin callback.
const OPEN_URL_TIMEOUT: Duration = Duration::from_secs(10);

/// Open a URL in the system browser from a Tauri command/host that has an
/// [`AppHandle`]. Android goes through `tauri-plugin-opener` (an Intent); the
/// desktop targets keep the existing OS handler below.
pub fn open_url_with_app(app: &tauri::AppHandle, url: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| AppError::Io(format!("could not open the system browser: {e}")))
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        open_url(url)
    }
}

/// Async variant of [`open_url_with_app`] for `async` Tauri commands.
///
/// On Android the opener's mobile API is a BLOCKING `rx.recv()` (no timeout)
/// whose callback is delivered through the Android main thread. Calling it
/// from a sync command (or any thread that can block the main thread) can
/// deadlock, and the awaited promise then never settles — the UI spins
/// forever. So on Android this runs the blocking call on `spawn_blocking` and
/// awaits it under a timeout: a wedged callback degrades to a visible error
/// instead of an infinite spin (the Intent may still fire late; harmless).
/// Desktop keeps the plain non-blocking spawn.
pub async fn open_url_with_app_async(app: &tauri::AppHandle, url: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        let app = app.clone();
        let url = url.to_string();
        let join = tokio::task::spawn_blocking(move || open_url_with_app(&app, &url));
        match tokio::time::timeout(OPEN_URL_TIMEOUT, join).await {
            Ok(Ok(result)) => result,
            Ok(Err(e)) => Err(AppError::Internal(format!(
                "browser opener task failed: {e}"
            ))),
            Err(_) => Err(AppError::Io(
                "timed out opening the system browser".into(),
            )),
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        open_url_with_app(app, url)
    }
}

/// Spawn the OS URL handler. Never waits for the browser to exit.
pub fn open_url(url: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        let _ = url;
        Err(AppError::Io("use open_url_with_app on Android".into()))
    }
    #[cfg(not(target_os = "android"))]
    {
        #[cfg(target_os = "windows")]
        let mut command = {
            let mut c = std::process::Command::new("explorer.exe");
            c.arg(url);
            c
        };
        #[cfg(target_os = "macos")]
        let mut command = {
            let mut c = std::process::Command::new("open");
            c.arg(url);
            c
        };
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut command = {
            let mut c = std::process::Command::new("xdg-open");
            c.arg(url);
            c
        };

        command
            .spawn()
            .map_err(|e| AppError::Io(format!("could not open the system browser: {e}")))?;
        Ok(())
    }
}
