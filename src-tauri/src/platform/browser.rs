//! Open a URL in the OS default browser ("Open in browser", PLAN.md §4, and
//! links clicked inside an agent canvas that point outside the agent).
//! Desktop spawns the OS handler; Android uses `tauri-plugin-opener` (an
//! Intent). The URL is validated by the caller (`canvas::parse_agent_url` /
//! the canvas navigation handlers: http(s) or mailto, no embedded credentials).

use crate::error::{AppError, Result};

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

/// Spawn the OS URL handler. Never waits for the browser to exit.
pub fn open_url(url: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    {
        let _ = url;
        return Err(AppError::Io("use open_url_with_app on Android".into()));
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
