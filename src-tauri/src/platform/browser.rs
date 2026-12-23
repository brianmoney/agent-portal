//! Open a URL in the OS default browser ("Open in browser", PLAN.md §4, and
//! links clicked inside an agent canvas that point outside the agent).
//! Desktop host for the frontend canvas contract; a future Android app would
//! use an Intent instead. The URL is validated by the caller
//! (`canvas::parse_agent_url` / the canvas navigation handlers: http(s) or
//! mailto, no embedded credentials).

use crate::error::{AppError, Result};

/// Spawn the OS URL handler. Never waits for the browser to exit.
pub fn open_url(url: &str) -> Result<()> {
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
